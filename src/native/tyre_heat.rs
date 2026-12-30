//! Tyre heat, the game side: the rules are in `crate::tyre_heat`.
//!
//! On the game's script thread: how fast each tyre slides comes from the car map, what is fitted (its slots, and the list of
//! all its parts for what a trainer put beside them) and whether the tyres can burst from the game's own natives. A tyre with too much pressure is burst with the game's own command, and read back; the
//! repair button uses the game's own repair. Only the car you drive, and only cars with four wheels heat up.
//!
//! Less grip when hot goes through each wheel's grip multiplier (wheel+0xbe0, normally 1), which DriveLab found with the
//! places around it (MIT; their finding, our code). The function at game+0x5191270 sets it once every physics step, starting
//! from what is there, and the tyre calculation of the same step multiplies the grip by it. So ours goes in when that
//! function returns, and the game's own number goes back before it runs again. It runs for every car: one pointer compared,
//! no lock, no log. The hook goes in when Tyre heat is first used, never before, and not at all when another mod is there.

use std::cell::RefCell;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicUsize, Ordering::Acquire, Ordering::Relaxed, Ordering::Release};
use std::sync::Mutex;

use super::carfx::{self, bits, on, yes};
use super::hook::{self, Regs};
use super::natives::{self, Native};
use super::{carmap, image, log, overlay, tandem, tick};
use crate::extras;
use crate::tyre_heat::{beside, Fitted, Kind, Rub, Tyre, NAMES, NUMBERS, SLOTS};

// ---- from the menu and the buttons
pub static ENABLED: AtomicBool = AtomicBool::new(false);
/// Seconds of drifting.
pub static LIFE: AtomicU32 = AtomicU32::new(180);
/// Index into `crate::tyre_heat::BURSTS`.
pub static BURST: AtomicU32 = AtomicU32::new(0);
static REPAIR: AtomicBool = AtomicBool::new(false);

/// The repair button, in the menu or on the wheel.
pub fn repair() {
    REPAIR.store(true, Relaxed);
}

// ---- to the gauge
static SHOWN: AtomicBool = AtomicBool::new(false);
static HEAT: [AtomicU32; 4] = [const { AtomicU32::new(0) }; 4];
static PRESSURE: [AtomicU32; 4] = [const { AtomicU32::new(0) }; 4];
static BULLETPROOF: AtomicBool = AtomicBool::new(false);

/// The four tyres (front left, front right, rear left, rear right) while they heat up, `None` when that is off or this is
/// not a car with four wheels.
pub fn tyres() -> Option<[Tyre; 4]> {
    SHOWN.load(Relaxed).then(|| std::array::from_fn(|i| Tyre { heat: f32::from_bits(HEAT[i].load(Relaxed)), pressure: f32::from_bits(PRESSURE[i].load(Relaxed)) }))
}

/// Whether the car you drive has tyres that do not burst.
pub fn bulletproof() -> bool {
    BULLETPROOF.load(Relaxed)
}

/// Whether a front tyre has less grip than the game gave it: no time to read the car's own grip from it.
pub fn fronts_weakened() -> bool {
    tyres().is_some_and(|t| t[..2].iter().any(|t| t.grip() < 1.0))
}

// ---- the game thread

/// How long after the command a burst (or a repair) is read back, and how many refusals end it for this car.
const LOOK_BACK_MS: u64 = 300;
const REFUSALS: u32 = 3;
/// How often the car's slots are read, and the list of all its parts.
const SLOTS_MS: u64 = 2000;
const LIST_MS: u64 = 5000;

struct Heat {
    car: [u64; 2],
    tyres: [Tyre; 4],
    /// How long each has slid since it was new (for the log), seconds.
    slid: [f32; 4],
    kinds: [Kind; 2],
    fitted: Option<Fitted>,
    /// The tyre parts none of the slots shows; `None` until the list of all parts was read.
    beside: Option<Vec<u32>>,
    bulletproof: Option<bool>,
    at: u64,
    fitted_at: u64,
    listed_at: u64,
    checked_at: u64,
    /// Since when you are out of it (0: in it).
    left: u64,
    /// Tyres told to burst, and when.
    bursting: [u64; 4],
    refused: u32,
    /// When the repair is to be read back.
    repaired: u64,
}

impl Heat {
    const NEW: Heat = Heat {
        car: [0, 0],
        tyres: [Tyre { heat: 0.0, pressure: 0.0 }; 4],
        slid: [0.0; 4],
        kinds: [Kind::Unknown; 2],
        fitted: None,
        beside: None,
        bulletproof: None,
        at: 0,
        fitted_at: 0,
        listed_at: 0,
        checked_at: 0,
        left: 0,
        bursting: [0; 4],
        refused: 0,
        repaired: 0,
    };

    /// Four new, cold tyres.
    fn renew(&mut self) {
        (self.tyres, self.slid) = Default::default();
    }

    fn wear_off(&mut self, i: usize) {
        (self.tyres[i], self.slid[i]) = Default::default();
    }
}

static STATE: Mutex<Heat> = Mutex::new(Heat::NEW);

/// Every tick; `car` is the vehicle you drive, [0, 0] when none.
///
/// # Safety
/// On the game's script thread, inside its update.
pub unsafe fn update(car: [u64; 2], now: u64) {
    let Ok(mut h) = STATE.try_lock() else { return };
    let h = &mut *h;
    let repair = REPAIR.swap(false, Relaxed);
    if car == [0, 0] {
        SHOWN.store(false, Relaxed);
        BULLETPROOF.store(false, Relaxed);
        let_go(now);
        if h.left == 0 {
            h.left = now.max(1);
        }
        if repair {
            overlay::message("get in the car first", 2.0);
        }
        return;
    }
    if h.car != car {
        *h = Heat { car, at: now, ..Heat::NEW };
    } else if std::mem::take(&mut h.left) != 0 {
        // back in the same car: it cooled down meanwhile
        cool(h, now.saturating_sub(h.at) as f32 / 1000.0);
        (h.at, h.fitted_at, h.listed_at, h.checked_at, h.bulletproof) = (now, 0, 0, 0, None);
    }
    // SAFETY: the caller's promise, for each.
    unsafe {
        if repair {
            fix(h, now);
        }
        if h.repaired != 0 && now >= h.repaired {
            h.repaired = 0;
            repaired(h.car);
        }
        fitted(h, now);
        if h.checked_at == 0 || now.saturating_sub(h.checked_at) >= 1000 {
            h.checked_at = now;
            armour(h);
        }
        heat(h, now);
    }
}

fn life() -> f32 {
    LIFE.load(Relaxed) as f32
}

fn cool(h: &mut Heat, secs: f32) {
    for t in &mut h.tyres {
        t.step(Rub::default(), Kind::Unknown, life(), secs);
    }
}

/// Whether these tyres can burst: the game's answer, or the bulletproof part in the slot for it.
unsafe fn armour(h: &mut Heat) {
    // SAFETY: the caller's promise; a cell nobody wrote is no answer.
    let can = unsafe { natives::call_checked(Native::GET_VEHICLE_TYRES_CAN_BURST, &h.car) }.filter(|r| r[0] != u64::MAX).map(|r| r[0] as u8 != 0);
    let part = h.fitted.is_some_and(|f| f.bulletproof(h.beside.as_deref().unwrap_or_default()));
    let is = can == Some(false) || part;
    if h.bulletproof != Some(is) {
        log::line(format!(
            "tyre heat: this car's tyres {} (the game says they can burst: {}, bulletproof part: {})",
            if is { "are BULLETPROOF" } else { "can burst" },
            can.map_or("no answer", |c| if c { "yes" } else { "no" }),
            if part { "yes" } else { "no" }
        ));
        if is && ENABLED.load(Relaxed) {
            overlay::message("bulletproof tyres: they get hot but do not burst", 3.0);
        }
        h.bulletproof = Some(is);
    }
    BULLETPROOF.store(is, Relaxed);
}

/// What the car has on, now and then: a workshop or a trainer may change it.
unsafe fn fitted(h: &mut Heat, now: u64) {
    if h.fitted_at != 0 && now.saturating_sub(h.fitted_at) < SLOTS_MS {
        return;
    }
    h.fitted_at = now;
    let slots = Fitted(SLOTS.map(|(_, slot)| {
        // SAFETY: the caller's promise; a vehicle and a slot. No part is 0; the slot itself coming back is no answer.
        unsafe { on(h.car, Native::GET_CURRENT_MOD_ITEM_IN_SLOT_ON_VEHICLE, &[u64::from(slot)]) }.map(|r| r as u32).filter(|p| *p != slot).unwrap_or(0)
    }));
    let list = (ENABLED.load(Relaxed) && (h.listed_at == 0 || now.saturating_sub(h.listed_at) >= LIST_MS)).then(|| {
        h.listed_at = now;
        // SAFETY: the caller's promise.
        unsafe { tandem::parts_of(h.car) }
    });
    let ent = tick::my_car() as usize;
    let reduced = carfx::STATE.load(Relaxed) & carfx::state::DRIFT != 0 || (ent != 0 && carmap::reduced_grip(ent) == Some(true));
    has_on(h, slots, list.flatten(), reduced);
}

/// These parts are on it: `all` of them when the list was read just now.
fn has_on(h: &mut Heat, slots: Fitted, all: Option<Vec<u32>>, reduced: bool) {
    let others = all.as_ref().map(|a| beside(a, &slots)).or_else(|| h.beside.clone());
    let kinds = slots.kinds(others.as_deref().unwrap_or_default(), reduced);
    if h.fitted == Some(slots) && h.beside == others && h.kinds == kinds {
        return;
    }
    let hex = |l: &[u32]| if l.is_empty() { "none".to_string() } else { l.iter().map(|p| format!("{p:08x}")).collect::<Vec<_>>().join(" ") };
    log::line(format!(
        "tyre heat: front {}, rear {}{}; the game's parts: {}; tyres beside the slots (a trainer's): {}",
        kinds[0].name(),
        kinds[1].name(),
        if reduced { " (the game's reduced grip is on)" } else { "" },
        SLOTS.iter().zip(slots.0).map(|((name, _), p)| format!("{name} {p:08x}")).collect::<Vec<_>>().join(", "),
        others.as_deref().map_or("not read".into(), hex)
    ));
    // for finding out what these tyres are
    if let (true, Some(a)) = (kinds.contains(&Kind::Unknown), &all) {
        log::line(format!("tyre heat: no part here says what tyres these are, so they last the whole Tyre life. All {} parts: {}", a.len(), hex(a)));
    }
    // other tyres than before are cold ones; the first look, and drift tyres switched on or off, change nothing
    if h.fitted.is_some_and(|was| was != slots) || (h.beside.is_some() && h.beside != others) {
        h.renew();
    }
    (h.fitted, h.beside, h.kinds) = (Some(slots), others, kinds);
}

unsafe fn heat(h: &mut Heat, now: u64) {
    let dt = (now.saturating_sub(h.at) as f32 / 1000.0).min(0.25) * super::drift::time_scale();
    h.at = now;
    let four = carmap::wheel_count() == 4;
    if !ENABLED.load(Relaxed) || !four {
        if !ENABLED.load(Relaxed) {
            h.renew();
        }
        SHOWN.store(false, Relaxed);
        let_go(now);
        return;
    }
    if carmap::paused() {
        return;
    }
    let speed = tick::forward_speed();
    let (rubs, flats) = (carmap::smoke_tyres(), carfx::tyres());
    for i in 0..4 {
        let r = &rubs[i];
        if flats[i] != extras::Tyre::Good {
            h.wear_off(i);
        } else if h.bursting[i] == 0 {
            let rub = Rub { slide: r.side.hypot(r.along), speed, on_ground: r.on_ground, loose: r.rough };
            let full = h.tyres[i].step(rub, h.kinds[i / 2], life(), dt);
            h.slid[i] += rub.work() * dt;
            if full && h.bulletproof == Some(false) && h.refused < REFUSALS {
                // SAFETY: the caller's promise.
                unsafe { burst(h, i, now) };
            }
        }
        if h.bursting[i] != 0 && now.saturating_sub(h.bursting[i]) >= LOOK_BACK_MS {
            // SAFETY: as above.
            unsafe { did_it(h, i) };
        }
        HEAT[i].store(h.tyres[i].heat.to_bits(), Relaxed);
        PRESSURE[i].store(h.tyres[i].pressure.to_bits(), Relaxed);
    }
    SHOWN.store(true, Relaxed);
    let hottest = h.tyres.iter().fold(0.0f32, |m, t| m.max(t.heat));
    HOTTEST.fetch_max((hottest * 100.0) as u32, Relaxed);
    weaken(h.tyres.map(|t| t.grip()), now);
}

unsafe fn burst(h: &mut Heat, i: usize, now: u64) {
    let rim = BURST.load(Relaxed) == 0;
    let t = h.tyres[i];
    // SAFETY: the caller's promise; vehicle, tyre, down to the rim, damage (1000: all of it, as other mods give).
    let there = unsafe { on(h.car, Native::SET_VEHICLE_TYRE_BURST, &[u64::from(NUMBERS[i]), u64::from(rim), bits(1000.0)]) }.is_some();
    log::line(format!(
        "tyre heat: {} tyre ({}) bursts after {:.0} s of sliding (Tyre life {} s), heat {:.2}, {}",
        NAMES[i],
        h.kinds[i / 2].name(),
        h.slid[i],
        LIFE.load(Relaxed),
        t.heat,
        if !there { "but the game's command for it is missing here" } else if rim { "told to go down to the rim" } else { "told to go flat" }
    ));
    if there {
        h.bursting[i] = now.max(1);
    } else {
        h.refused = REFUSALS;
    }
}

/// A moment after the command: whether the tyre is really gone.
unsafe fn did_it(h: &mut Heat, i: usize) {
    h.bursting[i] = 0;
    // SAFETY: the caller's promise; vehicle, tyre, completely.
    let [flat, rim] = [0, 1].map(|all| unsafe { yes(h.car, Native::IS_VEHICLE_TYRE_BURST, &[u64::from(NUMBERS[i]), all]) } == Some(true));
    if flat || rim {
        h.wear_off(i);
        overlay::message(format!("{} tyre burst: too hot", NAMES[i]), 3.0);
        log::line(format!("tyre heat: {} tyre is {} (read back from the game)", NAMES[i], if rim { "off, on the rim" } else { "flat" }));
        return;
    }
    h.refused += 1;
    // it stays hot, and goes again a little later
    h.tyres[i].pressure = 0.95;
    log::line(format!(
        "tyre heat: the game did NOT burst the {} tyre{}",
        NAMES[i],
        if h.refused >= REFUSALS { "; no more tries on this car" } else { "" }
    ));
}

/// New tyres all round: the game's own repair for each, on any vehicle.
unsafe fn fix(h: &mut Heat, now: u64) {
    // SAFETY: the caller's promise; vehicle, tyre.
    let there = (0..8u64).all(|n| unsafe { on(h.car, Native::SET_VEHICLE_TYRE_FIXED, &[n]) }.is_some());
    if !there {
        overlay::message("tyre repair is not available in this game version", 3.0);
        log::line("tyre heat: the game's command for repairing a tyre is not where build 1.0.2.1 has it");
        return;
    }
    h.renew();
    h.bursting = [0; 4];
    h.refused = 0;
    h.repaired = now + LOOK_BACK_MS;
}

unsafe fn repaired(car: [u64; 2]) {
    // SAFETY: the caller's promise.
    let flat = unsafe { yes(car, Native::IS_VEHICLE_ANY_TYRE_BURST, &[]) };
    let good = flat == Some(false);
    overlay::message(if good { "tyres repaired" } else { "the tyres could not be repaired" }, 2.0);
    log::line(format!("tyre heat: tyres repaired and cold; the game says a tyre is still flat: {flat:?}"));
}

// ---- the grip

pub const PREPARE: usize = 0x519_1270;
/// push r15; push r14; push r13; push r12: whole instructions, nothing position-dependent.
pub const PREPARE_PROLOGUE: [u8; 8] = [0x41, 0x57, 0x41, 0x56, 0x41, 0x55, 0x41, 0x54];
/// More of that function, the place in it that stores the grip multiplier, and the place that uses it: all three must be as
/// DriveLab describes them.
const AS_KNOWN: [(usize, &[u8]); 3] = [
    (0x519_1278, &[0x56, 0x57, 0x55, 0x53, 0x48, 0x83, 0xEC, 0x78, 0xC5, 0x78, 0x29, 0x44, 0x24, 0x60, 0xC5, 0xF8, 0x29, 0x7C, 0x24, 0x50, 0xC5, 0xF8, 0x29, 0x74, 0x24, 0x40]),
    (
        0x519_13eb,
        &[
            0xC5, 0xFA, 0x10, 0x87, 0xC4, 0x02, 0x00, 0x00, 0xC5, 0xC2, 0x5C, 0x8F, 0xD8, 0x02, 0x00, 0x00, 0x48, 0x89, 0xD9, 0xC4, 0xC1, 0x7A, 0x58, 0x84, 0x24, 0xE0, 0x0B, 0x00, 0x00, 0xC4, 0xE3, 0x79, 0x21, 0xC1, 0x10,
            0xC5, 0xF8, 0x5F, 0xC6,
        ],
    ),
    (0x4EA_9FA3, &[0xC5, 0xB2, 0x59, 0x4E, 0x20, 0xC5, 0xFA, 0x59, 0x86, 0x00, 0x01, 0x00, 0x00]),
];

/// The step's car (its wheel part, whose wheels are counted and listed there), and in a wheel: its grip multiplier, the
/// game's own wear, its car and itself.
const STEP_PART: u64 = 0x10;
const PART_COUNT: u64 = 0x94;
const PART_LIST: u64 = 0x98;
const WHEEL_GRIP: u64 = 0xBE0;
const WHEEL_WEAR: usize = 0xBEC;
const WHEEL_CAR: u64 = 0x1160;
const WHEEL_SELF: u64 = 0x1188;

/// Values older than this are not used: the game's script thread stands still.
const FRESH_MS: u64 = 250;

static HOOK: AtomicU32 = AtomicU32::new(NOT_YET);
const NOT_YET: u32 = 0;
const IN: u32 = 1;
const REFUSED: u32 = 2;
/// Asked for by the script thread, put in by the device thread.
static WANTED: AtomicBool = AtomicBool::new(false);
static AFTER: AtomicUsize = AtomicUsize::new(0);

/// The wheel part of the car you drive (0: leave every car alone), the car itself, its four multipliers and when they were set.
static PART: AtomicU64 = AtomicU64::new(0);
static CAR: AtomicU64 = AtomicU64::new(0);
static GRIP: [AtomicU32; 4] = [const { AtomicU32::new(0x3F80_0000) }; 4];
static GRIP_AT: AtomicU64 = AtomicU64::new(0);

/// The part whose wheels have our numbers in them (0: none), since when, and for each wheel our number and the game's.
static TOUCHED: AtomicU64 = AtomicU64::new(0);
static TOUCHED_AT: AtomicU64 = AtomicU64::new(0);
struct Written {
    wheel: AtomicU64,
    ours: AtomicU32,
    own: AtomicU32,
}
static WRITTEN: [Written; 4] = [const { Written { wheel: AtomicU64::new(0), ours: AtomicU32::new(0), own: AtomicU32::new(0) } }; 4];

// for the log
static HOTTEST: AtomicU32 = AtomicU32::new(0);
static LOWERED: AtomicU64 = AtomicU64::new(0);
static LOWEST: AtomicU32 = AtomicU32::new(1000);
static OWN: [AtomicU32; 4] = [const { AtomicU32::new(0) }; 4];

/// From the script thread: these tyres have this share of their grip.
fn weaken(grip: [f32; 4], now: u64) {
    let ent = tick::my_car();
    if HOOK.load(Relaxed) == NOT_YET {
        WANTED.store(ent != 0, Relaxed);
        return;
    }
    if HOOK.load(Relaxed) == REFUSED {
        return;
    }
    if ent == 0 {
        let_go(now);
        return;
    }
    for (cell, g) in GRIP.iter().zip(grip) {
        cell.store(g.to_bits(), Relaxed);
    }
    let was = CAR.load(Relaxed);
    if was != ent || PART.load(Relaxed) == 0 {
        PART.store(0, Release);
        CAR.store(ent, Release);
        if let Ok((part, _)) = carmap::wheel_part(ent as usize) {
            PART.store(part as u64, Release);
        }
    }
    GRIP_AT.store(now, Release);
    put_right(now);
}

/// No car is touched any more; the game's own numbers go back.
fn let_go(now: u64) {
    WANTED.store(false, Relaxed);
    PART.store(0, Release);
    CAR.store(0, Release);
    put_right(now);
}

/// A car left with our numbers in its wheels takes them back at its own next step. One that has no steps any more (parked,
/// asleep) gets them here, unless it is gone: every wheel must still be that wheel and hold exactly our number.
fn put_right(now: u64) {
    let touched = TOUCHED.load(Acquire);
    if touched == 0 || touched == PART.load(Relaxed) || now.saturating_sub(TOUCHED_AT.load(Relaxed)) < 500 {
        return;
    }
    if TOUCHED.compare_exchange(touched, 0, Acquire, Relaxed).is_err() {
        return;
    }
    let mut n = 0;
    for w in &WRITTEN {
        let wheel = w.wheel.swap(0, Relaxed) as usize;
        let (mut me, mut grip) = ([0u8; 8], [0u8; 4]);
        if wheel != 0
            && image::safe_read(wheel + WHEEL_SELF as usize, &mut me)
            && u64::from_le_bytes(me) as usize == wheel
            && image::safe_read(wheel + WHEEL_GRIP as usize, &mut grip)
            && u32::from_le_bytes(grip) == w.ours.load(Relaxed)
        {
            n += u32::from(image::safe_write(wheel + WHEEL_GRIP as usize, &w.own.load(Relaxed).to_le_bytes()));
        }
    }
    log::line(format!("tyre heat: a car that stands still had lowered grip; its own put back on {n} wheels"));
}

thread_local! {
    /// Steps under way on this thread: the return address and the wheel part.
    static UNDER_WAY: RefCell<Vec<(u64, u64)>> = const { RefCell::new(Vec::new()) };
}

fn pointer_ok(at: u64) -> bool {
    at >= 0x1_0000 && at >> 47 == 0 && at & 7 == 0
}

/// Before every car's step.
///
/// # Safety
/// Called only by the hook's thunk, at the entry of game+0x5191270, with its saved registers.
unsafe extern "C" fn before(regs: *mut Regs) {
    let (mine, touched) = (PART.load(Acquire), TOUCHED.load(Acquire));
    if mine | touched == 0 {
        return;
    }
    // SAFETY: the thunk's saved registers; the function reads its car's part from there itself.
    let regs = unsafe { &mut *regs };
    if !pointer_ok(regs.rcx) {
        return;
    }
    let part = unsafe { ((regs.rcx + STEP_PART) as *const u64).read() };
    if part == 0 || (part != mine && part != touched) {
        return;
    }
    let _inside = super::watchdog::Inside::new(super::watchdog::IN_TYRES);
    if part == touched {
        take_back(part);
    }
    if part == mine {
        UNDER_WAY.with(|u| u.borrow_mut().push((regs.ret, part)));
        regs.ret = AFTER.load(Relaxed) as u64;
    }
}

unsafe extern "C" fn stepped(_rax: u64, slot: *mut u64) {
    let Some((ret, part)) = UNDER_WAY.with(|u| u.borrow_mut().pop()) else {
        // Every taken return was pushed: cannot happen.
        std::process::abort();
    };
    // SAFETY: the stub's slot.
    unsafe { *slot = ret };
    let _inside = super::watchdog::Inside::new(super::watchdog::IN_TYRES);
    // SAFETY: the car the game has just stepped.
    unsafe { lower(part, tick::now_ms()) };
}

/// The game's own numbers back, where ours still stand.
fn take_back(part: u64) {
    if TOUCHED.compare_exchange(part, 0, Acquire, Relaxed).is_err() {
        return;
    }
    for w in &WRITTEN {
        let wheel = w.wheel.swap(0, Relaxed);
        if wheel != 0 {
            // SAFETY: a wheel of the car the game is about to step.
            unsafe {
                let grip = (wheel + WHEEL_GRIP) as *mut u32;
                if grip.read() == w.ours.load(Relaxed) {
                    grip.write(w.own.load(Relaxed));
                }
            }
        }
    }
}

/// Our share of the grip, on the four wheels of the car with this part.
///
/// # Safety
/// `part` is the wheel part of a car the game has in hand.
unsafe fn lower(part: u64, now: u64) {
    let car = CAR.load(Acquire);
    // Another car may still have ours: one at a time.
    if car == 0 || PART.load(Acquire) != part || TOUCHED.load(Acquire) != 0 || now.saturating_sub(GRIP_AT.load(Acquire)) > FRESH_MS {
        return;
    }
    // SAFETY: the caller's promise; every pointer checked for its shape, every wheel for its car and itself.
    unsafe {
        let list = ((part + PART_LIST) as *const u64).read();
        if ((part + 8) as *const u64).read() & !15 != car || ((part + PART_COUNT) as *const u32).read() != 4 || !pointer_ok(list) {
            return;
        }
        let mut any = false;
        for (i, w) in WRITTEN.iter().enumerate() {
            let wheel = ((list + 8 * i as u64) as *const u64).read();
            if !pointer_ok(wheel) || ((wheel + WHEEL_CAR) as *const u64).read() != car || ((wheel + WHEEL_SELF) as *const u64).read() != wheel {
                continue;
            }
            let at = (wheel + WHEEL_GRIP) as *mut f32;
            let (own, share) = (at.read(), f32::from_bits(GRIP[i].load(Relaxed)));
            OWN[i].store(own.to_bits(), Relaxed);
            if !(0.0..10.0).contains(&own) || !(0.5..1.0).contains(&share) || own == 0.0 {
                continue;
            }
            let ours = own * share;
            w.own.store(own.to_bits(), Relaxed);
            w.ours.store(ours.to_bits(), Relaxed);
            w.wheel.store(wheel, Relaxed);
            at.write(ours);
            any = true;
            LOWEST.fetch_min((share * 1000.0) as u32, Relaxed);
        }
        if any {
            LOWERED.fetch_add(1, Relaxed);
            TOUCHED_AT.store(now, Relaxed);
            TOUCHED.store(part, Release);
        }
    }
}

/// On the device thread: puts the hook in once Tyre heat is on and you sit in a car.
pub fn install_when_wanted() {
    if !WANTED.load(Relaxed) || HOOK.load(Relaxed) != NOT_YET {
        return;
    }
    let done = install(image::base());
    HOOK.store(if done.is_ok() { IN } else { REFUSED }, Relaxed);
    log::line(match done {
        Ok(()) => "tyre heat: the grip hook is in (hot tyres lose grip)".to_string(),
        Err(e) => format!("tyre heat: hot tyres keep their grip, the hook is not in: {e}. Heat, bursting and the repair work without it"),
    });
}

fn install(base: usize) -> Result<(), String> {
    for (at, known) in AS_KNOWN {
        if image::read(base + at, known.len()).as_deref() != Some(known) {
            return Err(format!("the code at game+{at:#x} is not as known"));
        }
    }
    let stub = hook::after_stub(stepped).map_err(|e| e.to_string())?;
    AFTER.store(stub, Relaxed);
    // SAFETY: the game's mapped code, checked above and by the call; a mod that is there already keeps it.
    unsafe {
        let p = hook::prepare_entry(base + PREPARE, &PREPARE_PROLOGUE, before).map_err(|e| e.to_string())?;
        hook::commit(&[p]).map_err(|e| e.to_string())
    }
}

/// Every half minute, while it is on: what it did.
pub fn report(secs: f64) -> Option<String> {
    let (hottest, lowered, lowest) = (HOTTEST.swap(0, Relaxed), LOWERED.swap(0, Relaxed), LOWEST.swap(1000, Relaxed));
    if !SHOWN.load(Relaxed) {
        return None;
    }
    let four = |a: [f32; 4]| a.map(|v| format!("{v:.2}")).join(" ");
    let t = tyres()?;
    let wear = carmap::wheel_ptrs(tick::my_car() as usize).ok().map(|w| {
        let of = |i: usize| w.get(i).and_then(|w| image::read(w + WHEEL_WEAR, 4)).map_or(f32::NAN, |b| f32::from_le_bytes(b.try_into().unwrap_or_default()));
        four(std::array::from_fn(of))
    });
    Some(format!(
        "tyre heat: hottest {:.2}, now {}, pressure {}; grip lowered {:.0} times a second, to {}% at the least; the game's own grip numbers {}, its own wear {}",
        hottest as f32 / 100.0,
        four(t.map(|t| t.heat)),
        four(t.map(|t| t.pressure)),
        lowered as f64 / secs.max(0.1),
        lowest / 10,
        four(std::array::from_fn(|i| f32::from_bits(OWN[i].load(Relaxed)))),
        wear.unwrap_or_else(|| "not read".into())
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows_sys::Win32::System::Memory::{VirtualAlloc, MEM_COMMIT, MEM_RESERVE, PAGE_EXECUTE_READWRITE};

    /// The statics are one car's: one test at a time.
    static ONE: Mutex<()> = Mutex::new(());

    /// A car as the step sees it: its part, the list, four wheels.
    struct Car {
        car: Box<[u64; 4]>,
        part: Box<[u64; 0x80]>,
        _list: Box<[u64; 4]>,
        wheels: Vec<Box<[u64; 0x260]>>,
        step: Box<[u64; 4]>,
    }

    impl Car {
        fn new() -> Car {
            let mut car = Box::new([0u64; 4]);
            let mut part = Box::new([0u64; 0x80]);
            // the owner link has its low bits in use
            let own = (car.as_mut_ptr() as u64 + 15) & !15;
            let mut wheels: Vec<Box<[u64; 0x260]>> = (0..4).map(|_| Box::new([0u64; 0x260])).collect();
            for w in &mut wheels {
                w[0x1160 / 8] = own;
                w[0x1188 / 8] = w.as_ptr() as u64;
                w[0xBE0 / 8] = u64::from(1.0f32.to_bits());
            }
            let list = Box::new(std::array::from_fn(|i| wheels[i].as_ptr() as u64));
            part[1] = own | 1;
            part[0x90 / 8] = 4 << 32;
            part[0x98 / 8] = list.as_ptr() as u64;
            let step = Box::new([0, 0, part.as_ptr() as u64, 0]);
            Car { car, part, _list: list, wheels, step }
        }
        fn part(&self) -> u64 {
            self.part.as_ptr() as u64
        }
        fn grip(&self) -> [f32; 4] {
            // SAFETY: our own wheels; the code under test writes them through pointers.
            std::array::from_fn(|i| unsafe { (self.wheels[i].as_ptr().cast::<u8>().add(0xBE0) as *const f32).read_volatile() })
        }
        fn drive(&self, grip: [f32; 4], now: u64) {
            CAR.store((self.car.as_ptr() as u64 + 15) & !15, Relaxed);
            for (c, g) in GRIP.iter().zip(grip) {
                c.store(g.to_bits(), Relaxed);
            }
            GRIP_AT.store(now, Relaxed);
            PART.store(self.part(), Relaxed);
        }
    }

    fn reset() {
        for a in [&PART, &CAR, &TOUCHED, &TOUCHED_AT, &GRIP_AT] {
            a.store(0, Relaxed);
        }
        WRITTEN.iter().for_each(|w| w.wheel.store(0, Relaxed));
    }

    /// The whole way through the hook: a function with the game's own first bytes and the known code around it, which hands
    /// back the first wheel's grip as it finds it, then the grip after it returned.
    #[test]
    fn the_games_step_sees_its_own_grip_and_the_tyre_calculation_sees_the_hot_one() {
        let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
        reset();
        // SAFETY: memory of ours, as big as the part of the game's image used.
        let base = unsafe { VirtualAlloc(std::ptr::null(), 0x519_2000, MEM_COMMIT | MEM_RESERVE, PAGE_EXECUTE_READWRITE) } as usize;
        assert_ne!(base, 0);
        let put = |at: usize, b: &[u8]| unsafe { std::ptr::copy_nonoverlapping(b.as_ptr(), (base + at) as *mut u8, b.len()) };
        assert!(install(base).is_err(), "other code: refused, nothing written");
        put(PREPARE, &PREPARE_PROLOGUE);
        for (at, b) in AS_KNOWN {
            put(at, b);
        }
        // mov rax,[rcx+10h]; mov rax,[rax+98h]; mov rax,[rax]; mov eax,[rax+be0h]; add rsp,78h; the pops; ret
        put(
            0x519_1278 + AS_KNOWN[0].1.len(),
            &[
                0x48, 0x8B, 0x41, 0x10, 0x48, 0x8B, 0x80, 0x98, 0, 0, 0, 0x48, 0x8B, 0x00, 0x8B, 0x80, 0xE0, 0x0B, 0, 0, 0x48, 0x83, 0xC4, 0x78, 0x5B, 0x5D, 0x5F, 0x5E, 0x41, 0x5C, 0x41, 0x5D, 0x41, 0x5E, 0x41, 0x5F, 0xC3,
            ],
        );
        install(base).unwrap();
        // SAFETY: the function just written.
        let step: extern "C" fn(*const u64) -> u32 = unsafe { std::mem::transmute(base + PREPARE) };
        let (mine, other) = (Car::new(), Car::new());
        let seen = |c: &Car| f32::from_bits(step(c.step.as_ptr()));
        assert_eq!(seen(&mine), 1.0);
        assert_eq!(mine.grip(), [1.0; 4], "nothing asked for: nothing touched");

        mine.drive([0.9, 1.0, 0.8, 0.85], tick::now_ms());
        for _ in 0..3 {
            assert_eq!(seen(&mine), 1.0, "the game never adds to our number");
            assert_eq!(mine.grip(), [0.9, 1.0, 0.8, 0.85]);
            assert_eq!(seen(&other), 1.0);
            assert_eq!(other.grip(), [1.0; 4], "other cars are left alone");
        }
        // out of the car: its own grip is back at its next step, and stays
        PART.store(0, Relaxed);
        assert_eq!(seen(&mine), 1.0);
        assert_eq!(mine.grip(), [1.0; 4]);
        assert_eq!(TOUCHED.load(Relaxed), 0);

        // a script thread that stands still: no old numbers
        while tick::now_ms() < FRESH_MS + 100 {
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        mine.drive([0.8; 4], tick::now_ms() - FRESH_MS - 50);
        assert_eq!(seen(&mine), 1.0);
        assert_eq!(mine.grip(), [1.0; 4]);
        reset();
    }

    #[test]
    fn a_parked_car_gets_its_grip_back_without_a_step_and_a_changed_number_is_left() {
        let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
        reset();
        let mut c = Car::new();
        c.drive([0.8; 4], 1000);
        // SAFETY: our own car.
        unsafe { lower(c.part(), 1000) };
        assert_eq!(c.grip(), [0.8; 4]);
        // the game (or another mod) put its own number in the last one
        c.wheels[3][0xBE0 / 8] = u64::from(0.5f32.to_bits());
        PART.store(0, Relaxed);
        put_right(1200);
        assert_eq!(c.grip()[0], 0.8, "it may still have a step of its own");
        put_right(1600);
        assert_eq!(c.grip(), [1.0, 1.0, 1.0, 0.5]);
        reset();
    }

    #[test]
    fn a_wheel_that_is_not_as_known_is_not_written() {
        let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
        reset();
        let mut c = Car::new();
        c.wheels[0][0x1160 / 8] = 0x5000_0000;
        c.wheels[1][0xBE0 / 8] = u64::from(f32::NAN.to_bits());
        c.wheels[2][0xBE0 / 8] = u64::from(50.0f32.to_bits());
        c.drive([0.8; 4], 1000);
        // SAFETY: our own car.
        unsafe { lower(c.part(), 1000) };
        let g = c.grip();
        assert!(g[0] == 1.0 && g[1].is_nan() && g[2] == 50.0 && g[3] == 0.8, "{g:?}");
        // and a car with six wheels not at all
        reset();
        let mut c = Car::new();
        c.part[0x90 / 8] = 6 << 32;
        c.drive([0.8; 4], 1000);
        // SAFETY: as above.
        unsafe { lower(c.part(), 1000) };
        assert_eq!(c.grip(), [1.0; 4]);
        reset();
    }

    /// The game's side of the commands, for the tests: which of tyres 0 to 7 are flat (1) or on the rim (2), whether they
    /// can burst, whether it does what it is told, and the part for bulletproof tyres.
    static FLAT: Mutex<[u8; 8]> = Mutex::new([0; 8]);
    static CAN: AtomicU32 = AtomicU32::new(1);
    static OBEYS: AtomicBool = AtomicBool::new(true);
    static ARMOUR: AtomicU32 = AtomicU32::new(0);
    static TOLD: AtomicU32 = AtomicU32::new(0);

    unsafe fn cell(ctx: *mut natives::NativeContext, i: usize) -> u64 {
        // SAFETY: `natives::call`'s own cells.
        unsafe { *(*ctx).args.add(i) }
    }
    unsafe extern "C" fn burst_it(ctx: *mut natives::NativeContext) {
        // SAFETY: as above.
        let (tyre, rim, damage) = unsafe { (cell(ctx, 2) as usize, cell(ctx, 3), f32::from_bits(cell(ctx, 4) as u32)) };
        assert_eq!(damage, 1000.0);
        TOLD.fetch_add(1, Relaxed);
        if OBEYS.load(Relaxed) {
            FLAT.lock().unwrap()[tyre] = 1 + rim as u8;
        }
    }
    unsafe extern "C" fn fix_it(ctx: *mut natives::NativeContext) {
        // SAFETY: as above.
        FLAT.lock().unwrap()[unsafe { cell(ctx, 2) } as usize] = 0;
    }
    unsafe extern "C" fn is_flat(ctx: *mut natives::NativeContext) {
        // SAFETY: as above.
        unsafe {
            let f = FLAT.lock().unwrap()[cell(ctx, 2) as usize];
            *(*ctx).ret = u64::from(if cell(ctx, 3) == 1 { f == 2 } else { f > 0 });
        }
    }
    unsafe extern "C" fn any_flat(ctx: *mut natives::NativeContext) {
        // SAFETY: as above.
        unsafe { *(*ctx).ret = u64::from(FLAT.lock().unwrap().iter().any(|f| *f > 0)) };
    }
    unsafe extern "C" fn can_burst(ctx: *mut natives::NativeContext) {
        match CAN.load(Relaxed) {
            2 => {}
            // SAFETY: as above.
            v => unsafe { *(*ctx).ret = u64::from(v) },
        }
    }
    unsafe extern "C" fn part_in(ctx: *mut natives::NativeContext) {
        // SAFETY: as above.
        unsafe { *(*ctx).ret = u64::from(if cell(ctx, 2) as u32 == SLOTS[3].1 { ARMOUR.load(Relaxed) } else { 0 }) };
    }

    fn game() -> Heat {
        for (n, f) in [
            (Native::SET_VEHICLE_TYRE_BURST, burst_it as *const () as usize),
            (Native::SET_VEHICLE_TYRE_FIXED, fix_it as *const () as usize),
            (Native::IS_VEHICLE_TYRE_BURST, is_flat as *const () as usize),
            (Native::IS_VEHICLE_ANY_TYRE_BURST, any_flat as *const () as usize),
            (Native::GET_VEHICLE_TYRES_CAN_BURST, can_burst as *const () as usize),
            (Native::GET_CURRENT_MOD_ITEM_IN_SLOT_ON_VEHICLE, part_in as *const () as usize),
        ] {
            natives::bind_to(n, f);
        }
        *FLAT.lock().unwrap() = [0; 8];
        CAN.store(1, Relaxed);
        OBEYS.store(true, Relaxed);
        ARMOUR.store(0, Relaxed);
        TOLD.store(0, Relaxed);
        Heat { car: [7, 7], ..Heat::NEW }
    }

    /// The drift tyres a trainer put on: no slot changes, only the list of all parts does.
    #[test]
    fn tyres_put_on_by_a_trainer_are_seen_while_you_sit_in_the_car_and_are_cold() {
        let his = Fitted([0, 0, 0xFAE7_4955, 0, 0, 0]);
        let mut h = Heat { car: [7, 7], ..Heat::NEW };
        let warm = |h: &mut Heat| (h.tyres[2], h.slid[2]) = (Tyre { heat: 0.9, pressure: 0.4 }, 50.0);
        warm(&mut h);
        has_on(&mut h, his, None, false);
        assert_eq!((h.kinds, h.beside.is_some()), ([Kind::Unknown; 2], false));
        has_on(&mut h, his, Some(vec![0x1111_1111, 0xFAE7_4955]), false);
        assert_eq!(h.tyres[2].heat, 0.9, "the first look at the list changes nothing");
        has_on(&mut h, his, Some(vec![0x1111_1111, 0x4046_E992, 0xFAE7_4955]), false);
        assert_eq!((h.kinds, h.tyres[2], h.slid[2]), ([Kind::Drift; 2], Tyre::default(), 0.0));
        // looks at the slots alone, and a paint job, leave them on and hot
        warm(&mut h);
        has_on(&mut h, his, None, false);
        has_on(&mut h, his, Some(vec![0x2222_2222, 0x4046_E992, 0xFAE7_4955]), false);
        assert_eq!((h.kinds, h.tyres[2].heat), ([Kind::Drift; 2], 0.9));
    }

    #[test]
    fn a_burst_is_the_right_tyre_and_is_read_back_and_the_repair_mends_all() {
        let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
        let mut h = game();
        h.tyres[2] = Tyre { heat: 1.4, pressure: 1.0 };
        BURST.store(0, Relaxed);
        // SAFETY: the stand-ins above.
        unsafe {
            burst(&mut h, 2, 1000);
            assert_eq!(*FLAT.lock().unwrap(), [0, 0, 0, 0, 2, 0, 0, 0], "the rear left is the game's tyre 4");
            assert_eq!(h.bursting[2], 1000);
            did_it(&mut h, 2);
            assert_eq!((h.tyres[2], h.refused, h.bursting[2]), (Tyre::default(), 0, 0));
            BURST.store(1, Relaxed);
            burst(&mut h, 1, 2000);
            assert_eq!(FLAT.lock().unwrap()[1], 1, "flat, not off");
            h.tyres[0].heat = 0.9;
            fix(&mut h, 3000);
            assert_eq!(*FLAT.lock().unwrap(), [0; 8]);
            assert_eq!((h.tyres, h.repaired), ([Tyre::default(); 4], 3000 + LOOK_BACK_MS));
        }
        BURST.store(0, Relaxed);
    }

    #[test]
    fn a_game_that_does_not_burst_it_is_not_asked_for_ever() {
        let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
        let mut h = game();
        OBEYS.store(false, Relaxed);
        for n in 1..=REFUSALS {
            h.tyres[3] = Tyre { heat: 1.4, pressure: 1.0 };
            // SAFETY: the stand-ins above.
            unsafe {
                burst(&mut h, 3, 1000);
                did_it(&mut h, 3);
            }
            assert_eq!(h.refused, n);
            assert!(h.tyres[3].pressure < 1.0 && h.tyres[3].heat > 1.0, "still hot");
        }
        assert_eq!(TOLD.load(Relaxed), REFUSALS);
    }

    #[test]
    fn bulletproof_is_the_games_answer_or_the_part_and_no_answer_is_no() {
        let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
        for (can, part, is) in [(1, 0, false), (0, 0, true), (1, crate::tyre_heat::BULLETPROOF_PART, true), (2, 0, false)] {
            let mut h = game();
            CAN.store(can, Relaxed);
            ARMOUR.store(part, Relaxed);
            // SAFETY: the stand-ins above.
            unsafe {
                fitted(&mut h, 1000);
                armour(&mut h);
            }
            assert_eq!((h.bulletproof, bulletproof()), (Some(is), is), "{can} {part:x}");
        }
        BULLETPROOF.store(false, Relaxed);
    }
}
