//! The drift extras: gear shifts and the rear sliding, felt in the wheel; the handbrake by how far it is pulled; and the
//! rules for slow motion. Plain and tested; the game side is `native::drift` (the game's own natives) and
//! `native::handling` (the handling values).

/// What this adds to the wheel in one step: a push (positive turns the rim right) and a vibration.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Feel {
    pub push: f32,
    pub vibration: f32,
    pub hz: f32,
}

/// Each half of the thump: long enough for a wheel that takes 40 to 60 forces a second.
const THUMP_HALF: f32 = 0.05;
/// A lever held against a gear it cannot take grinds this long, then only rests there.
const GRIND_MOST: f32 = 0.8;
const GRIND_HZ: f32 = 28.0;

/// A thump on every gear change, harder at high revs, and a grinding buzz on a missed gear.
#[derive(Debug, Default)]
pub struct ShiftFeel {
    last: Option<i32>,
    since: Option<f32>,
    size: f32,
    grind: f32,
    pub thumps: u32,
    pub grinds: u32,
}

impl ShiftFeel {
    /// `gear` as the gauge shows it (-1 R, 0 N, 1..; None when not known), `revs` the share of the top revs, `missed`
    /// a gear that did not go in (no clutch, or a downshift refused). `strength` 0..2.
    pub fn step(&mut self, dt: f32, gear: Option<i32>, revs: f32, missed: bool, strength: f32) -> Feel {
        let Some(gear) = gear.filter(|_| strength > 0.0) else {
            *self = ShiftFeel { thumps: self.thumps, grinds: self.grinds, ..Default::default() };
            return Feel::default();
        };
        // into a gear thumps; out into neutral does not
        if self.last.is_some_and(|l| l != gear) && gear != 0 {
            self.since = Some(0.0);
            self.size = 0.10 + 0.25 * revs.clamp(0.0, 1.0);
            self.thumps += 1;
        }
        self.last = Some(gear);
        let mut out = Feel::default();
        if let Some(t) = self.since {
            if t < 2.0 * THUMP_HALF {
                out.push = self.size * strength * if t < THUMP_HALF { 1.0 } else { -1.0 };
                self.since = Some(t + dt);
            } else {
                self.since = None;
            }
        }
        if !missed {
            self.grind = 0.0;
        } else {
            if self.grind == 0.0 {
                self.grinds += 1;
            }
            if self.grind < GRIND_MOST {
                out.vibration = (0.35 * strength).min(0.7);
                out.hz = GRIND_HZ;
            }
            self.grind += dt.max(1e-4);
        }
        out
    }
}

/// The rear counts as out past this slip angle, and as gripping again below the other (radians: 8 and 4 degrees).
const REAR_OUT: f32 = 0.14;
const REAR_BACK: f32 = 0.07;
/// Below this speed over the road, whichever way (m/s), slip angles say little, and a burnout is not a slide.
const REAR_FROM: f32 = 5.0;
/// Rolling backward faster than this it has spun: the wheel has nothing to say about the rear.
const SPUN: f32 = -2.0;
const TUG: f32 = 0.18;
const REAR_AXLE_M: f32 = 1.3;

/// A tug in the wheel when the rear steps out, and one the other way when it grips again.
#[derive(Debug, Default)]
pub struct RearFeel {
    /// Sliding: which way the rear went (+1 right) and for how long.
    out: Option<(f32, f32)>,
    tug: f32,
    since: Option<f32>,
    pub outs: u32,
    pub grips: u32,
}

impl RearFeel {
    /// `slip` the rear tyres' slip angle, radians (the game's; None when not read), `fwd` and `side` the car's speeds
    /// (m/s, right positive), `yaw` its turning (rad/s, left positive). `strength` 0..2.
    pub fn step(&mut self, dt: f32, slip: Option<f32>, fwd: f32, side: f32, yaw: f32, strength: f32) -> Feel {
        // the whole speed: deep in a drift the car goes mostly sideways
        let moving = fwd.hypot(side) > REAR_FROM && fwd > SPUN;
        let Some(slip) = slip.map(f32::abs).filter(|s| s.is_finite() && moving && strength > 0.0) else {
            *self = RearFeel { outs: self.outs, grips: self.grips, ..Default::default() };
            return Feel::default();
        };
        match self.out.as_mut() {
            None if slip > REAR_OUT => {
                // the rear axle's own sideways speed: turning left swings it to the right
                let way = if side + REAR_AXLE_M * yaw >= 0.0 { 1.0 } else { -1.0 };
                self.out = Some((way, 0.0));
                // toward the countersteer, the way the front wheels want to go
                (self.tug, self.since) = (way, Some(0.0));
                self.outs += 1;
            }
            Some((way, held)) => {
                *held += dt;
                if slip < REAR_BACK {
                    if *held > 0.15 {
                        (self.tug, self.since) = (-0.8 * *way, Some(0.0));
                        self.grips += 1;
                    }
                    self.out = None;
                }
            }
            None => {}
        }
        let mut push = 0.0;
        if let Some(t) = self.since {
            if t < TUG {
                push = 0.35 * strength * self.tug * (std::f32::consts::PI * t / TUG).sin();
                self.since = Some(t + dt);
            } else {
                self.since = None;
            }
        }
        Feel { push, ..Default::default() }
    }
}

/// The handbrake force for a pull (0..1): the car's own times the strength at a full pull, less for less.
pub fn handbrake_force(stock: f32, strength: u32, pull: f32) -> f32 {
    stock * strength as f32 / 100.0 * pull.clamp(0.0, 1.0)
}

/// Slow motion's share of normal speed. The game locks its clock up at 0, so never near it.
pub fn slow_scale(percent: u32) -> f32 {
    percent.clamp(20, 90) as f32 / 100.0
}

/// The slow motion button: one press on, the next off, so that both hands stay on the wheel.
#[derive(Clone, Copy, Debug, Default)]
pub struct SlowSwitch {
    on: bool,
    was_down: bool,
}

impl SlowSwitch {
    /// `down`: the button, as far as it counts now (not in the menu); `may`: in a car, the wheel on, allowed in the
    /// menu. Without that it goes off and stays off until the next press.
    pub fn step(&mut self, down: bool, may: bool) -> bool {
        let was_down = std::mem::replace(&mut self.was_down, down);
        let pressed = down && !was_down;
        self.on = may && (self.on != pressed);
        self.on
    }
    /// The game would not, or took it over: the next press switches it on again.
    pub fn off(&mut self) {
        self.on = false;
    }
}

/// Whether the game's own scale leaves room for ours: at normal speed, nothing else is slowing it.
pub fn slow_free(scale: f32) -> bool {
    (scale - 1.0).abs() < 0.01
}

#[cfg(test)]
mod tests {
    use super::*;

    const DT: f32 = 0.008;

    #[test]
    fn every_shift_thumps_and_harder_at_high_revs() {
        let peak = |revs: f32| {
            let mut f = ShiftFeel::default();
            f.step(DT, Some(2), revs, false, 1.0);
            let pushes: Vec<f32> = (0..30).map(|_| f.step(DT, Some(3), revs, false, 1.0).push).collect();
            assert!(pushes.iter().any(|p| *p > 0.0) && pushes.iter().any(|p| *p < 0.0), "there and back");
            assert_eq!(*pushes.last().unwrap(), 0.0, "and over");
            pushes.iter().fold(0.0f32, |m, p| m.max(*p))
        };
        assert!(peak(0.9) > 1.5 * peak(0.2));
    }

    #[test]
    fn neutral_getting_in_and_off_do_not_thump() {
        let mut f = ShiftFeel::default();
        assert_eq!(f.step(DT, Some(1), 0.5, false, 1.0), Feel::default(), "the first gear seen is no shift");
        assert_eq!(f.step(DT, Some(0), 0.5, false, 1.0), Feel::default());
        assert_eq!(f.step(DT, None, 0.5, false, 1.0), Feel::default());
        assert_eq!(f.step(DT, Some(4), 0.5, false, 1.0), Feel::default(), "another car");
        assert_eq!(f.step(DT, Some(5), 0.5, true, 0.0), Feel::default(), "off");
        assert_eq!((f.thumps, f.grinds), (0, 0));
    }

    #[test]
    fn a_missed_gear_grinds_and_stops_by_itself() {
        let mut f = ShiftFeel::default();
        let on: Vec<bool> = (0..200).map(|_| f.step(DT, Some(0), 0.5, true, 1.0).vibration > 0.0).collect();
        assert!(on[0] && on[90] && !on[110] && !on[199]);
        f.step(DT, Some(0), 0.5, false, 1.0);
        assert!(f.step(DT, Some(0), 0.5, true, 1.0).vibration > 0.0, "again on the next miss");
        assert_eq!(f.grinds, 2);
    }

    #[test]
    fn the_rear_stepping_out_tugs_toward_the_countersteer_and_back_when_it_grips() {
        // turning left, the rear swings right: countersteer is right, positive
        for way in [1.0f32, -1.0] {
            let mut f = RearFeel::default();
            assert_eq!(f.step(DT, Some(0.05), 15.0, 0.0, 0.3 * way, 1.0).push, 0.0);
            let out: f32 = (0..40).map(|_| f.step(DT, Some(0.4), 15.0, 1.0 * way, 1.0 * way, 1.0).push).sum();
            assert!(out * way > 0.5, "{out}");
            let back: f32 = (0..40).map(|_| f.step(DT, Some(0.02), 15.0, 0.0, 0.2 * way, 1.0).push).sum();
            assert!(back * way < -0.5, "{back}");
            assert_eq!((f.outs, f.grips), (1, 1));
        }
    }

    #[test]
    fn a_long_drift_tugs_once_and_a_burnout_not_at_all() {
        let mut f = RearFeel::default();
        for i in 0..500 {
            // wobbling between 5 and 30 degrees: never back under the grip line
            f.step(DT, Some(if i % 40 < 20 { 0.09 } else { 0.5 }), 15.0, 2.0, 0.5, 1.0);
        }
        assert_eq!((f.outs, f.grips), (1, 0));
        let mut f = RearFeel::default();
        for _ in 0..100 {
            assert_eq!(f.step(DT, Some(1.2), 1.0, 0.5, 0.0, 1.0), Feel::default());
        }
    }

    #[test]
    fn a_deep_drift_is_still_a_slide() {
        // his log of 0.31.0: 4.8 m/s forward, 10.3 sideways; the slide was dropped below 5 forward and began again after
        for way in [1.0f32, -1.0] {
            let mut f = RearFeel::default();
            for fwd in [9.0, 4.8, 1.0, 4.8, 9.0] {
                for _ in 0..40 {
                    f.step(DT, Some(0.8), fwd, 10.3 * way, 1.9 * way, 1.0);
                }
            }
            assert_eq!((f.outs, f.grips), (1, 0), "one slide, one tug");
            let back: f32 = (0..40).map(|_| f.step(DT, Some(0.02), 12.0, 0.0, 0.0, 1.0).push).sum();
            assert!(back * way < -0.5 && f.grips == 1, "and the tug back when it grips");
        }
        let mut f = RearFeel::default();
        assert_eq!(f.step(DT, Some(0.8), -9.0, 3.0, 0.0, 1.0), Feel::default(), "spun round, rolling backward");
    }

    #[test]
    fn the_handbrake_bites_by_how_far_it_is_pulled() {
        assert_eq!(handbrake_force(0.45, 100, 0.0), 0.0);
        assert!((handbrake_force(0.45, 100, 0.5) - 0.225).abs() < 1e-6);
        assert!((handbrake_force(0.45, 100, 1.0) - 0.45).abs() < 1e-6);
        assert!((handbrake_force(0.45, 200, 1.0) - 0.9).abs() < 1e-6);
    }

    #[test]
    fn slow_motion_stays_on_without_holding_the_button() {
        let mut s = SlowSwitch::default();
        assert!(!s.step(false, true));
        // pressed and held a while: on, once; let go: still on
        assert!(s.step(true, true) && s.step(true, true) && s.step(false, true) && s.step(false, true));
        assert!(!s.step(true, true) && !s.step(true, true) && !s.step(false, true), "the next press is off");
        // out of the car: off, and not on again by itself
        assert!(s.step(true, true) && !s.step(false, false) && !s.step(false, true));
        // a press that did not count does not count later either
        assert!(!s.step(true, false) && !s.step(true, true));
        s.step(false, true);
        // the game took it over: one press, not two, brings it back
        assert!(s.step(true, true));
        s.off();
        assert!(!s.step(true, true) && !s.step(false, true) && s.step(true, true));
    }

    #[test]
    fn slow_motion_never_stops_the_clock() {
        assert_eq!(slow_scale(0), 0.2);
        assert_eq!(slow_scale(40), 0.4);
        assert!(slow_free(1.0) && !slow_free(0.1));
    }
}
