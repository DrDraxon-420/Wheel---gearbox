//! The wheel as a gamepad, and the gearbox's controller buttons, through Windows' XInput.
//!
//! The host program (jaxe) imports `XInputGetState` from `xinput1_4.dll`; this module points that one import at
//! [`get_state`] (a pointer swap in the program's import table, nothing in Windows' DLL is touched). There every pad
//! is joined into the first slot (jaxe joins them into its one player anyway), the wheel's pad is added, and the
//! gearbox takes its shift and clutch buttons out (Manual 6's rules). Slots 1 to 3 then report no pad, so nothing is
//! counted twice.
//!
//! jaxe only reads XInput when no `SDL3.dll` sits beside `jaxe.exe` (with one it reads pads through SDL): [`calls`]
//! tells whether this path is used at all.

use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicUsize, Ordering::Relaxed};
use std::sync::Mutex;
use std::time::Instant;

use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::Memory::{VirtualProtect, PAGE_READWRITE};
use windows_sys::Win32::UI::Input::XboxController::{XINPUT_GAMEPAD, XINPUT_STATE};

use super::{gearbox, tick::now_ms};
use crate::pad::Pad;

const ERROR_SUCCESS: u32 = 0;
const ERROR_DEVICE_NOT_CONNECTED: u32 = 1167;

type GetState = unsafe extern "system" fn(u32, *mut XINPUT_STATE) -> u32;

static ORIGINAL: AtomicUsize = AtomicUsize::new(0);
static CALLS: AtomicU64 = AtomicU64::new(0);
static PACKET: AtomicU32 = AtomicU32::new(1);
static JOIN: AtomicBool = AtomicBool::new(true);
/// The wheel's pad and when it was last set (ms); stale after 250 ms.
static VPAD: Mutex<(Pad, u64)> = Mutex::new((Pad { buttons: 0, left_trigger: 0, right_trigger: 0, lx: 0, ly: 0, rx: 0, ry: 0 }, 0));
static LAST: Mutex<Pad> = Mutex::new(Pad { buttons: 0, left_trigger: 0, right_trigger: 0, lx: 0, ly: 0, rx: 0, ry: 0 });

/// The real controllers' buttons as last read (joined), and when (ms); for the menu and the menu's combo.
static REAL_BUTTONS: AtomicU32 = AtomicU32::new(0);
static REAL_SEEN: AtomicU64 = AtomicU64::new(0);
/// The tuning menu is open: the D-pad, face buttons, shoulders, Start and View drive it and do not reach the game
/// (the sticks and triggers still do, so a controller player can keep driving).
static CAPTURE: AtomicBool = AtomicBool::new(false);
/// Held back from the game while View is down, so View + Start (the menu's combo) never opens the pause menu.
const MENU_COMBO_START: u16 = 0x0010;
const MENU_COMBO_VIEW: u16 = 0x0020;

/// The real controllers' buttons (XInput bits) if a controller was read in the last half second.
pub fn real_buttons() -> Option<u16> {
    (now_ms().saturating_sub(REAL_SEEN.load(Relaxed)) < 500).then(|| REAL_BUTTONS.load(Relaxed) as u16)
}

pub fn set_capture(on: bool) {
    CAPTURE.store(on, Relaxed);
}

/// How many times the game side asked for a pad through XInput.
pub fn calls() -> u64 {
    CALLS.load(Relaxed)
}

/// The wheel's pad for the next reads (`None` lets go of it).
pub fn set_virtual(pad: Option<Pad>) {
    if let Ok(mut g) = VPAD.lock() {
        *g = match pad {
            Some(p) => (p, now_ms()),
            None => (Pad::default(), 0),
        };
    }
}

pub fn set_join(join: bool) {
    JOIN.store(join, Relaxed);
}

fn to_pad(g: &XINPUT_GAMEPAD) -> Pad {
    Pad { buttons: g.wButtons, left_trigger: g.bLeftTrigger, right_trigger: g.bRightTrigger, lx: g.sThumbLX, ly: g.sThumbLY, rx: g.sThumbRX, ry: g.sThumbRY }
}

fn to_gamepad(p: &Pad) -> XINPUT_GAMEPAD {
    XINPUT_GAMEPAD { wButtons: p.buttons, bLeftTrigger: p.left_trigger, bRightTrigger: p.right_trigger, sThumbLX: p.lx, sThumbLY: p.ly, sThumbRX: p.rx, sThumbRY: p.ry }
}

unsafe extern "system" fn get_state(slot: u32, state: *mut XINPUT_STATE) -> u32 {
    let _inside = super::watchdog::Inside::new(super::watchdog::IN_XINPUT);
    CALLS.fetch_add(1, Relaxed);
    let orig = ORIGINAL.load(Relaxed);
    if orig == 0 || state.is_null() {
        return ERROR_DEVICE_NOT_CONNECTED;
    }
    // SAFETY: the original import, same signature.
    let orig: GetState = unsafe { std::mem::transmute(orig) };
    let join = JOIN.load(Relaxed);
    if slot != 0 {
        if join {
            return ERROR_DEVICE_NOT_CONNECTED;
        }
        // SAFETY: passing the caller's arguments on.
        return unsafe { orig(slot, state) };
    }
    let mut any = false;
    let mut pad = Pad::default();
    for s in 0..if join { 4 } else { 1 } {
        // SAFETY: a zeroed struct of ours.
        let mut st: XINPUT_STATE = unsafe { std::mem::zeroed() };
        // SAFETY: the original function with our struct.
        if unsafe { orig(s, &mut st) } == ERROR_SUCCESS {
            any = true;
            pad = pad.merge(to_pad(&st.Gamepad));
        }
    }
    if any {
        REAL_BUTTONS.store(u32::from(pad.buttons), Relaxed);
        REAL_SEEN.store(now_ms(), Relaxed);
    }
    // The real controller's buttons alone: only these can be controller shift buttons (a wheel has paddles, and its
    // B is the game's B: map, pause menu).
    let real_buttons = u32::from(pad.buttons);
    let wheel = VPAD.lock().ok().and_then(|g| (g.1 != 0 && now_ms().saturating_sub(g.1) < 250).then_some(g.0));
    if let Some(w) = wheel {
        any = true;
        pad = pad.merge(w);
    }
    if !any {
        return ERROR_DEVICE_NOT_CONNECTED;
    }
    if pad.buttons & MENU_COMBO_VIEW != 0 {
        pad.buttons &= !MENU_COMBO_START;
    }
    if CAPTURE.load(Relaxed) {
        // everything but the sticks and triggers: D-pad, Start, View, LB, RB, A, B, X, Y (LS/RS clicks stay)
        pad.buttons &= 0x00C0;
    }
    if gearbox::is_installed() {
        let lt = f32::from(pad.left_trigger) / 255.0;
        let rt = f32::from(pad.right_trigger) / 255.0;
        pad.buttons = gearbox::filter_pad(u32::from(pad.buttons), real_buttons, lt, rt, Instant::now()) as u16;
    }
    if let Ok(mut last) = LAST.lock() {
        if *last != pad {
            *last = pad;
            PACKET.fetch_add(1, Relaxed);
        }
    }
    // SAFETY: the caller's struct.
    unsafe {
        (*state).dwPacketNumber = PACKET.load(Relaxed);
        (*state).Gamepad = to_gamepad(&pad);
    }
    ERROR_SUCCESS
}

fn rd<T: Copy>(at: usize) -> T {
    // SAFETY: callers only read inside the loaded program's own headers and import tables.
    unsafe { (at as *const T).read_unaligned() }
}

fn c_name(at: usize) -> String {
    let mut v = Vec::new();
    for i in 0..256 {
        let b: u8 = rd(at + i);
        if b == 0 {
            break;
        }
        v.push(b);
    }
    String::from_utf8_lossy(&v).into_owned()
}

/// Points the program's imports of `function` (from DLLs whose name starts with `dll_prefix`) at `hook`; the
/// original goes into `original`. Returns how many import slots were changed.
fn patch_import(dll_prefix: &str, function: &str, hook: usize, original: &AtomicUsize) -> Result<usize, String> {
    // SAFETY: the running program's own module handle.
    let base = unsafe { GetModuleHandleW(std::ptr::null()) } as usize;
    if base == 0 {
        return Err("no program module".into());
    }
    if rd::<u16>(base) != 0x5A4D {
        return Err("the program has no MZ header".into());
    }
    let nt = base + rd::<u32>(base + 0x3C) as usize;
    if rd::<u32>(nt) != 0x0000_4550 {
        return Err("the program has no PE header".into());
    }
    let optional = nt + 24;
    if rd::<u16>(optional) != 0x20B {
        return Err("not a 64-bit program".into());
    }
    // DataDirectory[1] (imports) of a PE32+ optional header.
    let import_rva = rd::<u32>(optional + 112 + 8) as usize;
    if import_rva == 0 {
        return Err("the program imports nothing".into());
    }
    let mut patched = 0;
    let mut desc = base + import_rva;
    loop {
        let original_first = rd::<u32>(desc) as usize;
        let name = rd::<u32>(desc + 12) as usize;
        let first = rd::<u32>(desc + 16) as usize;
        if name == 0 && first == 0 {
            break;
        }
        let dll = c_name(base + name).to_ascii_lowercase();
        if dll.starts_with(dll_prefix) {
            let lookup = if original_first != 0 { original_first } else { first };
            let mut i = 0usize;
            loop {
                let entry: u64 = rd(base + lookup + i * 8);
                if entry == 0 {
                    break;
                }
                if entry & (1 << 63) == 0 {
                    let fname = c_name(base + (entry as usize & 0x7FFF_FFFF) + 2);
                    if fname == function {
                        let slot = base + first + i * 8;
                        let mut old = 0;
                        // SAFETY: an import slot of the program; made writable for one pointer, then put back.
                        unsafe {
                            if VirtualProtect(slot as *const _, 8, PAGE_READWRITE, &mut old) == 0 {
                                return Err(format!("could not make the import of {dll} writable"));
                            }
                            let current = (slot as *const usize).read_volatile();
                            if current != hook {
                                original.store(current, Relaxed);
                                (slot as *mut usize).write_volatile(hook);
                            }
                            VirtualProtect(slot as *const _, 8, old, &mut old);
                        }
                        patched += 1;
                    }
                }
                i += 1;
            }
        }
        desc += 20;
    }
    if patched == 0 {
        Err(format!("the program does not import {function}"))
    } else {
        Ok(patched)
    }
}

/// Points the program's `XInputGetState` import (from any `xinput*.dll`) at [`get_state`]. Returns how many import
/// slots were changed.
pub fn install() -> Result<usize, String> {
    patch_import("xinput", "XInputGetState", get_state as *const () as usize, &ORIGINAL)
}
