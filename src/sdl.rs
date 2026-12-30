//! Reads every game controller (wheels, pedals, button boxes, gamepads) through a run-time loaded SDL3, so the
//! plugin has no link-time dependency and the same code works on Windows and Linux/Proton.

use std::collections::HashSet;
use std::ffi::{c_char, c_int, c_void, CStr, CString};
use std::path::PathBuf;
use std::time::{Duration, Instant};

use libloading::Library;

use crate::haptic::{HapticDevice, HapticFns};
use crate::mapper::DeviceSnapshot;
use crate::profile::DeviceKey;

#[repr(C)]
#[derive(Clone, Copy)]
struct SdlGuid {
    data: [u8; 16],
}

type Joy = *mut c_void;

const SDL_INIT_JOYSTICK: u32 = 0x0000_0200;
const RESCAN_EVERY: Duration = Duration::from_millis(1500);

struct Fns {
    init: unsafe extern "C" fn(u32) -> bool,
    set_hint: unsafe extern "C" fn(*const c_char, *const c_char) -> bool,
    get_joysticks: unsafe extern "C" fn(*mut c_int) -> *mut u32,
    free: unsafe extern "C" fn(*mut c_void),
    open: unsafe extern "C" fn(u32) -> Joy,
    close: unsafe extern "C" fn(Joy),
    name: unsafe extern "C" fn(Joy) -> *const c_char,
    guid: unsafe extern "C" fn(Joy) -> SdlGuid,
    num_axes: unsafe extern "C" fn(Joy) -> c_int,
    num_buttons: unsafe extern "C" fn(Joy) -> c_int,
    num_hats: unsafe extern "C" fn(Joy) -> c_int,
    axis: unsafe extern "C" fn(Joy, c_int) -> i16,
    button: unsafe extern "C" fn(Joy, c_int) -> bool,
    hat: unsafe extern "C" fn(Joy, c_int) -> u8,
    update: unsafe extern "C" fn(),
    connected: unsafe extern "C" fn(Joy) -> bool,
    get_error: unsafe extern "C" fn() -> *const c_char,
    guid_for_id: Option<unsafe extern "C" fn(u32) -> SdlGuid>,
}

unsafe fn load<T: Copy>(lib: &Library, name: &'static [u8]) -> Result<T, String> {
    let sym: libloading::Symbol<T> = unsafe { lib.get(name) }
        .map_err(|e| format!("SDL3 is missing {}: {e}", String::from_utf8_lossy(&name[..name.len() - 1])))?;
    Ok(*sym)
}

struct Open {
    id: u32,
    handle: Joy,
    guid: String,
    name: String,
    axes: i32,
    buttons: i32,
    hats: i32,
    index: u8,
    /// The first reading of each axis after opening, and whether each has moved from it since.
    first: Vec<i16>,
    settled: Vec<bool>,
}

pub struct Sdl {
    _lib: Library,
    f: Fns,
    haptic: Option<HapticFns>,
    open: Vec<Open>,
    last_scan: Option<Instant>,
    /// The file SDL3 was loaded from.
    pub loaded_from: PathBuf,
    /// When set, only devices with these GUIDs are opened and read (the rest cost polling time for nothing).
    only: Option<HashSet<String>>,
}

fn hex(guid: &SdlGuid) -> String {
    guid.data.iter().map(|b| format!("{b:02x}")).collect()
}

impl Sdl {
    /// Looks for SDL3 next to the given directories first, then on the normal library path.
    pub fn load(dirs: &[PathBuf]) -> Result<Sdl, String> {
        Self::load_from(Self::candidates(dirs))
    }

    /// Where SDL3 is looked for, in order.
    pub fn candidates(dirs: &[PathBuf]) -> Vec<PathBuf> {
        let file = if cfg!(windows) { "SDL3.dll" } else { "libSDL3.so.0" };
        let mut candidates: Vec<PathBuf> = dirs.iter().map(|d| d.join(file)).collect();
        candidates.push(PathBuf::from(file));
        if !cfg!(windows) {
            candidates.push(PathBuf::from("libSDL3.so"));
        }
        candidates
    }

    /// Loads the first of `candidates` that loads.
    pub fn load_from(candidates: Vec<PathBuf>) -> Result<Sdl, String> {

        let mut errors = Vec::new();
        let mut loaded_from = PathBuf::new();
        let lib = candidates
            .iter()
            .find_map(|p| match unsafe { Library::new(p) } {
                Ok(l) => {
                    loaded_from = p.clone();
                    Some(l)
                }
                Err(e) => {
                    errors.push(format!("{}: {e}", p.display()));
                    None
                }
            })
            .ok_or_else(|| format!("could not load SDL3 ({})", errors.join("; ")))?;

        // SAFETY: each symbol is looked up by its documented SDL3 name and typed as in SDL3's headers;
        // the library stays loaded for as long as `Fns` exists because `_lib` is kept in the struct.
        let f = unsafe {
            Fns {
                init: load(&lib, b"SDL_Init\0")?,
                set_hint: load(&lib, b"SDL_SetHint\0")?,
                get_joysticks: load(&lib, b"SDL_GetJoysticks\0")?,
                free: load(&lib, b"SDL_free\0")?,
                open: load(&lib, b"SDL_OpenJoystick\0")?,
                close: load(&lib, b"SDL_CloseJoystick\0")?,
                name: load(&lib, b"SDL_GetJoystickName\0")?,
                guid: load(&lib, b"SDL_GetJoystickGUID\0")?,
                num_axes: load(&lib, b"SDL_GetNumJoystickAxes\0")?,
                num_buttons: load(&lib, b"SDL_GetNumJoystickButtons\0")?,
                num_hats: load(&lib, b"SDL_GetNumJoystickHats\0")?,
                axis: load(&lib, b"SDL_GetJoystickAxis\0")?,
                button: load(&lib, b"SDL_GetJoystickButton\0")?,
                hat: load(&lib, b"SDL_GetJoystickHat\0")?,
                update: load(&lib, b"SDL_UpdateJoysticks\0")?,
                connected: load(&lib, b"SDL_JoystickConnected\0")?,
                get_error: load(&lib, b"SDL_GetError\0")?,
                guid_for_id: load(&lib, b"SDL_GetJoystickGUIDForID\0").ok(),
            }
        };

        let hint = CString::new("SDL_JOYSTICK_ALLOW_BACKGROUND_EVENTS").unwrap_or_default();
        let one = CString::new("1").unwrap_or_default();
        // SAFETY: valid NUL-terminated strings; the hint only affects input while the game window is not focused.
        unsafe {
            (f.set_hint)(hint.as_ptr(), one.as_ptr());
            if !(f.init)(SDL_INIT_JOYSTICK) {
                let msg = CStr::from_ptr((f.get_error)()).to_string_lossy().into_owned();
                return Err(format!("SDL_Init failed: {msg}"));
            }
        }
        // Force feedback is optional: an SDL without the haptic entry points just has no force feedback.
        // SAFETY: names and types as in SDL3's SDL_haptic.h and SDL_init.h.
        let haptic = unsafe {
            (|| -> Result<HapticFns, String> {
                Ok(HapticFns {
                    init_subsystem: load(&lib, b"SDL_InitSubSystem\0")?,
                    is_joystick_haptic: load(&lib, b"SDL_IsJoystickHaptic\0")?,
                    open_from_joystick: load(&lib, b"SDL_OpenHapticFromJoystick\0")?,
                    close: load(&lib, b"SDL_CloseHaptic\0")?,
                    features: load(&lib, b"SDL_GetHapticFeatures\0")?,
                    create_effect: load(&lib, b"SDL_CreateHapticEffect\0")?,
                    update_effect: load(&lib, b"SDL_UpdateHapticEffect\0")?,
                    run_effect: load(&lib, b"SDL_RunHapticEffect\0")?,
                    stop_effect: load(&lib, b"SDL_StopHapticEffect\0")?,
                    destroy_effect: load(&lib, b"SDL_DestroyHapticEffect\0")?,
                    set_gain: load(&lib, b"SDL_SetHapticGain\0")?,
                    set_autocenter: load(&lib, b"SDL_SetHapticAutocenter\0")?,
                    stop_all: load(&lib, b"SDL_StopHapticEffects\0")?,
                    get_error: f.get_error,
                    list: load(&lib, b"SDL_GetHaptics\0").ok(),
                    name_for_id: load(&lib, b"SDL_GetHapticNameForID\0").ok(),
                    open_id: load(&lib, b"SDL_OpenHaptic\0").ok(),
                    free: f.free,
                    status: load(&lib, b"SDL_GetHapticEffectStatus\0").ok(),
                })
            })()
            .ok()
        };
        Ok(Sdl { _lib: lib, f, haptic, open: Vec::new(), last_scan: None, loaded_from, only: None })
    }

    /// Reads only the devices with these GUIDs from now on (`None`: every device, as for mapping).
    pub fn restrict(&mut self, only: Option<HashSet<String>>) {
        if only != self.only {
            self.only = only;
            self.last_scan = None;
        }
    }

    fn rescan(&mut self) {
        let f = &self.f;
        let mut count: c_int = 0;
        // SAFETY: SDL_GetJoysticks returns an array of `count` ids that we copy and then free.
        let ids: Vec<u32> = unsafe {
            let p = (f.get_joysticks)(&mut count);
            if p.is_null() {
                Vec::new()
            } else {
                let v = std::slice::from_raw_parts(p, usize::try_from(count).unwrap_or(0)).to_vec();
                (f.free)(p.cast());
                v
            }
        };
        let wanted: HashSet<u32> = ids.iter().copied().collect();
        let only = &self.only;
        // matched without the name checksum (SDL's guid bytes 2-3): a driver that renames the device
        // ("G920 ..." -> "Logitech G920 ...") changes it, and the shifter stayed closed until it was set up again
        let allowed = |guid: &str| only.as_ref().is_none_or(|set| set.contains(guid) || set.iter().any(|g| loose_guid(g) == loose_guid(guid)));

        self.open.retain(|o| {
            // SAFETY: `handle` was returned by SDL_OpenJoystick and has not been closed yet.
            let alive = wanted.contains(&o.id) && allowed(&o.guid) && unsafe { (f.connected)(o.handle) };
            if !alive {
                unsafe { (f.close)(o.handle) };
            }
            alive
        });

        for id in ids {
            if self.open.iter().any(|o| o.id == id) {
                continue;
            }
            if let (Some(_), Some(g)) = (only, f.guid_for_id) {
                // SAFETY: id comes from SDL_GetJoysticks.
                if !allowed(&hex(&unsafe { g(id) })) {
                    continue;
                }
            }
            // SAFETY: id comes from SDL_GetJoysticks; every pointer SDL returns is checked before use.
            unsafe {
                let h = (f.open)(id);
                if h.is_null() {
                    continue;
                }
                let name_ptr = (f.name)(h);
                let name = if name_ptr.is_null() { String::from("unknown device") } else { CStr::from_ptr(name_ptr).to_string_lossy().into_owned() };
                self.open.push(Open {
                    id,
                    handle: h,
                    guid: hex(&(f.guid)(h)),
                    name,
                    axes: (f.num_axes)(h).max(0),
                    buttons: (f.num_buttons)(h).max(0),
                    hats: (f.num_hats)(h).max(0),
                    index: 0,
                    first: Vec::new(),
                    settled: Vec::new(),
                });
            }
        }

        self.open.sort_by(|a, b| (a.guid.as_str(), a.id).cmp(&(b.guid.as_str(), b.id)));
        let mut prev: Option<(String, u8)> = None;
        for o in &mut self.open {
            o.index = match &prev {
                Some((g, i)) if *g == o.guid => i + 1,
                _ => 0,
            };
            prev = Some((o.guid.clone(), o.index));
        }
    }

    /// Latest readings of every connected device. Rescans for plugged/unplugged devices every ~1.5 s.
    pub fn poll(&mut self) -> Vec<DeviceSnapshot> {
        // SAFETY: plain SDL calls with no arguments.
        unsafe { (self.f.update)() };
        if self.last_scan.map_or(true, |t| t.elapsed() >= RESCAN_EVERY) {
            self.rescan();
            self.last_scan = Some(Instant::now());
        }
        let f = &self.f;
        self.open
            .iter_mut()
            .map(|o| {
                // SAFETY: indices are below the counts SDL reported for this open joystick.
                let axes: Vec<i16> = unsafe { (0..o.axes).map(|i| (f.axis)(o.handle, i)).collect() };
                if o.first.len() != axes.len() {
                    o.first = axes.clone();
                    o.settled = vec![false; axes.len()];
                }
                for (i, &v) in axes.iter().enumerate() {
                    if !o.settled[i] && (i32::from(v) - i32::from(o.first[i])).abs() > 600 {
                        o.settled[i] = true;
                    }
                }
                // SAFETY: as above.
                unsafe {
                    DeviceSnapshot {
                        key: DeviceKey { guid: o.guid.clone(), index: o.index },
                        name: o.name.clone(),
                        axes,
                        buttons: (0..o.buttons).map(|i| (f.button)(o.handle, i)).collect(),
                        hats: (0..o.hats).map(|i| (f.hat)(o.handle, i)).collect(),
                        settled: o.settled.clone(),
                    }
                }
            })
            .collect()
    }
}

const SDL_INIT_HAPTIC: u32 = 0x0000_1000;

/// An open joystick, for opening its force feedback without SDL. Valid until the next [`Sdl::poll`].
pub struct Handle {
    pub joystick: *mut c_void,
    pub guid: String,
    pub name: String,
}

impl Handle {
    /// SDL reads it through DirectInput: byte 14 of its guid, the letter of the way it is read, is 0.
    pub fn by_directinput(&self) -> bool {
        self.guid.get(28..30) == Some("00")
    }

    /// USB vendor and product number from the guid (bytes 4-5 and 8-9, low byte first; the bytes after each are 0).
    pub fn vendor_product(&self) -> Option<(u16, u16)> {
        let word = |at: usize| u16::from_str_radix(self.guid.get(at..at + 4)?, 16).ok().map(u16::swap_bytes);
        (word(12)? == 0 && word(20)? == 0).then_some((word(8)?, word(16)?)).filter(|(v, _)| *v != 0)
    }
}

impl Sdl {
    /// The open joystick with this key.
    pub fn handle(&self, key: &DeviceKey) -> Option<Handle> {
        let o = self.open.iter().find(|o| o.guid == key.guid && o.index == key.index)?;
        Some(Handle { joystick: o.handle, guid: o.guid.clone(), name: o.name.clone() })
    }

    /// Devices (already seen by `poll`) that report force-feedback support, with their names.
    pub fn haptic_devices(&mut self) -> Vec<(DeviceKey, String)> {
        let Some(hf) = self.haptic else { return Vec::new() };
        // SAFETY: SDL_InitSubSystem takes a flag word; a second init only raises SDL's reference count.
        unsafe { (hf.init_subsystem)(SDL_INIT_HAPTIC) };
        self.open
            .iter()
            // SAFETY: `handle` is an open joystick.
            .filter(|o| unsafe { (hf.is_joystick_haptic)(o.handle) })
            .map(|o| (DeviceKey { guid: o.guid.clone(), index: o.index }, o.name.clone()))
            .collect()
    }

    /// Opens a device for force feedback. Keep this `Sdl` alive for as long as the device is used.
    pub fn open_haptic(&mut self, key: &DeviceKey) -> Result<HapticDevice, String> {
        let hf = self.haptic.ok_or("this SDL3 has no haptic support")?;
        let o = self.open.iter().find(|o| o.guid == key.guid && o.index == key.index).ok_or("that device is not connected")?;
        // SAFETY: `handle` is an open joystick; the returned pointer is checked before use.
        unsafe {
            (hf.init_subsystem)(SDL_INIT_HAPTIC);
            let mut h = (hf.open_from_joystick)(o.handle);
            if h.is_null() {
                let first = CStr::from_ptr((hf.get_error)()).to_string_lossy().into_owned();
                // The joystick driver SDL picked for this wheel may not do force feedback itself; the haptic list
                // (DirectInput devices) may still have it under the same name.
                h = open_by_name(&hf, &o.name);
                if h.is_null() {
                    return Err(format!("could not open force feedback on {}: {first}", o.name));
                }
            }
            let features = (hf.features)(h);
            Ok(HapticDevice { f: hf, h, features, name: o.name.clone() })
        }
    }
}

/// Opens the haptic device whose name matches `name` (ignoring case), or null.
///
/// # Safety
/// The function pointers in `hf` must belong to a loaded SDL3.
unsafe fn open_by_name(hf: &HapticFns, name: &str) -> *mut c_void {
    let (Some(list), Some(name_for_id), Some(open_id)) = (hf.list, hf.name_for_id, hf.open_id) else {
        return std::ptr::null_mut();
    };
    let mut count: c_int = 0;
    let ids = list(&mut count);
    if ids.is_null() {
        return std::ptr::null_mut();
    }
    let mut found = std::ptr::null_mut();
    for i in 0..usize::try_from(count).unwrap_or(0) {
        let id = *ids.add(i);
        let n = name_for_id(id);
        if n.is_null() {
            continue;
        }
        let n = CStr::from_ptr(n).to_string_lossy();
        if n.eq_ignore_ascii_case(name) || n.to_ascii_lowercase().contains(&name.to_ascii_lowercase()) {
            found = open_id(id);
            if !found.is_null() {
                break;
            }
        }
    }
    (hf.free)(ids.cast());
    found
}

impl Drop for Sdl {
    fn drop(&mut self) {
        for o in self.open.drain(..) {
            // SAFETY: handle is still open; the library is still loaded (dropped after this field loop).
            unsafe { (self.f.close)(o.handle) };
        }
    }
}

/// An SDL joystick guid without its name checksum (hex characters 4..8: bytes 2-3): the same device under a new
/// driver name matches.
pub fn loose_guid(guid: &str) -> String {
    if guid.len() >= 8 && guid.is_ascii() {
        format!("{}{}", &guid[..4], &guid[8..])
    } else {
        guid.to_string()
    }
}

#[cfg(test)]
mod loose_tests {
    #[test]
    fn a_guid_says_which_wheel_it_is_and_how_sdl_reads_it() {
        let h = |guid: &str| super::Handle { joystick: std::ptr::null_mut(), guid: guid.into(), name: String::new() };
        let g920 = h("030020ab6d04000062c2000000000000");
        assert_eq!((g920.vendor_product(), g920.by_directinput()), (Some((0x046d, 0xc262)), true));
        assert!(!h("030020ab6d04000062c2000000006800").by_directinput(), "read as raw HID");
        assert_eq!(h("05002345536f6d6520776865656c0000").vendor_product(), None, "a guid made from a name");
        assert_eq!(h("").vendor_product(), None);
    }

    #[test]
    fn a_renamed_g920_is_the_same_device() {
        assert_eq!(super::loose_guid("030000b86d04000062c2000000000000"), super::loose_guid("030020ab6d04000062c2000000000000"));
        assert_ne!(super::loose_guid("0300ee506e3400000500000000000000"), super::loose_guid("030020ab6d04000062c2000000000000"));
    }
}
