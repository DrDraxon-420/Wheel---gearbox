//! The car's extras, through the game's own natives, on its script thread: lights, blinkers, roof, windows, nitrous, the
//! weather, drift tyres, and what the gauge and the force feedback want to know (flat tyres, engine, fuel, handbrake).
//!
//! Anything held on (rain, a wet road, drift tyres, nitrous given to a car without it) is given again now and then, since
//! the game's scripts may take it back, and is taken off again on the car you leave or when switched off.

use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};
use std::sync::Mutex;

use super::natives::{self, Native};
use super::{image, log, overlay, tick};
use crate::extras::{rain_back_seconds, rain_held, rain_type, weather_args, weather_count, Blinkers, Tyre, RAIN_LEVELS};

/// The car buttons, as bits (the radio and ignition have bits 8 to 13, see `crate::actions`).
pub mod button {
    pub const HEADLIGHTS: u32 = 1;
    pub const BLINK_LEFT: u32 = 2;
    pub const WINDOWS: u32 = 4;
    pub const BLINK_RIGHT: u32 = 8;
    pub const HIGH_BEAM: u32 = 16;
    pub const HAZARDS: u32 = 32;
    pub const ROOF: u32 = 64;
    pub const CABIN_LIGHT: u32 = 128;
}

// ---- from the device thread
static ASK: AtomicU32 = AtomicU32::new(0);
pub static RAIN: AtomicBool = AtomicBool::new(false);
pub static RAIN_LEVEL: AtomicU32 = AtomicU32::new(1);
/// Percent; 0 leaves the ground to the game.
pub static WET_ROAD: AtomicU32 = AtomicU32::new(0);
pub static DRIFT: AtomicBool = AtomicBool::new(false);
pub static NITROUS_ANY: AtomicBool = AtomicBool::new(false);
/// The nitrous is felt in the wheel: ask for it every update, not ten times a second.
pub static NITROUS_FELT: AtomicBool = AtomicBool::new(false);
pub static BLINKER_CANCEL: AtomicBool = AtomicBool::new(true);

/// Press these car buttons ([`button`] bits).
pub fn press(bits: u32) {
    ASK.fetch_or(bits, Relaxed);
}

// ---- to the gauge and the force feedback

/// What the car is up to, as bits.
pub mod state {
    pub const LEFT: u32 = 1;
    pub const RIGHT: u32 = 2;
    pub const LIGHTS: u32 = 4;
    pub const HIGH_BEAM: u32 = 8;
    pub const HANDBRAKE: u32 = 16;
    pub const HAS_NITROUS: u32 = 32;
    pub const NITROUS: u32 = 64;
    pub const DRIFT: u32 = 128;
    pub const RAIN: u32 = 256;
    pub const ROLLED: u32 = 512;
}
pub static STATE: AtomicU32 = AtomicU32::new(0);
/// Two bits a tyre: front left, front right, rear left, rear right (0 good, 1 flat, 2 rim).
static TYRES: AtomicU32 = AtomicU32::new(0);
/// Engine health 0..1, fuel 0..1, the road's limit (m/s); NaN when not known.
static ENGINE: AtomicU32 = AtomicU32::new(0x7fc0_0000);
static FUEL: AtomicU32 = AtomicU32::new(0x7fc0_0000);
static LIMIT: AtomicU32 = AtomicU32::new(0x7fc0_0000);

pub fn tyres() -> [Tyre; 4] {
    let t = TYRES.load(Relaxed);
    std::array::from_fn(|i| match t >> (2 * i) & 3 {
        0 => Tyre::Good,
        1 => Tyre::Flat,
        _ => Tyre::Rim,
    })
}
fn known(a: &AtomicU32) -> Option<f32> {
    Some(f32::from_bits(a.load(Relaxed))).filter(|v| v.is_finite())
}
pub fn engine() -> Option<f32> {
    known(&ENGINE)
}
pub fn fuel() -> Option<f32> {
    known(&FUEL)
}
pub fn limit() -> Option<f32> {
    known(&LIMIT)
}

// ---- the game thread

struct Fx {
    car: [u64; 2],
    blink: Blinkers,
    lights: Option<bool>,
    high_beam: bool,
    cabin_light: bool,
    windows_down: bool,
    /// The car given drift tyres or nitrous, and when last.
    drift: ([u64; 2], u64),
    nitrous: ([u64; 2], u64),
    read_at: u64,
    slow_at: u64,
    // the weather: what was set, what it was before, when to look again, and when the game may have it back
    types: Vec<u32>,
    types_raw: u32,
    rain: Option<u32>,
    rain_seen: bool,
    before: u32,
    look_at: u64,
    given_back: u64,
    fights: u32,
    wet: u32,
    wet_at: u64,
    /// When to log what the wet road did, and how wet it was before the change.
    wet_look: u64,
    wet_before: [f32; 2],
    refused: bool,
}

static FX: Mutex<Fx> = Mutex::new(Fx {
    car: [0, 0],
    blink: Blinkers::OFF,
    lights: None,
    high_beam: false,
    cabin_light: false,
    windows_down: false,
    drift: ([0, 0], 0),
    nitrous: ([0, 0], 0),
    read_at: 0,
    slow_at: 0,
    types: Vec::new(),
    types_raw: 0,
    rain: None,
    rain_seen: false,
    before: 0,
    look_at: 0,
    given_back: 0,
    fights: 0,
    wet: 0,
    wet_at: 0,
    wet_look: 0,
    wet_before: [0.0; 2],
    refused: false,
});

/// A native on a vehicle. `None` when it is missing in this game.
pub(super) unsafe fn on(car: [u64; 2], n: Native, extra: &[u64]) -> Option<u64> {
    let mut args = [car[0], car[1], 0, 0, 0];
    let len = 2 + extra.len().min(3);
    args[2..len].copy_from_slice(&extra[..len - 2]);
    // SAFETY: the caller's promise (the game's script thread); the arguments are as listed in `natives`.
    unsafe { natives::call(n, &args[..len]) }.map(|r| r[0])
}
pub(super) unsafe fn yes(car: [u64; 2], n: Native, extra: &[u64]) -> Option<bool> {
    // SAFETY: as above.
    unsafe { on(car, n, extra) }.map(|r| r as u8 != 0)
}
unsafe fn exists(car: [u64; 2]) -> bool {
    // SAFETY: as above.
    car != [0, 0] && unsafe { yes(car, Native::DOES_ENTITY_EXIST, &[]) } == Some(true)
}
pub(super) fn bits(v: f32) -> u64 {
    u64::from(v.to_bits())
}

/// Every tick; `car` is the vehicle the player drives, [0, 0] when none.
///
/// # Safety
/// On the game's script thread, inside its update.
pub unsafe fn update(car: [u64; 2], now: u64) {
    let Ok(mut fx) = FX.try_lock() else { return };
    let fx = &mut *fx;
    let ask = ASK.swap(0, Relaxed);
    if fx.car != car {
        fx.car = car;
        fx.blink = Blinkers::OFF;
        (fx.lights, fx.high_beam, fx.cabin_light, fx.windows_down) = (None, false, false, false);
        (fx.read_at, fx.slow_at) = (0, 0);
        TYRES.store(0, Relaxed);
        for a in [&ENGINE, &FUEL, &LIMIT] {
            a.store(f32::NAN.to_bits(), Relaxed);
        }
    }
    // SAFETY: the caller's promise, for each.
    unsafe {
        weather(fx, now);
        drift(fx, now);
        nitrous(fx, now);
        if car != [0, 0] {
            if ask != 0 {
                buttons(fx, ask);
            }
            blinker_cancel(fx);
            read(fx, now);
            if NITROUS_FELT.load(Relaxed) {
                let on = yes(fx.car, Native::IS_NITROUS_ACTIVE, &[]) == Some(true);
                let s = STATE.load(Relaxed) & !state::NITROUS;
                STATE.store(if on { s | state::NITROUS } else { s }, Relaxed);
            }
        }
    }
    publish(fx);
}

fn publish(fx: &Fx) {
    let keep = STATE.load(Relaxed) & (state::HANDBRAKE | state::HAS_NITROUS | state::NITROUS | state::ROLLED);
    let mut s = if fx.car == [0, 0] { 0 } else { keep };
    for (bit, is) in [
        (state::LEFT, fx.blink.left),
        (state::RIGHT, fx.blink.right),
        (state::LIGHTS, fx.lights == Some(true)),
        (state::HIGH_BEAM, fx.high_beam),
        (state::DRIFT, fx.drift.0 != [0, 0]),
        (state::RAIN, fx.rain.is_some()),
    ] {
        if is {
            s |= bit;
        }
    }
    STATE.store(s, Relaxed);
}

unsafe fn show_blinkers(fx: &Fx) -> bool {
    // SAFETY: the caller's promise.
    unsafe {
        on(fx.car, Native::SET_VEHICLE_INDICATOR_LIGHTS, &[1, u64::from(fx.blink.left)]).is_some()
            && on(fx.car, Native::SET_VEHICLE_INDICATOR_LIGHTS, &[0, u64::from(fx.blink.right)]).is_some()
    }
}

unsafe fn blinker_cancel(fx: &mut Fx) {
    let steer = f32::from_bits(tick::CTRL[0].load(Relaxed));
    if tick::DIRECT_ACTIVE.load(Relaxed) && BLINKER_CANCEL.load(Relaxed) && fx.blink.steer(steer) {
        // SAFETY: the caller's promise.
        unsafe { show_blinkers(fx) };
    }
}

unsafe fn buttons(fx: &mut Fx, ask: u32) {
    let car = fx.car;
    let mut said: Vec<String> = Vec::new();
    let mut missing = false;
    let word = |b: bool| if b { "on" } else { "off" };
    // SAFETY: the caller's promise, for every call here.
    unsafe {
        if ask & button::HEADLIGHTS != 0 {
            // what the car says until the button has set it once
            let reads = on(car, Native::GET_HEADLIGHT_STATE, &[]).map(|r| r & 7);
            let to = !fx.lights.unwrap_or(reads.is_some_and(|r| r != 0));
            if on(car, Native::SET_VEHICLE_LIGHTS, &[if to { 2 } else { 1 }]).is_some() {
                fx.lights = Some(to);
                let after = on(car, Native::GET_HEADLIGHT_STATE, &[]).map(|r| r & 7);
                said.push(format!("headlights {} (the car's own state read {reads:?}, then {after:?})", word(to)));
            } else {
                missing = true;
            }
        }
        if ask & (button::BLINK_LEFT | button::BLINK_RIGHT | button::HAZARDS) != 0 {
            if ask & button::BLINK_LEFT != 0 {
                fx.blink.press_left();
            }
            if ask & button::BLINK_RIGHT != 0 {
                fx.blink.press_right();
            }
            if ask & button::HAZARDS != 0 {
                fx.blink.press_hazards();
            }
            if show_blinkers(fx) {
                said.push(format!("blinkers: left {}, right {}", word(fx.blink.left), word(fx.blink.right)));
            } else {
                missing = true;
            }
        }
        if ask & button::HIGH_BEAM != 0 {
            if on(car, Native::SET_VEHICLE_FULLBEAM, &[u64::from(!fx.high_beam)]).is_some() {
                fx.high_beam = !fx.high_beam;
                said.push(format!("high beam {}", word(fx.high_beam)));
            } else {
                missing = true;
            }
        }
        if ask & button::CABIN_LIGHT != 0 {
            if on(car, Native::SET_VEHICLE_INTERIORLIGHT, &[u64::from(!fx.cabin_light)]).is_some() {
                fx.cabin_light = !fx.cabin_light;
                said.push(format!("cabin light {}", word(fx.cabin_light)));
            } else {
                missing = true;
            }
        }
        if ask & button::WINDOWS != 0 {
            let n = if fx.windows_down { Native::ROLL_UP_WINDOW } else { Native::ROLL_DOWN_WINDOW };
            if on(car, n, &[0]).is_some() && on(car, n, &[1]).is_some() {
                fx.windows_down = !fx.windows_down;
                said.push(format!("front windows {}", if fx.windows_down { "down" } else { "up" }));
            } else {
                missing = true;
            }
        }
        if ask & button::ROOF != 0 {
            match yes(car, Native::IS_VEHICLE_A_CONVERTIBLE, &[0]) {
                Some(true) => {
                    let at = on(car, Native::GET_CONVERTIBLE_ROOF_STATE, &[]).map(|r| r as u32);
                    let down = matches!(at, Some(0 | 3));
                    let n = if down { Native::LOWER_CONVERTIBLE_ROOF } else { Native::RAISE_CONVERTIBLE_ROOF };
                    if at.is_some() && on(car, n, &[0]).is_some() {
                        said.push(format!("roof {} (it read {at:?})", if down { "down" } else { "up" }));
                    } else {
                        missing = true;
                    }
                }
                Some(false) => {
                    overlay::message("no folding roof on this car", 2.0);
                    said.push("roof: this car has no folding roof".into());
                }
                None => missing = true,
            }
        }
    }
    if !said.is_empty() {
        log::line(format!("car: {}", said.join(", ")));
    }
    if missing {
        log::line("car: a car button's native is missing in this game (see 'game natives' at the start)");
        overlay::message("that button is not available in this game version", 2.0);
    }
}

unsafe fn drift(fx: &mut Fx, now: u64) {
    let want = DRIFT.load(Relaxed) && fx.car != [0, 0];
    // SAFETY: the caller's promise.
    unsafe {
        if fx.drift.0 != [0, 0] && (!want || fx.drift.0 != fx.car) {
            if exists(fx.drift.0) {
                on(fx.drift.0, Native::SET_VEHICLE_REDUCE_GRIP, &[0]);
            }
            fx.drift = ([0, 0], 0);
            log::line("drift tyres: off, the car's own grip again");
        }
        if want && now.saturating_sub(fx.drift.1) >= 1000 && on(fx.car, Native::SET_VEHICLE_REDUCE_GRIP, &[1]).is_some() {
            if fx.drift.0 == [0, 0] {
                log::line("drift tyres: on (the game's reduced grip)");
            }
            fx.drift = (fx.car, now);
        }
    }
}

/// The capacity given to a car without nitrous, and how often it is filled up while it is not firing.
const NITROUS_CAPACITY: f32 = 100.0;
const REFILL_MS: u64 = 10_000;

unsafe fn nitrous(fx: &mut Fx, now: u64) {
    let want = NITROUS_ANY.load(Relaxed) && fx.car != [0, 0];
    // SAFETY: the caller's promise.
    unsafe {
        if fx.nitrous.0 != [0, 0] && (!want || fx.nitrous.0 != fx.car) {
            if exists(fx.nitrous.0) {
                on(fx.nitrous.0, Native::OVERRIDE_NITROUS_CAPACITY, &[bits(0.0)]);
            }
            fx.nitrous = ([0, 0], 0);
            log::line("nitrous: taken off the car it was given to");
        }
        if !want || now.saturating_sub(fx.nitrous.1) < REFILL_MS {
            return;
        }
        fx.nitrous.1 = now;
        if fx.nitrous.0 == [0, 0] {
            // a car with its own keeps its own
            if yes(fx.car, Native::HAS_NITROUS, &[]) != Some(false) || on(fx.car, Native::OVERRIDE_NITROUS_CAPACITY, &[bits(NITROUS_CAPACITY)]).is_none() {
                return;
            }
            fx.nitrous.0 = fx.car;
            log::line("nitrous: given to this car");
        } else if yes(fx.car, Native::IS_NITROUS_ACTIVE, &[]) == Some(true) {
            return;
        }
        on(fx.car, Native::SET_NITROUS_LEVEL, &[bits(1.0)]);
    }
}

/// The hashes of the game's loaded weather types (VISE's find: count, table of 0x38-byte entries, the hash first), and
/// the count as the game has it.
fn weather_types() -> (u32, Vec<u32>) {
    let base = image::base();
    let raw = image::read(base + 0x0AB4_5E80, 4).map_or(0, |b| u32::from_le_bytes(b.try_into().unwrap_or_default()));
    let table = image::read(base + 0x0AB4_5EB8, 8).map_or(0, |b| u64::from_le_bytes(b.try_into().unwrap_or_default()) as usize);
    let entries = weather_count(raw).filter(|_| table != 0).and_then(|n| image::read(table, n * 0x38)).unwrap_or_default();
    (raw, entries.chunks_exact(0x38).map(|e| u32::from_le_bytes([e[0], e[1], e[2], e[3]])).collect())
}

/// The weather the game keeps until it is cleared, and the one it is blending to (0: none).
unsafe fn weather_override() -> (u32, u32) {
    let (mut kept, mut to) = ([0u32; 2], [0u32; 2]);
    // SAFETY: the caller's promise; two out pointers to our own cells.
    unsafe { natives::call(Native::GET_WEATHER_OVERRIDE, &[kept.as_mut_ptr() as u64, to.as_mut_ptr() as u64]) };
    (kept[0], to[0])
}

/// How wet the game has the road and the puddles now (0..1). Read only.
pub(super) fn wetness() -> [f32; 2] {
    [0x0AB4_6220, 0x0AB4_622C]
        .map(|at| image::read(image::base() + at, 4).map_or(f32::NAN, |b| f32::from_le_bytes(b.try_into().unwrap_or_default())))
}

/// Blend to a weather over `seconds` (0: at once), to `stay` until it is cleared or another is set.
unsafe fn set_weather(hash: u32, seconds: f32, stay: bool) -> bool {
    // SAFETY: the caller's promise; seven cells.
    unsafe { natives::call(Native::SET_WEATHER_TYPE, &weather_args(hash, seconds, stay)) }.is_some()
}

unsafe fn weather(fx: &mut Fx, now: u64) {
    // SAFETY: the caller's promise, for every call here.
    unsafe {
        let next = || natives::call(Native::GET_NEXT_WEATHER_TYPE_HASH_NAME, &[]).map(|r| r[0] as u32);
        let want = RAIN.load(Relaxed);
        let level = RAIN_LEVEL.load(Relaxed);
        if want && now >= fx.look_at {
            fx.look_at = now + 1000;
            if fx.types.is_empty() {
                (fx.types_raw, fx.types) = weather_types();
            }
            match (rain_type(&fx.types, level), next()) {
                (Some((name, rain)), Some(coming)) => {
                    let (kept, to) = weather_override();
                    let again = fx.rain == Some(rain);
                    if again && rain_held(rain, kept, to, coming) {
                        if !fx.rain_seen && to != rain {
                            fx.rain_seen = true;
                            log::line(format!("weather: the game has the rain (keeps {kept:08x}, blends to {to:08x}, next {coming:08x})"));
                        }
                    } else {
                        // switched on again while the last rain was still going away: what was before that one stands
                        if fx.rain.is_none() && fx.given_back == 0 {
                            fx.before = coming;
                        }
                        let seconds = if again { rain_back_seconds(kept) } else { 6.0 };
                        if set_weather(rain, seconds, true) {
                            fx.rain = Some(rain);
                            (fx.rain_seen, fx.given_back) = (false, 0);
                            // looked at again once it has blended in
                            fx.look_at = now + if seconds > 0.0 { seconds as u64 * 1000 + 2000 } else { 1000 };
                            fx.fights += u32::from(again);
                            if !again {
                                log::line(format!(
                                    "weather: rain on ({}, {name} {rain:08x}, one of the game's {} weathers; before it {:08x})",
                                    RAIN_LEVELS[level.min(2) as usize],
                                    fx.types.len(),
                                    fx.before
                                ));
                            } else if fx.fights.is_power_of_two() {
                                log::line(format!(
                                    "weather: the rain was let go (keeps {kept:08x}, blends to {to:08x}, next {coming:08x}); put back {} ({} times now)",
                                    if seconds > 0.0 { "slowly" } else { "at once" },
                                    fx.fights
                                ));
                            }
                        }
                    }
                }
                _ if !fx.refused => {
                    fx.refused = true;
                    log::line(format!(
                        "weather: rain not available (the game counts {} weathers, {} read; the rainy ones are not among them, or a native is missing)",
                        fx.types_raw,
                        fx.types.len()
                    ));
                    overlay::message("rain is not available right now", 3.0);
                }
                _ => {}
            }
        }
        if !want {
            fx.refused = false;
            if fx.rain.take().is_some() {
                (fx.fights, fx.look_at) = (0, 0);
                // back to what it was, then the game's own weather carries on from there; if it rained by itself before,
                // this leaves it raining
                if fx.before != 0 {
                    set_weather(fx.before, 6.0, false);
                }
                fx.given_back = now + 7000;
                log::line(format!("weather: rain off, back to {:08x} and the game's own weather", fx.before));
            }
        }
        if fx.given_back != 0 && now >= fx.given_back {
            let (kept, to) = weather_override();
            if to == fx.before && to != 0 {
                // cleared while it still blends, the game would keep the blend's weather afterwards
                fx.given_back = now + 1000;
            } else {
                fx.given_back = 0;
                // a weather a script set meanwhile is the script's
                if kept == fx.before || kept == 0 {
                    natives::call(Native::CLEAR_WEATHER_TYPE_PERSIST, &[]);
                }
            }
        }
        let wet = WET_ROAD.load(Relaxed).min(100);
        if wet != fx.wet {
            // one line once the slider rests
            if fx.wet_look == 0 {
                fx.wet_before = wetness();
            }
            fx.wet_look = now + 3000;
        }
        if fx.wet_look != 0 && now >= fx.wet_look {
            fx.wet_look = 0;
            let ([road, puddles], [road_was, puddles_was]) = (wetness(), fx.wet_before);
            log::line(format!("weather: wet road set to {wet}%: the game's road wetness {road_was:.2} -> {road:.2}, puddles {puddles_was:.2} -> {puddles:.2}"));
        }
        if wet != fx.wet || (wet > 0 && now.saturating_sub(fx.wet_at) > 5000) {
            if wet > 0 {
                let v = bits(wet as f32 / 100.0);
                natives::call(Native::SET_WETNESS_OVERRIDE, &[v]);
                natives::call(Native::SET_PUDDLE_LEVEL_OVERRIDE, &[v]);
            } else {
                natives::call(Native::CLEAR_WETNESS_OVERRIDE, &[]);
                natives::call(Native::CLEAR_PUDDLE_LEVEL_OVERRIDE, &[]);
            }
            if (wet > 0) != (fx.wet > 0) {
                log::line(if wet > 0 { format!("weather: road wetness and puddles held at {wet}%") } else { "weather: road wetness back to the game".into() });
            }
            (fx.wet, fx.wet_at) = (wet, now);
        }
    }
}

/// The readings, ten times a second; the slow ones once a second.
unsafe fn read(fx: &mut Fx, now: u64) {
    if now.saturating_sub(fx.read_at) < 100 {
        return;
    }
    fx.read_at = now;
    let car = fx.car;
    // SAFETY: the caller's promise, for every call here.
    unsafe {
        let mut s = 0;
        for (bit, n) in [
            (state::HANDBRAKE, Native::IS_VEHICLE_HANDBRAKE_ON),
            (state::HAS_NITROUS, Native::HAS_NITROUS),
            (state::NITROUS, Native::IS_NITROUS_ACTIVE),
            (state::ROLLED, Native::IS_VEHICLE_ROLLED_OVER),
        ] {
            if yes(car, n, &[]) == Some(true) {
                s |= bit;
            }
        }
        STATE.store(s, Relaxed);
        let mut t = 0u32;
        if yes(car, Native::IS_VEHICLE_ANY_TYRE_BURST, &[]) == Some(true) {
            // the game's tyre numbers: 0 and 1 the fronts, 4 and 5 the rears; a bike has 6 and 7
            let which: &[(u64, &[usize])] = if super::carmap::vehicle_kind() == 2 { &[(6, &[0, 1]), (7, &[2, 3])] } else { &[(0, &[0]), (1, &[1]), (4, &[2]), (5, &[3])] };
            for (n, slots) in which {
                let level = if yes(car, Native::IS_VEHICLE_TYRE_BURST, &[*n, 1]) == Some(true) {
                    2
                } else {
                    u32::from(yes(car, Native::IS_VEHICLE_TYRE_BURST, &[*n, 0]) == Some(true))
                };
                for &i in *slots {
                    t |= level << (2 * i);
                }
            }
        }
        if TYRES.swap(t, Relaxed) != t {
            let names = ["front left", "front right", "rear left", "rear right"];
            let list: Vec<String> = tyres().iter().zip(names).filter(|(t, _)| **t != Tyre::Good).map(|(t, n)| format!("{n} {}", if *t == Tyre::Rim { "on the rim" } else { "flat" })).collect();
            log::line(format!("tyres: {}", if list.is_empty() { "all good".into() } else { list.join(", ") }));
        }
        if now.saturating_sub(fx.slow_at) < 1000 {
            return;
        }
        let first = fx.slow_at == 0;
        fx.slow_at = now;
        let float = |n: Native, lo: f32, hi: f32| on(car, n, &[]).map(|r| f32::from_bits(r as u32)).filter(|v| (lo..=hi).contains(v)).unwrap_or(f32::NAN);
        let engine = float(Native::GET_VEHICLE_ENGINE_HEALTH, -0.01, 1.01);
        let limit = float(Native::GET_VEHICLE_ROAD_SPEED_LIMIT, 3.0, 70.0);
        // two floats the game writes: the tanks' room and what is in them
        let (mut room, mut level) = ([f32::NAN; 4], [f32::NAN; 4]);
        on(car, Native::GET_VEHICLE_PETROL_CAPACITY_AND_LEVEL, &[room.as_mut_ptr() as u64, level.as_mut_ptr() as u64]);
        let fuel = if room[0] > 0.1 && (0.0..=room[0] * 1.01).contains(&level[0]) { (level[0] / room[0]).min(1.0) } else { f32::NAN };
        ENGINE.store(engine.to_bits(), Relaxed);
        LIMIT.store(limit.to_bits(), Relaxed);
        FUEL.store(fuel.to_bits(), Relaxed);
        if first {
            log::line(format!(
                "car readings: engine health {engine:.2}, fuel {:.1} of {:.1}, road limit {limit:.1} m/s ({:.0} mph), nitrous {}, headlight state {:?}",
                level[0],
                room[0],
                limit * 2.237,
                if s & state::HAS_NITROUS != 0 { "yes" } else { "no" },
                on(car, Native::GET_HEADLIGHT_STATE, &[]).map(|r| r & 7)
            ));
        }
    }
}
