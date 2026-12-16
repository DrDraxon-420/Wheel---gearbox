//! The device thread of the standalone mod: reads the wheel and pedals (its own SDL3), turns them into the car's
//! controls (written by the game tick), the gearbox's paddles and clutch, the wheel's pad (through XInput) and the
//! force feedback. Hotkeys and the profile file live here too.

use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering::Relaxed;
use std::time::{Duration, Instant};

use windows_sys::Win32::Media::{timeBeginPeriod, timeEndPeriod};
use windows_sys::Win32::System::Threading::GetCurrentProcessId;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::GetAsyncKeyState;
use windows_sys::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowThreadProcessId};

use super::{gearbox, handling, log, overlay, tick, xinput};
use crate::profile::parse_key;
use crate::ffb::{FfbDriver, Model, Tuning, Wheel};
use crate::tune::{Action, Menu, Nav};
use crate::wizard::Wizard;
use crate::paddles::{Paddle, Paddles};
use crate::mapper::{build_pad, read_controls, DeviceSnapshot, Mode};
use crate::pad::PadButton;
use crate::profile::{AxisRole, Profile};
use crate::sdl::Sdl;

pub const PROFILE_FILE: &str = "wheel-gearbox-profile.json";
const PRIVATE_SDL: &str = "wheel-gearbox-SDL3.dll";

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

fn key_down(vk: u16) -> bool {
    // SAFETY: plain call.
    unsafe { (GetAsyncKeyState(i32::from(vk)) as u16) & 0x8000 != 0 }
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
    tick::STEER_FLIP.store(s.direct_steer_flip, Relaxed);
    tick::BRAKE_PAD_ONLY.store(s.direct_brake_pad_only, Relaxed);
    tick::BRAKE_KEY.store(s.direct_brake_key, Relaxed);
    overlay::SHOW_GAUGE.store(s.overlay, Relaxed);
    overlay::KMH.store(s.speed_kmh, Relaxed);
    xinput::set_join(s.merge_with_pad);
    tick::INSANE_REVERSE.store(s.insane_reverse, Relaxed);
    super::steer::ENABLED.store(s.raw_steering, Relaxed);
    overlay::GAUGE_POS.store(s.gauge_pos, Relaxed);
    overlay::GAUGE_SIZE.store(s.gauge_size, Relaxed);
    overlay::THEME.store(s.theme, Relaxed);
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
                "no profile yet (first run): menu settings and the wheel setup are saved to {}. With a wheel, set it up in the menu: Controls page, Set up everything",
                data_dir.display()
            ));
            Profile::default()
        }
    };
    let save_path = active.clone().unwrap_or_else(|| data_dir.join(PROFILE_FILE));
    publish(&profile);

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
        "hotkeys: {} direct inputs, {} manual gearbox, {} overlay, {} restart force feedback, {} car/foot",
        profile.settings.key_direct, profile.settings.key_manual, profile.settings.key_overlay, profile.settings.key_ffb, profile.settings.key_mode
    ));

    // SAFETY: balanced with timeEndPeriod (never reached: the thread lives as long as the game); ~1 ms sleeps.
    unsafe { timeBeginPeriod(1) };

    let mut keys = Keys { prev: Vec::new() };
    let mut paddles = Paddles::default();
    let mut clutch_down = false;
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
    let mut ffb_model = Model::new();
    // Health, for the 30-second log: model steps, how many had a fresh reading, the oldest reading used.
    let mut steer_writers_logged = false;
    let mut health_steps = 0u32;
    let mut health_fresh = 0u32;
    let mut health_oldest = Duration::ZERO;
    let mut ffb_next_try = Instant::now() + Duration::from_secs(2);
    let mut ffb_tries = 0u32;
    let mut ffb_last_step = Instant::now();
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
    let mut menu_prev_combo = false;
    let mut menu_prev_close = true;
    let mut save_due: Option<Instant> = None;
    // The car's steering lock (radians) from its handling data, per handling pointer.
    let mut car_lock: Option<(u64, f32)> = None;
    let mut wheel_jumps = 0u32;
    let mut force_side: Option<bool> = None;
    let mut force_flips = 0u32;
    let mut centre_time = 0.0f32;
    let mut wheel_jump_max = 0.0f32;
    // The lock found for a car (its handle and the lock), kept while the game rebuilds the car's data mid-drive;
    // forgotten when you leave the car.
    let mut lock_for_car: Option<([u64; 2], f32)> = None;
    let mut wheels_started = false;
    let mut car_probe = super::carmap::Probe::default();
    // The game paused (its pause flag, 0.17.1): forces fade out, and start again when it carries on.
    let mut was_paused = false;
    let mut pauses = 0u32;
    let mut handling_check = Instant::now();
    let mut wheel_beyond = 0.0f32;
    let mut game_input = 0.0f32;
    let mut xinput_checked = false;
    let started = Instant::now();

    loop {
        super::watchdog::stage(1);
        let loop_start = Instant::now();
        loops += 1;

        // Only the profile's devices are read (others cost polling time for nothing).
        if loops % 64 == 1 {
            let only: Option<std::collections::HashSet<String>> = if profile.is_empty() {
                None
            } else {
                Some(
                    profile.axes.values().map(|b| b.device.guid.clone())
                        .chain(profile.buttons.iter().chain(&profile.buttons_foot).map(|b| b.device.guid.clone()))
                        .collect(),
                )
            };
            if let Some(sdl) = sdl.as_mut() {
                // a setup sees every device (a new pedal box is not in the profile yet)
                sdl.restrict(if setup.is_some() { None } else { only });
            }
        }
        let devices = sdl.as_mut().map(|s| s.poll()).unwrap_or_default();
        overlay::WHEEL.store(profile.axes.contains_key(&AxisRole::Steering) && !devices.is_empty(), Relaxed);
        if menu.open && loops % 16 == 0 {
            menu.set_devices(devices.iter().map(|d| d.name.clone()).collect());
            menu.set_lock(f32::from_bits(overlay::LOCK_DEG.load(Relaxed)));
            menu.set_car(super::carmap::current_model());
        }

        // An in-game setup: the wizard reads every device; its prompts lead on the banner, its results show as
        // messages; Space skips a step, F5 stops. When it is done the new bindings are saved.
        let mut setup_done = false;
        if let Some(wiz) = setup.as_mut() {
            let space = game_focused() && key_down(0x20);
            let mut lines = if space && !setup_prev_space { wiz.skip() } else { Vec::new() };
            setup_prev_space = space;
            lines.extend(wiz.feed(started.elapsed().as_secs_f64(), &devices));
            let (step, total) = wiz.progress();
            for l in lines {
                log::line(format!("setup: {}", l.trim()));
                if l.starts_with("  ") {
                    overlay::message(l.trim().to_string(), 4.0);
                } else {
                    overlay::status(Some(format!("SETUP {}/{total}: {}   (Space skips, F5 stops)", (step + 1).min(total), l.trim())));
                }
            }
            setup_done = wiz.finished();
        }
        if setup_done {
            if let Some(wiz) = setup.take() {
                profile = wiz.into_profile();
                publish(&profile);
                save_due = Some(Instant::now());
                overlay::status(None);
                overlay::message("setup saved", 4.0);
                log::line(format!("setup: done and saved: {} axes, {} buttons", profile.axes.len(), profile.buttons.len()));
            }
        }
        if loops % 32 == 1 {
            let s = &profile.settings;
            let named = |n: &str| gearbox::pad::named(n).unwrap_or(0);
            gearbox::set_pad_keys(named(&s.pad_shift_up), named(&s.pad_shift_down), named(&s.pad_clutch));
        }
        if loops % 64 == 0 || devices.len() != last_device_count {
            if devices.len() < last_device_count && last_device_count != usize::MAX {
                overlay::message("a wheel or pedal device disconnected (USB)", 4.0);
                log::line("a device disconnected; its axes are ignored after it comes back until they move (no phantom brake or handbrake)");
            }
            last_device_count = devices.len();
            let sig = describe(&devices);
            if sig != last_devices {
                log::line(format!("devices: {}", if sig.is_empty() { "none".to_string() } else { sig.clone() }));
                last_devices = sig;
            }
            // First run with a wheel or pedals plugged in and nothing set up: say where setup is (once a run).
            if !devices.is_empty() && profile.is_empty() && !setup_hint_shown {
                setup_hint_shown = true;
                let key = &profile.settings.key_menu;
                log::line(format!("first run: wheel or pedals found but nothing set up; open the menu ({key}, or View+Start on a controller), Controls page, Set up everything"));
                overlay::message(format!("Wheel found: open the menu ({key}) > Controls > Set up everything"), 15.0);
            }
        }

        // The profile edited by hand: picked up within a second.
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

        // Whether the game reads pads through XInput at all (jaxe does not when SDL3.dll sits beside it).
        if !xinput_checked && started.elapsed() > Duration::from_secs(20) {
            xinput_checked = true;
            if xinput::calls() == 0 {
                log::line("the game side never asked XInput for a pad: jaxe reads pads through SDL3, so the wheel is not a pad (no walking with it, no controller shifting) and jaxe may read the wheel and pedals as pads of its own (a car that will not move). If you set JAXE_SDL_PATH yourself, remove it (reg delete HKCU\\Environment /v JAXE_SDL_PATH /f) so the mod can steer jaxe to XInput.");
                super::overlay::message("jaxe reads pads through SDL: wheel walking off, see the log", 10.0);
            } else {
                log::line("pads go through XInput: wheel-as-pad and controller shifting are active");
            }
        }

        // Hotkeys.
        let s = &profile.settings;
        let edges = keys.edges(&[
            parse_key(&s.key_direct),
            parse_key(&s.key_manual),
            parse_key(&s.key_overlay),
            parse_key(&s.key_mode),
            parse_key(&s.key_ffb),
            parse_key(&s.key_menu),
        ]);
        if edges[5] && setup.is_some() {
            setup = None;
            overlay::status(None);
            overlay::message("setup stopped (nothing saved)", 3.0);
            log::line("setup: stopped by F5");
        } else if edges[5] {
            menu.toggle();
            if !menu.open {
                overlay::set_menu(None);
            }
        }
        if edges[4] {
            // Close the wheel's effects and open them again at once.
            ffb = None;
            ffb_next_try = Instant::now();
            log::line("force feedback restarted by hand");
            overlay::message("force feedback restarted", 2.0);
        }
        let mut changed = false;
        if edges[0] {
            profile.settings.direct_inputs = !profile.settings.direct_inputs;
            changed = true;
            overlay::message(format!("direct inputs {}", if profile.settings.direct_inputs { "on" } else { "off" }), 2.0);
        }
        if edges[1] {
            let on = !gearbox::is_manual();
            gearbox::set_manual(on);
            overlay::message(if on { "manual gearbox" } else { "automatic gearbox" }, 2.0);
        }
        if edges[2] {
            profile.settings.overlay = !profile.settings.overlay;
            changed = true;
            overlay::message(format!("gauge {}", if profile.settings.overlay { "on" } else { "off" }), 1.5);
        }
        if edges[3] {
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

        // Out of the car: what was found or remembered for it is forgotten (a car spawned into the same handle is
        // searched afresh).
        if mode != Mode::Car {
            car_lock = None;
            lock_for_car = None;
        }
        // The car's steering lock, read (never changed: 0.13.4 dropped the lock changer, which drift cars ignored),
        // once a second while driving, from the handling the player's gearbox points at. It sets the wheel's rotation
        // (lock x steering ratio) and the force feedback's sense of the front wheels' angle.
        if mode == Mode::Car && handling_check.elapsed() >= Duration::from_secs(1) {
            handling_check = Instant::now();
            let gb = gearbox::player_gearbox();
            if gb != 0 {
                if let Some(h) = super::image::read(gb as usize + 8, 8).map(|b| u64::from_le_bytes(b.try_into().unwrap_or([0; 8]))) {
                    if car_lock.map(|c| c.0) != Some(h) {
                        let (lock, text, _) = handling::probe(gb, h, tick::vehicle_object());
                        let veh = tick::vehicle_handle();
                        // The game rebuilds a car's data now and then (seen mid-drift): a lock already found for the
                        // same car stays when the new data is not where the search looks.
                        let lock = match lock {
                            Some(l) => {
                                lock_for_car = Some((veh, l));
                                log::line(format!("handling: {text}"));
                                l
                            }
                            None => match lock_for_car {
                                Some((v, l)) if v == veh => l,
                                _ => {
                                    log::line(format!("handling: {text}"));
                                    0.0
                                }
                            },
                        };
                        car_lock = Some((h, lock));
                    }
                }
            }
        }
        // The lock measured on the front wheels first (0.17.2: what the wheels really do), then the handling data's,
        // then a stand-in until the first turn measures it.
        let lock_rad = match (super::carmap::measured_lock_deg().filter(|_| mode == Mode::Car), car_lock) {
            (Some(d), _) => d.to_radians(),
            (None, Some((_, l))) if l > 0.0 && mode == Mode::Car => l,
            _ => STAND_IN_LOCK_DEG.to_radians(),
        };
        overlay::LOCK_DEG.store(lock_rad.to_degrees().to_bits(), Relaxed);

        let controls = read_controls(&profile, &devices).filter(|_| setup.is_none()).map(|mut c| {
            // 1:1 steering: the rim turns the front wheels by the steering ratio; past the car's lock the soft lock
            // holds the rim. Otherwise full rim = full lock, as before.
            let s = &profile.settings;
            let norm = (c.steer / s.steering_gain.max(0.1)).clamp(-1.0, 1.0);
            if s.steer_one_to_one {
                let rim_deg = norm * s.wheel_rotation as f32 / 2.0;
                let ratio = profile.strength_and_ratio(super::carmap::current_model()).1;
                let soft_deg = (lock_rad.to_degrees() * ratio.max(1) as f32).max(10.0);
                c.steer = (rim_deg / soft_deg).clamp(-1.0, 1.0);
                wheel_beyond = if s.soft_lock && rim_deg.abs() > soft_deg { (rim_deg.abs() - soft_deg) / soft_deg * rim_deg.signum() } else { 0.0 };
            } else {
                wheel_beyond = 0.0;
            }
            // A jump in the wheel's own reading between two reads 8 ms apart: a sensor or USB glitch, not a hand.
            if (c.steer - game_input).abs() > if c.steer.abs() < 0.15 { 0.06 } else { 0.25 } {
                wheel_jumps += 1;
                wheel_jump_max = wheel_jump_max.max((c.steer - game_input).abs());
            }
            game_input = c.steer;
            c
        });
        if let Some(c) = controls {
            tick::CTRL[0].store(c.steer.to_bits(), Relaxed);
            tick::CTRL[1].store(c.throttle.to_bits(), Relaxed);
            tick::CTRL[2].store(c.brake.to_bits(), Relaxed);
            tick::CTRL[3].store(c.handbrake.to_bits(), Relaxed);
            tick::CTRL_STAMP.store(tick::now_ms(), Relaxed);
        }

        super::watchdog::stage(2);
        super::watchdog::DRIVING.store(mode == Mode::Car, Relaxed);
        // The car map (DriveLab's): the wheels, the gearbox and the front tyres for the force feedback, read only.
        car_probe.tick(if mode == Mode::Car { tick::vehicle_object() as usize } else { 0 }, tick::forward_speed());
        // Map the wheel objects (Experiments).
        if profile.settings.map_wheels && !wheels_started {
            wheels_started = true;
            super::carmap::start_wheel_map();
        }
        if !profile.settings.map_wheels && wheels_started {
            super::carmap::stop_wheel_map();
        }
        if super::carmap::WHEEL_MAP_DONE.swap(false, Relaxed) {
            wheels_started = false;
            profile.settings.map_wheels = false;
            save_due = Some(Instant::now());
            if menu.open {
                overlay::set_menu(Some(menu.view(&profile)));
            }
        }

        // Reverse: stop and hold the brake (0.13.3: the "reverse on brake" switch is gone; off, it left manual cars
        // unable to back up).
        gearbox::set_auto_reverse(true);

        // The gearbox: throttle (to find the player's car), clutch pedal, paddles.
        let paddle_bindings = |to: PadButton| {
            profile.buttons.iter().filter(move |b| b.to == to).any(|b| {
                devices.iter().find(|d| d.key == b.device).and_then(|d| d.buttons.get(usize::from(b.button)).copied()).unwrap_or(false)
            })
        };
        let direct_paddles = profile.settings.paddles_direct && gearbox::is_installed() && mode == Mode::Car;
        if mode == Mode::Car {
            gearbox::set_wheel_throttle(controls.map_or(0.0, |c| c.throttle));
            let clutch = profile
                .axes
                .get(&AxisRole::Clutch)
                .and_then(|b| devices.iter().find(|d| d.key == b.device).and_then(|d| d.axes.get(usize::from(b.axis)).map(|&raw| b.value(AxisRole::Clutch, raw))));
            // In above the threshold + 0.1, out below it - 0.1: a pedal hovering at the threshold must not chatter.
            let t = profile.settings.clutch_threshold;
            let v = clutch.unwrap_or(0.0);
            clutch_down = if clutch_down { v > t - 0.1 } else { v > t + 0.1 };
            gearbox::set_wheel_clutch(clutch_down);
            gearbox::set_wheel_brake(controls.map_or(0.0, |c| c.brake));
            if direct_paddles && !menu.open {
                match paddles.update(paddle_bindings(PadButton::B), paddle_bindings(PadButton::X), tick::now_ms()) {
                    Some(Paddle::Up) => gearbox::shift(1),
                    Some(Paddle::Down) => gearbox::shift(-1),
                    Some(Paddle::Switch) => {
                        let on = !gearbox::is_manual();
                        gearbox::set_manual(on);
                        overlay::message(if on { "manual gearbox" } else { "automatic gearbox" }, 2.0);
                    }
                    None => {}
                }
            }
        } else {
            gearbox::set_wheel_throttle(0.0);
            gearbox::set_wheel_clutch(false);
            gearbox::set_wheel_brake(0.0);
            clutch_down = false;
            paddles = Paddles::default();
        }

        // The wheel's pad: never the clutch as LB (the gearbox takes the pedal directly), never the paddles in a car
        // when they shift directly.
        // (nothing reaches the game from the wheel while a setup binds it)
        let wheel_pad = build_pad(&profile, &devices, mode, tick::DIRECT_ACTIVE.load(Relaxed), false).filter(|_| setup.is_none());

        // The tuning menu: the wheel's hat and buttons, a controller's D-pad and buttons, or the arrows and Enter.
        // A controller opens and closes it with View + Start.
        let real = xinput::real_buttons().unwrap_or(0);
        let combo = real & 0x0030 == 0x0030;
        if combo && !menu_prev_combo {
            menu.toggle();
            if !menu.open {
                overlay::set_menu(None);
            }
        }
        menu_prev_combo = combo;
        xinput::set_capture(menu.open);
        super::keyboard::set_capture(menu.open);
        if menu.open {
            let buttons = wheel_pad.map_or(0, |p| p.buttons) | real;
            // The keyboard hook swallows the menu's keys (so they never show in GetAsyncKeyState): it says itself
            // whether they are held.
            let k = |vk: u16| game_focused() && super::keyboard::down(vk).filter(|_| super::keyboard::installed()).unwrap_or_else(|| key_down(vk));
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
            // A controller's B, or Start or Back, close it (not while View + Start, the combo, is still held from
            // opening it). The wheel's B is a shift paddle: not a close.
            let close = real & PadButton::B.bit() != 0 || (!combo && (bit(PadButton::Start) || bit(PadButton::Back)));
            if close && !menu_prev_close {
                menu.open = false;
                overlay::set_menu(None);
            }
            menu_prev_close = close;
            if let Some(n) = nav.filter(|_| menu.open) {
                let out = menu.nav(&mut profile, n);
                if out.changed {
                    publish(&profile);
                    save_due = Some(Instant::now() + Duration::from_millis(800));
                }
                if let Some(a) = out.action {
                    // A setup: the menu closes and the banner leads (the wheel and pedals are being bound).
                    let existing = Some(profile.clone());
                    setup = Some(match a {
                        Action::SetupAll => Wizard::new(false, existing),
                        Action::SetupSteering => Wizard::axes(&[AxisRole::Steering], existing),
                        Action::SetupPedals => Wizard::axes(&[AxisRole::Throttle, AxisRole::Brake, AxisRole::Clutch, AxisRole::Handbrake], existing),
                        Action::SetupPaddles => Wizard::paddles(existing),
                        Action::SetupButtons => Wizard::buttons(existing),
                    });
                    log::line(format!("setup: {a:?} started"));
                    menu.open = false;
                    overlay::set_menu(None);
                }
            }
            if menu.open {
                overlay::set_menu(Some(menu.view(&profile)));
            }
        } else {
            menu_prev_close = true;
        }

        match wheel_pad {
            Some(mut pad) => {
                if direct_paddles {
                    pad.buttons &= !(PadButton::B.bit() | PadButton::X.bit());
                }
                if menu.open {
                    pad.buttons = 0;
                }
                xinput::set_virtual(Some(pad));
            }
            None => xinput::set_virtual(None),
        }

        // Force feedback.
        super::watchdog::stage(3);
        let ffb_device = profile.axes.get(&AxisRole::Steering).map(|b| &b.device).filter(|k| devices.iter().any(|d| &d.key == *k)).cloned();
        if profile.settings.ffb && ffb.is_none() && Instant::now() >= ffb_next_try {
            if let (Some(key), Some(sdl)) = (&ffb_device, sdl.as_mut()) {
                match FfbDriver::open(sdl, key, profile.settings.ffb_flip) {
                    Ok((driver, text)) => {
                        log::line(text);
                        ffb = Some(driver);
                        ffb_model.reset();
                        ffb_tries = 0;
                        ffb_last_step = Instant::now();
                    }
                    Err(e) => {
                        ffb_tries += 1;
                        if ffb_tries == 1 || ffb_tries % 12 == 0 {
                            log::line(format!("force feedback unavailable: {e} (is the wheel's software running with force feedback on: Pit House, G HUB, Fanalab...?)"));
                        }
                        ffb_next_try = Instant::now() + Duration::from_secs(5);
                    }
                }
            }
        }
        if let Some(driver) = ffb.as_mut() {
            if !profile.settings.ffb || ffb_device.is_none() || driver.lost() {
                if driver.lost() {
                    log::line("force feedback device stopped answering; reopening");
                    ffb_next_try = Instant::now() + Duration::from_secs(3);
                }
                ffb = None;
            } else {
                // Back in front, or the game answering again after a pause or a menu: start every effect again (the
                // wheel's driver may have stopped them). Otherwise, once a second, restart any it stopped.
                let mut wake = false;
                if focus.0.elapsed() >= Duration::from_millis(200) {
                    let now_focus = game_focused();
                    wake |= now_focus && !focus.1;
                    focus = (Instant::now(), now_focus);
                }
                let fresh = tick::telemetry().is_some_and(|(_, age)| age < crate::ffb::STALE_AFTER);
                wake |= fresh && !telemetry_fresh;
                let paused = super::carmap::paused();
                if paused && !was_paused {
                    pauses += 1;
                }
                wake |= was_paused && !paused;
                was_paused = paused;
                telemetry_fresh = fresh;
                if wake || ffb_alive_check.elapsed() >= Duration::from_secs(1) {
                    ffb_alive_check = Instant::now();
                    let n = driver.keep_alive(wake);
                    if n > 0 && !wake {
                        log::line(format!("force feedback: the wheel had stopped {n} effect(s); started again"));
                    }
                }
                let now_i = Instant::now();
                let dt = now_i.saturating_duration_since(ffb_last_step).as_secs_f32();
                ffb_last_step = now_i;
                let motion = if focus.1 && !paused {
                    tick::telemetry().map(|(mut t, age)| {
                        let g = gearbox::reading();
                        if g.driving && g.rpm > 0 {
                            t.engine = Some(crate::ffb::Engine { revs: g.revs, rpm: g.rpm as f32 });
                        }
                        (t, age)
                    })
                } else {
                    None
                };
                // The game's steering input is right-positive here; the model's wheel sign is the same.
                let wheel = Wheel { input: game_input, lock_rad, beyond: wheel_beyond };
                let mut tuning = Tuning::from_settings(&profile.settings);
                tuning.strength = (tuning.strength * profile.strength_and_ratio(super::carmap::current_model()).0).min(1.0);
                let forces = ffb_model.step(dt, motion, wheel, &tuning);
                if let Some((_, age)) = motion {
                    health_steps += 1;
                    if age <= crate::ffb::STALE_AFTER {
                        health_fresh += 1;
                    }
                    health_oldest = health_oldest.max(age);
                }
                overlay::FORCE.store(forces.constant.to_bits(), Relaxed);
                // Near centre at speed: how often the force swings from one side to the other (an oscillation
                // there feels like a flickering stick).
                let moving = motion.is_some_and(|(t, _)| t.speed_fwd > 5.0);
                if moving && game_input.abs() < 0.1 && forces.constant.abs() > 0.03 {
                    let side = forces.constant > 0.0;
                    if force_side.is_some_and(|s| s != side) {
                        force_flips += 1;
                    }
                    force_side = Some(side);
                    centre_time += dt;
                }
                let center = profile.axes.get(&AxisRole::Steering).and_then(|b| b.center).unwrap_or(0);
                super::watchdog::stage(4);
                driver.apply(&forces, center, profile.settings.ffb_flip, now_i);
            }
        }

        super::watchdog::stage(5);
        // Menu changes saved once they stop for a moment.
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

        // Cost, every 30 s.
        let busy = loop_start.elapsed().as_micros() as u64;
        perf.1 += 1;
        perf.2 += busy;
        perf.3 = perf.3.max(busy);
        if perf.0.elapsed() >= Duration::from_secs(30) {
            let secs = perf.0.elapsed().as_secs_f64();
            let ticks = tick::TICK_COUNT.swap(0, Relaxed);
            let tick_sum = tick::TICK_US_SUM.swap(0, Relaxed);
            let tick_max = tick::TICK_US_MAX.swap(0, Relaxed);
            let (gap_sum, gap_n) = (tick::GAP_SUM.swap(0, Relaxed), tick::GAP_N.swap(0, Relaxed));
            if gap_n > 0 {
                log::line(format!(
                    "assist gap while sliding: {:.3} average over {gap_n} samples (0 = the game steers exactly as the wheel); raw steering: the wheel rode in the game's own steering write {} times, other game writes zeroed {} times, the mod wrote steering itself {} times",
                    gap_sum as f64 / 1000.0 / gap_n as f64,
                    super::steer::REPLACED.swap(0, Relaxed),
                    super::steer::ZEROED.swap(0, Relaxed),
                    super::steer::OURS_WRITES.swap(0, Relaxed),
                ));
            }
            // The game code writing steering, once it is learned (once a run).
            if !steer_writers_logged && super::steer::CARRIER.load(Relaxed) != 0 {
                steer_writers_logged = true;
                let base = super::image::base() as u64;
                let carrier = super::steer::CARRIER.load(Relaxed);
                let list: Vec<String> = (0..4)
                    .filter_map(|i| {
                        let w = super::steer::WRITERS[i].load(Relaxed);
                        (w != 0).then(|| {
                            let tag = if w == carrier { " (carries the wheel)" } else { "" };
                            format!("game+{:#x} {} writes{tag}", w.wrapping_sub(base), super::steer::WRITER_COUNTS[i].load(Relaxed))
                        })
                    })
                    .collect();
                log::line(format!("raw steering: the game writes steering from {}", list.join(", ")));
            }
            // The car's steering in slides: a dip is it falling toward centre while the wheel holds (what you see as
            // the wheels flicking back).
            let slide_ticks = tick::SLIDE_TICKS.swap(0, Relaxed);
            if slide_ticks > 0 {
                let dips = tick::DIPS.swap(0, Relaxed);
                let at = tick::DIP_AT.swap(0, Relaxed);
                log::line(format!(
                    "slide steering: {slide_ticks} ticks sliding with the wheel turned; the car's steering dipped toward centre {dips} times ({} of them back within 0.15 s, longest {} ms, deepest {:.2}: sent {:+.2}, the game read {:+.2}); the game's own steering got through raw steering {} times",
                    tick::DIP_SHORT.swap(0, Relaxed),
                    tick::DIP_LONGEST.swap(0, Relaxed),
                    f32::from_bits(tick::DIP_MAX.swap(0, Relaxed) as u32),
                    f32::from_bits(at as u32),
                    f32::from_bits((at >> 32) as u32),
                    super::steer::PASSED.swap(0, Relaxed),
                ));
            }
            // Where a flicker comes from: the wheel's reading jumping, or the game steering away from the wheel.
            let flicks = tick::FLICKS.swap(0, Relaxed);
            if centre_time > 1.0 {
                log::line(format!(
                    "centre check: near centre at speed for {centre_time:.0} s, the force swung side to side {force_flips} times ({:.1} a second; a calm wheel is under about 1)",
                    force_flips as f32 / centre_time
                ));
            }
            force_flips = 0;
            centre_time = 0.0;
            let mix = ffb_model.take_mix();
            if mix.steps > 0 {
                let n = mix.steps as f32;
                log::line(format!(
                    "force mix: rack (front tyres) {:.0}% average, {:.0}% peak; load made it up to {:.0}% heavier and {:.0}% lighter; bumps {:.1}% average, {:.0}% peak (the rack should lead, load shape it, bumps stay small)",
                    100.0 * mix.rack_sum / n,
                    100.0 * mix.rack_max,
                    100.0 * mix.heavier_max,
                    100.0 * mix.lighter_max,
                    100.0 * mix.bumps_sum / n,
                    100.0 * mix.bumps_max
                ));
                if mix.lock_secs > 0.0 || mix.spin_secs > 0.0 {
                    log::line(format!(
                        "force mix: the rim juddered {:.1} s for a front tyre locking and {:.1} s for one spinning",
                        mix.lock_secs, mix.spin_secs
                    ));
                }
                if profile.settings.ffb_game_tyres {
                    log::line(if mix.tyre_sign != 0.0 {
                        format!("force mix: the rack used the game's front tyre slip in {:.0}% of steps (its sign {:+.0} against the car's movement)", 100.0 * mix.game_tyre_steps as f32 / n, mix.tyre_sign)
                    } else if mix.checks > 0 {
                        format!("force mix: checking the game's front tyre slip against the car's movement: {} checks, {:.0}% agree in sign (it is used at 70% either way after 200)", mix.checks, 100.0 * mix.agree.max(1.0 - mix.agree))
                    } else {
                        "force mix: the game's front tyre slip not checked yet (corner at speed)".to_string()
                    });
                }
            }
            let snaps = ffb_model.take_snaps();
            if snaps.count > 0 {
                log::line(format!(
                    "slide check: the force snapped toward centre {} times while sliding (prediction {}, in-air flag {}, suspension kick {}, the game's reading jumped {})",
                    snaps.count, snaps.prediction, snaps.air, snaps.kick, snaps.reading
                ));
            }
            if flicks > 0 || wheel_jumps > 0 {
                let at = tick::FLICK_AT.swap(0, Relaxed);
                let max = f32::from_bits(tick::FLICK_MAX.swap(0, Relaxed) as u32);
                log::line(format!(
                    "flicker check: the wheel's own reading jumped {wheel_jumps} times (largest {wheel_jump_max:.2}); the car's steering was off the wheel while not sliding {flicks} times (by over 0.04 near centre, 0.12 elsewhere) (largest {max:.2}: sent {:+.2}, the game read {:+.2})",
                    f32::from_bits(at as u32),
                    f32::from_bits((at >> 32) as u32)
                ));
                wheel_jumps = 0;
                wheel_jump_max = 0.0;
            }
            // Health: is each part doing its job?
            {
                let ffb_part = match ffb.as_mut() {
                    Some(d) => {
                        let (sent, failed) = d.take_counts();
                        format!(
                            "force feedback on {}: {:.0} wheel updates/s, {failed} refused",
                            d.name(),
                            sent as f64 / secs
                        )
                    }
                    None => "force feedback: no wheel open".to_string(),
                };
                let tel_part = if health_steps > 0 {
                    format!(
                        "telemetry fresh in {:.0}% of steps (a game reading every {:.0} ms, oldest used {} ms)",
                        100.0 * health_fresh as f64 / health_steps as f64,
                        ffb_model.reading_interval() * 1000.0,
                        health_oldest.as_millis()
                    )
                } else {
                    "telemetry: not driving".to_string()
                };
                let car = super::carmap::current_model();
                let tune = profile.car(car);
                log::line(format!(
                    "health: {ffb_part}; {tel_part}; raw steering {}; menu key presses kept from the game {}; paused {pauses} times; car {}{}",
                    if profile.settings.raw_steering { "on" } else { "off" },
                    super::keyboard::take_swallowed(),
                    if car == 0 { "-".to_string() } else { crate::cars::label(car) },
                    if tune.is_default() { String::new() } else { format!(" (own settings: force {}%, ratio {})", tune.force, if tune.steer_ratio == 0 { "as all cars".to_string() } else { format!("{}:1", tune.steer_ratio) }) }
                ));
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

        super::watchdog::stage(6);
        let period = Duration::from_micros(1_000_000 / u64::from(profile.settings.poll_hz.clamp(30, 1000)));
        if let Some(rest) = period.checked_sub(loop_start.elapsed()) {
            std::thread::sleep(rest);
        }
        if false {
            // SAFETY: matches timeBeginPeriod (kept for symmetry; the loop never ends).
            unsafe { timeEndPeriod(1) };
        }
    }
}
