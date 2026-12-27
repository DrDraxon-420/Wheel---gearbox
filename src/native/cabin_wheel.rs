//! The steering wheel inside the car turns with the real one, degree for degree.
//!
//! The game turns it by its own steering, about 135 degrees at full lock, in one call a frame or so: game+0x3d00ca0 calls
//! game+0x528a820 (turn a part of a car) with the car in rcx, the part in edx (0x80 `steeringwheel`), the axis in r8d (4) and
//! the angle in xmm3 (radians, right positive). For the car the wheel drives, with a fresh angle, xmm3 becomes the real
//! wheel's angle. Nothing is written to the car and nothing has to be put back: without us the next call is the game's
//! own again. Where the call is and what it means was found by kipavy (gta6-wheel); WheelFFB (gorys4121) does the same.
//!
//! The game's driver holds on to the rim, so past about 135 degrees the arms would cross: see `driver_hands`.

use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering::Acquire, Ordering::Relaxed, Ordering::Release};

use super::hook::{self, Prepared, Regs};
use super::{image, log, tick};

const CALL: usize = 0x3d0_0ca0;
const TURN_PART: usize = 0x528_a820;
/// The code that loads the call's arguments, right up to it.
const ARGUMENTS_AT: usize = 0x3d0_0c6b;
const ARGUMENTS: [u8; CALL - ARGUMENTS_AT] = [
    0xC5, 0xFA, 0x10, 0x9E, 0x6C, 0x04, 0x00, 0x00, // vmovss xmm3, [rsi+0x46c]: the angle, the largest float when there is none
    0xC5, 0xF8, 0x2E, 0x1D, 0xD5, 0x62, 0x2C, 0x02, // vucomiss xmm3, [the largest float]
    0x75, 0x02, 0x7B, 0x30, // none: past the call
    0x48, 0x89, 0xF9, // mov rcx, rdi
    0xBA, 0x80, 0x00, 0x00, 0x00, // mov edx, 0x80
    0x41, 0xB8, 0x04, 0x00, 0x00, 0x00, // mov r8d, 4
    0xC6, 0x44, 0x24, 0x30, 0x00, // mov byte [rsp+0x30], 0
    0x48, 0xC7, 0x44, 0x24, 0x28, 0x00, 0x00, 0x00, 0x00, // mov qword [rsp+0x28], 0
    0xC6, 0x44, 0x24, 0x20, 0x01, // mov byte [rsp+0x20], 1
];
const PART_STEERING_WHEEL: u32 = 0x80;

/// An angle older than this (ms) is not used.
const FRESH_MS: u64 = 100;

/// Whether the call goes through us.
pub static INSTALLED: AtomicBool = AtomicBool::new(false);

/// The car whose wheel turns with the real one (0 = none), the angle (f32 bits, radians, right positive), and when it was
/// set (ms).
static CAR: AtomicU64 = AtomicU64::new(0);
static ANGLE: AtomicU32 = AtomicU32::new(0);
static ANGLE_AT: AtomicU64 = AtomicU64::new(0);

// For the log.
static USED: AtomicU64 = AtomicU64::new(0);
static OTHERS: AtomicU64 = AtomicU64::new(0);
static USED_FOR: AtomicU64 = AtomicU64::new(0);
/// The angle the game wanted and the one it got: the last, and at the furthest ours went (f32 bits, game low, ours high).
static LAST: AtomicU64 = AtomicU64::new(0);
static FURTHEST: AtomicU64 = AtomicU64::new(0);
/// The angle the wheel in the car was last turned to by us (f32 bits), and when (ms).
static SHOWN: AtomicU32 = AtomicU32::new(0);
static SHOWN_AT: AtomicU64 = AtomicU64::new(0);

/// How long after the last turn the wheel still counts as turned by us: a few of the game's slow frames.
const SHOWN_MS: u64 = 250;

/// The angle of the wheel in the car (radians, right positive) while it turns with the real one, for the driver's hands.
pub fn shown(now: u64) -> Option<f32> {
    let at = SHOWN_AT.load(Acquire);
    (at != 0 && now.saturating_sub(at) < SHOWN_MS).then(|| f32::from_bits(SHOWN.load(Relaxed)))
}

pub(super) fn show(angle: f32, now: u64) {
    SHOWN.store(angle.to_bits(), Relaxed);
    SHOWN_AT.store(now, Release);
}

fn pair(game: f32, ours: f32) -> u64 {
    u64::from(game.to_bits()) | u64::from(ours.to_bits()) << 32
}

fn degrees(p: u64) -> (f32, f32) {
    (f32::from_bits(p as u32).to_degrees(), f32::from_bits((p >> 32) as u32).to_degrees())
}

/// The angle to turn the part to, or `None` for the game's own.
fn decide(part: u32, now: u64, at: u64, angle: f32) -> Option<f32> {
    (part == PART_STEERING_WHEEL && now.saturating_sub(at) < FRESH_MS && angle.is_finite()).then_some(angle)
}

/// Checks the game's code and prepares the call.
///
/// # Safety
/// `base` is the mapped game image.
pub unsafe fn prepare(base: usize) -> anyhow::Result<Prepared> {
    let found = image::read(base + ARGUMENTS_AT, ARGUMENTS.len());
    if found.as_deref() != Some(&ARGUMENTS[..]) {
        anyhow::bail!("the game's code there is not as expected: another mod, or a different game build");
    }
    // SAFETY: the caller's image; the call itself is checked in there.
    unsafe { hook::prepare_call(base + CALL, base + TURN_PART, before) }
}

/// Before the game turns a car's steering wheel. Atomics only.
///
/// # Safety
/// Called only by the call's thunk, with its saved registers.
unsafe extern "C" fn before(regs: *mut Regs) {
    // SAFETY: the thunk's saved registers.
    let r = unsafe { &*regs };
    let car = CAR.load(Acquire);
    if car == 0 || r.rcx != car {
        OTHERS.fetch_add(1, Relaxed);
        return;
    }
    let at = ANGLE_AT.load(Acquire);
    let Some(ours) = decide(r.rdx as u32, tick::now_ms(), at, f32::from_bits(ANGLE.load(Relaxed))) else { return };
    // SAFETY: the call's fourth argument; the thunk loads the register from there when this returns.
    let game = unsafe { hook::saved_xmm_f32(regs, 3) };
    // SAFETY: as above.
    unsafe { hook::set_saved_xmm_f32(regs, 3, ours) };
    show(ours, tick::now_ms());
    let now = pair(game, ours);
    LAST.store(now, Relaxed);
    if ours.abs() > f32::from_bits((FURTHEST.load(Relaxed) >> 32) as u32).abs() {
        FURTHEST.store(now, Relaxed);
    }
    USED.fetch_add(1, Relaxed);
    USED_FOR.store(car, Relaxed);
}

/// The device thread's side.
#[derive(Default)]
pub struct Driver {
    car: u64,
    since: u64,
    told: bool,
}

impl Driver {
    /// Long enough at the wheel for the game to have turned it (ms).
    const SHOULD_HAVE: u64 = 10_000;

    /// One pass: `rim_deg` (right positive) while the wheel drives `car` and the switch is on, else `None`.
    pub fn step(&mut self, car: u64, rim_deg: Option<f32>, now: u64) {
        let Some(deg) = rim_deg.filter(|_| car != 0) else {
            CAR.store(0, Release);
            self.car = 0;
            return;
        };
        if car != self.car {
            *self = Driver { car, since: now, told: false };
            USED_FOR.store(0, Relaxed);
            OTHERS.store(0, Relaxed);
        }
        ANGLE.store(deg.to_radians().to_bits(), Relaxed);
        ANGLE_AT.store(now, Release);
        CAR.store(car, Release);
        if self.told {
            return;
        }
        if USED_FOR.load(Relaxed) == car {
            self.told = true;
            let (game, ours) = degrees(LAST.load(Relaxed));
            log::line(format!("wheel in the car: turns with yours in this car (the game wanted {game:+.0} degrees, yours is at {ours:+.0})"));
        } else if now.saturating_sub(self.since) >= Self::SHOULD_HAVE {
            self.told = true;
            log::line(format!(
                "wheel in the car: the game has not turned this car's wheel in 10 s where the mod looks ({} calls for other cars): it stays the game's own",
                OTHERS.load(Relaxed)
            ));
        }
    }
}

/// The counts since the last call, for the log.
pub fn report(secs: f64) -> Option<String> {
    let used = USED.swap(0, Relaxed);
    let (game, ours) = degrees(FURTHEST.swap(0, Relaxed));
    (used > 0).then(|| format!("wheel in the car: turned {used} times ({:.0} a second); at the furthest yours was at {ours:+.0} degrees, where the game wanted {game:+.0}", used as f64 / secs.max(0.001)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_steering_wheel_turns_and_only_with_a_fresh_angle() {
        assert_eq!(decide(0x80, 1_050, 1_000, 4.0), Some(4.0));
        assert_eq!(decide(0x7f, 1_050, 1_000, 4.0), None, "another part");
        assert_eq!(decide(0x80, 1_100, 1_000, 4.0), None, "an old angle");
        assert_eq!(decide(0x80, 1_050, 1_000, f32::NAN), None);
    }
}

/// The call as the game makes it, with a stand-in for the function, on Windows (or under Wine).
#[cfg(all(test, windows))]
mod hooked {
    use super::*;
    use windows_sys::Win32::System::Memory::{VirtualAlloc, MEM_COMMIT, MEM_RESERVE, PAGE_EXECUTE_READWRITE};

    #[test]
    fn the_wheel_in_your_own_car_gets_your_angle_and_no_other_does() {
        // sub rsp,0x28; call +7; add rsp,0x28; ret; int3; int3 | vmovaps xmm0,xmm3; ret
        let code = [0x48, 0x83, 0xEC, 0x28, 0xE8, 0x07, 0, 0, 0, 0x48, 0x83, 0xC4, 0x28, 0xC3, 0xCC, 0xCC, 0xC5, 0xF8, 0x28, 0xC3, 0xC3];
        // SAFETY: a fresh page of ours, not running.
        let page = unsafe {
            let p = VirtualAlloc(std::ptr::null(), 4096, MEM_COMMIT | MEM_RESERVE, PAGE_EXECUTE_READWRITE) as *mut u8;
            std::ptr::copy_nonoverlapping(code.as_ptr(), p, code.len());
            let hooked = hook::prepare_call(p as usize + 4, p as usize + 16, before).unwrap();
            std::ptr::copy_nonoverlapping(hooked.bytes.as_ptr(), hooked.at as *mut u8, hooked.bytes.len());
            p
        };
        // SAFETY: the code above.
        let game: extern "C" fn(u64, u32, u32, f32) -> f32 = unsafe { std::mem::transmute(page) };
        let (mine, other) = (0x5000_0000u64, 0x5000_1000u64);
        assert_eq!(game(mine, 0x80, 4, 0.7), 0.7, "switched off");
        let mut d = Driver::default();
        d.step(mine, Some(270.0), tick::now_ms());
        assert_eq!(game(mine, 0x80, 4, 0.7), 270f32.to_radians());
        assert_eq!(game(other, 0x80, 4, 0.7), 0.7);
        assert_eq!(game(mine, 0x20, 4, 0.7), 0.7, "a door");
        assert!(report(1.0).unwrap().contains("yours was at +270 degrees, where the game wanted +40"));
        d.step(mine, None, tick::now_ms());
        assert_eq!(game(mine, 0x80, 4, 0.7), 0.7);
    }
}
