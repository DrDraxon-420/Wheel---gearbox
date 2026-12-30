//! What the game sends to the controller's two motors, told in the log: when, how strong, and what the car did then. Only
//! looked at, never changed. Plain and tested; the looking is `native::rumble`.

/// What was going on at the moment of a reading.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Scene {
    /// The wheel drives a car.
    pub wheel: bool,
    pub mps: f32,
    /// Share of the top revs.
    pub revs: f32,
    /// A real controller answers.
    pub pad: bool,
}

/// Quiet this long ends a rumble (seconds).
const GAP: f32 = 0.3;
/// Below this share a motor counts as still.
const STILL: f32 = 0.01;
/// This many rumbles are told one by one; after that only the summary.
const TOLD: u32 = 60;

#[derive(Debug, Default)]
pub struct Watch {
    /// The rumble going on: how long, how long quiet, the strongest of each motor, and the scene it began in.
    going: Option<(f32, f32, [f32; 2], Scene)>,
    count: u32,
    // --- since the last summary, only while the wheel drives
    secs: f32,
    pad_secs: f32,
    rumbled: f32,
    most: [f32; 2],
    /// Low and high revs: the motors' strength added up, and the seconds.
    by_revs: [(f32, f32); 2],
}

impl Watch {
    /// One reading: the motors (strong, weak), 0..1. Answers a line when a rumble has ended.
    pub fn step(&mut self, dt: f32, motors: [f32; 2], scene: Scene) -> Option<String> {
        let on = motors[0].max(motors[1]) > STILL;
        if scene.wheel {
            self.secs += dt;
            self.pad_secs += if scene.pad { dt } else { 0.0 };
            self.rumbled += if on { dt } else { 0.0 };
            for (most, m) in self.most.iter_mut().zip(motors) {
                *most = most.max(m);
            }
            let bin = if scene.revs > 0.7 { Some(1) } else if scene.revs > 0.05 && scene.revs < 0.35 { Some(0) } else { None };
            if let Some(b) = bin {
                self.by_revs[b].0 += motors[0].max(motors[1]) * dt;
                self.by_revs[b].1 += dt;
            }
        }
        match (&mut self.going, on) {
            (None, false) => return None,
            (None, true) => self.going = Some((dt, 0.0, motors, scene)),
            (Some(g), true) => {
                g.0 += g.1 + dt;
                g.1 = 0.0;
                g.2 = [g.2[0].max(motors[0]), g.2[1].max(motors[1])];
            }
            (Some(g), false) => g.1 += dt,
        }
        let (secs, quiet, most, began) = self.going?;
        if quiet < GAP {
            return None;
        }
        self.going = None;
        self.count += 1;
        (self.count <= TOLD).then(|| {
            format!(
                "rumble {} from the game: {secs:.2} s, strong motor up to {:.0}%, weak motor up to {:.0}%; it began {} at {:.0} mph, revs {:.0}%{}",
                self.count,
                most[0] * 100.0,
                most[1] * 100.0,
                if began.wheel { "with the wheel driving" } else { "without the wheel driving" },
                began.mps.abs() * 2.237,
                began.revs * 100.0,
                if self.count == TOLD { " (the rest only in the summary)" } else { "" }
            )
        })
    }

    /// The summary since the last one; `calls` is how often the motors were set. None without the wheel driving.
    pub fn summary(&mut self, calls: u64) -> Option<String> {
        let w = std::mem::take(self);
        (self.going, self.count) = (w.going, w.count);
        if w.secs < 5.0 {
            return None;
        }
        let share = |(sum, secs): (f32, f32)| if secs > 0.5 { format!("{:.1}%", sum / secs * 100.0) } else { "not driven".to_string() };
        Some(format!(
            "rumble summary: the wheel drove {:.0} s, a controller answered for {:.0} s of it; the motors were set {calls} times and ran {:.1} s, strong up to {:.0}%, weak up to {:.0}%; average at low revs {}, at high revs {}",
            w.secs,
            w.pad_secs,
            w.rumbled,
            w.most[0] * 100.0,
            w.most[1] * 100.0,
            share(w.by_revs[0]),
            share(w.by_revs[1]),
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DRIVING: Scene = Scene { wheel: true, mps: 10.0, revs: 0.8, pad: true };

    #[test]
    fn a_rumble_with_a_short_break_is_one_and_is_told_when_over() {
        let mut w = Watch::default();
        let mut lines = Vec::new();
        for i in 0..200 {
            let on = (10..30).contains(&i) || (40..60).contains(&i);
            lines.extend(w.step(0.01, if on { [0.5, 0.2] } else { [0.0; 2] }, DRIVING));
        }
        assert_eq!(lines.len(), 1, "{lines:?}");
        assert!(lines[0].starts_with("rumble 1 from the game: 0.50 s, strong motor up to 50%, weak motor up to 20%"), "{}", lines[0]);
        assert!(lines[0].contains("with the wheel driving at 22 mph, revs 80%"), "{}", lines[0]);
    }

    #[test]
    fn the_summary_tells_silence_too_and_starts_anew() {
        let mut w = Watch::default();
        for _ in 0..1000 {
            assert_eq!(w.step(0.01, [0.0; 2], DRIVING), None);
        }
        let s = w.summary(0).unwrap();
        assert!(s.contains("the motors were set 0 times and ran 0.0 s") && s.contains("at low revs not driven, at high revs 0.0%"), "{s}");
        assert_eq!(w.summary(0), None);
    }
}
