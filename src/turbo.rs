//! Turbo pressure: the anti-lag, the added boost, and what the log says about both. Plain and tested; the game side is
//! `native::turbo`.
//!
//! The game keeps a pressure gauge in every car's engine, -1..1 (where it is comes from wheel-bridge's research: it is
//! taken as one bar at 1). At full gas it fills within half a second, at low revs hardly at all, and off full gas it empties
//! as fast. On a car with a turbo the engine's torque follows it; other cars have the gauge too, but their torque does not
//! care. More than 1 it does not keep (tried in game, 0.48.0).
//!
//! - **Anti-lag** keeps a pressure of its own beside the game's, and the gauge never reads less. It builds faster than the
//!   game at full gas, some with the clutch in, and bleeds off slowly the rest of the time. Never more than the car's full.
//! - **Added boost** is extra engine power that follows the same gauge, so it spools and bleeds off with it.

/// One bar.
pub const BAR_PSI: f32 = 14.5;

/// The gas counts as off below the first and as all in from the second.
const GAS_OFF: f32 = 0.3;
const GAS_IN: f32 = 0.95;

/// At full gas the pressure builds by this much a second at the revs of the torque peak and over (the game does 4 to 5),
/// less in step with the revs, but never less than the second's share of it.
const SPOOL: f32 = 8.0;
const SPOOL_LOW: f32 = 0.25;
/// With the clutch in the engine blows less through the turbo than one that pulls: half as fast, up to this share of full.
const FREE: f32 = 4.0;
const FREE_TO: f32 = 0.6;
/// Bled off below this, the game has it back.
const EMPTY: f32 = 0.02;

/// The engine makes full gas only from here (the game's own throttle).
const FULL_THROTTLE: f32 = 0.99;
/// Revs, against those of the torque peak, between which torque can be compared with the engine's rated one.
const NEAR_PEAK: (f32, f32) = (0.7, 1.15);
/// With the mod's or the nitrous' extra power in it the torque says nothing about a turbo.
const NO_EXTRA: f32 = 0.01;

/// One look at the engine, as the game left it.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Look {
    /// -1..1.
    pub gauge: f32,
    /// The gas the engine gets, 0..1, and its torque as a share of the rated one.
    pub throttle: f32,
    pub torque: f32,
    /// The extra power it is given (nitrous, or the game's power native).
    pub extra: f32,
    /// Its revs against those of its torque peak.
    pub revs: f32,
    /// The pedal, and the clutch in.
    pub gas: f32,
    pub clutch: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Want {
    pub anti_lag: bool,
    /// Seconds from full pressure to none.
    pub bleed: f32,
    /// Added boost is on.
    pub added: bool,
}

/// One time off the gas or on the clutch, with or without the anti-lag, for the log.
#[derive(Clone, Copy, Debug)]
struct Lift {
    since: u64,
    had: f32,
    clutch: bool,
    /// The most the clutch and the gas built, when more than there was.
    built: Option<f32>,
    /// Full gas again, and the pressure then; when nearly all was back; the torque 0.2 s in.
    gas_at: Option<(u64, f32)>,
    full_at: Option<u64>,
    torque: Option<f32>,
}

#[derive(Clone, Debug, Default)]
pub struct Turbo {
    at: u64,
    /// The anti-lag's own pressure, while there is any.
    level: Option<f32>,
    lift: Option<Lift>,
    /// The gauge at the last look, before what was written.
    last: f32,
    /// Whether the car has one: None until its torque has said so.
    fitted: Option<bool>,
    over: u32,
    under: u32,
    under_most: f32,
}

fn psi(gauge: f32) -> f32 {
    gauge * BAR_PSI
}

/// How much of the added power the engine gets at this gauge and gas, 1.0 = +100%. Each bar on top of the air an engine
/// breathes by itself is that much air again. In steps of 1%.
pub fn added_power(psi: u32, gauge: f32, gas: f32) -> f32 {
    if !gauge.is_finite() || !gas.is_finite() {
        return 0.0;
    }
    let pedal = ((gas - 0.1) / 0.2).clamp(0.0, 1.0);
    (psi as f32 / BAR_PSI * gauge.clamp(0.0, 1.0) * pedal * 100.0).round() / 100.0
}

impl Turbo {
    /// One update at `now` (ms): what to set the gauge to, if anything, and what to say.
    pub fn step(&mut self, now: u64, l: &Look, want: Want) -> (Option<f32>, Option<String>) {
        let before = std::mem::replace(&mut self.at, now);
        let dt = if before == 0 { 0.0 } else { now.saturating_sub(before).min(50) as f32 / 1000.0 };
        let loaded = l.gas >= GAS_IN && !l.clutch;
        let free = l.gas >= GAS_OFF && l.clutch;
        let said = self.notice(l, loaded);
        let had = self.level.unwrap_or(self.last).max(l.gauge);
        self.last = l.gauge;

        self.level = (want.anti_lag && (self.fitted != Some(false) || want.added))
            .then(|| {
                let game = l.gauge.min(1.0);
                let ours = self.level.unwrap_or(game);
                let v = ours.max(game);
                let most = FREE_TO * l.gas.min(1.0);
                // building starts from 0: an open throttle lets the air in at once, only what is over that takes the turbo
                // (instead of what the game adds meanwhile, not on top of it)
                if loaded {
                    (ours.max(0.0) + SPOOL * l.revs.clamp(SPOOL_LOW, 1.0) * dt).min(1.0).max(game)
                } else if free && v < most {
                    (ours.max(0.0) + FREE * l.revs.clamp(0.0, 1.0) * dt).min(most).max(game)
                } else {
                    v - dt / want.bleed.max(0.1)
                }
            })
            .filter(|v| loaded || free || *v >= EMPTY);
        let write = self.level.filter(|v| *v > l.gauge);
        let told = self.lifted(now, l, loaded, free, had, write.unwrap_or(l.gauge));
        (write, said.or(told))
    }

    /// Whether the car has a turbo, by its torque at full gas.
    fn notice(&mut self, l: &Look, loaded: bool) -> Option<String> {
        if !loaded || l.throttle < FULL_THROTTLE || l.extra.abs() > NO_EXTRA {
            self.over = 0;
            return None;
        }
        self.over = if l.gauge > 0.1 && l.torque > 1.02 { self.over + 1 } else { 0 };
        if self.over >= 3 && self.fitted != Some(true) {
            self.fitted = Some(true);
            return Some(format!("turbo: this car HAS one: {:.2} x its rated torque at {:.0} psi, with no extra power", l.torque, psi(l.gauge)));
        }
        if self.fitted.is_none() && l.gauge > 0.8 && (NEAR_PEAK.0..=NEAR_PEAK.1).contains(&l.revs) {
            self.under += 1;
            self.under_most = self.under_most.max(l.torque);
            if self.under >= 60 {
                self.fitted = Some(false);
                return Some(format!(
                    "turbo: this car has none: at full gas and {:.0} psi on the gauge no more than {:.2} x its rated torque",
                    psi(l.gauge),
                    self.under_most
                ));
            }
        }
        None
    }

    /// The times off the gas, from the lift to the pressure being back. `gauge` as it stands after this update.
    fn lifted(&mut self, now: u64, l: &Look, loaded: bool, free: bool, had: f32, gauge: f32) -> Option<String> {
        let off = l.gas < GAS_OFF || l.clutch;
        if off && self.lift.is_none_or(|x| x.gas_at.is_some()) {
            // off again before the last one was through: that one is told as far as it got
            let told = self.lift.take().filter(|x| x.torque.is_some()).map(|x| tell(&x));
            if had >= 0.3 || free {
                self.lift = Some(Lift { since: now, had, clutch: l.clutch, built: None, gas_at: None, full_at: None, torque: None });
            }
            return told;
        }
        let x = self.lift.as_mut()?;
        let Some((at, _)) = x.gas_at else {
            x.clutch |= l.clutch;
            if free && gauge > x.had + 0.1 {
                x.built = Some(x.built.unwrap_or(0.0).max(gauge));
            }
            if loaded {
                x.gas_at = Some((now, gauge));
            }
            return None;
        };
        let since = now.saturating_sub(at);
        if gauge >= 0.95 {
            x.full_at = x.full_at.or(Some(now));
        }
        if since >= 200 {
            x.torque = x.torque.or(Some(l.torque));
        }
        if (x.torque.is_some() && x.full_at.is_some()) || since >= 1500 {
            return self.lift.take().map(|x| tell(&x));
        }
        None
    }
}

fn tell(x: &Lift) -> String {
    let (at, then) = x.gas_at.unwrap_or((x.since, x.had));
    format!(
        "turbo: {:.1} s {} from {:.0} psi{}: {:.0} psi at full gas again, {}, torque {} x rated after 0.2 s",
        at.saturating_sub(x.since) as f32 / 1000.0,
        if x.clutch { "on the clutch" } else { "off the gas" },
        psi(x.had),
        x.built.map_or(String::new(), |b| format!(", built up to {:.0} psi with the clutch in", psi(b))),
        psi(then),
        x.full_at.map_or("not full within 1.5 s".to_string(), |f| format!("full after {} ms", f.saturating_sub(at))),
        x.torque.map_or("?".to_string(), |t| format!("{t:.2}"))
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    const ON: Want = Want { anti_lag: true, bleed: 6.0, added: false };
    const OFF: Want = Want { anti_lag: false, ..ON };
    const BOOST: Want = Want { added: true, ..ON };

    /// A stand-in for the game: the gauge fills at full gas and empties off it, 0.4 s from end to end, and empties at low
    /// revs whatever the gas; a turbo's torque follows it as wheel-bridge measured (0.55 to 1.39).
    struct Game {
        turbo: bool,
        gauge: f32,
        extra: f32,
        revs: f32,
        now: u64,
        said: Vec<String>,
        writes: u32,
    }
    impl Game {
        fn new(turbo: bool) -> Game {
            Game { turbo, gauge: -1.0, extra: 0.0, revs: 0.9, now: 1000, said: vec![], writes: 0 }
        }
        fn drive(&mut self, t: &mut Turbo, ms: u64, gas: f32, clutch: bool, want: Want) {
            for _ in 0..ms / 8 {
                self.now += 8;
                let fills = gas >= 1.0 && !clutch && self.revs > 0.4;
                self.gauge = (self.gauge + if fills { 0.04 } else { -0.04 }).clamp(-1.0, 1.0);
                let own = if self.turbo { 0.97 + 0.42 * self.gauge } else { 1.0 };
                let l = Look { gauge: self.gauge, throttle: gas, torque: own * gas + self.extra, extra: self.extra, revs: self.revs, gas, clutch };
                let (w, s) = t.step(self.now, &l, want);
                self.said.extend(s);
                if let Some(w) = w {
                    assert!(w <= 1.0, "never over the car's own full");
                    self.writes += 1;
                    self.gauge = w;
                }
            }
        }
    }
    fn full(turbo: bool, want: Want) -> (Game, Turbo) {
        let (mut g, mut t) = (Game::new(turbo), Turbo::default());
        g.drive(&mut t, 2000, 1.0, false, want);
        assert_eq!(g.gauge, 1.0);
        (g, t)
    }

    #[test]
    fn a_turbo_shows_in_the_torque_and_a_plain_engine_does_not() {
        for has in [true, false] {
            let (g, t) = full(has, OFF);
            assert_eq!(t.fitted, Some(has), "{:?}", g.said);
            assert_eq!((g.said.len(), g.writes), (1, 0), "said once, nothing written");
        }
    }

    #[test]
    fn the_mods_own_power_is_not_taken_for_a_turbo() {
        let (mut g, mut t) = (Game::new(false), Turbo::default());
        g.extra = 0.5;
        g.drive(&mut t, 3000, 1.0, false, OFF);
        assert_eq!(t.fitted, None);
    }

    /// His words, 2026-12-27: "the anti lag is suppose to also increase the time it ramps up not just hold".
    #[test]
    fn anti_lag_builds_faster_than_the_game_and_at_low_revs_too() {
        let ms = |revs: f32, want: Want| {
            let (mut g, mut t) = (Game::new(true), Turbo::default());
            g.revs = revs;
            (0..200).find(|_| {
                g.drive(&mut t, 8, 1.0, false, want);
                g.gauge >= 0.95
            })
        };
        let (with, without) = (ms(1.0, ON).unwrap(), ms(1.0, OFF).unwrap());
        assert!(with * 2 < without && with > 8, "{with} against {without} updates");
        assert!(ms(0.2, OFF).is_none() && ms(0.2, ON).is_some_and(|n| n > 40 && n < 80), "{:?}", ms(0.2, ON));
    }

    /// "hold it for as long as possible like bleed that off in the span of maybe 6 seconds". In 0.48.0 it was held for five
    /// and then gone at once: lifts of 5 to 9 s came back at -3 to -13 psi.
    #[test]
    fn off_the_gas_the_pressure_bleeds_off_over_the_set_time() {
        for bleed in [3.0, 6.0, 20.0] {
            let want = Want { bleed, ..ON };
            let (mut g, mut t) = full(true, want);
            let half = (bleed * 500.0) as u64;
            g.drive(&mut t, half, 0.0, false, want);
            assert!((g.gauge - 0.5).abs() < 0.02, "half way: {}", g.gauge);
            g.drive(&mut t, half * 9 / 10, 0.0, false, want);
            assert!(g.gauge > 0.02 && g.gauge < 0.08, "nearly: {}", g.gauge);
            g.drive(&mut t, half / 10 + 1000, 0.0, false, want);
            assert_eq!(g.gauge, -1.0, "and the game has it back");
            let n = g.writes;
            g.drive(&mut t, 1000, 0.0, false, want);
            assert_eq!(g.writes, n);
        }
    }

    /// In 0.48.0 the gas half in for 0.3 s ended the hold: "at full gas again 0 psi" after a lift of one second.
    #[test]
    fn half_gas_in_a_drift_does_not_drop_the_pressure() {
        let (mut g, mut t) = full(true, ON);
        for gas in [0.0, 0.5, 0.2, 0.7, 0.4] {
            g.drive(&mut t, 400, gas, false, ON);
        }
        assert!((g.gauge - 0.667).abs() < 0.02, "2 of 6 seconds bled: {}", g.gauge);
    }

    #[test]
    fn anti_lag_makes_no_pressure_without_gas_and_without_it_nothing_is_written() {
        let (mut g, mut t) = (Game::new(true), Turbo::default());
        g.drive(&mut t, 1000, 0.0, false, ON);
        g.drive(&mut t, 1000, 0.6, false, ON);
        g.drive(&mut t, 1000, 0.0, true, ON);
        assert_eq!(g.writes, 0);
        let (mut g, mut t) = full(true, OFF);
        g.drive(&mut t, 800, 0.0, false, OFF);
        g.drive(&mut t, 500, 1.0, true, OFF);
        assert_eq!((g.gauge, g.writes), (-1.0, 0));
    }

    /// In game 2026-12-27 (0.46.0): 19 kicks in 4th at 4 to 26 mph began with an empty gauge and built nothing, half a
    /// second on the clutch each, the revs at 900 to 1450 after it.
    #[test]
    fn a_clutch_kick_at_walking_pace_builds_boost_but_less_than_under_load() {
        let (mut g, mut t) = (Game::new(true), Turbo::default());
        g.revs = 1.2;
        g.drive(&mut t, 80, 1.0, true, BOOST);
        assert!(g.gauge > 0.2 && g.gauge < 0.4, "half as fast as under load: {}", g.gauge);
        g.drive(&mut t, 400, 1.0, true, BOOST);
        assert!((g.gauge - FREE_TO).abs() < 0.01, "{}", g.gauge);
        g.revs = 0.2;
        g.drive(&mut t, 104, 1.0, false, BOOST);
        assert!(g.gauge > FREE_TO && g.gauge < 0.95, "on from there under load: {}", g.gauge);
        g.drive(&mut t, 600, 1.0, false, BOOST);
        let line = g.said.iter().find(|s| s.contains("on the clutch")).expect("told");
        assert!(line.contains("built up to 9 psi with the clutch in") && line.contains("full after"), "{line}");
    }

    #[test]
    fn the_clutch_alone_or_low_revs_build_little() {
        let kick = |gas: f32, revs: f32| {
            let (mut g, mut t) = (Game::new(true), Turbo::default());
            g.revs = revs;
            g.drive(&mut t, 160, gas, true, ON);
            g.gauge
        };
        assert_eq!(kick(0.0, 1.0), -1.0);
        assert!(kick(1.0, 0.2) < 0.2 && kick(1.0, 1.0) > 0.5 && (kick(0.5, 1.0) - 0.3).abs() < 0.01);
    }

    #[test]
    fn a_kick_with_full_pressure_keeps_nearly_all_of_it() {
        let (mut g, mut t) = full(true, ON);
        g.drive(&mut t, 480, 1.0, true, ON);
        assert!(g.gauge > 0.9, "{}", g.gauge);
        g.drive(&mut t, 9000, 1.0, true, ON);
        assert!((g.gauge - FREE_TO).abs() < 0.01, "standing on both: {}", g.gauge);
    }

    #[test]
    fn a_car_without_a_turbo_is_left_alone_unless_boost_is_added() {
        let (mut g, mut t) = full(false, ON);
        assert_eq!(t.fitted, Some(false));
        let n = g.writes;
        g.drive(&mut t, 500, 0.0, false, ON);
        g.drive(&mut t, 500, 1.0, true, ON);
        assert_eq!(g.writes, n);
        g.drive(&mut t, 500, 1.0, true, BOOST);
        assert!(g.writes > n, "the added boost follows the same gauge");
    }

    #[test]
    fn a_lift_is_told_with_what_was_left_and_how_long_the_rest_took() {
        let (mut g, mut t) = full(true, ON);
        g.drive(&mut t, 3000, 0.0, false, ON);
        g.drive(&mut t, 800, 1.0, false, ON);
        let line = g.said.last().unwrap();
        assert!(line.starts_with("turbo: 3.0 s off the gas from 14 psi: 8 psi at full gas again, full after ") && line.contains("1.39 x rated"), "{line}");
    }

    #[test]
    fn added_boost_follows_the_gauge_and_the_gas_and_every_psi_counts() {
        assert_eq!(added_power(0, 1.0, 1.0), 0.0);
        assert_eq!([5, 15, 30, 45].map(|p| added_power(p, 1.0, 1.0)), [0.34, 1.03, 2.07, 3.1]);
        assert!((1..=45).all(|p| (0.05..0.09).contains(&(added_power(p, 1.0, 1.0) - added_power(p - 1, 1.0, 1.0)))));
        assert_eq!(added_power(45, 1.0, 0.0), 0.0, "none off the gas, however much is held");
        assert_eq!(added_power(45, -0.5, 1.0), 0.0);
        assert!((added_power(30, 0.5, 1.0) - 1.03).abs() < 0.02);
        assert_eq!(added_power(30, f32::NAN, 1.0), 0.0);
    }
}
