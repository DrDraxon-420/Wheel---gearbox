//! The device thread of the standalone mod: reads the wheel and pedals (its own SDL3), turns them into the car's
//! controls (written by the game tick), the gearbox's paddles and clutch, the wheel's pad (through XInput) and the
//! force feedback. Hotkeys and the profile file live here too.

use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering::Relaxed;
use std::time::{Duration, Instant};

use windows_sys::Win32::Media::timeBeginPeriod;
use windows_sys::Win32::System::Threading::GetCurrentProcessId;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::GetAsyncKeyState;
use windows_sys::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowThreadProcessId};

use super::actions::Block;
use super::{carfx, gearbox, handling, log, overlay, tick, xinput};
use crate::profile::parse_key;
use crate::ffb::{FfbDriver, Wheel};
use crate::haptic::{asking, Asked};
use crate::tune::{Action, Menu, Nav};
use crate::extras::{Cheat, Codes, FlatFeel};
use crate::wizard::Wizard;
use crate::paddles::{Paddle, Paddles};
use crate::mapper::{build_pad, read_controls, steer_at, DeviceSnapshot, Mode};
use crate::pad::PadButton;
use crate::profile::{AxisRole, DeviceKey, Profile};
use crate::sdl::Sdl;

pub const PROFILE_FILE: &str = "wheel-gearbox-profile.json";
const PRIVATE_SDL: &str = "wheel-gearbox-SDL3.dll";

/// Whether the game still has a visible window of its own (the overlay's aside). The game closes its window first when
/// it exits; the process then ends and kills this thread before anything could stop the wheel's forces, and the wheel
/// kept the last one (full lock). 0.27.6: no game window = forces off at once.
///
/// Asked ten times a second: the window found last time is looked at first, and only when that one is gone are all of them.
fn game_has_window() -> bool {
    use windows_sys::Win32::Foundation::HWND;
    use windows_sys::Win32::UI::WindowsAndMessaging::IsWindowVisible;
    static LAST: std::sync::atomic::AtomicIsize = std::sync::atomic::AtomicIsize::new(0);
    let last = LAST.load(Relaxed) as HWND;
    let mut pid = 0u32;
    // SAFETY: plain window queries; a handle that is no window any more answers 0. Its number may be another program's by
    // now, so whose it is counts too.
    let still = !last.is_null() && unsafe {
        GetWindowThreadProcessId(last, &mut pid);
        pid == GetCurrentProcessId() && IsWindowVisible(last) != 0
    };
    if still {
        return true;
    }
    let found = game_window();
    LAST.store(found.map_or(0, |w| w as isize), Relaxed);
    found.is_some()
}

/// The game's closing, seen in its own window: the window check every 100 ms came too late (the process
/// ended first). The game's window procedure is wrapped: on WM_CLOSE / WM_DESTROY / WM_ENDSESSION it asks the device
/// thread to stop the forces and waits up to 150 ms for it.
static CLOSING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
static FORCES_STOPPED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
static OLD_PROC: std::sync::atomic::AtomicIsize = std::sync::atomic::AtomicIsize::new(0);

unsafe extern "system" fn game_proc(hwnd: windows_sys::Win32::Foundation::HWND, msg: u32, wp: usize, lp: isize) -> isize {
    use windows_sys::Win32::UI::WindowsAndMessaging::{CallWindowProcW, WNDPROC};
    if matches!(msg, 0x0010 | 0x0002 | 0x0016) && !CLOSING.swap(true, Relaxed) {
        let t = Instant::now();
        while !FORCES_STOPPED.load(Relaxed) && t.elapsed() < Duration::from_millis(150) {
            std::thread::sleep(Duration::from_millis(2));
        }
    }
    // SAFETY: the window's own procedure, as it was before ours.
    unsafe {
        let old: WNDPROC = std::mem::transmute(OLD_PROC.load(Relaxed));
        CallWindowProcW(old, hwnd, msg, wp, lp)
    }
}

/// Wraps the game window's procedure once (see [`game_proc`]).
fn watch_game_window() -> bool {
    use windows_sys::Win32::UI::WindowsAndMessaging::{SetWindowLongPtrW, GWLP_WNDPROC};
    if OLD_PROC.load(Relaxed) != 0 {
        return true;
    }
    let Some(hwnd) = game_window() else { return false };
    // SAFETY: a window of this process; the old procedure is kept and called for every message.
    let old = unsafe { SetWindowLongPtrW(hwnd, GWLP_WNDPROC, game_proc as *const () as usize as isize) };
    if old == 0 {
        return false;
    }
    OLD_PROC.store(old, Relaxed);
    true
}

fn game_window() -> Option<windows_sys::Win32::Foundation::HWND> {
    use windows_sys::core::BOOL;
    use windows_sys::Win32::Foundation::{HWND, LPARAM};
    use windows_sys::Win32::UI::WindowsAndMessaging::{EnumWindows, GetClassNameW, IsWindowVisible};
    unsafe extern "system" fn each(hwnd: HWND, found: LPARAM) -> BOOL {
        // SAFETY: plain window queries; `found` is our bool.
        unsafe {
            let mut pid = 0u32;
            GetWindowThreadProcessId(hwnd, &mut pid);
            if pid != GetCurrentProcessId() || IsWindowVisible(hwnd) == 0 {
                return 1;
            }
            let mut name = [0u16; 64];
            let n = GetClassNameW(hwnd, name.as_mut_ptr(), name.len() as i32).max(0) as usize;
            if String::from_utf16_lossy(&name[..n]) == "wheel_gearbox_overlay" {
                return 1;
            }
            *(found as *mut HWND) = hwnd;
            0
        }
    }
    let mut found: HWND = std::ptr::null_mut();
    // SAFETY: the callback only reads windows and writes our handle.
    unsafe { EnumWindows(Some(each), &mut found as *mut HWND as LPARAM) };
    (!found.is_null()).then_some(found)
}

fn game_focused() -> bool {
    // SAFETY: plain window queries.
    unsafe {
        let hwnd = GetForegroundWindow();
        if hwnd.is_null() {
            return false;
        }
        let mut pid = 0u32;
        GetWindowThreadProcessId(hwnd, &mut pid);
        pid == GetCurrentProcessId()
    }
}

/// Who has the foreground now: its window title and program, for the log when the game loses focus.
fn foreground_owner() -> String {
    use windows_sys::Win32::Foundation::CloseHandle;
    use windows_sys::Win32::System::Threading::{OpenProcess, QueryFullProcessImageNameW, PROCESS_QUERY_LIMITED_INFORMATION};
    use windows_sys::Win32::UI::WindowsAndMessaging::GetWindowTextW;
    // SAFETY: plain window and process queries into buffers of the sizes given.
    unsafe {
        let hwnd = GetForegroundWindow();
        if hwnd.is_null() {
            return "no window (the desktop, a lock or permission screen, or a window closing)".to_string();
        }
        let mut title = [0u16; 160];
        let n = GetWindowTextW(hwnd, title.as_mut_ptr(), title.len() as i32).max(0) as usize;
        let title = String::from_utf16_lossy(&title[..n]);
        let mut pid = 0u32;
        GetWindowThreadProcessId(hwnd, &mut pid);
        let mut exe = String::from("?");
        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if !h.is_null() {
            let mut buf = [0u16; 260];
            let mut len = buf.len() as u32;
            if QueryFullProcessImageNameW(h, 0, buf.as_mut_ptr(), &mut len) != 0 {
                let path = String::from_utf16_lossy(&buf[..len as usize]);
                exe = path.rsplit(['\\', '/']).next().unwrap_or(&path).to_string();
            }
            CloseHandle(h);
        }
        format!("\"{title}\" from {exe} (process {pid})")
    }
}

fn key_down(vk: u16) -> bool {
    // SAFETY: plain call.
    unsafe { (GetAsyncKeyState(i32::from(vk)) as u16) & 0x8000 != 0 }
}

/// A key of the menu's, held with the game in front. The keyboard hook swallows them (so they never show in
/// `GetAsyncKeyState`): it says itself whether they are down.
fn held_key(vk: u16) -> bool {
    game_focused() && super::keyboard::down(vk).filter(|_| super::keyboard::installed()).unwrap_or_else(|| key_down(vk))
}

/// The steering lock used until the car's own is read or measured (on the first turn), degrees.
const STAND_IN_LOCK_DEG: f32 = 40.0;

/// Rising edges of the hotkeys, only while the game has focus.
struct Keys {
    prev: Vec<bool>,
}

impl Keys {
    fn edges(&mut self, vks: &[Option<u16>]) -> Vec<bool> {
        let focused = game_focused();
        self.prev.resize(vks.len(), false);
        vks.iter()
            .enumerate()
            .map(|(i, vk)| {
                let cur = focused && vk.is_some_and(key_down);
                let edge = cur && !self.prev[i];
                self.prev[i] = cur;
                edge
            })
            .collect()
    }
}

fn publish(profile: &Profile) {
    let s = &profile.settings;
    tick::DIRECT_ENABLED.store(s.direct_inputs, Relaxed);
    super::cabin::IGNITION_ENABLED.store(s.manual_ignition && crate::actions::button_of(profile, crate::actions::IGNITION_ID).is_some(), Relaxed);
    super::cabin::AUTO_START.store(s.auto_start, Relaxed);
    tick::STEER_FLIP.store(s.direct_steer_flip, Relaxed);
    tick::BRAKE_PAD_ONLY.store(s.direct_brake_pad_only, Relaxed);
    tick::BRAKE_KEY.store(s.direct_brake_key, Relaxed);
    overlay::SHOW_GAUGE.store(s.overlay, Relaxed);
    overlay::KMH.store(s.speed_kmh, Relaxed);
    overlay::SHOW_METER.store(s.force_meter && s.ffb, Relaxed);
    xinput::set_join(s.merge_with_pad);
    tick::INSANE_REVERSE.store(s.insane_reverse, Relaxed);
    super::steer::ENABLED.store(s.raw_steering, Relaxed);
    overlay::GAUGE_POS.store(s.gauge_pos, Relaxed);
    overlay::GAUGE_SIZE.store(s.gauge_size, Relaxed);
    overlay::GAUGE_AT[0].store(s.gauge_x, Relaxed);
    overlay::GAUGE_AT[1].store(s.gauge_y, Relaxed);
    overlay::GAUGE_GRID.store(s.gauge_grid, Relaxed);
    overlay::THEME.store(s.theme, Relaxed);
    overlay::GAUGE_STYLE.store(s.gauge_style, Relaxed);
    overlay::DASH_COLOURS.store(s.dash_colours, Relaxed);
    carfx::RAIN.store(s.rain, Relaxed);
    carfx::RAIN_LEVEL.store(s.rain_level, Relaxed);
    carfx::WET_ROAD.store(s.wet_road, Relaxed);
    super::smoke::AMOUNT.store(s.smoke, Relaxed);
    super::smoke::BRIGHT.store(s.smoke_bright, Relaxed);
    super::game_smoke::KIND.store(s.smoke_kind, Relaxed);
    super::ground_under::ON.store(s.smoke_ground, Relaxed);
    super::game_smoke::HIDE.store(s.smoke_only, Relaxed);
    carfx::DRIFT.store(s.drift_tyres, Relaxed);
    super::tyre_heat::ENABLED.store(s.tyre_heat, Relaxed);
    super::tyre_heat::LIFE.store(s.tyre_secs.max(1), Relaxed);
    super::tyre_heat::BURST.store(s.tyre_burst, Relaxed);
    super::tandem::SCORE_ON.store(s.drift_score, Relaxed);
    super::tandem::COPY.store(s.partner_copy, Relaxed);
    super::tandem::SPEED.store(s.partner_speed, Relaxed);
    carfx::NITROUS_ANY.store(s.nitrous_any, Relaxed);
    carfx::NITROUS_FELT.store(s.ffb_effects && s.ffb_nitrous > 0, Relaxed);
    super::turbo::set(s.hold_boost, s.bleed_secs, s.added_psi);
    carfx::BLINKER_CANCEL.store(s.blinker_cancel, Relaxed);
}

fn describe(devices: &[DeviceSnapshot]) -> String {
    let mut names: Vec<String> = devices.iter().map(|d| format!("{} [{}:{}]", d.name, &d.key.guid[..d.key.guid.len().min(8)], d.key.index)).collect();
    names.sort();
    names.join("; ")
}

/// The private SDL3 copy: from beside the program, beside this mod, or in its folder.
fn load_sdl(data_dir: &Path, dll_dir: &Path, exe_dir: &Path) -> Result<Sdl, String> {
    let private = data_dir.join(PRIVATE_SDL);
    let sources = [exe_dir.join("SDL3.dll"), data_dir.join("SDL3.dll"), dll_dir.join("SDL3.dll")];
    if let Some(src) = sources.iter().find(|p| p.is_file()) {
        let size = |p: &Path| std::fs::metadata(p).map(|m| m.len()).ok();
        if size(src) != size(&private) {
            match std::fs::copy(src, &private) {
                Ok(_) => log::line(format!("made a private SDL3 copy from {}", src.display())),
                Err(e) => log::line(format!("could not copy SDL3 to {} ({e})", private.display())),
            }
        }
    }
    let mut candidates = vec![private];
    candidates.extend(sources);
    Sdl::load_from(candidates)
}

pub fn run(data_dir: PathBuf, dll_dir: PathBuf, exe_dir: PathBuf) {
    // The profile: the mod's folder first, then beside the mod.
    let _ = &exe_dir;
    let candidates = [data_dir.join(PROFILE_FILE), dll_dir.join(PROFILE_FILE)];
    let find = || candidates.iter().find(|p| p.is_file()).cloned();
    let modified = |p: &Option<PathBuf>| p.as_ref().and_then(|p| std::fs::metadata(p).ok()?.modified().ok());
    let mut active = find();
    let mut active_mtime = modified(&active);
    let mut profile = match &active {
        Some(p) => match Profile::load(p) {
            Ok(prof) => {
                log::line(format!("profile loaded from {}: {} axes, {} buttons", p.display(), prof.axes.len(), prof.buttons.len()));
                prof
            }
            Err(e) => {
                log::line(format!("the profile at {} could not be read: {e}", p.display()));
                Profile::default()
            }
        },
        None => {
            log::line(format!(
                "no profile yet (first run): menu settings and the wheel setup are saved to {}. With a wheel, set it up in the menu: Controls page, Everything",
                data_dir.display()
            ));
            Profile::default()
        }
    };
    let save_path = active.clone().unwrap_or_else(|| data_dir.join(PROFILE_FILE));
    publish(&profile);
    super::tandem::load(&data_dir);
    super::carmap::load_grip(&data_dir);

    // Without SDL3 there is no wheel, but a controller still has the gearbox, the gauge and the menu.
    let mut sdl = match load_sdl(&data_dir, &dll_dir, &exe_dir) {
        Ok(s) => {
            log::line(format!("SDL3 loaded from {}", s.loaded_from.display()));
            Some(s)
        }
        Err(e) => {
            log::line(format!("no wheel input: {e}. A controller still works; for a wheel put SDL3.dll in {} once.", data_dir.display()));
            if !profile.is_empty() {
                overlay::message("wheel: SDL3.dll missing (see the log)", 10.0);
            }
            None
        }
    };
    log::line(format!(
        "keys: {} opens the menu, everything else is in it; car or on-foot controls by hand: {}",
        profile.settings.key_menu, profile.settings.key_mode
    ));

    // SAFETY: never ended with timeEndPeriod: the thread lives as long as the game; ~1 ms sleeps.
    unsafe { timeBeginPeriod(1) };

    let mut keys = Keys { prev: Vec::new() };
    let mut paddles = Paddles::default();
    let mut clutch_pedal = crate::clutch::Pedal::default();
    let mut clutch_releases = crate::clutch::Releases::default();
    let mut clutch_at = Instant::now();
    // The wheel on or off (the menu or a wheel hotkey; off = a controller drives, the wheel goes limp), and which
    // wheel hotkeys were down last time.
    let mut wheel_on = true;
    // Pressed in the menu, done with the next round: the wheel on or off, force feedback restarted.
    let (mut wheel_asked, mut restart_asked) = (false, false);
    // The wheel is open but limp, because something else drives.
    let mut resting = false;
    // The handover: a controller or the keyboard drives (their real action values, seen in the game's own
    // rows): the wheel lets go (no steering, no pedals, no force) until they are idle and the wheel moves again.
    // `Some(steer)`: handed over, the rim's position then.
    let mut handed: Option<f32> = None;
    // Automatic while they drive (a setting), and whether the paddles picked the gear before that.
    let mut away = crate::away::Away::default();
    let mut away_paddles = false;
    // Car buttons that are controller presses (taps and holds), and when the keyboard last drove or walked.
    let mut presets = crate::actions::Presets::default();
    let mut native_prev: Vec<u16> = Vec::new();
    let mut cabin_prev: Vec<u16> = Vec::new();
    let mut kb_at = 0u64;
    let mut pad_was_live: Option<bool> = None;
    // The game's window: seen once, then gone = the game is exiting (forces off).
    let (mut window_check, mut window_seen, mut game_closing, mut window_watched) = (Instant::now(), false, false, false);
    let mut closing_at = Instant::now();
    let mut hot_prev: Vec<u8> = Vec::new();
    // Speed limiter and cruise (DriveLab's): the road table, the controller, and when each last ran.
    let mut roads: Option<super::roads::Roads> = None;
    let mut roads_tried = false;
    let mut cruise_cc = crate::cruise::CruiseControl::default();
    let mut cruise_last = Instant::now();
    let mut cruise_lookup = Instant::now();
    let mut cruise_logged: (Option<i32>, bool) = (None, false);
    // Distance keeping (DriveLab's lead finder): nearby vehicles, the one to follow, and whether it was logged.
    let mut traffic: Option<super::traffic::Traffic> = None;
    let mut lead_finder = crate::lead::LeadFinder::default();
    let mut lead_now: Option<(f32, f32)> = None;
    let cruise_clock = Instant::now();
    let mut lead_logged = false;
    // Steering at the game's last step, and whether the game drives the car itself.
    let mut last_step = super::last_step::Driver::default();
    let mut cabin_wheel = super::cabin_wheel::Driver::default();
    let mut game_drives = super::last_step::GameDrives::default();
    let mut camera_switch = super::first_person::Switch::default();
    let mut game_drives_look = Instant::now();
    let mut h_state = crate::hshifter::State::default();
    // in an H mode: the lever or the paddles, whichever was used last
    let mut lead = crate::hshifter::Lead::default();
    let mut h_session: Option<[u64;2]> = None;
    let mut h_mode_prev = false;
    let mut manual_car = profile.settings.start_in_car_mode;
    let mut last_mode: Option<Mode> = None;
    let mut foot_with_car: Option<Instant> = None;
    let mut last_foot_diag = Instant::now();
    let mut foot_diag_logged = 0u32;
    let mut last_devices = String::new();
    let mut setup_hint_shown = false;
    let mut last_device_count = usize::MAX;
    let mut last_watch = Instant::now();
    let mut loops = 0u64;
    let mut ffb: Option<FfbDriver> = None;
    // How often the wheel stopped answering on the DirectInput way: after three times it goes through SDL (a restart in the menu starts over).
    let mut direct_lost = 0u32;
    let mut ffb_v3 = crate::ffb3::ModelV3::new();
    // the IKT model's parts over 30 s, for the log: sum of |Nm| per part, peaks, steps
    let mut v3_sum = [0.0f32; 6];
    let mut v3_peak = [0.0f32; 6];
    let mut v3_steps = 0u32;
    let mut v3_lat_peak = 0.0f32;
    let mut v3_us_min = 1.0f32;
    // the rack with the front tyres gripping and sliding: sum of |Nm| and steps, each
    let mut rack_by_grip = [(0.0f32, 0u32); 2];
    let mut v3_clipped = 0u32;
    // steps with the game's own tyre forces
    let mut v3_tyre_steps = 0u32;
    let mut v3_settings_logged = String::new();
    // Health, for the 30-second log: model steps, how many had a fresh reading, the oldest reading used.
    let mut health_steps = 0u32;
    let mut health_fresh = 0u32;
    let mut health_oldest = Duration::ZERO;
    let mut ffb_next_try = Instant::now() + Duration::from_secs(2);
    let mut ffb_tries = 0u32;
    let mut ffb_last_step = Instant::now();
    let mut force_rec = crate::force_rec::Recorder::default();
    let mut force_check = crate::holes::Check::default();
    let mut focus = (Instant::now(), true);
    let mut telemetry_fresh = false;
    let mut ffb_alive_check = Instant::now();
    let mut perf = (Instant::now(), 0u64, 0u64, 0u64);
    // The tuning menu: its state, the held direction (for repeats), and a save waiting for the changes to stop.
    let mut menu = Menu::default();
    let mut menu_held: (Option<Nav>, Instant) = (None, Instant::now());
    let mut menu_prev_select = false;
    // An in-game setup (the menu's Controls page): the wizard, and the Space key's last state (skips a step).
    let mut setup: Option<Wizard> = None;
    let mut setup_prev_space = false;
    // After a setup ends: no menu press until every button is up (or this long, for a switch that rests on). And what was held when the menu closed: not
    // passed to the game until let go.
    let mut wait_up = Instant::now();
    let mut block_until = Instant::now();
    let mut kept_back = 0u16;
    let mut menu_prev_clear = true;
    let mut codes = Codes::default();
    let mut flat_feel = FlatFeel::default();
    let mut menu_prev_combo = false;
    let mut menu_prev_close = true;
    let mut menu_prev_back = true;
    let mut save_due: Option<Instant> = None;
    // The car's steering lock (radians) from its handling data, per handling pointer.
    let mut car_lock: Option<f32> = None;
    let mut lock_tuner = handling::LockTuner::default();
    let mut wheel_jumps = 0u32;
    let mut wheel_jump_max = 0.0f32;
    let mut car_probe = super::carmap::Probe::default();
    let mut grip_ease = crate::grip::EaseIn::default();
    let mut traction = handling::TractionTuner::default();
    let mut handbrake = handling::HandbrakeTuner::default();
    let mut slow_prev = false;
    let mut slow_switch = crate::drift::SlowSwitch::default();
    let mut shift_feel = crate::drift::ShiftFeel::default();
    let mut rear_feel = crate::drift::RearFeel::default();
    let mut feel_logged = (0u32, 0u32, 0u32, 0u32);
    let mut landing_feel = crate::jolts::Landing::default();
    let mut nitrous_feel = crate::jolts::Nitrous::default();
    let mut engine_feel = crate::engine_feel::EngineFeel::default();
    let mut engine_most = 0.0f32;
    let mut rumble_watch = crate::rumble::Watch::default();
    let mut rumble_at = Instant::now();
    let mut rumble_told = Instant::now();
    let mut meter = crate::meter::Meter::default();
    let mut surface = crate::surface::Surface::default();
    let mut tug = crate::tug::Tug::default();
    let mut road_check = Instant::now();
    // weight transfer: the lightest and heaviest it made the wheel, for the log
    let mut nose_range = (1.0f32, 1.0f32);
    let mut jolts_logged = (0u32, 0u32);
    let mut feel_check = Instant::now();
    let mut power_asked: (u32, Instant) = (0, Instant::now());

    // The force feedback settings, logged when they change (logs did not say what a tester had set).
    // The game paused (its pause flag, 0.17.1): forces fade out, and start again when it carries on.
    let mut was_paused = false;
    let mut dir_test: Option<(Instant, Option<f32>, Option<f32>)> = None;
    let mut dir_test_due = false;
    let mut frozen_snap: ([u32; 4], Instant) = ([0; 4], Instant::now());
    let mut pause_flag_seen = false;
    let mut pauses = 0u32;
    let mut handling_check = Instant::now();
    let mut wheel_beyond = 0.0f32;
    // The same in degrees of rim, for the force safety.
    let mut past_deg = 0.0f32;
    let mut guard = crate::guard::Guard::default();
    let mut game_input = 0.0f32;
    // the rim's angle, degrees (right +), for the IKT model's damping and friction
    let mut rim_deg_now = 0.0f32;
    let mut xinput_checked = false;
    let mut controller_seen = false;
    let started = Instant::now();

    let mut beat = crate::beat::Beat::default();
    hurry();

    loop {
        let loop_start = Instant::now();
        beat.begin(loop_start);
        stage(&mut beat, 1);
        loops += 1;

        // Only the profile's devices are read (others cost polling time for nothing).
        if loops % 64 == 1 {
            let only: Option<std::collections::HashSet<String>> = if profile.is_empty() { None } else { Some(profile.device_guids()) };
            if let Some(sdl) = sdl.as_mut() {
                // a setup and the menu see every device (a new pedal box is not in the profile yet)
                sdl.restrict(if setup.is_some() || menu.open { None } else { only });
            }
        }
        let devices = {
            let _a = asking(Asked::Read);
            sdl.as_mut().map(|s| s.poll()).unwrap_or_default()
        };
        overlay::WHEEL.store(profile.axes.contains_key(&AxisRole::Steering) && !devices.is_empty(), Relaxed);
        if menu.open && loops % 4 == 0 {
            menu.set_devices(devices.clone());
            menu.set_lock(f32::from_bits(overlay::LOCK_DEG.load(Relaxed)));
            menu.set_car(super::carmap::current_model());
            menu.set_tandem(super::tandem::rows());
        }

        // An in-game setup: the wizard reads every device; its prompts lead on the banner, its results show as
        // messages; Space skips a step, F5 stops. When it is done the new bindings are saved.
        let mut setup_done = false;
        if let Some(wiz) = setup.as_mut() {
            let space = held_key(0x20);
            let mut lines = if space && !setup_prev_space { wiz.skip() } else { Vec::new() };
            setup_prev_space = space;
            lines.extend(wiz.feed(started.elapsed().as_secs_f64(), &devices));
            let clock = started.elapsed().as_secs_f64();
            for l in lines {
                log::line(format!("setup: {}", l.trim()));
                if l.starts_with("  ") {
                    overlay::message(l.trim().to_string(), 4.0);
                }
            }
            let (step, total) = wiz.progress();
            let asking = wiz.asking().map(|a| if total > 1 { format!("{}/{total}  {a}", step + 1) } else { a });
            // asked for on the page; at the top of the screen when the menu is closed
            overlay::status(asking.clone().filter(|_| !menu.open).map(|a| format!("SETUP {a}   (Space skips, F5 stops)")));
            menu.set_asking(asking.map(|a| (a, wiz.seconds_left(clock).map(|s| s.ceil() as u32))));
            setup_done = wiz.finished();
        }
        if setup_done {
            menu.set_asking(None);
            overlay::status(None);
            wait_up = Instant::now() + Duration::from_millis(1500);
            if let Some(wiz) = setup.take().filter(Wizard::changed) {
                let steering_before = profile.axes.get(&AxisRole::Steering).map(|b| (b.device.clone(), b.axis, b.min, b.max));
                profile = wiz.into_profile();
                let steering_after = profile.axes.get(&AxisRole::Steering).map(|b| (b.device.clone(), b.axis, b.min, b.max));
                if steering_after.is_some() && steering_after != steering_before {
                    // the force direction is checked on the wheel once it is open again (hands off for 2 s)
                    dir_test_due = true;
                    overlay::message("hands off the wheel: checking which way the force pushes", 4.0);
                }
                publish(&profile);
                save_due = Some(Instant::now());
                log::line(format!("setup: done and saved: {} axes, {} buttons, {} shifter buttons", profile.axes.len(), profile.buttons.len(), profile.shifter.len()));
            }
        }
        if loops % 32 == 1 {
            let s = &profile.settings;
            let named = |n: &str| gearbox::pad::named(n).unwrap_or(0);
            gearbox::set_pad_keys(named(&s.pad_shift_up), named(&s.pad_shift_down), named(&s.pad_clutch));
            let has_gears = profile.shifter.iter().any(|b| b.gear != crate::hshifter::MODE_BUTTON);
            gearbox::set_h_mode(if has_gears { s.h_shifter.min(2) } else { 0 });
            gearbox::set_quick_shifts(s.quick_shifts);
            gearbox::set_rev_match(s.rev_match);
            gearbox::set_auto_blip(s.auto_blip);
        }
        if loops % 64 == 0 || devices.len() != last_device_count {
            if devices.len() < last_device_count && last_device_count != usize::MAX {
                overlay::message("a wheel or pedal device disconnected (USB)", 4.0);
                log::line("a device disconnected; its axes are ignored after it comes back until they move (no phantom brake or handbrake)");
            }
            last_device_count = devices.len();
            // a device of the profile back under a new driver name (same device, new guid checksum): its bindings
            // move to it
            for want in profile.device_guids() {
                if devices.iter().any(|d| d.key.guid == want) {
                    continue;
                }
                if let Some(d) = devices.iter().find(|d| crate::sdl::loose_guid(&d.key.guid) == crate::sdl::loose_guid(&want)) {
                    let (to, name) = (d.key.guid.clone(), d.name.clone());
                    let n = profile.rekey(&want, &to);
                    log::line(format!("devices: {name} came back under a new driver name; its {n} bindings moved to it"));
                    publish(&profile);
                    save_due = Some(Instant::now() + Duration::from_millis(800));
                }
            }
            let sig = describe(&devices);
            if sig != last_devices {
                log::line(format!("devices: {}", if sig.is_empty() { "none".to_string() } else { sig.clone() }));
                last_devices = sig;
            }
            // First run with a wheel or pedals plugged in and nothing set up: say where setup is (once a run).
            if !devices.is_empty() && profile.is_empty() && !setup_hint_shown {
                setup_hint_shown = true;
                let key = &profile.settings.key_menu;
                log::line(format!("first run: wheel or pedals found but nothing set up; open the menu ({key}, or View+Start on a controller), Controls page, Everything"));
                overlay::message(format!("Wheel found: open the menu ({key}) > Controls > Everything"), 15.0);
            }
        }

        if !controller_seen && super::wingvin::hosted() && xinput::real_buttons().is_some() {
            controller_seen = true;
            log::line("controller: the first one came through WingVIn; its shift buttons, clutch button and View + Start work");
        }
        // Whether the game reads pads through XInput at all (jaxe does not when SDL3.dll sits beside it).
        if !xinput_checked && started.elapsed() > Duration::from_secs(20) {
            xinput_checked = true;
            if super::wingvin::hosted() {
                if xinput::calls() == 0 {
                    log::line("controller: WingVIn has not called the mod about controllers at all; no controller shifting and no View + Start until it does");
                } else if !controller_seen {
                    log::line("controller: WingVIn calls the mod about controllers, but none is connected yet (or its window was not in front)");
                }
            } else if xinput::calls() == 0 {
                log::line("the game side never asked XInput for a pad: the loader reads pads its own way, so a real controller's shift buttons (Manual 6's controller rules) are off; the wheel itself does not need XInput (its buttons press the game's actions). If the wheel's pedals or a rim button act as a pad of the loader's own (a car that will not move, a button that pauses), that loader reads the wheel as a pad.");
            } else {
                log::line("pads go through XInput: controller shifting is active");
            }
        }

        // Hotkeys.
        let s = &profile.settings;
        let edges = keys.edges(&[parse_key(&s.key_menu), parse_key(&s.key_mode)]);
        let mut stop_setup = edges[0];
        let mut skip_step = false;
        if edges[0] && setup.is_none() {
            menu.toggle();
            if !menu.open {
                overlay::set_menu(None);
            }
        }
        if std::mem::take(&mut restart_asked) {
            // Close the wheel's effects and open them again half a second later (a Simagic wheel refused
            // to open again at once, every other restart, until the next try 5 s later).
            log::line("force feedback: restarted by hand, letting go of the wheel");
            let_go(&mut ffb);
            direct_lost = 0;
            ffb_next_try = Instant::now() + Duration::from_millis(500);
            overlay::message("force feedback restarted", 2.0);
        }
        let mut changed = false;
        // Wheel hotkeys: wheel buttons for the mod's own functions, on the press.
        let hot_down: Vec<u8> = profile
            .hotkeys
            .iter()
            .filter(|h| devices.iter().find(|d| d.key == h.device).is_some_and(|d| crate::mapper::button_down(d, h.button)))
            .map(|h| h.what)
            .collect();
        let hot_pressed: Vec<u8> = if menu.open || setup.is_some() { Vec::new() } else { hot_down.iter().copied().filter(|w| !hot_prev.contains(w)).collect() };
        hot_prev = hot_down;
        if std::mem::take(&mut wheel_asked) || hot_pressed.contains(&crate::profile::hotkey::WHEEL) {
            wheel_on = !wheel_on;
            if let (false, Some(driver)) = (wheel_on, ffb.as_mut()) {
                driver.silence(force_flip(&profile), Instant::now());
            }
            ffb_next_try = Instant::now();
            overlay::message(if wheel_on { "wheel on" } else { "wheel off: controller" }, 2.0);
            log::line(if wheel_on { "wheel: on" } else { "wheel: off (no force, no steering, no pedals, no pad from the wheel)" });
        }
        if hot_pressed.contains(&crate::profile::hotkey::SPEED_MODE) {
            profile.settings.speed_limit = (profile.settings.speed_limit.min(2) + 1) % 3;
            changed = true;
            overlay::message(format!("speed limit: {}", ["off", "limiter", "cruise"][profile.settings.speed_limit as usize]), 1.5);
            log::line(format!("hotkey: speed limit {}", ["off", "limiter", "cruise"][profile.settings.speed_limit as usize]));
        }
        for (what, step) in [(crate::profile::hotkey::LIMIT_UP, 1i32), (crate::profile::hotkey::LIMIT_DOWN, -1)] {
            if hot_pressed.contains(&what) {
                profile.settings.limit_offset = (profile.settings.limit_offset.min(12) as i32 + step).clamp(0, 12) as u32;
                changed = true;
                overlay::message(format!("limit offset {}", crate::cruise::OFFSETS[profile.settings.limit_offset as usize]), 1.5);
                log::line(format!("hotkey: limit offset {}", crate::cruise::OFFSETS[profile.settings.limit_offset as usize]));
            }
        }
        // rain, drift tyres and the dashboard on wheel buttons; the first two and nitrous by code as well
        let typed = profile.buttons.iter().filter(|b| devices.iter().find(|d| d.key == b.device).is_some_and(|d| crate::mapper::button_down(d, b.button))).fold(0u16, |m, b| m | b.to.bit())
            | devices.iter().flat_map(crate::mapper::buttons_of).filter(|b| b.1).filter_map(|b| crate::mapper::hat_dpad_bit(b.0)).fold(0, |m, b| m | b)
            | xinput::real_buttons().unwrap_or(0);
        let cheat = codes.update(if menu.open || setup.is_some() { 0 } else { typed }, tick::now_ms());
        if hot_pressed.contains(&crate::profile::hotkey::RAIN) || cheat == Some(Cheat::Rain) {
            profile.settings.rain = !profile.settings.rain;
            changed = true;
            overlay::message(if profile.settings.rain { "rain on" } else { "rain off" }, 2.0);
        }
        if hot_pressed.contains(&crate::profile::hotkey::DRIFT) || cheat == Some(Cheat::Drift) {
            profile.settings.drift_tyres = !profile.settings.drift_tyres;
            changed = true;
            overlay::message(if profile.settings.drift_tyres { "drift tyres on" } else { "drift tyres off" }, 2.0);
        }
        if cheat == Some(Cheat::Nitrous) {
            profile.settings.nitrous_any = !profile.settings.nitrous_any;
            changed = true;
        }
        if let Some(c) = cheat {
            let s = &profile.settings;
            let (what, on) = match c {
                Cheat::Drift => ("drift tyres", s.drift_tyres),
                Cheat::Rain => ("rain", s.rain),
                Cheat::Nitrous => ("nitrous in any car", s.nitrous_any),
            };
            overlay::message(format!("CHEAT {}: {what}", if on { "ACTIVATED" } else { "OFF" }), 3.0);
            log::line(format!("cheat code: {what} {}", if on { "on" } else { "off" }));
        }
        if hot_pressed.contains(&crate::profile::hotkey::DASH) {
            profile.settings.gauge_style = (profile.settings.gauge_style + 1) % crate::tune::GAUGE_STYLES.len() as u32;
            changed = true;
            overlay::message(format!("gauge style: {}", crate::tune::GAUGE_STYLES[profile.settings.gauge_style as usize]), 1.5);
        }
        if edges[1] {
            manual_car = !manual_car;
            overlay::message(if manual_car { "car controls" } else { "on-foot controls" }, 1.5);
        }
        if changed {
            publish(&profile);
            match profile.save(&save_path) {
                Ok(()) => {
                    active = Some(save_path.clone());
                    active_mtime = modified(&active);
                }
                Err(e) => log::line(format!("could not save the profile: {e}")),
            }
        }

        let mode = match tick::VEHICLE.load(Relaxed) {
            2 => Mode::Car,
            1 => Mode::Foot,
            _ if manual_car => Mode::Car,
            _ => Mode::Foot,
        };
        if last_mode != Some(mode) {
            log::line(format!("mode: {}", if mode == Mode::Car { "driving" } else { "on foot" }));
            last_mode = Some(mode);
        }
        // The gearbox has your car but the game's natives say you are not driving it: say what they answer, every
        // 5 s, a few times a run (the first car after loading took 20-30 s to count as driven).
        if mode == Mode::Foot && gearbox::reading().driving {
            let since = *foot_with_car.get_or_insert_with(Instant::now);
            if since.elapsed() > Duration::from_secs(3) && foot_diag_logged < 8 && last_foot_diag.elapsed() >= Duration::from_secs(5) {
                last_foot_diag = Instant::now();
                foot_diag_logged += 1;
                let d: [u64; 4] = std::array::from_fn(|i| tick::DIAG[i].load(Relaxed));
                let step = match d[3] {
                    0 => "no answer yet".to_string(),
                    1 => "the game has no player ped".to_string(),
                    2 => format!("player {:#x} is using no vehicle", d[0]),
                    _ => format!(
                        "player {:#x} uses vehicle {:#x}, its driver's seat holds {}",
                        d[0],
                        d[1],
                        if d[2] == u64::MAX { "?".to_string() } else { format!("{:#x}", d[2]) }
                    ),
                };
                log::line(format!(
                    "detect: the gearbox has your car but you count as on foot for {:.0} s: {step}; game ticks {}",
                    since.elapsed().as_secs_f32(),
                    tick::TICKS.load(Relaxed)
                ));
            }
        } else {
            foot_with_car = None;
        }

        // The car's own steering lock from its drive handling (the module route), once a second while driving;
        // after a lock change it reads what was written. Then the steering lock per car (twice a second).
        let ent = if mode == Mode::Car { tick::vehicle_object() as usize } else { 0 };
        if ent == 0 {
            car_lock = None;
        } else if handling_check.elapsed() >= Duration::from_secs(1) {
            handling_check = Instant::now();
            car_lock = handling::lock_of(ent);
        }
        // Engine power and traction loss for this car.
        let this_car = if ent != 0 && super::carmap::current_model() != 0 { Some(profile.car(super::carmap::current_model())) } else { None };
        // given once the setting holds still for 0.6 s (scrolling to +400% gave the car every step between)
        let power_now = this_car.as_ref().map_or(0, |c| c.power);
        if power_asked.0 != power_now {
            power_asked = (power_now, Instant::now());
        }
        if power_now == 0 || power_asked.1.elapsed() >= Duration::from_millis(600) {
            tick::POWER_WANT.store((power_now as f32 / 100.0).to_bits(), Relaxed);
        }
        traction.tick(ent, this_car.as_ref().and_then(|c| c.traction));
        let lock_pct = profile.car(super::carmap::current_model()).lock_pct;
        if lock_tuner.tick(ent, if ent != 0 && super::carmap::current_model() != 0 { lock_pct } else { 0 }) == handling::Change::Written {
            super::carmap::remeasure_lock();
            handling_check = Instant::now() - Duration::from_secs(1);
        }
        // The lock measured on the front wheels first (what the wheels really do), then the handling data's,
        // then a stand-in until the first turn measures it.
        let lock_rad = match (super::carmap::measured_lock_deg().filter(|_| mode == Mode::Car), car_lock) {
            (Some(d), _) => d.to_radians(),
            (None, Some(l)) if mode == Mode::Car => l,
            _ => STAND_IN_LOCK_DEG.to_radians(),
        };
        overlay::LOCK_DEG.store(lock_rad.to_degrees().to_bits(), Relaxed);

        // The handover: someone drives with a controller or the keyboard. With the game's controller pressed by the
        // wheel, the game's own action values carry the wheel too: then a real controller is told by the pad writer's
        // real input, the keyboard by its keys.
        let pad_live = super::padwriter::live();
        if pad_was_live != Some(pad_live) {
            pad_was_live = Some(pad_live);
            log::line(if pad_live {
                "game controller: the game has a controller; the wheel presses it"
            } else {
                "game controller: the game has no controller right now; the wheel presses the game actions (walking, pedals, horn)"
            });
        }
        if game_focused() && [0x57u16, 0x41, 0x53, 0x44].iter().any(|&k| key_down(k)) {
            kb_at = tick::now_ms();
        }
        let away_swap = {
            let raw = read_controls(&profile, &devices);
            let mut wheel_used = raw.is_some_and(|c| c.throttle > 0.2 || c.brake > 0.2);
            let real_at = if pad_live { super::padwriter::real_at().max(kb_at) } else { super::actions::real_drive_at() };
            let real_ago = tick::now_ms().saturating_sub(real_at);
            match handed {
                None if wheel_on && mode == Mode::Car && setup.is_none() && !menu.open && real_ago < 250 => {
                    handed = Some(raw.map_or(0.0, |c| c.steer));
                    if let Some(driver) = ffb.as_mut() {
                        driver.silence(force_flip(&profile), Instant::now());
                    }
                    overlay::message("controller drives: wheel resting", 2.0);
                    log::line("handover: a controller or the keyboard drives; the wheel lets go (no steering, pedals or force)");
                }
                Some(at) => {
                    let moved = raw.is_some_and(|c| (c.steer - at).abs() > 0.03 || c.throttle > 0.2 || c.brake > 0.2);
                    if !wheel_on || mode != Mode::Car || (real_ago > 1500 && moved) {
                        handed = None;
                        ffb_next_try = Instant::now();
                        if wheel_on && mode == Mode::Car {
                            wheel_used = true;
                            overlay::message("wheel drives", 1.5);
                            log::line("handover: the wheel drives again (moved after the controller was idle 1.5 s)");
                        }
                    }
                }
                None => {}
            }
            away.step(crate::away::Seen {
                on: profile.settings.auto_away,
                wheel_here: raw.is_some(),
                in_car: mode == Mode::Car,
                away: !wheel_on || handed.is_some(),
                wheel_used: wheel_used && setup.is_none(),
                manual: gearbox::is_manual(),
            })
        };
        let wheel_live = wheel_on && handed.is_none();
        super::camera::WHEEL_DRIVING.store(wheel_live && mode == Mode::Car && setup.is_none(), Relaxed);
        // What the game sends to a controller's motors, for the log only.
        if super::rumble::installed() {
            let dt = rumble_at.elapsed().as_secs_f32().min(0.5);
            rumble_at = Instant::now();
            let scene = crate::rumble::Scene { wheel: wheel_live && mode == Mode::Car && setup.is_none(), mps: tick::forward_speed(), revs: gearbox::reading().revs, pad: xinput::real_buttons().is_some() };
            if let Some(line) = rumble_watch.step(dt, super::rumble::motors(), scene) {
                log::line(line);
            }
            if rumble_told.elapsed() >= Duration::from_secs(30) {
                rumble_told = Instant::now();
                let calls = super::rumble::take_calls();
                if let Some(line) = rumble_watch.summary(calls) {
                    log::line(line);
                }
            }
        }
        let controls = read_controls(&profile, &devices).filter(|_| setup.is_none() && wheel_live).map(|mut c| {
            // How far the rim turns to the car's lock: 1:1 steering takes the car's own lock and the steering ratio, the
            // ranges this vehicle type's range. Past it the soft lock holds the rim.
            let s = &profile.settings;
            rim_deg_now = c.steer * s.wheel_rotation as f32 / 2.0;
            let half = if s.steer_one_to_one {
                let ratio = profile.strength_and_ratio(super::carmap::current_model()).1;
                (lock_rad.to_degrees() * ratio.max(1) as f32).max(10.0)
            } else {
                profile.range(super::carmap::vehicle_kind(), super::carmap::current_model()) as f32 / 2.0
            };
            let past;
            (c.steer, past) = steer_at(rim_deg_now, half);
            wheel_beyond = if s.soft_lock { past } else { 0.0 };
            past_deg = wheel_beyond * half;
            // A jump in the wheel's own reading between two reads 8 ms apart: a sensor or USB glitch, not a hand.
            if (c.steer - game_input).abs() > if c.steer.abs() < 0.15 { 0.06 } else { 0.25 } {
                wheel_jumps += 1;
                wheel_jump_max = wheel_jump_max.max((c.steer - game_input).abs());
            }
            game_input = c.steer;
            c
        });
        // The road's speed limit (DriveLab's limiter and cruise): the wheel's own pedals shaped before they reach the
        // car, so a limiter caps the throttle and a held cruise presses it.
        let mut controls = controls;
        let mut cruise_pedals: Option<(f32, f32)> = None;
        let cruise_mode = profile.settings.speed_limit.min(2);
        let elapsed = cruise_last.elapsed().as_secs_f32();
        cruise_last = Instant::now();
        cruise_cc.offset = crate::cruise::offset_mps(profile.settings.limit_offset);
        cruise_cc.accel = profile.settings.cruise_accel.clamp(25, 600) as f32 / 100.0;
        cruise_cc.decel = profile.settings.cruise_decel.clamp(25, 600) as f32 / 100.0;
        // (still shaping the pedals with the menu open: the limiter must not let go while you change a setting)
        if cruise_mode > 0 && mode == Mode::Car && profile.settings.direct_inputs && wheel_live {
            if !roads_tried {
                roads_tried = true;
                roads = super::roads::Roads::find(super::image::base());
                if roads.is_some() {
                    log::line("speed limits: the game's road table found (DriveLab's; the limit traffic follows)");
                }
                traffic = super::traffic::Traffic::find(super::image::base());
                if traffic.is_some() {
                    log::line("cruise: the vehicle table found (DriveLab's; keeps distance to the car ahead)");
                }
            }
            if let Some(r) = roads.as_mut() {
                let since = cruise_lookup.elapsed().as_secs_f32();
                if since >= 0.1 {
                    cruise_lookup = Instant::now();
                    let ent = tick::vehicle_object() as usize;
                    let pose = super::roads::car_pose(ent);
                    let limit = pose.and_then(|(p, h)| r.limit(p, h, cruise_cc.limit));
                    cruise_cc.observe_limit(limit, since.min(0.5));
                    // the car ahead in our lane, for cruise (only cruise brakes for it)
                    lead_now = None;
                    if cruise_mode == crate::cruise::CRUISE {
                        if let (Some(t), Some((p, h)), Some(me)) = (traffic.as_mut(), pose, super::traffic::index_of(ent)) {
                            let vehicles = t.around(p);
                            if let Some(own) = vehicles.iter().find(|v| v.index == me).copied() {
                                let lane = r.lane(p, h);
                                lead_now = lead_finder.update(&own, &vehicles, lane.as_ref(), tick::forward_speed(), cruise_clock.elapsed().as_secs_f32());
                            }
                        }
                    } else {
                        lead_finder.reset();
                    }
                    if lead_now.is_some() != lead_logged {
                        lead_logged = lead_now.is_some();
                        log::line(match lead_now {
                            Some((gap, ls)) => format!("cruise: a car {gap:.0} m ahead at {:.0} mph", ls * crate::cruise::MPH),
                            None => "cruise: no car ahead".to_string(),
                        });
                    }
                }
            }
            tick::CRUISE_OWNS.store(false, Relaxed);
            if let Some(c) = controls.as_mut() {
                let speed = tick::forward_speed();
                // between the lead's readings (ten a second) its gap closes at the difference in speed
                if let Some((gap, ls)) = lead_now.as_mut() {
                    *gap = (*gap - (speed - *ls) * elapsed.min(0.2)).max(0.0);
                }
                let p = cruise_cc.update(cruise_mode, speed, c.throttle, c.brake, c.handbrake > 0.5, elapsed.min(0.2), true, lead_now);
                (c.throttle, c.brake) = crate::cruise::apply(p, c.throttle, c.brake);
                tick::CRUISE_OWNS.store(p != crate::cruise::Pedals::Untouched, Relaxed);
                cruise_pedals = Some((c.throttle, c.brake)).filter(|_| p != crate::cruise::Pedals::Untouched);
            }
            overlay::CRUISING.store(cruise_cc.engaged, Relaxed);
            let now = (cruise_cc.limit.map(|l| (l * crate::cruise::MPH).round() as i32), cruise_cc.engaged);
            if now != cruise_logged {
                if now.0 != cruise_logged.0 {
                    log::line(match now.0 {
                        Some(mph) => format!("speed limit: {mph} mph here ({} km/h)", (cruise_cc.limit.unwrap_or(0.0) * 3.6).round()),
                        None => "speed limit: off the roads".to_string(),
                    });
                }
                if now.1 != cruise_logged.1 {
                    overlay::message(if now.1 { format!("cruise {} mph", now.0.unwrap_or(0)) } else { "cruise off".to_string() }, 1.5);
                    log::line(if now.1 { "cruise: holding the limit" } else { "cruise: off (brake, handbrake or slow)" });
                }
                cruise_logged = now;
            }
        } else if cruise_cc.limit.is_some() || cruise_cc.engaged || tick::CRUISE_OWNS.load(Relaxed) {
            tick::CRUISE_OWNS.store(false, Relaxed);
            overlay::CRUISING.store(false, Relaxed);
            cruise_cc.reset();
            cruise_logged = (None, false);
        }
        // Slow motion: one press on, the next off.
        let s = &profile.settings;
        let in_car = setup.is_none() && mode == Mode::Car && wheel_on;
        let slow = in_car && !menu.open && crate::actions::held(&profile, &devices).contains(&crate::actions::SLOW_ID);
        if slow && !slow_prev && !s.slow_motion {
            overlay::message("the slow motion button is off: switch it on in the menu, Camera & slow-mo page", 3.0);
        }
        slow_prev = slow;
        if super::drift::gave_up() {
            slow_switch.off();
        }
        super::drift::want(slow_switch.step(slow, in_car && s.slow_motion), s.slow_percent);
        // The cameras, and the way back out of first person.
        super::camera::DRIFT_SHARE.store(if s.drift_camera { s.drift_camera_share.clamp(1, 100) } else { 0 }, Relaxed);
        super::first_person::STRENGTH.store(s.moving_first_person.min(150), Relaxed);
        camera_switch.step(mode == Mode::Car, game_focused(), tick::now_ms());
        // The handbrake by how far it is pulled (with the pedals written straight into the car).
        let by_pull = if s.direct_inputs { s.handbrake_pull.min(300) } else { 0 };
        let lever = controls.map_or(0.0, |c| c.handbrake);
        super::carmap::LEVER.store(lever.to_bits(), Relaxed);
        let told = handbrake.tick(ent, by_pull, lever);
        if let Some(c) = controls.as_mut() {
            c.handbrake = told;
        }
        if let Some(c) = controls {
            tick::CTRL[0].store(c.steer.to_bits(), Relaxed);
            tick::CTRL[1].store(c.throttle.to_bits(), Relaxed);
            tick::CTRL[2].store(c.brake.to_bits(), Relaxed);
            tick::CTRL[3].store(c.handbrake.to_bits(), Relaxed);
            tick::CTRL_STAMP.store(tick::now_ms(), Relaxed);
        }
        // Steering at the game's last step: straight from here, while the pedals of this wheel reach the car too.
        let now_ms = tick::now_ms();
        if game_drives_look.elapsed() >= Duration::from_millis(50) {
            game_drives_look = Instant::now();
            let asked = profile.settings.raw_steering || profile.settings.cabin_wheel;
            let driving = asked && mode == Mode::Car && tick::my_car() != 0;
            game_drives.look(if driving { super::steer::PLAYER_COMP.load(Relaxed) } else { 0 }, now_ms);
        }
        let last_step_wanted = profile.settings.raw_steering && super::last_step::INSTALLED.load(Relaxed);
        let last_step_on = last_step_wanted && mode == Mode::Car && tick::DIRECT_ACTIVE.load(Relaxed) && super::carmap::vehicle_kind() == 1 && !game_drives.on();
        let cabin_on = profile.settings.cabin_wheel && super::cabin_wheel::INSTALLED.load(Relaxed) && mode == Mode::Car && !game_drives.on();
        cabin_wheel.step(tick::my_car(), controls.filter(|_| cabin_on).map(|_| -tick::left_positive(rim_deg_now)), now_ms);
        super::driver_hands::want(profile.settings.hands_slide && cabin_on);
        last_step.step(tick::my_car() as usize, controls.filter(|_| last_step_on).map(|c| tick::left_positive(c.steer)), now_ms);

        stage(&mut beat, 2);
        super::watchdog::DRIVING.store(mode == Mode::Car, Relaxed);
        // The car map (DriveLab's): the wheels, the gearbox and the front tyres for the force feedback, read only.
        car_probe.tick(if mode == Mode::Car { tick::vehicle_object() as usize } else { 0 }, tick::forward_speed());

        // Reverse: stop and hold the brake (the "reverse on brake" switch is gone; off, it left manual cars
        // unable to back up).
        gearbox::set_auto_reverse(true);

        // The gearbox: throttle (to find the player's car), clutch pedal, paddles.
        // the paddles are paddles (no longer the pad's B and X)
        let paddle_held = |up: bool| {
            profile.paddles.iter().filter(|b| b.up == up).any(|b| devices.iter().find(|d| d.key == b.device).is_some_and(|d| crate::mapper::button_down(d, b.button)))
        };
        let direct_paddles = profile.settings.paddles_direct && gearbox::is_installed() && mode == Mode::Car;
        if mode == Mode::Car {
            gearbox::set_wheel_throttle(controls.map_or(0.0, |c| c.throttle));
            let clutch = profile
                .axes
                .get(&AxisRole::Clutch)
                .and_then(|b| devices.iter().find(|d| d.key == b.device).and_then(|d| d.axes.get(usize::from(b.axis)).map(|&raw| b.value(AxisRole::Clutch, raw))));
            let bite = profile.settings.clutch_bite.min(80) as f32 / 100.0;
            let (clutch_down, clutch_share) = clutch_pedal.step(clutch.unwrap_or(0.0), profile.settings.clutch_threshold, bite);
            gearbox::set_wheel_clutch(clutch_down);
            gearbox::set_wheel_clutch_share(clutch_share);
            if bite > 0.0 && gearbox::is_manual() {
                let look = crate::clutch::Look { share: clutch_share, down: clutch_down, rpm: gearbox::reading().rpm, speed: tick::forward_speed() };
                if let Some(line) = clutch_releases.step(clutch_at.elapsed().as_secs_f32(), look) {
                    log::line(line);
                }
            }
            clutch_at = Instant::now();
            gearbox::set_wheel_brake(controls.map_or(0.0, |c| c.brake));
            // The H-shifter: the held gear button is the gear, none is neutral; the mode button cycles
            // automatic, H, H with clutch, manual with the paddles.
            let held = |b: &crate::profile::GearButton| {
                devices.iter().find(|d| d.key == b.device).and_then(|d| d.buttons.get(usize::from(b.button)).copied()).unwrap_or(false)
            };
            let lever = crate::hshifter::position(profile.shifter.iter().filter(|b| held(b)).map(|b| b.gear));
            let no_clutch_pedal = !profile.axes.contains_key(&AxisRole::Clutch);
            // Automatic while a controller or the keyboard drives, and back.
            match away_swap {
                Some(false) => {
                    away_paddles = lead.paddles;
                    gearbox::set_manual(false);
                    overlay::message("automatic gearbox while the wheel rests", 2.0);
                    log::line("gearbox: automatic, because something else drives now (Automatic off the wheel)");
                }
                Some(true) => {
                    // As it was left: the paddles pick the gear, or the lever's gear is in. It went in with the clutch
                    // before, so it needs none now; without this the car stood in neutral until a clutch press.
                    if away_paddles && gearbox::h_mode() > 0 {
                        lead = crate::hshifter::Lead::default();
                        lead.pulled(lever);
                        gearbox::set_paddles_lead(true);
                    } else if gearbox::h_mode() > 0 {
                        h_state = crate::hshifter::State::in_gear(lever);
                        h_session = Some(tick::vehicle_handle());
                        gearbox::set_h_command(h_state.command_word());
                    }
                    gearbox::set_manual(true);
                    overlay::message("manual gearbox", 2.0);
                    log::line("gearbox: manual again (Automatic off the wheel)");
                }
                None => {}
            }
            if direct_paddles && !menu.open {
                match paddles.update(paddle_held(true), paddle_held(false), tick::now_ms()) {
                    Some(pull @ (Paddle::Up | Paddle::Down)) => {
                        if gearbox::can_shift() {
                            if gearbox::h_mode() > 0 && lead.pulled(lever) {
                                gearbox::set_paddles_lead(true);
                                log::line("gearbox: the paddles pick the gear now (until the shifter is moved)");
                            }
                            gearbox::shift(if pull == Paddle::Up { 1 } else { -1 });
                        } else if gearbox::is_manual() {
                            log::line("gearbox: paddle pulled, but your car's gearbox is not found yet: no shift");
                        }
                    }
                    Some(Paddle::Switch) => {
                        let on = !gearbox::is_manual();
                        // Switched on with the paddles: the car keeps its gear and the paddles shift, instead of
                        // dropping into the lever's neutral.
                        if on && gearbox::h_mode() > 0 && lead.pulled(lever) {
                            gearbox::set_paddles_lead(true);
                            log::line("gearbox: the paddles pick the gear now (until the shifter is moved)");
                        }
                        gearbox::set_manual(on);
                        overlay::message(if on { "manual gearbox" } else { "automatic gearbox" }, 2.0);
                    }
                    None => {}
                }
            }
            let mode_down = profile.shifter.iter().any(|b| b.gear == crate::hshifter::MODE_BUTTON && held(b));
            if mode_down && !h_mode_prev && !menu.open {
                let (manual, h) = crate::hshifter::next_mode(gearbox::is_manual(), profile.settings.h_shifter);
                gearbox::set_manual(manual);
                profile.settings.h_shifter = h;
                gearbox::set_h_mode(h);
                lead = crate::hshifter::Lead::default();
                publish(&profile);
                save_due = Some(Instant::now() + Duration::from_millis(800));
                let name = crate::hshifter::mode_name(manual, h);
                if manual && h == crate::hshifter::WITH_CLUTCH && no_clutch_pedal {
                    overlay::message(format!("{name}: no clutch pedal is set up"), 4.0);
                    log::line(format!("gearbox: shift mode {name}, but no clutch pedal is set up: the shifter's gears stay in neutral, the paddles shift"));
                } else if manual && h == crate::hshifter::PADDLES && (profile.paddles.is_empty() || !profile.settings.paddles_direct) {
                    let why = if profile.paddles.is_empty() { "no paddles are set up" } else { "Paddles shift directly is off (Gearbox page)" };
                    overlay::message(format!("{name}: {why}"), 4.0);
                    log::line(format!("gearbox: shift mode {name}, but {why}"));
                } else {
                    overlay::message(name, 2.0);
                    log::line(format!("gearbox: shift mode {name}"));
                }
            }
            h_mode_prev = mode_down;
            let h_mode=gearbox::h_mode();
            let session=(h_mode>0 && gearbox::is_manual()).then(tick::vehicle_handle);
            // Don't carry an outstanding clutch cycle or an old gear to another vehicle or out of H mode.
            if session!=h_session {
                h_state=crate::hshifter::State::default();
                h_session=session;
            }
            if session.is_none() {
                lead=crate::hshifter::Lead::default();
            }
            // A shifter that is unplugged has not been moved.
            let lever_here=profile.shifter.iter().any(|b| b.gear!=crate::hshifter::MODE_BUTTON && devices.iter().any(|d| d.key==b.device));
            if lever_here && lead.lever_moved(lever) {
                log::line("gearbox: the shifter was moved: it picks the gear again");
            }
            if session.is_some() && lead.paddles {
                h_state=crate::hshifter::State::default();
                gearbox::set_h_command(h_state.command_word());
            } else if session.is_some() {
                let pos=lever;
                let was_blocked=h_state.blocked;
                let was_clutch=h_state.clutch_cycle;
                // out of gear, a gear whose revs fit goes in without the clutch
                let revs=pos.filter(|g| h_mode==crate::hshifter::WITH_CLUTCH && *g>0 && h_state.engaged.is_none()).and_then(gearbox::revs_for);
                let matched=revs.is_some_and(|r| crate::shift::revs_fit(r.now,r.need,r.top));
                let changed=h_state.step(pos,h_mode==crate::hshifter::WITH_CLUTCH && !matched,gearbox::clutch_pressed());
                gearbox::set_h_command(h_state.command_word());
                if changed {
                    if h_state.blocked && !was_blocked {
                        overlay::message(if no_clutch_pedal {"no clutch pedal is set up"} else {"clutch!"},if no_clutch_pedal {3.0} else {1.0});
                        let why=revs.map_or(String::new(),|r| format!(" (or the revs fit: {:.0} rpm now, the gear needs {:.0})",r.now,r.need));
                        log::line(format!("gearbox: H {} without the clutch: neutral until a clutch cycle completes{why}",crate::hshifter::gear_name(pos.unwrap_or(0))));
                    } else if let Some(g)=h_state.engaged {
                        let how=match revs.filter(|_| matched && !was_clutch) {
                            Some(r) => format!(" without the clutch, revs matched: {:.0} rpm, the gear needs {:.0}",r.now,r.need),
                            None if was_clutch => " committed on clutch release".into(),
                            None => String::new(),
                        };
                        log::line(format!("gearbox: H {}{how}",crate::hshifter::gear_name(g)));
                    } else {
                        log::line(if was_clutch {"gearbox: H neutral committed on clutch release"} else {"gearbox: H neutral"});
                    }
                }
            } else {
                gearbox::set_h_command(h_state.command_word());
            }
            // after the command, so the lever's gear is there when it takes over
            gearbox::set_paddles_lead(lead.paddles);
        } else {
            gearbox::set_wheel_throttle(0.0);
            gearbox::set_wheel_clutch(false);
            gearbox::set_wheel_clutch_share(1.0);
            gearbox::set_wheel_brake(0.0);
            clutch_pedal = crate::clutch::Pedal::default();
            h_state=crate::hshifter::State::default();
            h_session=None;
            gearbox::set_h_command(h_state.command_word());
            paddles = Paddles::default();
        }

        // The wheel's pad: never the clutch as LB (the gearbox takes the pedal directly), never the paddles in a car
        // when they shift directly.
        // (nothing reaches the game from the wheel while a setup binds it)
        let direct = tick::DIRECT_ACTIVE.load(Relaxed);
        let wheel_pad = build_pad(&profile, &devices, mode, direct).filter(|_| setup.is_none() && wheel_on).map(|mut p| {
            // H-shifter in R: the pedals on the controller swap too (the throttle is the game's reverse, its
            // left trigger; the brake its right). The direct throttle was already backward, but the throttle pedal also
            // pressed the right trigger, "accelerate", which the game took as braking while rolling back: the fronts
            // locked.
            if mode == Mode::Car && gearbox::h_reverse() == Some(true) {
                std::mem::swap(&mut p.left_trigger, &mut p.right_trigger);
            }
            // steering through the controller (Direct inputs off, or not up yet) follows the range or 1:1 too: the soft
            // lock held the rim at the range while the stick was still counted over the whole rim
            if mode == Mode::Car && !direct {
                if let Some(c) = &controls {
                    p.lx = crate::pad::stick(c.steer);
                }
            }
            // the paddles when they do not shift (on foot, in menus, or "Paddles shift directly" off): the pad's B and X,
            // as they always were
            if !direct_paddles {
                if paddle_held(true) {
                    p.set(PadButton::B);
                }
                if paddle_held(false) {
                    p.set(PadButton::X);
                }
            }
            // handed over to a controller: the rim's buttons still work, the pedals and sticks rest
            if handed.is_some() {
                p = crate::pad::Pad { buttons: p.buttons, ..crate::pad::Pad::default() };
            }
            // the pad's pedal triggers follow the limiter or cruise too (they stay on the pad for Manual 6)
            if let Some((t, b)) = cruise_pedals {
                p.right_trigger = crate::pad::trigger(t);
                p.left_trigger = crate::pad::trigger(b);
            }
            p
        });

        // The tuning menu: the wheel's hat and buttons, a controller's D-pad and buttons, or the arrows and Enter.
        // A controller opens and closes it with View + Start.
        let real = xinput::real_buttons().unwrap_or(0);
        let combo = real & 0x0030 == 0x0030;
        if combo && !menu_prev_combo {
            menu.toggle();
            log::line(if menu.open { "menu: opened with the controller (View + Start)" } else { "menu: closed with the controller (View + Start)" });
            if !menu.open {
                overlay::set_menu(None);
            }
        }
        menu_prev_combo = combo;
        // The game's side of it: nothing while setting up, only driving while the menu is open; and a moment longer, so the
        // press that ended it is not the game's too.
        let block = if setup.is_some() { Block::All } else if menu.open { Block::Menu } else { Block::None };
        if block > Block::None {
            block_until = Instant::now() + Duration::from_millis(250);
        }
        super::actions::set_block(if block == Block::None && Instant::now() < block_until { Block::Menu } else { block });
        super::keyboard::set_capture(menu.open || setup.is_some());
        let any_down = devices.iter().any(|d| crate::mapper::buttons_of(d).iter().any(|b| b.1)) || real != 0;
        if !any_down {
            wait_up = Instant::now();
        }
        if setup.is_some() {
            for c in overlay::take_clicks() {
                skip_step |= c == overlay::Click::Skip;
                stop_setup |= c == overlay::Click::Stop;
            }
            stop_setup |= held_key(0x1B);
            if menu.open {
                overlay::set_menu(Some(menu.view(&profile)));
            }
            menu_prev_select = true;
        } else if menu.open {
            let buttons = if Instant::now() < wait_up { 0 } else { wheel_pad.map_or(0, |p| p.buttons) | real };
            let k = held_key;
            let bit = |b: PadButton| buttons & b.bit() != 0;
            let dir = if bit(PadButton::DpadUp) || k(0x26) {
                Some(Nav::Up)
            } else if bit(PadButton::DpadDown) || k(0x28) {
                Some(Nav::Down)
            } else if bit(PadButton::DpadLeft) || k(0x25) {
                Some(Nav::Left)
            } else if bit(PadButton::DpadRight) || k(0x27) {
                Some(Nav::Right)
            } else {
                None
            };
            // A press acts at once; held, it repeats after 0.4 s every 0.08 s.
            let fire = match (dir, menu_held.0) {
                (Some(d), Some(h)) if d == h => {
                    if menu_held.1.elapsed() >= Duration::from_millis(400) {
                        menu_held.1 = Instant::now() - Duration::from_millis(320);
                        Some(d)
                    } else {
                        None
                    }
                }
                (Some(d), _) => {
                    menu_held = (Some(d), Instant::now());
                    Some(d)
                }
                (None, _) => {
                    menu_held.0 = None;
                    None
                }
            };
            let select = bit(PadButton::A) || k(0x0D);
            let mut nav = fire;
            if select && !menu_prev_select {
                nav = Some(Nav::Select);
            }
            menu_prev_select = select;
            let clear = bit(PadButton::X) || k(0x2E);
            if clear && !menu_prev_clear {
                nav = Some(Nav::Clear);
            }
            menu_prev_clear = clear;
            // Start, Back or Esc close it (not while View + Start, the combo, is still held from opening it). Backspace or a
            // controller's B or the rim's B go back: out of a page, then closed.
            let close = !combo && (bit(PadButton::Start) || bit(PadButton::Back) || k(0x1B));
            if close && !menu_prev_close {
                menu.open = false;
                overlay::set_menu(None);
            }
            menu_prev_close = close;
            let back = real & PadButton::B.bit() != 0 || bit(PadButton::B) || k(0x08);
            if back && !menu_prev_back && menu.open && menu.back() {
                overlay::set_menu(None);
            }
            menu_prev_back = back;
            // Mouse clicks on the menu act like presses.
            let mut outs = Vec::new();
            for c in overlay::take_clicks() {
                match c {
                    overlay::Click::Page(i) => menu.go_page(i),
                    overlay::Click::Row(i, f) => outs.push(menu.click(&mut profile, i, f)),
                    overlay::Click::Clear(i) => outs.push(menu.click_clear(&mut profile, i)),
                    overlay::Click::Skip | overlay::Click::Stop => {}
                    overlay::Click::Gauge(at) => outs.push(crate::tune::move_gauge(&mut profile.settings, at)),
                    overlay::Click::Scroll(d) => {
                        for _ in 0..d.unsigned_abs() {
                            outs.push(menu.nav(&mut profile, if d > 0 { Nav::Down } else { Nav::Up }));
                        }
                    }
                }
            }
            if let Some(n) = nav.filter(|_| menu.open) {
                outs.push(menu.nav(&mut profile, n));
            }
            for out in outs {
                if !menu.open {
                    break;
                }
                if out.changed {
                    publish(&profile);
                    save_due = Some(Instant::now() + Duration::from_millis(800));
                }
                let Some(a) = out.action else { continue };
                let existing = || Some(profile.clone());
                let wizard = match a {
                    Action::Tandem(a) => {
                        super::tandem::ask(a);
                        continue;
                    }
                    Action::PageReset(page, n) => {
                        overlay::message(format!("{page}: back to default"), 2.5);
                        log::line(format!("menu: {page} put back to default, {n} settings changed"));
                        continue;
                    }
                    Action::RepairTyres => {
                        super::tyre_heat::repair();
                        continue;
                    }
                    Action::Gearbox => {
                        let on = !gearbox::is_manual();
                        gearbox::set_manual(on);
                        overlay::message(if on { "manual gearbox" } else { "automatic gearbox" }, 2.0);
                        continue;
                    }
                    Action::WheelOnOff => {
                        wheel_asked = true;
                        continue;
                    }
                    Action::RestartForce => {
                        restart_asked = true;
                        continue;
                    }
                    Action::RecordForce => {
                        if ffb.is_none() || !wheel_live {
                            overlay::message("no recording: the wheel has no force right now", 3.0);
                        } else if force_rec.start() {
                            overlay::message(format!("recording the force in {:.0} seconds: close the menu and drive", crate::force_rec::WAIT), 4.5);
                        }
                        continue;
                    }
                    Action::SetupAll => Wizard::new(false, existing()),
                    Action::SetupSteering => Wizard::axes(&[AxisRole::Steering], existing()),
                    Action::SetupPedals => Wizard::axes(&[AxisRole::Throttle, AxisRole::Brake, AxisRole::Clutch, AxisRole::Handbrake], existing()),
                    Action::SetupButtons => Wizard::buttons(existing()),
                    Action::SetupShifter => Wizard::shifter(existing()),
                    Action::One(slot) => Wizard::one(existing(), slot),
                };
                // The page stays open and leads; nothing reaches the game until it is done.
                setup = Some(wizard);
                log::line(format!("setup: {a:?} started"));
            }
            if menu.open {
                menu.set_now(crate::tune::Now { wheel_on, manual: gearbox::is_manual() });
                overlay::set_menu(Some(menu.view(&profile)));
            }
        } else {
            menu_prev_close = true;
            menu_prev_back = true;
            menu_prev_clear = true;
            let _ = overlay::take_clicks();
        }
        if skip_step {
            if let Some(wiz) = setup.as_mut() {
                for l in wiz.skip() {
                    log::line(format!("setup: {}", l.trim()));
                }
            }
        }
        if stop_setup && setup.take().is_some() {
            menu.set_asking(None);
            overlay::status(None);
            overlay::message("setup stopped (nothing saved)", 3.0);
            log::line("setup: stopped, nothing saved");
            (wait_up, menu_prev_close) = (Instant::now() + Duration::from_millis(1500), true);
        }

        // The wheel's controller state, pressed as the game's own actions (no XInput pad any more).
        // Consume physical edges even when the menu is open or the player is on foot.
        // A button held while exiting setup must not unexpectedly start/stop the engine.
        let cabin_held = crate::actions::held(&profile, &devices);
        let cabin_edges = crate::actions::native_presses(&cabin_held, &mut cabin_prev) & crate::actions::CABIN_MASK;
        let cabin_active = !menu.open && setup.is_none() && wheel_on && mode == Mode::Car && game_focused();
        super::cabin::set_input_active(cabin_active);
        super::cabin::set_gas(crate::mapper::read_axis(&profile, &devices, AxisRole::Throttle).unwrap_or(0.0));
        if cabin_active && cabin_edges != 0 {
            let brake = crate::mapper::read_axis(&profile, &devices, AxisRole::Brake).unwrap_or(0.0);
            let clutch = crate::mapper::read_axis(&profile, &devices, AxisRole::Clutch).unwrap_or(0.0);
            super::cabin::enqueue(cabin_edges, brake, clutch);
        }
        // Only direct/pad drive input is gated; buttons and accessory actions remain available.
        match wheel_pad {
            Some(mut pad) => {
                if mode == Mode::Car && super::cabin::blocks_drive() {
                    let reverse = gearbox::h_reverse() == Some(true);
                    if reverse { pad.left_trigger = 0; } else { pad.right_trigger = 0; }
                    // At rest either trigger may start/reverse a vehicle. Physical pedal state above is unchanged.
                    if tick::forward_speed().abs() < 0.8 { pad.left_trigger = 0; pad.right_trigger = 0; }
                }
                // LB is the clutch in a manual car (Manual 6's rule), never the game's LB
                if mode == Mode::Car && gearbox::is_installed() && gearbox::is_manual() {
                    pad.buttons &= !PadButton::LeftShoulder.bit();
                }
                // what was held when the menu closed stays with the menu until it is let go
                if menu.open {
                    kept_back = pad.buttons;
                    pad.buttons = 0;
                } else {
                    kept_back &= pad.buttons;
                    pad.buttons &= !kept_back;
                }
                // walking with a controller or the keyboard: the wheel's stick lets go
                let walk_at = if pad_live { super::padwriter::real_at().max(kb_at) } else { super::actions::real_walk_at() };
                if mode == Mode::Foot && tick::now_ms().saturating_sub(walk_at) < 1500 {
                    pad.lx = 0;
                    pad.ly = 0;
                }
                // car buttons: in a car the rim button is its car control, not its pad button; on foot it is the pad's
                let held = if menu.open || mode != Mode::Car { Vec::new() } else { crate::actions::held(&profile, &devices) };
                if mode == Mode::Car {
                    pad.buttons &= !crate::actions::car_mask(&profile, &devices);
                    pad.buttons |= presets.bits(&held, Instant::now());
                } else {
                    presets.bits(&[], Instant::now());
                }
                let natives = crate::actions::native_presses(&held, &mut native_prev) & !crate::actions::CABIN_MASK;
                if natives & crate::actions::CAMERA != 0 {
                    let (drift, name) = camera_switch.press(profile.settings.drift_camera, tick::now_ms());
                    if drift != profile.settings.drift_camera {
                        profile.settings.drift_camera = drift;
                        publish(&profile);
                        save_due = Some(Instant::now() + Duration::from_millis(800));
                    }
                    overlay::message(name, 1.5);
                    log::line(format!("camera button: {name}"));
                }
                if natives & crate::actions::REPAIR != 0 {
                    super::tyre_heat::repair();
                }
                let natives = natives & !(crate::actions::CAMERA | crate::actions::REPAIR);
                if natives != 0 {
                    super::carfx::press(natives);
                }
                let rows = crate::actions::rows_of(&held);
                if pad_live {
                    // the game's controller takes it all as a controller's; the horn stays a game action
                    super::padwriter::set(Some(&pad));
                    super::actions::set_wanted(&crate::actions::with_held(Vec::new(), &rows));
                } else {
                    super::padwriter::set(None);
                    super::actions::set_wanted(&crate::actions::with_held(crate::actions::from_pad(&pad, mode), &rows));
                }
            }
            None => {
                super::padwriter::set(None);
                super::actions::set_wanted(&[]);
            }
        }

        // Force feedback.
        stage(&mut beat, 3);
        // The game closing: its window goes first, then the process ends without a word to this thread. Stop the
        // forces the moment the window is gone (after it was there once), and open none again.
        if (CLOSING.load(Relaxed) && !game_closing) || window_check.elapsed() >= Duration::from_millis(100) {
            window_check = Instant::now();
            let has = game_has_window();
            window_seen |= has;
            if has && !window_watched {
                window_watched = watch_game_window();
                if window_watched {
                    log::line("the game's window is watched: forces stop the moment it closes");
                }
            }
            // a close that did not happen (the game asked "quit?" and stayed): forces back after 3 s
            if game_closing && has && closing_at.elapsed() > Duration::from_secs(3) {
                game_closing = false;
                CLOSING.store(false, Relaxed);
                FORCES_STOPPED.store(false, Relaxed);
                ffb_next_try = Instant::now();
                log::line("the game's window is still there: forces back on");
            }
            if (window_seen && !has || CLOSING.load(Relaxed)) && !game_closing {
                closing_at = Instant::now();
                game_closing = true;
                if let Some(driver) = ffb.as_mut() {
                    driver.silence(force_flip(&profile), Instant::now());
                }
                let_go(&mut ffb);
                FORCES_STOPPED.store(true, Relaxed);
                log::line("the game's window closed: forces stopped (the game is exiting)");
            }
        }
        let ffb_device = profile.axes.get(&AxisRole::Steering).map(|b| &b.device).filter(|k| devices.iter().any(|d| &d.key == *k)).cloned();
        if profile.settings.ffb && wheel_live && !game_closing && ffb.is_none() && Instant::now() >= ffb_next_try {
            if let (Some(key), Some(sdl)) = (&ffb_device, sdl.as_mut()) {
                match open_force(sdl, key, force_flip(&profile), direct_lost < 3) {
                    Ok((driver, text)) => {
                        log::line(text);
                        ffb = Some(driver);
                        resting = false;
                        guard.restart();
                        ffb_tries = 0;
                        ffb_last_step = Instant::now();
                    }
                    Err(e) => {
                        ffb_tries += 1;
                        if ffb_tries == 1 || ffb_tries % 12 == 0 {
                            log::line(format!("force feedback unavailable: {e} (is the wheel's software running with force feedback on: Pit House, G HUB, Fanalab...?)"));
                        }
                        ffb_next_try = Instant::now() + Duration::from_secs(if ffb_tries == 1 { 1 } else { 5 });
                    }
                }
            }
        }
        // The wheel drives again after a rest: the same open wheel, every effect started again.
        if let Some(driver) = ffb.as_mut().filter(|_| resting && wheel_live) {
            resting = false;
            guard.restart();
            ffb_last_step = Instant::now();
            match driver.wake(ffb_last_step) {
                Some(text) => log::line(text),
                None => {
                    log::line("force feedback: the wheel started nothing after its rest; opening it again");
                    let_go(&mut ffb);
                    ffb_next_try = Instant::now() + Duration::from_millis(500);
                }
            }
        }
        if let Some(driver) = ffb.as_mut() {
            if !profile.settings.ffb || ffb_device.is_none() || driver.lost() {
                if driver.lost() {
                    log::line(format!("force feedback device stopped answering ({}); reopening", driver.way()));
                    direct_lost += u32::from(driver.way() == "DirectInput");
                    ffb_next_try = Instant::now() + Duration::from_secs(3);
                }
                let_go(&mut ffb);
            } else if !wheel_live {
                // A controller or the keyboard drives, or the wheel is switched off: limp, but still open.
                if !resting {
                    resting = true;
                    overlay::FORCE.store(0f32.to_bits(), Relaxed);
                    meter = Default::default();
                    overlay::set_meter(Default::default());
                    log::line("force feedback: the wheel rests without force and stays open");
                }
                stage(&mut beat, 4);
                driver.rest(force_flip(&profile), Instant::now());
            } else {
                // Back in front, or the game answering again after a pause or a menu: start every effect again (the
                // wheel's driver may have stopped them). Otherwise look at one of the four every 250 ms, and restart any it stopped.
                let mut wake = false;
                if focus.0.elapsed() >= Duration::from_millis(200) {
                    let now_focus = game_focused();
                    wake |= now_focus && !focus.1;
                    if now_focus != focus.1 {
                        // say why the force stopped (a log ended with the wheel gone slack and no reason)
                        log::line(if now_focus {
                            "game window back in front".to_string()
                        } else {
                            format!("game window not in front (forces stay on); in front now: {}", foreground_owner())
                        });
                    }
                    focus = (Instant::now(), now_focus);
                }
                let fresh = tick::telemetry().is_some_and(|(_, age)| age < crate::ffb::STALE_AFTER);
                wake |= fresh && !telemetry_fresh;
                // forces stop when the car's own motion stops updating (the game really paused, a menu,
                // a loading screen), not on the pause flag or window focus alone: vodka set both while the game kept
                // running (no menu, no other window on screen) and the wheel went slack mid-drive. Moving and every
                // reading bit-for-bit the same for 0.4 s = frozen; a parked car (all near 0) is not counted.
                let snap: [u32; 4] = std::array::from_fn(|i| tick::TELEM[i].load(Relaxed));
                if snap != frozen_snap.0 {
                    frozen_snap = (snap, Instant::now());
                }
                let moving_snap = f32::from_bits(snap[0]).abs() + f32::from_bits(snap[1]).abs() > 0.3;
                let paused = fresh && moving_snap && frozen_snap.1.elapsed() >= Duration::from_millis(400);
                let flag = super::carmap::paused();
                if flag != pause_flag_seen {
                    log::line(if flag { "the game's pause flag is on (forces stay on while the car keeps moving)" } else { "the game's pause flag is off" });
                    pause_flag_seen = flag;
                }
                if paused && !was_paused {
                    pauses += 1;
                    log::line("the car's motion stopped updating (game paused or a menu): forces fade out until it moves again");
                } else if was_paused && !paused {
                    log::line("the car's motion is updating again: forces back");
                }
                wake |= was_paused && !paused;
                was_paused = paused;
                telemetry_fresh = fresh;
                if wake || ffb_alive_check.elapsed() >= Duration::from_millis(250) {
                    ffb_alive_check = Instant::now();
                    let n = if wake { driver.keep_alive(true, Instant::now()) } else { driver.check_one(Instant::now()) };
                    if n > 0 && !wake {
                        log::line(format!("force feedback: the wheel had stopped {n} effect(s); started again"));
                    }
                }
                let now_i = Instant::now();
                let dt = now_i.saturating_duration_since(ffb_last_step).as_secs_f32();
                ffb_last_step = now_i;
                let motion = if !paused {
                    // (with the front tyres as the car map has them, read on this thread every 8 ms: through the game's
                    // script tick they came 20 to 28 times a second, up to 130 ms old, and the force lagged the car)
                    tick::telemetry()
                } else {
                    None
                };
                // The game's steering input is right-positive here; the model's wheel sign is the same.
                let wheel = Wheel { input: game_input, lock_rad, beyond: wheel_beyond };
                let v3_strength;
                let mut forces = {
                    let mut v3t = crate::ffb3::V3Tuning::from_settings(&profile.settings);
                    v3t.strength = (v3t.strength * profile.strength_and_ratio(super::carmap::current_model()).0).min(1.0);
                    v3_strength = v3t.strength;
                    if let Some(m) = super::carmap::current_mass() {
                        v3t.mass = m;
                    }
                    // the grip peak from the game's own tyre curve; until read, no understeer fade (the game's force
                    // already falls past its peak; a guessed peak made the force jump 25% to 100% through drifts)
                    (v3t.slip_peak, v3t.fade_share) = grip_ease.step(dt, super::carmap::cars_entered(), super::carmap::tyre_peak_slip());
                    let f = ffb_v3.step(dt, motion, wheel, rim_deg_now, &v3t);
                    let p = ffb_v3.parts;
                    nose_range = (nose_range.0.min(p.nose), nose_range.1.max(p.nose));
                    if motion.is_some_and(|(t, _)| t.speed_fwd.abs() > 1.0) {
                        let v = [p.rack, p.viscous, p.resist, p.scrub, p.collision, p.total];
                        for i in 0..v.len() {
                            v3_sum[i] += v[i].abs();
                            v3_peak[i] = v3_peak[i].max(v[i].abs());
                        }
                        v3_steps += 1;
                        v3_lat_peak = v3_lat_peak.max(p.front_lat.abs());
                        v3_us_min = v3_us_min.min(p.understeer);
                        v3_tyre_steps += u32::from(p.from_tyres);
                        // (straight ahead there is nothing to weigh: a corner starts at a fifth of the grip peak)
                        if p.slip > 0.2 && motion.is_some_and(|(t, _)| t.speed_fwd.abs() > 5.0) {
                            let g = &mut rack_by_grip[usize::from(p.slip >= 1.0)];
                            *g = (g.0 + p.rack.abs(), g.1 + 1);
                        }
                        if f.constant.abs() >= 0.999 {
                            v3_clipped += 1;
                        }
                    }
                    f
                };
                // Flat tyres and bare rims on top; on its roof the car has little to say.
                if let Some((t, _)) = motion {
                    let rough = t.tyres.and_then(|t| t.rough).unwrap_or(0.0);
                    let extra = flat_feel.step(dt, carfx::tyres(), if t.in_air { 0.0 } else { t.speed_fwd }, rough, if profile.settings.ffb_effects { profile.settings.ffb_flat as f32 / 100.0 } else { 0.0 });
                    forces.constant = (forces.constant + extra * (profile.settings.ffb_strength.min(100) as f32 / 100.0)).clamp(-1.0, 1.0);
                    if carfx::STATE.load(Relaxed) & carfx::state::ROLLED != 0 {
                        forces.constant *= 0.25;
                    }
                }
                // The road, the tug and the rear slide now, Nm, for the recording.
                let now_felt;
                // Gear shifts and the rear sliding, on top.
                {
                    let s = &profile.settings;
                    let share = s.ffb_strength.min(100) as f32 / 100.0;
                    // the Effects page, all of it on or off
                    let effect = |percent: u32| if s.ffb_effects { percent.min(200) as f32 / 100.0 } else { 0.0 };
                    let g = gearbox::reading();
                    let missed = g.refused || (h_state.blocked && g.rpm > 0);
                    let live = motion.is_some() && g.driving && g.gear != i32::MIN;
                    let shift = shift_feel.step(dt, live.then_some(g.gear), g.revs, missed, effect(s.ffb_shift));
                    let rear = match motion {
                        Some((t, _)) => rear_feel.step(dt, t.tyres.filter(|_| !t.in_air).map(|t| t.rear_slip), t.speed_fwd, t.speed_side, t.yaw_rate, s.ffb_rear.min(200) as f32 / 100.0),
                        None => rear_feel.step(dt, None, 0.0, 0.0, 0.0, 0.0),
                    };
                    // The front wheels landing and the nitrous firing.
                    let landing = landing_feel.step(dt, motion.map(|(t, _)| t.tyres.map_or(if t.in_air { 0.0 } else { 1.0 }, |y| y.ground)), motion.map_or(0.0, |(t, _)| t.speed_up), effect(s.ffb_landing));
                    let fires = motion.is_some().then(|| carfx::STATE.load(Relaxed) & carfx::state::NITROUS != 0);
                    let nitrous = nitrous_feel.step(dt, fires, effect(s.ffb_nitrous));
                    let jolts = (landing_feel.count, nitrous_feel.count);
                    if jolts != jolts_logged {
                        // the first of each kind and then every tenth
                        if jolts.0 != jolts_logged.0 && (jolts.0 == 1 || jolts.0 % 10 == 0) {
                            log::line(format!("wheel feel: landing {} thumped (fell at {:.1} m/s after {:.2} s in the air)", jolts.0, landing_feel.last.0, landing_feel.last.1));
                        }
                        if jolts.1 != jolts_logged.1 && (jolts.1 == 1 || jolts.1 % 10 == 0) {
                            log::line(format!("wheel feel: nitrous shot {} kicked", jolts.1));
                        }
                        jolts_logged = jolts;
                    }
                    // The road and the tug, in Nm against the base; a landing's hit is the landing thump's, when that is on.
                    let base = s.v3_wheelbase_nm10.clamp(5, 300) as f32 / 10.0;
                    let (road_nm, tug_nm) = {
                        let t = motion.map(|(t, _)| t);
                        let tyres = t.and_then(|t| t.tyres);
                        let slide = crate::road_feel::slide(tyres.map_or(0.0, |y| y.rear_slip));
                        let speed = t.map_or(0.0, |t| t.speed_fwd);
                        let ground = surface.step(dt, tyres.and_then(|y| y.fronts), speed, landing_feel.settling(), s.ffb_road.min(200) as f32 / 100.0);
                        let pull = tug.step(dt, tyres.and_then(|y| y.front_fx), super::carmap::current_mass().unwrap_or(1500.0), speed, slide, s.ffb_tug.min(200) as f32 / 100.0);
                        (ground, pull)
                    };
                    now_felt = (road_nm, tug_nm, rear);
                    if road_check.elapsed() >= Duration::from_secs(30) {
                        road_check = Instant::now();
                        if motion.is_some() {
                            log::line(force_check.take());
                        }
                        if let Some(text) = crate::surface::tell(&surface.take_tally()).filter(|_| s.ffb_road > 0) {
                            log::line(format!("road feel: {text} (setting {}%)", s.ffb_road));
                        }
                        if let Some(text) = ffb_v3.wet.tell().filter(|_| s.ffb_road > 0) {
                            log::line(format!("wet road: {text}"));
                        }
                        let pulled = std::mem::take(&mut rear_feel.most);
                        if pulled > 0.0 {
                            log::line(format!("rear slide: up to {pulled:.2} Nm toward the countersteer (setting {}%)", s.ffb_rear));
                        }
                        let [left, right] = std::mem::take(&mut tug.hardest);
                        if left.max(right) > 0.0 {
                            log::line(format!("left/right tug: up to {left:.2} Nm to the left, {right:.2} Nm to the right (setting {}%)", s.ffb_tug));
                        }
                        let felt = std::mem::take(&mut engine_most);
                        if felt > 0.0 {
                            log::line(format!("engine feel: up to {:.2} Nm (setting {}%)", felt * s.v3_wheelbase_nm10.clamp(5, 300) as f32 / 10.0, s.ffb_engine));
                        }
                        let (lo, hi) = std::mem::replace(&mut nose_range, (1.0, 1.0));
                        if s.v3_nose > 0 && hi - lo > 0.01 {
                            log::line(format!("weight transfer: the steering went from {:.0}% (nose light) to {:.0}% (nose loaded) of itself", lo * 100.0, hi * 100.0));
                        }
                    }
                    forces.constant = (forces.constant + (shift.push + landing.push + nitrous.push + (road_nm + tug_nm + rear) / base) * share).clamp(-1.0, 1.0);
                    let engine = {
                        let (idle, gears) = gearbox::idle_and_gears();
                        let now = motion.filter(|_| live).map(|(t, _)| crate::engine_feel::Engine { revs: g.revs, idle, gas: gearbox::pedals().0, gears, in_air: t.in_air });
                        engine_feel.step(dt, now, s.v3_wheelbase_nm10.clamp(5, 300) as f32 / 10.0, effect(s.ffb_engine))
                    };
                    if engine.vibration * share > forces.vibration {
                        (forces.vibration, forces.vibration_hz) = (engine.vibration * share, engine.hz);
                        engine_most = engine_most.max(engine.vibration * share);
                    }
                    if shift.vibration * share > forces.vibration {
                        (forces.vibration, forces.vibration_hz) = (shift.vibration * share, shift.hz);
                    }
                    let n = (shift_feel.thumps, shift_feel.grinds, rear_feel.outs, rear_feel.grips);
                    if n != feel_logged && feel_check.elapsed() >= Duration::from_secs(30) {
                        feel_check = Instant::now();
                        feel_logged = n;
                        log::line(format!("wheel feel so far: {} shift thumps, {} missed gears, the rear out {} times and gripping again {}", n.0, n.1, n.2, n.3));
                    }
                }
                // The force safety: the last look before the wheel gets it.
                if profile.settings.ffb_safety {
                    let wall = crate::ffb3::wall(wheel_beyond, profile.settings.v3_wheelbase_nm10.clamp(5, 300) as f32 / 10.0);
                    let live = motion.filter(|(_, age)| *age <= crate::ffb::STALE_AFTER).map(|(t, _)| t);
                    let look = crate::guard::Look {
                        live: live.is_some(),
                        force: forces.constant,
                        rim_deg: rim_deg_now,
                        past_deg,
                        at_end: game_input.abs() >= 0.97,
                        speed: live.map_or(0.0, |t| t.speed_fwd),
                        sliding: live.is_some_and(|t| t.sliding()),
                    };
                    let (car, stop, event) = guard.step(dt, &look);
                    forces.constant = (forces.constant - wall) * car + wall * stop;
                    forces.vibration *= car;
                    if let Some(e) = event {
                        let (line, say) = crate::guard::tell(&e, profile.settings.ffb_flip);
                        log::line(line);
                        if let Some(s) = say {
                            overlay::message(s, 5.0);
                        }
                    }
                } else {
                    guard.restart();
                }
                // The force direction, settled after a steering setup: a gentle push one way, then the
                // other, with hands off; the rim's movement says whether the force pushes the way the model means.
                // Reverse force direction is set from it (still there for wheel software that flips it later).
                if dir_test_due && dir_test.is_none() {
                    dir_test_due = false;
                    dir_test = Some((now_i + Duration::from_secs(2), None, None));
                    log::line("force direction: checking in 2 s (hands off the wheel)");
                }
                if let Some(t) = dir_test.as_mut() {
                    const PUSH: f32 = 0.12;
                    if now_i < t.0 {
                        forces = crate::ffb::Forces::default();
                    } else {
                        let el = now_i.saturating_duration_since(t.0);
                        if el < Duration::from_millis(300) {
                            t.1.get_or_insert(wheel.input);
                            forces = crate::ffb::Forces { constant: PUSH, ..Default::default() };
                        } else if el < Duration::from_millis(600) {
                            t.2.get_or_insert(wheel.input);
                            forces = crate::ffb::Forces { constant: -PUSH, ..Default::default() };
                        } else {
                            let (a, b, c) = (t.1.unwrap_or(f32::NAN), t.2.unwrap_or(f32::NAN), wheel.input);
                            let (d1, d2) = (b - a, c - b);
                            const MOVED: f32 = 0.004;
                            if d1 > MOVED && d2 < -MOVED {
                                log::line(format!("force direction: checked on the wheel, the force pushes the right way (moved {d1:+.3} then {d2:+.3}); Reverse force direction {}", if profile.settings.ffb_flip { "ON" } else { "off" }));
                                overlay::message("force direction checked: right way", 4.0);
                            } else if d1 < -MOVED && d2 > MOVED {
                                profile.settings.ffb_flip = !profile.settings.ffb_flip;
                                save_due = Some(Instant::now());
                                publish(&profile);
                                log::line(format!("force direction: checked on the wheel, the force pushed the wrong way (moved {d1:+.3} then {d2:+.3}); Reverse force direction set {}", if profile.settings.ffb_flip { "ON" } else { "off" }));
                                overlay::message("force direction checked: reversed it for this wheel", 4.0);
                            } else {
                                log::line(format!("force direction: not checked (the rim did not follow the test push: {d1:+.3} then {d2:+.3}; hands on it, or a weak force); Reverse force direction left {}", if profile.settings.ffb_flip { "ON" } else { "off" }));
                                overlay::message("force direction: not checked (hands on the wheel?); left as it was", 4.0);
                            }
                            dir_test = None;
                            forces = crate::ffb::Forces::default();
                        }
                    }
                }
                if let Some((_, age)) = motion {
                    health_steps += 1;
                    if age <= crate::ffb::STALE_AFTER {
                        health_fresh += 1;
                    }
                    health_oldest = health_oldest.max(age);
                }
                overlay::FORCE.store(forces.constant.to_bits(), Relaxed);
                // (what the steering force lost at its own limit counts too; the soft lock's wall does not)
                let cut = ffb_v3.parts.rack.abs() >= crate::meter::FULL * profile.settings.v3_wheelbase_nm10.clamp(5, 300) as f32 / 10.0;
                overlay::set_meter(meter.step(dt, forces.constant, cut && motion.is_some(), wheel_beyond != 0.0));
                let center = profile.axes.get(&AxisRole::Steering).and_then(|b| b.center).unwrap_or(0);
                stage(&mut beat, 4);
                driver.apply(&forces, center, force_flip(&profile), now_i);
                if let Some(text) = driver.renew(now_i) {
                    log::line(text);
                }
                if motion.is_some() {
                    force_check.step(driver.sent_force() * profile.settings.v3_wheelbase_nm10.clamp(5, 300) as f32 / 10.0);
                }
                let said = force_rec.step(dt, || {
                    let full = profile.settings.v3_wheelbase_nm10.clamp(5, 300) as f32 / 10.0;
                    let (t, age) = motion.map_or((None, f32::NAN), |(t, age)| (Some(t), age.as_secs_f32() * 1000.0));
                    let tyres = t.and_then(|t| t.tyres);
                    let of_car = |f: fn(&crate::ffb::Telemetry) -> f32| t.as_ref().map_or(f32::NAN, f);
                    let p = ffb_v3.parts;
                    let total = forces.constant * full;
                    crate::force_rec::Row {
                        t: 0.0,
                        rim_deg: rim_deg_now,
                        input: game_input,
                        age_ms: age,
                        forward: of_car(|t| t.speed_fwd),
                        side: of_car(|t| t.speed_side),
                        yaw: of_car(|t| t.yaw_rate),
                        fy: tyres.and_then(|y| y.front_fy).unwrap_or([f32::NAN; 2]),
                        load: tyres.and_then(|y| y.front_loads).unwrap_or([f32::NAN; 2]),
                        slip_deg: tyres.map_or(f32::NAN, |y| y.slip.to_degrees()),
                        tyres: p.rack,
                        steering: p.main,
                        damping: p.viscous + p.resist,
                        parked: p.scrub,
                        road: now_felt.0,
                        tug: now_felt.1,
                        rear: now_felt.2,
                        wet: p.wet,
                        wet_left: p.wet_left,
                        up: tyres.and_then(|y| y.fronts).map_or([f32::NAN; 2], |f| f.up.map(|v| v.unwrap_or(f32::NAN))),
                        rest: total - (p.main + p.viscous + p.resist + p.scrub) * v3_strength,
                        total,
                        sent: driver.sent_force() * full,
                        vibration: forces.vibration * full,
                    }
                });
                match said {
                    Some(crate::force_rec::Said::Begun) => {
                        overlay::message(format!("recording the force, {:.0} seconds", crate::force_rec::LENGTH), 3.0);
                        log::line("force recording: begun");
                    }
                    Some(crate::force_rec::Said::Done(take)) => {
                        let dir = data_dir.clone();
                        // (the disk not on this thread: it would hold up the force)
                        let _ = std::thread::Builder::new().name("wheel-gearbox-force-rec".into()).spawn(move || match take.write(&dir) {
                            Ok(text) => {
                                log::line(text);
                                overlay::message(format!("recorded: {}", crate::force_rec::FILE), 4.0);
                            }
                            Err(e) => {
                                log::line(format!("force recording: {} could not be written ({e})", crate::force_rec::FILE));
                                overlay::message("the recording could not be written, see the log", 4.0);
                            }
                        });
                    }
                    None => {}
                }
            }
        }

        stage(&mut beat, 5);
        // Menu changes saved once they stop for a moment.
        super::tandem::save(&data_dir);
        if save_due.is_some_and(|t| Instant::now() >= t) {
            save_due = None;
            match profile.save(&save_path) {
                Ok(()) => {
                    active = Some(save_path.clone());
                    active_mtime = modified(&active);
                }
                Err(e) => log::line(format!("could not save the profile: {e}")),
            }
        }

        // The profile edited by hand: picked up within a second. (After the force is sent: it asks the disk.)
        if last_watch.elapsed() >= Duration::from_secs(1) {
            last_watch = Instant::now();
            let now_active = find();
            let now_mtime = modified(&now_active);
            if now_active != active || now_mtime != active_mtime {
                active = now_active;
                active_mtime = now_mtime;
                if let Some(p) = &active {
                    match Profile::load(p) {
                        Ok(prof) => {
                            log::line(format!("profile reloaded from {}", p.display()));
                            profile = prof;
                            publish(&profile);
                        }
                        Err(e) => log::line(format!("the profile at {} could not be read: {e}", p.display())),
                    }
                }
            }
        }

        // Cost, every 30 s.
        super::tyre_heat::install_when_wanted();
        let busy = loop_start.elapsed().as_micros() as u64;
        perf.1 += 1;
        perf.2 += busy;
        perf.3 = perf.3.max(busy);
        if perf.0.elapsed() >= Duration::from_secs(30) {
            let secs = perf.0.elapsed().as_secs_f64();
            let ticks = tick::TICK_COUNT.swap(0, Relaxed);
            let tick_sum = tick::TICK_US_SUM.swap(0, Relaxed);
            let tick_max = tick::TICK_US_MAX.swap(0, Relaxed);
            for r in [super::last_step::report(secs), super::cabin_wheel::report(secs), super::driver_hands::report(), super::camera::report_passed(), super::camera::report(secs), super::first_person::report(secs), super::tyre_heat::report(secs)].into_iter().flatten() {
                log::line(r);
            }
            if v3_steps > 0 {
                let n = v3_steps as f32;
                let names = ["rack", "damping", "rack friction", "scrub", "collision", "total"];
                let parts: Vec<String> = names.iter().zip(v3_sum.iter().zip(v3_peak)).map(|(name, (sum, peak))| format!("{name} {:.2}/{peak:.2}", sum / n)).collect();
                log::line(format!(
                    "IKT model (Nm average/peak, driving): {}; the rack from the game's tyre forces in {:.0}% of steps; front sideways up to {v3_lat_peak:.1} m/s², {} down to {v3_us_min:.2}, full force {:.1}% of the time",
                    parts.join(", "),
                    v3_tyre_steps as f32 * 100.0 / n,
                    if profile.settings.sim_steering { "sim steering's levers" } else { "understeer factor" },
                    v3_clipped as f32 * 100.0 / n,
                ));
            }
            let [grip, slide] = std::mem::take(&mut rack_by_grip);
            if grip.1 + slide.1 > 0 {
                let st = &profile.settings;
                let avg = |(sum, n): (f32, u32)| if n > 0 { format!("{:.2} Nm average over {n} steps", sum / n as f32) } else { "never".to_string() };
                log::line(format!(
                    "steering force ({}): front tyres gripping in a corner {}, sliding {}",
                    if st.sim_steering { format!("Sim steering, caster {:.1} deg", st.caster10 as f32 / 10.0) } else { "Sim steering off".to_string() },
                    avg(grip),
                    avg(slide),
                ));
            }
            v3_sum = [0.0; 6];
            v3_peak = [0.0; 6];
            v3_steps = 0;
            v3_lat_peak = 0.0;
            v3_us_min = 1.0;
            v3_clipped = 0;
            v3_tyre_steps = 0;
            {
                // the settings in use, whenever they change
                let st = &profile.settings;
                let car = profile.car(super::carmap::current_model());
                let now = format!(
                    "settings: wheelbase {:.1} Nm, strength {}% (this car {}%), full force at {:.1} m/s², reverse {}; sim steering {}; fade end {}% min {}%; weight transfer {}%; damping {:.3} Nm per deg/s up to {:.2} Nm; resistance {:.2} Nm {}..{} deg/s, dead zone {:.2} Nm; scrub {}% ({:.2} Nm/deg, break {:.2} Nm, {:.2} m, {:.1}..{:.1} m/s); smoothing {} ms, force filled in {}; road feel {}%, tug {}%, rear slide {}%; effects {}: collision {}%, engine {}%, shifts {}%, landings {}%, flat tyres {}%, nitrous {}%; steering {}, wheel {} deg, car range {} deg{}",
                    st.v3_wheelbase_nm10 as f32 / 10.0, st.ffb_strength, car.force, st.v3_full_lat10 as f32 / 10.0, if st.ffb_flip { "ON" } else { "off" },
                    if st.sim_steering { format!("ON, caster {:.1} deg (fade and weight transfer not used)", st.caster10 as f32 / 10.0) } else { "off".to_string() },
                    st.v3_fade_end, st.v3_fade_min, st.v3_nose,
                    st.v3_viscous as f32 / 1000.0, st.v3_viscous_max as f32 / 100.0, st.v3_resist as f32 / 100.0, st.v3_resist_from, st.v3_resist_full, st.v3_resist_deadband as f32 / 100.0,
                    st.v3_scrub, st.v3_scrub_stiff as f32 / 100.0, st.v3_scrub_break as f32 / 100.0, st.v3_scrub_relax as f32 / 100.0, st.v3_scrub_full10 as f32 / 10.0, st.v3_scrub_zero10 as f32 / 10.0,
                    st.v3_smooth_ms, if st.v3_glide { "ON" } else { "off" },
                    st.ffb_road, st.ffb_tug, st.ffb_rear, if st.ffb_effects { "ON" } else { "off" }, st.v3_collision, st.ffb_engine, st.ffb_shift, st.ffb_landing, st.ffb_flat, st.ffb_nitrous,
                    if st.steer_one_to_one { format!("1:1 at {}:1", profile.strength_and_ratio(super::carmap::current_model()).1) } else { "range per vehicle".to_string() },
                    st.wheel_rotation, st.steer_range_car,
                    if car.range > 0 { format!(" (this car {})", car.range) } else { String::new() }
                );
                if now != v3_settings_logged {
                    log::line(&now);
                    v3_settings_logged = now;
                }
            }
            // Health: is each part doing its job?
            {
                let ffb_part = match ffb.as_mut() {
                    Some(d) => {
                        let (sent, failed) = d.take_counts();
                        format!(
                            "force feedback on {} ({}{}): {:.0} wheel updates/s, {failed} refused",
                            d.name(),
                            d.way(),
                            if resting { ", resting" } else { "" },
                            sent as f64 / secs
                        )
                    }
                    None => "force feedback: no wheel open".to_string(),
                };
                let tel_part = if health_steps > 0 {
                    format!(
                        "telemetry fresh in {:.0}% of steps ({}oldest used {} ms)",
                        100.0 * health_fresh as f64 / health_steps as f64,
                        ffb_v3.take_interval().map_or(String::new(), |s| format!("a game reading every {:.0} ms, ", s * 1000.0)),
                        health_oldest.as_millis()
                    )
                } else {
                    "telemetry: not driving".to_string()
                };
                let car = super::carmap::current_model();
                let tune = profile.car(car);
                log::line(format!(
                    "health: {ffb_part}; {tel_part}; raw steering {}, at the last step {}; menu key presses kept from the game {}; paused {pauses} times{}; car {}{}",
                    if profile.settings.raw_steering { "on" } else { "off" },
                    match (last_step_wanted, profile.settings.raw_steering) {
                        (true, _) => "on",
                        (false, true) => "not possible (see above)",
                        _ => "off",
                    },
                    super::keyboard::take_swallowed(),
                    if wheel_jumps > 0 { format!("; the wheel's own reading jumped {wheel_jumps} times (largest {wheel_jump_max:.2})") } else { String::new() },
                    if car == 0 { "-".to_string() } else { crate::cars::label(car) },
                    if tune.is_default() { String::new() } else { format!(" (own settings: force {}%, ratio {})", tune.force, if tune.steer_ratio == 0 { "as all cars".to_string() } else { format!("{}:1", tune.steer_ratio) }) }
                ));
                let forces = ffb.as_mut().map(|d| d.take_timing()).filter(|t| t.sent > 0).map_or(String::new(), |t| {
                    format!("; steering force: {:.0} sent a second, {:.0} unchanged, {} held back as too early", f64::from(t.sent) / secs, f64::from(t.same) / secs, t.early)
                });
                log::line(format!("{}{forces}", beat.tell(secs)));
                (wheel_jumps, wheel_jump_max) = (0, 0.0);
                pauses = 0;
                health_steps = 0;
                health_fresh = 0;
                health_oldest = Duration::ZERO;
            }
            log::line(format!(
                "cost: device thread {:.0}/s, {:.2} ms avg, {:.2} ms worst; game tick {:.1}/s, {:.3} ms avg, {:.3} ms worst",
                perf.1 as f64 / secs,
                perf.2 as f64 / perf.1.max(1) as f64 / 1000.0,
                perf.3 as f64 / 1000.0,
                ticks as f64 / secs,
                tick_sum as f64 / ticks.max(1) as f64 / 1000.0,
                tick_max as f64 / 1000.0,
            ));
            perf = (Instant::now(), 0, 0, 0);
        }

        stage(&mut beat, 6);
        let period = Duration::from_micros(1_000_000 / u64::from(profile.settings.poll_hz.clamp(30, 1000)));
        std::thread::sleep(beat.rest(Instant::now(), period));
    }
}

/// The thread is at this part of its round, for the watchdog and for the log's "beat" line.
fn stage(beat: &mut crate::beat::Beat, s: u32) {
    super::watchdog::stage(s);
    beat.part(s as usize, Instant::now());
}

/// Puts this thread before the game's workers when the processor is full, so a beat does not wait behind them. It works about
/// a sixth of the time at most (1.4 ms of 8 in DrDraxon's log) and sleeps the rest. That waiting is what made some rounds 20
/// to 40 ms long is likely, not proven: the "beat" line says where the longest round went.
fn hurry() {
    use windows_sys::Win32::System::Threading::{GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_HIGHEST};
    // SAFETY: this thread's own handle.
    let ok = unsafe { SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_HIGHEST) } != 0;
    log::line(if ok { "beat: the wheel's thread goes before the game's workers" } else { "beat: Windows did not let the wheel's thread go first; it waits its turn as before" });
}

/// Closes the wheel's force. Only where it has to be: in Biqjunior's log (0.58.0) this never came back, and the menu was
/// dead with it. If it happens again the watchdog's line says which step it was.
fn let_go(ffb: &mut Option<FfbDriver>) {
    let _a = asking(Asked::LetGo);
    *ffb = None;
}

/// Opens the wheel for force: straight through DirectInput, or through SDL when that does not work. The text for the log
/// says which way it goes and why.
fn open_force(sdl: &mut Sdl, key: &DeviceKey, flip: bool, direct: bool) -> Result<(FfbDriver, String), String> {
    let _a = asking(Asked::Open);
    let why = if !direct {
        "it lost the wheel three times".to_string()
    } else {
        let handle = sdl.handle(key).ok_or("that device is not connected")?;
        match super::dinput::Direct::open(&handle).and_then(|d| FfbDriver::start(Box::new(d), flip, Instant::now())) {
            Ok(opened) => return Ok(opened),
            Err(why) => why,
        }
    };
    let (driver, text) = FfbDriver::open(sdl, key, flip)?;
    Ok((driver, format!("{text}; not straight through DirectInput: {why}")))
}

/// Which way the constant force goes on the device. The model's force is in the steering's frame (positive
/// pushes toward positive steering); a steering axis set up backwards (left read at the high end, as a wheel set up
/// turned the other way gives) turns that around on the rim, so it is turned back here and Reverse force direction
/// stays a property of the wheel only. Before, setting the steering up again the other way round made the force push
/// away from centre and lock the wheel to one side.
fn force_flip(profile: &Profile) -> bool {
    let backwards = profile.axes.get(&AxisRole::Steering).is_some_and(|b| (b.min > b.max) != b.invert);
    profile.settings.ffb_flip != backwards
}
