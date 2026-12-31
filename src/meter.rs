//! The force meter on the gauges: how hard the wheel pushes now, a mark for the hardest push of the last seconds to each
//! side, and whether it hit the limit a moment ago. Worked out on the device thread for every force that is sent (125 a
//! second): the gauge is drawn 30 times a second and would miss a quick hit.

/// What a gauge shows. Shares of the wheel's full force.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Shown {
    /// -1..1, right +.
    pub force: f32,
    /// The hardest lately, to the left and to the right, 0..1.
    pub most: [f32; 2],
    /// At the limit now or less than [`HOLD`] ago.
    pub limit: bool,
}

/// From here on it is the limit.
pub const FULL: f32 = 0.98;
/// Seconds the red stays, seconds a mark stays, and how fast it goes back after that (shares a second).
pub const HOLD: f32 = 1.0;
const MARK: f32 = 4.0;
const BACK: f32 = 0.6;

#[derive(Clone, Copy, Debug, Default)]
pub struct Meter {
    shown: Shown,
    /// Seconds since each mark was set, and since the limit.
    since: [f32; 2],
    red_for: f32,
}

impl Meter {
    /// One round. `force` as it goes to the wheel; `cut` when the steering force was cut off at its own limit before that
    /// (with Overall strength under 100% the wheel never gets to its end, but the detail is gone all the same); `stop` while
    /// the rim leans on the soft lock: that wall is meant to be hard.
    pub fn step(&mut self, dt: f32, force: f32, cut: bool, stop: bool) -> Shown {
        let dt = dt.clamp(0.0, 0.25);
        let force = if force.is_finite() { force.clamp(-1.0, 1.0) } else { 0.0 };
        self.shown.force = force;
        for (side, push) in [-force, force].into_iter().enumerate() {
            let push = if stop { 0.0 } else { push.max(0.0) };
            let (mark, since) = (&mut self.shown.most[side], &mut self.since[side]);
            *since += dt;
            if *since > MARK {
                *mark = (*mark - BACK * dt).max(0.0);
            }
            if push >= *mark {
                (*mark, *since) = (push, 0.0);
            }
        }
        self.red_for = (self.red_for - dt).max(0.0);
        if !stop && (cut || force.abs() >= FULL) {
            self.red_for = HOLD;
        }
        self.shown.limit = self.red_for > 0.0;
        self.shown
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DT: f32 = 0.008;

    fn run(m: &mut Meter, secs: f32, force: f32) -> Shown {
        (0..(secs / DT) as usize).fold(Shown::default(), |_, _| m.step(DT, force, false, false))
    }

    #[test]
    fn a_hit_of_one_round_is_still_seen_when_the_gauge_draws() {
        let mut m = Meter::default();
        assert!(!run(&mut m, 1.0, 0.4).limit);
        assert!(m.step(DT, -1.0, false, false).limit);
        let after = run(&mut m, 0.8, 0.1);
        assert!(after.limit && after.most[0] == 1.0, "{after:?}");
        assert!(!run(&mut m, 0.4, 0.1).limit, "a second later it is over");
    }

    #[test]
    fn a_mark_stays_for_seconds_on_its_own_side_and_then_goes_back() {
        let mut m = Meter::default();
        run(&mut m, 0.1, 0.7);
        let s = run(&mut m, 3.0, -0.2);
        assert_eq!((s.most, s.force), ([0.2, 0.7], -0.2));
        let s = run(&mut m, 3.0, 0.1);
        assert!((s.most[1] - 0.1).abs() < 0.01, "{s:?}");
    }

    #[test]
    fn the_limit_counts_with_overall_strength_turned_down_and_the_soft_lock_does_not() {
        let mut m = Meter::default();
        assert!(m.step(DT, 0.5, true, false).limit);
        let mut m = Meter::default();
        let s = m.step(DT, -1.0, false, true);
        assert!(!s.limit && s.most == [0.0; 2], "{s:?}");
        assert_eq!(m.step(DT, f32::NAN, false, false).force, 0.0);
    }
}
