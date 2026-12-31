//! Three things for gears you pick yourself: quick shifts, an H-shifter gear that goes in without the clutch when the revs
//! fit it, and a blip of the throttle by itself on a paddle downshift. All off by default.
//!
//! The game changes gear in three steps: its clutch opens, a timer runs up to a time of the car's own, then the gear is in
//! and the clutch closes. That order, the times (0.08 to 0.35 s) and where the timer lies are maruyamajin's findings
//! (wheel-bridge); a gear by matched revs is an idea from ikt's Manual Transmission, by way of wheel-bridge. Our own code.

/// What the timer is set to: longer than any car waits.
pub const WAITED: f32 = 1.0;

/// The game's gearbox as its next update will find it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Fields {
    pub engaged: i32,
    pub wanted: i32,
    /// Seconds waited in this shift.
    pub timer: f32,
    /// The game's own clutch, 0 open to 1 closed, and where it is going.
    pub clutch: f32,
    pub clutch_to: f32,
}

impl Fields {
    /// Whether the numbers can be what we take them for. If not, nothing is written.
    fn known(&self) -> bool {
        (0.0..60.0).contains(&self.timer) && (0.0..=1.0).contains(&self.clutch) && (self.clutch_to == 0.0 || self.clutch_to == 1.0)
    }
}

/// What to write before the game's update; nothing where `None`.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Write {
    pub timer: Option<f32>,
    pub clutch: Option<f32>,
}

/// A shift that is done, for the log.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Done {
    pub ms: u64,
    /// When the game's own clutch was found open (ms from the pull); `None`: the gear was in by the next look.
    pub opened: Option<u64>,
    /// Waits cut short in it (0: the game's own timing).
    pub skipped: u32,
    /// What the game's timer stood at once the gear was in.
    pub timer: f32,
    /// The numbers were not what we know: left alone.
    pub strange: bool,
}

/// Follows the shifts of your gearbox and cuts the wait out of them: the game's clutch opening, and its timer.
#[derive(Debug, Default)]
pub struct Quick {
    gearbox: u64,
    held: i32,
    since: Option<u64>,
    skipped: u32,
    opened: Option<u64>,
    strange: bool,
}

impl Quick {
    /// Before each update. `held` is the gear you picked, `pressed` whether the clutch is in now.
    pub fn step(&mut self, on: bool, gearbox: u64, now: u64, f: Fields, held: i32, pressed: bool) -> (Write, Option<Done>) {
        if self.gearbox != gearbox {
            *self = Quick { gearbox, held: f.engaged, ..Default::default() };
        }
        if held != self.held {
            let since = (f.engaged != held).then_some(now);
            *self = Quick { gearbox, held, since, ..Default::default() };
        }
        let mut write = Write::default();
        let mut done = None;
        if f.engaged == held {
            if let Some(since) = self.since.take() {
                done = Some(Done { ms: now.saturating_sub(since), opened: self.opened, skipped: self.skipped, timer: f.timer, strange: self.strange });
            }
            // the pedal keeps the wheels free: the game's clutch need not take its time to close behind it
            if on && pressed && done.is_some() && f.known() && f.wanted == held && f.clutch_to == 1.0 && f.clutch < 1.0 {
                write.clutch = Some(1.0);
            }
            return (write, done);
        }
        if f.clutch <= 0.0 && self.opened.is_none() {
            self.opened = self.since.map(|s| now.saturating_sub(s));
        }
        // the game took another gear than yours (first allows reverse when you back up): no shift of yours to time
        if f.wanted != held && self.since.is_some_and(|s| now.saturating_sub(s) >= 100) {
            self.since = None;
        }
        // only a shift to the gear you picked, once the game has started it
        if !on || f.wanted != held || self.since.is_none() {
            return (write, done);
        }
        if !f.known() {
            self.strange = true;
            return (write, done);
        }
        // the game takes 0.1 to 0.18 s to open its clutch (his logs, 0.70.0): that is the rest of the wait
        if f.clutch_to == 0.0 && f.clutch > 0.0 {
            write.clutch = Some(0.0);
        }
        if f.timer < WAITED {
            write.timer = Some(WAITED);
            self.skipped += 1;
        }
        (write, done)
    }
}

/// How far the revs may be off for a gear to go in without the clutch, as a share of the top revs (about 700 rpm of 7000).
pub const WINDOW: f32 = 0.10;
/// Slower than this (m/s) the car needs its clutch.
pub const SLOWEST: f32 = 4.0;

/// Whether a gear that needs `need` goes in at `revs` (0 = not known); all in the same unit.
pub fn revs_fit(revs: f32, need: f32, top: f32) -> bool {
    need > 0.0 && top > 0.0 && need <= top && (revs - need).abs() <= WINDOW * top
}

/// The engine's speed for each m/s of road speed at a ratio of 1. It comes from the axle and the tyres and is the same in every
/// gear, so it is measured while a gear drives the wheels, and tells in neutral what revs a gear needs.
#[derive(Debug, Default)]
pub struct Final {
    car: (u64, [u64; 2]),
    coupled_since: Option<u64>,
    last: u64,
    per_speed: f32,
}

/// One look at the engine and the road.
#[derive(Clone, Copy, Debug)]
pub struct Drive {
    /// The gear that drives the wheels has this ratio; `None` with the clutch in, in neutral or during a shift.
    pub ratio: Option<f32>,
    /// m/s, forward.
    pub speed: f32,
    pub revs: f32,
    pub top: f32,
    /// Road speed over the driven tyres' speed, 1 without wheelspin.
    pub grip: f32,
}

impl Final {
    pub fn see(&mut self, car: (u64, [u64; 2]), now: u64, d: Drive) {
        if self.car != car {
            *self = Final { car, ..Default::default() };
        }
        let dt = now.saturating_sub(std::mem::replace(&mut self.last, now)).min(200) as f32 / 1000.0;
        let Some(ratio) = d.ratio.filter(|r| *r > 0.0) else {
            self.coupled_since = None;
            return;
        };
        let since = *self.coupled_since.get_or_insert(now);
        // the clutch has settled, the tyres hold, the engine is neither idling nor on its limiter
        if now.saturating_sub(since) < 300 || d.speed < 5.0 || !(0.9..=1.1).contains(&d.grip) || !(0.2 * d.top..0.97 * d.top).contains(&d.revs) {
            return;
        }
        let seen = d.revs * d.grip / ratio / d.speed;
        if !seen.is_finite() || seen <= 0.0 {
            return;
        }
        self.per_speed = if self.per_speed > 0.0 { self.per_speed + (seen - self.per_speed) * (dt / 0.5).min(1.0) } else { seen };
    }

    /// The revs a gear needs at this speed, 0 when not known or too slow.
    pub fn need(&self, ratio: f32, speed: f32) -> f32 {
        let need = self.per_speed * ratio * speed;
        if speed >= SLOWEST && ratio > 0.0 && need.is_finite() { need } else { 0.0 }
    }
}

/// The longest a blip takes.
const BLIP_MOST: u64 = 350;
/// An engine that has not answered the gas by then is left alone, or the downshift would only take longer.
const BLIP_ANSWER: u64 = 160;
/// Near enough to the revs the new gear needs: the wheels do the rest.
const BLIP_THERE: f32 = 0.96;
/// Gas taken away goes on this long in the engine (ms): the way in is one frame, and the game smooths it.
const BLIP_LAG: f32 = 30.0;
/// The wheels stay free after the gas at most this long (ms), until the engine has only your own gas again.
const BLIP_SETTLE: u64 = 80;
const YOUR_GAS: f32 = 0.15;

/// The engine at a downshift, all speeds in the same unit.
#[derive(Clone, Copy, Debug)]
pub struct Pull {
    pub revs: f32,
    pub idle: f32,
    pub top: f32,
    /// The ratio of the gear that drove the wheels, and of the one picked.
    pub from: f32,
    pub to: f32,
}

/// The engine during a blip.
#[derive(Clone, Copy, Debug)]
pub struct Engine {
    pub revs: f32,
    pub top: f32,
    /// The gas it really gets, and your pedal (0..1).
    pub gas: f32,
    pub pedal: f32,
    /// The lower gear is in.
    pub gear_in: bool,
}

/// How a blip went, for the log.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Blipped {
    pub ms: u64,
    pub from: f32,
    pub to: f32,
    pub need: f32,
    /// The most gas the engine got, your pedal as the gear was pulled, and when the engine had half gas (ms).
    pub most_gas: f32,
    pub pedal: f32,
    pub answered: Option<u64>,
}

/// What a blip wants now.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Wants {
    /// Full gas for the engine.
    pub gas: bool,
    /// Nothing for the wheels.
    pub open: bool,
}

/// The blip: on a downshift the wheels are let go and the engine gets gas until its revs fit the lower gear. The wheels
/// are back once that gas is out of the engine again, so they never get it.
#[derive(Debug, Default)]
pub struct Blip {
    on: Option<Going>,
}

#[derive(Clone, Copy, Debug)]
struct Going {
    gearbox: u64,
    began: u64,
    /// Engine speed over ratio when the wheels were let go: what they turn at.
    shaft: f32,
    need: f32,
    first: f32,
    /// The lowest revs so far and when: the climb is measured from there.
    low: (f32, u64),
    /// When the gas was taken away.
    off: Option<u64>,
    most_gas: f32,
    pedal: Option<f32>,
    answered: Option<u64>,
}

impl Blip {
    /// A gear lower was picked, the wheels still driven (or a blip still going). Whether a blip is on now.
    pub fn pull(&mut self, gearbox: u64, now: u64, p: Pull) -> bool {
        let going = self.on.filter(|g| g.gearbox == gearbox);
        let shaft = going.map_or(p.revs / p.from, |g| g.shaft);
        let need = (shaft * p.to).min(0.97 * p.top);
        self.on = (shaft.is_finite() && need.is_finite() && p.idle > 0.0 && p.revs > 0.5 * p.idle && need > 1.3 * p.idle && p.revs < BLIP_THERE * need)
            .then_some(Going { gearbox, began: now, shaft, need, first: p.revs, low: (p.revs, now), off: None, most_gas: 0.0, pedal: None, answered: None });
        self.on.is_some()
    }

    /// Each update of the gearbox: what the blip wants, and how it went once it is over.
    pub fn step(&mut self, gearbox: u64, now: u64, e: Engine) -> (Wants, Option<Blipped>) {
        let Some(g) = self.on.as_mut() else { return (Wants::default(), None) };
        let ms = now.saturating_sub(g.began);
        // another car's, or not looked at for a while (another shift mode, a pause): over, with nothing to tell
        if g.gearbox != gearbox || ms > BLIP_MOST + 200 {
            self.on = None;
            return (Wants::default(), None);
        }
        g.pedal.get_or_insert(e.pedal);
        g.most_gas = g.most_gas.max(e.gas);
        if e.gas >= 0.5 && g.answered.is_none() {
            g.answered = Some(ms);
        }
        if e.revs < g.low.0 {
            g.low = (e.revs, now);
        }
        let climbed = now.saturating_sub(g.low.1);
        let rate = if climbed >= 20 { (e.revs - g.low.0) / climbed as f32 } else { 0.0 };
        let dead = ms >= BLIP_ANSWER && e.revs < g.low.0 + 0.02 * e.top;
        if g.off.is_none() && (e.revs + rate * BLIP_LAG >= BLIP_THERE * g.need || dead) {
            g.off = Some(now);
        }
        let settled = g.off.is_some_and(|t| e.gas <= e.pedal + YOUR_GAS || now.saturating_sub(t) >= BLIP_SETTLE);
        if (settled && (e.gear_in || dead)) || ms >= BLIP_MOST || !e.revs.is_finite() {
            let done = Blipped { ms, from: g.first, to: e.revs, need: g.need, most_gas: g.most_gas, pedal: g.pedal.unwrap_or(0.0), answered: g.answered };
            self.on = None;
            return (Wants::default(), Some(done));
        }
        // in the last part of the time the gas goes too, so that none of it is left for the wheels
        (Wants { gas: g.off.is_none() && ms < BLIP_MOST - BLIP_SETTLE, open: true }, None)
    }

    pub fn going(&self) -> bool {
        self.on.is_some()
    }

    pub fn stop(&mut self) {
        self.on = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DOWN: Pull = Pull { revs: 300.0, idle: 80.0, top: 750.0, from: 1.0, to: 1.5 };

    /// An engine that climbs by `rate` a second at full gas and gets the gas `lag` updates late. The gear is in after 32 ms.
    /// The blip, its highest revs, and the gas left in the engine as the wheels came back.
    fn blip(p: Pull, rate: f32, lag: usize, pedal: f32) -> (Blipped, f32, f32) {
        let mut b = Blip::default();
        assert!(b.pull(7, 0, p));
        let (mut revs, mut most) = (p.revs, p.revs);
        let mut way = std::collections::VecDeque::from(vec![pedal; lag]);
        let mut gas = pedal;
        for k in 0..60u64 {
            let now = k * 16;
            let (want, done) = b.step(7, now, Engine { revs, top: p.top, gas, pedal, gear_in: now >= 32 });
            if let Some(d) = done {
                assert_eq!((want, b.going()), (Wants::default(), false));
                return (d, most, gas);
            }
            assert!(want.open, "the wheels never get the gas");
            way.push_back(if want.gas { 1.0 } else { pedal });
            gas = way.pop_front().unwrap();
            revs += (gas - 0.1) * rate * 0.016;
            most = most.max(revs);
        }
        panic!("never over");
    }

    #[test]
    fn a_downshift_brings_the_revs_up_and_the_gas_is_gone_before_the_wheels_are_back() {
        for lag in [1, 2] {
            let (d, most, left) = blip(DOWN, 1500.0, lag, 0.0);
            assert_eq!((d.from, d.need, d.pedal), (300.0, 450.0, 0.0));
            assert!(d.to >= 0.94 * 450.0 && most < 1.08 * 450.0 && d.ms < 250, "{d:?} {most}");
            assert!(left < 0.2 && d.most_gas == 1.0 && d.answered.is_some(), "{d:?} {left}");
        }
        assert!(blip(DOWN, 1500.0, 1, 1.0).0.ms < 160, "on the gas yourself there is nothing to wait for");
    }

    /// 0.70.0: 7 of 13 downshifts, the foot off the gas, the revs only fell.
    #[test]
    fn an_engine_that_does_not_answer_does_not_hold_the_shift_up() {
        let (d, ..) = blip(DOWN, 0.0, 1, 0.0);
        assert!(d.ms <= 200, "{d:?}");
        let (d, _, left) = blip(DOWN, 300.0, 1, 0.0);
        assert!(d.ms <= 360 && left < 0.2, "a lazy one is cut off, without gas for the wheels: {d:?}");
    }

    /// 0.70.0 told "the gear was in after 1761 ms": he had stopped and backed up.
    #[test]
    fn backing_up_is_not_a_slow_shift_into_first() {
        let still = Fields { engaged: 2, wanted: 2, timer: 0.0, clutch: 1.0, clutch_to: 1.0 };
        let mut q = Quick::default();
        q.step(true, 7, 0, still, 2, false);
        q.step(true, 7, 10, still, 1, false);
        for k in 2..20 {
            assert_eq!(q.step(true, 7, k * 10, Fields { engaged: 0, wanted: 0, ..still }, 1, false), (Write::default(), None));
        }
        assert_eq!(q.step(true, 7, 1771, Fields { engaged: 1, wanted: 1, ..still }, 1, false).1, None);
    }

    #[test]
    fn no_blip_where_there_is_nothing_to_match() {
        for p in [
            Pull { revs: 85.0, to: 1.1, ..DOWN },  // creeping: under what the engine idles at
            Pull { revs: 0.0, ..DOWN },            // engine off
            Pull { to: 0.8, ..DOWN },              // an upshift
            Pull { from: 0.0, ..DOWN },            // no gear, no ratio
            Pull { from: f32::NAN, ..DOWN },
        ] {
            assert!(!Blip::default().pull(7, 0, p), "{p:?}");
        }
    }

    #[test]
    fn two_quick_pulls_match_the_second_gear_down() {
        let mut b = Blip::default();
        assert!(b.pull(7, 0, DOWN));
        // the revs are on their way up, no longer the wheels'
        assert!(b.pull(7, 50, Pull { revs: 400.0, from: 1.5, to: 2.0, ..DOWN }));
        assert_eq!(b.step(7, 200, Engine { revs: 590.0, top: 750.0, gas: 0.0, pedal: 0.0, gear_in: true }).1.unwrap().need, 600.0);
        assert!(b.pull(7, 600, DOWN));
        assert_eq!(b.step(8, 610, Engine { revs: 400.0, top: 750.0, gas: 0.0, pedal: 0.0, gear_in: true }), (Wants::default(), None), "another car's gearbox");
    }

    /// A gearbox that shifts the way the game's is described: 0.16 s to open, its own wait, 0.1 s to close.
    struct Game {
        f: Fields,
        wait: f32,
    }

    impl Game {
        fn update(&mut self, limit: i32, dt: f32) {
            let f = &mut self.f;
            if f.wanted != limit {
                f.wanted = limit;
                f.clutch_to = 0.0;
                f.timer = 0.0;
            }
            if f.engaged != f.wanted {
                f.clutch = (f.clutch - dt / 0.16).max(0.0);
                if f.clutch <= 0.0 {
                    f.timer += dt;
                    if f.timer >= self.wait {
                        (f.engaged, f.timer, f.clutch_to) = (f.wanted, 0.0, 1.0);
                    }
                }
            } else {
                f.clutch = (f.clutch + dt / 0.1).min(1.0);
            }
        }
    }

    /// A shift from 1 to 2 at 60 updates a second: ms until the gear is in, and what was told about it.
    fn shift(on: bool) -> (u64, Done) {
        let mut g = Game { f: Fields { engaged: 1, wanted: 1, timer: 0.0, clutch: 1.0, clutch_to: 1.0 }, wait: 0.35 };
        let mut q = Quick::default();
        q.step(on, 7, 0, g.f, 1, false);
        for k in 1..100u64 {
            let now = k * 16;
            let (w, done) = q.step(on, 7, now, g.f, 2, false);
            if let Some(d) = done {
                return (now - 16, d);
            }
            g.f.timer = w.timer.unwrap_or(g.f.timer);
            g.f.clutch = w.clutch.unwrap_or(g.f.clutch);
            g.update(2, 0.016);
        }
        panic!("never in");
    }

    #[test]
    fn the_games_wait_is_cut_out_of_a_shift() {
        let (own, quick) = (shift(false), shift(true));
        assert!(own.0 > 380 && own.1.skipped == 0, "{own:?}");
        assert!(quick.0 <= 35 && quick.1.skipped > 0 && !quick.1.strange, "{quick:?}");
        assert!(own.1.opened.is_some_and(|t| t < 200) && quick.1.opened.is_none(), "the wait is after the clutch: {own:?} {quick:?}");
    }

    #[test]
    fn nothing_is_written_when_you_do_not_shift_or_the_numbers_are_not_what_we_know() {
        let still = Fields { engaged: 2, wanted: 2, timer: 0.0, clutch: 0.4, clutch_to: 1.0 };
        let mut q = Quick::default();
        for k in 0..5 {
            assert_eq!(q.step(true, 7, k, still, 2, true), (Write::default(), None));
        }
        // the game shifts to another gear than yours, say reverse
        assert_eq!(q.step(true, 7, 9, Fields { wanted: 0, ..still }, 1, false).0, Write::default());
        for bad in [
            Fields { wanted: 3, timer: f32::NAN, ..still },
            Fields { wanted: 3, timer: -5.0, ..still },
            Fields { wanted: 3, clutch: 12.0, ..still },
            Fields { wanted: 3, clutch_to: 0.5, ..still },
        ] {
            let mut q = Quick::default();
            q.step(true, 7, 0, still, 2, false);
            assert_eq!(q.step(true, 7, 1, bad, 3, true).0, Write::default(), "{bad:?}");
            assert!(q.step(true, 7, 2, Fields { engaged: 3, wanted: 3, ..still }, 3, false).1.unwrap().strange);
        }
    }

    const CAR: (u64, [u64; 2]) = (1, [2, 3]);

    /// A car whose engine turns 10 rad/s for each m/s at a ratio of 1, driven in third for a second.
    fn driven(grip: f32) -> Final {
        let mut f = Final::default();
        for k in 0..60 {
            f.see(CAR, k * 16, Drive { ratio: Some(1.5), speed: 20.0, revs: 300.0 / grip, top: 700.0, grip });
        }
        f
    }

    #[test]
    fn a_gear_goes_in_without_the_clutch_only_at_its_own_revs() {
        let f = driven(1.0);
        // second at 20 m/s wants 440, fourth 220
        assert!((f.need(2.2, 20.0) - 440.0).abs() < 1.0 && (f.need(1.1, 20.0) - 220.0).abs() < 1.0);
        assert!(revs_fit(430.0, f.need(2.2, 20.0), 700.0), "blipped");
        assert!(!revs_fit(300.0, f.need(2.2, 20.0), 700.0), "not blipped");
        assert!(!revs_fit(690.0, f.need(3.6, 20.0), 700.0), "a gear that would over-rev never goes in");
        assert!(!revs_fit(30.0, f.need(1.1, 2.0), 700.0), "nearly stopped: the clutch");
        assert!(!revs_fit(0.0, Final::default().need(1.1, 20.0), 700.0), "nothing measured yet: the clutch");
    }

    #[test]
    fn wheelspin_and_the_clutch_do_not_spoil_the_measurement() {
        assert!((driven(0.95).need(1.5, 20.0) - 300.0).abs() < 1.0, "a little spin is taken out");
        assert_eq!(driven(0.5).need(1.5, 20.0), 0.0, "a burnout is not measured");
        let mut f = driven(1.0);
        for k in 60..90 {
            f.see(CAR, k * 16, Drive { ratio: None, speed: 20.0, revs: 650.0, top: 700.0, grip: 1.0 });
        }
        // just after the clutch the revs are still on their way
        f.see(CAR, 91 * 16, Drive { ratio: Some(1.5), speed: 20.0, revs: 650.0, top: 700.0, grip: 1.0 });
        assert!((f.need(1.5, 20.0) - 300.0).abs() < 1.0);
        f.see((1, [2, 4]), 92 * 16, Drive { ratio: None, speed: 20.0, revs: 650.0, top: 700.0, grip: 1.0 });
        assert_eq!(f.need(1.5, 20.0), 0.0, "another car starts over");
    }
}
