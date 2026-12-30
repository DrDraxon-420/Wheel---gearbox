//! Looks at what the launcher sends to the controller's motors: its import of Windows' `XInputSetState`, the way
//! `xinput` takes `XInputGetState`. Every call goes on unchanged. What is seen here is what arrives at the controller; a
//! launcher that sends nothing without a controller, or sends it another way, looks the same as a game that sends nothing.

use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicUsize, Ordering::Relaxed};

use windows_sys::Win32::UI::Input::XboxController::XINPUT_VIBRATION;

const ERROR_DEVICE_NOT_CONNECTED: u32 = 1167;

type SetState = unsafe extern "system" fn(u32, *const XINPUT_VIBRATION) -> u32;

static ORIGINAL: AtomicUsize = AtomicUsize::new(0);
static INSTALLED: AtomicBool = AtomicBool::new(false);
static CALLS: AtomicU64 = AtomicU64::new(0);
/// What each controller was last told (strong motor in the low half, weak in the high half), and the strongest since the
/// last look: a short rumble between two looks is not missed.
static NOW: [AtomicU32; 4] = [const { AtomicU32::new(0) }; 4];
static MOST: [AtomicU32; 2] = [const { AtomicU32::new(0) }; 2];

unsafe extern "system" fn set_state(slot: u32, vibration: *const XINPUT_VIBRATION) -> u32 {
    let orig = ORIGINAL.load(Relaxed);
    if orig == 0 {
        return ERROR_DEVICE_NOT_CONNECTED;
    }
    if !vibration.is_null() {
        // SAFETY: the caller's struct, which Windows reads next.
        let v = unsafe { vibration.read_unaligned() };
        let (strong, weak) = (u32::from(v.wLeftMotorSpeed), u32::from(v.wRightMotorSpeed));
        if let Some(n) = NOW.get(slot as usize) {
            n.store(strong | weak << 16, Relaxed);
        }
        MOST[0].fetch_max(strong, Relaxed);
        MOST[1].fetch_max(weak, Relaxed);
        CALLS.fetch_add(1, Relaxed);
    }
    // SAFETY: the original import, same signature, the caller's own arguments.
    unsafe { std::mem::transmute::<usize, SetState>(orig)(slot, vibration) }
}

/// Points the program's `XInputSetState` import at [`set_state`].
pub fn install() -> Result<usize, String> {
    let n = super::xinput::patch_import("xinput", "XInputSetState", set_state as *const () as usize, &ORIGINAL)?;
    INSTALLED.store(true, Relaxed);
    Ok(n)
}

pub fn installed() -> bool {
    INSTALLED.load(Relaxed)
}

/// The motors (strong, weak), 0..1: the strongest since the last look, over all controllers.
pub fn motors() -> [f32; 2] {
    let mut most = [MOST[0].swap(0, Relaxed), MOST[1].swap(0, Relaxed)];
    for n in &NOW {
        let v = n.load(Relaxed);
        most = [most[0].max(v & 0xFFFF), most[1].max(v >> 16)];
    }
    most.map(|m| m as f32 / 65535.0)
}

/// How often the motors were set since the last time this was asked.
pub fn take_calls() -> u64 {
    CALLS.swap(0, Relaxed)
}
