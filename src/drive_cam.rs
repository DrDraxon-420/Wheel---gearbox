//! Where the driver looks: the drift camera (outside) and the moving first person. Plain and tested; `native::camera`
//! and `native::first_person` feed it and put the result into the game's camera.
//!
//! Both look from the car's nose toward where it is really going (the car's own velocity, not the wheel's angle), and a
//! little into the corner. Angles are radians, positive to the left; sideways speed is positive to the right, as the
//! game gives it.

use std::f32::consts::{PI, TAU};

/// What the car does now, in its own frame (m/s, m/s, rad/s with left positive).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Motion {
    pub forward: f32,
    pub side: f32,
    pub yaw: f32,
}

/// How one camera looks.
#[derive(Clone, Copy, Debug)]
pub struct Look {
    /// The share of the slide angle it turns by (1 = right along the way the car goes).
    pub slide: f32,
    /// It looks where the nose will point this much later (s), at most `corner_max`.
    pub ahead: f32,
    pub corner_max: f32,
    /// The furthest it turns from the nose.
    pub max: f32,
}

const DEG: f32 = PI / 180.0;

/// The outside camera, with the menu's share (0..1).
pub fn outside_look(share: f32) -> Look {
    Look { slide: share, ahead: 0.25, corner_max: 12.0 * DEG, max: 55.0 * DEG }
}

/// The head in first person: less than outside, because the car's own window frame has to stay in view.
pub const HEAD: Look = Look { slide: 0.55, ahead: 0.3, corner_max: 12.0 * DEG, max: 32.0 * DEG };

pub fn wrap(a: f32) -> f32 {
    let r = (a + PI).rem_euclid(TAU) - PI;
    if r.is_finite() { r } else { 0.0 }
}

fn smooth(from: f32, to: f32, x: f32) -> f32 {
    let t = ((x - from) / (to - from)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// The share of the way to a target covered in `dt`, for a time constant `tau` (the same at any frame rate).
fn ease(dt: f32, tau: f32) -> f32 {
    1.0 - (-dt / tau).exp()
}

/// The angle from the car's nose to look at. Nothing at walking pace, in reverse or once the car has spun.
pub fn look(m: Motion, l: &Look) -> f32 {
    if ![m.forward, m.side, m.yaw].iter().all(|v| v.is_finite()) {
        return 0.0;
    }
    let slide = m.side.atan2(m.forward);
    let rolling = smooth(4.0, 10.0, m.forward.hypot(m.side));
    let not_spun = 1.0 - smooth(75.0 * DEG, 110.0 * DEG, slide.abs());
    let into = (m.yaw * l.ahead).clamp(-l.corner_max, l.corner_max);
    (rolling * not_spun * (into - slide * l.slide)).clamp(-l.max, l.max)
}

/// The outside camera's heading, kept from frame to frame.
#[derive(Clone, Copy, Debug, Default)]
pub struct Outside {
    last: Option<f32>,
    aside: bool,
    /// What a hand turned the view by lately (rad), and for how long the view has rested since (s); `None`: no hand yet.
    pull: f32,
    rested: Option<f32>,
}

impl Outside {
    pub const NEW: Outside = Outside { last: None, aside: false, pull: 0.0, rested: None };
    /// How quickly it swings (s), and at most (rad/s).
    const TAU: f32 = 0.28;
    const FASTEST: f32 = 2.8;
    /// The game turned the camera away by itself (look behind): this far from where we left it, and looking this far
    /// from the nose.
    const JUMP: f32 = 45.0 * DEG;
    const BEHIND: f32 = 100.0 * DEG;
    /// A hand is on the view: it is this far from where it was left, small moves of the last moments counted together.
    /// Without one it is found where it was left, to a hundredth of a degree.
    const HAND: f32 = 0.4 * DEG;
    const HAND_TAU: f32 = 0.3;
    /// The view stays where the hand left it this long (s), and then takes this long to come back at full speed.
    pub const REST: f32 = 1.5;
    const RETURN: f32 = 1.5;

    /// The mouse or the game has the camera: the next step starts from where it is then.
    pub fn let_go(&mut self) {
        *self = Self::NEW;
    }

    /// The new heading, from the camera's (`now`), the car's, and the angle to look at from its nose. `None` leaves the
    /// camera to the game. `hand`: the game itself says that somebody looks around; a loader that turns the view past
    /// the game's controls is noticed by the view not being where it was left.
    pub fn step(&mut self, now: f32, car: f32, look: f32, dt: f32, hand: bool) -> Option<f32> {
        if ![now, car, look, dt].iter().all(|v| v.is_finite()) {
            self.let_go();
            return None;
        }
        let behind = wrap(now - car).abs() > Self::BEHIND;
        self.aside = behind && (self.aside || self.last.is_some_and(|l| wrap(now - l).abs() > Self::JUMP));
        if self.aside {
            self.last = None;
            return None;
        }
        let from = self.last.unwrap_or(now);
        let dt = dt.clamp(0.0, 0.1);
        let moved = wrap(now - from);
        self.pull = self.pull * (1.0 - ease(dt, Self::HAND_TAU)) + moved;
        if hand || self.pull.abs() > Self::HAND {
            self.pull = 0.0;
            self.rested = Some(0.0);
        } else if let Some(r) = self.rested.as_mut() {
            *r += dt;
        }
        if self.free() {
            // where the hand has it, to the last count
            self.last = Some(now);
            return Some(now);
        }
        let back = match self.rested {
            Some(r) if r < Self::REST + Self::RETURN => smooth(Self::REST, Self::REST + Self::RETURN, r),
            _ => {
                self.rested = None;
                1.0
            }
        };
        let most = Self::FASTEST * dt * back;
        let new = wrap(from + (wrap(car + look - from) * ease(dt, Self::TAU) * back).clamp(-most, most));
        self.last = Some(new);
        Some(new)
    }

    /// The view is the hand's: moved lately, and not rested long enough.
    pub fn free(&self) -> bool {
        self.rested.is_some_and(|r| r < Self::REST)
    }
}

/// The head's place against the game's own first person camera.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Head {
    /// Looking left, and leaning to the left (rad).
    pub turn: f32,
    pub lean: f32,
    /// Forward and to the right (m).
    pub fore: f32,
    pub side: f32,
}

impl Head {
    fn small(&self) -> bool {
        self.turn.abs() < 1e-4 && self.lean.abs() < 1e-4 && self.fore.abs() < 1e-4 && self.side.abs() < 1e-4
    }
}

/// The driver's head: turns into corners and slides, leans with the turn, and moves a little when the car brakes, pulls
/// or corners.
#[derive(Clone, Copy, Debug, Default)]
pub struct Driver {
    at: Head,
    /// The last forward speed and when it was read (ms), and the push from it (m/s², forward positive).
    speed: Option<(f32, u64)>,
    push: f32,
}

impl Driver {
    pub const NEW: Driver = Driver { at: Head { turn: 0.0, lean: 0.0, fore: 0.0, side: 0.0 }, speed: None, push: 0.0 };
    const G: f32 = 9.81;
    const TURN_TAU: f32 = 0.18;
    const BODY_TAU: f32 = 0.22;

    /// The car's push along its length, from two readings of its speed. A turning car changes its forward speed without
    /// a push: that part is taken out.
    fn pushed(&mut self, m: Motion, read_at: u64) {
        match self.speed {
            Some((_, at)) if read_at == at => return,
            Some((was, at)) if read_at > at && read_at - at <= 200 => {
                let dt = (read_at - at) as f32 / 1000.0;
                let a = ((m.forward - was) / dt + m.yaw * m.side).clamp(-15.0, 15.0);
                self.push += (a - self.push) * ease(dt, 0.12);
            }
            _ => self.push = 0.0,
        }
        self.speed = Some((m.forward, read_at));
    }

    /// One frame. `strength` 1 = as designed; 0 brings the head back to the game's own place, smoothly. `None` once it is
    /// there: nothing to do.
    pub fn step(&mut self, m: Motion, read_at: u64, strength: f32, dt: f32) -> Option<Head> {
        let sane = [m.forward, m.side, m.yaw, strength, dt].iter().all(|v| v.is_finite());
        let (m, strength) = if sane { (m, strength.clamp(0.0, 1.5)) } else { (Motion::default(), 0.0) };
        let dt = if dt.is_finite() { dt.clamp(0.0, 0.1) } else { 0.0 };
        self.pushed(m, read_at);
        let across = (m.yaw * m.forward / Self::G).clamp(-1.2, 1.2); // g, to the left in a left turn
        let along = (self.push / Self::G).clamp(-1.2, 1.2);
        let want = Head {
            turn: (look(m, &HEAD) * strength).clamp(-HEAD.max, HEAD.max),
            lean: across * 3.0 * DEG * strength,
            fore: -along * 0.03 * strength,
            side: across * 0.022 * strength,
        };
        let (t, b) = (ease(dt, Self::TURN_TAU), ease(dt, Self::BODY_TAU));
        self.at.turn += (want.turn - self.at.turn) * t;
        self.at.lean += (want.lean - self.at.lean) * b;
        self.at.fore += (want.fore - self.at.fore) * b;
        self.at.side += (want.side - self.at.side) * b;
        if strength == 0.0 && self.at.small() {
            self.at = Head::default();
            return None;
        }
        Some(self.at)
    }
}

pub type V3 = [f32; 3];

fn dot(a: V3, b: V3) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
fn cross(a: V3, b: V3) -> V3 {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}
/// `v` turned about the unit vector `axis`, counter-clockwise seen from its tip.
fn turned(v: V3, axis: V3, angle: f32) -> V3 {
    let (s, c) = angle.sin_cos();
    let (x, d) = (cross(axis, v), dot(axis, v) * (1.0 - c));
    std::array::from_fn(|i| v[i] * c + x[i] * s + axis[i] * d)
}

/// A camera: right, forward, up, and where it stands.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Camera {
    pub right: V3,
    pub forward: V3,
    pub up: V3,
    pub at: V3,
}

impl Camera {
    /// Three unit vectors square to each other, right = forward x up, somewhere finite: else this is not a camera.
    pub fn sane(&self) -> bool {
        let unit = |v: V3| (dot(v, v) - 1.0).abs() < 0.01;
        let square = dot(self.forward, self.up).abs() < 0.01;
        let r = cross(self.forward, self.up);
        unit(self.right) && unit(self.forward) && unit(self.up) && square && dot(r, self.right) > 0.98 && self.at.iter().all(|v| v.is_finite())
    }

    /// How far it looks from the car's nose, over the car's own floor (rad, 0 to pi).
    pub fn off_nose(&self, car: &[V3; 3]) -> f32 {
        dot(self.forward, car[0]).atan2(dot(self.forward, car[1])).abs()
    }

    /// The camera with the head moved: turned about the car's own up, leaned about where it then looks.
    pub fn moved(&self, h: &Head, car_up: V3) -> Camera {
        let t = |v: V3| turned(v, car_up, h.turn);
        let (right, forward, up) = (t(self.right), t(self.forward), t(self.up));
        // leaning left brings the top of the head to the left: clockwise seen from where it looks to
        let l = |v: V3| turned(v, forward, -h.lean);
        let at = std::array::from_fn(|i| self.at[i] + self.forward[i] * h.fore + self.right[i] * h.side);
        Camera { right: l(right), forward, up: l(up), at }
    }
}

/// What the change camera button does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    /// Outside, with the drift camera or without.
    Outside { drift: bool },
    FirstPerson,
}

/// The next camera: normal, drift, first person (where it can be reached), and round.
pub fn next(in_first_person: bool, drift: bool, can_first_person: bool) -> Step {
    match (in_first_person, drift) {
        (true, _) => Step::Outside { drift: false },
        (false, false) => Step::Outside { drift: true },
        (false, true) if can_first_person => Step::FirstPerson,
        (false, true) => Step::Outside { drift: false },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn m(forward: f32, side: f32, yaw: f32) -> Motion {
        Motion { forward, side, yaw }
    }
    fn deg(r: f32) -> f32 {
        r / DEG
    }

    #[test]
    fn the_drift_camera_looks_where_the_car_goes_not_where_the_nose_points() {
        // a left-hand drift: the nose 40 degrees left of the way the car goes, so it slides to its right
        let (s, c) = (40.0 * DEG).sin_cos();
        let drift = m(18.0 * c, 18.0 * s, 0.0);
        assert!((deg(look(drift, &outside_look(1.0))) + 40.0).abs() < 0.1, "right along the way it goes");
        assert!((deg(look(drift, &outside_look(0.5))) + 20.0).abs() < 0.1);
        let other = m(18.0 * c, -18.0 * s, 0.0);
        assert!((look(other, &outside_look(1.0)) + look(drift, &outside_look(1.0))).abs() < 1e-5, "the same to the other side");
        // gripping through a left corner: a little into it
        let grip = deg(look(m(18.0, 0.0, 0.5), &outside_look(0.7)));
        assert!((5.0..12.1).contains(&grip), "{grip}");
    }

    #[test]
    fn a_spin_reverse_or_walking_pace_does_not_swing_the_camera() {
        let l = outside_look(1.0);
        assert_eq!(look(m(-8.0, 0.5, 0.3), &l), 0.0, "reverse");
        assert_eq!(look(m(-6.0, 8.0, 4.0), &l), 0.0, "spun past 90 degrees and on");
        assert_eq!(look(m(2.0, 2.0, 1.0), &l), 0.0, "parking");
        assert_eq!(look(m(f32::NAN, 0.0, 0.0), &l), 0.0);
        // no step anywhere from straight to spun
        let at = |d: f32| look(m(18.0 * (d * DEG).cos(), 18.0 * (d * DEG).sin(), 1.0), &l);
        for i in 0..1800 {
            let d = i as f32 / 10.0;
            assert!((at(d + 0.1) - at(d)).abs() < 1.0 * DEG, "at {d}");
        }
    }

    fn settle(o: &mut Outside, mut h: f32, car: f32, look: f32, dt: f32, secs: f32) -> f32 {
        for _ in 0..(secs / dt) as u32 {
            h = o.step(h, car, look, dt, false).unwrap();
        }
        h
    }

    #[test]
    fn the_camera_swings_the_same_at_any_frame_rate() {
        let at = |fps: f32| settle(&mut Outside::default(), 0.0, 0.0, 0.5, 1.0 / fps, 0.5);
        let (slow, fast) = (at(30.0), at(120.0));
        assert!((slow - fast).abs() < 1.0 * DEG, "{slow} {fast}");
        assert!(fast > 0.3 && fast < 0.5);
        assert!((settle(&mut Outside::default(), 0.0, 0.0, 0.5, 0.03, 4.0) - 0.5).abs() < 0.01);
    }

    #[test]
    fn it_goes_the_short_way_round_and_starts_where_the_camera_is() {
        let mut o = Outside::NEW;
        // the car heads just past south one way, the camera just past it the other
        let first = o.step(175.0 * DEG, -175.0 * DEG, 0.0, 0.03, false).unwrap();
        assert!(wrap(first - 175.0 * DEG) > 0.0 && wrap(first - 175.0 * DEG) < 5.0 * DEG, "a small step, across the seam");
        assert!((wrap(settle(&mut o, first, -175.0 * DEG, 0.0, 0.03, 4.0) + 175.0 * DEG)).abs() < 0.5 * DEG);
        // left pointing backwards by the mouse: it comes round, it does not jump
        let mut o = Outside::NEW;
        let first = o.step(PI - 0.1, 0.0, 0.0, 0.03, false).unwrap();
        assert!((first - (PI - 0.1)).abs() < 5.5 * DEG);
        assert!(settle(&mut o, first, 0.0, 0.0, 0.03, 4.0).abs() < 1.0 * DEG);
    }

    #[test]
    fn looking_behind_is_left_to_the_game() {
        let mut o = Outside::NEW;
        settle(&mut o, 0.0, 0.0, 0.0, 0.03, 0.5);
        assert_eq!(o.step(PI, 0.0, 0.0, 0.03, false), None, "the game turned it round");
        assert_eq!(o.step(PI - 0.1, 0.0, 0.0, 0.03, false), None, "and holds it there");
        assert!(o.step(0.05, 0.0, 0.0, 0.03, false).is_some(), "let go again");
        assert!(!o.free(), "and that was no hand: the drift camera goes on at once");
        // a spin turns the car, not the camera: that is no look behind
        let mut o = Outside::NEW;
        let mut h = settle(&mut o, 0.0, 0.0, 0.0, 0.03, 0.5);
        for i in 0..60 {
            h = o.step(h, i as f32 * 0.15, 0.0, 0.03, false).expect("follows through a spin");
        }
    }

    /// 0.66.1 with a loader that turns the view itself: the drift camera never let the mouse have it.
    #[test]
    fn the_mouse_gets_the_view_at_once_and_it_eases_back_after_a_rest() {
        for (fps, count) in [(30.0f32, 1.0f32), (60.0, 0.1), (120.0, 0.05)] {
            let dt = 1.0 / fps;
            let mut o = Outside::NEW;
            let mut h = settle(&mut o, 0.0, 0.0, -0.3, dt, 3.0);
            // the car slides on, the hand turns the view a little every frame
            let mut lost = 0.0;
            for _ in 0..(2.0 * fps) as u32 {
                let hand = h + count * DEG;
                h = o.step(hand, 0.0, -0.3, dt, false).unwrap();
                lost += (hand - h).abs();
            }
            assert!(o.free() && deg(lost) < 1.5, "{fps}: {} degrees of the hand lost", deg(lost));
            let left = h;
            for _ in 0..(1.4 * fps) as u32 {
                h = o.step(h, 0.0, -0.3, dt, false).unwrap();
            }
            assert_eq!(h, left, "it stays where the hand left it");
            // then back: gently, without a jump, and all the way
            let mut fastest = 0.0f32;
            for i in 0..(6.0 * fps) as u32 {
                let new = o.step(h, 0.0, -0.3, dt, false).unwrap();
                if (i as f32) < 0.3 * fps {
                    assert!(wrap(new - h).abs() / dt < 10.0 * DEG, "a gentle start");
                }
                fastest = fastest.max(wrap(new - h).abs() / dt);
                h = new;
            }
            assert!((h + 0.3).abs() < 0.01 && !o.free() && fastest < 2.9, "{h} {fastest}");
        }
    }

    #[test]
    fn a_hand_on_the_way_back_and_the_games_own_word_let_it_go_again() {
        let mut o = Outside::NEW;
        let mut h = settle(&mut o, 0.0, 0.0, 0.0, 0.03, 0.5);
        assert_eq!(o.step(1.0e-3, 0.0, 0.0, 0.03, true), Some(1.0e-3), "a stick the game knows of");
        h = o.step(h + 0.6, 0.0, 0.0, 0.03, false).unwrap();
        for _ in 0..70 {
            h = o.step(h, 0.0, 0.0, 0.03, false).unwrap();
        }
        assert!(!o.free() && h < 0.6, "on its way: {h}");
        let hand = h + 0.02;
        assert_eq!(o.step(hand, 0.0, 0.0, 0.03, false), Some(hand));
        assert!(o.free());
    }

    #[test]
    fn a_view_that_only_trembles_is_no_hand() {
        let mut o = Outside::NEW;
        let mut h = 0.0;
        for i in 0..2000 {
            h = o.step(h + if i % 2 == 0 { 0.05 * DEG } else { -0.05 * DEG }, i as f32 * 0.02, 0.0, 0.03, false).unwrap();
            assert!(!o.free(), "frame {i}");
        }
    }

    fn drive(d: &mut Driver, m: Motion, strength: f32, secs: f32) -> Option<Head> {
        let from = d.speed.map_or(1000, |s| s.1);
        let mut out = None;
        for i in 1..=(secs / 0.033) as u64 {
            out = d.step(m, from + i * 33, strength, 0.033);
        }
        out
    }

    #[test]
    fn the_head_turns_and_leans_into_a_left_corner() {
        let h = drive(&mut Driver::default(), m(15.0, 0.0, 0.4), 1.0, 2.0).unwrap();
        assert!(h.turn > 5.0 * DEG && h.turn < 12.1 * DEG, "looks left: {}", deg(h.turn));
        assert!(h.lean > 1.0 * DEG && h.lean < 4.0 * DEG, "leans left: {}", deg(h.lean));
        assert!(h.side > 0.005 && h.side < 0.03 && h.fore.abs() < 0.002);
        let r = drive(&mut Driver::default(), m(15.0, 0.0, -0.4), 1.0, 2.0).unwrap();
        assert!((r.turn + h.turn).abs() < 1e-4 && (r.lean + h.lean).abs() < 1e-4);
    }

    #[test]
    fn braking_moves_the_head_forward_and_gas_back() {
        let run = |a: f32| {
            let mut d = Driver::NEW;
            let mut h = Head::default();
            for i in 0..40u64 {
                h = d.step(m(30.0 + a * i as f32 * 0.033, 0.0, 0.0), 1000 + i * 33, 1.0, 0.033).unwrap();
            }
            h.fore
        };
        assert!((0.01..0.04).contains(&run(-8.0)), "{}", run(-8.0));
        assert!((-0.04..-0.01).contains(&run(6.0)), "{}", run(6.0));
    }

    #[test]
    fn switched_off_or_looking_round_the_head_goes_back_and_stays_out() {
        let mut d = Driver::NEW;
        assert_eq!(d.step(m(20.0, 0.0, 1.0), 1000, 0.0, 0.033), None, "off: the camera is not touched at all");
        drive(&mut d, m(15.0, 5.0, 0.5), 1.0, 2.0).unwrap();
        let first = d.step(m(15.0, 5.0, 0.5), 9000, 0.0, 0.033).unwrap();
        assert!(first.turn != 0.0, "no jump");
        assert_eq!(drive(&mut d, m(15.0, 5.0, 0.5), 0.0, 4.0), None);
        // broken readings do the same
        drive(&mut d, m(15.0, 5.0, 0.5), 1.0, 1.0).unwrap();
        assert_eq!(drive(&mut d, m(f32::NAN, 0.0, 0.0), 1.0, 4.0), None);
    }

    #[test]
    fn the_strongest_setting_keeps_the_road_in_view() {
        let mut d = Driver::NEW;
        let mut worst = Head::default();
        for i in 0..600u64 {
            let t = i as f32 * 0.033;
            let h = d.step(m(25.0 * (t * 2.0).cos(), 25.0 * (t * 2.0).sin(), 4.0 * (t * 3.0).sin()), 1000 + i * 33, 1.5, 0.033).unwrap();
            worst = Head { turn: worst.turn.max(h.turn.abs()), lean: worst.lean.max(h.lean.abs()), fore: worst.fore.max(h.fore.abs()), side: worst.side.max(h.side.abs()) };
        }
        assert!(worst.turn <= 32.1 * DEG && worst.lean <= 5.5 * DEG && worst.fore <= 0.06 && worst.side <= 0.041, "{worst:?}");
    }

    const FLAT: Camera = Camera { right: [1.0, 0.0, 0.0], forward: [0.0, 1.0, 0.0], up: [0.0, 0.0, 1.0], at: [10.0, 20.0, 30.0] };

    #[test]
    fn a_moved_camera_is_still_a_camera_and_turns_the_right_way() {
        let c = FLAT.moved(&Head { turn: 20.0 * DEG, lean: 4.0 * DEG, fore: 0.03, side: 0.02 }, [0.0, 0.0, 1.0]);
        assert!(c.sane(), "{c:?}");
        assert!(c.forward[0] < -0.3, "looks left");
        assert!(c.up[0] < 0.0, "the top of the head goes left");
        assert!((c.at[0] - 10.02).abs() < 1e-4 && (c.at[1] - 20.03).abs() < 1e-4);
        assert!(FLAT.sane());
        assert!(!Camera { up: [0.0, 1.0, 0.0], ..FLAT }.sane());
        assert!(!Camera { right: [-1.0, 0.0, 0.0], ..FLAT }.sane(), "mirrored");
        assert!(!Camera { at: [f32::NAN, 0.0, 0.0], ..FLAT }.sane());
        let same = FLAT.moved(&Head::default(), [0.0, 0.0, 1.0]);
        assert_eq!(same, FLAT);
    }

    #[test]
    fn looking_out_of_the_side_or_back_is_seen() {
        let car = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];
        assert!(FLAT.off_nose(&car) < 1e-6);
        let left = FLAT.moved(&Head { turn: 90.0 * DEG, ..Head::default() }, car[2]);
        assert!((left.off_nose(&car) - 90.0 * DEG).abs() < 1e-3);
        let back = FLAT.moved(&Head { turn: PI, ..Head::default() }, car[2]);
        assert!((back.off_nose(&car) - PI).abs() < 1e-3);
    }

    #[test]
    fn the_camera_button_goes_round() {
        assert_eq!(next(false, false, true), Step::Outside { drift: true });
        assert_eq!(next(false, true, true), Step::FirstPerson);
        assert_eq!(next(true, true, true), Step::Outside { drift: false });
        assert_eq!(next(true, false, true), Step::Outside { drift: false }, "first person by the loader's own key");
        assert_eq!(next(false, true, false), Step::Outside { drift: false }, "no first person to go to");
    }
}
