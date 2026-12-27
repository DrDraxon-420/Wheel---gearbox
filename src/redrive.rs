//! Driving a recorded route again the way it was driven: the partner's hands and feet.
//!
//! The recording says, every 2 m, where the car was, where it pointed, how fast it went and turned, and what its driver
//! did with the wheel, gas, brake and handbrake. The partner drives a copy of that car, so what worked once works again,
//! nearly: the same inputs alone would drift off the line within a bend. So they are the start, and what is missing
//! against the recording (angle, turning, place, speed) is added to them.
//!
//! The gains were searched on a simulated car (a textbook car, not the game's physics), for cars with no drive at the
//! front, 10% and 24%, and are blended in between. The tests below drive that same car.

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
/// Past this angle, radians, it goes only half as far beyond as you did: there is little left there to catch the car with,
/// and a drift that lasts is worth more than the angle.
const DEEP: f32 = 45.0 * D;
/// Your gear from this share of the recorded speed on, until it is down to that one: slower, it would only bog.
const IN_GEAR: [f32; 2] = [0.6, 0.35];
/// Below the first speed, m/s, the wheels are pointed to where the line goes; above the second the car is caught as it moves.
const WALKING: [f32; 2] = [4.0, 8.0];
/// Metres off its line where it begins to slow down, and where it goes at `CREEP` of the recorded speed without gas.
/// Sooner or harder costs drifts that would have come back (simulated).
const WIDE: [f32; 2] = [5.0, 9.0];
const CREEP: f32 = 0.8;
/// Correcting further than this past the way the front tyres roll finds no more grip; in shares of the grip's peak.
const CORRECT: f32 = 1.3;

#[derive(Clone, Copy, Debug)]
struct Gains {
    /// Steering for the turning that is missing; turning for the angle that is missing.
    aim: f32,
    turn: f32,
    /// Angle for the place that is missing, and for going another way than the recording.
    place: f32,
    way: f32,
    /// Gas for the angle that is missing, for the angle that is too much, for the speed, for the turning.
    angle: f32,
    over: f32,
    speed: f32,
    rate: f32,
    /// How far ahead the recording is read, seconds.
    lead: f32,
    /// Brake for too much speed, off again for a missing angle.
    slow: f32,
    ease: f32,
    /// So much angle missing calls for the handbrake, radians.
    kick: f32,
}

/// By the front wheels' share of the drive.
const GAINS: [(f32, Gains); 3] = [
    (0.0, Gains { aim: 0.441, turn: 2.82, place: 0.099, way: 0.9, angle: 1.898, over: 3.383, speed: 0.057, rate: 0.8, lead: 0.029, slow: 0.163, ease: 0.207, kick: 13.8 * D }),
    (0.10, Gains { aim: 0.283, turn: 3.429, place: 0.132, way: 0.629, angle: 1.335, over: 0.928, speed: 0.108, rate: 0.761, lead: 0.029, slow: 0.16, ease: 0.0, kick: 24.8 * D }),
    (0.24, Gains { aim: 1.2, turn: 0.989, place: 0.097, way: 0.855, angle: 1.488, over: 0.746, speed: 0.143, rate: 0.49, lead: 0.047, slow: 0.144, ease: 0.569, kick: 21.9 * D }),
];

fn gains(front_drive: f32) -> Gains {
    let last = GAINS.len() - 1;
    let i = GAINS.iter().rposition(|g| front_drive >= g.0).unwrap_or(0).min(last - 1);
    let (a, b) = (&GAINS[i], &GAINS[i + 1]);
    let t = ((front_drive - a.0) / (b.0 - a.0)).clamp(0.0, 1.0);
    let (a, b) = (&a.1, &b.1);
    let m = |x: f32, y: f32| x + (y - x) * t;
    Gains {
        aim: m(a.aim, b.aim),
        turn: m(a.turn, b.turn),
        place: m(a.place, b.place),
        way: m(a.way, b.way),
        angle: m(a.angle, b.angle),
        over: m(a.over, b.over),
        speed: m(a.speed, b.speed),
        rate: m(a.rate, b.rate),
        lead: m(a.lead, b.lead),
        slow: m(a.slow, b.slow),
        ease: m(a.ease, b.ease),
        kick: m(a.kick, b.kick),
    }
}

/// How far the partner is from the recording now, for the log and to see that it lost the car.
#[derive(Clone, Copy, Debug, Default)]
pub struct Off {
    /// Metres to the left of the line.
    pub left: f32,
    /// Radians between its angle and the recording's.
    #[cfg(test)]
    pub angle: f32,
    /// Its own angle.
    pub slide: f32,
    /// Radians its front wheels were turned away from the recording's way of holding them, to turn it more or less.
    pub correction: f32,
}

impl Off {
    /// More correction than 0.44.1 allowed: there the partner could not catch the car.
    pub fn beyond(&self, peak: f32) -> bool {
        self.correction.abs() > CORRECT * peak * 1.01
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Redrive {
    /// Metres driven, and where the wandering began.
    driven: f32,
    seed: f32,
    /// Seconds of handbrake given to start a slide that did not come.
    kicked: f32,
    /// It is fast enough for your gear.
    geared: bool,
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
        let g = gains(kind.front_drive);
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

        let share = kind.speed.clamp(*SPEEDS.start(), *SPEEDS.end()) * (1.0 + free.vary * 0.02 * (self.driven / 60.0 + 3.0 * self.seed).sin());
        let speed = here.speed * share;
        // Pulling away, or slowed down: the recorded slide belongs to the recorded speed, so it comes in with it.
        let sure = ((v / speed.max(3.0) - 0.5) / 0.35).clamp(0.0, 1.0);

        let wanted_slide = (here.slide + here.slide.clamp(-DEEP, DEEP)) / 2.0 * sure;
        self.geared = v / speed.max(3.0) > IN_GEAR[usize::from(self.geared)];
        // (which way a car goes at walking pace is mostly noise: there it is where it points)
        let way = turn(car.heading + slide * ((v - 1.0) / 3.0).clamp(0.0, 1.0) - here.course);
        let heading = here.course - wanted_slide - (g.place * place).clamp(-0.35, 0.35) - g.way * way;
        let yaw_of = |h: &How| h.yaw * (sure + (1.0 - sure) * v / speed.max(3.0));
        let yaw = yaw_of(&next.how) + (g.turn * turn(heading - car.heading)).clamp(-1.6, 1.6);

        // The front wheels go where the front axle goes, plus what the recording had on top, plus what turns it more.
        let axle = |v: f32, slide: f32, yaw: f32| (v * slide.sin() + TO_FRONT * yaw).atan2((v * slide.cos()).max(1.0));
        let recorded = next.how.front - axle(next.speed, next.slide, next.how.yaw);
        // In deep slides he holds the front wheels nearly straight, 44 degrees from where they roll (his logs). A tyre that
        // far over grips the same a few degrees more or less: to catch the car the correction must reach all the way back.
        let most = CORRECT * kind.peak + (sure * recorded).abs();
        let correction = (g.aim * (yaw - car.yaw)).clamp(-most, most);
        let front = sure * recorded + axle(v, slide, car.yaw) + correction;
        // Pulling away, that follows any turn the car is already in: it left 20 degrees to the right of the line
        // (2026-12-27). So slowly the wheels just point where the line goes.
        let turned = if v > 3.0 { (1.0 - slide.abs() / (25.0 * D)).max(0.0) } else { 1.0 };
        let walks = ((WALKING[1] - v) / (WALKING[1] - WALKING[0])).clamp(0.0, 1.0) * turned;
        let front = front + ((2.0 * TO_FRONT * yaw).atan2(v.max(2.0)).clamp(-0.6, 0.6) - front) * walks;

        // Angle and turning only count where the recording slides. Positive: less than recorded.
        let slides = (wanted_slide.abs() / SLIDES).min(1.0);
        let under = wanted_slide.signum() * (wanted_slide - slide) * slides;
        let rate = wanted_slide.signum() * (car.yaw - yaw_of(&here.how)) * slides;
        let mut gas = next.how.gas + if under > 0.0 { g.angle } else { g.over } * under + g.speed * (speed - v) + g.rate * rate;
        let brake = (next.how.brake + g.slow * (v - speed * 1.05) - g.ease * under).clamp(0.0, 1.0);
        if brake > 0.15 {
            gas = gas.min(0.3);
        }
        // Wide of the line and not coming back: off the gas and slower, or it meets what stands beside the road. (At full
        // gas it was 10 m wide at 50 mph, 2026-12-27.)
        let wide = ((left - line).abs() - WIDE[0]) / (WIDE[1] - WIDE[0]);
        let wide = if way * left.signum() > -8.0 * D { wide.clamp(0.0, 1.0) } else { 0.0 };
        let mut brake = brake;
        if wide > 0.0 {
            let slower = speed * (1.0 - (1.0 - CREEP) * wide);
            brake = brake.max((g.slow * (v - slower)).clamp(0.0, 0.6) * wide);
            gas = if v > slower { gas * (1.0 - wide) } else { gas };
            self.wide += dt;
        }

        // The handbrake where the recording had it, unless the angle is there already; and a pull when a slide should
        // have begun and did not.
        let pulled = next.how.hand;
        let soon = path.how(along + 0.25 * v).map_or(0.0, |d| d.slide * sure).abs() > SLIDES;
        let kick = soon && under > g.kick && slide.abs() < 14.0 * D && v > 7.0 && self.kicked < 0.5;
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

        self.off = Off {
            left,
            #[cfg(test)]
            angle: turn(slide - here.slide),
            slide,
            correction,
        };
        Some(Hands { left: (front / kind.lock.max(0.3)).clamp(-1.0, 1.0), gas: gas.clamp(0.0, 1.0), brake, hand, gear: if self.geared { next.how.gear } else { 0 }, clutch: if self.geared && (sure >= 1.0 || v > WALKING[1]) { next.how.clutch } else { 0.0 } })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tandem::{Follower, Recorder, Recording};

    /// A textbook two-axle car (friction-circle tyres, wheel spin, load transfer), x forward and y left. NOT the game's
    /// physics: it says whether the driver above is steady, not whether the game's car does the same.
    #[derive(Clone, Copy)]
    struct Sim {
        x: f32,
        y: f32,
        psi: f32,
        vx: f32,
        vy: f32,
        r: f32,
        wf: f32,
        wr: f32,
        st: f32,
        gas: f32,
        ax: f32,
        front: f32,
        grip: f32,
        power: f32,
        peak: f32,
        /// The front tyres' share of the rear ones' grip: under 1 it needs less countersteer.
        front_grip: f32,
        gearbox: Option<Gearbox>,
    }
    /// Six gears; the game's shift lets go of the wheels for a moment. When its automatic shifts is a guess.
    #[derive(Clone, Copy, Default)]
    struct Gearbox {
        gear: usize,
        /// Held in this one (1 = first), or 0: automatic.
        hold: i8,
        open: f32,
        since: f32,
        clutch: f32,
        shifts: u32,
    }
    impl Gearbox {
        /// The tyres' top speed in each gear, m/s: 72 mph in second, by his log.
        const TOP: [f32; 6] = [18.5, 32.2, 45.0, 58.0, 70.0, 85.0];
        fn second() -> Option<Gearbox> {
            Some(Gearbox { gear: 1, hold: 2, ..Gearbox::default() })
        }
        fn torque(&mut self, dt: f32, gas: f32, speed: f32) -> f32 {
            let revs = |g: usize| speed / Gearbox::TOP[g];
            (self.since, self.open) = (self.since + dt, self.open - dt);
            let to = match self.hold {
                0 if self.since < 0.6 => self.gear,
                0 if revs(self.gear) > 0.55 + 0.38 * gas => (self.gear + 1).min(5),
                0 if self.gear > 0 && revs(self.gear - 1) < 0.45 + 0.25 * gas => self.gear - 1,
                0 => self.gear,
                g => g as usize - 1,
            };
            if to != self.gear {
                (self.gear, self.since, self.open, self.shifts) = (to, 0.0, 0.25, self.shifts + 1);
            }
            if self.open > 0.0 || revs(self.gear) > 1.0 { 0.0 } else { 3600.0 * gas * (1.0 - self.clutch) * Gearbox::TOP[1] / Gearbox::TOP[self.gear] }
        }
    }
    const G: f32 = 9.81;
    const M: f32 = 1400.0;
    const R: f32 = 0.32;
    const LOCK: f32 = 69.0 * D;

    fn tyre(vx: f32, vy: f32, w: f32, grip: f32, peak: f32, load: f32) -> (f32, f32) {
        let v = vx.abs().max(1.0);
        let (sx, sy) = ((w * R - vx) / v, -vy / v);
        let n = sx.hypot(sy) + 1e-9;
        let s = n / peak.tan();
        let mu = grip * if s < 1.0 { (std::f32::consts::FRAC_PI_2 * s).sin() } else { 0.8 + 0.2 * (-(s - 1.0) * 0.5).exp() };
        (mu * load * sx / n, mu * load * sy / n)
    }

    impl Sim {
        fn new(front: f32, v: f32) -> Sim {
            Sim { x: 0.0, y: 0.0, psi: 0.0, vx: v, vy: 0.0, r: 0.0, wf: v / R, wr: v / R, st: 0.0, gas: 0.0, ax: 0.0, front, grip: 1.0, power: 220e3, peak: 9.0 * D, front_grip: 1.0, gearbox: None }
        }
        /// One update of the game: `dt` seconds with these controls (front wheels in radians, positive left).
        fn go(&mut self, dt: f32, front: f32, gas: f32, brake: f32, hand: f32) {
            let (a, b, h, iz, iw) = (1.3f32, 1.3f32, 0.45f32, M * 1.5, 2.6f32);
            let n = (dt / 0.001).round() as usize;
            let dt = dt / n as f32;
            for _ in 0..n {
                self.st += (front.clamp(-LOCK, LOCK) - self.st).clamp(-8.0 * dt, 8.0 * dt);
                self.gas += (gas - self.gas) * dt / 0.08;
                let l = a + b;
                let ff = (M * G * b / l - M * self.ax * h / l).max(500.0);
                let fr = (M * G * a / l + M * self.ax * h / l).max(500.0);
                let (s, c) = self.st.sin_cos();
                let side = self.vy + a * self.r;
                let (fx, fy) = tyre(self.vx * c + side * s, -self.vx * s + side * c, self.wf, self.grip * self.front_grip, self.peak, ff);
                let (rx, ry) = tyre(self.vx, self.vy - b * self.r, self.wr, self.grip, self.peak, fr);
                let shaft = if self.front > 0.0 { self.wf * self.front + self.wr * (1.0 - self.front) } else { self.wr };
                let fastest = if self.front > 0.0 { self.wf.max(self.wr) } else { self.wr };
                let torque = if fastest * R > 45.0 { 0.0 } else { (self.power * self.gas / shaft.max(15.0)).min(4200.0) };
                let gas = self.gas;
                let torque = self.gearbox.as_mut().map_or(torque, |g| g.torque(dt, gas, shaft.abs() * R));
                let stop = brake * self.grip * M * G * R * 0.9;
                let held = |w: f32| if w.abs() > 0.3 { w.signum() } else { 0.0 };
                self.wf += dt / iw * (torque * self.front - fx * R - held(self.wf) * stop * 0.62);
                self.wr += dt / iw * (torque * (1.0 - self.front) - rx * R - held(self.wr) * (stop * 0.38 + hand * 3000.0));
                if hand > 0.5 && self.wr.abs() < 4.0 {
                    self.wr = 0.0;
                }
                let ax = (fx * c - fy * s + rx - 0.5 * self.vx * self.vx.abs()) / M;
                let ay = (fx * s + fy * c + ry) / M;
                (self.vx, self.vy) = (self.vx + dt * (ax + self.r * self.vy), self.vy + dt * (ay - self.r * self.vx));
                self.r += dt * (a * (fx * s + fy * c) - b * ry) / iz;
                self.ax += (ax.clamp(-12.0, 12.0) - self.ax) * dt / 0.05;
                self.psi += dt * self.r;
                self.x += dt * (self.vx * self.psi.cos() - self.vy * self.psi.sin());
                self.y += dt * (self.vx * self.psi.sin() + self.vy * self.psi.cos());
            }
        }
        fn car(&self) -> Car {
            Car { at: [self.x, self.y, 0.0], heading: turn(self.psi - std::f32::consts::FRAC_PI_2), yaw: self.r, forward: self.vx, side: -self.vy }
        }
        fn slide(&self) -> f32 {
            self.vy.atan2(self.vx)
        }
    }

    /// Straights (radius 0) and bends (positive left): place, direction and bend every half metre.
    fn track(legs: &[(f32, f32)]) -> Vec<(f32, f32, f32, f32)> {
        let (mut x, mut y, mut a, mut out) = (0.0f32, 0.0f32, 0.0f32, Vec::new());
        for &(length, radius) in legs {
            let k = if radius == 0.0 { 0.0 } else { 1.0 / radius };
            for _ in 0..(length * 2.0) as usize {
                out.push((x, y, a, k));
                x += 0.5 * a.cos();
                y += 0.5 * a.sin();
                a += 0.5 * k;
            }
        }
        out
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
    /// The one who makes the recording: drifts a course it knows, tuned for each car.
    /// ka, kp, ke, t0, kb, kv, la, hf, vf, kr
    fn human(front: f32) -> [f32; 10] {
        HUMANS[if front < 0.05 { 0 } else if front < 0.17 { 1 } else { 2 }]
    }
    const HUMANS: [[f32; 10]; 3] = [
        [1.1319, 1.5199, 0.096, 0.9, 2.2865, 0.1796, 0.5542, 0.7703, 0.995, 0.0],
        [0.8352, 1.1988, 0.0732, 0.8729, 1.8583, 0.1815, 0.5481, 0.7434, 0.9953, 0.0],
        [1.2, 1.2052, 0.0768, 0.6035, 1.0096, 0.172, 0.2615, 0.6523, 0.8998, 0.0491],
    ];

    /// Drives the course and records it as the mod does.
    fn record(front: f32) -> Path {
        record_at(front, 32.0)
    }
    /// ... with slides of about `deg` degrees.
    fn record_at(front: f32, deg: f32) -> Path {
        record_as(front, deg, 1.0, 0.0, None, human(front)).0
    }
    /// ... by a driver who holds the front wheels up to `short` degrees short of where they roll, in a car with this
    /// share of grip at the front. Also how far from there they were in the slides on average, degrees.
    fn record_as(front: f32, deg: f32, front_grip: f32, short: f32, gearbox: Option<Gearbox>, gains: [f32; 10]) -> (Path, f32) {
        let (route, slip) = record_on(&track(&COURSE), 14.0, front, deg, front_grip, short, gearbox, gains);
        (Path::new(&route).unwrap(), slip)
    }
    /// ... on this road, from this speed, until it ends or the recorder says it is done.
    #[allow(clippy::too_many_arguments)]
    fn record_on(line: &[(f32, f32, f32, f32)], from: f32, front: f32, deg: f32, front_grip: f32, short: f32, gearbox: Option<Gearbox>, [ka, kp, ke, t0, kb, kv, la, hf, vf, kr]: [f32; 10]) -> (crate::tandem::Route, f32) {
        let n = line.len();
        let mut car = Sim::new(front, from);
        (car.front_grip, car.gearbox) = (front_grip, gearbox);
        let mut slip = [0.0f32; 2];
        let (mut i, mut kick, mut rec) = (0usize, 0.0f32, Recorder::default());
        let dt = 0.025;
        let mut was = [0.0f32; 4];
        while i < n - 10 {
            while i + 1 < n && (line[i + 1].0 - car.x).hypot(line[i + 1].1 - car.y) <= (line[i].0 - car.x).hypot(line[i].1 - car.y) {
                i += 1;
            }
            let p = line[i];
            let e = -(car.x - p.0) * p.2.sin() + (car.y - p.1) * p.2.cos();
            assert!(e.abs() < 9.0 && car.slide().abs() < 1.4, "front {front}, {deg} deg: the recording itself failed at {i} of {n}");
            let v = car.vx.hypot(car.vy);
            let be = car.slide();
            let look = line[(i + (v * la * 2.0) as usize).min(n - 1)];
            let bend = (0..14).map(|k| line[(i + k * 5).min(n - 1)].3.abs()).fold(0.0, f32::max);
            let vt = (vf * (0.9 * G / bend.max(1.0 / 140.0)).sqrt()).min(30.0);
            let want = if look.3 != 0.0 { -look.3.signum() * deg * D * (look.3.abs() * 30.0).clamp(0.6, 1.15) } else { 0.0 };
            let psi = look.2 - (ke * e).clamp(-0.35, 0.35) - want;
            let r = v * p.3 + (kp * turn(psi - car.psi)).clamp(-1.6, 1.6);
            let axle = (car.vy + 1.3 * car.r).atan2(car.vx.max(1.0));
            let drifting = want != 0.0 && be.abs() > 12.0 * D;
            let held = if drifting { short * D * ((be.abs() - 12.0 * D) / (25.0 * D)).clamp(0.0, 1.0) } else { 0.0 };
            let most = 1.3 * 9.0 * D + held;
            let mut front_wheels = (axle - be.signum() * held + (ka * (1.0 + held / (12.0 * D)) * (r - car.r)).clamp(-most, most)).clamp(-LOCK, LOCK);
            let under = want.abs() - want.signum() * be;
            let mut gas = if drifting { t0 + kb * under + kv * (vt - v) + kr * (r.abs() - car.r.abs()) } else { 0.30 * (vt - v) }.clamp(0.0, 1.0);
            let brake = if drifting { 0.05 * (v - vt * 1.25) } else { 0.16 * (v - vt * 1.05) }.clamp(0.0, 1.0);
            let start = want != 0.0 && be.abs() < 14.0 * D && v > 7.0 && kick < 0.55;
            let mut hand = 0.0;
            if start {
                kick += dt;
                front_wheels = look.3.signum() * 0.75 * 45.0 * D;
                (gas, hand) = if v < hf * vt { (1.0, 0.0) } else { (0.0, 1.0) };
            } else {
                kick = if drifting || want == 0.0 { 0.0 } else { (kick - 0.4 * dt).max(0.0) };
            }
            if be.abs() > 25.0 * D && v > 6.0 {
                slip = [slip[0] + (axle - car.st).abs() / D, slip[1] + 1.0];
            }
            let c = car.car();
            rec.driven(Some(How { heading: c.heading, yaw: c.yaw, front: car.st, gas: was[1], brake: was[2], hand: was[3], gear: car.gearbox.map_or(0, |g| g.gear as i8 + 1), clutch: 0.0 }));
            if let Recording::Done(route) = rec.add(dt, c.at, v, c.side.atan2(c.forward).to_degrees()) {
                return (route, slip[0] / slip[1].max(1.0));
            }
            car.go(dt, was[0], was[1], was[2], was[3]);
            was = [front_wheels, gas, brake, hand];
        }
        let Recording::Done(route) = rec.finish() else { panic!() };
        (route, slip[0] / slip[1].max(1.0))
    }

    struct Told {
        finished: bool,
        /// Mean metres off the line, mean degrees off the recorded angle, mean angle where it slid over the recorded one.
        off: f32,
        deg: f32,
        share: f32,
        speed: f32,
        ends: Vec<f32>,
    }
    struct How2 {
        grip: f32,
        power: f32,
        peak: f32,
        front_grip: f32,
        /// A car with a gearbox, and whether it takes the gear it is told.
        gearbox: Option<Gearbox>,
        obeys: bool,
        late: usize,
        hz: f32,
        free: Freedom,
        speed: f32,
        from: f32,
        seed: f32,
    }
    const PLAIN: How2 = How2 { grip: 1.0, power: 220e3, peak: 9.0 * D, front_grip: 1.0, gearbox: None, obeys: true, late: 1, hz: 40.0, free: Freedom { open: 0.5, vary: 0.0 }, speed: 1.0, from: 1.0, seed: 0.0 };

    fn again(path: &Path, front: f32, h: &How2) -> Told {
        let first = path.how(0.0).unwrap();
        let mut car = Sim::new(front, first.speed * h.from);
        (car.x, car.y) = (path.at(0.0)[0], path.at(0.0)[1] + 0.6);
        car.psi = first.how.heading + std::f32::consts::FRAC_PI_2 + 0.03;
        (car.grip, car.power, car.peak, car.front_grip) = (h.grip, h.power, h.peak, h.front_grip);
        car.gearbox = h.gearbox;
        let kind = Kind { front_drive: front, lock: LOCK, peak: h.peak, speed: h.speed };
        let (mut f, mut d) = (Follower::new(path, 0.0), Redrive::new(h.seed));
        let mut wait = std::collections::VecDeque::from(vec![Hands::default(); h.late]);
        let dt = 1.0 / h.hz;
        let mut t = Told { finished: false, off: 0.0, deg: 0.0, share: 0.0, speed: 0.0, ends: Vec::new() };
        let (mut n, mut a, mut b) = (0.0f32, 0.0f32, 0.0f32);
        for k in 0..(70.0 * h.hz) as usize {
            let c = car.car();
            let o = f.step(path, c.at, c.forward.hypot(c.side), 1.0);
            if o.finished {
                t.finished = true;
                break;
            }
            let hands = d.step(path, f.along(), &c, dt, &kind, h.free).unwrap();
            if d.lost(&c) || (k as f32 * dt > 5.0 && c.forward.hypot(c.side) < 1.5) {
                break;
            }
            n += 1.0;
            t.off += d.off.left.abs();
            t.deg += d.off.angle.abs().to_degrees();
            t.speed += c.forward.hypot(c.side) - path.how(f.along()).unwrap().speed;
            t.ends.push(d.off.left);
            let r = path.how(f.along()).unwrap().slide;
            if r.abs() > SLIDES {
                a += d.off.slide * r.signum();
                b += r.abs();
            }
            wait.push_back(hands);
            let now = wait.pop_front().unwrap();
            if let Some(g) = car.gearbox.as_mut().filter(|_| h.obeys) {
                (g.hold, g.clutch) = (now.gear, now.clutch);
            }
            car.go(dt, now.left * LOCK, now.gas, now.brake, now.hand);
        }
        (t.off, t.deg, t.speed, t.share) = (t.off / n, t.deg / n, t.speed / n, a / b.max(1e-6));
        t
    }

    fn conditions() -> [(&'static str, How2); 15] {
        [
            ("same", How2 { ..PLAIN }),
            ("grip .92", How2 { grip: 0.92, ..PLAIN }),
            ("grip 1.06", How2 { grip: 1.06, ..PLAIN }),
            ("power +30", How2 { power: 286e3, ..PLAIN }),
            ("power -20", How2 { power: 176e3, ..PLAIN }),
            ("2 late", How2 { late: 2, ..PLAIN }),
            ("3 late", How2 { late: 3, ..PLAIN }),
            ("25 Hz", How2 { hz: 25.0, ..PLAIN }),
            ("60 Hz 2", How2 { hz: 60.0, late: 2, ..PLAIN }),
            ("loose a", How2 { free: Freedom { open: 2.0, vary: 1.0 }, seed: 1.0, ..PLAIN }),
            ("loose b", How2 { free: Freedom { open: 2.0, vary: 1.0 }, seed: 2.5, ..PLAIN }),
            ("loose c", How2 { free: Freedom { open: 2.0, vary: 1.0 }, seed: 4.5, ..PLAIN }),
            ("90%", How2 { speed: 0.9, ..PLAIN }),
            ("105%", How2 { speed: 1.05, ..PLAIN }),
            ("stand", How2 { from: 0.0, ..PLAIN }),
        ]
    }

    /// Five front drive shares, fifteen conditions each: it gets through without losing the car, near the line, at about
    /// the recorded angle. (With `--nocapture` it prints the table.)
    #[test]
    fn it_drives_a_recording_again_with_other_grip_power_and_delay() {
        for front in [0.0, 0.05, 0.10, 0.17, 0.24] {
            let path = record(front);
            println!("front {front:.2}:");
            for (name, h) in &conditions() {
                let t = again(&path, front, h);
                println!("   {name:10} {} off {:.1} m, {:.0} deg, angle x{:.2}, {:+.1} m/s", if t.finished { "done" } else { "LOST" }, t.off, t.deg, t.share, t.speed);
                assert!(t.finished, "front {front}, {name}: it lost the car");
                assert!(t.off < 2.6 && t.deg < 12.0, "front {front}, {name}: {:.1} m, {:.0} deg", t.off, t.deg);
                assert!((0.75..1.35).contains(&t.share), "front {front}, {name}: angle x{:.2}", t.share);
            }
        }
    }

    /// His own recording of 2026-12-27 slides 44 degrees on average, more than the 32 the driver was tuned on.
    #[test]
    fn it_drives_deeper_slides_again_too() {
        for front in [0.0, 0.05, 0.10, 0.17, 0.24] {
            let path = record_at(front, 44.0);
            for (name, h) in &conditions() {
                let t = again(&path, front, h);
                assert!(t.finished && t.off < 3.0 && t.deg < 14.0, "front {front}, {name}: finished {}, {:.1} m, {:.0} deg", t.finished, t.off, t.deg);
                assert!((0.65..1.35).contains(&t.share), "front {front}, {name}: angle x{:.2}", t.share);
            }
        }
    }

    /// In game 2026-12-27 the partner kept spinning: "they cant really control the car". In his deep slides the front
    /// wheels stay nearly straight, 44 degrees from where they roll, and it could correct them by 8 only.
    #[test]
    fn it_catches_the_car_where_you_hold_the_wheels_nearly_straight() {
        let styles = [
            (0.24, 0.70, [0.71, 0.92, 0.05, 0.89, 0.44, 0.23, 0.19, 0.6523, 0.88, 0.06]),
            (0.24, 0.70, [0.87, 2.2, 0.12, 0.5, 0.57, 0.28, 0.13, 0.6523, 0.85, 0.05]),
            (0.24, 0.70, [1.38, 2.41, 0.04, 0.98, 0.65, 0.26, 0.39, 0.6523, 0.94, 0.02]),
            (0.24, 0.85, [1.9, 1.78, 0.12, 1.06, 1.67, 0.2, 0.49, 0.6523, 0.96, 0.03]),
            (0.24, 0.85, [2.36, 1.46, 0.09, 1.02, 1.67, 0.16, 0.2, 0.6523, 0.78, 0.04]),
            (0.17, 0.70, [0.73, 1.7, 0.04, 0.61, 1.78, 0.15, 0.33, 0.6523, 0.87, 0.05]),
            (0.10, 0.70, [0.61, 2.19, 0.12, 0.72, 1.05, 0.3, 0.28, 0.7434, 0.85, 0.0]),
            (0.0, 0.70, [1.94, 2.0, 0.11, 0.96, 1.11, 0.18, 0.65, 0.7703, 0.98, 0.0]),
        ];
        let (mut done, mut all) = (0, 0);
        for (front, front_grip, gains) in styles {
            let (path, slip) = record_as(front, 44.0, front_grip, 45.0, None, gains);
            assert!(slip > 25.0, "front {front}: only {slip:.0} deg");
            for (name, h) in conditions() {
                let t = again(&path, front, &How2 { front_grip, ..h });
                println!("front {front} slip {slip:.0} agrees {:.2} {name:10} {} off {:.1} m, {:.0} deg, angle x{:.2}", path.front_agrees().unwrap(), if t.finished { "done" } else { "LOST" }, t.off, t.deg, t.share);
                all += 1;
                done += i32::from(t.finished);
            }
        }
        // (0.44.1: a third)
        assert!(done * 10 >= all * 9, "{done} of {all}");
    }

    /// In game 2026-12-27 it lost his deepest slides, in 0.44.2: he held one gear for the whole route, and its automatic
    /// shifted under it.
    #[test]
    fn it_drifts_in_your_gear_not_in_the_automatics() {
        let styles = [
            (0.24, 0.70, 58.0, [2.33, 1.42, 0.07, 1.0, 1.14, 0.3, 0.49, 0.6523, 0.84, 0.06]),
            (0.24, 0.85, 58.0, [2.33, 1.42, 0.07, 1.0, 1.14, 0.3, 0.49, 0.6523, 0.84, 0.06]),
            (0.17, 0.85, 44.0, [2.02, 1.64, 0.15, 0.39, 1.35, 0.27, 0.18, 0.6523, 0.88, 0.09]),
            (0.10, 0.85, 44.0, [1.41, 1.63, 0.14, 0.56, 2.48, 0.28, 0.37, 0.7434, 0.88, 0.0]),
            (0.0, 0.85, 44.0, [2.16, 2.11, 0.11, 1.04, 1.54, 0.35, 0.72, 0.7703, 0.93, 0.0]),
        ];
        let mut done = [0, 0];
        let mut all = 0;
        for (front, front_grip, deg, gains) in styles {
            let (path, _) = record_as(front, deg, front_grip, 45.0, Gearbox::second(), gains);
            assert_eq!(path.gears(), (1.0, 0));
            for (name, h) in conditions() {
                all += 1;
                for (k, obeys) in [true, false].into_iter().enumerate() {
                    let t = again(&path, front, &How2 { front_grip, gearbox: Some(Gearbox::default()), obeys, ..h });
                    done[k] += i32::from(t.finished);
                    if k == 0 && !t.finished {
                        println!("front {front} {deg} deg {name}: LOST off {:.1} m, {:.0} deg", t.off, t.deg);
                    }
                }
            }
        }
        println!("in your gear {} of {all}, in the automatic's {}", done[0], done[1]);
        // (the automatic's runs hang on the last decimals: 25 with the maths of Linux, 37 with that of Windows)
        assert!(done[0] * 10 >= all * 9 && done[1] * 10 < done[0] * 7, "{done:?} of {all}");
    }

    /// In game 2026-12-27 (0.44.4): "too close to something they can get stuck on", 3 m inside his line. That far was
    /// allowed: nothing steered it back before.
    #[test]
    fn a_lap_leaves_no_room_for_what_stands_three_metres_beside_the_line() {
        let path = record_at(0.24, 32.0);
        let to = path.how(100.0).unwrap();
        let (s, c) = to.course.sin_cos();
        let kind = Kind { front_drive: 0.24, lock: LOCK, peak: 6.5 * D, speed: 1.0 };
        let left_at = |out: f32, free: Freedom, seed: f32| {
            let p = path.at(100.0);
            let car = Car { at: [p[0] - out * c, p[1] - out * s, 0.0], heading: to.how.heading, yaw: to.how.yaw, forward: to.speed * to.slide.cos(), side: -to.speed * to.slide.sin() };
            Redrive::new(seed).step(&path, 100.0, &car, 0.025, &kind, free).unwrap().left
        };
        let lap = Freedom::of(&Path::new(&crate::tandem::Route { looped: true, points: path_points(), front_left: true, ..Default::default() }).unwrap());
        assert!(lap.open + lap.vary <= 1.0 && lap.vary > 0.0, "still another way every lap: {lap:?}");
        for seed in [0.0, 1.0, 2.5, 4.5] {
            for side in [1.0, -1.0] {
                let steers_back = (left_at(0.0, lap, seed) - left_at(2.0 * side, lap, seed)) * side;
                assert!(steers_back > 0.01, "2 m off, to side {side}: {steers_back}");
            }
        }
    }
    fn path_points() -> Vec<crate::tandem::Point> {
        (0..100).map(|i| (i as f32 * 0.0628).sin_cos()).map(|(s, c)| crate::tandem::Point { at: [40.0 * c, 40.0 * s, 0.0], speed: 12.0, ..Default::default() }).collect()
    }

    #[test]
    fn a_lap_is_driven_another_way_every_time_and_an_open_route_the_same() {
        let path = record(0.10);
        let ends = |free: Freedom, seed: f32| again(&path, 0.10, &How2 { free, seed, ..PLAIN }).ends;
        let apart = |a: &[f32], b: &[f32]| a.iter().zip(b).map(|(x, y)| (x - y).abs()).fold(0.0, f32::max);
        let tight = Freedom { open: 0.5, vary: 0.0 };
        let loose = Freedom { open: 2.0, vary: 1.0 };
        assert!(apart(&ends(tight, 1.0), &ends(tight, 2.5)) < 0.01);
        assert!(apart(&ends(loose, 1.0), &ends(loose, 2.5)) > 1.0);
    }

    /// In game 2026-12-27 it left the start 20 degrees to the right of a line that goes left: these are its first numbers in
    /// partner-data.csv, and it was steered on to the right, by 0.36 of full lock.
    #[test]
    fn pulling_away_it_steers_for_the_line_not_on_into_the_turn_it_is_in() {
        let path = record_at(0.24, 32.0);
        let to = path.how(2.0).unwrap();
        let kind = Kind { front_drive: 0.24, lock: 67.0 * D, peak: 6.5 * D, speed: 1.0 };
        let car = Car { at: path.at(2.0), heading: to.how.heading - 20.0 * D, yaw: -35.0 * D, forward: 2.57, side: 0.83 };
        let left = |car: &Car| Redrive::new(0.0).step(&path, 2.0, car, 0.025, &kind, Freedom { open: 0.5, vary: 0.0 }).unwrap().left;
        assert!(left(&car) > 0.1, "{}", left(&car));
        let other = Car { heading: to.how.heading + 20.0 * D, yaw: 35.0 * D, side: -0.83, ..car };
        assert!(left(&other) < -0.1, "{}", left(&other));
        // and from standing, pointed 20 degrees wrong and turning, it gets to the line
        for turned in [-20.0 * D, 20.0 * D] {
            let mut car = Sim::new(0.24, 1.0);
            (car.x, car.y) = (path.at(0.0)[0], path.at(0.0)[1]);
            (car.psi, car.r) = (to.how.heading + std::f32::consts::FRAC_PI_2 + turned, turned * 1.5);
            car.gearbox = Some(Gearbox::default());
            let (mut f, mut d, mut most) = (Follower::new(&path, 0.0), Redrive::new(0.0), 0.0f32);
            for _ in 0..160 {
                let c = car.car();
                f.step(&path, c.at, c.forward.hypot(c.side), 1.0);
                let h = d.step(&path, f.along(), &c, 0.025, &kind, Freedom { open: 0.5, vary: 0.0 }).unwrap();
                most = most.max(d.off.left.abs());
                car.go(0.025, h.left * 67.0 * D, h.gas, h.brake, h.hand);
            }
            assert!(most < 2.0 && d.off.left.abs() < 1.0, "{most:.1} m off, {:.1} at the end", d.off.left);
        }
    }

    /// A lap drifted from a slow start in the middle of a bend, as he does it: it goes round sideways and at speed. Made up
    /// as 0.44.3 did, with the first metres of the pulling away at the speed of the end, it is lost there.
    #[test]
    fn a_drifted_lap_goes_round_at_its_start_line_without_running_wide() {
        let bend = std::f32::consts::PI * 28.0;
        let legs = [(bend * 0.6, 28.0), (60.0, 0.0), (bend, 28.0), (60.0, 0.0), (bend * 0.4, 28.0)];
        let line = track(&[&legs[..], &legs[..]].concat());
        let (mut whole, mut before, mut all) = (0, 0, 0);
        for (front, deg) in [(0.24, 32.0), (0.24, 28.0), (0.17, 32.0), (0.17, 28.0)] {
            let (route, _) = record_on(&line, 5.0, front, deg, 1.0, 0.0, Gearbox::second(), human(front));
            let lap = Path::new(&route).unwrap();
            assert!(lap.looped && lap.run_up().is_some());
            let mut old = route.clone();
            old.points.splice(..0, old.run_up.drain(..));
            let start = old.points[0].at;
            let near = |p: &crate::tandem::Point| (p.at[0] - start[0]).hypot(p.at[1] - start[1]) < 10.0;
            let end = (60..old.points.len()).find(|&i| near(&old.points[i])).unwrap();
            old.points.truncate(end - 1);
            let v = old.points[end - 2].speed;
            old.points.iter_mut().take_while(|p| p.speed < v).for_each(|p| p.speed = v);
            let old = Path::new(&old).unwrap();
            for seed in [0.0, 1.0, 2.5, 4.5] {
                for late in [1, 2] {
                    let (new, was) = (laps(&lap, front, seed, late), laps(&old, front, seed, late));
                    println!("front {front} {deg} deg: {new:?}, as in 0.44.3 {was:?}");
                    all += 1;
                    whole += i32::from(new.1.is_none() && new.0[1] < 6.0);
                    before += i32::from(was.1.is_none() && was.0[1] < 6.0);
                }
            }
        }
        println!("round and round {whole} of {all}, as in 0.44.3 {before}");
        assert!(whole == all && before * 4 < all * 3, "{whole}, {before} of {all}");
    }
    /// Three laps from standing: metres off at most while pulling away, near the start line of laps 2 and 3, and elsewhere; where it was lost.
    fn laps(lap: &Path, front: f32, seed: f32, late: usize) -> ([f32; 3], Option<(u32, f32)>) {
        let (mut path, joins) = lap.run_up().unwrap_or((lap, f32::INFINITY));
        let to = path.how(0.0).unwrap();
        let mut car = Sim::new(front, 0.3);
        (car.x, car.y, car.psi, car.gearbox) = (path.at(0.0)[0], path.at(0.0)[1], to.how.heading + std::f32::consts::FRAC_PI_2, Some(Gearbox::default()));
        let kind = Kind { front_drive: front, lock: LOCK, peak: 9.0 * D, speed: 1.0 };
        let (mut f, mut d) = (Follower::new(path, 0.0), Redrive::new(seed));
        let mut wait = std::collections::VecDeque::from(vec![Hands::default(); late]);
        let mut most = [0.0f32; 3];
        for _ in 0..(90.0 * 40.0) as usize {
            let c = car.car();
            f.step(path, c.at, c.forward.hypot(c.side), 1.0);
            if !path.looped && f.along() >= joins {
                (path, f) = (lap, Follower::new(lap, f.along() - joins));
            }
            if f.laps >= 3 && f.along() > 60.0 {
                return (most, None);
            }
            let h = d.step(path, f.along(), &c, 0.025, &kind, Freedom::of(path)).unwrap();
            let near = f.along() < 40.0 || f.along() > lap.length() - 20.0;
            let k = if !path.looped { 0 } else if near { 1 } else { 2 };
            most[k] = most[k].max(d.off.left.abs());
            if d.lost(&c) {
                return (most, Some((f.laps + 1, f.along())));
            }
            wait.push_back(h);
            let now = wait.pop_front().unwrap();
            if let Some(g) = car.gearbox.as_mut() {
                (g.hold, g.clutch) = (now.gear, now.clutch);
            }
            car.go(0.025, now.left * LOCK, now.gas, now.brake, now.hand);
        }
        (most, Some((f.laps + 1, f.along())))
    }

    /// "smack into things" (2026-12-27): 5 to 10 m wide of its line it still had 0.8 gas at 49 mph.
    #[test]
    fn wide_of_the_line_it_slows_down() {
        let path = record_at(0.24, 32.0);
        let to = path.how(100.0).unwrap();
        let kind = Kind { front_drive: 0.24, lock: LOCK, peak: 6.5 * D, speed: 1.0 };
        let at = |right: f32, inward: f32| {
            let (s, c) = to.course.sin_cos();
            let p = path.at(100.0);
            let (heading, v) = (to.how.heading + inward, to.speed);
            let car = Car { at: [p[0] + right * c, p[1] + right * s, 0.0], heading, yaw: to.how.yaw, forward: v * to.slide.cos(), side: -v * to.slide.sin() };
            let mut d = Redrive::new(0.0);
            (d.step(&path, 100.0, &car, 0.025, &kind, Freedom { open: 2.0, vary: 0.0 }).unwrap(), d.wide)
        };
        let (near, w) = at(2.6, 0.0);
        assert!(near.gas > 0.3 && near.brake == 0.0 && w == 0.0, "his whole lap was within 2.6 m: {near:?}");
        for right in [9.5, -9.5] {
            let (far, w) = at(right, 0.0);
            assert!(far.gas < 0.01 && far.brake > 0.1 && w > 0.0, "{right}: {far:?}");
        }
        // on its way back it may go on
        assert_eq!((at(9.5, 20.0 * D).1, at(-9.5, -20.0 * D).1), (0.0, 0.0));
    }

    #[test]
    fn it_never_brakes_a_standing_car_into_reverse_and_always_pulls_away() {
        let path = record(0.0);
        for along in [0.0, 100.0, 200.0, 300.0] {
            let to = path.how(along).unwrap();
            let car = Car { at: path.at(along), heading: to.how.heading, yaw: 0.0, forward: 0.2, side: 0.0 };
            let kind = Kind { front_drive: 0.0, lock: LOCK, peak: 9.0 * D, speed: 1.0 };
            let h = Redrive::new(0.0).step(&path, along, &car, 0.04, &kind, Freedom { open: 0.5, vary: 0.0 }).unwrap();
            assert!(h.gas >= 0.4 && h.brake == 0.0 && h.hand == 0.0, "{h:?}");
        }
    }
}
