//! What the car rolls over, felt in the steering: the small movements of the two front wheels on their suspension, and the
//! bumps of loose ground. And [`Glide`], which goes from one game reading to the next instead of jumping.
//!
//! Why it is here (0.67.0, DrDraxon on 0.66.1: "ground felt like nothing. it felt like just tyre force and how much of it"):
//! rough ground came to about 0.09 Nm against 0.3 to 1.1 Nm from the tyres, a road gave exactly nothing, and what the
//! suspension does below a kerb's 0.35 m/s was thrown away.
//!
//! The suspension's movements are the game's own, nothing is made up on a road: where the game's road is flat, the wheel is
//! still. On loose ground the game says how big its bumps are, per tyre; where each bump lies is ours. The strengths in Nm
//! are ours too, to be tuned by feel. Everything swings around zero, so nothing here pushes the wheel to one side.

use crate::ffb::smoothstep;
use crate::road_feel::Fronts;

/// A value that comes in steps, one per game reading (23 to 40 ms), as a line: it reaches each reading when the next one is
/// due. That is up to one reading later.
#[derive(Clone, Copy, Debug, Default)]
pub struct Glide {
    from: f32,
    to: f32,
    /// Seconds since the last new reading, and how long one takes, on average.
    t: f32,
    every: f32,
    going: bool,
}

/// The shortest and longest a reading is taken to last, seconds. After a longer gap it does not crawl.
const EVERY: (f32, f32) = (0.008, 0.045);

impl Glide {
    pub fn step(&mut self, dt: f32, value: f32) -> f32 {
        if !self.going {
            *self = Glide { from: value, to: value, t: 0.0, every: 0.03, going: true };
            return value;
        }
        self.t += dt;
        if (value - self.to).abs() > 1e-6 {
            let now = self.now();
            self.every += (self.t.clamp(EVERY.0, EVERY.1) - self.every) * 0.2;
            // this step is already the first of the way
            (self.from, self.to, self.t) = (now, value, dt);
        }
        self.now()
    }

    fn now(&self) -> f32 {
        self.from + (self.to - self.from) * (self.t / self.every).min(1.0)
    }
}

/// The part of a movement that is quicker than about 3 Hz; the body rolling and diving is slower.
#[derive(Clone, Copy, Debug, Default)]
struct Quick([f32; 2]);
const QUICK: f32 = 0.05;

impl Quick {
    /// Taken off twice: once leaves a third of a quick flick from side to side.
    fn step(&mut self, dt: f32, mut v: f32) -> f32 {
        for slow in &mut self.0 {
            *slow += (v - *slow) * (dt / (dt + QUICK));
            v -= *slow;
        }
        v
    }
}

/// Nm for each m/s one front wheel moves more than the other, and for each m/s both move together (that has no side, so it
/// counts half), and the most the suspension gives. A kerb's knock (`road_feel`) begins where this ends.
const SIDE: f32 = 1.6;
const BOTH: f32 = 0.8;
const MOST: f32 = 0.5;
/// Loose ground, Nm at a roughness of 1 with both fronts on it. It was 0.35.
const LOOSE: f32 = 1.0;
/// Metres from bump to bump, and each layer's share.
const LAYERS: [(f32, f32, u64); 3] = [(2.5, 0.65, 0x51), (0.9, 0.35, 0x52), (0.45, 0.25, 0x53)];
/// More bumps a second than this and a layer is gone: it would be a buzz (once tried, not liked), and the wheel takes 60 to
/// 120 forces a second.
const TOO_QUICK: (f32, f32) = (16.0, 28.0);

/// The ground at `m` metres rolled, at `speed`, for one side.
fn loose(m: f32, speed: f32, side: u64) -> f32 {
    LAYERS
        .iter()
        .map(|&(spacing, weight, seed)| {
            let left = 1.0 - smoothstep(TOO_QUICK.0, TOO_QUICK.1, speed / spacing);
            if left > 0.0 { left * weight * crate::ffb3::ground_at(m, &[(spacing, 1.0, seed ^ (side << 8))]) } else { 0.0 }
        })
        .sum()
}

/// What came of it, for the log.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Tally {
    /// Steps on a road and on loose ground, and the forces' squares added up, Nm².
    pub road: (u32, f64),
    pub loose: (u32, f64),
    pub hardest: f32,
    /// How fast the fronts moved apart from the body, m/s, squares added up, on a road.
    pub moved: f64,
}

#[derive(Debug, Default)]
pub struct Surface {
    up: [Glide; 2],
    quick: [Quick; 2],
    rolled: f32,
    pub tally: Tally,
}

impl Surface {
    /// The torque now, Nm, positive to the right. `amount` the setting, 1 = 100%. `landing`: the landing thump speaks for
    /// what the suspension does.
    pub fn step(&mut self, dt: f32, fronts: Option<Fronts>, speed: f32, landing: bool, amount: f32) -> f32 {
        let dt = dt.clamp(0.0005, 0.1);
        let speed = speed.abs();
        self.rolled = (self.rolled + speed * dt) % 100_000.0;
        let Some(f) = fronts.filter(|_| amount > 0.0) else {
            (self.up, self.quick) = Default::default();
            return 0.0;
        };
        let v: [f32; 2] = std::array::from_fn(|i| {
            // a wheel in the air, or just down again, says nothing
            let up = if landing { 0.0 } else { f.up[i].unwrap_or(0.0) };
            let up = self.up[i].step(dt, up);
            self.quick[i].step(dt, up)
        });
        // toward the side that comes up, as with a kerb
        let raw = SIDE * (v[1] - v[0]) + BOTH * (v[0] + v[1]) / 2.0;
        let road = MOST * (raw / MOST).tanh();
        // each front on its own ground: one wheel on the grass is half of it
        let rough: f32 = (0..2).map(|i| f.rough[i].clamp(0.0, 1.5) * loose(self.rolled, speed, i as u64 + 1) / std::f32::consts::SQRT_2).sum();
        let nm = (road + LOOSE * rough) * smoothstep(0.5, 6.0, speed) * amount;
        if speed > 2.0 {
            let on = if f.rough.iter().any(|r| *r > 0.0) { &mut self.tally.loose } else { &mut self.tally.road };
            *on = (on.0 + 1, on.1 + f64::from(nm * nm));
            if f.rough == [0.0; 2] {
                self.tally.moved += f64::from((v[0] * v[0] + v[1] * v[1]) / 2.0);
            }
            self.tally.hardest = self.tally.hardest.max(nm.abs());
        }
        nm
    }

    pub fn take_tally(&mut self) -> Tally {
        std::mem::take(&mut self.tally)
    }
}

/// The tally in words, for the log; `None` when the car did not roll.
pub fn tell(n: &Tally) -> Option<String> {
    let mean = |(steps, sum): (u32, f64)| (sum / f64::from(steps.max(1))).sqrt();
    let all = n.road.0 + n.loose.0;
    (all > 0).then(|| {
        format!(
            "on a road {:.2} Nm on average (the front wheels moving {:.3} m/s by themselves), on loose ground {:.2} Nm ({:.0}% of the way), the hardest {:.2} Nm",
            mean(n.road),
            mean((n.road.0, n.moved)),
            mean(n.loose),
            100.0 * f64::from(n.loose.0) / f64::from(all),
            n.hardest
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const DT: f32 = 0.0085;

    fn on(up: [f32; 2], rough: [f32; 2]) -> Option<Fronts> {
        Some(Fronts { up: up.map(Some), rough, ..Default::default() })
    }
    fn strength(v: &[f32]) -> f32 {
        (v.iter().map(|x| x * x).sum::<f32>() / v.len() as f32).sqrt()
    }
    fn drive(secs: f32, speed: f32, amount: f32, at: impl Fn(f32) -> ([f32; 2], [f32; 2])) -> Vec<f32> {
        let mut s = Surface::default();
        (0..(secs / DT) as usize)
            .map(|i| {
                // the game says something new every 25 ms
                let (up, rough) = at((i as f32 * DT / 0.025).floor() * 0.025);
                s.step(DT, on(up, rough), speed, false, amount)
            })
            .collect()
    }

    /// 0.66.1 in DrDraxon's drive: his tyres pulled with 0.3 to 1.1 Nm, and grass at 100% gave 0.09.
    #[test]
    fn the_ground_felt_like_nothing_next_to_the_tyres() {
        let grass = strength(&drive(60.0, 12.0, 1.0, |_| ([0.0; 2], [0.85; 2])));
        assert!((0.18..0.40).contains(&grass), "{grass}");
        let gravel = strength(&drive(60.0, 12.0, 1.0, |_| ([0.0; 2], [1.5; 2])));
        assert!(gravel > 1.5 * grass, "{gravel} over {grass}");
        let one = strength(&drive(60.0, 12.0, 1.0, |_| ([0.0; 2], [0.0, 0.85])));
        assert!((0.5..0.9).contains(&(one / grass)), "one wheel on it: {one}");
    }

    /// ... and a road's own unevenness, all of it under a kerb's 0.35 m/s, gave exactly nothing.
    #[test]
    fn an_uneven_road_gave_nothing_because_it_is_no_kerb() {
        let road = |v: f32| drive(20.0, 20.0, 1.0, move |t| ([v * (t * 38.0).sin(), v * (t * 47.0).cos()], [0.0; 2]));
        let (little, more) = (strength(&road(0.05)), strength(&road(0.15)));
        assert!((0.02..0.12).contains(&little) && more > 2.0 * little && more < 0.35, "{little} {more}");
        assert_eq!(strength(&drive(5.0, 20.0, 1.0, |_| ([0.0; 2], [0.0; 2]))), 0.0, "a flat road is still: nothing is made up");
    }

    #[test]
    fn the_body_rolling_into_the_next_drift_is_not_the_road() {
        // a flick: one side up, the other down at 0.25 m/s, once a second
        let v = drive(6.0, 20.0, 1.0, |t| {
            let v = 0.25 * (t * std::f32::consts::TAU).sin();
            ([v, -v], [0.0; 2])
        });
        assert!(v.iter().all(|x| x.abs() < 0.10), "{}", v.iter().fold(0.0f32, |m, x| m.max(x.abs())));
    }

    #[test]
    fn it_never_pushes_to_one_side_and_never_hard() {
        let v = drive(120.0, 25.0, 1.0, |t| ([3.0 * (t * 40.0).sin(), 0.3], [1.5; 2]));
        let mean = v.iter().sum::<f32>() / v.len() as f32;
        assert!(mean.abs() < 0.05, "{mean}");
        assert!(v.iter().all(|x| x.abs() <= MOST + 1.5 * 1.25 * std::f32::consts::SQRT_2));
    }

    #[test]
    fn fast_ground_does_not_become_a_buzz() {
        // the way the force turns round, counted: a steady shake was once tried and felt like one
        for speed in [5.0, 15.0, 30.0, 45.0] {
            let v = drive(20.0, speed, 1.0, |_| ([0.0; 2], [1.0; 2]));
            let turns = v.windows(2).filter(|w| w[0] * w[1] < 0.0).count() as f32 / 20.0;
            assert!(turns < 26.0, "{turns} a second at {speed}");
            assert!(strength(&v) > 0.1, "but it is there at {speed}: {}", strength(&v));
        }
    }

    #[test]
    fn standing_still_or_switched_off_there_is_nothing() {
        assert_eq!(strength(&drive(2.0, 0.0, 1.0, |t| ([(t * 40.0).sin(), 0.0], [1.0; 2]))), 0.0);
        assert_eq!(strength(&drive(2.0, 20.0, 0.0, |t| ([(t * 40.0).sin(), 0.0], [1.0; 2]))), 0.0);
        assert_eq!(Surface::default().step(DT, None, 20.0, false, 1.0), 0.0);
        assert_eq!(tell(&Tally::default()), None);
    }

    #[test]
    fn a_landing_is_left_to_the_landing_thump() {
        let mut s = Surface::default();
        for _ in 0..30 {
            assert_eq!(s.step(DT, on([3.0, 1.0], [0.0; 2]), 20.0, true, 1.0), 0.0);
        }
    }

    #[test]
    fn the_two_sides_roll_over_their_own_bumps() {
        assert!((0..50).filter(|k| (loose(*k as f32, 5.0, 1) - loose(*k as f32, 5.0, 2)).abs() > 0.01).count() > 40);
    }

    #[test]
    fn a_force_that_came_in_steps_comes_as_a_line() {
        // a corner building up, a reading every 25 ms
        let mut g = Glide::default();
        let (mut last, mut worst, mut held) = (0.0f32, 0.0f32, 0.0f32);
        let mut stood = 0.0f32;
        for i in 0..400 {
            let t = i as f32 * DT;
            let reading = (t / 0.025).floor() * 0.025 * 4.0;
            let now = g.step(DT, reading);
            if i > 40 {
                worst = worst.max(now - last);
                held = held.max((reading - stood).abs());
                assert!(now <= reading + 1e-4 && t * 4.0 - now < 4.0 * 0.065, "no overshoot, at most two readings behind: {now} at {t}");
            }
            (last, stood) = (now, reading);
        }
        assert!(held > 0.09 && worst < 0.065, "steps of {held}, now {worst}");
    }

    #[test]
    fn it_gets_there_and_stays() {
        let mut g = Glide::default();
        g.step(DT, 0.0);
        for _ in 0..3 {
            g.step(DT, 1.0);
        }
        for _ in 0..3 {
            g.step(DT, 1.0);
        }
        assert_eq!(g.step(DT, 1.0), 1.0);
    }
}
