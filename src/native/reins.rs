//! The mod's hands on the tandem partner's car: the ways its steering, gas, brake and handbrake go in, and the checks
//! whether they arrive (the log says so once).
//!
//! The game's own driver sits in that car and wants to drive too. Steering goes in at the game's last step
//! (`last_step`), gas, gear and clutch at the gearbox's update, and all four through the game's input native, as for your own car, with
//! the driver's own inputs zeroed beside them (`steer::PARTNER_COMP`).

use std::sync::atomic::Ordering::Relaxed;

use super::natives::{self, Native};
use super::{gearbox, last_step, steer};
use crate::redrive::Hands;
use crate::score::MPH;

/// The places its controls go in: the wheel part, the gearbox, the input component.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Ways {
    pub wheels: u64,
    pub gearbox: u64,
    pub inputs: u64,
}

/// Inputs let go of are zeroed this long, or the car keeps the last ones.
const LET_GO_MS: u64 = 120;

#[derive(Clone, Copy, Debug, Default)]
pub struct Reins {
    car: [u64; 2],
    ways: Ways,
    looked: u64,
    held: bool,
    zero_until: u64,
}

impl Reins {
    pub fn new(car: [u64; 2]) -> Reins {
        Reins { car, ..Reins::default() }
    }

    /// Whether to look the ways up again: ten times a second, as the game may move a car's parts.
    pub fn stale(&self, now: u64) -> bool {
        self.looked == 0 || now.saturating_sub(self.looked) >= 100
    }
    pub fn found(&mut self, ways: Option<Ways>, now: u64) {
        self.looked = now;
        self.ways = ways.unwrap_or_default();
    }
    /// All three ways are known.
    pub fn whole(&self) -> bool {
        self.ways.wheels != 0 && self.ways.gearbox != 0 && self.ways.inputs != 0
    }

    /// Works the controls for this update. `None` for the gas leaves the engine to the game.
    ///
    /// # Safety
    /// On the game's script thread, inside its update; the car exists and has its input part.
    pub unsafe fn work(&mut self, h: Hands, now: u64) {
        steer::PARTNER_UNTIL.store(now + 150, Relaxed);
        steer::PARTNER_COMP.store(self.ways.inputs, Relaxed);
        last_step::set(last_step::PARTNER, self.ways.wheels, h.left, now);
        gearbox::set_partner(self.ways.gearbox, h.gas, h.gear, h.clutch);
        self.held = true;
        // SAFETY: the caller's promise.
        unsafe { self.write([h.left, h.gas, h.brake, h.hand]) };
    }

    /// Lets go: the game's driver has the car again. Told every update until it answers false.
    ///
    /// # Safety
    /// As [`Reins::work`].
    pub unsafe fn rest(&mut self, now: u64) -> bool {
        if self.held {
            self.held = false;
            self.zero_until = now + LET_GO_MS;
            off();
        }
        if self.zero_until == 0 {
            return false;
        }
        // SAFETY: the caller's promise.
        unsafe { self.write([0.0; 4]) };
        if now >= self.zero_until {
            self.zero_until = 0;
        }
        self.zero_until != 0
    }

    /// Marked as ours, so the raw steering hook lets it through.
    unsafe fn write(&self, values: [f32; 4]) {
        for (key, v) in steer::KEYS.into_iter().zip(values) {
            // SAFETY: the caller's promise; vehicle, key, value, 0.
            steer::ours(|| unsafe {
                natives::call(Native::SET_VEHICLE_CONTROL_INPUT_FLOAT, &[self.car[0], self.car[1], u64::from(key), u64::from(v.to_bits()), 0])
            });
        }
    }
}

/// Nothing goes into any partner's car any more: before it is given back or removed.
pub fn off() {
    steer::PARTNER_COMP.store(0, Relaxed);
    last_step::let_go(last_step::PARTNER);
    gearbox::let_partner_go();
}

/// What the ways did since the last call, for the log.
pub fn report() -> String {
    let z: [u64; 4] = std::array::from_fn(|i| steer::PARTNER_ZEROED[i].swap(0, Relaxed));
    format!(
        "{}; {}; its driver's own inputs taken out: steering {}, gas {}, brake {}, handbrake {}",
        last_step::partner_report(),
        gearbox::partner_report(),
        z[0],
        z[1],
        z[2],
        z[3]
    )
}

// ---- do they arrive?

/// The steering check: a little to the left, and what the front wheels did. It also gives the car's lock. First while the
/// partner stands and counts down, for a second or so; if nothing came, once more while it rolls, shortly, as the game may
/// not steer a parked car at all.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Steers {
    Unknown,
    /// Turned to the left since (ms); the front wheels' angle before (radians, positive left).
    Asked(u64, f32),
    /// Radians at the front wheels for full steering.
    Yes(f32),
    No,
}
const ASK_LEFT: f32 = 0.4;
pub const PARKED_MS: u64 = 1300;
pub const ROLLING_MS: u64 = 450;

impl Steers {
    /// The controls while it is being checked, for `ms`; `front` is the front wheels' angle now. A line for the log when it
    /// is known.
    pub fn step(&mut self, front: f32, now: u64, ms: u64) -> (Option<Hands>, Option<String>) {
        match *self {
            Steers::Unknown if front.is_finite() => *self = Steers::Asked(now, front),
            Steers::Unknown => {
                *self = Steers::No;
                return (None, Some("steering: not judged, the front wheels could not be read".into()));
            }
            Steers::Asked(since, before) if now.saturating_sub(since) >= ms => {
                let lock = front / ASK_LEFT;
                let yes = front - before.min(0.0) > 0.08 && (0.35..1.6).contains(&lock);
                *self = if yes { Steers::Yes(lock) } else { Steers::No };
                return (
                    None,
                    Some(format!(
                        "steering{}: {} the partner's car: front wheels {:+.1} to {:+.1} deg for {:.0}% left{}",
                        if ms == ROLLING_MS { " while it rolls" } else { "" },
                        if yes { "REACHES" } else { "does NOT reach" },
                        before.to_degrees(),
                        front.to_degrees(),
                        ASK_LEFT * 100.0,
                        if yes { format!(", so {:.0} deg at full steering", lock.to_degrees()) } else { String::new() }
                    )),
                );
            }
            Steers::Asked(..) => {}
            Steers::Yes(_) | Steers::No => return (None, None),
        }
        (Some(Hands { left: ASK_LEFT, ..Hands::default() }), None)
    }
}

/// Does it turn to the side its front wheels are read at? Judged once, rolling without a slide: a car that is steered with
/// left and right swapped would drive off the road at the first bend. In one piece, as between two slides a car turns
/// against its front wheels for a moment.
#[derive(Clone, Copy, Debug, Default)]
pub struct Turns {
    /// Seconds in a row it turned the same way as its wheels, or the other.
    run: f32,
    same: bool,
    judged: bool,
}

impl Turns {
    /// `front`: radians, `yaw`: rad/s, both positive left; `slide` in degrees. Whether it is right, and the line.
    pub fn step(&mut self, dt: f32, front: f32, yaw: f32, slide: f32, speed: f32) -> Option<(bool, String)> {
        let clear = front.abs() > 0.1 && yaw.abs() > 0.15 && slide.abs() < 6.0 && (3.0..15.0).contains(&speed);
        if self.judged || !clear {
            self.run = 0.0;
            return None;
        }
        let right = front * yaw > 0.0;
        self.run = if right == self.same { self.run + dt } else { dt };
        self.same = right;
        if self.run < if right { 0.4 } else { 0.7 } {
            return None;
        }
        self.judged = true;
        let how = if right { "turns the way it is steered" } else { "turns the OTHER WAY than it is steered" };
        Some((right, format!("the partner's car {how}: front wheels {:+.0} deg, turning {:+.0} deg a second (left positive)", front.to_degrees(), yaw.to_degrees())))
    }
}

/// The first press of the foot brake in a run: what the car's speed did.
#[derive(Clone, Copy, Debug, Default)]
pub struct Stop {
    t: f32,
    from: f32,
    judged: bool,
}

impl Stop {
    pub fn step(&mut self, dt: f32, brake: f32, speed: f32) -> Option<String> {
        if self.judged {
            return None;
        }
        if brake > 0.4 {
            if self.t == 0.0 {
                self.from = speed;
            }
            self.t += dt;
            return None;
        }
        let t = std::mem::take(&mut self.t);
        if t < 0.3 || self.from < 6.0 {
            return None;
        }
        self.judged = true;
        Some(format!("foot brake for {t:.1} s: the partner's car went from {:.0} to {:.0} mph, {:.1} m/s\u{b2} (a car that only rolls loses under 1)", self.from * MPH, speed * MPH, (self.from - speed) / t))
    }
}

/// The first long enough pull of the handbrake in a run: did the rear tyres slow down?
#[derive(Clone, Copy, Debug, Default)]
pub struct Pull {
    t: f32,
    before: [f32; 2],
    slowest: f32,
    judged: bool,
}

impl Pull {
    /// `rim`: the slower rear tyre's surface, `speed`: the car, m/s.
    pub fn step(&mut self, dt: f32, hand: f32, rim: f32, speed: f32) -> Option<String> {
        if self.judged || !rim.is_finite() {
            return None;
        }
        if hand > 0.5 {
            if self.t == 0.0 {
                (self.before, self.slowest) = ([rim, speed], rim);
            }
            self.t += dt;
            self.slowest = self.slowest.min(rim);
            return None;
        }
        let t = std::mem::take(&mut self.t);
        if t < 0.25 || self.before[1] < 6.0 {
            return None;
        }
        self.judged = true;
        let [rim, was] = self.before;
        let yes = self.slowest < 0.6 * rim.max(was * 0.8) && self.slowest < 0.75 * was;
        Some(format!(
            "handbrake for {t:.1} s: {} the partner's car: rear tyres {:.0} to {:.0} mph while the car went {:.0} to {:.0}",
            if yes { "REACHES" } else { "does NOT reach" },
            rim * MPH,
            self.slowest * MPH,
            was * MPH,
            speed * MPH
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_steering_check_gives_the_lock_or_says_no() {
        for (listens, lock) in [(true, 1.2f32), (false, 1.2)] {
            let (mut s, mut front, mut lines) = (Steers::Unknown, -0.1f32, Vec::new());
            for k in 0..60 {
                let (h, line) = s.step(front, 1000 + k * 40, PARKED_MS);
                lines.extend(line);
                let to = if listens { h.map_or(0.0, |h| h.left * lock) } else { -0.1 };
                front += (to - front) * 0.3;
            }
            assert_eq!(lines.len(), 1, "{lines:?}");
            match s {
                Steers::Yes(l) => assert!(listens && (l - lock).abs() < 0.03, "{l}"),
                other => assert!(!listens && other == Steers::No && lines[0].contains("does NOT reach"), "{other:?}"),
            }
        }
        let mut s = Steers::Unknown;
        assert!(s.step(f32::NAN, 5, PARKED_MS).1.is_some_and(|l| l.contains("not judged")) && s == Steers::No);
    }

    /// His log of 2026-12-27: the wheels went to 26.8 degrees for 40% left, and the check said no, because it read them with
    /// left and right swapped.
    #[test]
    fn wheels_that_went_left_by_26_8_degrees_were_reached() {
        let raw = 26.8f32.to_radians();
        let mut s = Steers::Unknown;
        s.step(crate::native::carmap::angle_left(0.0), 1000, PARKED_MS);
        let (_, line) = s.step(crate::native::carmap::angle_left(raw), 2400, PARKED_MS);
        assert!(line.is_some_and(|l| l.contains(": REACHES") && l.contains("so 67 deg")) && s == Steers::Yes(raw / 0.4));
        // and to the right is still a no: it would steer the wrong way
        let mut s = Steers::Unknown;
        s.step(0.0, 1000, PARKED_MS);
        assert!(s.step(-raw, 2400, PARKED_MS).1.is_some_and(|l| l.contains("does NOT reach")) && s == Steers::No);
    }

    #[test]
    fn a_car_that_turns_the_other_way_is_noticed_without_a_slide_only() {
        for (yaw, right) in [(0.5, true), (-0.5, false)] {
            let mut t = Turns::default();
            assert!((0..100).all(|_| t.step(0.04, 0.3, yaw, 25.0, 8.0).is_none()), "countersteer in a slide says nothing");
            assert!((0..100).all(|_| t.step(0.04, 0.01, yaw, 0.0, 8.0).is_none()), "nor do straight wheels");
            assert!((0..100).all(|k| t.step(0.04, -0.3, 0.5, if k % 10 < 8 { 1.0 } else { 20.0 }, 8.0).is_none()), "nor the moment between two slides");
            let told: Vec<_> = (0..100).filter_map(|_| t.step(0.04, 0.3, yaw, 1.0, 8.0)).collect();
            assert!(told.len() == 1 && told[0].0 == right, "{told:?}");
        }
    }

    #[test]
    fn the_first_real_braking_is_logged_once() {
        let (mut s, mut v, mut lines) = (Stop::default(), 20.0f32, Vec::new());
        for k in 0..200 {
            let brake = if (10..13).contains(&k) || (50..70).contains(&k) || (120..140).contains(&k) { 0.8 } else { 0.0 };
            v -= brake * 0.2;
            lines.extend(s.step(0.04, brake, v));
        }
        assert!(lines.len() == 1 && lines[0].contains("foot brake for 0.8 s"), "{lines:?}");
    }

    #[test]
    fn the_handbrake_is_judged_once_by_its_first_long_pull() {
        for locks in [true, false] {
            let (mut p, mut rim, mut lines) = (Pull::default(), 15.0f32, Vec::new());
            for k in 0..200 {
                // a twitch first, then real pulls
                let hand = if (10..12).contains(&k) || (50..65).contains(&k) || (100..115).contains(&k) { 1.0 } else { 0.0 };
                rim += (if hand > 0.0 && locks { 0.0 } else { 15.0 } - rim) * 0.5;
                lines.extend(p.step(0.04, hand, rim, 15.0));
            }
            assert_eq!(lines.len(), 1, "{lines:?}");
            assert_eq!(lines[0].contains("does NOT reach"), !locks, "{lines:?}");
        }
    }
}
