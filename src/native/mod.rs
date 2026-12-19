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

pub mod carmap;
pub mod fieldmap;
pub mod gearbox;
pub mod handling;
pub mod hook;
pub mod image;
pub mod input;
pub mod keyboard;
pub mod log;
pub mod natives;
pub mod roads;
pub mod overlay;
pub mod steer;
pub mod vehicle;
pub mod tick;
pub mod traffic;
pub mod watchdog;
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

/// What [`keep_jaxe_on_xinput`] did, for the log (0 nothing yet, 1 set, 2 left the user's own value alone).
static JAXE_PADS: AtomicUsize = AtomicUsize::new(0);

/// jaxe reads pads through SDL3 when it can load `SDL3.dll` (from the folder `JAXE_SDL_PATH` names, else beside
/// jaxe.exe), and through XInput otherwise. The wheel reaches the game as a pad only through XInput, and jaxe's
/// updates put `SDL3.dll` back beside jaxe.exe. So, before the game starts (mods load before jaxe maps the game, and
/// jaxe only starts its pads when the game asks for them), point `JAXE_SDL_PATH` at a folder with no SDL3 in it:
/// jaxe then falls back to XInput, whatever sits in its bin folder. A value the user set is left alone.
/// Only kernel32 calls here: this runs inside DllMain.
fn keep_jaxe_on_xinput(module: usize) {
    use windows_sys::Win32::System::Environment::{GetEnvironmentVariableW, SetEnvironmentVariableW};
    let name: Vec<u16> = "JAXE_SDL_PATH\0".encode_utf16().collect();
    let mut buf = [0u16; 8];
    // SAFETY: a terminated name and our own buffer.
    let present = unsafe { GetEnvironmentVariableW(name.as_ptr(), buf.as_mut_ptr(), buf.len() as u32) } > 0;
    if present {
        JAXE_PADS.store(2, Relaxed);
        return;
    }
    let Some(dll) = module_path(module) else { return };
    let stem = dll.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| "wheel_gearbox".into());
    // A folder that holds no SDL3.dll (it need not even exist: jaxe's load just fails and it uses XInput).
    let folder = dll.parent().map(PathBuf::from).unwrap_or_default().join(stem).join("jaxe-pads-xinput");
    let value: Vec<u16> = folder.as_os_str().to_string_lossy().encode_utf16().chain(std::iter::once(0)).collect();
    // SAFETY: terminated strings; this process's own environment.
    if unsafe { SetEnvironmentVariableW(name.as_ptr(), value.as_ptr()) } != 0 {
        JAXE_PADS.store(1, Relaxed);
    }
}

/// Called from DllMain on process attach.
pub fn attach(module: usize) {
    MODULE.store(module, Relaxed);
    if STARTED.swap(true, Relaxed) {
        return;
    }
    keep_jaxe_on_xinput(module);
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
    log::open(&data_dir.join(LOG_FILE));
    // 0.17.4: any panic in the mod is written to the log with where it happened (a crash used to leave no trace).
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
    match JAXE_PADS.load(Relaxed) {
        1 => log::line("asked jaxe to read pads through XInput (JAXE_SDL_PATH points at a folder without SDL3), so the wheel can be a pad"),
        2 => log::line("JAXE_SDL_PATH is set already: left as it is"),
        _ => {}
    }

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

    let missing = natives::bind(base);
    if missing.is_empty() {
        log::line("game natives checked: all present");
    } else {
        log::line(format!("game natives not found (their features stay off): {}", missing.join(", ")));
    }

    // Prepare both hooks, then write them together with the game's threads held.
    let mut prepared = Vec::new();
    let tick_ok = natives::has(natives::Native::PLAYER_PED_ID);
    if tick_ok {
        // SAFETY: the game's code at a bound native.
        match unsafe { hook::prepare_entry(natives::address(natives::Native::PLAYER_PED_ID), &tick::PLAYER_PED_ID_PROLOGUE, tick::before) } {
            Ok(p) => prepared.push(p),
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
    if !prepared.is_empty() {
        // SAFETY: freshly prepared on unchanged code.
        match unsafe { hook::commit(&prepared) } {
            Ok(()) => {
                log::line(format!(
                    "hooked: frame tick {}, gearbox {}, raw steering {}",
                    if tick_hooked { "yes" } else { "no" },
                    if gear_ok { "yes" } else { "no" },
                    if steer_ok { "yes" } else { "no" }
                ));
                if gear_ok {
                    gearbox::installed();
                }
            }
            Err(e) => log::line(format!("hooks not written: {e}")),
        }
    }
    match xinput::install() {
        Ok(n) => log::line(format!("XInput: the program's XInputGetState now goes through the wheel ({n} import)")),
        Err(e) => log::line(format!("XInput not hooked ({e}): no wheel-as-pad, no controller shifting")),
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
