//! What the front wheels do, for the steering: how fast each moves up on its suspension (the road, `crate::surface`), and
//! the weight moving onto the nose and off it. Plain and tested; the game side is `native::carmap`, which reads it all from
//! the game's own wheels.

use crate::ffb::smoothstep;

/// How fast one wheel moves up (m/s, down is negative), from its suspension's travel.
///
/// The mod looks every 8 ms, the game moves the wheel once a frame (25 to 40 ms). Dividing a whole frame's movement by 8 ms
/// made every kerb look four times too fast, and readings over 3 m/s were thrown away as errors: the harder the hit, the
/// surer it was lost. So the time counts from the last change.
#[derive(Clone, Copy, Debug, Default)]
pub struct Travel {
    last: Option<(f32, f32)>,
    speed: f32,
    /// When it was last read, and the readings since that gave nothing.
    seen: f32,
    missed: u8,
}

/// The shortest and longest time one change of the travel is taken to have needed, seconds.
const FRAME: (f32, f32) = (0.012, 0.045);
/// A wheel that has not moved for this long stands still.
const STILL: f32 = 0.06;
/// Faster than this the game has put the wheel somewhere, it did not move there; a real one is held to the second.
const RESET: f32 = 6.5;
/// A reading that fell into the game's own work on the wheel gives nothing: so many in a row, and for so long (seconds), the
/// speed goes on. Until 0.72.0 each one stopped the road for 30 to 50 ms (`crate::holes` has the story for the tyres).
const HOLE: (u8, f32) = (2, 0.030);
const FASTEST: f32 = 3.0;

impl Travel {
    /// `t` seconds, `depth` how far the suspension is pressed in (metres; more is further in), `None` off the ground or
    /// not read. The speed, `None` while there is nothing to compare with.
    pub fn step(&mut self, t: f32, depth: Option<f32>) -> Option<f32> {
        // 0 is what the game leaves when the wheel lost the ground or the reading was torn, not a wheel with weight on it
        let Some(depth) = depth.filter(|d| d.is_finite() && *d > 0.001) else {
            self.missed = self.missed.saturating_add(1);
            if self.last.is_some() && self.missed <= HOLE.0 && t - self.seen <= HOLE.1 {
                return Some(self.speed);
            }
            *self = Travel::default();
            return None;
        };
        (self.seen, self.missed) = (t, 0);
        let Some((was, at)) = self.last else {
            self.last = Some((depth, t));
            return None;
        };
        if (depth - was).abs() > 1e-5 {
            let v = (depth - was) / (t - at).clamp(FRAME.0, FRAME.1);
            self.speed = if v.abs() > RESET { 0.0 } else { v.clamp(-FASTEST, FASTEST) };
            self.last = Some((depth, t));
        } else if t - at > STILL {
            self.speed = 0.0;
        }
        Some(self.speed)
    }
}

/// The two front wheels now, left and right.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Fronts {
    /// How fast each moves up, m/s (`None` in the air or not read).
    pub up: [Option<f32>; 2],
    /// How much grip the wet takes from each, 0..1 (`surface::how_wet`).
    pub wet: [f32; 2],
    /// How rough the ground under each is: 0 on a road, about 1 on grass, more on gravel.
    pub rough: [f32; 2],
}

/// How sure it is that the rear is out, 0..1, from the rear tyres' slip angle (radians).
pub fn slide(rear_slip: f32) -> f32 {
    smoothstep(0.09, 0.18, rear_slip.abs())
}

/// Weight transfer: the steering force gets heavier as the nose loads up (braking) and lighter as it lifts (gas).
///
/// Measured against the car's own nose at a steady speed, so a car with its engine in front is not heavy all the time.
/// It only scales the force that is there. In a slide it may make the wheel lighter, never heavier: the tyres push against
/// turning further in, and more weight would push harder.
#[derive(Clone, Copy, Debug)]
pub struct Nose {
    /// The front tyres' share of the load at a steady speed.
    pub rest: Option<f32>,
    pub factor: f32,
}

impl Default for Nose {
    fn default() -> Self {
        Nose { rest: None, factor: 1.0 }
    }
}

/// Steady: speeding up and slowing down by less than this (m/s²).
const STEADY: f32 = 0.7;
/// In his recorded drives the share moves by about a tenth on the gas and a sixth on the brake: too little to feel as it is.
const NOSE_GAIN: f32 = 2.5;

impl Nose {
    /// `share` of the load on the front tyres (`None` when not read), `accel` the car's speeding up, m/s².
    pub fn step(&mut self, dt: f32, share: Option<f32>, accel: f32, sliding: f32, amount: f32) -> f32 {
        let mut want = 1.0;
        if let Some(s) = share.filter(|s| (0.2..=0.8).contains(s)) {
            if accel.abs() < STEADY && sliding < 0.5 {
                self.rest = Some(self.rest.map_or(s, |r| r + (s - r) * (dt / 2.0).min(1.0)));
            }
            if let Some(r) = self.rest {
                want = (1.0 + NOSE_GAIN * amount * (s / r - 1.0)).clamp(0.5, 1.6);
                if want > 1.0 {
                    want = 1.0 + (want - 1.0) * (1.0 - sliding.clamp(0.0, 1.0));
                }
            }
        }
        // the body takes about this long to dive
        self.factor += (want - self.factor) * (dt / 0.12).min(1.0);
        self.factor
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DT: f32 = 0.008;

    /// The game moves a wheel once a frame, the mod looks every 8 ms: 0.44.5 divided a frame's movement by 8 ms, so a kerb
    /// taken at 1.5 m/s read as 6.6 and was thrown away as an error.
    #[test]
    fn a_kerb_was_lost_because_a_frames_movement_was_divided_by_8_ms() {
        let mut w = Travel::default();
        let (mut t, mut depth, mut top) = (0.0f32, 0.10f32, 0.0f32);
        for i in 0..200 {
            t += DT;
            // a frame of 35 ms; for three frames the wheel goes up at 1.5 m/s
            if i % 5 == 0 && i > 0 && t > 0.4 && t < 0.52 {
                depth += 1.5 * 0.04;
            }
            if let Some(v) = w.step(t, Some(depth)) {
                top = top.max(v);
            }
        }
        assert!((1.2..1.8).contains(&top), "{top}");
        assert_eq!(w.speed, 0.0, "and it stands still after");
    }

    #[test]
    fn a_wheel_the_game_puts_somewhere_else_is_not_a_kerb() {
        let mut w = Travel::default();
        assert_eq!(w.step(0.0, Some(0.10)), None);
        assert_eq!(w.step(0.035, Some(0.40)), Some(0.0), "0.3 m in a frame");
        assert_eq!(w.step(0.07, None), None, "in the air");
        assert_eq!(w.step(0.10, Some(0.05)), None, "down again: nothing to compare with yet");
        assert_eq!(w.step(0.135, Some(0.0)), None, "a torn reading");
        assert_eq!(w.step(0.17, Some(0.05)), None, "and back: not a kick");
    }

    /// 0.71.1 bridged the holes in the tyre force, but the road still stopped at each: notchy on dirt.
    #[test]
    fn a_torn_reading_stopped_the_road_for_a_moment() {
        let mut w = Travel::default();
        let (mut t, mut depth) = (0.0f32, 0.10f32);
        for i in 0..60 {
            t += DT;
            if i % 2 == 0 {
                depth += 0.5 * 0.016;
            }
            if depth > 0.4 {
                depth = 0.10;
                w = Travel::default();
            }
            let torn = i > 10 && i % 7 == 0;
            let v = w.step(t, (!torn).then_some(depth));
            if i > 10 && torn {
                assert!(v.is_some_and(|v| (v - 0.5).abs() < 0.1), "{i}: {v:?}");
            }
        }
        // a wheel that really leaves the ground says nothing a moment later
        assert!(w.step(t + 0.008, None).is_some() && w.step(t + 0.016, None).is_some());
        assert_eq!(w.step(t + 0.024, None), None);
        assert_eq!(w.step(t + 0.032, None), None);
    }

    fn nose(share: f32, accel: f32, sliding: f32) -> f32 {
        let mut n = Nose::default();
        for _ in 0..300 {
            n.step(DT, Some(0.475), 0.0, 0.0, 1.0);
        }
        for _ in 0..100 {
            n.step(DT, Some(share), accel, sliding, 1.0);
        }
        n.factor
    }

    #[test]
    fn braking_makes_the_wheel_heavier_and_gas_lighter() {
        // the shares are his Sultan's: 0.475 steady, 0.55 on the brake, 0.43 on the gas
        assert!((1.3..1.5).contains(&nose(0.55, -5.0, 0.0)), "{}", nose(0.55, -5.0, 0.0));
        assert!((0.7..0.85).contains(&nose(0.43, 4.0, 0.0)), "{}", nose(0.43, 4.0, 0.0));
        assert!((nose(0.475, 0.0, 0.0) - 1.0).abs() < 0.01);
    }

    #[test]
    fn weight_transfer_never_pushes_harder_in_a_slide() {
        assert!(nose(0.55, -5.0, 1.0) <= 1.001, "braking in a drift");
        assert!(nose(0.43, 4.0, 1.0) < 0.85, "and on the gas it still goes lighter");
    }

    #[test]
    fn a_car_with_a_heavy_nose_is_not_heavy_all_the_time() {
        let mut n = Nose::default();
        for _ in 0..500 {
            n.step(DT, Some(0.62), 0.1, 0.0, 1.0);
        }
        assert!((n.factor - 1.0).abs() < 0.01);
        assert_eq!(Nose::default().step(DT, None, 0.0, 0.0, 1.0), 1.0, "not read: as before");
    }
}
