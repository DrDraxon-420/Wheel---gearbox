//! The standalone mod: a DLL that any loader can load into the game's process (jaxe's `mods` folder, an ASI loader).
//! It needs no script extender and no change to the layer: it finds the game in memory itself, calls the game's
//! natives from inside the game's own frame (a hook on `PLAYER_PED_ID`, as jaxe's co-op does), runs Manual 6's
//! gearbox, and adds the wheel as a gamepad through XInput.
//!
//! Start-up runs on a thread of its own (DllMain only starts it): wait for the game image, check every address
//! against the game's code, write the hooks with the game's threads suspended, then read devices.
//!
//! Files live in a folder beside the DLL named after it (`mods\wheel_gearbox\` for `mods\wheel_gearbox.dll`): the
//! profile, `wheel-gearbox.log` and the private SDL3 copy. jaxe only loads files at the top of `mods`, so nothing in there is
//! loaded twice.
//!
//! GPL-3.0-or-later (it contains Manual 6's gearbox and VIctory's hooks, and follows jaxe-coop's native calls).

pub mod actions;
pub mod camera;
pub mod first_person;
pub mod cabin;
pub mod cabin_wheel;
pub mod driver_hands;
pub mod carfx;
pub mod carmap;
pub mod dinput;
pub mod drift;
pub mod gearbox;
pub mod handling;
pub mod hook;
pub mod image;
pub mod input;
pub mod keyboard;
pub mod last_step;
pub mod log;
pub mod make;
pub mod natives;
pub mod roads;
pub mod overlay;
pub mod padwriter;
mod reins;
pub mod game_smoke;
pub mod ground_under;
pub mod rumble;
pub mod smoke;
#[cfg(windows)]
pub mod smoke_gpu;
#[cfg(windows)]
pub mod smoke_wing;
pub mod steer;
pub mod tandem;
pub mod vehicle;
pub mod tick;
pub mod trace;
pub mod traffic;
pub mod turbo;
pub mod tyre_heat;
pub mod watchdog;
pub mod wingvin;
pub mod xinput;

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::Relaxed};
use std::time::{Duration, Instant};

use windows_sys::Win32::Foundation::HMODULE;
use windows_sys::Win32::System::LibraryLoader::GetModuleFileNameW;

pub const VERSION: &str = env!("CARGO_PKG_VERSION");
/// The mod's name, as shown and logged.
pub const NAME: &str = "Wheel + Gearbox";
pub const LOG_FILE: &str = "wheel-gearbox.log";

/// Brings the old (vise-wheel) profile over the first time: from `mods\vise_wheel\`, beside the DLL, or the old
/// plugins folder, copied into this mod's folder under the new name. The old files are left where they are.
fn migrate_old_files(dll_dir: &std::path::Path, data_dir: &std::path::Path, exe_dir: &std::path::Path) {
    let new = data_dir.join(input::PROFILE_FILE);
    if new.is_file() || dll_dir.join(input::PROFILE_FILE).is_file() {
        return;
    }
    let old = [dll_dir.join("vise_wheel").join(OLD_PROFILE), dll_dir.join(OLD_PROFILE), exe_dir.join("plugins").join(OLD_PROFILE)];
    if let Some(from) = old.iter().find(|p| p.is_file()) {
        match std::fs::copy(from, &new) {
            Ok(_) => log::line(format!("brought the old profile over from {} (the old one is left there; delete it when you like)", from.display())),
            Err(e) => log::line(format!("could not copy the old profile from {} ({e})", from.display())),
        }
    }
}

static MODULE: AtomicUsize = AtomicUsize::new(0);
static STARTED: AtomicBool = AtomicBool::new(false);

fn module_path(module: usize) -> Option<PathBuf> {
    let mut buf = [0u16; 1024];
    // SAFETY: our own module handle and buffer.
    let n = unsafe { GetModuleFileNameW(module as HMODULE, buf.as_mut_ptr(), buf.len() as u32) } as usize;
    (n > 0 && n < buf.len()).then(|| PathBuf::from(String::from_utf16_lossy(&buf[..n])))
}

/// Called from DllMain on process attach.
pub fn attach(module: usize) {
    MODULE.store(module, Relaxed);
    if STARTED.swap(true, Relaxed) {
        return;
    }
    let _ = std::thread::Builder::new().name("wheel-gearbox-start".into()).spawn(start);
}

/// The file names this mod had before 0.9 (vise-wheel): the DLL, its folder, log, profile and SDL copy.
const OLD_DLL: &str = "vise_wheel.dll";
const OLD_PROFILE: &str = "vise-wheel-profile.json";

fn start() {
    let Some(dll) = module_path(MODULE.load(Relaxed)) else { return };
    let dll_dir = dll.parent().map(PathBuf::from).unwrap_or_default();
    let stem = dll.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| "wheel_gearbox".into());
    let data_dir = dll_dir.join(&stem);
    let _ = std::fs::create_dir_all(&data_dir);
    let exe_dir = module_path(0).and_then(|p| p.parent().map(PathBuf::from)).unwrap_or_default();
    let kept = log::keep_last(&data_dir.join(LOG_FILE));
    log::open(&data_dir.join(LOG_FILE));
    if let Err(e) = kept {
        log::line(e);
    }
    cabin::configure_names(&data_dir);
    // any panic in the mod is written to the log with where it happened (a crash used to leave no trace).
    std::panic::set_hook(Box::new(|info| {
        let thread = std::thread::current();
        log::line(format!("PANIC in {}: {info}", thread.name().unwrap_or("a game thread")));
    }));
    log::line(format!("{NAME} {VERSION} in {}", exe_dir.display()));
    // The same mod under its old name still in the mods folder: two of it would hook the game twice.
    if !stem.eq_ignore_ascii_case("vise_wheel") && dll_dir.join(OLD_DLL).is_file() {
        log::line(format!("{OLD_DLL} (this mod's old name) is still in {}: delete it. Staying off until then, so the game is not hooked twice", dll_dir.display()));
        let _ = std::thread::Builder::new().name("wheel-gearbox-overlay".into()).spawn(overlay::run);
        overlay::message(format!("delete mods\\{OLD_DLL} (old name of this mod)"), 30.0);
        return;
    }
    migrate_old_files(&dll_dir, &data_dir, &exe_dir);

    // The overlay's window has a thread of its own.
    let _ = std::thread::Builder::new().name("wheel-gearbox-overlay".into()).spawn(overlay::run);

    // Wait for the game image (a layer maps it after loading its mods).
    let waited = Instant::now();
    let base = loop {
        if let Some(b) = image::find_game() {
            break b;
        }
        if waited.elapsed() > Duration::from_secs(600) {
            log::line(format!("the game image (GTA VI {}) never appeared; nothing hooked", image::BUILD));
            return;
        }
        std::thread::sleep(Duration::from_millis(250));
    };
    log::line(format!("game image found at {base:#x} (build {})", image::BUILD));
    // Let the layer finish putting the image together (imports, protections) before reading code.
    std::thread::sleep(Duration::from_secs(3));
    // Under any other loader this changes nothing and does not wait.
    let Some(base) = wingvin::settle(base) else { return };

    let missing = natives::bind(base);
    if missing.is_empty() {
        log::line("game natives checked: all present");
    } else {
        log::line(format!("game natives not found (their features stay off): {}", missing.join(", ")));
    }

    // The tyre smoke does nothing until it is switched on in the menu.
    let _ = std::thread::Builder::new().name("wheel-gearbox-smoke".into()).spawn(move || smoke::run(base));

    // Prepare both hooks, then write them together with the game's threads held.
    let mut prepared = Vec::new();
    let tick_ok = natives::has(natives::Native::PLAYER_PED_ID);
    if tick_ok {
        // SAFETY: the game's code at a bound native.
        // Only reads, so another mod's hook here is kept: ours runs, then theirs.
        let entry = natives::address(natives::Native::PLAYER_PED_ID);
        match unsafe { hook::prepare_entry_chained(entry, &tick::PLAYER_PED_ID_PROLOGUE, tick::before) } {
            Ok((p, theirs)) => {
                prepared.push(p);
                if let Some(t) = theirs {
                    let who = hook::owner(t).unwrap_or_else(|| "a page outside any module; not sure which mod".into());
                    log::line(format!("frame tick: another mod hooks it too ({who}, at {t:#x}); ours runs first and hands every call on to it"));
                }
            }
            Err(e) => log::line(format!("frame tick not hookable: {e}")),
        }
    }
    let tick_hooked = !prepared.is_empty();
    // Raw steering: the game's own steering write for the player's car (see `steer`).
    // SAFETY: the game's mapped image; the prologue is checked before anything is written.
    let steer_ok = match unsafe { hook::prepare_entry(base + steer::SETTER, &steer::SETTER_PROLOGUE, steer::before) } {
        Ok(p) => {
            prepared.push(p);
            true
        }
        Err(e) => {
            log::line(format!("raw steering off (the game's input code is not as expected): {e}"));
            false
        }
    };
    // Steering at the game's last step (see `last_step`): your car with Raw steering on, and the tandem partner's.
    // SAFETY: the game's mapped image; the prologue is checked before anything is written.
    let last_step_ok = match unsafe { hook::prepare_entry(base + last_step::SET_STEER, &last_step::SET_STEER_PROLOGUE, last_step::before) } {
        Ok(p) => {
            prepared.push(p);
            true
        }
        Err(e) => {
            log::line(format!("steering at the last step not possible ({e}): the car steers as before"));
            false
        }
    };
    // The steering wheel inside the car (see `cabin_wheel`): does nothing until it is switched on in the menu.
    // SAFETY: the game's mapped image; the code there is checked before anything is written.
    let cabin_wheel_ok = match unsafe { cabin_wheel::prepare(base) } {
        Ok(p) => {
            prepared.push(p);
            true
        }
        Err(e) => {
            log::line(format!("wheel in the car: cannot turn with yours ({e}); it stays the game's own"));
            false
        }
    };
    // The driver's hands on that wheel (see `driver_hands`): does nothing until it is switched on in the menu.
    // SAFETY: the game's mapped image; the prologue is checked before anything is written.
    let hands_ok = match unsafe { hook::prepare_entry(base + driver_hands::POSE, &driver_hands::POSE_PROLOGUE, driver_hands::before) } {
        Ok(p) => {
            prepared.push(p);
            true
        }
        Err(e) => {
            log::line(format!("hands on the wheel: not possible ({e}); they stay the game's"));
            false
        }
    };
    let start_manual = input_start_manual(&data_dir, &dll_dir, &exe_dir);
    // SAFETY: the game's mapped image.
    let gear = unsafe { gearbox::prepare(base, start_manual, tick::in_car) };
    let gear_ok = match gear {
        Ok(p) => {
            prepared.push(p);
            true
        }
        Err(e) => {
            log::line(format!("gearbox off: {e}"));
            false
        }
    };
    // The wheel's buttons, hat, pedals and sticks as the game's own actions (truekeys' method).
    // SAFETY: the game's mapped image; every site checked before anything is written.
    let actions_press = match unsafe { actions::prepare(base) } {
        Ok((p, press)) => {
            prepared.extend(p);
            Some(press)
        }
        Err(e) => {
            log::line(format!("game actions off ({e}): the wheel's buttons and walking do not reach the game"));
            None
        }
    };
    // The drift camera, and the camera button's look at the view outside (truekeys' auto-center call).
    // SAFETY: the game's mapped image; checked before anything is written.
    let camera_ok = match unsafe { camera::prepare(base) } {
        Ok(p) => {
            prepared.push(p);
            true
        }
        Err(e) => {
            log::line(format!("drift camera off, and the camera button does not know the view outside: not hooked ({e})"));
            false
        }
    };
    // First person: the head that moves with the drive, and the camera button's way in and out.
    // SAFETY: the game's mapped image; checked before anything is written.
    let first_person_ok = match unsafe { first_person::prepare(base) } {
        Ok(p) => {
            prepared.push(p);
            true
        }
        Err(e) => {
            log::line(format!("moving first person off, and the camera button leaves first person out ({e})"));
            false
        }
    };
    // The wheel's controller state into the game's own controller (truekeys' pad writer).
    // SAFETY: the game's mapped image; every site checked before anything is written.
    let pad_ok = match unsafe { padwriter::prepare(base) } {
        Ok(p) => {
            prepared.extend(p);
            true
        }
        Err(e) => {
            log::line(format!("game controller not hooked ({e}): the wheel's buttons go through the game actions only"));
            false
        }
    };
    if !prepared.is_empty() {
        // SAFETY: freshly prepared on unchanged code.
        match unsafe { hook::commit(&prepared) } {
            Ok(()) => {
                // A loader may guard the game's code: what is there now counts, not that the write was tried.
                let there = prepared.iter().filter(|p| image::read(p.at, p.bytes.len()).as_deref() == Some(&p.bytes[..])).count();
                if there < prepared.len() {
                    log::line(format!("hooks: only {there} of {} are in the game's code; the loader did not let the others in, so what they do stays off whatever the next line says", prepared.len()));
                }
                log::line(format!(
                    "hooked: frame tick {}, gearbox {}, raw steering {}, steering at the last step {}, wheel in the car {}, hands on the wheel {}, camera {}, first person {}",
                    if tick_hooked { "yes" } else { "no" },
                    if gear_ok { "yes" } else { "no" },
                    if steer_ok { "yes" } else { "no" },
                    if last_step_ok { "yes" } else { "no" },
                    if cabin_wheel_ok { "yes" } else { "no" },
                    if hands_ok { "yes" } else { "no" },
                    if camera_ok { "yes" } else { "no" },
                    if first_person_ok { "yes" } else { "no" }
                ));
                cabin_wheel::INSTALLED.store(cabin_wheel_ok, Relaxed);
                driver_hands::INSTALLED.store(hands_ok, Relaxed);
                last_step::INSTALLED.store(last_step_ok, Relaxed);
                camera::INSTALLED.store(camera_ok, Relaxed);
                first_person::INSTALLED.store(first_person_ok, Relaxed);
                if gear_ok {
                    gearbox::installed();
                }
                if camera_ok {
                    log::line("car camera: left to the game and the loader (the mod's own follow is gone); only the drift camera turns it, when it is on");
                }
                if pad_ok {
                    padwriter::installed();
                    log::line("game controller: on (the wheel's buttons, pedals and sticks press the game's own controller while it has one; method from truekeys by FiveNine)");
                }
                if let Some(press) = actions_press {
                    actions::installed(press);
                    log::line(format!(
                        "game actions: on (the wheel's buttons, hat and walking press the game's own actions{}; method from truekeys by FiveNine)",
                        if press { "" } else { ", values only" }
                    ));
                }
            }
            Err(e) => log::line(format!("hooks not written: {e}")),
        }
    }
    if wingvin::hosted() {
        // Not both ways: a controller must go through the gearbox once.
        log::line("controller: WingVIn shows the mod every controller before the game gets it: controller shifting and the menu (View + Start)");
    } else {
        match xinput::install() {
            Ok(n) => log::line(format!("XInput: the program's XInputGetState goes through the mod ({n} import): controller shifting and the menu")),
            Err(e) => log::line(format!("XInput not hooked ({e}): no controller shifting, no controller menu combo")),
        }
    }
    match rumble::install() {
        Ok(n) => log::line(format!("rumble: what goes to the controller's motors is watched for the log ({n} import), nothing is changed")),
        Err(e) => log::line(format!("rumble: not watched ({e}), so the log cannot say whether the game sends any")),
    }
    match keyboard::start() {
        Ok(()) => log::line("keyboard: the arrows and Enter are kept from the game while the menu is open (keyboard hook)"),
        Err(e) => log::line(format!("keyboard hook not started ({e}): the menu's arrow keys also reach the game")),
    }
    overlay::message(format!("{NAME} {VERSION}"), 3.0);

    let _ = std::thread::Builder::new().name("wheel-gearbox-watchdog".into()).spawn(watchdog::run);
    input::run(data_dir, dll_dir, exe_dir);
}

/// The profile's `start_manual`, read once before the device thread starts.
fn input_start_manual(data_dir: &std::path::Path, dll_dir: &std::path::Path, exe_dir: &std::path::Path) -> bool {
    [data_dir.join(input::PROFILE_FILE), dll_dir.join(input::PROFILE_FILE), exe_dir.join("plugins").join(input::PROFILE_FILE)]
        .iter()
        .find_map(|p| crate::profile::Profile::load(p).ok())
        .is_some_and(|p| p.settings.start_manual)
}

/// # Safety
/// Called by the Windows loader.
#[no_mangle]
pub unsafe extern "system" fn DllMain(module: HMODULE, reason: u32, _reserved: *mut core::ffi::c_void) -> i32 {
    const DLL_PROCESS_ATTACH: u32 = 1;
    if reason == DLL_PROCESS_ATTACH {
        attach(module as usize);
    }
    1
}
