//! Driving a recorded route again: the partner's hands and feet, with the steering help a controller has.
//!
//! The recording says, every 2 m, where the car was, where it pointed, how fast it went and turned, and what its driver
//! did with the pedals and gears. Its angle, speed, pedals and gears are the suggestion; staying on the line and catching
//! the car come first. The front wheels are not turned the way yours were: they follow where the front axle goes, as with
//! a controller, and from there as far to one side as the car must be turned. (Up to 0.54.0 your wheel's angle was the
//! base. In the simulated cars, any share of it made the driving worse.)
//!
//! How far that is, the game's own tyre rule says (read from his data): a tyre pushes along its slip, all it has from about 6
//! degrees on. While the front wheels spin along, as in an all-wheel drive car, most of that goes forward, and it takes
//! far more steering for the same push. So the help reads how fast the tyres turn, and fits a car it has never seen.
//!
//! The numbers in [`REAR_DRIVE`] and [`ALL_WHEELS`] were searched outside of this source, on models of his Coquette, Elegy
//! and Sultan fitted to partner-data.csv, over his four recorded routes. The tests below check the decisions only: whether
//! it drifts well is for the game to say.

use crate::tandem::{turn, How, Path, P3};

/// What the partner's car does now. Angles as the game counts them: radians, growing to the left.
#[derive(Clone, Copy, Debug, Default)]
pub struct Car {
    pub at: P3,
    pub heading: f32,
    /// rad/s, positive left.
    pub yaw: f32,
    /// m/s in the car's own frame, `side` positive to its right.
    pub forward: f32,
    pub side: f32,
    /// The tyres' speed over the road, m/s, front and rear. `None`: not known.
    pub rims: Option<[f32; 2]>,
    /// The engine's revs as a share of its top ones. `None`: not known.
    pub revs: Option<f32>,
}

/// How much is left to the partner.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Freedom {
    /// Metres off its line that it does not correct.
    pub open: f32,
    /// Metres its line wanders to either side of yours; another way every lap.
    pub vary: f32,
}

impl Freedom {
    /// A lap is driven a little differently every time, but not far from where you drove: with 3 m to spare the partner met
    /// something fixed 3 m inside the line, on both laps (2026-12-27). A route from one place to another is driven close.
    pub fn of(path: &Path) -> Freedom {
        if path.looped { Freedom { open: 0.5, vary: 0.5 } } else { Freedom { open: 0.5, vary: 0.0 } }
    }
}

/// What is known of the car.
#[derive(Clone, Copy, Debug)]
pub struct Kind {
    /// The share of the drive at the front wheels, 0..1.
    pub front_drive: f32,
    /// Full steering, radians at the front wheels.
    pub lock: f32,
    /// Where the front tyres grip most, radians of slip.
    pub peak: f32,
    /// The wanted share of the recorded speed.
    pub speed: f32,
}

/// What to do with the controls.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Hands {
    /// -1..1 of full steering, positive left.
    pub left: f32,
    /// Under 0: backing up.
    pub gas: f32,
    pub brake: f32,
    pub hand: f32,
    /// The gear to hold, 1 = first; 0 = the game's automatic picks.
    pub gear: i8,
    /// The clutch pedal, 0..1 pressed.
    pub clutch: f32,
}

/// Off the recorded speed further than this a slide cannot be the recorded one.
pub const SPEEDS: std::ops::RangeInclusive<f32> = 0.85..=1.1;
/// From the middle of the car to its front axle, metres.
const TO_FRONT: f32 = 1.3;
/// A slide of the recording that the partner must have too, radians.
const SLIDES: f32 = 12.0 * D;
const D: f32 = std::f32::consts::PI / 180.0;
/// Below the first speed, m/s, the wheels are pointed to where the line goes; above the second the car is caught as it moves.
const WALKING: [f32; 2] = [4.0, 8.0];
/// Metres off its line where it begins to slow down, and where it goes at `CREEP` of the recorded speed without gas.
/// Sooner or harder costs drifts that would have come back (simulated).
const WIDE: [f32; 2] = [5.0, 9.0];
const CREEP: f32 = 0.8;
/// The most push asked of the front tyres, as a share of what they have.
const MOST: f32 = 0.98;
/// A gear is kept this long, seconds.
const SHIFT: f32 = 0.6;

/// How strongly the help answers. Angles in radians, metres, seconds.
#[derive(Clone, Copy, Debug)]
struct Help {
    /// How far ahead the recording is read, seconds.
    lead: f32,
    /// From this share of the recorded speed on the recorded angle comes in, all of it 0.35 later.
    sure: f32,
    /// The deepest angle it aims for.
    deepest: f32,
    /// Turning in for each metre off the line, and for each radian it goes another way than the line.
    place: f32,
    way: f32,
    /// Turning: the recorded, for each radian it points wrong, and no more than this for that.
    follow: f32,
    turn: f32,
    fastest: f32,
    /// Front push against what the rear tyres push, and for the turning that is missing.
    hold: f32,
    aim: f32,
    /// Gas: the share of the recorded, always in a slide, for the angle that is missing or too much, for the speed, for the
    /// turning, less for each metre outside of the line.
    gas: f32,
    base: f32,
    under: f32,
    over: f32,
    speed: f32,
    rate: f32,
    out: f32,
    /// Brake: the share of the recorded, for too much speed, off again for a missing angle.
    brake: f32,
    slow: f32,
    ease: f32,
    /// So much angle missing calls for the handbrake, and for how long at most.
    kick: f32,
    kicks: f32,
    /// Shares of the top revs: up again to your gear, and a gear down when it bogs.
    up: f32,
    down: f32,
    /// Gas for rear tyres that turn slower than so much over the car's speed.
    spin: f32,
    spins: f32,
    /// How much the brake takes off the gas; how much slower for each metre outside of the line.
    cut: f32,
    wide: f32,
    /// Inside of the line and still not sliding: how soon it points along the line instead of sideways, for each metre.
    inside: f32,
    /// Seconds the gas takes to follow.
    calm: f32,
}

/// Rear drive (searched on the Coquette).
const REAR_DRIVE: Help = Help {
    lead: 0.0336,
    sure: 0.6672,
    deepest: 33.35 * D,
    place: 0.1836,
    way: 2.352,
    follow: 0.7915,
    turn: 1.387,
    fastest: 11.86,
    hold: 2.33,
    aim: 4.652,
    gas: 1.191,
    base: 0.0979,
    under: 1.453,
    over: 1.57,
    speed: 0.2595,
    rate: 1.429,
    out: 0.0,
    brake: 0.242,
    slow: 1.227,
    ease: 0.3122,
    kick: 18.93 * D,
    kicks: 1.335,
    up: 0.5843,
    down: 0.2,
    spin: 0.3933,
    spins: 0.4915,
    cut: 0.9408,
    wide: 0.0269,
    inside: 0.1295,
    calm: 0.0,
};
/// Driven front wheels (searched on the Elegy and the Sultan). No pulls of the handbrake of its own: they stop the fronts too.
const ALL_WHEELS: Help = Help {
    lead: 0.2643,
    sure: 0.6045,
    deepest: 34.6 * D,
    place: 0.1237,
    way: 1.978,
    follow: 0.4756,
    turn: 2.004,
    fastest: 4.338,
    hold: 5.008,
    aim: 6.895,
    gas: 0.6122,
    base: 0.1189,
    under: 1.379,
    over: 0.0,
    speed: 0.4204,
    rate: 1.707,
    out: 0.3907,
    brake: 1.512,
    slow: 3.99,
    ease: 0.0603,
    kick: 14.68 * D,
    kicks: 0.0,
    up: 0.8,
    down: 0.2,
    spin: 0.0576,
    spins: 0.0,
    cut: 6.319,
    wide: 0.031,
    inside: 0.1515,
    calm: 0.0236,
};
/// From this share of the drive at the front on.
const FRONT_DRIVEN: f32 = 0.03;

/// A tyre's push across as a share of all it has: the game's rule. `along`, `across`: how the road moves under it, m/s.
fn push(along: f32, across: f32, rim: f32, peak: f32) -> f32 {
    let road = along.abs().max(1.0);
    let (x, y) = ((rim - along) / road, across / rim.abs().max(road));
    let slip = x.hypot(y) + 1e-6;
    y / slip * (std::f32::consts::FRAC_PI_2 * (slip / peak).min(1.0)).sin()
}

/// The slip angle that gives a share `push` of what a front tyre has, while it spins `spin` faster than the road (a share).
fn slip_for(push: f32, spin: f32, peak: f32) -> f32 {
    ((0.7 * peak).max(spin) * push / (1.0 - push * push).sqrt()).atan().clamp(-0.9, 0.9)
}

/// Where it is against the recording, for the log and to see that it lost the car.
#[derive(Clone, Copy, Debug, Default)]
pub struct Off {
    /// Metres to the left of the line.
    pub left: f32,
    /// Its own angle, radians.
    pub slide: f32,
    /// Radians its front wheels are away from how you held yours there, and the share of the front tyres' push it asks for.
    pub help: f32,
    pub push: f32,
    /// It holds a lower gear than you did.
    pub lower: bool,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Redrive {
    /// Metres driven, and where the wandering began.
    driven: f32,
    seed: f32,
    /// Seconds of handbrake given to start a slide that did not come.
    kicked: f32,
    /// The gas as last given, the gear it holds and for how long.
    gas: f32,
    gear: i8,
    held: f32,
    /// Seconds it slowed down because it was wide of the line.
    pub wide: f32,
    pub off: Off,
}

impl Redrive {
    /// `seed`: any number; another one makes it wander another way.
    pub fn new(seed: f32) -> Redrive {
        Redrive { seed: seed.rem_euclid(std::f32::consts::TAU), ..Redrive::default() }
    }

    /// Spun, or thrown off the line: the recording is no use from here.
    pub fn lost(&self, car: &Car) -> bool {
        let speed = car.forward.hypot(car.side);
        (self.off.slide.abs() > 100.0 * D && speed > 3.0) || self.off.left.abs() > 12.0
    }

    /// The controls for the next update, the car being `along` metres into the route. `None` without a recording there.
    pub fn step(&mut self, path: &Path, along: f32, car: &Car, dt: f32, kind: &Kind, free: Freedom) -> Option<Hands> {
        let g = if kind.front_drive > FRONT_DRIVEN { ALL_WHEELS } else { REAR_DRIVE };
        let v = car.forward.hypot(car.side);
        let slide = (-car.side).atan2(car.forward);
        let here = path.how(along)?;
        let next = path.how(along + g.lead * v)?;
        self.driven += v * dt;

        // How far left of its line it is. The line wanders, never the same way twice on a lap.
        let to = path.at(along);
        let (s, c) = here.course.sin_cos();
        let left = -(car.at[0] - to[0]) * c - (car.at[1] - to[1]) * s;
        let line = free.vary * (0.6 * (self.driven / 47.0 + self.seed).sin() + 0.4 * (self.driven / 23.0 + 2.0 * self.seed).sin());
        let place = left - line;
        let place = place - place.clamp(-free.open, free.open);

        // The recorded speed, less on the outside of its line in a bend, to get back to it.
        let share = kind.speed.clamp(*SPEEDS.start(), *SPEEDS.end()) * (1.0 + free.vary * 0.02 * (self.driven / 60.0 + 3.0 * self.seed).sin());
        let bend = if next.how.yaw.abs() > 0.2 { next.how.yaw.signum() } else { 0.0 };
        let speed = here.speed * share * (1.0 - (-g.wide * bend * place).clamp(0.0, 0.25));

        // The recorded angle belongs to the recorded speed, so it comes in with it: pulling away, or slowed down.
        let sure = ((v / speed.max(3.0) - g.sure) / 0.35).clamp(0.0, 1.0);
        let wanted_slide = next.slide.clamp(-g.deepest, g.deepest) * sure;
        // (which way a car goes at walking pace is mostly noise: there it is where it points)
        let way = turn(car.heading + slide * ((v - 1.0) / 3.0).clamp(0.0, 1.0) - here.course);
        // Inside of the line without the angle it cannot get the angle by pointing further in: it only went round there, 5 m
        // off (simulated). So there it points where it goes, until it is back.
        let outside = if wanted_slide.abs() > 3.0 * D { wanted_slide.signum() * place } else { 0.0 };
        let has = slide.clamp(wanted_slide.min(0.0), wanted_slide.max(0.0));
        let points = wanted_slide + (has - wanted_slide) * (-outside * g.inside).clamp(0.0, 1.0);
        let heading = next.course - points - (g.place * place + g.way * way).clamp(-0.6, 0.6);
        let yaw_of = |h: &How| h.yaw * (sure + (1.0 - sure) * v / speed.max(3.0));
        let yaw = g.follow * yaw_of(&next.how) + (g.turn * turn(heading - car.heading)).clamp(-g.fastest, g.fastest);

        // The steering help. The fronts must hold against what the rears push sideways, and on top of that turn the car as
        // it should turn; the wheels go so far off the way the front axle goes that they push that much.
        let peak = kind.peak.clamp(0.08, 0.16);
        let [front_rim, rear_rim] = car.rims.unwrap_or([v, v * (1.0 + 0.8 * self.gas)]);
        let rear = push(car.forward, car.side + TO_FRONT * car.yaw, rear_rim, peak);
        let wanted = (g.hold * rear + g.aim * (yaw - car.yaw)).clamp(-MOST, MOST);
        let axle = (v * slide.sin() + TO_FRONT * car.yaw).atan2((v * slide.cos()).max(1.0));
        let road = v * slide.cos().max(0.2);
        let spin = ((front_rim - road) / road.max(1.0)).abs().min(1.5);
        let front = axle + slip_for(wanted, spin, peak);
        // Pulling away, that follows any turn the car is already in: it left 20 degrees to the right of the line
        // (2026-12-27). So slowly the wheels just point where the line goes.
        let turned = if v > 3.0 { (1.0 - slide.abs() / (25.0 * D)).max(0.0) } else { 1.0 };
        let walks = ((WALKING[1] - v) / (WALKING[1] - WALKING[0])).clamp(0.0, 1.0) * turned;
        let front = front + ((2.0 * TO_FRONT * yaw).atan2(v.max(2.0)).clamp(-0.6, 0.6) - front) * walks;

        // Angle and turning only count where the recording slides. Positive: less than recorded.
        let slides = (wanted_slide.abs() / SLIDES).min(1.0);
        let under = wanted_slide.signum() * (wanted_slide - slide) * slides;
        let rate = wanted_slide.signum() * (car.yaw - yaw_of(&next.how)) * slides;
        let mut gas = g.gas * next.how.gas + g.base * slides + if under > 0.0 { g.under } else { g.over } * under + g.speed * (speed - v) + g.rate * rate
            - g.out * outside * slides
            + g.spin * ((1.0 + g.spins * slides) * v - rear_rim) / v.max(4.0);
        gas = gas.max(0.0);
        let mut brake = (g.brake * next.how.brake + g.slow * (v - speed * 1.05) - g.ease * under.max(0.0)).clamp(0.0, 1.0);
        // Wide of the line and not coming back: off the gas and slower, or it meets what stands beside the road. (At full
        // gas it was 10 m wide at 50 mph, 2026-12-27.)
        let wide = ((left - line).abs() - WIDE[0]) / (WIDE[1] - WIDE[0]);
        let wide = if way * left.signum() > -8.0 * D { wide.clamp(0.0, 1.0) } else { 0.0 };
        if wide > 0.0 {
            let slower = speed * (1.0 - (1.0 - CREEP) * wide);
            brake = brake.max((g.slow * (v - slower)).clamp(0.0, 0.6) * wide);
            gas = if v > slower { gas * (1.0 - wide) } else { gas };
            self.wide += dt;
        }
        // Locked wheels do not steer: full on the brake in a slide, his Elegy went round (simulated). So never quite.
        if let Some(rims) = car.rims {
            let rolls = rims[0].min(rims[1]) / road.max(1.0);
            brake *= ((rolls - 0.75) / 0.2).clamp(0.0, 1.0);
        }
        gas *= 1.0 - (g.cut * brake).min(1.0);
        gas = self.gas + (gas.min(1.0) - self.gas) * (dt / g.calm.max(1e-3)).min(1.0);

        // The handbrake where the recording had it, unless the angle is there already; and a pull when a slide should
        // have begun and did not.
        let pulled = next.how.hand;
        let soon = path.how(along + 0.25 * v).map_or(0.0, |d| d.slide * sure).abs() > SLIDES;
        let kick = soon && under > g.kick && slide.abs() < 14.0 * D && v > 7.0 && self.kicked < g.kicks;
        self.kicked = if kick { self.kicked + dt } else { (self.kicked - 0.3 * dt).max(0.0) };
        let hand = if kick {
            1.0
        } else if pulled > 0.3 && under > -6.0 * D && sure > 0.5 {
            pulled
        } else {
            0.0
        };
        if hand > 0.5 {
            gas = 0.0;
        }
        // Hardly moving: the brake would become reverse, and the recording knows no standing car, so it pulls away.
        let (brake, hand) = if v < 2.0 {
            gas = gas.max(0.4);
            (0.0, 0.0)
        } else {
            (brake, hand)
        };
        let gear = self.pick(&g, next.how.gear, car, (v, rear_rim, speed), gas > 0.3 && hand < 0.5 && slides > 0.3, dt);

        self.gas = gas.clamp(0.0, 1.0);
        self.off = Off { left, slide, help: front.clamp(-kind.lock, kind.lock) - next.how.front, push: wanted.abs(), lower: gear > 0 && gear < next.how.gear };
        Some(Hands { left: (front / kind.lock.max(0.3)).clamp(-1.0, 1.0), gas: self.gas, brake, hand, gear, clutch: if gear == next.how.gear && sure > 0.5 { next.how.clutch } else { 0.0 } })
    }

    /// Your gear, or a lower one while the car is too slow for it. In his Coquette's third the partner crept along at 15 mph
    /// on full gas at 1500 rpm for 15 seconds (2026-12-27): the rear tyres never came loose, so nothing slid.
    /// `pulls`: it has gas and should slide.
    fn pick(&mut self, g: &Help, yours: i8, car: &Car, (v, rear_rim, speed): (f32, f32, f32), pulls: bool, dt: f32) -> i8 {
        let Some(revs) = car.revs.filter(|_| yours > 0) else {
            // (the game's automatic until it is fast enough for yours)
            return if v < 0.6 * speed { 0 } else { yours };
        };
        self.held += dt;
        let now = match self.gear {
            0 if v < 5.0 => 1,
            0 => yours,
            held => held.min(yours),
        };
        // the revs if the tyres rolled along with the road
        let rolling = revs * v / rear_rim.abs().max(1.0);
        let to = if self.held <= SHIFT {
            now
        } else if now < yours && (rolling > g.up || (yours - now > 1 && revs > 0.9)) {
            now + 1
        } else if now > 1 && pulls && revs < g.down && rolling < 0.35 {
            now - 1
        } else {
            now
        };
        if to != self.gear {
            (self.gear, self.held) = (to, 0.0);
        }
        to
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tandem::{Recorder, Recording, Route};

    /// A made-up recording: length and radius (0 = straight, positive left) of each leg, drifted at `deg` degrees in `gear`,
    /// as fast as tyres with this much grip go round.
    fn drifted(legs: &[(f32, f32)], deg: f32, gear: i8, grip: f32) -> Route {
        const CELL: f32 = 0.25;
        let mut line = Vec::new();
        let (mut x, mut y, mut a) = (0.0f32, 0.0f32, 0.0f32);
        for &(length, radius) in legs {
            let k = if radius == 0.0 { 0.0 } else { 1.0 / radius };
            for _ in 0..(length / CELL) as usize {
                line.push((x, y, a, k));
                x += CELL * a.cos();
                y += CELL * a.sin();
                a += CELL * k;
            }
        }
        let n = line.len();
        // speed: what the bend allows, slowing down before it, picking up after it
        let mut v: Vec<f32> = line.iter().map(|p| (0.95 * (grip * 9.81 / p.3.abs().max(0.01)).sqrt()).min(24.0)).collect();
        v[0] = 2.2;
        for i in 1..n {
            v[i] = v[i].min((v[i - 1].powi(2) + 2.0 * 3.5 * CELL).sqrt());
        }
        for i in (0..n - 1).rev() {
            v[i] = v[i].min((v[i + 1].powi(2) + 2.0 * 4.0 * CELL).sqrt());
        }
        // the slide comes and goes over some 16 m, a little ahead of the bend
        let mut slide: Vec<f32> = (0..n).map(|i| line[(i + 16).min(n - 1)].3).map(|k| if k == 0.0 { 0.0 } else { -k.signum() * deg * D }).collect();
        for _ in 0..3 {
            let sum: Vec<f32> = std::iter::once(0.0).chain(slide.iter().scan(0.0, |s, x| { *s += x; Some(*s) })).collect();
            slide = (0..n).map(|i| { let (a, b) = (i.saturating_sub(16), (i + 17).min(n)); (sum[b] - sum[a]) / (b - a) as f32 }).collect();
        }
        let mut rec = Recorder::default();
        for i in 0..n - 1 {
            let (x, y, a, k) = line[i];
            let yaw = v[i] * (k - (slide[i + 1] - slide[i]) / CELL);
            let gas = if slide[i].abs() > 10.0 * D { 0.7 } else { 0.5 };
            rec.driven(Some(How { heading: turn(a - slide[i] - std::f32::consts::FRAC_PI_2), yaw, front: slide[i], gas, gear, ..How::default() }));
            if let Recording::Done(route) = rec.add(CELL / v[i], [x, y, 0.0], v[i], -slide[i].to_degrees()) {
                return route;
            }
        }
        let Recording::Done(route) = rec.finish() else { panic!() };
        route
    }
    const COURSE: [(f32, f32); 11] = [
        (60.0, 0.0),
        (61.0, 35.0),
        (15.0, 0.0),
        (62.8, -30.0),
        (15.0, 0.0),
        (86.4, 45.0),
        (20.0, 0.0),
        (42.2, -22.0),
        (20.0, 0.0),
        (94.2, 60.0),
        (60.0, 0.0),
    ];
    fn course(deg: f32, gear: i8) -> Path {
        Path::new(&drifted(&COURSE, deg, gear, 1.0)).unwrap()
    }

    /// A lap that comes round sideways.
    fn lap(deg: f32) -> Path {
        let bend = std::f32::consts::PI * 28.0;
        let legs = [(bend * 0.6, 28.0), (60.0, 0.0), (bend, 28.0), (60.0, 0.0), (bend * 0.4, 28.0)];
        Path::new(&drifted(&[&legs[..], &legs[..]].concat(), deg, 2, 1.0)).unwrap()
    }

    const TIGHT: Freedom = Freedom { open: 0.5, vary: 0.0 };
    /// The car as recorded at `along`, but so far to the left, pointing so much further left, radians.
    fn there(path: &Path, along: f32, left: f32, inward: f32) -> Car {
        let (to, p) = (path.how(along).unwrap(), path.at(along));
        let (s, c) = to.course.sin_cos();
        Car { at: [p[0] - left * c, p[1] - left * s, 0.0], heading: to.how.heading + inward, yaw: to.how.yaw, forward: to.speed * to.slide.cos(), side: -to.speed * to.slide.sin(), ..Car::default() }
    }
    const KINDS: [Kind; 2] = [Kind { front_drive: 0.24, lock: 67.0 * D, peak: 6.5 * D, speed: 1.0 }, Kind { front_drive: 0.0, lock: 67.0 * D, peak: 6.5 * D, speed: 1.0 }];

    /// In his Elegy the front wheels spin along with the rear ones, and the correction stopped at 8 degrees: far too little
    /// to turn it (0.51.0 and 0.54.0, 2026-12-27).
    #[test]
    fn spinning_front_wheels_are_steered_much_further() {
        let (rolling, spinning) = (slip_for(0.9, 0.0, 6.0 * D), slip_for(0.9, 0.3, 6.0 * D));
        assert!(rolling < 10.0 * D && spinning > 25.0 * D, "{:.0}, {:.0} deg", rolling / D, spinning / D);
        assert_eq!(slip_for(-0.9, 0.3, 6.0 * D), -spinning);
        // what the tyre then pushes across is what was asked for
        let (s, c) = spinning.sin_cos();
        assert!((push(10.0 * c, 10.0 * s, 10.0 * c * 1.3, 6.0 * D) - 0.9).abs() < 0.12);
    }

    /// The recorded steering is not copied: he hardly countersteers in deep slides, and a partner that did the same spun
    /// (2026-12-27).
    #[test]
    fn it_steers_by_the_car_not_by_how_you_held_the_wheel() {
        let path = course(45.0, 2);
        let mut other = path.clone();
        other.edit(|_, h| h.front = -h.front);
        for kind in KINDS {
            let left = |p: &Path| Redrive::new(0.0).step(p, 90.0, &there(p, 90.0, 0.0, 0.1), 0.025, &kind, TIGHT).unwrap().left;
            assert_eq!(left(&path), left(&other));
        }
    }

    /// "they cant really control the car they keep spinning" (2026-12-27): going round too far and too fast, the wheels go
    /// over to where the car slides, on both sides and with driven front wheels or not.
    #[test]
    fn it_countersteers_when_the_car_comes_round_too_far() {
        for deg in [30.0, 45.0] {
            let path = course(deg, 2);
            for kind in KINDS {
                for along in [90.0, 170.0] {
                    let round = -path.how(along).unwrap().slide.signum();
                    let front = |further: f32| {
                        let was = there(&path, along, 0.0, 0.0);
                        let slide = path.how(along).unwrap().slide - round * further;
                        let v = was.forward.hypot(was.side);
                        let car = Car { heading: was.heading + round * further, yaw: was.yaw + round * further * 3.0, forward: v * slide.cos(), side: -v * slide.sin(), rims: Some([v; 2]), ..was };
                        Redrive::new(0.0).step(&path, along, &car, 0.025, &kind, TIGHT).unwrap().left * -round
                    };
                    assert!(front(25.0 * D) > 0.3 && front(25.0 * D) > front(0.0), "{deg} deg, {along} m, front {}: {:.2}, as recorded {:.2}", kind.front_drive, front(25.0 * D), front(0.0));
                }
            }
        }
    }

    /// Without the angle, all-wheel cars pointed further and further in for it, and gripped round 5 to 9 m inside of the
    /// line (2026-12-27).
    #[test]
    fn inside_of_the_line_without_the_angle_it_steers_back_out() {
        let path = course(45.0, 2);
        for kind in KINDS {
            for along in [90.0, 170.0] {
                let to = path.how(along).unwrap();
                let inward = -to.slide.signum();
                let front = |inside: f32| {
                    let was = there(&path, along, inside * inward, 0.0);
                    let car = Car { heading: was.heading + to.slide, yaw: to.speed / 35.0 * inward, forward: to.speed, side: 0.0, rims: Some([to.speed; 2]), ..was };
                    Redrive::new(0.0).step(&path, along, &car, 0.025, &kind, TIGHT).unwrap().left * inward
                };
                assert!(front(0.0) > 0.0, "on the line it turns in for the slide: {}", front(0.0));
                assert!(front(6.0) < 0.0, "6 m inside of it, it turns out: {}", front(6.0));
            }
        }
    }

    /// In game 2026-12-27 (0.53.0) the partner's Coquette crept through his drifts at 1500 rpm in his third gear.
    #[test]
    fn it_takes_a_lower_gear_where_yours_bogs() {
        let path = course(45.0, 3);
        for kind in KINDS {
            let gear = |revs: Option<f32>| {
                let mut d = Redrive::new(0.0);
                let car = Car { revs, rims: Some([there(&path, 90.0, 0.0, 0.0).forward; 2]), ..there(&path, 90.0, 0.0, 0.0) };
                let mut h = Hands::default();
                for _ in 0..40 {
                    h = d.step(&path, 90.0, &car, 0.025, &kind, TIGHT).unwrap();
                }
                (h.gear, d.off.lower)
            };
            assert_eq!(gear(Some(0.15)), (2, true));
            assert_eq!(gear(Some(0.6)), (3, false));
            assert_eq!(gear(None), (3, false), "the revs are not known");
        }
    }

    /// ... and goes up again to yours, one at a time.
    #[test]
    fn from_standing_it_goes_up_to_your_gear_and_no_further() {
        let path = course(45.0, 3);
        let mut d = Redrive::new(0.0);
        let mut gears = Vec::new();
        for i in 0..200 {
            let v = 0.3 + i as f32 * 0.08;
            let car = Car { forward: v, side: 0.0, rims: Some([v; 2]), revs: Some(if d.gear > 2 { 0.5 } else { 0.85 }), ..there(&path, 20.0, 0.0, 0.0) };
            let h = d.step(&path, 20.0, &car, 0.025, &KINDS[1], TIGHT).unwrap();
            if gears.last() != Some(&h.gear) {
                gears.push(h.gear);
            }
        }
        assert_eq!(gears, [1, 2, 3]);
    }

    /// Full on the brake in a slide the wheels locked, and the car went round without steering (2026-12-27).
    #[test]
    fn it_never_locks_the_wheels_in_a_slide() {
        let path = course(45.0, 2);
        for kind in KINDS {
            let at = |share: f32| {
                let mut car = there(&path, 90.0, 0.0, 0.0);
                (car.forward, car.side) = (car.forward * 1.5, car.side * 1.5);
                car.rims = Some([car.forward * share; 2]);
                Redrive::new(0.0).step(&path, 90.0, &car, 0.025, &kind, TIGHT).unwrap().brake
            };
            assert!(at(1.0) > 0.3 && at(0.7) == 0.0, "{} {}", at(1.0), at(0.7));
        }
    }

    /// In game 2026-12-27 (0.44.4): "too close to something they can get stuck on", 3 m inside his line. That far was
    /// allowed: nothing steered it back before.
    #[test]
    fn a_lap_leaves_no_room_for_what_stands_three_metres_beside_the_line() {
        let path = lap(30.0);
        let free = Freedom::of(&path);
        assert!(free.open + free.vary <= 1.0 && free.vary > 0.0, "still another way every lap: {free:?}");
        // (on a straight, where the front tyres have push to spare)
        let along = (0..).map(|i| i as f32).find(|&s| [0.0, 4.0, 8.0].iter().all(|k| path.how(s + k).is_some_and(|d| d.slide.abs() < 2.0 * D && d.how.yaw.abs() < 0.05))).unwrap();
        for kind in KINDS {
            for seed in [0.0, 1.0, 2.5, 4.5] {
                let left_at = |left: f32| Redrive::new(seed).step(&path, along, &there(&path, along, left, 0.0), 0.025, &kind, free).unwrap().left;
                for side in [1.0, -1.0] {
                    let steers_back = (left_at(0.0) - left_at(2.0 * side)) * side;
                    assert!(steers_back > 0.01, "{along} m, 2 m off, to side {side}: {steers_back}");
                }
            }
        }
    }

    #[test]
    fn a_lap_is_driven_another_way_every_time_and_an_open_route_the_same() {
        let left = |path: &Path, seed: f32| {
            let mut d = Redrive::new(seed);
            let sum: f32 = (20..60).map(|s| d.step(path, s as f32, &there(path, s as f32, 0.8, 0.0), 0.1, &KINDS[0], Freedom::of(path)).unwrap().left).sum();
            sum
        };
        let (open, round) = (course(30.0, 2), lap(30.0));
        assert_eq!(left(&open, 1.0), left(&open, 2.5));
        assert_ne!(left(&round, 1.0), left(&round, 2.5));
    }

    /// In game 2026-12-27 it left the start 20 degrees to the right of a line that goes left: these are its first numbers in
    /// partner-data.csv, and it was steered on to the right, by 0.36 of full lock.
    #[test]
    fn pulling_away_it_steers_for_the_line_not_on_into_the_turn_it_is_in() {
        let path = course(30.0, 2);
        let to = path.how(2.0).unwrap();
        for kind in KINDS {
            for way in [1.0, -1.0] {
                let car = Car { at: path.at(2.0), heading: to.how.heading - 20.0 * D * way, yaw: -35.0 * D * way, forward: 2.57, side: 0.83 * way, ..Car::default() };
                let left = Redrive::new(0.0).step(&path, 2.0, &car, 0.025, &kind, TIGHT).unwrap().left;
                assert!(left * way > 0.1, "{left}");
            }
        }
    }

    /// "smack into things" (2026-12-27): 5 to 10 m wide of its line it still had 0.8 gas at 49 mph.
    #[test]
    fn wide_of_the_line_it_slows_down() {
        let path = course(30.0, 2);
        for kind in KINDS {
            let at = |left: f32, inward: f32| {
                let mut d = Redrive::new(0.0);
                let mut h = Hands::default();
                for _ in 0..40 {
                    h = d.step(&path, 90.0, &there(&path, 90.0, left, inward), 0.025, &kind, Freedom { open: 2.0, vary: 0.0 }).unwrap();
                }
                (h, d.wide)
            };
            let (near, w) = at(2.6, 0.0);
            assert!(near.gas > 0.3 && near.brake == 0.0 && w == 0.0, "his whole lap was within 2.6 m: {near:?}");
            for left in [9.5, -9.5] {
                let (far, w) = at(left, 0.0);
                assert!(far.gas < 0.05 && far.brake > 0.05 && w > 0.0, "{left}: {far:?}");
            }
            // on its way back it may go on
            assert_eq!((at(9.5, -20.0 * D).1, at(-9.5, 20.0 * D).1), (0.0, 0.0));
        }
    }

    #[test]
    fn it_never_brakes_a_standing_car_into_reverse_and_always_pulls_away() {
        let path = course(30.0, 2);
        for kind in KINDS {
            for along in [0.0, 100.0, 200.0, 300.0] {
                let car = Car { forward: 0.2, side: 0.0, yaw: 0.0, ..there(&path, along, 0.0, 0.0) };
                let h = Redrive::new(0.0).step(&path, along, &car, 0.04, &kind, TIGHT).unwrap();
                assert!(h.gas >= 0.4 && h.brake == 0.0 && h.hand == 0.0, "{h:?}");
            }
        }
    }
}
