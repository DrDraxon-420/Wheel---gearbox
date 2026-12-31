//! The device thread's beat: read the wheel and the car, work out the force, send it, at the same distance in time.
//!
//! Before 0.68.0 each round slept "8 ms less what this round took", so whatever Windows overslept was added to every
//! round (118 rounds a second instead of 125, at uneven distances). And two places inside the round asked for "at least
//! 8 ms since the last time": a round that came a hair early skipped its look at the tyres, or its force, and the wheel
//! got the next one 8 ms later. Now the beats lie on a fixed grid, and those places ask for less than a beat.

use std::time::{Duration, Instant};

/// The tyres are read, and a force is sent, at most this often: under the 8 ms beat with room for one that comes early, and
/// still a limit for a profile that asks for 1000 rounds a second.
pub const AT_MOST: Duration = Duration::from_millis(6);
/// A round that began later than this counts as late, for the log.
const LATE: Duration = Duration::from_millis(2);
/// What the thread sleeps when it is behind, so that a slow computer still gets a breath.
const BREATH: Duration = Duration::from_millis(1);

/// The parts of a round, by the watchdog's stage numbers, in words for the log.
const PARTS: [&str; 7] = ["starting", "reading the wheel and pedals", "the car, the buttons and the menu", "working out the force", "the wheel's driver", "saving and the log", "waiting"];

#[derive(Default)]
pub struct Beat {
    due: Option<Instant>,
    began: Option<Instant>,
    /// The part the round is in and since when, and how long each took in this round.
    part: Option<(usize, Instant)>,
    parts: [Duration; 7],
    // for the log, since the last `tell`
    rounds: u32,
    late: u32,
    latest: Duration,
    longest: (Duration, usize, Duration),
}

impl Beat {
    /// A round begins.
    pub fn begin(&mut self, now: Instant) {
        let late = self.due.map_or(Duration::ZERO, |d| now.saturating_duration_since(d));
        self.rounds += 1;
        self.late += u32::from(late > LATE);
        self.latest = self.latest.max(late);
        self.began = Some(now);
        self.parts = Default::default();
        self.part = None;
    }

    /// The round goes on to this part.
    pub fn part(&mut self, i: usize, now: Instant) {
        if let Some((was, since)) = self.part.replace((i.min(PARTS.len() - 1), now)) {
            self.parts[was] += now.saturating_duration_since(since);
        }
    }

    /// The round is done: how long to sleep. The next beat is one period after this one was due, however long this round
    /// took or the last sleep really was. A beat that is already past is left out, not made up for.
    pub fn rest(&mut self, now: Instant, period: Duration) -> Duration {
        if let Some((was, since)) = self.part.take() {
            self.parts[was] += now.saturating_duration_since(since);
        }
        let began = self.began.unwrap_or(now);
        let took = now.saturating_duration_since(began);
        if took > self.longest.0 {
            let (i, most) = self.parts.iter().copied().enumerate().max_by_key(|p| p.1).unwrap_or_default();
            self.longest = (took, i, most);
        }
        let mut due = self.due.unwrap_or(began) + period;
        if due <= now {
            due = now + BREATH;
        }
        self.due = Some(due);
        due - now
    }

    /// The log's line, and the counts start again.
    pub fn tell(&mut self, secs: f64) -> String {
        let (took, i, most) = std::mem::take(&mut self.longest);
        let rounds = std::mem::take(&mut self.rounds);
        let ms = |d: Duration| d.as_secs_f64() * 1000.0;
        format!(
            "beat: {:.1} rounds/s, {} of {} began over {} ms late (the latest {:.1} ms); the longest round took {:.1} ms, {:.1} of them {}",
            f64::from(rounds) / secs.max(0.001),
            std::mem::take(&mut self.late),
            rounds,
            LATE.as_millis(),
            ms(std::mem::take(&mut self.latest)),
            ms(took),
            ms(most),
            PARTS[i],
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ffb::{FfbDriver, Forces};
    use crate::haptic::short_timer::plug_in;

    const PERIOD: Duration = Duration::from_millis(8);

    fn us(n: u64) -> Duration {
        Duration::from_micros(n)
    }

    /// Uneven but repeatable: 0..n microseconds.
    fn uneven(seed: &mut u64, n: u64) -> Duration {
        *seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        us((*seed >> 33) % n)
    }

    /// DrDraxon's log of 0.67.0: 118 rounds a second at a setting of 125, because every sleep's extra half millisecond stayed.
    #[test]
    fn oversleeping_does_not_add_up() {
        let t0 = Instant::now();
        let (mut b, mut now, mut seed) = (Beat::default(), t0, 1);
        let mut last = t0;
        for i in 0..1250u32 {
            b.begin(now);
            let on_grid = t0 + PERIOD * i;
            assert!(now >= on_grid && now - on_grid < us(1000), "round {i} is {:?} off", now - on_grid);
            last = now;
            now += us(700) + uneven(&mut seed, 1500);
            now += b.rest(now, PERIOD) + us(200) + uneven(&mut seed, 700);
        }
        assert!((last - t0).as_secs_f32() < 10.0);
    }

    #[test]
    fn a_long_stall_is_not_made_up_for_with_a_burst() {
        let t0 = Instant::now();
        let mut b = Beat::default();
        b.begin(t0);
        // 40 ms in one round: one breath, then one beat at a time again
        let after = t0 + us(40_000);
        let mut now = after + b.rest(after, PERIOD);
        assert_eq!(now - after, BREATH);
        for _ in 0..5 {
            b.begin(now);
            let rest = b.rest(now + us(500), PERIOD);
            assert_eq!(rest, PERIOD - us(500));
            now += PERIOD;
        }
        // a computer too slow for the beat still sleeps every round
        for _ in 0..5 {
            b.begin(now);
            assert_eq!(b.rest(now + us(11_000), PERIOD), BREATH);
            now += us(12_000);
        }
    }

    /// The same log: 45 to 78 forces a second reached the wheel. "At least 8 ms" in an 8 ms beat threw out every force that
    /// came a hair early.
    #[test]
    fn a_beat_that_comes_early_does_not_lose_its_force() {
        let t0 = Instant::now();
        let (mut d, _) = FfbDriver::start(Box::new(plug_in(t0)), false, t0).unwrap();
        let mut seed = 7;
        for i in 0..1250u32 {
            // up to 1.5 ms after its beat, so two forces can be 6.5 ms apart; always a different force
            let now = t0 + PERIOD * (i + 1) + uneven(&mut seed, 1500);
            let force = (i as f32 * 0.05).sin() * 0.5 + if i % 2 == 0 { 0.02 } else { -0.02 };
            d.apply(&Forces { constant: force, ..Forces::default() }, 0, false, now);
        }
        let t = d.take_timing();
        assert_eq!((t.sent, t.early), (1250, 0));
        assert!(AT_MOST + us(1500) < PERIOD);
        // the tyres are looked at with the same measure
        let map = include_str!("native/carmap.rs");
        assert!(map.contains("t.elapsed() < crate::beat::AT_MOST"));
    }

    #[test]
    fn the_log_says_where_the_longest_round_went() {
        let t0 = Instant::now();
        let mut b = Beat::default();
        b.begin(t0);
        b.part(1, t0);
        b.part(3, t0 + us(400));
        b.part(4, t0 + us(700));
        b.part(5, t0 + us(22_700));
        b.rest(t0 + us(23_000), PERIOD);
        let line = b.tell(0.008);
        assert!(line.ends_with("the longest round took 23.0 ms, 22.0 of them the wheel's driver"), "{line}");
        b.begin(t0 + us(29_000));
        assert!(b.tell(0.008).contains("1 of 1 began over 2 ms late (the latest 5.0 ms)"));
    }
}
