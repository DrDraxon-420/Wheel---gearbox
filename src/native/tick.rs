//! The game-side tick: runs inside the game's own `PLAYER_PED_ID` native (which the game's scripts call every
//! frame from their script threads), at most once per frame, so the natives below are called where the game itself
//! calls them. The hook placement is jaxe-coop's (GPL-3.0-or-later).
//!
//! Each tick: who drives what (every sixth tick), the wheel's controls written into the player's car (direct
//! inputs), and the car's motion for the force feedback and the overlay (every second tick).

use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicU8, Ordering::Relaxed};
use std::time::Instant;

use super::hook::Regs;
use super::log;
use super::natives::{self, Native};
use crate::mapper::{direct_write, Controls, DirectBrake, Reverse};

/// `push rsi; push rdi; push rbx; sub rsp, 30h`: the first instructions of the `PLAYER_PED_ID` handler in build
/// 1.0.2.1 (from jaxe-coop), which the hook moves.
pub const PLAYER_PED_ID_PROLOGUE: [u8; 7] = [0x56, 0x57, 0x53, 0x48, 0x83, 0xEC, 0x30];

/// The steering the game applied last tick and what was sent then (f32 bits, applied low, sent high, both
/// positive left), and when. The lock is measured against what the game applied: right after getting in, the game
/// can ignore the steering for a moment (0.18.2's log: sent +0.65, applied +0.00), which measured 18 degrees for a
/// 64 degree car.
pub static APPLIED: AtomicU64 = AtomicU64::new(0);
pub static APPLIED_MS: AtomicU64 = AtomicU64::new(0);

/// The steering the game applies now (positive left), if read in the last 100 ms and matching what was sent.
pub fn applied_steering() -> Option<f32> {
    if now_ms().saturating_sub(APPLIED_MS.load(Relaxed)) > 100 {
        return None;
    }
    let v = APPLIED.load(Relaxed);
    let (applied, sent) = (f32::from_bits(v as u32), f32::from_bits((v >> 32) as u32));
    ((applied - sent).abs() < 0.05).then_some(applied)
}

/// 0 = not known yet, 1 = on foot (or a passenger), 2 = driving.
pub static VEHICLE: AtomicU8 = AtomicU8::new(0);
static VEH: [AtomicU64; 2] = [AtomicU64::new(0), AtomicU64::new(0)];

// From the device thread.
pub static DIRECT_ENABLED: AtomicBool = AtomicBool::new(false);
pub static STEER_FLIP: AtomicBool = AtomicBool::new(false);
pub static BRAKE_PAD_ONLY: AtomicBool = AtomicBool::new(false);
pub static BRAKE_KEY: AtomicBool = AtomicBool::new(false);
/// steer, throttle, brake, handbrake as f32 bits, and when they were last published.
pub static CTRL: [AtomicU32; 4] = [const { AtomicU32::new(0) }; 4];
pub static CTRL_STAMP: AtomicU64 = AtomicU64::new(0);
/// The speed limiter or cruise is shaping the pedals: the throttle is written even at zero, so the pad's
/// own trigger cannot get past a closed cap, and a held brake is written.
pub static CRUISE_OWNS: AtomicBool = AtomicBool::new(false);

/// The steering value we last sent (left +, f32 bits).
pub static SENT_STEER: AtomicU32 = AtomicU32::new(0);

pub static INSANE_REVERSE: AtomicBool = AtomicBool::new(false);
/// Extra engine power wanted for the car you drive: f32 bits, 0 = stock, 0.5 = 1.5x.
pub static POWER_WANT: AtomicU32 = AtomicU32::new(0);
/// The menu's setting as last given and logged, without the added boost.
static POWER_SAID: AtomicU32 = AtomicU32::new(0);
/// The car the power was given to, the value, and when it was last given (the game puts its own back now and then,
/// so it is given again once a second, the way Nova does).
static POWER_ON: [AtomicU64; 2] = [AtomicU64::new(0), AtomicU64::new(0)];
static POWER_LAST: AtomicU32 = AtomicU32::new(0);
static POWER_AT: AtomicU64 = AtomicU64::new(0);
// To the device thread and the overlay.
/// Whether direct inputs were written this tick.
pub static DIRECT_ACTIVE: AtomicBool = AtomicBool::new(false);
/// The car's motion: forward, sideways, up (m/s), yaw (rad/s), in the air (0/1), pitch, roll (rad).
pub static TELEM: [AtomicU32; 7] = [const { AtomicU32::new(0) }; 7];
/// The player's vehicle object (its orientation is at +0x40: right, forward, up rows) and the handle it is for.
static BODY: [AtomicU64; 3] = [const { AtomicU64::new(0) }; 3];
pub static TELEM_STAMP: AtomicU64 = AtomicU64::new(0);

// Cost, for the log.
pub static TICK_COUNT: AtomicU64 = AtomicU64::new(0);
pub static TICK_US_SUM: AtomicU64 = AtomicU64::new(0);
pub static TICK_US_MAX: AtomicU64 = AtomicU64::new(0);

static TICKING: AtomicBool = AtomicBool::new(false);
static DEAD: AtomicBool = AtomicBool::new(false);
static LAST_TICK_MS: AtomicU64 = AtomicU64::new(0);
pub static TICKS: AtomicU64 = AtomicU64::new(0);
static LAST_WRITE: [AtomicU64; 4] = [const { AtomicU64::new(0) }; 4];
static DIRECT_FAILS: AtomicU32 = AtomicU32::new(0);
static LAST_IN_AIR: AtomicBool = AtomicBool::new(false);

const INPUT_THROTTLE: u32 = 0xEA01_51DC;
const INPUT_BRAKE: u32 = 0x0E83_633C;
const INPUT_STEER: u32 = 0x74D5_E091;
const INPUT_HANDBRAKE: u32 = 0x281E_61A5;
/// After a control is let go, zeros for this long so the car's input snaps back, then the control is handed back.
const LET_GO_MS: u64 = 120;
/// At most one tick this often (the game calls PLAYER_PED_ID many times a frame), when frames cannot be told apart.
const MIN_TICK_MS: u64 = 12;
/// While the game's steering writes mark the frames (driving), one tick a frame, at most this often: at any frame rate
/// (a 12 ms floor skipped frames above about 80 fps, and the game's inputs last one frame).
const MIN_FRAME_TICK_MS: u64 = 2;
/// The frame the last tick ran in (by [`super::steer::FRAMES`]).
static LAST_TICK_FRAME: AtomicU64 = AtomicU64::new(0);
/// When the in-air flag was last asked for (ms).
static IN_AIR_AT: AtomicU64 = AtomicU64::new(0);

pub fn now_ms() -> u64 {
    static EPOCH: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();
    EPOCH.get_or_init(Instant::now).elapsed().as_millis() as u64 + 1
}

/// The player's vehicle object (the address the handle leads to), 0 until the tick has found it.
pub fn vehicle_object() -> u64 {
    BODY[0].load(Relaxed)
}

/// The object of the car the player drives right now: 0 on foot, as a passenger, and until a new car's is found (when
/// [`vehicle_object`] is still the last car's).
pub fn my_car() -> u64 {
    let veh = vehicle_handle();
    let found = [BODY[1].load(Relaxed), BODY[2].load(Relaxed)];
    if veh != [0, 0] && veh == found { BODY[0].load(Relaxed) } else { 0 }
}

/// A steering input of the wheel's (`CTRL[0]`) as the game counts it: positive to the left.
pub fn left_positive(steer: f32) -> f32 {
    if STEER_FLIP.load(Relaxed) { steer } else { -steer }
}

/// The handle of the vehicle the player drives, or [0, 0].
pub fn vehicle_handle() -> [u64; 2] {
    if VEHICLE.load(Relaxed) != 2 {
        return [0, 0];
    }
    [VEH[0].load(Relaxed), VEH[1].load(Relaxed)]
}

/// For the gearbox: whether the player sits in a vehicle (as driver), by the game's own word.
pub fn in_car() -> Option<bool> {
    match VEHICLE.load(Relaxed) {
        2 => Some(true),
        1 => Some(false),
        _ => None,
    }
}

#[repr(C)]
struct Ctx {
    args: *mut u64,
    ret: *mut u64,
    argc: i32,
    retc: i32,
}

/// Runs before the `PLAYER_PED_ID` handler, in whichever script thread calls it.
///
/// # Safety
/// Called only by the hook's thunk, with its saved registers, on a game script thread.
pub unsafe extern "C" fn before(regs: *mut Regs) {
    // SAFETY: the thunk's saved registers; rcx is the native's context.
    let ctx = unsafe { (*regs).rcx } as *const Ctx;
    // SAFETY: the context the game's script VM passes its natives.
    if ctx.is_null() || unsafe { (*ctx).argc } < 0 || DEAD.load(Relaxed) {
        return;
    }
    // SAFETY: the thunk's saved registers.
    if super::wingvin::a_guarded_call(unsafe { (*regs).ret } as usize) {
        return;
    }
    let _inside = super::watchdog::Inside::new(super::watchdog::IN_TICK);
    let now = now_ms();
    let since = now.saturating_sub(LAST_TICK_MS.load(Relaxed));
    let frame = super::steer::FRAMES.load(Relaxed);
    let frames_live = now.saturating_sub(super::steer::FRAME_AT_MS.load(Relaxed)) < 100;
    let due = if frames_live {
        frame != LAST_TICK_FRAME.load(Relaxed) && since >= MIN_FRAME_TICK_MS
    } else {
        since >= MIN_TICK_MS
    };
    if !due {
        return;
    }
    // Our own PLAYER_PED_ID call comes through here too: never a tick inside a tick.
    if TICKING.swap(true, Relaxed) {
        return;
    }
    LAST_TICK_MS.store(now, Relaxed);
    LAST_TICK_FRAME.store(frame, Relaxed);
    let started = Instant::now();
    // SAFETY: on a game script thread, inside a native call of the game's own.
    let outcome = std::panic::catch_unwind(|| unsafe { tick(now) });
    if outcome.is_err() {
        DEAD.store(true, Relaxed);
        log::line("the game tick panicked; driving inputs and motion readings are off for the rest of this run");
    }
    let us = started.elapsed().as_micros() as u64;
    TICK_COUNT.fetch_add(1, Relaxed);
    TICK_US_SUM.fetch_add(us, Relaxed);
    TICK_US_MAX.fetch_max(us, Relaxed);
    TICKING.store(false, Relaxed);
}

fn entity(r: [u64; 4]) -> [u64; 2] {
    [r[0], r[1]]
}

/// # Safety
/// On a game script thread, inside the game's update.
unsafe fn tick(now: u64) {
    // SAFETY: the caller's promise (a game thread); does nothing unless the action hooks are in.
    unsafe { super::actions::step() };
    let n = TICKS.fetch_add(1, Relaxed);
    if n % 6 == 0 {
        // SAFETY: the caller's promise.
        unsafe { detect() };
    }
    let veh = [VEH[0].load(Relaxed), VEH[1].load(Relaxed)];
    let driving = VEHICLE.load(Relaxed) == 2 && veh != [0, 0];
    // SAFETY: the caller's promise.
    unsafe { power(now, if driving { veh } else { [0, 0] }) };
    // SAFETY: the caller's promise (a game thread).
    unsafe { super::carfx::update(if driving { veh } else { [0, 0] }, now) };
    // SAFETY: as above.
    unsafe { super::tyre_heat::update(if driving { veh } else { [0, 0] }, now) };
    // SAFETY: as above.
    unsafe { super::drift::update(if driving { veh } else { [0, 0] }, now) };
    unsafe { super::cabin::update(if driving { veh } else { [0, 0] }, now) };
    // SAFETY: as above.
    unsafe { super::tandem::update(if driving { veh } else { [0, 0] }, now) };
    // SAFETY: as above.
    unsafe { super::driver_hands::update(driving, now) };
    if !driving {
        DIRECT_ACTIVE.store(false, Relaxed);
        // SAFETY: the caller's promise.
        unsafe { super::smoke::update([0, 0], now) };
        return;
    }
    // SAFETY: the caller's promise.
    unsafe {
        direct(now, veh);
        if !DIRECT_ACTIVE.load(Relaxed) {
            blip_alone(veh);
        }
        motion(now, veh);
        super::smoke::update(veh, now);
    }
}

/// Extra engine power for the car you drive, through the game's own native (Nova's top speed setting):
/// given on getting in and once a second after, stock again on the car you leave if it is still there.
unsafe fn power(now: u64, veh: [u64; 2]) {
    if !natives::has(Native::SET_VEHICLE_CHEAT_POWER_INCREASE) {
        return;
    }
    let base = f32::from_bits(POWER_WANT.load(Relaxed));
    let base = if base.is_finite() { base.clamp(0.0, 4.0) } else { 0.0 };
    // the added boost comes and goes with the pressure (it writes its own log lines)
    let want = (base + super::turbo::added(now)).clamp(0.0, 4.0);
    let said = f32::from_bits(POWER_SAID.load(Relaxed));
    let on = [POWER_ON[0].load(Relaxed), POWER_ON[1].load(Relaxed)];
    if on != [0, 0] && (on != veh || want <= 0.0) {
        // SAFETY: entity = 2 cells (jaxe-coop's calls), float bits.
        unsafe {
            let there = natives::call(Native::DOES_ENTITY_EXIST, &[on[0], on[1]]).is_some_and(|r| r[0] as u8 != 0);
            if there {
                natives::call(Native::SET_VEHICLE_CHEAT_POWER_INCREASE, &[on[0], on[1], u64::from(0f32.to_bits())]);
            }
        }
        if said > 0.0 {
            log::line(if on != veh { "engine power: stock again (you left the car)" } else { "engine power: stock again" });
        }
        POWER_SAID.store(0, Relaxed);
        POWER_ON[0].store(0, Relaxed);
        POWER_ON[1].store(0, Relaxed);
    }
    if veh == [0, 0] || want <= 0.0 {
        return;
    }
    let same = on == veh && f32::from_bits(POWER_LAST.load(Relaxed)) == want;
    if same && now.saturating_sub(POWER_AT.load(Relaxed)) < 1000 {
        return;
    }
    // SAFETY: as above.
    if unsafe { natives::call(Native::SET_VEHICLE_CHEAT_POWER_INCREASE, &[veh[0], veh[1], u64::from(want.to_bits())]) }.is_none() {
        return;
    }
    if f32::from_bits(POWER_SAID.load(Relaxed)) != base {
        POWER_SAID.store(base.to_bits(), Relaxed);
        log::line(if base > 0.0 {
            format!("engine power: +{:.0}% (x{:.1}) through the game's power native", base * 100.0, 1.0 + base)
        } else {
            "engine power: stock again".to_string()
        });
    }
    POWER_ON[0].store(veh[0], Relaxed);
    POWER_ON[1].store(veh[1], Relaxed);
    POWER_LAST.store(want.to_bits(), Relaxed);
    POWER_AT.store(now, Relaxed);
}

/// The extra power set for `veh` in the menu and given to it now, 0 when none (0.5 = 1.5x). Without the added boost, which
/// is only there for moments.
pub fn power_of(veh: [u64; 2]) -> f32 {
    let on = [POWER_ON[0].load(Relaxed), POWER_ON[1].load(Relaxed)];
    if veh != [0, 0] && on == veh { f32::from_bits(POWER_SAID.load(Relaxed)) } else { 0.0 }
}

/// Who drives what: the player's vehicle, and whether the player sits in the driver's seat.
/// What the last detection saw (for the log when it disagrees with the gearbox): the player, the vehicle and the
/// driver's handles (first cell), and which step answered (0 nothing yet, 1 no player, 2 no vehicle, 3 vehicle).
pub static DIAG: [AtomicU64; 4] = [const { AtomicU64::new(0) }; 4];

unsafe fn detect() {
    // SAFETY: entity = 2 cells, bool = 1, int = 1 (jaxe-coop's calls).
    unsafe {
        let Some(me) = natives::call(Native::PLAYER_PED_ID, &[]).map(entity) else { return };
        DIAG[0].store(me[0], Relaxed);
        if me == [0, 0] {
            DIAG[3].store(1, Relaxed);
            VEHICLE.store(0, Relaxed);
            return;
        }
        let Some(veh) = natives::call(Native::GET_VEHICLE_PED_IS_USING, &[me[0], me[1], 0]).map(entity) else { return };
        DIAG[1].store(veh[0], Relaxed);
        if veh == [0, 0] {
            DIAG[3].store(2, Relaxed);
            VEHICLE.store(1, Relaxed);
            VEH[0].store(0, Relaxed);
            VEH[1].store(0, Relaxed);
            return;
        }
        // The driver's seat is -1; a passenger gets the on-foot controls (aiming, the radio wheel ...).
        let driver = natives::call(Native::GET_PED_IN_VEHICLE_SEAT, &[veh[0], veh[1], u64::from((-1i32) as u32)]).map(entity);
        DIAG[2].store(driver.map_or(u64::MAX, |d| d[0]), Relaxed);
        DIAG[3].store(3, Relaxed);
        let driving = driver.map_or(true, |d| d == me);
        VEH[0].store(veh[0], Relaxed);
        VEH[1].store(veh[1], Relaxed);
        VEHICLE.store(if driving { 2 } else { 1 }, Relaxed);
    }
}

/// The wheel's controls into the car (direct inputs). A control the wheel is not using is not written, so a real
/// controller still drives.
unsafe fn direct(now: u64, veh: [u64; 2]) {
    let stamp = CTRL_STAMP.load(Relaxed);
    if !DIRECT_ENABLED.load(Relaxed) || stamp == 0 || now.saturating_sub(stamp) > 250 {
        DIRECT_ACTIVE.store(false, Relaxed);
        return;
    }
    let c = |i: usize| f32::from_bits(CTRL[i].load(Relaxed));
    let reverse = if INSANE_REVERSE.load(Relaxed) {
        Reverse::Insane
    } else {
        Reverse::OnBrake
    };
    let brake = DirectBrake {
        pad_only: BRAKE_PAD_ONLY.load(Relaxed),
        brake_key: BRAKE_KEY.load(Relaxed),
        speed: f32::from_bits(TELEM[0].load(Relaxed)),
        reverse,
        h: super::gearbox::h_reverse(),
    };
    let wanted = direct_write(&Controls { steer: c(0), throttle: c(1), brake: c(2), handbrake: c(3) }, STEER_FLIP.load(Relaxed), brake);
    // The wheel's steering as the game takes it (left positive), centre included: raw steering carries it through
    // the game's own write, so near centre too the car steers by the wheel and not by the game.
    let raw = left_positive(c(0));
    SENT_STEER.store(raw.to_bits(), Relaxed);
    super::steer::WHEEL.store(raw.to_bits(), Relaxed);
    super::steer::WHEEL_AT_MS.store(now, Relaxed);
    super::steer::WHEEL_VALID.store(true, Relaxed);
    // While the hook carries the wheel, the mod writes no steering of its own (the game would add the two).
    let mut wanted = wanted;
    if CRUISE_OWNS.load(Relaxed) && brake.speed > 1.0 {
        wanted.throttle = Some(c(1).max(0.0));
        if c(2) > 0.0 {
            wanted.brake = Some(c(2));
        }
    }
    // The blip of a downshift (the wheels are let go meanwhile). Not over a brake that goes in as a negative throttle.
    if super::gearbox::blip_gas() && wanted.throttle.is_none_or(|t| t >= 0.0) {
        wanted.throttle = Some(1.0);
    }
    if super::cabin::blocks_drive() {
        // With the manual ignition off, never let a wheel or cruise request turn into throttle/reverse.
        // Braking stays available through the actual brake control.
        wanted.throttle = Some(0.0);
        wanted.brake = Some(c(2).max(0.0));
    }
    if super::steer::carrying(now) {
        wanted.steer = None;
    }
    let mut ok = true;
    for (i, (key, value)) in [(INPUT_STEER, wanted.steer), (INPUT_THROTTLE, wanted.throttle), (INPUT_BRAKE, wanted.brake), (INPUT_HANDBRAKE, wanted.handbrake)]
        .into_iter()
        .enumerate()
    {
        let last = LAST_WRITE[i].load(Relaxed);
        let value = match value {
            Some(v) => {
                LAST_WRITE[i].store(now, Relaxed);
                v
            }
            None if last != 0 && now.saturating_sub(last) <= LET_GO_MS => 0.0,
            None => continue,
        };
        // SAFETY: vehicle = 2 cells, key, float bits, int (jaxe-coop's call).
        // marked as ours: the raw-steering hook lets it through and replaces only the game's own steering
        let r = super::steer::ours(|| unsafe {
            natives::call(Native::SET_VEHICLE_CONTROL_INPUT_FLOAT, &[veh[0], veh[1], u64::from(key), u64::from(value.to_bits()), 0])
        });
        ok &= r.is_some();
    }
    if ok {
        DIRECT_FAILS.store(0, Relaxed);
        DIRECT_ACTIVE.store(true, Relaxed);
    } else {
        DIRECT_ACTIVE.store(false, Relaxed);
        if DIRECT_FAILS.fetch_add(1, Relaxed) + 1 == 20 {
            DIRECT_ENABLED.store(false, Relaxed);
            log::line("direct inputs switched off: the vehicle input native is missing");
        }
        return;
    }
    // What the game made of it, until the car's steering lock has been measured against it.
    if super::carmap::measured_lock_deg().is_some() {
        return;
    }
    // SAFETY: vehicle = 2 cells, answered by a float.
    if let Some(r) = unsafe { natives::call(Native::GET_VEHICLE_STEERING_ANGLE, &[veh[0], veh[1]]) } {
        let angle = f32::from_bits(r[0] as u32);
        if angle.is_finite() {
            APPLIED.store(u64::from(angle.to_bits()) | (u64::from(raw.to_bits()) << 32), Relaxed);
            APPLIED_MS.store(now, Relaxed);
        }
    }
}

/// The blip with a controller driving: only its gas, for as long as it lasts.
unsafe fn blip_alone(veh: [u64; 2]) {
    if !super::gearbox::blip_gas() || super::cabin::blocks_drive() {
        return;
    }
    // SAFETY: as in [`direct`].
    super::steer::ours(|| unsafe {
        natives::call(Native::SET_VEHICLE_CONTROL_INPUT_FLOAT, &[veh[0], veh[1], u64::from(INPUT_THROTTLE), u64::from(1.0f32.to_bits()), 0])
    });
}

/// The car's motion (speed in its own frame, spin, in the air), for the force feedback and the overlay.
unsafe fn motion(now: u64, veh: [u64; 2]) {
    // SAFETY: vehicle = 2 cells, bool = 1 (relative to the car); answers are vectors.
    let (speed, spin) = unsafe {
        (
            natives::call(Native::GET_ENTITY_SPEED_VECTOR, &[veh[0], veh[1], 1]),
            natives::call(Native::GET_ENTITY_ROTATION_VELOCITY, &[veh[0], veh[1]]),
        )
    };
    let (Some(speed), Some(spin)) = (speed, spin) else { return };
    let [side, forward, up] = natives::vec3(speed);
    let yaw = natives::vec3(spin)[2];
    let sane = [side, forward, up, yaw].iter().all(|v| v.is_finite()) && forward.abs() < 200.0 && side.abs() < 200.0 && yaw.abs() < 30.0;
    if !sane {
        return;
    }
    // About 20 times a second whatever the frame rate.
    let t = now_ms();
    if t.saturating_sub(IN_AIR_AT.load(Relaxed)) >= 50 {
        IN_AIR_AT.store(t, Relaxed);
        // SAFETY: vehicle = 2 cells, answered by a bool.
        if let Some(r) = unsafe { natives::call(Native::IS_ENTITY_IN_AIR, &[veh[0], veh[1]]) } {
            LAST_IN_AIR.store(r[0] as u32 != 0, Relaxed);
        }
    }
    let in_air = LAST_IN_AIR.load(Relaxed);
    // The body's attitude from the vehicle object's orientation (found once per car, the way the steering native
    // finds the car): pitch from the forward row's height, roll from the right row's.
    if BODY[1].load(Relaxed) != veh[0] || BODY[2].load(Relaxed) != veh[1] {
        // SAFETY: the caller's promise (a game script thread inside its update).
        let found = unsafe { super::vehicle::locate(veh) };
        super::steer::PLAYER_COMP.store(found.map_or(0, |l| l.1 as u64), Relaxed);
        let ent = found.map_or(0, |l| l.0);
        // Checked once per car: asking Windows on every tick cost milliseconds (jaxe's memory regions are huge).
        let ent = if ent != 0 && super::image::readable(ent + 0x40, 0x1c) { ent } else { 0 };
        BODY[0].store(ent as u64, Relaxed);
        BODY[1].store(veh[0], Relaxed);
        BODY[2].store(veh[1], Relaxed);
    }
    let (mut pitch, mut roll) = (0.0f32, 0.0f32);
    let ent = BODY[0].load(Relaxed) as usize;
    if ent != 0 {
        // SAFETY: checked readable when the car was found; the game's entity pool stays mapped.
        let (right_z, fwd_z) = unsafe { (((ent + 0x48) as *const f32).read_volatile(), ((ent + 0x58) as *const f32).read_volatile()) };
        if right_z.abs() <= 1.0 && fwd_z.abs() <= 1.0 {
            pitch = fwd_z.asin();
            roll = right_z.asin();
        }
    }
    for (cell, v) in TELEM.iter().zip([forward, side, up, yaw, if in_air { 1.0 } else { 0.0 }, pitch, roll]) {
        cell.store(v.to_bits(), Relaxed);
    }
    TELEM_STAMP.store(now, Relaxed);
}

/// Forward speed (m/s) of the player's car from the latest reading, 0 when not driving.
pub fn forward_speed() -> f32 {
    if VEHICLE.load(Relaxed) != 2 { 0.0 } else { f32::from_bits(TELEM[0].load(Relaxed)) }
}

/// The newest motion reading and its age, while driving.
pub fn telemetry() -> Option<(crate::ffb::Telemetry, std::time::Duration)> {
    if VEHICLE.load(Relaxed) != 2 {
        return None;
    }
    let stamp = TELEM_STAMP.load(Relaxed);
    if stamp == 0 {
        return None;
    }
    let f = |i: usize| f32::from_bits(TELEM[i].load(Relaxed));
    let age = std::time::Duration::from_millis(now_ms().saturating_sub(stamp));
    Some((
        crate::ffb::Telemetry { speed_fwd: f(0), speed_side: f(1), speed_up: f(2), yaw_rate: f(3), in_air: f(4) > 0.5, tyres: super::carmap::front_tyres() },
        age,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_partners_copy_gets_the_set_power_and_not_the_boost_of_the_moment() {
        POWER_ON[0].store(0x77, Relaxed);
        POWER_ON[1].store(0x88, Relaxed);
        POWER_SAID.store(0.5f32.to_bits(), Relaxed);
        POWER_LAST.store(2.6f32.to_bits(), Relaxed);
        assert_eq!(power_of([0x77, 0x88]), 0.5);
        assert_eq!(power_of([0x77, 0x99]), 0.0);
        for a in [&POWER_ON[0], &POWER_ON[1]] {
            a.store(0, Relaxed);
        }
        POWER_SAID.store(0, Relaxed);
        POWER_LAST.store(0, Relaxed);
    }
}
