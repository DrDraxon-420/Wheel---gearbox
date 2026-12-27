//! The partner gets itself free: stuck against something it backs up, turning its nose to the line, drives over to the
//! line and goes on from there.
//!
//! It cannot see what it is stuck on. It knows that you drove the line, so the line is free, and that the way it came
//! from was free a moment ago.

use crate::redrive::{Car, Hands};
use crate::tandem::{turn, Path, P3};

/// Slower than this, m/s, for this long it is stuck, seconds; from standing it may take longer to get going.
const STILL: f32 = 1.0;
const STUCK: f32 = 1.2;
const PULLING_AWAY: f32 = 2.5;
/// So far it backs up, metres, by the try; no faster than this, m/s, and for no longer than this, seconds.
const BACK: [f32; TRIES as usize] = [5.0, 8.0, 11.0];
const BACKWARDS: f32 = 3.5;
const BACK_TIME: f32 = 4.0;
/// Not even this far, metres, after so many seconds: it is wedged and will not come out that way.
const WEDGED: (f32, f32) = (1.0, 2.5);
/// Then over to the line, m/s and seconds at most.
const OVER: f32 = 5.0;
const OVER_TIME: f32 = 6.0;
/// After so many tries at one place it is put back on the route.
const TRIES: u32 = 3;
/// This much further on it is another place, metres.
const ELSEWHERE: f32 = 25.0;
/// Between the axles, metres.
const WHEELBASE: f32 = 2.6;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
enum Doing {
    #[default]
    Driving,
    /// Seconds, and from where.
    Back(f32, P3),
    Over(f32),
}

/// What happened just now, for the log.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Word {
    /// Stuck; the how manyth try at this place.
    Stuck(u32),
    /// You stand behind it.
    Waits,
    /// Metres it went back, and in how many seconds.
    Backed(f32, f32),
    /// Beside the line again (or `false`: not in time); seconds since it backed up.
    Over(bool, f32),
    /// It did not get free by itself.
    GaveUp,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Unstuck {
    doing: Doing,
    still: f32,
    /// It has moved since it was put on the route.
    rolled: bool,
    tries: u32,
    /// How far along it got stuck, and the place of the line beside it.
    along: f32,
    beside: P3,
    waited: bool,
    /// The last time it tried to back up it did not move.
    wedged: bool,
}

/// Where the car is.
#[derive(Clone, Copy, Debug)]
pub struct Spot<'a> {
    pub path: &'a Path,
    pub along: f32,
    /// Metres off the line.
    pub off: f32,
    pub car: &'a Car,
    /// Radians of the front wheels at full steering.
    pub lock: f32,
    /// Metres free behind it before it meets your car.
    pub room: f32,
}

impl Unstuck {
    /// The mod is getting it free: nobody else drives.
    pub fn busy(&self) -> bool {
        self.doing != Doing::Driving
    }

    /// The controls while it gets itself free, `None` while it does not need to; and what happened.
    pub fn step(&mut self, s: &Spot, dt: f32) -> (Option<Hands>, Option<Word>) {
        let car = s.car;
        let speed = car.forward.hypot(car.side);
        self.rolled |= speed > 3.0;
        self.still = if speed < STILL { self.still + dt } else { 0.0 };
        // where to point, radians to the left of where it points now
        let to = |p: P3| turn((-(p[0] - car.at[0])).atan2(p[1] - car.at[1]) - car.heading);
        let steer = |front: f32| (front / s.lock.max(0.3)).clamp(-1.0, 1.0);
        match self.doing {
            Doing::Driving => {
                // (the same place a lap later begins again)
                if (s.along - self.along).abs() > ELSEWHERE {
                    self.tries = 0;
                    self.wedged = false;
                }
                if self.still < if self.rolled { STUCK } else { PULLING_AWAY } {
                    self.waited &= self.still > 0.0;
                    return (None, None);
                }
                if s.room < 2.0 {
                    let first = !std::mem::replace(&mut self.waited, true);
                    return (None, first.then_some(Word::Waits));
                }
                self.tries += 1;
                // (neither back nor forward: a second go at it changes nothing)
                if self.tries > TRIES || (self.wedged && self.tries > 1) {
                    return (None, Some(Word::GaveUp));
                }
                (self.along, self.beside) = (s.along, s.path.at(s.along));
                self.doing = Doing::Back(0.0, car.at);
                (Some(Hands::default()), Some(Word::Stuck(self.tries)))
            }
            Doing::Back(t, from) => {
                let t = t + dt;
                let gone = (car.at[0] - from[0]).hypot(car.at[1] - from[1]);
                let enough = gone >= BACK[(self.tries.clamp(1, TRIES) - 1) as usize].min(s.room + gone - 1.0);
                let wedged = gone < WEDGED.0 && t > WEDGED.1;
                if enough || wedged || t > BACK_TIME {
                    self.wedged = wedged;
                    self.doing = Doing::Over(0.0);
                    self.still = 0.0;
                    return (Some(Hands { hand: 1.0, ..Hands::default() }), Some(Word::Backed(gone, t)));
                }
                self.doing = Doing::Back(t, from);
                // The nose goes to the line beside where it got stuck, so that it passes what it hit on the line's side;
                // on the line already, along it. Backing up, the wheels turn the other way for that.
                let nose = if s.off > 1.5 { to(self.beside) } else { turn(s.path.heading(self.along) - car.heading) };
                let gas = -(0.35 * (BACKWARDS + car.forward)).clamp(0.0, 0.8);
                (Some(Hands { left: steer(-(1.5 * nose).clamp(-0.6, 0.6)), gas, ..Hands::default() }), None)
            }
            Doing::Over(t) => {
                let t = t + dt;
                // (still rolling back: the handbrake first; the foot brake is also what backs a standing car up)
                if car.forward < -0.4 && t < 1.5 {
                    self.doing = Doing::Over(t);
                    self.still = 0.0;
                    return (Some(Hands { hand: 1.0, ..Hands::default() }), None);
                }
                let along = turn(s.path.heading(s.along) - car.heading).abs();
                let there = s.off < 1.2 && along < 0.45 && car.forward > 1.5;
                if there || t > OVER_TIME {
                    self.doing = Doing::Driving;
                    self.still = 0.0;
                    return (None, Some(Word::Over(there, t)));
                }
                if self.still > STUCK {
                    // again, further back
                    self.doing = Doing::Driving;
                    return (Some(Hands::default()), None);
                }
                self.doing = Doing::Over(t);
                let aim = s.path.at(s.along + 5.0);
                let far = (aim[0] - car.at[0]).hypot(aim[1] - car.at[1]).max(2.0);
                let front = (2.0 * WHEELBASE * to(aim).clamp(-1.57, 1.57).sin()).atan2(far);
                let gas = (0.25 * (OVER - car.forward) + 0.1).clamp(0.0, 0.7);
                (Some(Hands { left: steer(front), gas, ..Hands::default() }), None)
            }
        }
    }

    /// Put back on the route, or on another one.
    pub fn restart(&mut self) {
        *self = Unstuck::default();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tandem::{Point, Route};

    const LOCK: f32 = 1.17;

    /// A car that rolls where its wheels point, forward and back, and posts it cannot pass.
    struct World {
        path: Path,
        car: Car,
        along: f32,
        posts: Vec<[f32; 2]>,
        /// The gas backs it up.
        reverse: bool,
    }
    impl World {
        /// A straight line along +y, the car `left` metres beside it at 30 m, pointed `heading`.
        fn new(left: f32, heading: f32, posts: &[[f32; 2]]) -> World {
            let points = (0..60).map(|i| Point { at: [0.0, i as f32 * 2.0, 0.0], speed: 15.0, ..Point::default() }).collect();
            let path = Path::new(&Route { points, front_left: true, ..Route::default() }).unwrap();
            World { path, car: Car { at: [-left, 30.0, 0.0], heading, ..Car::default() }, along: 30.0, posts: posts.to_vec(), reverse: true }
        }
        fn go(&mut self, h: &Hands, dt: f32) {
            let push = if h.gas < 0.0 && !self.reverse { 0.0 } else { 6.0 * h.gas };
            let c = &mut self.car;
            c.forward += dt * (push - 0.3 * c.forward - 6.0 * h.hand * c.forward.clamp(-1.0, 1.0));
            let yaw = c.forward * (h.left * LOCK).tan() / WHEELBASE;
            let (heading, at) = (c.heading + yaw * dt, c.at);
            let next = [at[0] - heading.sin() * c.forward * dt, at[1] + heading.cos() * c.forward * dt, 0.0];
            // the car as three circles along its middle
            let hits = |at: P3, heading: f32| {
                self.posts.iter().any(|p| [-1.5f32, 0.0, 1.5].iter().any(|k| (at[0] - heading.sin() * k - p[0]).hypot(at[1] + heading.cos() * k - p[1]) < 0.9))
            };
            if hits(next, heading) {
                c.forward = 0.0;
            } else {
                (c.at, c.heading, c.yaw) = (next, heading, yaw);
            }
        }
        /// Until it is free, gives up, or `seconds` are over; without help it holds the gas straight on.
        fn run(&mut self, u: &mut Unstuck, seconds: f32, room: f32) -> Vec<Word> {
            let mut words = Vec::new();
            for _ in 0..(seconds * 40.0) as usize {
                let car = self.car;
                let (h, w) = u.step(&Spot { path: &self.path, along: self.along, off: car.at[0].abs(), car: &car, lock: LOCK, room }, 0.025);
                match w {
                    Some(Word::Stuck(_)) => self.along -= 10.0,
                    Some(Word::GaveUp | Word::Over(true, _)) => {
                        words.extend(w);
                        break;
                    }
                    _ => {}
                }
                words.extend(w);
                if u.busy() {
                    self.along = self.along.max(car.at[1].min(self.along + 0.5));
                }
                self.go(&h.unwrap_or(Hands { gas: 1.0, ..Hands::default() }), 0.025);
            }
            words
        }
    }

    /// In game 2026-12-27 (0.44.4) it stood on full gas against something 4 m beside his line, pointed 28 degrees towards
    /// the line, until the game was closed: "too close to something they can get stuck on".
    #[test]
    fn stuck_beside_the_line_it_backs_up_and_goes_round_on_the_line() {
        for side in [1.0f32, -1.0] {
            for degrees in [-30.0f32, 0.0, 15.0, 28.0, 45.0] {
                // (positive: pointed towards the line; the post right in front of the nose)
                let heading = -side * degrees.to_radians();
                let at = [-4.0 * side, 30.0];
                let post = [at[0] - heading.sin() * 2.45, at[1] + heading.cos() * 2.45];
                let mut w = World::new(4.0 * side, heading, &[post]);
                let mut u = Unstuck { rolled: true, ..Unstuck::default() };
                let words = w.run(&mut u, 40.0, f32::INFINITY);
                assert_eq!(words[0], Word::Stuck(1));
                assert!(matches!(words[1], Word::Backed(m, s) if m > 4.0 && s < 4.0), "{side} {degrees}: {words:?}");
                assert!(matches!(words.last(), Some(Word::Over(true, _))), "{side} {degrees}: {words:?}");
                assert!(w.car.at[0].abs() < 1.2 && w.car.heading.abs() < 0.5 && !u.busy(), "{side} {degrees}: {:?}", w.car);
            }
        }
    }

    #[test]
    fn it_does_not_back_up_while_it_pulls_away_or_drives() {
        let mut u = Unstuck::default();
        let mut w = World::new(0.0, 0.0, &[]);
        // two seconds to get going, then a slow corner
        for k in 0..400 {
            w.car.forward = if k < 80 { 0.3 } else if (200..240).contains(&k) { 0.8 } else { 6.0 };
            let car = w.car;
            assert_eq!(u.step(&Spot { path: &w.path, along: 30.0, off: 0.0, car: &car, lock: LOCK, room: f32::INFINITY }, 0.025), (None, None), "{k}");
        }
    }

    #[test]
    fn a_car_that_cannot_be_freed_is_given_up() {
        // no reverse in this one
        let mut w = World::new(4.0, 0.0, &[[-4.0, 32.45]]);
        w.reverse = false;
        let mut u = Unstuck { rolled: true, ..Unstuck::default() };
        let words = w.run(&mut u, 90.0, f32::INFINITY);
        assert_eq!(words.last(), Some(&Word::GaveUp), "{words:?}");
        assert!(words.iter().any(|w| matches!(w, Word::Backed(m, _) if *m < 0.5)));
        u.restart();
        assert!(!u.busy());
    }

    /// In game 2026-12-27 (0.54.0) it drove into a semi trailer: no way back or forward, but it pushed for nine seconds and
    /// was on its second try when its driver was gone.
    #[test]
    fn wedged_in_a_trailer_it_gives_up_after_one_try_both_ways() {
        let mut w = World::new(4.0, 0.0, &[[-4.0, 32.45], [-4.0, 27.55]]);
        let mut u = Unstuck { rolled: true, ..Unstuck::default() };
        let words = w.run(&mut u, 7.0, f32::INFINITY);
        assert_eq!(words.len(), 3, "within seven seconds: {words:?}");
        assert!(matches!(words[..], [Word::Stuck(1), Word::Backed(..), Word::GaveUp]), "{words:?}");
    }

    #[test]
    fn it_never_backs_into_you() {
        let mut w = World::new(4.0, 0.0, &[[-4.0, 32.45]]);
        let mut u = Unstuck { rolled: true, ..Unstuck::default() };
        assert_eq!(w.run(&mut u, 5.0, 0.5), vec![Word::Waits], "once, not every update");
        assert!(!u.busy() && w.car.at[1] > 29.5);
        // you move off: it goes
        assert_eq!(w.run(&mut u, 30.0, f32::INFINITY)[0], Word::Stuck(1));
        // and with a little room it uses only that
        let mut w = World::new(4.0, 0.0, &[[-4.0, 32.45]]);
        let (mut u, from) = (Unstuck { rolled: true, ..Unstuck::default() }, 30.0f32);
        let mut least = from;
        for _ in 0..400 {
            let car = w.car;
            let room = car.at[1] - (from - 3.0);
            let (h, _) = u.step(&Spot { path: &w.path, along: 30.0, off: 4.0, car: &car, lock: LOCK, room }, 0.025);
            w.go(&h.unwrap_or(Hands { gas: 1.0, ..Hands::default() }), 0.025);
            least = least.min(w.car.at[1]);
        }
        assert!((from - 3.0..from - 1.0).contains(&least), "{least}");
    }
}
