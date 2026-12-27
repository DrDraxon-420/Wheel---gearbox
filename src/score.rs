//! The drift score: angle times speed while the rear tyres slide, with the angle measured against what a car with that
//! much front drive can hold, so rear drive and all-wheel drive earn alike. Plain and tested; `native::tandem` feeds it,
//! for the player's car and for the partner's.

pub const MPH: f32 = 2.236_936;

/// Below this the car is not drifting, just moving (m/s).
pub const MIN_SPEED: f32 = 7.0;
/// Speed counts up to this (m/s): 45 mph.
pub const FULL_SPEED: f32 = 45.0 / MPH;
/// The angles that count, degrees between where the car points and where it goes.
pub const MIN_ANGLE: f32 = 10.0;
pub const MAX_ANGLE: f32 = 75.0;
/// Past this the car has spun.
const SPUN: f32 = 100.0;
/// A chain lives through a gap this long (changing direction takes the angle through zero), seconds.
const GAP: f32 = 1.2;
/// A crash: this much speed (m/s) gone in one update, faster than any tyre brakes (m/s²).
const CRASH_DROP: f32 = 3.0;
const CRASH_DECEL: f32 = 30.0;
/// The full rate, points a second.
const RATE: f32 = 100.0;

/// The angle that earns full points, degrees, by the share of the drive that goes to the front wheels (0..1): 40 with
/// rear drive, 38 at 10% (Elegy), 34 at 24% (Sultan). From his logs and a simulated car; first numbers. Past 24% nothing
/// was measured: the same slope on to 30.
pub fn target_deg(front_share: f32) -> f32 {
    const LINE: [(f32, f32); 4] = [(0.0, 40.0), (0.10, 38.0), (0.24, 34.0), (0.38, 30.0)];
    if !front_share.is_finite() {
        return LINE[0].1;
    }
    let s = front_share.clamp(LINE[0].0, LINE[3].0);
    for w in LINE.windows(2) {
        let ((a, x), (b, y)) = (w[0], w[1]);
        if s <= b {
            return x + (y - x) * (s - a) / (b - a);
        }
    }
    LINE[3].1
}

/// The share of the drive that goes to the front wheels, 0..1, from what the wheels get now and the number in the car's
/// handling, which is twice what the wheels get on a dry road (Sultan 0.48 and 24%, Elegy 0.20 and 10%). The wheels say
/// whether the fronts are driven at all; the handling keeps rain, where the game sends less to the front, out of it.
/// Neither known counts as rear drive.
pub fn front_drive(wheels: Option<f32>, handling: Option<f32>) -> f32 {
    let number = handling.filter(|h| (0.0..=1.0).contains(h)).map_or(0.0, |h| h / 2.0);
    match wheels {
        Some(w) if w < 0.005 => 0.0,
        Some(w) => w.max(number),
        None => number,
    }
}

/// The angle between where the car points and where it goes, degrees, 0 to 180, signed by the way it slides (positive:
/// to its right).
pub fn slide_deg(forward: f32, side: f32) -> f32 {
    side.atan2(forward).to_degrees()
}

/// What the car does now.
#[derive(Clone, Copy, Debug, Default)]
pub struct Now {
    /// Game seconds since the last call (slow motion counts slow).
    pub dt: f32,
    pub forward: f32,
    pub side: f32,
    /// The rear tyres slide sideways over the ground.
    pub rear_slides: bool,
}

/// One drift, or several joined without a break.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Chain {
    pub points: f32,
    /// The same with one target for every car, to see what the balance does.
    pub plain: f32,
    pub seconds: f32,
    pub best_deg: f32,
    deg_sum: f32,
    speed_sum: f32,
}

impl Chain {
    pub fn mean_deg(&self) -> f32 {
        self.deg_sum / self.seconds.max(1e-3)
    }
    pub fn mean_mph(&self) -> f32 {
        self.speed_sum / self.seconds.max(1e-3) * MPH
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Why {
    Spin,
    Crash,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Event {
    /// The slide ended and the car drove on: the points count.
    Banked(Chain),
    /// A spin or a crash: they do not.
    Lost(Chain, Why),
}

/// Keeps one car's score.
#[derive(Clone, Copy, Debug, Default)]
pub struct Keeper {
    chain: Option<Chain>,
    gap: f32,
    speed: Option<f32>,
    /// Banked since the start, and the best chain.
    pub total: f32,
    pub plain_total: f32,
    pub best: f32,
}

impl Keeper {
    pub const NEW: Keeper = Keeper { chain: None, gap: 0.0, speed: None, total: 0.0, plain_total: 0.0, best: 0.0 };

    /// The chain that is running.
    pub fn live(&self) -> Option<Chain> {
        self.chain
    }

    /// A new run: nothing carries over but the best.
    pub fn restart(&mut self) {
        *self = Keeper { best: self.best, ..Keeper::NEW };
    }

    /// Another car, or none: what runs is banked, and the next speed is not compared with the last.
    pub fn leave(&mut self) -> Option<Event> {
        self.speed = None;
        self.gap = 0.0;
        self.finish()
    }

    pub fn step(&mut self, now: Now, front_share: f32) -> Option<Event> {
        if !(now.dt > 0.0 && now.dt.is_finite() && now.forward.is_finite() && now.side.is_finite()) {
            return None;
        }
        let speed = now.forward.hypot(now.side);
        let was = self.speed.replace(speed);
        // A pause or a hitch: nothing is known about the time in between.
        if now.dt > 0.25 {
            return self.quiet(GAP);
        }
        if let (Some(was), Some(c)) = (was, self.chain) {
            let drop = was - speed;
            if drop >= CRASH_DROP && drop / now.dt >= CRASH_DECEL {
                self.chain = None;
                return Some(Event::Lost(c, Why::Crash));
            }
        }
        let deg = slide_deg(now.forward, now.side).abs();
        if deg > SPUN && speed > 2.0 {
            if let Some(c) = self.chain.take() {
                return Some(Event::Lost(c, Why::Spin));
            }
        }
        if !(now.rear_slides && speed >= MIN_SPEED && (MIN_ANGLE..=MAX_ANGLE).contains(&deg)) {
            return self.quiet(now.dt);
        }
        self.gap = 0.0;
        let c = self.chain.get_or_insert_with(Chain::default);
        let by_speed = (speed / FULL_SPEED).min(1.0) * RATE * now.dt;
        c.points += (deg / target_deg(front_share)).min(1.0) * by_speed;
        c.plain += (deg / target_deg(0.0)).min(1.0) * by_speed;
        c.seconds += now.dt;
        c.best_deg = c.best_deg.max(deg);
        c.deg_sum += deg * now.dt;
        c.speed_sum += speed * now.dt;
        None
    }

    /// Not drifting for `dt`: the chain is banked once the gap is long enough.
    fn quiet(&mut self, dt: f32) -> Option<Event> {
        self.chain?;
        self.gap += dt;
        if self.gap < GAP {
            return None;
        }
        self.gap = 0.0;
        self.finish()
    }

    /// Banks what is running now (the car was left, the run is over).
    pub fn finish(&mut self) -> Option<Event> {
        let c = self.chain.take()?;
        self.total += c.points;
        self.plain_total += c.plain;
        self.best = self.best.max(c.points);
        Some(Event::Banked(c))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DT: f32 = 0.04;

    /// `seconds` at an angle (degrees) and a speed (mph).
    fn drive(k: &mut Keeper, seconds: f32, deg: f32, mph: f32, share: f32) -> Vec<Event> {
        let v = mph / MPH;
        let now = Now { dt: DT, forward: v * deg.to_radians().cos(), side: v * deg.to_radians().sin(), rear_slides: deg.abs() > 5.0 };
        (0..(seconds / DT).round() as usize).filter_map(|_| k.step(now, share)).collect()
    }
    fn points(deg: f32, mph: f32, share: f32) -> f32 {
        let mut k = Keeper::default();
        drive(&mut k, 5.0, deg, mph, share);
        drive(&mut k, 2.0, 0.0, mph, share);
        k.total
    }

    #[test]
    fn the_target_angle_follows_the_front_drive_share() {
        for (share, deg) in [(0.0, 40.0), (0.10, 38.0), (0.24, 34.0), (0.17, 36.0), (0.38, 30.0), (1.0, 30.0), (-0.1, 40.0), (f32::NAN, 40.0)] {
            assert!((target_deg(share) - deg).abs() < 0.01, "{share}: {}", target_deg(share));
        }
    }

    #[test]
    fn rain_does_not_change_a_cars_target() {
        // a Sultan's wheels: 24% to the front on a dry road, 10% in the rain
        for wheels in [0.24, 0.10] {
            assert!((front_drive(Some(wheels), Some(0.48)) - 0.24).abs() < 1e-6);
        }
        assert_eq!(front_drive(Some(0.0), Some(0.0)), 0.0);
        assert_eq!(front_drive(Some(0.0), Some(0.5)), 0.0, "a number the wheels do not follow");
        assert_eq!((front_drive(Some(1.0), Some(1.0)), front_drive(Some(0.1), None), front_drive(None, Some(0.48)), front_drive(None, None)), (1.0, 0.1, 0.24, 0.0));
    }

    #[test]
    fn each_layout_earns_the_same_at_its_own_angle() {
        let (rear, elegy, sultan) = (points(40.0, 40.0, 0.0), points(38.0, 40.0, 0.10), points(34.0, 40.0, 0.24));
        assert!((rear - elegy).abs() < 1.0 && (rear - sultan).abs() < 1.0, "{rear} {elegy} {sultan}");
        assert!(rear > 400.0);
        // more angle than the target is not worth more, so throwing the car away does not pay
        assert!((points(60.0, 40.0, 0.0) - rear).abs() < 1.0);
    }

    #[test]
    fn more_angle_and_more_speed_earn_more_up_to_their_limits() {
        assert!(points(30.0, 40.0, 0.0) > points(20.0, 40.0, 0.0));
        assert!(points(30.0, 40.0, 0.0) > points(30.0, 25.0, 0.0));
        assert!((points(30.0, 45.0, 0.0) - points(30.0, 80.0, 0.0)).abs() < 1.0);
    }

    #[test]
    fn cornering_on_grip_a_burnout_and_a_parking_lot_turn_earn_nothing() {
        let mut k = Keeper::default();
        let v = 15.0;
        for _ in 0..200 {
            // 12 degrees of body angle, but the rear tyres roll
            assert_eq!(k.step(Now { dt: DT, forward: v, side: 3.2, rear_slides: false }, 0.0), None);
        }
        assert!(k.live().is_none());
        drive(&mut k, 4.0, 30.0, 8.0, 0.0);
        assert!(k.live().is_none(), "8 mph");
        drive(&mut k, 4.0, 6.0, 40.0, 0.0);
        assert!(k.live().is_none(), "6 degrees");
    }

    #[test]
    fn changing_direction_keeps_the_chain() {
        let mut k = Keeper::default();
        drive(&mut k, 2.0, 35.0, 38.0, 0.0);
        assert!(drive(&mut k, 0.8, 2.0, 38.0, 0.0).is_empty());
        drive(&mut k, 2.0, -35.0, 38.0, 0.0);
        let c = k.live().expect("still one chain");
        assert!((c.seconds - 4.0).abs() < 0.1 && (c.mean_deg() - 35.0).abs() < 0.5 && (c.mean_mph() - 38.0).abs() < 0.5);
        let end = drive(&mut k, 2.0, 0.0, 38.0, 0.0);
        assert!(matches!(end[..], [Event::Banked(_)]), "{end:?}");
        assert!(k.total > 0.0 && k.best == k.total && k.live().is_none());
    }

    #[test]
    fn a_spin_or_a_crash_loses_the_chain() {
        let mut k = Keeper::default();
        drive(&mut k, 2.0, 35.0, 38.0, 0.0);
        assert!(matches!(drive(&mut k, 0.2, 130.0, 36.0, 0.0)[..], [Event::Lost(_, Why::Spin)]));
        assert_eq!(k.total, 0.0);
        drive(&mut k, 2.0, 35.0, 38.0, 0.0);
        // 38 to 22 mph within one update: a wall
        assert!(matches!(drive(&mut k, 0.04, 35.0, 22.0, 0.0)[..], [Event::Lost(_, Why::Crash)]));
        assert_eq!(k.total, 0.0);
    }

    #[test]
    fn scrubbing_speed_off_in_a_drift_is_not_a_crash() {
        // a hard 1.2 g of tyres, sideways, at 25 and at 10 updates a second
        for dt in [0.04, 0.1] {
            let mut k = Keeper::default();
            let mut v = 25.0;
            while v > 8.0 {
                let (s, c) = 50f32.to_radians().sin_cos();
                assert_eq!(k.step(Now { dt, forward: v * c, side: v * s, rear_slides: true }, 0.0), None);
                v -= 12.0 * dt;
            }
            assert!(k.live().is_some());
        }
    }

    #[test]
    fn a_pause_does_not_pay_and_is_not_a_crash() {
        let mut k = Keeper::default();
        drive(&mut k, 2.0, 35.0, 38.0, 0.0);
        let before = k.live().unwrap().points;
        let e = k.step(Now { dt: 60.0, forward: 1.0, side: 0.0, rear_slides: false }, 0.0);
        assert!(matches!(e, Some(Event::Banked(c)) if c.points == before), "{e:?}");
    }

    #[test]
    fn getting_in_another_car_is_not_a_crash_and_keeps_the_points() {
        let mut k = Keeper::default();
        drive(&mut k, 2.0, 35.0, 60.0, 0.0);
        assert!(matches!(k.leave(), Some(Event::Banked(_))));
        let had = k.total;
        assert!(had > 0.0);
        assert!(drive(&mut k, 1.0, 35.0, 20.0, 0.0).is_empty());
        assert_eq!(k.total, had);
        k.restart();
        assert_eq!((k.total, k.best), (0.0, had));
    }

    #[test]
    fn slow_motion_pays_by_game_time() {
        let (mut a, mut b) = (Keeper::default(), Keeper::default());
        let at = |dt| Now { dt, forward: 14.0, side: 8.0, rear_slides: true };
        for _ in 0..50 {
            a.step(at(DT), 0.0);
        }
        // the same drift at 40%: more updates, each worth less
        for _ in 0..125 {
            b.step(at(DT * 0.4), 0.0);
        }
        assert!((a.live().unwrap().points - b.live().unwrap().points).abs() < 0.5);
    }
}
