//! What the road does to the front wheels, felt in the steering: kerbs and bumps from how fast each front wheel moves up,
//! water from what each front tyre stands in, and the weight moving onto the nose and off it. Plain and tested; the game
//! side is `native::carmap`, which reads it all from the game's own wheels.
//!
//! Three separate things on purpose. A kerb is a quick knock to one side. Weight transfer has no side: it makes the
//! steering force that is there heavier or lighter. Water drags at the tyre that is in it.
//!
//! The thresholds for kerbs come from wheel-bridge's recorded drives (maruyamajin, GPL-3.0-or-later): in ordinary driving
//! the two fronts differ by up to 0.3 m/s, kerbs reach 1.5 to 2. Where the tyre says it is in a puddle was found by kipavy
//! (gta6-wheel, GPL-3.0). The code is our own. Forces are in Nm, so they are the same on any wheelbase.

use crate::ffb::smoothstep;

/// What a front tyre stands in.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Water {
    #[default]
    Dry,
    /// A rain puddle: the game names it, but does not say how deep it is.
    Puddle,
    /// The sea, a lake, a river: metres deep at the tyre.
    Deep(f32),
}

/// The game's name for a rain puddle under a tyre ("Puddle", hashed its way).
pub const PUDDLE: u32 = 0x600D_74FE;
/// Shallower than this is a wet beach, not water (metres), and from here on the drag is full.
const DEEP_FROM: f32 = 0.05;
const DEEP_FULL: f32 = 0.30;

impl Water {
    /// From what the game keeps at the wheel: the name of what it stands in, the water's depth, and whether it touches
    /// the ground (a wheel in the air keeps the last name).
    pub fn read(name: u32, depth: f32, on_ground: bool) -> Water {
        if (DEEP_FROM..100.0).contains(&depth) {
            Water::Deep(depth)
        } else if name == PUDDLE && on_ground {
            Water::Puddle
        } else {
            Water::Dry
        }
    }

    pub fn wet(self) -> bool {
        self != Water::Dry
    }

    /// One number, for passing between threads: 0 dry, -1 a puddle, else the depth.
    pub fn pack(self) -> f32 {
        match self {
            Water::Dry => 0.0,
            Water::Puddle => -1.0,
            Water::Deep(m) => m,
        }
    }

    pub fn unpack(v: f32) -> Water {
        if v == -1.0 {
            Water::Puddle
        } else if v > 0.0 {
            Water::Deep(v)
        } else {
            Water::Dry
        }
    }

    /// How hard it drags at the tyre, 0..1.
    fn drag(self) -> f32 {
        match self {
            Water::Dry => 0.0,
            Water::Puddle => 0.5,
            Water::Deep(m) => 0.5 + 0.5 * smoothstep(DEEP_FROM, DEEP_FULL, m),
        }
    }
}

/// How fast one wheel moves up (m/s, down is negative), from its suspension's travel.
///
/// The mod looks every 8 ms, the game moves the wheel once a frame (25 to 40 ms). Dividing a whole frame's movement by 8 ms
/// made every kerb look four times too fast, and readings over 3 m/s were thrown away as errors: the harder the hit, the
/// surer it was lost. So the time counts from the last change.
#[derive(Clone, Copy, Debug, Default)]
pub struct Travel {
    last: Option<(f32, f32)>,
    speed: f32,
}

/// The shortest and longest time one change of the travel is taken to have needed, seconds.
const FRAME: (f32, f32) = (0.012, 0.045);
/// A wheel that has not moved for this long stands still.
const STILL: f32 = 0.06;
/// Faster than this the game has put the wheel somewhere, it did not move there; a real one is held to the second.
const RESET: f32 = 6.5;
const FASTEST: f32 = 3.0;

impl Travel {
    /// `t` seconds, `depth` how far the suspension is pressed in (metres; more is further in), `None` off the ground or
    /// not read. The speed, `None` while there is nothing to compare with.
    pub fn step(&mut self, t: f32, depth: Option<f32>) -> Option<f32> {
        // 0 is what the game leaves when the wheel lost the ground or the reading was torn, not a wheel with weight on it
        let Some(depth) = depth.filter(|d| d.is_finite() && *d > 0.001) else {
            *self = Travel::default();
            return None;
        };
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
    pub water: [Water; 2],
    /// How rough the ground under each is: 0 on a road, about 1 on grass, more on gravel.
    pub rough: [f32; 2],
}

/// The settings, 1 = 100%.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Amounts {
    pub kerbs: f32,
    pub water: f32,
}

/// What came of it, for the log.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Tally {
    pub left: u32,
    pub right: u32,
    pub both: u32,
    /// Hits left to the landing thump.
    pub landing: u32,
    /// The fastest a wheel moved up beyond the body's own movement (m/s), and the hardest knock (Nm).
    pub fastest: f32,
    pub hardest: f32,
    /// Times a front tyre went into a puddle and into deeper water, and the hardest tug (Nm).
    pub puddles: u32,
    pub deep: u32,
    pub tug: f32,
}

/// The body rolling and diving is slower than this (seconds); what is quicker is the road.
const BODY: f32 = 0.25;
/// One side: how much faster than the other counts (m/s), Nm for each m/s beyond, and the most.
const SIDE: (f32, f32, f32) = (0.35, 0.6, 1.2);
/// Both sides at once.
const BOTH: (f32, f32, f32) = (0.30, 0.5, 0.8);
/// Seconds a knock holds and is gone by: long enough for a wheel that takes 40 to 60 forces a second.
const HOLD: f32 = 0.05;
const GONE: f32 = 0.13;
/// A water tug's most, Nm; what is left of it after a while in the water; how fast it gets there; and how long the tyre
/// has to be dry before the next puddle is a new one, seconds.
const TUG: f32 = 1.2;
const TUG_REST: f32 = 0.3;
const TUG_EASE: f32 = 0.5;
const NEW_PUDDLE: f32 = 0.15;
/// The water's own unevenness, Nm at full drag.
const RIPPLE: f32 = 0.3;
const RIPPLES: [(f32, f32, u64); 2] = [(1.9, 0.6, 0x71), (0.8, 0.4, 0x72)];

#[derive(Clone, Copy, Debug, Default)]
struct Knock {
    /// Nm; positive to the right. For both wheels at once there is no side: one way, then the other.
    size: f32,
    both: bool,
    t: f32,
}

impl Knock {
    fn now(&self) -> f32 {
        if self.both {
            return if self.t < HOLD { self.size } else if self.t < 2.0 * HOLD { -self.size } else { 0.0 };
        }
        self.size * (1.0 - smoothstep(HOLD, GONE, self.t))
    }
}

#[derive(Debug, Default)]
pub struct RoadFeel {
    body: [f32; 2],
    knock: Knock,
    /// The landing thump had the last step.
    landing: bool,
    /// Seconds since each tyre was last in water (`None`: not yet).
    wet_ago: [Option<f32>; 2],
    /// The share of a tug that is left, and which way it goes.
    tug_left: f32,
    tug_way: f32,
    tug: f32,
    rolled: f32,
    pub tally: Tally,
}

impl RoadFeel {
    /// The extra torque now, Nm, positive to the right. `speed` m/s, `sliding` 0..1 (the rear out: nothing steady may push
    /// then), `landing` while the landing thump speaks for a hit.
    pub fn step(&mut self, dt: f32, fronts: Option<Fronts>, speed: f32, sliding: f32, landing: bool, a: Amounts) -> f32 {
        let dt = dt.clamp(0.0005, 0.1);
        let Some(f) = fronts else {
            *self = RoadFeel { tally: self.tally, ..Default::default() };
            return 0.0;
        };
        self.kerbs(dt, f.up, speed, landing, a.kerbs) + self.water(dt, f.water, speed, sliding, a.water)
    }

    fn kerbs(&mut self, dt: f32, up: [Option<f32>; 2], speed: f32, landing: bool, amount: f32) -> f32 {
        self.knock.t += dt;
        let mut hit = [0.0f32; 2];
        for i in 0..2 {
            // a wheel in the air, or just down again, has no hit yet
            let v = up[i].unwrap_or(0.0);
            hit[i] = (v - self.body[i]).max(0.0);
            self.body[i] += (v - self.body[i]) * (dt / BODY).min(1.0);
        }
        if amount <= 0.0 {
            return 0.0;
        }
        let rolling = smoothstep(0.5, 3.0, speed.abs());
        let force = |over: f32, (from, per, most): (f32, f32, f32)| ((over - from).max(0.0) * per).min(most) * rolling * amount;
        let side = force((hit[0] - hit[1]).abs(), SIDE);
        let both = force(hit[0].min(hit[1]), BOTH);
        let new = side.max(both);
        if landing {
            // two thumps for one landing is one too many: this one is left out
            self.tally.landing += u32::from(!self.landing);
            (self.landing, self.knock) = (true, Knock::default());
            return 0.0;
        }
        self.landing = false;
        let now = self.knock.now().abs();
        if new > now + 0.04 * amount {
            // a hit that is still growing makes the knock bigger; it is a new one once the last is over, or on the other side
            let kind = |k: &Knock| if k.both { 0 } else { k.size.signum() as i32 };
            // toward the side that hit: the kerb holds that wheel back
            let way = if hit[0] > hit[1] { -1.0 } else { 1.0 };
            let next = Knock { size: if both > side { both } else { side * way }, both: both > side, t: 0.0 };
            if self.knock.t > GONE || self.knock.size == 0.0 || kind(&next) != kind(&self.knock) {
                let n = if next.both { &mut self.tally.both } else if way < 0.0 { &mut self.tally.left } else { &mut self.tally.right };
                *n += 1;
            }
            self.knock = next;
            self.tally.fastest = self.tally.fastest.max(hit[0].max(hit[1]));
            self.tally.hardest = self.tally.hardest.max(new);
        }
        self.knock.now()
    }

    fn water(&mut self, dt: f32, water: [Water; 2], speed: f32, sliding: f32, amount: f32) -> f32 {
        for i in 0..2 {
            if water[i].wet() {
                if self.wet_ago[i].is_none_or(|t| t > NEW_PUDDLE) {
                    let n = if water[i] == Water::Puddle { &mut self.tally.puddles } else { &mut self.tally.deep };
                    *n += 1;
                }
                self.wet_ago[i] = Some(0.0);
            } else if let Some(t) = self.wet_ago[i].as_mut() {
                *t += dt;
            }
        }
        let fast = smoothstep(2.0, 20.0, speed.abs());
        // the tyre in the water is held back: the wheel goes to its side. Both the same: no side.
        let pull = water[1].drag() - water[0].drag();
        if pull == 0.0 {
            if self.wet_ago.iter().all(|t| t.is_none_or(|t| t > NEW_PUDDLE)) || water.iter().all(|w| w.wet()) {
                self.tug_way = 0.0;
            }
        } else if pull.signum() != self.tug_way {
            (self.tug_way, self.tug_left) = (pull.signum(), 1.0);
        }
        // the first grab is what you feel; what stays is small, and in a slide nothing stays
        let rest = TUG_REST * (1.0 - sliding.clamp(0.0, 1.0));
        self.tug_left += (rest - self.tug_left) * (dt / TUG_EASE).min(1.0);
        let want = pull * TUG * self.tug_left * fast * amount;
        self.tug += (want - self.tug) * (dt / 0.03).min(1.0);
        self.tally.tug = self.tally.tug.max(self.tug.abs());
        // running through water is uneven, and more so the faster it goes
        self.rolled = (self.rolled + speed.abs() * dt) % 100_000.0;
        let most = water[0].drag().max(water[1].drag());
        self.tug + RIPPLE * most * crate::ffb3::ground_at(self.rolled, &RIPPLES) * fast * amount
    }

    pub fn take_tally(&mut self) -> Tally {
        std::mem::take(&mut self.tally)
    }
}

/// The tally in words, for the log.
pub fn tell(n: &Tally, kerbs: u32, water: u32) -> String {
    let mut out = Vec::new();
    if kerbs > 0 {
        out.push(format!(
            "{} knocks left, {} right, {} on both sides, the fastest wheel {:.1} m/s up, the hardest {:.2} Nm{}",
            n.left,
            n.right,
            n.both,
            n.fastest,
            n.hardest,
            if n.landing > 0 { format!(", {} left to the landing thump", n.landing) } else { String::new() }
        ));
    }
    let tug = if water > 0 { format!(", the hardest tug {:.2} Nm", n.tug) } else { " (Puddles is off)".into() };
    out.push(format!("front tyres in {} puddles and {} times in deeper water{tug}", n.puddles, n.deep));
    out.join("; ")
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
    const ON: Amounts = Amounts { kerbs: 1.0, water: 1.0 };

    fn up(l: f32, r: f32) -> Option<Fronts> {
        Some(Fronts { up: [Some(l), Some(r)], ..Default::default() })
    }
    fn wet(l: Water, r: Water) -> Option<Fronts> {
        Some(Fronts { up: [Some(0.0); 2], water: [l, r], ..Default::default() })
    }
    /// The forces over `secs` of the same input.
    fn run(f: &mut RoadFeel, x: Option<Fronts>, secs: f32, speed: f32, sliding: f32) -> Vec<f32> {
        (0..(secs / DT) as usize).map(|_| f.step(DT, x, speed, sliding, false, ON)).collect()
    }
    fn most(v: &[f32]) -> f32 {
        v.iter().fold(0.0, |m, x| if x.abs() > f32::abs(m) { *x } else { m })
    }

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

    #[test]
    fn a_kerb_knocks_toward_the_side_that_hits_it() {
        let mut f = RoadFeel::default();
        let l = run(&mut f, up(1.6, 0.0), 0.035, 12.0, 0.0);
        assert!(most(&l) < -0.6 && most(&l) >= -SIDE.2, "left hit, left knock: {}", most(&l));
        run(&mut f, up(0.0, 0.0), 1.0, 12.0, 0.0);
        let r = run(&mut f, up(0.0, 1.6), 0.035, 12.0, 0.0);
        assert!((most(&r) + most(&l)).abs() < 0.05, "the same to the right");
        assert_eq!((f.tally.left, f.tally.right, f.tally.both), (1, 1, 0));
    }

    #[test]
    fn a_knock_is_short_and_leaves_nothing() {
        let mut f = RoadFeel::default();
        run(&mut f, up(1.6, 0.0), 0.035, 12.0, 0.0);
        let after = run(&mut f, up(0.0, 0.0), 0.5, 12.0, 0.0);
        let last = after.iter().rposition(|x| x.abs() > 0.01).unwrap() as f32 * DT;
        assert!((0.05..0.16).contains(&last), "{last}");
    }

    #[test]
    fn a_harder_kerb_knocks_harder() {
        let at = |v| most(&run(&mut RoadFeel::default(), up(0.0, v), 0.035, 12.0, 0.0));
        assert!(at(0.3) == 0.0 && at(0.8) > 0.1 && at(1.6) > 2.0 * at(0.8) && at(3.0) <= SIDE.2, "{} {} {}", at(0.8), at(1.6), at(3.0));
    }

    #[test]
    fn the_body_rolling_from_side_to_side_is_not_a_kerb() {
        // a flick from one drift into the next: the body rolls 8 cm in half a second and back
        let mut f = RoadFeel::default();
        for i in 0..500 {
            let v = 0.25 * (i as f32 * DT * std::f32::consts::TAU / 1.0).sin();
            assert_eq!(f.step(DT, up(v, -v), 20.0, 1.0, false, ON), 0.0);
        }
    }

    #[test]
    fn a_speed_bump_has_no_side() {
        let mut f = RoadFeel::default();
        let mut v = run(&mut f, up(1.4, 1.4), 0.035, 8.0, 0.0);
        v.extend(run(&mut f, up(0.0, 0.0), 0.3, 8.0, 0.0));
        let (hi, lo) = v.iter().fold((0.0f32, 0.0f32), |a, x| (a.0.max(*x), a.1.min(*x)));
        assert!(hi > 0.3 && (hi + lo).abs() < 0.05, "as much one way as the other: {hi} {lo}");
        assert_eq!((f.tally.left, f.tally.right, f.tally.both), (0, 0, 1));
    }

    #[test]
    fn one_landing_does_not_hit_twice() {
        // the landing thump speaks for it; the next kerb is ours again
        let mut f = RoadFeel::default();
        for _ in 0..20 {
            assert_eq!(f.step(DT, up(2.0, 1.0), 20.0, 0.0, true, ON), 0.0);
        }
        assert_eq!((f.tally.left, f.tally.both), (0, 0));
        assert_eq!(f.tally.landing, 1);
        run(&mut f, up(0.0, 0.0), 1.0, 20.0, 0.0);
        assert!(most(&run(&mut f, up(1.6, 0.0), 0.05, 20.0, 0.0)) < -0.5);
    }

    #[test]
    fn a_puddle_tugs_to_its_side_and_lets_go() {
        let mut f = RoadFeel::default();
        run(&mut f, wet(Water::Dry, Water::Dry), 1.0, 20.0, 0.0);
        let v = run(&mut f, wet(Water::Puddle, Water::Dry), 2.0, 20.0, 0.0);
        let grab: f32 = v[8..18].iter().sum::<f32>() / 10.0;
        let later: f32 = v[190..].iter().sum::<f32>() / (v.len() - 190) as f32;
        assert!(grab < -0.3, "to the left: {grab}");
        assert!(later.abs() < 0.45 * grab.abs(), "it lets go: {later} of {grab}");
        assert_eq!((f.tally.puddles, f.tally.deep), (1, 0));
        let mut r = RoadFeel::default();
        run(&mut r, wet(Water::Dry, Water::Dry), 1.0, 20.0, 0.0);
        let v = run(&mut r, wet(Water::Dry, Water::Puddle), 0.15, 20.0, 0.0);
        assert!(most(&v) > 0.3);
    }

    #[test]
    fn a_puddle_under_both_fronts_does_not_pull() {
        let mut f = RoadFeel::default();
        run(&mut f, wet(Water::Dry, Water::Dry), 1.0, 20.0, 0.0);
        let v = run(&mut f, wet(Water::Puddle, Water::Puddle), 3.0, 20.0, 0.0);
        let mean = v.iter().sum::<f32>() / v.len() as f32;
        assert!(mean.abs() < 0.03 && most(&v).abs() <= RIPPLE * 0.5 + 0.01, "{mean} {}", most(&v));
        assert!(most(&v).abs() > 0.02, "but it is felt");
    }

    #[test]
    fn water_leaves_no_steady_push_in_a_slide() {
        // he swings the front wheels freely in a drift; a pull that stays would be in his way
        let mut f = RoadFeel::default();
        run(&mut f, wet(Water::Dry, Water::Dry), 1.0, 20.0, 1.0);
        run(&mut f, wet(Water::Deep(0.3), Water::Dry), 3.0, 20.0, 1.0);
        assert!(f.tug.abs() < 0.02, "{}", f.tug);
    }

    #[test]
    fn a_name_that_flickers_is_one_puddle() {
        let mut f = RoadFeel::default();
        run(&mut f, wet(Water::Dry, Water::Dry), 1.0, 20.0, 0.0);
        for _ in 0..10 {
            run(&mut f, wet(Water::Puddle, Water::Dry), 0.04, 20.0, 0.0);
            run(&mut f, wet(Water::Dry, Water::Dry), 0.04, 20.0, 0.0);
        }
        assert_eq!(f.tally.puddles, 1);
        assert!(f.tug_left < 0.5, "and it does not grab again each time: {}", f.tug_left);
    }

    #[test]
    fn water_is_read_as_the_game_names_it() {
        assert_eq!(crate::cars::joaat("Puddle"), PUDDLE);
        assert_eq!(Water::read(PUDDLE, 0.0, true), Water::Puddle);
        assert_eq!(Water::read(PUDDLE, 0.0, false), Water::Dry, "a wheel in the air is not in a puddle");
        assert_eq!(Water::read(0, 0.4, false), Water::Deep(0.4));
        assert_eq!(Water::read(0, f32::NAN, true), Water::Dry);
        assert_eq!(Water::read(0, 0.01, true), Water::Dry);
        for w in [Water::Dry, Water::Puddle, Water::Deep(0.7)] {
            assert_eq!(Water::unpack(w.pack()), w);
        }
        assert_eq!(Water::unpack(f32::NAN), Water::Dry);
    }

    #[test]
    fn the_log_line_counts_puddles_with_water_switched_off_too() {
        let n = Tally { left: 2, puddles: 3, ..Default::default() };
        assert_eq!(tell(&n, 0, 0), "front tyres in 3 puddles and 0 times in deeper water (Puddles is off)");
        assert!(tell(&n, 100, 100).starts_with("2 knocks left, 0 right"));
    }

    #[test]
    fn switched_off_nothing_is_added() {
        let mut f = RoadFeel::default();
        for _ in 0..100 {
            let x = Some(Fronts { up: [Some(2.0), Some(0.0)], water: [Water::Puddle, Water::Dry], ..Default::default() });
            assert_eq!(f.step(DT, x, 20.0, 0.0, false, Amounts::default()), 0.0);
        }
        assert_eq!(f.step(DT, None, 20.0, 0.0, false, ON), 0.0);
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
