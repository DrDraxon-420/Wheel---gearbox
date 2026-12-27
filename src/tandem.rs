//! The tandem partner's plain part: a route recorded by driving it once (place, speed, slide, and what the hands and
//! feet did), its checkpoints, where the game's own driver should drive next and how fast, and where the partner may be
//! put down. Driving it the way it was recorded is `redrive`; the game side is `native::tandem`.

use serde::{Deserialize, Serialize};

/// A menu press.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ask {
    Record,
    Car,
    Go,
    LetGo,
}

/// The menu's rows: what each button stands at.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Rows {
    pub record: String,
    pub car: String,
    pub go: String,
}

pub type P3 = [f32; 3];

pub fn flat(a: P3, b: P3) -> f32 {
    (a[0] - b[0]).hypot(a[1] - b[1])
}

// ------------------------------------------------------------------------------------------------ the route

/// One point of the route, as driven.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Point {
    pub at: P3,
    /// m/s.
    pub speed: f32,
    /// Degrees between where the car pointed and where it went (positive: sliding to its right).
    pub slide: f32,
    /// How it was driven there. Routes recorded before 0.42.0 have none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub how: Option<How>,
}

/// What the car and its driver did at a point of the route.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct How {
    /// Where the car pointed, as the game counts it: radians, 0 is +y, growing to the left; and how fast it turned, rad/s.
    pub heading: f32,
    pub yaw: f32,
    /// The front wheels' angle, radians, positive left.
    pub front: f32,
    /// 0..1 each. The handbrake is the most since the point before: a short pull is not lost.
    pub gas: f32,
    pub brake: f32,
    pub hand: f32,
    /// The gear, 1 = first; 0 = not known, as in routes from before 0.44.3 (or reverse, or neutral).
    #[serde(default)]
    pub gear: i8,
    /// How far the clutch pedal was pressed, 0..1, the bite counted as the share it holds back.
    #[serde(default)]
    pub clutch: f32,
}

impl How {
    fn sane(&self) -> bool {
        let pedals = [self.gas, self.brake, self.hand, self.clutch].iter().all(|v| (0.0..=1.0).contains(v));
        pedals && self.heading.is_finite() && self.yaw.abs() < 30.0 && self.front.abs() < 1.6
    }
}

/// An angle brought to -pi..pi.
pub fn turn(a: f32) -> f32 {
    (a + std::f32::consts::PI).rem_euclid(std::f32::consts::TAU) - std::f32::consts::PI
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Route {
    /// The end is the start again: the partner laps.
    pub looped: bool,
    pub points: Vec<Point>,
    /// The front wheels' angle of [`How`] is positive to the left. 0.42.0 to 0.44.0 kept it the other way round.
    #[serde(default)]
    pub front_left: bool,
    /// Recorded on the game's reduced grip (drift tyres). `None`: not known, as in routes from before 0.44.2.
    #[serde(default)]
    pub drift_tyres: Option<bool>,
    /// How you pulled away before the lap: from standing to where the lap begins, at speed. Empty in routes from before
    /// 0.44.4 and in open ones.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub run_up: Vec<Point>,
}

/// A point this often, metres.
const STEP: f32 = 2.0;
/// 10 km.
const MOST: usize = 5000;
/// The shortest route, and the shortest one that may close into a lap, metres.
const SHORTEST: f32 = 60.0;
const SHORTEST_LAP: f32 = 150.0;
/// Back within this of the start, going the same way, closes the lap.
const CLOSE: f32 = 10.0;
/// So far past the start a lap is recorded on, metres, to find where it comes round as it went the first time; and so far
/// from the first pass that is no use any more.
const OVER: f32 = 150.0;
const STRAYED: f32 = 15.0;
/// As alike as this (m/s, degrees, metres) the second pass may run into the first.
const ALIKE: [f32; 3] = [2.0, 10.0, 3.0];
/// Over the last metres of the lap what is left between the two is spread out.
const SPREAD: f32 = 30.0;
/// So much of the lap follows the pulling away, metres: the partner reads ahead.
const AHEAD: f32 = 80.0;
/// Standing this long ends the recording, seconds.
const STANDING: f32 = 5.0;
/// Further than this between two updates is a teleport, not driving.
const JUMP: f32 = 40.0;

#[derive(Clone, Debug, PartialEq)]
pub enum Recording {
    Going,
    Done(Route),
    /// Nothing usable; why.
    Dropped(&'static str),
}

/// Records the route while it is driven.
#[derive(Clone, Debug, Default)]
pub struct Recorder {
    points: Vec<Point>,
    length: f32,
    still: f32,
    last: Option<P3>,
    how: Option<How>,
    /// Updates in a row without it.
    unread: u32,
    /// Looks at the tyres that found drift tyres, and all looks.
    on_drift: [u32; 2],
    /// Back at the start: the points until then, and the length.
    round: Option<(usize, f32)>,
    /// Where the second pass came nearest to the first.
    meet: Option<Meet>,
}

/// A place of the second pass over the start beside the first pass.
#[derive(Clone, Copy, Debug)]
struct Meet {
    /// The point of the second pass, and the next one ahead of it on the first.
    last: usize,
    first: usize,
    /// The first pass beside it.
    at: Point,
    /// How far apart they are: under 1 is alike.
    apart: f32,
}

/// Between two points, angles the short way round.
fn between(a: &Point, b: &Point, t: f32) -> Point {
    let mix = |x: f32, y: f32| x + (y - x) * t;
    let how = a.how.zip(b.how).map(|(h, k)| How { heading: turn(h.heading + turn(k.heading - h.heading) * t), yaw: mix(h.yaw, k.yaw), front: mix(h.front, k.front), ..h });
    let slide = a.slide + turn((b.slide - a.slide).to_radians()).to_degrees() * t;
    Point { at: std::array::from_fn(|k| mix(a.at[k], b.at[k])), speed: mix(a.speed, b.speed), slide, how }
}

impl Recorder {
    pub fn length(&self) -> f32 {
        self.length
    }

    /// Back at the start, and recording on until the lap joins up.
    pub fn is_round(&self) -> bool {
        self.round.is_some()
    }

    /// How the car is driven now; told before each [`Recorder::add`]. `None`: not read; a few updates without it keep the
    /// last, so that one bad reading does not cost the whole route.
    pub fn driven(&mut self, how: Option<How>) {
        let how = how.filter(How::sane);
        self.unread = if how.is_some() { 0 } else { self.unread + 1 };
        if how.is_none() && self.unread <= 5 {
            return;
        }
        let last = self.how.unwrap_or_default();
        // (neutral between two gears, or a gear not read: still the one before, or the partner's automatic would shift there)
        self.how = how.map(|h| How { hand: h.hand.max(last.hand), gear: if h.gear > 0 { h.gear } else { last.gear }, ..h });
    }

    /// Which tyres the car is on, looked at now and then.
    pub fn tyres(&mut self, drift: bool) {
        self.on_drift[0] += u32::from(drift);
        self.on_drift[1] += 1;
    }

    /// The car's place, speed (m/s) and slide (degrees) now, `dt` seconds after the last.
    pub fn add(&mut self, dt: f32, at: P3, speed: f32, slide: f32) -> Recording {
        if !(at.iter().all(|v| v.is_finite()) && speed.is_finite() && slide.is_finite()) {
            return Recording::Going;
        }
        if self.last.replace(at).is_some_and(|l| flat(l, at) > JUMP) {
            // (the lap itself is whole by then)
            return if self.round.is_some() { self.finish() } else { Recording::Dropped("the car was moved, not driven") };
        }
        // It starts when the car does.
        if self.points.is_empty() && speed < 2.0 {
            return Recording::Going;
        }
        self.still = if speed < 1.0 { self.still + dt } else { 0.0 };
        if self.still >= STANDING {
            return self.finish();
        }
        let from_last = self.points.last().map_or(f32::INFINITY, |p| flat(p.at, at));
        if from_last < STEP {
            return Recording::Going;
        }
        if from_last.is_finite() {
            self.length += from_last;
        }
        self.points.push(Point { at, speed, slide, how: self.how });
        // (the handbrake is the most since the last point)
        self.how = self.how.map(|h| How { hand: 0.0, ..h });
        // A lap is not over at the start: the first metres were pulling away, and it comes round at speed, sideways. 0.44.3
        // wrote the one speed over the other, and the partner went straight on there at 46 mph (2026-12-27).
        if self.round.is_none() && self.length >= SHORTEST_LAP && self.closes() {
            self.round = Some((self.points.len(), self.length));
        }
        if let Some((_, since)) = self.round {
            let (meet, off) = self.beside();
            let was = self.meet.map_or(f32::INFINITY, |m| m.apart);
            if let Some(m) = meet.filter(|m| m.apart < was) {
                self.meet = Some(m);
            }
            let now = self.meet.map_or(f32::INFINITY, |m| m.apart);
            let best = now <= 1.0 && (now < 0.3 || meet.is_some_and(|m| m.apart > now));
            if best || off > STRAYED || self.length - since > OVER {
                return self.finish();
            }
        }
        if self.points.len() >= MOST {
            return self.finish();
        }
        Recording::Going
    }

    /// The last point beside the first pass (`None` before the start), and how far it is from there.
    fn beside(&self) -> (Option<Meet>, f32) {
        let (Some(last), Some((_, since))) = (self.points.len().checked_sub(1), self.round) else { return (None, 0.0) };
        let p = self.points[last];
        let (mut s, mut best) = (0.0f32, (f32::INFINITY, 0usize, 0.0f32));
        for (i, w) in self.points[..last].windows(2).enumerate() {
            // (only a little further than it has gone since: a lap may cross itself)
            if s > self.length - since + 20.0 {
                break;
            }
            let (a, b) = (w[0].at, w[1].at);
            let l = flat(a, b);
            let t = ((p.at[0] - a[0]) * (b[0] - a[0]) + (p.at[1] - a[1]) * (b[1] - a[1])) / (l * l).max(1e-3);
            let to: P3 = std::array::from_fn(|k| a[k] + (b[k] - a[k]) * t.clamp(0.0, 1.0));
            if flat(to, p.at) < best.0 {
                best = (flat(to, p.at), i, if i == 0 { t.min(1.0) } else { t.clamp(0.0, 1.0) });
            }
            s += l;
        }
        // (still short of the start)
        if !best.0.is_finite() || best.2 < 0.0 {
            return (None, 0.0);
        }
        let at = between(&self.points[best.1], &self.points[best.1 + 1], best.2);
        let slide = turn((p.slide - at.slide).to_radians()).to_degrees();
        let apart = [p.speed - at.speed, slide, best.0].iter().zip(ALIKE).map(|(x, most)| x.abs() / most).fold(0.0, f32::max);
        // (in another gear it would shift there)
        let gears = p.how.zip(at.how).is_some_and(|(h, k)| h.gear > 0 && k.gear > 0 && h.gear != k.gear);
        (Some(Meet { last, first: best.1 + 1, at, apart: apart + if gears { 1.0 } else { 0.0 } }), best.0)
    }

    /// Back at the start, going the way it began.
    fn closes(&self) -> bool {
        let p = &self.points;
        let n = p.len();
        if n < 4 || flat(p[n - 1].at, p[0].at) > CLOSE {
            return false;
        }
        let way = |a: P3, b: P3| {
            let l = flat(a, b).max(1e-3);
            [(b[0] - a[0]) / l, (b[1] - a[1]) / l]
        };
        let (s, e) = (way(p[0].at, p[1].at), way(p[n - 2].at, p[n - 1].at));
        s[0] * e[0] + s[1] * e[1] > 0.5
    }

    /// Ends it: the button, or by itself.
    pub fn finish(&mut self) -> Recording {
        let mut points = std::mem::take(&mut self.points);
        if self.length < SHORTEST {
            return Recording::Dropped("too short: at least 60 m");
        }
        let round = self.round;
        let looped = round.is_some();
        let mut run_up = Vec::new();
        if let Some((until, _)) = round {
            // It goes round where the second pass was most like the first; the pulling away before that is kept apart.
            // Without a second pass (the button, or another way from there) it goes round at the start itself.
            let to = match self.meet {
                Some(m) => {
                    points.truncate(m.last + 1);
                    run_up = points.drain(..m.first).collect();
                    m.at
                }
                None => {
                    points.truncate(until);
                    points[0]
                }
            };
            let end = points[points.len() - 1];
            let left = Point { at: std::array::from_fn(|k| to.at[k] - end.at[k]), speed: to.speed - end.speed, slide: turn((to.slide - end.slide).to_radians()).to_degrees(), how: None };
            // (short of the start the place is right as it is: there is only road between)
            let place = if self.meet.is_some() { 1.0 } else { 0.0 };
            let mut back = 0.0;
            for i in (0..points.len()).rev() {
                if back >= SPREAD {
                    break;
                }
                let share = (1.0 - back / SPREAD).powi(2);
                back += if i > 0 { flat(points[i].at, points[i - 1].at) } else { 0.0 };
                let p = &mut points[i];
                p.at = std::array::from_fn(|k| p.at[k] + left.at[k] * share * place);
                p.speed = (p.speed + left.speed * share).max(1.0);
                p.slide += left.slide * share;
                if let Some((h, (t, e))) = p.how.as_mut().zip(to.how.zip(end.how)) {
                    h.heading = turn(h.heading + turn(t.heading - e.heading) * share);
                    h.yaw += (t.yaw - e.yaw) * share;
                    h.front += (t.front - e.front) * share;
                }
            }
            // The last points lie beside or past the first: they go, so the lap does not double back at its seam.
            let way = |a: P3, b: P3| [b[0] - a[0], b[1] - a[1]];
            let first = way(points[0].at, points[1].at);
            while points.len() > 4 {
                let to_start = way(points[points.len() - 1].at, points[0].at);
                if to_start[0] * first[0] + to_start[1] * first[1] > 0.0 && to_start[0].hypot(to_start[1]) > 1.0 {
                    break;
                }
                points.pop();
            }
            // (a pulling away of a car length or two is none)
            if run_up.len() < 4 {
                run_up.clear();
            }
        }
        let [drift, looks] = self.on_drift;
        Recording::Done(Route { looped, points, front_left: true, drift_tyres: (looks > 0).then_some(drift * 2 > looks), run_up })
    }
}

impl Route {
    /// Turns the front wheels of a recording made by 0.42.0 to 0.44.0 the right way round. Whether it did.
    pub fn right_way_round(&mut self) -> bool {
        let old = !std::mem::replace(&mut self.front_left, true);
        let mut any = false;
        for h in self.points.iter_mut().filter_map(|p| p.how.as_mut()).filter(|_| old) {
            h.front = -h.front;
            any = true;
        }
        any
    }

    /// A lap from 0.42.0 to 0.44.3: the speed it came round at is written over its first metres.
    pub fn start_is_made_up(&self) -> bool {
        let n = self.points.len();
        self.looped && self.run_up.is_empty() && n > 4 && self.points[..4].iter().all(|p| p.speed == self.points[n - 1].speed)
    }

    /// A saved route that can be driven.
    pub fn sane(&self) -> bool {
        self.points.len() >= 4
            && self.points.len() <= MOST
            && self.points.iter().all(|p| p.at.iter().all(|v| v.is_finite()) && (0.0..200.0).contains(&p.speed) && p.slide.is_finite())
            && self.points.windows(2).all(|w| (0.5..=JUMP + STEP).contains(&flat(w[0].at, w[1].at)))
    }
}

/// A route measured out, ready to follow.
#[derive(Clone, Debug, Default)]
pub struct Path {
    points: Vec<Point>,
    /// How far along each point is.
    along: Vec<f32>,
    length: f32,
    pub looped: bool,
    /// Recorded on drift tyres; `None` when not known.
    pub drift_tyres: Option<bool>,
    /// The pulling away and the first metres of the lap, an open path; and where on it the lap begins, metres.
    run_up: Option<(Box<Path>, f32)>,
}

/// A checkpoint about this often, metres.
const CHECKPOINT: f32 = 70.0;

impl Path {
    pub fn new(r: &Route) -> Option<Path> {
        if !r.sane() {
            return None;
        }
        let mut points = r.points.clone();
        if r.looped {
            points.push(r.points[0]);
        }
        let mut along = vec![0.0f32];
        for w in points.windows(2) {
            along.push(along[along.len() - 1] + flat(w[0].at, w[1].at));
        }
        let length = along[along.len() - 1];
        let mut path = Path { points, along, length, looped: r.looped, drift_tyres: r.drift_tyres, run_up: None };
        if r.looped && !r.run_up.is_empty() {
            let mut points = r.run_up.clone();
            let n = points.len();
            points.extend(path.points.iter().zip(&path.along).take_while(|(_, &s)| s <= AHEAD).map(|(p, _)| *p));
            let run = Path::new(&Route { looped: false, points, front_left: true, drift_tyres: r.drift_tyres, run_up: Vec::new() });
            path.run_up = run.map(|p| (p.along[n], p)).map(|(s, p)| (Box::new(p), s));
        }
        Some(path)
    }

    /// The pulling away, up to the lap and a little on; and where on it the lap begins, metres.
    pub fn run_up(&self) -> Option<(&Path, f32)> {
        self.run_up.as_ref().map(|(p, s)| (&**p, *s))
    }

    pub fn length(&self) -> f32 {
        self.length
    }
    pub fn start(&self) -> P3 {
        self.points[0].at
    }

    fn wrap(&self, s: f32) -> f32 {
        if self.looped { s.rem_euclid(self.length) } else { s.clamp(0.0, self.length) }
    }

    /// The leg `s` metres along lies on, and how far into it (0..1).
    fn leg(&self, s: f32) -> (usize, f32) {
        let s = self.wrap(s);
        let i = self.along.partition_point(|&a| a <= s).clamp(1, self.points.len() - 1) - 1;
        (i, ((s - self.along[i]) / (self.along[i + 1] - self.along[i]).max(1e-3)).clamp(0.0, 1.0))
    }

    pub fn at(&self, s: f32) -> P3 {
        let (i, t) = self.leg(s);
        let (a, b) = (self.points[i].at, self.points[i + 1].at);
        std::array::from_fn(|k| a[k] + (b[k] - a[k]) * t)
    }

    /// The way it goes there, a unit vector.
    pub fn way(&self, s: f32) -> [f32; 2] {
        let (i, _) = self.leg(s);
        let (a, b) = (self.points[i].at, self.points[i + 1].at);
        let l = flat(a, b).max(1e-3);
        [(b[0] - a[0]) / l, (b[1] - a[1]) / l]
    }

    fn driven(&self, s: f32) -> f32 {
        let (i, t) = self.leg(s);
        let (a, b) = (self.points[i], self.points[i + 1]);
        a.speed + (b.speed - a.speed) * t
    }

    /// Whether the recording says how it was driven, all along: the mod can drive it the same way.
    pub fn has_how(&self) -> bool {
        self.points.iter().all(|p| p.how.is_some())
    }

    /// The share of the points (0..1) where the recorded front wheels point to the side the front axle went, of those where
    /// both are clearly to one side: near 1 when left is left. `None` with too few of them.
    pub fn front_agrees(&self) -> Option<f32> {
        let (mut same, mut all) = (0.0f32, 0.0f32);
        for p in self.points.iter().filter(|p| p.speed > 5.0) {
            let Some(h) = p.how else { continue };
            let slide = -p.slide.to_radians();
            let axle = (p.speed * slide.sin() + 1.3 * h.yaw).atan2((p.speed * slide.cos()).max(1.0));
            if h.front.abs() > 0.1 && axle.abs() > 0.1 {
                all += 1.0;
                same += if h.front * axle > 0.0 { 1.0 } else { 0.0 };
            }
        }
        (all >= 10.0).then(|| same / all)
    }

    /// How it was driven at `s`.
    pub fn how(&self, s: f32) -> Option<Driven> {
        let (i, t) = self.leg(s);
        let (a, b) = (self.points[i], self.points[i + 1]);
        let (h, k) = (a.how?, b.how?);
        let mix = |x: f32, y: f32| x + (y - x) * t;
        let slide = (-a.slide.to_radians(), -b.slide.to_radians());
        let heading = turn(h.heading + turn(k.heading - h.heading) * t);
        let slide = turn(slide.0 + turn(slide.1 - slide.0) * t);
        Some(Driven {
            speed: mix(a.speed, b.speed),
            slide,
            course: turn(heading + slide),
            how: How { heading, yaw: mix(h.yaw, k.yaw), front: mix(h.front, k.front), gas: mix(h.gas, k.gas), brake: mix(h.brake, k.brake), hand: h.hand.max(k.hand), gear: if t < 0.5 { h.gear } else { k.gear }, clutch: mix(h.clutch, k.clutch) },
        })
    }

    /// The most angle of the recording from `s` on, over `ahead` metres, radians.
    pub fn most_slide(&self, s: f32, ahead: f32) -> f32 {
        (0..=(ahead / STEP) as usize).filter_map(|k| self.how(s + k as f32 * STEP)).map(|d| d.slide.abs()).fold(0.0, f32::max)
    }

    #[cfg(test)]
    pub fn edit(&mut self, mut f: impl FnMut(f32, &mut How)) {
        for (p, s) in self.points.iter_mut().zip(&self.along) {
            if let Some(h) = p.how.as_mut() {
                f(*s, h);
            }
        }
    }

    /// The share of the recording with a known gear, and how often it changes.
    pub fn gears(&self) -> (f32, usize) {
        let all: Vec<i8> = self.points.iter().filter_map(|p| p.how).map(|h| h.gear).collect();
        let known: Vec<i8> = all.iter().copied().filter(|g| *g > 0).collect();
        (known.len() as f32 / all.len().max(1) as f32, known.windows(2).filter(|w| w[0] != w[1]).count())
    }

    /// The heading there as the game counts it: radians, 0 is +y, growing to the left.
    pub fn heading(&self, s: f32) -> f32 {
        let w = self.way(s);
        (-w[0]).atan2(w[1])
    }

    pub fn checkpoints(&self) -> usize {
        ((self.length / CHECKPOINT).round() as usize).clamp(2, 60)
    }

    /// How fast to drive at `s` so that every slower place ahead can still be reached at its speed.
    fn speed(&self, s: f32, share: f32) -> f32 {
        const BRAKES: f32 = 4.0;
        const SLOWEST: f32 = 5.0;
        (0..=20)
            .map(|k| k as f32 * 4.0)
            .map(|d| {
                let there = if !self.looped && s + d >= self.length { 0.0 } else { (self.driven(s + d) * share).max(SLOWEST) };
                (there * there + 2.0 * BRAKES * d).sqrt()
            })
            .fold(f32::INFINITY, f32::min)
    }

    /// How far ahead the point lies that the game's driver is sent to when it should do `speed`. It slows down for the
    /// point as if to stop there, so the wanted speed sets the distance: 0.41.0 took the car's own speed, and it never
    /// got past 14 mph (his log of 2026-12-26). Nearer in a bend, so it does not cut across it by more than 2.5 m.
    fn aim(&self, s: f32, speed: f32) -> f32 {
        const NEAREST: f32 = 10.0;
        let mut d = (speed * speed / 16.0 + 0.3 * speed + 2.0).clamp(NEAREST, 45.0);
        while d > NEAREST {
            let (a, m, b) = (self.at(s), self.at(s + d / 2.0), self.at(s + d));
            if (m[0] - (a[0] + b[0]) / 2.0).hypot(m[1] - (a[1] + b[1]) / 2.0) <= 2.5 {
                break;
            }
            d -= 2.0;
        }
        d.max(NEAREST)
    }

    /// Where a car can be put down on the route at or after `from`: clear of the player's car. `None` when it stands in
    /// the way all along.
    pub fn free_place(&self, from: f32, player: P3) -> Option<f32> {
        const CLEAR: f32 = 12.0;
        (0..=40).map(|k| from + k as f32 * 2.0).filter(|s| self.looped || *s < self.length - 20.0).find(|s| flat(self.at(*s), player) >= CLEAR).map(|s| self.wrap(s))
    }
}

/// The recording at one place of the route, the angles in radians and positive to the left.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Driven {
    pub speed: f32,
    /// Where the car went against where it pointed, and where it went, counted as a heading.
    pub slide: f32,
    pub course: f32,
    pub how: How,
}

/// Where to drive now.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Order {
    pub to: P3,
    /// m/s.
    pub speed: f32,
    /// How far off the route the car is, metres.
    pub off: f32,
    /// The checkpoint passed just now (1 is the first), and whether that ended the lap.
    pub passed: Option<usize>,
    pub lap: bool,
    /// The end of a route that does not close.
    pub finished: bool,
}

/// Follows a path from a place on it.
#[derive(Clone, Debug, Default)]
pub struct Follower {
    along: f32,
    /// Checkpoints passed this lap.
    passed: usize,
    pub laps: u32,
}

impl Follower {
    pub fn new(path: &Path, from: f32) -> Follower {
        let n = path.checkpoints();
        let every = path.length / n as f32;
        Follower { along: from, passed: ((from / every) as usize).min(n - 1), laps: 0 }
    }

    pub fn along(&self) -> f32 {
        self.along
    }
    /// The car was put down at `s`: checkpoints it was carried over do not count as passed.
    pub fn moved(&mut self, path: &Path, s: f32) {
        *self = Follower { laps: self.laps, ..Follower::new(path, s) };
    }
    /// The car went back so many metres on purpose; checkpoints it passed stay passed.
    pub fn back(&mut self, metres: f32) {
        self.along = (self.along - metres).max(0.0);
    }

    /// The car is at `at` doing `speed` m/s; `share` of the recorded speed is wanted.
    pub fn step(&mut self, path: &Path, at: P3, speed: f32, share: f32) -> Order {
        // Only a little ahead of where it was is looked at: where the route crosses itself or runs beside itself, the
        // nearest point of all may be another part of it. Thrown off the route, it may cut back in further on.
        let near = |s: f32| flat(path.at(s), at);
        let reach = if near(self.along) > 12.0 { 40.0 } else { 10.0 };
        let mut best = (near(self.along), self.along);
        for k in 1..=(reach * 2.0) as usize {
            let s = self.along + k as f32 * 0.5;
            if !path.looped && s > path.length {
                break;
            }
            let d = near(s);
            if d < best.0 {
                best = (d, s);
            }
        }
        let every = path.length / path.checkpoints() as f32;
        let mut order = Order { to: at, speed: 0.0, off: best.0, passed: None, lap: false, finished: false };
        self.along = best.1;
        if self.along >= every * (self.passed + 1) as f32 - 0.5 || (!path.looped && self.along >= path.length - 3.0) {
            self.passed += 1;
            order.passed = Some(self.passed);
            if self.passed >= path.checkpoints() {
                order.lap = true;
                self.laps += 1;
                self.passed = 0;
                order.finished = !path.looped;
            }
        }
        if path.looped && self.along >= path.length {
            self.along -= path.length;
        }
        // The seam of a lap: the last checkpoint is the start itself, counted a moment before the wrap.
        if path.looped && order.lap && self.along > path.length / 2.0 {
            self.along = 0.0;
        }
        order.speed = if order.finished { 0.0 } else { path.speed(self.along, share).max(2.0) };
        let s = self.along + path.aim(self.along, order.speed.max(speed));
        order.to = path.at(s);
        if !path.looped && s > path.length {
            // Past the end: straight on, so the car does not turn round for the last metre.
            let w = path.way(path.length);
            let over = s - path.length;
            order.to = [order.to[0] + w[0] * over, order.to[1] + w[1] * over, order.to[2]];
        }
        order
    }
}

// ------------------------------------------------------------------------------------------------ the game's lists

/// The entities in one of the game's script arrays (nearby cars, nearby people), from its first bytes: a count at +8, the
/// size of an entry at +0x10 (16), the entries from +0x28. Anything else reads as none.
pub fn entities(raw: &[u8]) -> Vec<[u64; 2]> {
    let u32_at = |at: usize| raw.get(at..at + 4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]));
    let u64_at = |at: usize| raw.get(at..at + 8).map(|b| b.iter().rev().fold(0u64, |a, x| a << 8 | u64::from(*x)));
    let (Some(count), Some(16)) = (u32_at(8), u32_at(0x10)) else { return Vec::new() };
    if count as usize > MOST_ENTITIES {
        return Vec::new();
    }
    (0..count as usize).filter_map(|i| Some([u64_at(0x28 + i * 16)?, u64_at(0x30 + i * 16)?])).filter(|e| *e != [0, 0]).collect()
}
pub const MOST_ENTITIES: usize = 64;

#[cfg(test)]
mod tests {
    use super::*;

    const DT: f32 = 0.04;

    /// Drives a line of places at `speed`, one update at a time.
    fn record(place: impl Fn(f32) -> P3, length: f32, speed: f32) -> Recording {
        let mut r = Recorder::default();
        let mut s = 0.0;
        while s < length {
            match r.add(DT, place(s), speed, 0.0) {
                Recording::Going => s += speed * DT,
                end => return end,
            }
        }
        r.finish()
    }
    fn circle(radius: f32) -> impl Fn(f32) -> P3 {
        move |s| [radius * (s / radius).cos() - radius, radius * (s / radius).sin(), 5.0]
    }
    fn route(r: Recording) -> Route {
        match r {
            Recording::Done(r) => r,
            other => panic!("{other:?}"),
        }
    }
    /// A figure eight: two circles that meet where it starts, crossing there at an angle.
    fn eight(s: f32) -> P3 {
        let a = 120.0;
        let t = s / 100.0;
        [a * t.sin() * t.cos(), a * t.sin(), 0.0]
    }
    fn follow(path: &Path, from: f32, seconds: f32, share: f32) -> (Follower, f32, Vec<usize>, f32) {
        // a car that goes toward the point it is given at the speed it is given, turning no faster than it can
        let mut f = Follower::new(path, from);
        let (mut at, w) = (path.at(from), path.way(from));
        let (mut dir, mut v) = (w[1].atan2(w[0]), 0.0f32);
        let (mut worst, mut passed, mut driven) = (0.0f32, Vec::new(), 0.0f32);
        for _ in 0..(seconds / DT) as usize {
            let o = f.step(path, at, v, share);
            worst = worst.max(o.off);
            passed.extend(o.passed);
            if o.finished {
                break;
            }
            v += (o.speed - v).clamp(-7.0 * DT, 4.0 * DT);
            let want = (o.to[1] - at[1]).atan2(o.to[0] - at[0]);
            let turn = (want - dir + std::f32::consts::PI).rem_euclid(std::f32::consts::TAU) - std::f32::consts::PI;
            let most = (9.0 / v.max(3.0)).min(1.2) * DT;
            dir += turn.clamp(-most, most);
            at = [at[0] + dir.cos() * v * DT, at[1] + dir.sin() * v * DT, at[2]];
            driven += v * DT;
        }
        (f, worst, passed, driven)
    }

    #[test]
    fn a_lap_closes_by_itself_and_an_open_route_does_not() {
        let r = route(record(circle(40.0), 1000.0, 12.0));
        assert!(r.looped && r.sane());
        let p = Path::new(&r).unwrap();
        assert!((p.length() - 251.0).abs() < 6.0, "{}", p.length());
        let r = route(record(|s| [s, 0.0, 0.0], 300.0, 12.0));
        assert!(!r.looped && r.sane());
        assert!((Path::new(&r).unwrap().length() - 300.0).abs() < 6.0);
    }

    #[test]
    fn a_lap_does_not_double_back_at_its_seam() {
        for speed in [9.0, 12.7, 21.0, 33.0] {
            let p = Path::new(&route(record(circle(40.0), 1000.0, speed))).unwrap();
            for k in 0..60 {
                let s = p.length() - 15.0 + k as f32 * 0.5;
                let (a, b) = (p.way(s), p.way(s + 0.5));
                assert!(a[0] * b[0] + a[1] * b[1] > 0.7, "{speed} m/s, at {s}: {a:?} {b:?}");
            }
        }
    }

    #[test]
    fn a_lap_does_not_slow_down_where_the_recording_began() {
        let mut r = Recorder::default();
        let (mut s, mut v) = (0.0f32, 0.0f32);
        let place = circle(40.0);
        let done = loop {
            v = (v + 5.0 * DT).min(14.0);
            s += v * DT;
            match r.add(DT, place(s), v, 0.0) {
                Recording::Going => {}
                end => break route(end),
            }
        };
        assert!(done.looped && done.points.iter().all(|p| p.speed > 13.5), "{:?}", done.points[0]);
        // an open route keeps its start as driven
        let mut r = Recorder::default();
        let (mut s, mut v) = (0.0f32, 0.0f32);
        while s < 300.0 {
            v = (v + 5.0 * DT).min(14.0);
            s += v * DT;
            r.add(DT, [s, 0.0, 0.0], v, 0.0);
        }
        assert!(route(r.finish()).points[0].speed < 3.0);
    }

    #[test]
    fn passing_the_start_the_other_way_does_not_close_the_lap() {
        // out 200 m, round, and back past the start
        let out_and_back = |s: f32| if s < 200.0 { [s, 0.0, 0.0] } else if s < 210.0 { [200.0, s - 200.0, 0.0] } else { [410.0 - s, 7.0, 0.0] };
        assert!(!route(record(out_and_back, 420.0, 12.0)).looped);
    }

    #[test]
    fn standing_still_ends_the_recording_and_waiting_to_start_does_not() {
        let mut r = Recorder::default();
        for _ in 0..500 {
            assert_eq!(r.add(DT, [0.0; 3], 0.0, 0.0), Recording::Going);
        }
        for k in 0..250 {
            assert_eq!(r.add(DT, [k as f32 * 0.4, 0.0, 0.0], 10.0, 0.0), Recording::Going);
        }
        let end = (0..200).map(|_| r.add(DT, [100.0, 0.0, 0.0], 0.0, 0.0)).position(|x| matches!(x, Recording::Done(_)));
        assert!(end.is_some_and(|n| (120..=130).contains(&n)), "{end:?}");
    }

    #[test]
    fn a_teleport_or_a_few_metres_make_no_route() {
        let mut r = Recorder::default();
        r.add(DT, [0.0; 3], 10.0, 0.0);
        assert!(matches!(r.add(DT, [500.0, 0.0, 0.0], 10.0, 0.0), Recording::Dropped(_)));
        assert!(matches!(record(|s| [s, 0.0, 0.0], 40.0, 10.0), Recording::Dropped(_)));
        assert!(matches!(Recorder::default().finish(), Recording::Dropped(_)));
    }

    #[test]
    fn a_route_survives_its_file() {
        let r = route(record(circle(40.0), 1000.0, 12.0));
        let back: Route = serde_json::from_str(&serde_json::to_string(&r).unwrap()).unwrap();
        assert_eq!(back, r);
        assert!(!Route { looped: true, points: vec![Point::default(); 50], ..Route::default() }.sane(), "all in one place");
        assert!(Path::new(&Route::default()).is_none());
    }

    #[test]
    fn the_partner_laps_through_every_checkpoint_in_order() {
        let p = Path::new(&route(record(circle(40.0), 1000.0, 12.0))).unwrap();
        let n = p.checkpoints();
        assert_eq!(n, 4);
        let (f, worst, passed, driven) = follow(&p, 0.0, 70.0, 1.0);
        assert!(worst < 4.0, "{worst}");
        assert!(f.laps >= 2, "{} laps", f.laps);
        // (it cuts the bend by up to 2.5 m of its 40 m radius)
        let laps = f.laps as f32 + f.along() / p.length();
        assert!((0.9..1.02).contains(&(driven / p.length() / laps)), "{driven} m in {laps} laps");
        for (i, c) in passed.iter().enumerate() {
            assert_eq!(*c, i % n + 1, "{passed:?}");
        }
    }

    #[test]
    fn where_the_route_crosses_itself_the_partner_stays_on_its_own_leg() {
        let p = Path::new(&route(record(eight, 2000.0, 14.0))).unwrap();
        assert!(p.looped);
        let (f, worst, passed, _) = follow(&p, 0.0, 60.0, 1.0);
        assert!(worst < 5.0 && f.laps >= 1, "{worst} m off, {} laps", f.laps);
        let n = p.checkpoints();
        for (i, c) in passed.iter().enumerate() {
            assert_eq!(*c, i % n + 1, "{passed:?}");
        }
    }

    #[test]
    fn an_open_route_ends_once_and_slows_for_its_end() {
        let p = Path::new(&route(record(|s| [s, 0.0, 0.0], 300.0, 20.0))).unwrap();
        let (f, _, passed, _) = follow(&p, 0.0, 60.0, 1.0);
        assert_eq!((f.laps, passed.last().copied()), (1, Some(p.checkpoints())));
        let mut f = Follower::new(&p, 0.0);
        f.along = p.length() - 10.0;
        assert!(f.step(&p, p.at(p.length() - 10.0), 9.0, 1.0).speed < 10.0);
    }

    #[test]
    fn it_brakes_before_a_slow_corner_not_in_it() {
        let mut r = route(record(|s| [s, 0.0, 0.0], 300.0, 25.0));
        for q in r.points.iter_mut().filter(|q| q.at[0] > 200.0) {
            q.speed = 8.0;
        }
        let p = Path::new(&r).unwrap();
        assert!(p.speed(100.0, 1.0) > 24.0);
        let v = p.speed(180.0, 1.0);
        assert!((12.0..17.0).contains(&v), "{v}");
        assert!(p.speed(208.0, 1.0) < 9.0);
        assert!((p.speed(100.0, 0.5) - 12.5).abs() < 0.1, "half speed");
    }

    #[test]
    fn the_partner_is_never_put_down_on_your_car() {
        let p = Path::new(&route(record(circle(40.0), 1000.0, 12.0))).unwrap();
        let s = p.free_place(0.0, p.start()).unwrap();
        assert!(flat(p.at(s), p.start()) >= 12.0 && s < 20.0);
        assert_eq!(p.free_place(0.0, [500.0, 0.0, 0.0]), Some(0.0));
        // and it points along the route there: the circle starts toward +y, turning left
        assert!(p.heading(0.0).abs() < 0.15, "{}", p.heading(0.0));
        assert!(p.heading(p.length() / 4.0) > 1.3);
    }

    #[test]
    fn the_games_driver_is_sent_far_enough_ahead_to_reach_the_speed() {
        // The game's driver as his log of 0.41.0 shows it: never faster than it can stop for the point, told every 0.3 s.
        let p = Path::new(&route(record(circle(120.0), 2000.0, 17.0))).unwrap();
        let mut f = Follower::new(&p, 0.0);
        let (mut s, mut v, mut far) = (0.0f32, 0.0f32, 0.0f32);
        for k in 0..1000 {
            if k % 8 == 0 {
                let o = f.step(&p, p.at(s), v, 1.0);
                far = flat(o.to, p.at(s));
            }
            let most = (2.0 * 6.3 * (far - 2.0).max(0.0)).sqrt().min(17.0);
            v += (most - v).clamp(-7.0 * DT, 3.0 * DT);
            s = p.wrap(s + v * DT);
            far -= v * DT;
        }
        assert!(v > 14.0, "{:.0} mph", v * crate::score::MPH);
        // in a tight bend the point stays near enough not to cut it
        let p = Path::new(&route(record(circle(25.0), 1000.0, 17.0))).unwrap();
        assert!((10.0..26.0).contains(&p.aim(20.0, 17.0)), "{}", p.aim(20.0, 17.0));
    }

    #[test]
    fn how_it_was_driven_is_kept_between_the_points_and_over_the_turn_of_the_compass() {
        let mut r = Recorder::default();
        let h = |heading: f32| How { heading, yaw: 0.5, front: -0.2, gas: 0.6, brake: 0.0, hand: 0.0, gear: 3, clutch: 0.0 };
        for k in 0..200 {
            // a handbrake pull of one update, between two points; the heading passes from pi to -pi
            let pull = if k == 91 { 1.0 } else { 0.0 };
            r.driven(Some(How { hand: pull, ..h(turn(2.9 + k as f32 * 0.0025)) }));
            r.add(DT, [k as f32 * 0.6, 0.0, 0.0], 15.0, 20.0);
        }
        let p = Path::new(&route(r.finish())).unwrap();
        assert!(p.has_how());
        assert!((0..60).any(|k| p.how(45.0 + k as f32 * 0.25).unwrap().how.hand > 0.9), "the pull is lost");
        for k in 0..200 {
            let d = p.how(k as f32 * 0.5).unwrap();
            assert!(d.how.heading.abs() > 2.8, "{d:?}");
            assert!((d.slide.to_degrees() + 20.0).abs() < 0.1 && (turn(d.course - d.how.heading) - d.slide).abs() < 1e-3);
        }
        // a value that cannot be is not recorded; a few are bridged, more and the route is for the game's driver
        for (bad, whole) in [(3, true), (15, false)] {
            let mut r = Recorder::default();
            for k in 0..200 {
                r.driven(Some(How { gas: if (60..60 + bad).contains(&k) { f32::NAN } else { 0.5 }, ..h(0.0) }));
                r.add(DT, [k as f32 * 2.1, 0.0, 0.0], 15.0, 0.0);
            }
            assert_eq!(Path::new(&route(r.finish())).unwrap().has_how(), whole);
        }
    }

    /// 0.42.0 to 0.44.0 recorded the front wheels with left and right swapped: such a file is put right, once.
    #[test]
    fn a_recording_with_left_and_right_swapped_is_put_right() {
        // round to the left at 12 m/s on 30 m, sliding 30 degrees: the nose in, the front wheels out, to the right
        let mut r = Recorder::default();
        for k in 0..100 {
            let a = k as f32 * 0.04;
            r.driven(Some(How { heading: turn(a + 0.52), yaw: 0.4, front: -0.42, gas: 0.6, ..How::default() }));
            r.add(0.1, [30.0 * a.cos(), 30.0 * a.sin(), 0.0], 12.0, 30.0);
        }
        let new = route(r.finish());
        assert!(new.front_left && Path::new(&new).unwrap().front_agrees().is_some_and(|a| a > 0.95));
        let mut old = new.clone();
        old.front_left = false;
        old.points.iter_mut().for_each(|p| p.how.as_mut().unwrap().front *= -1.0);
        let text = serde_json::to_string(&old).unwrap().replace(",\"front_left\":false", "");
        let mut old: Route = serde_json::from_str(&text).unwrap();
        assert!(Path::new(&old).unwrap().front_agrees().is_some_and(|a| a < 0.05));
        assert!(old.right_way_round() && !old.right_way_round(), "once");
        assert_eq!(old, new);
    }

    /// "they can drift wider and smack into things" (2026-12-27): his lap came round at 46 mph with 29 degrees of slide, and
    /// began straight, at 14 mph, with 46 written over it.
    #[test]
    fn a_lap_goes_round_at_speed_and_keeps_your_pulling_away() {
        let place = circle(40.0);
        let lap = std::f32::consts::TAU * 40.0;
        let drive = |past: f32| {
            let (mut r, mut s, mut round) = (Recorder::default(), 0.0f32, 0.0f32);
            loop {
                // 6 m/s at the start, 20 from 40 m on; the slide comes with it; the second pass a metre further out
                let share = (s / 40.0).min(1.0);
                let (v, deg) = (6.0 + 14.0 * share, 29.0 * share);
                let at = place(s);
                let out = if s > lap - 20.0 { 1.025 } else { 1.0 };
                let at = [(at[0] + 40.0) * out - 40.0, at[1] * out, at[2]];
                r.driven(Some(How { heading: turn(s / 40.0 + deg.to_radians()), yaw: v / 40.0, front: 0.1, gas: 1.0, gear: 2, ..How::default() }));
                match r.add(DT, at, v, deg) {
                    Recording::Going if s > lap + past => return (route(r.finish()), round),
                    Recording::Going => {}
                    end => return (route(end), round),
                }
                if r.is_round() && round == 0.0 {
                    round = s;
                }
                s += v * DT;
            }
        };
        let (done, round) = drive(1000.0);
        assert!((lap - 11.0..lap).contains(&round), "{round}");
        assert!(done.looped && done.sane() && !done.start_is_made_up());
        assert!(done.points.iter().all(|p| p.speed > 17.0 && p.slide > 20.0), "{:?}", done.points[0]);
        let p = Path::new(&done).unwrap();
        assert!((p.length() - lap).abs() < 9.0, "{}", p.length());
        // nothing jumps where it goes round
        for k in -40..40 {
            let (a, b) = (p.how(k as f32 * 0.5).unwrap(), p.how(k as f32 * 0.5 + 0.5).unwrap());
            assert!((a.speed - b.speed).abs() < 0.7 && (a.slide - b.slide).abs() < 0.06 && turn(a.how.heading - b.how.heading).abs() < 0.09, "{k}: {a:?} {b:?}");
            assert!(turn(a.course - p.heading(k as f32 * 0.5)).abs() < 0.15, "{k}: it points along the road");
        }
        // the pulling away as it was, and on into the lap
        let (run, joins) = p.run_up().unwrap();
        assert!((25.0..45.0).contains(&joins) && !run.looped && run.length() > joins + 70.0, "{joins} {}", run.length());
        assert!(run.how(0.0).unwrap().speed < 7.0 && (run.how(joins * 0.5).unwrap().speed - (6.0 + 14.0 * joins * 0.5 / 40.0)).abs() < 1.0);
        for k in 0..40 {
            let s = k as f32;
            assert!(flat(run.at(joins + s), p.at(s)) < 0.01 && run.how(joins + s).unwrap().how.gear == 2);
        }
        let back: Route = serde_json::from_str(&serde_json::to_string(&done).unwrap()).unwrap();
        assert_eq!(back, done);
        // the button right at the start: no second pass to go by, so it slows down to how it began, instead of a lie
        let (short, _) = drive(-3.0);
        assert!(short.looped && short.run_up.is_empty() && !short.start_is_made_up());
        assert!(short.points[0].speed < 7.0 && short.points[short.points.len() - 1].speed < 9.0);
        // what 0.44.3 saved is known by its first metres
        let mut old = short;
        let end = old.points[old.points.len() - 1].speed;
        old.points[..10].iter_mut().for_each(|p| p.speed = end);
        assert!(old.start_is_made_up());
    }

    /// He holds one gear for the whole route; the partner shifted by itself (2026-12-27).
    #[test]
    fn a_route_keeps_your_gear_and_clutch() {
        let mut r = Recorder::default();
        for i in 0..60 {
            let (gear, clutch) = (if i == 25 { 0 } else if i < 30 { 2 } else { 3 }, if i == 40 { 1.0 } else { 0.0 });
            r.driven(Some(How { gas: 0.5, gear, clutch, ..How::default() }));
            r.add(DT, [0.0, i as f32 * 2.0, 0.0], 14.0, if i > 50 { 40.0 } else { 0.0 });
        }
        let p = Path::new(&route(r.finish())).unwrap();
        let at = |s: f32| p.how(s).map(|d| (d.how.gear, d.how.clutch)).unwrap();
        assert_eq!(at(50.0).0, 2, "neutral on the way to the next");
        assert_eq!((at(20.0), at(58.9), at(59.1), at(80.0), at(100.0)), ((2, 0.0), (2, 0.0), (3, 0.0), (3, 1.0), (3, 0.0)), "never a gear in between");
        assert_eq!(p.gears(), (1.0, 1));
        assert!(p.most_slide(60.0, 20.0) < 0.01 && (p.most_slide(90.0, 20.0).to_degrees() - 40.0).abs() < 0.1);
        // an older file has neither
        let text = serde_json::to_string(&Route { looped: false, points: p.points.clone(), front_left: true, ..Route::default() }).unwrap();
        let old = text.replace(",\"gear\":2", "").replace(",\"gear\":3", "").replace(",\"clutch\":0.0", "").replace(",\"clutch\":1.0", "");
        assert!(!old.contains("gear"));
        assert_eq!(Path::new(&serde_json::from_str(&old).unwrap()).unwrap().gears(), (0.0, 0));
    }

    #[test]
    fn a_route_knows_the_tyres_it_was_recorded_on() {
        let on = |looks: &[bool]| {
            let mut r = Recorder::default();
            looks.iter().for_each(|&d| r.tyres(d));
            for i in 0..60 {
                r.add(DT, [0.0, i as f32 * 2.0, 0.0], 14.0, 0.0);
            }
            route(r.finish())
        };
        assert_eq!(on(&[]).drift_tyres, None, "not read: not guessed");
        assert_eq!(on(&[false, false, true]).drift_tyres, Some(false));
        let drift = on(&[true, true, false]);
        let back: Route = serde_json::from_str(&serde_json::to_string(&drift).unwrap()).unwrap();
        assert_eq!((back.drift_tyres, Path::new(&back).unwrap().drift_tyres), (Some(true), Some(true)));
    }

    #[test]
    fn a_route_from_before_0_42_still_loads() {
        let old = r#"{"looped":false,"points":[{"at":[0,0,1],"speed":9,"slide":0},{"at":[0,4,1],"speed":9,"slide":3.5},{"at":[0,8,1],"speed":9,"slide":0},{"at":[0,12,1],"speed":9,"slide":0},{"at":[0,16,1],"speed":9,"slide":0}]}"#;
        let p = Path::new(&serde_json::from_str::<Route>(old).unwrap()).unwrap();
        assert!(p.drift_tyres.is_none() && !p.has_how() && p.how(5.0).is_none() && p.length() == 16.0);
    }

    #[test]
    fn a_strange_list_from_the_game_reads_as_empty() {
        let mut raw = vec![0u8; 0x28 + 3 * 16];
        raw[8] = 3;
        raw[0x10] = 16;
        raw[0x28] = 7;
        raw[0x28 + 32 + 8] = 9;
        assert_eq!(entities(&raw), vec![[7, 0], [0, 9]], "an empty entry is left out");
        raw[0x10] = 8;
        assert!(entities(&raw).is_empty());
        raw[0x10] = 16;
        raw[9] = 255;
        assert!(entities(&raw).is_empty(), "a count that cannot be");
        assert!(entities(&[0; 4]).is_empty());
    }
}
