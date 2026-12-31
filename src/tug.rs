//! The left/right tug: one front tyre pushes or brakes harder than the other, and the rim goes to a side. Braking with one
//! wheel on the grass, power on a split surface, a front wheel that locks.
//!
//! The idea, and where to look for the reading, are from wheel-bridge (maruyamajin, GPL-3.0-or-later): it reads each tyre's
//! lengthwise force right after the sideways one, in a table of the car's. In the wheel object this mod reads, the sideways
//! force is at +0xb40, so the lengthwise one should be at +0xb44. The code is our own.
//!
//! Should be: nobody has seen it in this place yet. So [`Check`] holds it against the car first. The four tyres' lengthwise
//! forces together are what speeds the car up and slows it down; only a number that does that is used. Until then, and if
//! it does not, there is no tug.

use crate::ffb::smoothstep;
use crate::surface::Glide;

/// The numbers looked at in a wheel object. The first is the one to be used; the others are only in the log, for the case
/// that it is not the one.
pub const PLACES: [usize; 3] = [0xB44, 0xB48, 0xB54];

/// Readings it takes, and how much the speeding up must have varied, (m/s²)²: gas and brake, not cruising.
const ENOUGH: u32 = 200;
const VARIED: f64 = 1.5;
/// Still not clear after this many: said once, and begun again.
const UNCLEAR: u32 = 3000;
/// How well it has to follow, and how big it may be against the car's own.
const FOLLOWS: f64 = 0.85;
const SIZE: (f64, f64) = (0.5, 1.7);
/// Both sides are averaged over about this long, seconds: the readings are not from the same moment.
const AVERAGE: f32 = 0.12;

#[derive(Clone, Copy, Debug, Default)]
struct Sums {
    y: f64,
    yy: f64,
    xy: f64,
}

/// What the check found.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Found {
    /// It is the lengthwise force: 1 when plus is forward, -1 when plus is backward.
    pub sign: Option<f32>,
    /// How each place follows the car, -1..1, and how big the first one is against it.
    pub follows: [f64; 3],
    pub size: f64,
    pub readings: u32,
}

/// Is the number the lengthwise force? The car's own speeding up says it.
#[derive(Clone, Debug, Default)]
pub struct Check {
    last: Option<([f32; 3], f32)>,
    /// Averaged: the car's speeding up, and the tyres' for each place.
    smooth: Option<[f32; 4]>,
    n: u32,
    x: f64,
    xx: f64,
    places: [Sums; 3],
}

impl Check {
    /// One reading. `motion`: forward and sideways (right +) speed, m/s, and the yaw rate (left +), rad/s. `sums`: each
    /// place's four tyres together, over the car's mass, m/s². `None` where it cannot be told now (a wheel in the air, the
    /// fronts turned: theirs may count along the wheel). `t` seconds.
    pub fn add(&mut self, t: f32, motion: [f32; 3], sums: Option<[f32; 3]>) -> Option<Found> {
        let Some((was, at)) = self.last else {
            self.last = Some((motion, t));
            return None;
        };
        if was == motion {
            return None;
        }
        self.last = Some((motion, t));
        let gap = t - at;
        // in a turning car the forward speed also changes because forward is another way now
        let a = (motion[0] - was[0]) / gap.max(0.001) + motion[2] * motion[1];
        let Some(s) = sums.filter(|s| (0.005..0.1).contains(&gap) && a.abs() < 25.0 && s.iter().all(|v| v.is_finite()) && motion[0] > 3.0) else {
            self.smooth = None;
            return None;
        };
        let new = [a, s[0], s[1], s[2]];
        let Some(m) = self.smooth.as_mut() else {
            self.smooth = Some(new);
            return None;
        };
        for (m, v) in m.iter_mut().zip(new) {
            *m += (v - *m) * (gap / (gap + AVERAGE));
        }
        let x = f64::from(m[0]);
        self.n += 1;
        self.x += x;
        self.xx += x * x;
        for (p, y) in self.places.iter_mut().zip(&m[1..]) {
            let y = f64::from(*y);
            p.y += y;
            p.yy += y * y;
            p.xy += x * y;
        }
        let n = f64::from(self.n);
        let varied = self.xx / n - (self.x / n).powi(2);
        if self.n < ENOUGH || varied < VARIED {
            return None;
        }
        let with = |p: &Sums| p.xy / n - self.x * p.y / (n * n);
        let follows = self.places.map(|p| {
            let own = p.yy / n - (p.y / n).powi(2);
            if own > 1e-9 { with(&p) / (own * varied).sqrt() } else { 0.0 }
        });
        let size = (with(&self.places[0]) / varied).abs();
        let is = follows[0].abs() >= FOLLOWS && (SIZE.0..=SIZE.1).contains(&size);
        if !is && self.n < UNCLEAR {
            return None;
        }
        let found = Found { sign: is.then(|| follows[0].signum() as f32), follows, size, readings: self.n };
        *self = Check::default();
        Some(found)
    }
}

impl Found {
    pub fn tell(&self) -> String {
        let how = format!("follows the car's speeding up and braking {:+.2} and is {:.2} times as big, over {} readings", self.follows[0], self.size, self.readings);
        match self.sign {
            Some(s) => format!("tug: the front tyres' lengthwise force is read (wheel +{:#x}, plus is {}): it {how}", PLACES[0], if s > 0.0 { "forward" } else { "backward" }),
            None => format!("tug: no lengthwise force at wheel +{:#x}, so there is no tug: it {how} (+{:#x}: {:+.2}, +{:#x}: {:+.2})", PLACES[0], PLACES[1], self.follows[1], PLACES[2], self.follows[2]),
        }
    }
}

/// Nm for a difference as big as the front's weight, and the most.
const PER: f32 = 2.2;
const MOST: f32 = 1.2;
/// Less than this share of the front's weight is not a tug.
const NONE: f32 = 0.02;
/// What is left of it in a slide: the wheel has to swing freely there.
const IN_A_SLIDE: f32 = 0.25;

#[derive(Debug, Default)]
pub struct Tug {
    glide: Glide,
    /// The hardest to the left and to the right, Nm, for the log.
    pub hardest: [f32; 2],
}

impl Tug {
    /// The torque now, Nm, positive to the right. `fx` the fronts' lengthwise forces (left, right; forward +), newtons;
    /// `sliding` 0..1, the rear out; `amount` the setting, 1 = 100%.
    pub fn step(&mut self, dt: f32, fx: Option<[f32; 2]>, mass: f32, speed: f32, sliding: f32, amount: f32) -> f32 {
        let Some(f) = fx.filter(|f| amount > 0.0 && f.iter().all(|v| v.is_finite())) else {
            self.glide = Glide::default();
            return 0.0;
        };
        // The tyre stands outside the line it steers around: a left one held back turns the wheels left, a left one that
        // pulls turns them right.
        let share = (f[0] - f[1]) / (mass.max(300.0) * 9.81 / 2.0);
        let share = self.glide.step(dt, share);
        let over = (share.abs() - NONE).max(0.0) * share.signum();
        let nm = MOST * (over * PER / MOST).tanh() * smoothstep(1.0, 5.0, speed.abs()) * (1.0 - (1.0 - IN_A_SLIDE) * sliding.clamp(0.0, 1.0)) * amount;
        let side = &mut self.hardest[usize::from(nm > 0.0)];
        *side = side.max(nm.abs());
        nm
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DT: f32 = 0.0085;

    /// A drive of gas, brake and corners, read every 25 ms; `tyres` makes the three places' sums from the true speeding up.
    fn drive(tyres: impl Fn(f32, f32) -> [f32; 3]) -> Option<Found> {
        let mut c = Check::default();
        let mut v = 15.0f32;
        let mut seen = 0.0;
        for i in 0..8000 {
            let t = i as f32 * 0.025;
            let a = 4.0 * (t * 0.9).sin() + 1.5 * (t * 2.3).sin();
            let (yaw, side) = (0.3 * (t * 0.5).sin(), 1.5 * (t * 0.7).cos());
            v += (a - yaw * side) * 0.025;
            // the mod looks every 8.5 ms: it sees each reading somewhat late, and never twice the same
            while seen < t {
                seen += DT;
            }
            let found = c.add(seen, [v, side, yaw], Some(tyres(a, t)));
            if found.is_some() {
                return found;
            }
        }
        None
    }

    #[test]
    fn the_lengthwise_force_is_known_by_what_the_car_does() {
        // with some wind, a slope, and readings that are not from the same moment
        let f = drive(|a, t| [a + 0.4 + 0.5 * (t * 3.1).sin(), 0.0, 7.0 * (t * 1.7).sin()]).unwrap();
        assert_eq!(f.sign, Some(1.0), "{f:?}");
        assert!((0.8..1.2).contains(&f.size) && f.tell().contains("is read"), "{}", f.tell());
        assert_eq!(drive(|a, _| [-a, 0.0, 0.0]).unwrap().sign, Some(-1.0), "counted the other way round");
    }

    #[test]
    fn another_number_in_its_place_gives_no_tug() {
        let wrong = drive(|a, t| [5.0 * (t * 1.7).sin(), a, 0.0]).unwrap();
        assert_eq!(wrong.sign, None, "{wrong:?}");
        assert!(wrong.follows[1] > 0.9 && wrong.tell().contains("no tug") && wrong.tell().contains("+0xb48: +"), "{}", wrong.tell());
        assert_eq!(drive(|_, _| [0.0; 3]).unwrap().sign, None, "always 0");
        assert_eq!(drive(|a, _| [a * 100.0, 0.0, 0.0]).unwrap().sign, None, "follows, but is no force");
    }

    #[test]
    fn cruising_proves_nothing() {
        let mut c = Check::default();
        for i in 0..6000 {
            let t = i as f32 * 0.025;
            assert_eq!(c.add(t, [20.0 + 0.01 * (t * 3.0).sin(), 0.0, 0.0], Some([0.03 * (t * 3.0).cos(), 0.0, 0.0])), None);
        }
    }

    fn at(fx: [f32; 2], sliding: f32) -> f32 {
        let mut t = Tug::default();
        (0..60).map(|_| t.step(DT, Some(fx), 1400.0, 20.0, sliding, 1.0)).last().unwrap()
    }

    #[test]
    fn braking_with_one_side_on_the_grass_pulls_to_the_side_that_grips() {
        // the right front on the grass brakes half as hard
        let nm = at([-3400.0, -1700.0], 0.0);
        assert!((-0.8..-0.3).contains(&nm), "to the left: {nm}");
        assert!((nm + at([-1700.0, -3400.0], 0.0)).abs() < 1e-5, "and the same to the right");
        assert!(at([1500.0, 300.0], 0.0) > 0.2, "the left one pulling the car turns it right");
    }

    #[test]
    fn both_the_same_is_no_tug() {
        assert_eq!(at([-5000.0, -5000.0], 0.0), 0.0);
        assert_eq!(at([-5000.0, -4950.0], 0.0), 0.0, "nor is next to nothing");
    }

    #[test]
    fn it_is_never_hard_and_little_in_a_slide() {
        assert!(at([-9000.0, 9000.0], 0.0).abs() <= MOST);
        assert!(at([-3400.0, -1700.0], 1.0).abs() < 0.3 * at([-3400.0, -1700.0], 0.0).abs());
    }

    #[test]
    fn switched_off_not_read_or_parked_there_is_none() {
        let mut t = Tug::default();
        assert_eq!(t.step(DT, Some([-3000.0, 0.0]), 1400.0, 20.0, 0.0, 0.0), 0.0);
        assert_eq!(t.step(DT, None, 1400.0, 20.0, 0.0, 1.0), 0.0);
        assert_eq!(t.step(DT, Some([f32::NAN, 0.0]), 1400.0, 20.0, 0.0, 1.0), 0.0);
        assert_eq!(t.step(DT, Some([-3000.0, 0.0]), 1400.0, 0.2, 0.0, 1.0), 0.0);
        assert_eq!(t.hardest, [0.0; 2]);
    }
}
