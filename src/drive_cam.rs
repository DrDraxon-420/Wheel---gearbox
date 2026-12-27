//! Where the drift camera (outside) looks, and what the change camera button does. Plain and tested; `native::camera`
//! feeds it and puts the result into the game's camera, `native::first_person` switches the view.
//!
//! It looks from the car's nose toward where it is really going (the car's own velocity, not the wheel's angle), and a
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
}

impl Outside {
    pub const NEW: Outside = Outside { last: None, aside: false };
    /// How quickly it swings (s), and at most (rad/s).
    const TAU: f32 = 0.28;
    const FASTEST: f32 = 2.8;
    /// The game turned the camera away by itself (look behind): this far from where we left it, and looking this far
    /// from the nose.
    const JUMP: f32 = 45.0 * DEG;
    const BEHIND: f32 = 100.0 * DEG;

    /// The mouse or the game has the camera: the next step starts from where it is then.
    pub fn let_go(&mut self) {
        *self = Self::NEW;
    }

    /// The new heading, from the camera's (`now`), the car's, and the angle to look at from its nose. `None` leaves the
    /// camera to the game.
    pub fn step(&mut self, now: f32, car: f32, look: f32, dt: f32) -> Option<f32> {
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
        let most = Self::FASTEST * dt;
        let new = wrap(from + (wrap(car + look - from) * ease(dt, Self::TAU)).clamp(-most, most));
        self.last = Some(new);
        Some(new)
    }
}

pub type V3 = [f32; 3];

fn dot(a: V3, b: V3) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
fn cross(a: V3, b: V3) -> V3 {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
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
            h = o.step(h, car, look, dt).unwrap();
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
        let first = o.step(175.0 * DEG, -175.0 * DEG, 0.0, 0.03).unwrap();
        assert!(wrap(first - 175.0 * DEG) > 0.0 && wrap(first - 175.0 * DEG) < 5.0 * DEG, "a small step, across the seam");
        assert!((wrap(settle(&mut o, first, -175.0 * DEG, 0.0, 0.03, 4.0) + 175.0 * DEG)).abs() < 0.5 * DEG);
        // left pointing backwards by the mouse: it comes round, it does not jump
        let mut o = Outside::NEW;
        let first = o.step(PI - 0.1, 0.0, 0.0, 0.03).unwrap();
        assert!((first - (PI - 0.1)).abs() < 5.5 * DEG);
        assert!(settle(&mut o, first, 0.0, 0.0, 0.03, 4.0).abs() < 1.0 * DEG);
    }

    #[test]
    fn looking_behind_is_left_to_the_game() {
        let mut o = Outside::NEW;
        settle(&mut o, 0.0, 0.0, 0.0, 0.03, 0.5);
        assert_eq!(o.step(PI, 0.0, 0.0, 0.03), None, "the game turned it round");
        assert_eq!(o.step(PI - 0.1, 0.0, 0.0, 0.03), None, "and holds it there");
        assert!(o.step(0.05, 0.0, 0.0, 0.03).is_some(), "let go again");
        // a spin turns the car, not the camera: that is no look behind
        let mut o = Outside::NEW;
        let mut h = settle(&mut o, 0.0, 0.0, 0.0, 0.03, 0.5);
        for i in 0..60 {
            h = o.step(h, i as f32 * 0.15, 0.0, 0.03).expect("follows through a spin");
        }
    }

    const FLAT: Camera = Camera { right: [1.0, 0.0, 0.0], forward: [0.0, 1.0, 0.0], up: [0.0, 0.0, 1.0], at: [10.0, 20.0, 30.0] };

    #[test]
    fn what_is_not_a_camera_is_seen() {
        assert!(FLAT.sane());
        assert!(!Camera { up: [0.0, 1.0, 0.0], ..FLAT }.sane());
        assert!(!Camera { right: [-1.0, 0.0, 0.0], ..FLAT }.sane(), "mirrored");
        assert!(!Camera { at: [f32::NAN, 0.0, 0.0], ..FLAT }.sane());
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
