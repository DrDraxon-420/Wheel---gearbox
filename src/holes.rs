//! Holes in what the game's tyres say. The mod reads them on a thread of its own, about 125 times a second, while the game
//! works them out anew 60 times a second. A reading in the middle of that finds the force or the ground under the tyre
//! gone, and the next one has it back. DrDraxon's recording of 0.71.0 had 70 of them in 20 s, the hardest from 2.3 Nm to
//! nothing for 8 ms: that was his notchy wheel. Rows read on the game's own thread (partner-data.csv) have none.
//!
//! [`Keeper`] bridges them, [`Check`] looks at what the wheel is sent in the end, whatever a hole there comes from.

/// So many readings in a row are bridged, and never longer than this (seconds). A tyre that is still off the ground then is.
const MOST: u8 = 2;
const LONGEST: f32 = 0.030;

/// The numbers of a tyre that belong together.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Reading {
    pub contact: u32,
    pub load: f32,
    pub fy: f32,
    pub beside: [f32; 3],
    pub side_slip: f32,
    pub fwd_slip: f32,
}

impl Reading {
    /// Something `was` had is gone: the ground, the load or the sideways force (exactly 0, or not a number that can be).
    fn lost(&self, was: &Reading) -> bool {
        let gone = |now: f32, was: f32| was.is_finite() && was != 0.0 && (now == 0.0 || !now.is_finite());
        (was.contact > 0 && self.contact == 0) || gone(self.load, was.load) || gone(self.fy, was.fy)
    }
}

/// What became of a reading.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Was {
    Whole,
    Bridged,
    /// Gone for longer than a hole: it is so.
    Gone,
}

/// One tyre's.
#[derive(Clone, Copy, Debug, Default)]
pub struct Keeper {
    good: Option<Reading>,
    missed: u8,
    since: f32,
}

impl Keeper {
    /// `now` becomes the last whole reading while there is a hole. `dt` seconds since the last call.
    pub fn step(&mut self, dt: f32, now: &mut Reading) -> Was {
        self.since += dt;
        let lost = self.good.filter(|g| now.lost(g));
        if let Some(good) = lost.filter(|_| self.missed < MOST && self.since <= LONGEST) {
            self.missed += 1;
            *now = good;
            return Was::Bridged;
        }
        *self = Keeper { good: Some(*now), ..Default::default() };
        if lost.is_some() { Was::Gone } else { Was::Whole }
    }
}

/// For the log: rounds read, those with a bridged front tyre, the most sideways force kept in one (newtons, both fronts), and
/// the times a front tyre was gone for longer.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Tally {
    pub read: u32,
    pub bridged: u32,
    pub most: f32,
    pub gone: u32,
}

impl Tally {
    pub fn add(&mut self, fronts: [Was; 2], fy: f32) {
        self.read += 1;
        if fronts.contains(&Was::Bridged) {
            self.bridged += 1;
            self.most = self.most.max(fy.abs());
        }
        self.gone += u32::from(fronts.contains(&Was::Gone));
    }

    pub fn tell(&self) -> String {
        format!(
            "tyre readings: {} of {} found a front tyre empty while the game was working on it, all bridged (up to {:.0} N kept); {} times one was gone for longer and the force let go",
            self.bridged, self.read, self.most, self.gone
        )
    }
}

/// A force this strong (Nm) that falls under a quarter and is back to three quarters within so many rounds was a hole.
const FELT: f32 = 0.3;
const BACK: u8 = 3;

/// Whether the force the wheel is sent has holes.
#[derive(Clone, Copy, Debug, Default)]
pub struct Check {
    before: f32,
    away: u8,
    count: u32,
    hardest: f32,
}

impl Check {
    /// Every round, the force as sent, Nm.
    pub fn step(&mut self, nm: f32) {
        let share = if self.before == 0.0 { 1.0 } else { nm / self.before };
        if self.away == 0 && self.before.abs() >= FELT && share < 0.25 {
            self.away = 1;
        } else if self.away > 0 && share < 0.75 && self.away < BACK {
            self.away += 1;
        } else {
            if self.away > 0 && share >= 0.75 {
                self.count += 1;
                self.hardest = self.hardest.max(self.before.abs());
            }
            (self.before, self.away) = (nm, 0);
        }
    }

    /// The log's line, and it counts anew.
    pub fn take(&mut self) -> String {
        let (n, hardest) = (std::mem::take(&mut self.count), std::mem::take(&mut self.hardest));
        match n {
            0 => "force check: the force sent to the wheel never fell away and came back".into(),
            _ => format!("force check: the force sent to the wheel fell away and came back within {BACK} rounds {n} times, the hardest at {hardest:.2} Nm (a few come from thumps; many are a fault)"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DT: f32 = 0.008;
    const TYRE: Reading = Reading { contact: 1, load: 4860.0, fy: 4757.0, beside: [120.0, 0.0, 0.0], side_slip: 0.4, fwd_slip: 0.02 };

    fn run(readings: &[Reading]) -> (Vec<f32>, Vec<Was>) {
        let mut k = Keeper::default();
        readings.iter().map(|r| { let mut r = *r; let was = k.step(DT, &mut r); (r.fy, was) }).unzip()
    }

    #[test]
    fn the_force_does_not_drop_out_while_the_game_works_on_the_tyre() {
        // his recording, 3.759 s: 4757 N, 0, 4808 N; once with only the force gone, once with the ground gone too
        let after = Reading { fy: 4808.0, ..TYRE };
        for hole in [Reading { fy: 0.0, ..TYRE }, Reading { load: 0.0, ..TYRE }, Reading { fy: f32::NAN, ..TYRE }, Reading::default()] {
            let (fy, was) = run(&[TYRE, hole, after, hole, after]);
            assert_eq!(fy, [4757.0, 4757.0, 4808.0, 4808.0, 4808.0], "{hole:?}");
            assert_eq!(was, [Was::Whole, Was::Bridged, Was::Whole, Was::Bridged, Was::Whole]);
        }
        let mut k = Keeper::default();
        k.step(DT, &mut { TYRE });
        let mut r = Reading::default();
        k.step(DT, &mut r);
        assert_eq!(r, TYRE, "all that belongs together stays together");
    }

    #[test]
    fn a_wheel_in_the_air_still_goes_light() {
        let air = Reading::default();
        let (fy, was) = run(&[TYRE, air, air, air, air, TYRE]);
        assert_eq!(fy, [4757.0, 4757.0, 4757.0, 0.0, 0.0, 4757.0]);
        assert_eq!(was[3..], [Was::Gone, Was::Whole, Was::Whole]);
        // rounds that come late: by time, not only by count
        let mut k = Keeper::default();
        k.step(DT, &mut { TYRE });
        assert_eq!(k.step(0.1, &mut { air }), Was::Gone);
    }

    #[test]
    fn a_tyre_that_makes_no_force_is_left_alone() {
        let parked = Reading { fy: 0.0, ..TYRE };
        assert_eq!(run(&[parked, parked, TYRE, TYRE]).1, [Was::Whole; 4]);
        let unread = Reading { load: f32::NAN, ..TYRE };
        assert_eq!(run(&[unread, unread, Reading { fy: 0.0, ..unread }]).1, [Was::Whole, Was::Whole, Was::Bridged], "a load that is never read does not switch it off");
    }

    #[test]
    fn the_log_counts_the_holes() {
        let mut t = Tally::default();
        t.add([Was::Whole; 2], 5000.0);
        t.add([Was::Bridged, Was::Whole], -9100.0);
        t.add([Was::Gone, Was::Gone], 0.0);
        assert_eq!(t, Tally { read: 3, bridged: 1, most: 9100.0, gone: 1 });
        assert!(t.tell().starts_with("tyre readings: 1 of 3 found"), "{}", t.tell());
    }

    #[test]
    fn a_hole_in_the_force_sent_is_seen_wherever_it_comes_from() {
        let sees = |f: &[f32]| {
            let mut c = Check::default();
            f.iter().for_each(|v| c.step(*v));
            (c.count, c.hardest)
        };
        assert_eq!(sees(&[-2.29, -2.29, -0.03, -2.27, -2.3, -2.33, 0.01, -0.1, -2.32]), (2, 2.3299999));
        assert_eq!(sees(&[1.0, 0.0, 0.0, 0.0, 0.0, 1.0]), (0, 0.0), "that long is a force that went and came");
        assert_eq!(sees(&[1.0, 0.6, 0.2, -0.3, -0.9, -1.0]), (0, 0.0), "through the middle and on");
        assert_eq!(sees(&[0.1, 0.0, 0.1, 0.0, 0.1]), (0, 0.0), "too weak to feel");
        let mut c = Check::default();
        assert!(c.take().contains("never"));
        [2.0, 0.0, 2.0].iter().for_each(|v| c.step(*v));
        assert!(c.take().contains("1 times, the hardest at 2.00 Nm") && c.take().contains("never"));
    }
}
