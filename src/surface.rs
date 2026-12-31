//! The road in the steering, one effect: what the two front wheels really do on their suspension, from the ripples of an
//! uneven road to a kerb, and what a wet road takes away. And [`Glide`], which goes from one game reading to the next
//! instead of jumping.
//!
//! Why one (0.72.0, DrDraxon on 0.71.1: "layering everything doesnt feel right ... like being close to a screen door"):
//! Road and ground played a bump pattern of its own on dirt while Kerbs and bumps knocked on the real ones, at full size
//! from one round to the next. In his 20 s recording the effects' quick part was twice the tyres' own and had nothing to do
//! with it. Now there is one movement, one curve from small to big, and nothing made up under it.
//!
//! The strengths in Nm are ours, to be tuned by feel. An uneven road swings around zero; only one wheel on
//! rough ground pulls a little to its own side.

use crate::ffb::smoothstep;
use crate::road_feel::Fronts;

/// A value that comes in steps, one per game reading (23 to 40 ms), as a line: it reaches each reading when the next one is
/// due. That is up to one reading later.
#[derive(Clone, Copy, Debug, Default)]
pub struct Glide {
    from: f32,
    to: f32,
    /// Seconds since the last new reading, and how long one takes, on average.
    t: f32,
    every: f32,
    going: bool,
}

/// The shortest and longest a reading is taken to last, seconds. After a longer gap it does not crawl.
const EVERY: (f32, f32) = (0.008, 0.045);

impl Glide {
    pub fn step(&mut self, dt: f32, value: f32) -> f32 {
        if !self.going {
            *self = Glide { from: value, to: value, t: 0.0, every: 0.03, going: true };
            return value;
        }
        self.t += dt;
        if (value - self.to).abs() > 1e-6 {
            let now = self.now();
            self.every += (self.t.clamp(EVERY.0, EVERY.1) - self.every) * 0.2;
            // this step is already the first of the way
            (self.from, self.to, self.t) = (now, value, dt);
        }
        self.now()
    }

    fn now(&self) -> f32 {
        self.from + (self.to - self.from) * (self.t / self.every).min(1.0)
    }
}

/// The part of a movement that is quicker than about 3 Hz; the body rolling and diving is slower.
#[derive(Clone, Copy, Debug, Default)]
struct Quick([f32; 2]);
const QUICK: f32 = 0.05;

impl Quick {
    /// Taken off twice: once leaves a third of a quick flick from side to side.
    fn step(&mut self, dt: f32, mut v: f32) -> f32 {
        for slow in &mut self.0 {
            *slow += (v - *slow) * (dt / (dt + QUICK));
            v -= *slow;
        }
        v
    }
}

/// Nm for each m/s one front wheel moves more than the other, and for each m/s both move together (that has no side, so it
/// counts half), and the most there is: a kerb comes close to it, a ripple is far below.
const SIDE: f32 = 1.6;
const BOTH: f32 = 0.8;
const MOST: f32 = 1.2;
/// A wheel dropping off again pulls less than one that is hit: without this the end of a kerb was felt harder than the kerb.
const DROPS: f32 = 0.5;
/// Ground that shakes all the time is turned down to about this many Nm (averaged over [`OVER`] seconds), so that the
/// tyres' own force stays in charge on dirt. One kerb is over long before that.
const STEADY: f32 = 0.35;
const OVER: f32 = 1.0;
/// And its bumps are rounded off: two filters of [`ROUND`] seconds, coming in between these two averages (Nm). The speed of
/// the suspension turns round several times a second on dirt, which came as steps: "you right was notchy" (DrDraxon's
/// recording of 0.72.0, 419 jumps over 0.2 Nm in 20 s, 56 without the road). A kerb from a quiet road is over before that.
const ROUND: f32 = 0.020;
const ROUNDED: (f32, f32) = (0.08, 0.20);

/// What came of it, for the log.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Tally {
    /// Steps on a road and on loose ground, and the forces' squares added up, Nm².
    pub road: (u32, f64),
    pub loose: (u32, f64),
    pub hardest: f32,
    /// How fast the fronts moved apart from the body, m/s, squares added up, on a road and on loose ground.
    pub moved: [f64; 2],
    /// The most it was turned down: 1 not at all.
    pub down: Option<f32>,
    /// The most it was rounded off, 0..1.
    pub rounded: f32,
}

#[derive(Debug, Default)]
pub struct Surface {
    up: [Glide; 2],
    quick: [Quick; 2],
    /// The force's square before it is turned down, averaged, Nm².
    shaking: f32,
    round: [f32; 2],
    pub tally: Tally,
}

impl Surface {
    /// The torque now, Nm, positive to the right. `amount` the setting, 1 = 100%. `landing`: the landing thump speaks for
    /// what the suspension does.
    pub fn step(&mut self, dt: f32, fronts: Option<Fronts>, speed: f32, landing: bool, amount: f32) -> f32 {
        let dt = dt.clamp(0.0005, 0.1);
        let speed = speed.abs();
        let Some(f) = fronts.filter(|_| amount > 0.0) else {
            *self = Surface { tally: self.tally, ..Default::default() };
            return 0.0;
        };
        let v: [f32; 2] = std::array::from_fn(|i| {
            // a wheel in the air, or just down again, says nothing
            let up = if landing { 0.0 } else { f.up[i].unwrap_or(0.0) };
            // the line from one reading to the next is also what lets a knock build up instead of jumping
            let up = self.up[i].step(dt, up);
            self.quick[i].step(dt, up)
        });
        // toward the side that comes up: a kerb holds that wheel back. (Both together are left as they are: they have no side,
        // and less of one half would push to one all the time.)
        let hit = v.map(|v| if v < 0.0 { v * DROPS } else { v });
        let raw = SIDE * (hit[1] - hit[0]) + BOTH * (v[0] + v[1]) / 2.0;
        let mut to = raw;
        for r in &mut self.round {
            *r += (to - *r) * (dt / (dt + ROUND));
            to = *r;
        }
        let curve = |raw: f32| MOST * (raw / MOST).tanh() * smoothstep(0.5, 6.0, speed);
        let (road, soft) = (curve(raw), curve(self.round[1]));
        let rounded = smoothstep(ROUNDED.0, ROUNDED.1, self.shaking.sqrt());
        self.shaking += (road * road - self.shaking) * (dt / OVER).min(1.0);
        let down = (STEADY / self.shaking.sqrt().max(1e-6)).min(1.0);
        let nm = (road + (soft - road) * rounded) * down * amount;
        if speed > 2.0 {
            let on_loose = f.rough.iter().any(|r| *r > 0.0);
            let on = if on_loose { &mut self.tally.loose } else { &mut self.tally.road };
            *on = (on.0 + 1, on.1 + f64::from(nm * nm));
            self.tally.moved[usize::from(on_loose)] += f64::from((v[0] * v[0] + v[1] * v[1]) / 2.0);
            self.tally.hardest = self.tally.hardest.max(nm.abs());
            self.tally.down = Some(self.tally.down.unwrap_or(1.0).min(down));
            self.tally.rounded = self.tally.rounded.max(rounded);
        }
        nm
    }

    pub fn take_tally(&mut self) -> Tally {
        std::mem::take(&mut self.tally)
    }
}

/// The tally in words, for the log; `None` when the car did not roll.
pub fn tell(n: &Tally) -> Option<String> {
    let mean = |steps: u32, sum: f64| (sum / f64::from(steps.max(1))).sqrt();
    let all = n.road.0 + n.loose.0;
    (all > 0).then(|| {
        format!(
            "on a road {:.2} Nm on average (the front wheels moving {:.3} m/s by themselves), on loose ground {:.2} Nm ({:.3} m/s, {:.0}% of the way), the hardest {:.2} Nm, turned down to {:.0}% and its bumps rounded off by {:.0}% at the most",
            mean(n.road.0, n.road.1),
            mean(n.road.0, n.moved[0]),
            mean(n.loose.0, n.loose.1),
            mean(n.loose.0, n.moved[1]),
            100.0 * f64::from(n.loose.0) / f64::from(all),
            n.hardest,
            100.0 * n.down.unwrap_or(1.0),
            100.0 * n.rounded
        )
    })
}

// ------------------------------------------------------------------------------------------------------- the wet road

/// The grip the ground gives a tyre (the game's own, 1 on a dry road): from here it counts as wet, and here fully. His logs:
/// 0.98 with the road 1% wet, 0.95 at 10%, 0.92 at 12%, 0.78 with a wet road held.
const WET_GRIP: (f32, f32) = (0.97, 0.78);
/// The game's own road wetness has to say so too (0..1): other grounds may grip less when dry.
const WET_ROAD: f32 = 0.03;

/// How much grip the wet takes from one tyre, 0..1. `rough`: loose ground, which grips less for its own reasons.
pub fn how_wet(ground_grip: f32, rough: bool, road_wetness: f32) -> f32 {
    if rough || !ground_grip.is_finite() || !road_wetness.is_finite() || road_wetness < WET_ROAD {
        return 0.0;
    }
    ((WET_GRIP.0 - ground_grip) / (WET_GRIP.0 - WET_GRIP.1)).clamp(0.0, 1.0)
}

/// The share of the steering force that goes in a full slide on a fully wet road, at 100% and at most.
const LIGHTER: (f32, f32) = (0.45, 0.70);
/// What the wet did, for the log.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct WetTally {
    pub wettest: f32,
    /// Seconds rolling in the wet, and of them with the fronts sliding.
    pub secs: f32,
    pub slid: f32,
    /// The least share of the steering force that was left, as a share taken away.
    pub taken: f32,
}

/// The front tyres losing their grip on a wet road: the wheel goes light sooner and further than on a dry one, and has its
/// weight back as soon as they bite. All of it from the game's own grip and slip; driving straight changes nothing.
///
/// 0.72.0 and 0.72.1 had a made-up shudder while they slide, 0.25 and then 0.50 Nm: DrDraxon hardly felt either, and more
/// would have been the notchy feel again.
#[derive(Clone, Copy, Debug, Default)]
pub struct WetRoad {
    wet: f32,
    taken: f32,
    pub tally: WetTally,
}

impl WetRoad {
    /// The share of the steering force that stays. `wet` 0..1; `slip` the fronts' slip over their
    /// grip peak (1 there), `known` 0..1 how sure that peak is.
    pub fn step(&mut self, dt: f32, wet: f32, slip: f32, known: f32, speed: f32, amount: f32) -> f32 {
        let dt = dt.clamp(0.0005, 0.1);
        let ease = |now: &mut f32, to: f32, secs: f32| *now += (to - *now) * (dt / (dt + secs));
        let on = known.clamp(0.0, 1.0) * smoothstep(3.0, 8.0, speed.abs());
        // (a torn reading says dry for a round)
        ease(&mut self.wet, wet.clamp(0.0, 1.0), 0.10);
        let (w, u) = (self.wet, slip.abs());
        let begins = 1.0 - 0.4 * w;
        let gone = smoothstep(begins, begins + 0.6, u);
        ease(&mut self.taken, (LIGHTER.0 * amount).min(LIGHTER.1) * w * gone * on, 0.03);
        if w > 0.02 && speed.abs() > 2.0 {
            let n = &mut self.tally;
            n.wettest = n.wettest.max(w);
            n.secs += dt;
            n.slid += if u > 1.0 { dt } else { 0.0 };
            n.taken = n.taken.max(self.taken);
        }
        1.0 - self.taken
    }

    /// In words, for the log; `None` when nothing was wet.
    pub fn tell(&mut self) -> Option<String> {
        let n = std::mem::take(&mut self.tally);
        (n.secs > 0.0).then(|| {
            format!(
                "the wet took up to {:.0}% of what it can from the front tyres' grip, {:.0} s of it; they slid for {:.1} s, the wheel down to {:.0}% of its force",
                100.0 * n.wettest,
                n.secs,
                n.slid,
                100.0 * (1.0 - n.taken)
            )
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DT: f32 = 0.0085;

    fn on(up: [f32; 2], rough: [f32; 2]) -> Option<Fronts> {
        Some(Fronts { up: up.map(Some), rough, ..Default::default() })
    }
    fn strength(v: &[f32]) -> f32 {
        (v.iter().map(|x| x * x).sum::<f32>() / v.len() as f32).sqrt()
    }
    fn most(v: &[f32]) -> f32 {
        v.iter().fold(0.0, |m, x| if x.abs() > f32::abs(m) { *x } else { m })
    }
    fn drive(secs: f32, speed: f32, amount: f32, at: impl Fn(f32) -> ([f32; 2], [f32; 2])) -> Vec<f32> {
        let mut s = Surface::default();
        (0..(secs / DT) as usize)
            .map(|i| {
                // the game says something new every 17 ms
                let (up, rough) = at((i as f32 * DT / 0.017).floor() * 0.017);
                s.step(DT, on(up, rough), speed, false, amount)
            })
            .collect()
    }
    /// A wheel that goes up a kerb at `v` m/s for 50 ms, a second in.
    fn kerb(v: f32) -> impl Fn(f32) -> f32 {
        move |t| if (1.0..1.05).contains(&t) { v } else { 0.0 }
    }

    /// DrDraxon on 0.71.1: dirt had our own pattern on top of the real bumps, "like being close to a screen door".
    #[test]
    fn dirt_played_bumps_of_its_own_beside_the_real_ones() {
        let still = drive(20.0, 12.0, 1.0, |_| ([0.0; 2], [1.0; 2]));
        assert_eq!(strength(&still), 0.0, "the wheels do not move: nothing is made up");
        let real = |t: f32| [0.5 * (t * 40.0).sin(), 0.5 * (t * 53.0).sin()];
        let (dirt, road) = (drive(5.0, 12.0, 1.0, |t| (real(t), [1.0; 2])), drive(5.0, 12.0, 1.0, |t| (real(t), [0.0; 2])));
        assert_eq!(dirt, road, "the same movement feels the same on every ground");
    }

    /// ... and every knock was at full size from one round to the next.
    #[test]
    fn a_knock_builds_up_instead_of_jumping() {
        let v = drive(2.0, 15.0, 1.0, |t| ([0.0, kerb(1.8)(t)], [0.0; 2]));
        let step = v.windows(2).map(|w| (w[1] - w[0]).abs()).fold(0.0, f32::max);
        assert!(most(&v) > 0.6, "still a knock: {}", most(&v));
        assert!(step < 0.8 * most(&v), "a step of {step} in a knock of {}", most(&v));
    }

    #[test]
    fn a_road_ripple_a_bump_and_a_kerb_are_one_scale() {
        let ripple = strength(&drive(10.0, 20.0, 1.0, |t| ([0.07 * (t * 50.0).sin(), 0.0], [0.0; 2])));
        assert!((0.02..0.15).contains(&ripple), "{ripple}");
        let at = |v: f32| most(&drive(2.0, 15.0, 1.0, |t| ([kerb(v)(t), 0.0], [0.0; 2]))).abs();
        assert!(at(0.3) > ripple && at(0.8) > 1.5 * at(0.3) && at(2.0) > 1.2 * at(0.8) && at(3.0) <= MOST, "{} {} {}", at(0.3), at(0.8), at(2.0));
    }

    #[test]
    fn a_kerb_knocks_toward_the_side_that_hits_it() {
        let l = drive(2.0, 15.0, 1.0, |t| ([kerb(1.6)(t), 0.0], [0.0; 2]));
        let r = drive(2.0, 15.0, 1.0, |t| ([0.0, kerb(1.6)(t)], [0.0; 2]));
        assert!(most(&l) < -0.5 && most(&r) > 0.5, "{} {}", most(&l), most(&r));
    }

    #[test]
    fn a_shaking_road_pushes_to_no_side() {
        let v = drive(20.0, 15.0, 1.0, |t| ([0.6 * (t * 45.0).sin(), 0.6 * (t * 61.0).sin()], [1.0; 2]));
        let mean = v.iter().sum::<f32>() / v.len() as f32;
        assert!(mean.abs() < 0.02, "{mean}");
    }

    #[test]
    fn the_body_rolling_from_side_to_side_is_not_the_road() {
        // a flick from one drift into the next, a second for there and back
        let v = drive(4.0, 20.0, 1.0, |t| {
            let v = 0.25 * (t * std::f32::consts::TAU).sin();
            ([v, -v], [0.0; 2])
        });
        assert!(most(&v[200..]).abs() < 0.15, "{}", most(&v[200..]));
    }

    #[test]
    fn ground_that_shakes_all_the_time_leaves_the_tyres_in_charge() {
        let v = drive(10.0, 15.0, 1.0, |t| ([1.2 * (t * 45.0).sin(), 1.2 * (t * 61.0).sin()], [1.0; 2]));
        let later = strength(&v[v.len() / 2..]);
        assert!((0.12..0.35).contains(&later), "still there, and no more: {later}");
        assert!(strength(&drive(10.0, 15.0, 2.0, |t| ([1.2 * (t * 45.0).sin(), 0.0], [1.0; 2]))) > 1.5 * later, "the setting still counts");
    }

    /// DrDraxon's recording of 0.72.0 on dirt: Road feel jumped by over 0.2 Nm from one round to the next all the time.
    #[test]
    fn dirt_came_as_steps_instead_of_bumps() {
        let bumps = |t: f32| [0.6 * (t * 45.0).sin() + 0.3 * (t * 97.0).sin(), 0.6 * (t * 61.0).sin() + 0.3 * (t * 113.0).cos()];
        let v = drive(12.0, 13.0, 1.0, |t| (bumps(t), [1.0; 2]));
        let jump = |v: &[f32]| v.windows(2).map(|w| (w[1] - w[0]).abs()).fold(0.0, f32::max);
        // the first tenth of a second is still a knock, two seconds on it is ground that shakes
        let (first, later) = (jump(&v[..30]), jump(&v[v.len() / 2..]));
        assert!(later < 0.2 && later < 0.6 * first, "{first} at first, {later} later");
        assert!(strength(&v[v.len() / 2..]) > 0.1, "the bumps are still there: {}", strength(&v[v.len() / 2..]));
    }

    #[test]
    fn standing_still_or_switched_off_there_is_nothing() {
        assert_eq!(strength(&drive(2.0, 0.0, 1.0, |t| ([(t * 40.0).sin(), 0.0], [1.0; 2]))), 0.0);
        assert_eq!(strength(&drive(2.0, 20.0, 0.0, |t| ([(t * 40.0).sin(), 0.0], [1.0; 2]))), 0.0);
        assert_eq!(Surface::default().step(DT, None, 20.0, false, 1.0), 0.0);
        assert_eq!(tell(&Tally::default()), None);
    }

    #[test]
    fn a_landing_is_left_to_the_landing_thump() {
        let mut s = Surface::default();
        for _ in 0..30 {
            assert_eq!(s.step(DT, on([3.0, 1.0], [0.0; 2]), 20.0, true, 1.0), 0.0);
        }
    }

    #[test]
    fn the_wet_is_read_from_the_grip_and_not_mixed_up_with_dirt() {
        // the grips from his logs, with the road wetness they came with
        assert_eq!(how_wet(0.98, false, 0.01), 0.0);
        let damp = how_wet(0.92, false, 0.12);
        assert!((0.15..0.4).contains(&damp), "{damp}");
        assert_eq!(how_wet(0.78, false, 1.0), 1.0);
        assert_eq!(how_wet(0.63, true, 1.0), 0.0, "dirt");
        assert_eq!(how_wet(0.80, false, 0.0), 0.0, "a dry ground that grips less");
        assert_eq!((how_wet(f32::NAN, false, 1.0), how_wet(0.78, false, f32::NAN)), (0.0, 0.0));
    }

    /// The share left after `secs` of the same.
    fn wet(w: &mut WetRoad, secs: f32, wet: f32, slip: f32) -> f32 {
        (0..(secs / DT) as usize).map(|_| w.step(DT, wet, slip, 1.0, 20.0, 1.0)).last().unwrap()
    }

    #[test]
    fn a_wet_front_goes_light_sooner_and_bites_again() {
        let mut w = WetRoad::default();
        assert_eq!(wet(&mut w, 2.0, 1.0, 0.1), 1.0, "straight ahead: nothing");
        let warning = wet(&mut w, 1.0, 1.0, 0.95);
        assert!(warning < 0.85, "lighter before it slides: {warning}");
        let slide = wet(&mut w, 2.0, 1.0, 2.0);
        assert!((0.5..0.6).contains(&slide), "{slide}");
        wet(&mut w, 0.12, 1.0, 0.3);
        let back = wet(&mut w, 0.03, 1.0, 0.3);
        assert!(back > 0.97, "the weight is back in 0.15 s: {back}");
        assert!(w.tell().unwrap().contains("they slid for 2.0 s"));
        assert_eq!(w.tell(), None);
    }

    #[test]
    fn a_dry_road_is_untouched_and_a_damp_one_only_a_little() {
        assert_eq!(wet(&mut WetRoad::default(), 2.0, 0.0, 3.0), 1.0);
        let damp = wet(&mut WetRoad::default(), 2.0, 0.25, 3.0);
        assert!((0.85..0.95).contains(&damp), "{damp}");
        let mut unread = WetRoad::default();
        assert_eq!(unread.step(DT, 1.0, 3.0, 0.0, 20.0, 1.0), 1.0, "the grip peak not read yet");
    }

    #[test]
    fn a_force_that_came_in_steps_comes_as_a_line() {
        // a corner building up, a reading every 25 ms
        let mut g = Glide::default();
        let (mut last, mut worst, mut held) = (0.0f32, 0.0f32, 0.0f32);
        let mut stood = 0.0f32;
        for i in 0..400 {
            let t = i as f32 * DT;
            let reading = (t / 0.025).floor() * 0.025 * 4.0;
            let now = g.step(DT, reading);
            if i > 40 {
                worst = worst.max(now - last);
                held = held.max((reading - stood).abs());
                assert!(now <= reading + 1e-4 && t * 4.0 - now < 4.0 * 0.065, "no overshoot, at most two readings behind: {now} at {t}");
            }
            (last, stood) = (now, reading);
        }
        assert!(held > 0.09 && worst < 0.065, "steps of {held}, now {worst}");
    }

    #[test]
    fn it_gets_there_and_stays() {
        let mut g = Glide::default();
        g.step(DT, 0.0);
        for _ in 0..3 {
            g.step(DT, 1.0);
        }
        for _ in 0..3 {
            g.step(DT, 1.0);
        }
        assert_eq!(g.step(DT, 1.0), 1.0);
    }
}
