//! The wheel's controller state into the game's own controller. The game's pad update writes each button,
//! trigger and stick of its controller through four small functions; the calls in the pad update go through ours,
//! which add the wheel's presses to what the real controller gave. The game then takes them as a controller's: every
//! car function works as it does on a pad (B the lights, the D-pad's radio and indicators, X the door), with no
//! XInput and whatever the loader.
//!
//! The game runs its pad update only while it has a controller device (larp gives one, jaxe through its pad input;
//! VODKA's keyboard mode may not). [`live`] says whether it ran lately; when it did not, the wheel falls back to the
//! action values (`actions`).
//!
//! Method and addresses from FiveNine's truekeys (GPL-3.0, github.com/FiveNine/truekeys,
//! `crates/controls/src/hooks.rs`: its pad writer), for the same game build; reimplemented here on our hook code.

use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicUsize, Ordering::Relaxed};

use super::hook::{self, Prepared};
use super::actions::{block, Block};
use super::tick::now_ms;
use crate::pad::Pad;

const WRITE_BUTTON: usize = 0x0439_EEB0;
const WRITE_TRIGGER: usize = 0x0439_EEF0;
const WRITE_LEFT_STICK: usize = 0x001F_EC90;
const WRITE_RIGHT_STICK: usize = 0x020C_D2B0;
const BUTTON_CALLS: [usize; 14] = [
    0x007A_4339, 0x007A_4350, 0x007A_4364, 0x007A_4378, 0x007A_438C, 0x007A_43A0, 0x007A_43B4, 0x007A_43CB, 0x007A_43E2,
    0x007A_43F6, 0x007A_440A, 0x007A_4421, 0x007A_4438, 0x007A_444E,
];
const LEFT_TRIGGER_CALL: usize = 0x007A_4494;
const RIGHT_TRIGGER_CALL: usize = 0x007A_44DD;
const LEFT_STICK_CALL: usize = 0x007A_4671;
const RIGHT_STICK_CALL: usize = 0x007A_4689;

/// XInput button bits and the game's pad-writer index for each (truekeys' table).
const INDEX: [(u16, u32); 14] = [
    (0x0100, 0x2), // LB
    (0x0200, 0x3), // RB
    (0x8000, 0x4), // Y
    (0x2000, 0x5), // B
    (0x1000, 0x6), // A
    (0x4000, 0x7), // X
    (0x0020, 0x8), // View
    (0x0040, 0x9), // LS
    (0x0080, 0xA), // RS
    (0x0010, 0xB), // Menu
    (0x0001, 0xC), // Up
    (0x0008, 0xD), // Right
    (0x0002, 0xE), // Down
    (0x0004, 0xF), // Left
];

static BASE: AtomicUsize = AtomicUsize::new(0);
static ON: AtomicBool = AtomicBool::new(false);
/// The wheel's buttons (`1 << writer index`), triggers, sticks (f32 bits; game axes, + down).
static HELD: AtomicU32 = AtomicU32::new(0);
static LT: AtomicU32 = AtomicU32::new(0);
static RT: AtomicU32 = AtomicU32::new(0);
static LX: AtomicU32 = AtomicU32::new(0);
static LY: AtomicU32 = AtomicU32::new(0);
static RX: AtomicU32 = AtomicU32::new(0);
static RY: AtomicU32 = AtomicU32::new(0);
/// When the game's pad update last ran, and when the real controller last did something (ms).
static RAN_AT: AtomicU64 = AtomicU64::new(0);
static REAL_AT: AtomicU64 = AtomicU64::new(0);
static RUNS: AtomicU32 = AtomicU32::new(0);
/// How far a real trigger or stick must go to count as someone using the controller.
const FAR: f32 = 0.5;

/// The pad update ran in the last 1.5 s: the wheel can press the game's controller. (300 ms flipped back
/// and forth every few seconds, the game skips its pad update now and then.)
pub fn live() -> bool {
    ON.load(Relaxed) && now_ms().saturating_sub(RAN_AT.load(Relaxed)) < 1500
}

/// When the real controller was last used (a button, or a trigger or stick pushed far), in `tick::now_ms`.
pub fn real_at() -> u64 {
    REAL_AT.load(Relaxed)
}

/// Pad update runs since the last call (for the log).
pub fn runs() -> u32 {
    RUNS.swap(0, Relaxed)
}

/// The wheel's controller state for the next pad updates (`None`: nothing from the wheel).
pub fn set(pad: Option<&Pad>) {
    let p = pad.copied().unwrap_or_default();
    let mut bits = 0u32;
    for (b, i) in INDEX {
        if p.buttons & b != 0 {
            bits |= 1 << i;
        }
    }
    let axis = |v: i16| (f32::from(v) / 32767.0).clamp(-1.0, 1.0);
    HELD.store(bits, Relaxed);
    LT.store((f32::from(p.left_trigger) / 255.0).to_bits(), Relaxed);
    RT.store((f32::from(p.right_trigger) / 255.0).to_bits(), Relaxed);
    // XInput's up is +; the game's is -
    LX.store(axis(p.lx).to_bits(), Relaxed);
    LY.store((-axis(p.ly)).to_bits(), Relaxed);
    RX.store(axis(p.rx).to_bits(), Relaxed);
    RY.store((-axis(p.ry)).to_bits(), Relaxed);
}

fn f(a: &AtomicU32) -> f32 {
    f32::from_bits(a.load(Relaxed))
}

fn real() {
    REAL_AT.store(now_ms(), Relaxed);
}

unsafe extern "system" fn write_button(device: *mut u8, index: u32, raw: u32) {
    let now = now_ms();
    if now != RAN_AT.load(Relaxed) {
        RAN_AT.store(now, Relaxed);
        RUNS.fetch_add(1, Relaxed);
    }
    // a button is no sign of someone driving (menus, the map): only the triggers and the left stick count
    let held = index < 32 && HELD.load(Relaxed) & (1 << index) != 0;
    let raw = if block() > Block::None { 0 } else { raw };
    // SAFETY: the stock function the redirected call was going to.
    let w: unsafe extern "system" fn(*mut u8, u32, u32) = unsafe { std::mem::transmute(BASE.load(Relaxed) + WRITE_BUTTON) };
    unsafe { w(device, index, if held { 1 } else { raw }) };
}

unsafe fn trigger(device: *mut u8, axis: u32, raw: f32, dz: f32, limit: f32, ours: f32) {
    let raw = if block() == Block::All { 0.0 } else { raw };
    if raw > FAR {
        real();
    }
    // SAFETY: the stock function the redirected call was going to.
    let w: unsafe extern "system" fn(*mut u8, u32, f32, f32, f32) = unsafe { std::mem::transmute(BASE.load(Relaxed) + WRITE_TRIGGER) };
    unsafe { w(device, axis, raw.max(ours), dz, limit) };
}

unsafe extern "system" fn write_left_trigger(device: *mut u8, axis: u32, raw: f32, dz: f32, limit: f32) {
    // SAFETY: passing the game's call on.
    unsafe { trigger(device, axis, raw, dz, limit, f(&LT)) };
}

unsafe extern "system" fn write_right_trigger(device: *mut u8, axis: u32, raw: f32, dz: f32, limit: f32) {
    // SAFETY: as above.
    unsafe { trigger(device, axis, raw, dz, limit, f(&RT)) };
}

fn stick(x: f32, y: f32, ox: f32, oy: f32) -> (f32, f32) {
    let (x, y) = if block() == Block::All { (0.0, 0.0) } else { (x, y) };
    if x.abs() > FAR || y.abs() > FAR {
        real();
    }
    // the wheel's stick when it is pushed, else the real one
    if ox.abs() > 0.05 || oy.abs() > 0.05 { (ox, oy) } else { (x, y) }
}

unsafe extern "system" fn write_left_stick(device: *mut u8, x: f32, y: f32) {
    let (x, y) = stick(x, y, f(&LX), f(&LY));
    // SAFETY: the stock function the redirected call was going to.
    let w: unsafe extern "system" fn(*mut u8, f32, f32) = unsafe { std::mem::transmute(BASE.load(Relaxed) + WRITE_LEFT_STICK) };
    unsafe { w(device, x, y) };
}

unsafe extern "system" fn write_right_stick(device: *mut u8, x: f32, y: f32) {
    // the camera stick is no sign of driving either, and rests while the menu is open
    let (x, y) = if block() > Block::None { (0.0, 0.0) } else { (x, y) };
    let (x, y) = if f(&RX).abs() > 0.05 || f(&RY).abs() > 0.05 { (f(&RX), f(&RY)) } else { (x, y) };
    // SAFETY: as above.
    let w: unsafe extern "system" fn(*mut u8, f32, f32) = unsafe { std::mem::transmute(BASE.load(Relaxed) + WRITE_RIGHT_STICK) };
    unsafe { w(device, x, y) };
}

/// The hooks, ready for [`hook::commit`]: all of them or none (another mod on a site, a different build).
///
/// # Safety
/// `base` is the mapped game image.
pub unsafe fn prepare(base: usize) -> Result<Vec<Prepared>, String> {
    BASE.store(base, Relaxed);
    let mut v = Vec::new();
    let sites = BUTTON_CALLS
        .iter()
        .map(|&s| (s, WRITE_BUTTON, write_button as *const () as usize))
        .chain([
            (LEFT_TRIGGER_CALL, WRITE_TRIGGER, write_left_trigger as *const () as usize),
            (RIGHT_TRIGGER_CALL, WRITE_TRIGGER, write_right_trigger as *const () as usize),
            (LEFT_STICK_CALL, WRITE_LEFT_STICK, write_left_stick as *const () as usize),
            (RIGHT_STICK_CALL, WRITE_RIGHT_STICK, write_right_stick as *const () as usize),
        ]);
    for (site, original, ours) in sites {
        // SAFETY: the game's image; checked before anything is written.
        v.push(unsafe { hook::prepare_redirect(base + site, 0xE8, base + original, &[], ours) }.map_err(|e| format!("pad writer: {e}"))?);
    }
    Ok(v)
}

/// After [`hook::commit`] wrote the prepared hooks.
pub fn installed() {
    ON.store(true, Relaxed);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn buttons_go_to_the_games_writer_indices() {
        set(Some(&Pad { buttons: 0x1000 | 0x0004, ly: 32767, ..Pad::default() }));
        let h = HELD.load(Relaxed);
        assert_eq!(h, (1 << 6) | (1 << 0xF), "A and D-pad left");
        assert!((f(&LY) + 1.0).abs() < 1e-4, "stick up is -1 in the game");
        set(None);
        assert_eq!(HELD.load(Relaxed), 0);
    }
}
