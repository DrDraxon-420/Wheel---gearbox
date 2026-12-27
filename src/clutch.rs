//! The clutch pedal as a clutch, not a switch: over a part of its travel (the bite) the wheels get a growing share of
//! the engine as the pedal comes up. Off by default; off, the pedal opens and closes the clutch at the bite point as
//! before. The engine never stalls.
//!
//! The share goes into the game's own gearbox state for a slipping clutch (`native::gearbox`). Its use for this was
//! found by kipavy (gta6-wheel) and gorys4121 (WheelFFB); the code is our own.

use crate::ffb::smoothstep;

/// Where the clutch bites: pressed less than the first (0 the pedal up, 1 on the floor) it holds fully, pressed more than
/// the second it is open. `bite` is the middle, `width` the part of the travel; moved to fit inside the pedal's travel.
pub fn zone(bite: f32, width: f32) -> (f32, f32) {
    let width = width.clamp(0.05, 0.9);
    let from = (bite - width / 2.0).clamp(0.05, 0.95 - width);
    (from, from + width)
}

/// The pedal, one reading at a time.
#[derive(Debug, Default)]
pub struct Pedal {
    down: bool,
}

impl Pedal {
    /// Whether the pedal counts as pressed (for shifting and for no drive at all), and the share of the engine the wheels
    /// get. `bite` is the setting Clutch bite point, `width` the bite's width, 0 for a clutch that is only on or off.
    pub fn step(&mut self, pedal: f32, bite: f32, width: f32) -> (bool, f32) {
        if width <= 0.0 {
            // In above the point + 0.1, out below it - 0.1: a pedal hovering there must not chatter.
            self.down = if self.down { pedal > bite - 0.1 } else { pedal > bite + 0.1 };
            return (self.down, 1.0);
        }
        // Pressed through the bite before a gear counts as shifted with the clutch, and out again as the bite begins, so the
        // new gear is in before the wheels get anything.
        let (from, to) = zone(bite, width);
        self.down = if self.down { pedal > to - 0.03 } else { pedal >= to };
        (self.down, 1.0 - smoothstep(from, to, pedal))
    }
}

/// One look at a clutch in use.
#[derive(Clone, Copy, Debug, Default)]
pub struct Look {
    pub share: f32,
    pub down: bool,
    pub rpm: u32,
    /// m/s, forward.
    pub speed: f32,
}

/// Tells how each release went, for the log: the only place that shows what the revs and the car do in the bite.
#[derive(Debug, Default)]
pub struct Releases {
    /// The last look with the pedal pressed through, and the seconds in the bite since.
    from: Option<(Look, f32)>,
}

impl Releases {
    pub fn step(&mut self, dt: f32, l: Look) -> Option<String> {
        if l.down {
            self.from = Some((l, 0.0));
            return None;
        }
        let (start, bite) = self.from.as_mut()?;
        *bite += dt;
        if l.share < 1.0 {
            return None;
        }
        let line = format!(
            "gradual clutch: released through the bite in {bite:.2} s; revs {} to {} rpm, speed {:.0} to {:.0} mph",
            start.rpm,
            l.rpm,
            start.speed * 2.237,
            l.speed * 2.237
        );
        self.from = None;
        Some(line)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_share_grows_as_the_pedal_comes_up() {
        let mut p = Pedal::default();
        assert_eq!(p.step(0.0, 0.5, 0.3), (false, 1.0));
        assert_eq!(p.step(1.0, 0.5, 0.3), (true, 0.0));
        let mut last = 0.0;
        for k in (0..=100).rev() {
            let (down, share) = p.step(k as f32 / 100.0, 0.5, 0.3);
            assert!(share >= last && share - last < 0.06, "{k}: {last} to {share}");
            assert!(!down || share < 0.05, "still pressed for the gears at a share of {share}");
            last = share;
        }
        assert_eq!(last, 1.0);
        assert!((p.step(0.5, 0.5, 0.3).1 - 0.5).abs() < 0.001, "half at the bite point");
    }

    #[test]
    fn the_new_gear_is_in_before_the_wheels_get_anything() {
        let mut p = Pedal::default();
        p.step(1.0, 0.5, 0.3);
        let out = (0..=100).rev().map(|k| p.step(k as f32 / 100.0, 0.5, 0.3)).find(|s| !s.0).unwrap();
        assert!(out.1 < 0.05, "{}", out.1);
    }

    #[test]
    fn the_bite_stays_inside_the_pedals_travel() {
        for bite in [0.1, 0.5, 0.9] {
            for width in [0.1, 0.3, 0.8] {
                let (from, to) = zone(bite, width);
                assert!(from >= 0.049 && to <= 0.951 && (to - from - width).abs() < 0.001, "{bite} {width}: {from} {to}");
                let mut p = Pedal::default();
                assert_eq!(p.step(0.0, bite, width), (false, 1.0), "a pedal at rest holds fully");
                assert_eq!(p.step(1.0, bite, width), (true, 0.0), "on the floor it is open");
            }
        }
    }

    #[test]
    fn switched_off_the_clutch_is_the_switch_it_was() {
        let mut p = Pedal::default();
        for (pedal, down) in [(0.0, false), (0.55, false), (0.61, true), (0.5, true), (0.41, true), (0.39, false), (0.55, false)] {
            assert_eq!(p.step(pedal, 0.5, 0.0), (down, 1.0), "{pedal}");
        }
    }

    #[test]
    fn a_release_is_told_once_and_a_tap_in_the_bite_is_not() {
        let mut r = Releases::default();
        let look = |share, down, rpm, speed| Look { share, down, rpm, speed };
        assert!(r.step(0.01, look(1.0, false, 3000, 10.0)).is_none());
        assert!(r.step(0.01, look(0.6, false, 3000, 10.0)).is_none(), "only into the bite and back");
        assert!(r.step(0.01, look(1.0, false, 3000, 10.0)).is_none());
        assert!(r.step(0.01, look(0.0, true, 6000, 1.0)).is_none());
        for k in 1..50 {
            assert!(r.step(0.01, look(k as f32 / 50.0, false, 5000, 2.0)).is_none());
        }
        let line = r.step(0.01, look(1.0, false, 3500, 5.0)).unwrap();
        assert_eq!(line, "gradual clutch: released through the bite in 0.50 s; revs 6000 to 3500 rpm, speed 2 to 11 mph");
        assert!(r.step(0.01, look(1.0, false, 3500, 5.0)).is_none());
    }
}
