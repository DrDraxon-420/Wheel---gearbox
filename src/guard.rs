//! Force safety: the last look at the force before it goes to the wheel. Two things, one switch:
//!
//! - **Ease in.** After half a second or more without forces from the car (a pause, a menu, getting in, the wheel taken
//!   back from a controller) they come back over a second instead of at once.
//! - **Cut.** When the force and the rim show that the force is driving the wheel to the end of its travel, the force
//!   goes to nothing for a moment and comes back slowly.
//!
//! What tells a runaway wheel from a driver: a driver turning hard slows down against the force, and the soft lock stops
//! the rim within a few degrees. A wheel whose force direction is set the wrong way is pulled along instead: it is
//! still moving well past the soft lock, or it hits the end of the steering faster and faster against a force that
//! should hold it back. A drift spins the rim to the countersteer by itself, on purpose, so a sliding car is only looked
//! at past the soft lock.
//!
//! gta6-wheel (kipavy) and WheelFFB (gorys4121) both have a guard like this: the idea is theirs, the rules here are our
//! own and made for a force that comes from the tyres.

use crate::ffb::smoothstep;

/// Without the car's forces this long (s) they ease in again, over this long (s).
const AWAY: f32 = 0.5;
const EASE: f32 = 1.0;
/// A cut takes the force away in this time (s), keeps it away this long, and longer when it happened within the last minute.
const DROP: f32 = 0.08;
const HOLD: f32 = 1.5;
const HOLD_AGAIN: f32 = 4.0;
const AGAIN_WITHIN: f32 = 60.0;
/// Forces smaller than this (share of full) push no wheel away.
const PUSH: f32 = 0.15;
/// The rim's speed (degrees a second) that starts a run away from the centre, and how long a run survives a pause (s).
const RUN_FROM: f32 = 60.0;
const RUN_PAUSE: f32 = 0.1;
/// Past the soft lock this far (degrees) and still moving out at this speed or more, and faster than it went in: the
/// wall is not slowing the rim down, it pulls it along. (A light rim let go in a drift goes this far in too, but slower
/// all the way.)
const PAST_WALL: f32 = 60.0;
const PAST_WALL_SPEED: f32 = 200.0;
/// A run this long (degrees), the last [`PUSHED`] of it under one and the same push, that hits the end of the steering
/// at this speed or more.
const RUN_LENGTH: f32 = 150.0;
const PUSHED: f32 = 100.0;
const SLAM_SPEED: f32 = 800.0;
/// Getting faster: this much over the speed before.
const SPEEDING_UP: f32 = 1.1;
/// Pushed outward by the force itself: a run of [`RUN_LENGTH`] that ends this far from the centre.
const PUSHED_TO: f32 = 180.0;
/// Below this speed forward (m/s) only the soft lock's rule counts (parking is all quick turns to full lock).
const DRIVING: f32 = 3.0;
/// The car counts as sliding this long (s) after it stopped: catching a slide swings the rim back past the centre.
const SLID: f32 = 1.0;

/// One step's view of the wheel and the car.
#[derive(Clone, Copy, Debug, Default)]
pub struct Look {
    /// The car's forces are live: driving, the game answering, not paused.
    pub live: bool,
    /// The constant force about to be sent, -1..1, positive to the right.
    pub force: f32,
    /// The rim, degrees from the centre, right positive, and how far past the end of the steering it is (0 inside).
    pub rim_deg: f32,
    pub past_deg: f32,
    /// The rim is at the end of the car's steering, or past it.
    pub at_end: bool,
    /// Forward speed, m/s.
    pub speed: f32,
    pub sliding: bool,
}

/// What happened in a step, for the log and the screen.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Event {
    /// The forces start to ease in, after this long without (s; infinite the first time).
    EaseIn(f32),
    Cut(Cut),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Cut {
    pub why: Why,
    /// How far the rim ran in one go (degrees), where it was, and its speed then (degrees a second).
    pub ran: f32,
    pub at: f32,
    pub speed: f32,
    pub force: f32,
    /// It happened within the last minute already.
    pub again: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Why {
    /// The soft lock's wall pushed back and the rim went on through it.
    ThroughTheWall,
    /// Faster and faster against the force, into the end of the steering.
    AgainstTheForce,
    /// The force itself pushed the rim outward, without a slide.
    WithTheForce,
}

impl Why {
    /// The force works the other way round on this wheel: Reverse force direction is set wrong.
    pub fn reversed(self) -> bool {
        self != Why::WithTheForce
    }
}

/// The line for the log, and what to show on the screen: `flip` is Reverse force direction as it is set now.
pub fn tell(e: &Event, flip: bool) -> (String, Option<String>) {
    match e {
        Event::EaseIn(away) => (
            format!("force safety: the forces come back over {EASE:.0} s{}", if away.is_finite() { format!(" ({away:.1} s without)") } else { String::new() }),
            None,
        ),
        Event::Cut(c) => {
            let why = match c.why {
                Why::ThroughTheWall => "the soft lock pulled it on instead of stopping it",
                Why::AgainstTheForce => "faster and faster against the force",
                Why::WithTheForce => "the force pushed it there without a slide",
            };
            let other = if flip { "off" } else { "on" };
            let hint = if c.why.reversed() { format!("; the force looks the wrong way round for this wheel: try Reverse force direction {other} (Wheel & pedals page)") } else { String::new() };
            (
                format!(
                    "force safety: cut the force for {} s: the wheel ran {:.0} degrees away from the centre, to {:+.0} at {:.0} degrees a second, under {:+.0}% force ({why}){}{hint}",
                    if c.again { HOLD_AGAIN } else { HOLD },
                    c.ran,
                    c.at,
                    c.speed,
                    c.force * 100.0,
                    if c.again { ", again within a minute" } else { "" }
                ),
                Some(if c.why.reversed() { format!("wheel ran away, force cut: try Reverse force direction {other}") } else { "wheel ran away: force cut for a moment".to_string() }),
            )
        }
    }
}

/// The rim moving away from the centre in one go.
#[derive(Clone, Copy, Debug)]
struct Run {
    side: f32,
    /// Where it started (degrees from the centre), how far out it got, and for how long it has not got further.
    from: f32,
    peak: f32,
    still: f32,
    /// Which way the force pushes (0 for hardly), and since where.
    push: f32,
    push_from: f32,
    /// The speed outward over the last steps, and when the rim went past the end of the steering.
    before: [f32; 8],
    went_past: Option<f32>,
}

#[derive(Debug)]
pub struct Guard {
    away: f32,
    ease: f32,
    slid: f32,
    rim: Option<f32>,
    dps: f32,
    run: Option<Run>,
    /// Seconds into a cut, how long this one holds, and whether the rim still sits at the end.
    cut: Option<(f32, f32)>,
    since_cut: f32,
    pub eased: u32,
    pub cuts: u32,
}

impl Default for Guard {
    fn default() -> Self {
        Guard { away: f32::INFINITY, ease: 0.0, slid: 0.0, rim: None, dps: 0.0, run: None, cut: None, since_cut: f32::INFINITY, eased: 0, cuts: 0 }
    }
}

impl Guard {
    /// The wheel was away (a controller drove, its driver restarted): the next forces ease in.
    pub fn restart(&mut self) {
        (self.away, self.run, self.cut) = (f32::INFINITY, None, None);
    }

    /// One step of `dt` seconds. Returns the share of the car's forces to send and the share of the soft lock's wall
    /// (it never eases in: it only stops the rim), with what happened.
    pub fn step(&mut self, dt: f32, l: &Look) -> (f32, f32, Option<Event>) {
        let mut event = None;
        self.since_cut += dt;
        if l.live {
            if self.away >= AWAY {
                self.ease = 0.0;
                self.eased += 1;
                event = Some(Event::EaseIn(self.away));
            }
            self.away = 0.0;
            self.ease = (self.ease + dt / EASE).min(1.0);
        } else {
            self.away += dt;
        }
        self.slid = if l.sliding { SLID } else { (self.slid - dt).max(0.0) };
        let step = dt.clamp(0.0005, 0.1);
        if let Some(last) = self.rim.replace(l.rim_deg) {
            self.dps += ((l.rim_deg - last) / step - self.dps) * (step / (step + 0.01));
        }
        let cut = match self.cut.as_mut() {
            Some((t, hold)) => {
                // not back while the rim still sits where the force took it
                *t = if l.at_end && *t <= *hold { (*t + dt).min(*hold) } else { *t + dt };
                let share = if *t < *hold { 1.0 - (*t / DROP).min(1.0) } else { smoothstep(0.0, EASE, *t - *hold) };
                if *t >= *hold + EASE {
                    self.cut = None;
                }
                share
            }
            None => {
                if let Some((why, ran)) = self.runaway(step, l) {
                    let again = self.since_cut < AGAIN_WITHIN;
                    self.cut = Some((0.0, if again { HOLD_AGAIN } else { HOLD }));
                    (self.since_cut, self.run) = (0.0, None);
                    self.cuts += 1;
                    event = Some(Event::Cut(Cut { why, ran, at: l.rim_deg, speed: self.dps.abs(), force: l.force, again }));
                }
                1.0
            }
        };
        (smoothstep(0.0, 1.0, self.ease) * cut, cut, event)
    }

    /// Follows the rim; the reason and the length of the run once the force is driving it away.
    fn runaway(&mut self, dt: f32, l: &Look) -> Option<(Why, f32)> {
        let (side, out) = (l.rim_deg.signum(), l.rim_deg.abs());
        let outward = self.dps * side;
        let push = if l.force.abs() >= PUSH { l.force.signum() } else { 0.0 };
        let going = self.run.filter(|r| r.side == side && r.still < RUN_PAUSE && out > r.peak - 5.0);
        let Some(mut run) = going else {
            self.run = (outward > RUN_FROM && self.ease >= 1.0).then_some(Run { side, from: out, peak: out, still: 0.0, push, push_from: out, before: [outward; 8], went_past: None });
            return None;
        };
        run.still = if out > run.peak + 0.2 { 0.0 } else { run.still + dt };
        run.peak = run.peak.max(out);
        // Past the end the wall takes over from the tyres: the push of the run is the one up to there.
        if l.past_deg == 0.0 {
            run.went_past = None;
            if push != run.push {
                (run.push, run.push_from) = (push, out);
            }
        } else {
            run.went_past.get_or_insert(outward);
        }
        let was = run.before[0];
        run.before.rotate_left(1);
        run.before[7] = outward;
        self.run = Some(run);
        let ran = run.peak - run.from;
        if l.past_deg.abs() >= PAST_WALL {
            let pulled = run.went_past.is_some_and(|v| outward >= (v * SPEEDING_UP).max(PAST_WALL_SPEED));
            return (pulled && l.force * side <= -0.3).then_some((Why::ThroughTheWall, ran));
        }
        if l.speed < DRIVING || self.slid > 0.0 || ran < RUN_LENGTH || out - run.push_from < PUSHED || l.past_deg != 0.0 {
            return None;
        }
        if run.push == side {
            return (out >= PUSHED_TO).then_some((Why::WithTheForce, ran));
        }
        let slam = l.at_end && outward >= SLAM_SPEED && outward >= was * SPEEDING_UP;
        (run.push == -side && slam).then_some((Why::AgainstTheForce, ran))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DT: f32 = 0.008;

    fn at_rest() -> Look {
        Look { live: true, speed: 20.0, ..Look::default() }
    }

    /// A guard past its first ease-in.
    fn ready() -> Guard {
        let mut g = Guard::default();
        for _ in 0..150 {
            g.step(DT, &at_rest());
        }
        assert_eq!(g.step(DT, &at_rest()), (1.0, 1.0, None));
        g
    }

    #[test]
    fn the_force_eases_in_after_a_pause_and_not_after_a_missed_reading() {
        let mut g = Guard::default();
        let (share, wall, event) = g.step(DT, &at_rest());
        assert!(share < 0.01 && wall == 1.0, "{share}");
        assert_eq!(event, Some(Event::EaseIn(f32::INFINITY)));
        let mut last = share;
        for _ in 0..130 {
            let (s, _, e) = g.step(DT, &at_rest());
            assert!(s >= last && s - last < 0.02 && e.is_none(), "no step: {last} to {s}");
            last = s;
        }
        assert_eq!(last, 1.0);
        let away = Look { live: false, ..at_rest() };
        for _ in 0..50 {
            g.step(DT, &away); // 0.4 s
        }
        assert_eq!(g.step(DT, &at_rest()).0, 1.0, "a moment without readings is no pause");
        for _ in 0..80 {
            g.step(DT, &away);
        }
        let (s, _, e) = g.step(DT, &at_rest());
        assert!(s < 0.01 && matches!(e, Some(Event::EaseIn(t)) if (0.6..0.7).contains(&t)), "{s} {e:?}");
        assert_eq!(g.eased, 2);
    }

    /// A rim with some weight, a base of `nm` at full force, a car whose tyres push it back to the centre (or whatever
    /// `tyres` says), the soft lock `end` degrees out and the wheel's own stop at `stop`. `reversed`: the wheel plays
    /// the force the other way round. `hand` is the driver's torque.
    struct Rig {
        deg: f32,
        dps: f32,
        /// The furthest out it got.
        far: f32,
        nm: f32,
        /// How hard the rim is to get going, kg m².
        weight: f32,
        end: f32,
        stop: f32,
        reversed: bool,
        speed: f32,
        sliding: bool,
    }

    impl Rig {
        fn new() -> Rig {
            Rig { deg: 0.0, dps: 0.0, far: 0.0, nm: 3.9, weight: 0.02, end: 270.0, stop: 450.0, reversed: false, speed: 20.0, sliding: false }
        }

        /// Runs `secs`; the cuts on the way.
        fn run(&mut self, g: &mut Guard, secs: f32, tyres: impl Fn(f32) -> f32, hand: impl Fn(f32, f32, f32) -> f32) -> Vec<Cut> {
            let mut cuts = Vec::new();
            for k in 0..(secs / DT) as usize {
                let past = if self.deg.abs() > self.end && self.end < self.stop { self.deg - self.end * self.deg.signum() } else { 0.0 };
                let wall = -(past / self.end / 0.06).clamp(-1.0, 1.0) * (4.0 / self.nm).min(1.0);
                let car = (tyres(self.deg) - 0.0005 * self.dps / self.nm).clamp(-1.0, 1.0);
                let l = Look {
                    live: true,
                    force: (car + wall).clamp(-1.0, 1.0),
                    rim_deg: self.deg,
                    past_deg: past,
                    at_end: self.deg.abs() >= 0.97 * self.end,
                    speed: self.speed,
                    sliding: self.sliding,
                };
                let (share, wall_share, e) = g.step(DT, &l);
                if let Some(Event::Cut(c)) = e {
                    cuts.push(c);
                }
                let sent = (car * share + wall * wall_share).clamp(-1.0, 1.0) * if self.reversed { -1.0 } else { 1.0 };
                for i in 0..8 {
                    let t = k as f32 * DT + i as f32 * DT / 8.0;
                    let friction = -0.15 * (self.dps / 20.0).clamp(-1.0, 1.0);
                    let torque = sent * self.nm + hand(t, self.deg, self.dps) + friction;
                    self.dps += (torque / self.weight).to_degrees() * DT / 8.0;
                    self.deg += self.dps * DT / 8.0;
                    self.far = self.far.max(self.deg.abs());
                    if self.deg.abs() > self.stop {
                        self.deg = self.stop * self.deg.signum();
                        self.dps = 0.0;
                    }
                }
            }
            cuts
        }
    }

    /// Bases and rims: a Logitech or Thrustmaster, a Moza R3 with a light and a heavy rim, an R9, a strong direct drive.
    const WHEELS: [(f32, f32); 6] = [(2.2, 0.03), (3.9, 0.012), (3.9, 0.03), (9.0, 0.02), (9.0, 0.05), (15.0, 0.05)];

    /// The tyres pull to the centre, about 60% of full force from 90 degrees on.
    fn cornering(deg: f32) -> f32 {
        -(deg / 90.0).clamp(-1.0, 1.0) * 0.6
    }

    /// A hand that turns the rim to `to(t)` degrees, with at most `nm` of torque.
    fn hand_to(nm: f32, to: impl Fn(f32) -> f32) -> impl Fn(f32, f32, f32) -> f32 {
        move |t, deg, dps| ((to(t) - deg) * 0.15 - dps * 0.012).clamp(-nm, nm)
    }

    #[test]
    fn a_wheel_with_the_force_the_wrong_way_round_is_cut_before_it_hits_its_stop() {
        // hands off, a nudge: the force the wrong way round takes the rim to the end
        for (nm, weight) in WHEELS {
            let (mut g, mut rig) = (ready(), Rig { reversed: true, deg: 20.0, nm, weight, ..Rig::new() });
            let cuts = rig.run(&mut g, 1.4, cornering, |_, _, _| 0.0);
            assert_eq!(cuts.len(), 1, "{nm} Nm, {weight}: {cuts:?}");
            assert!(cuts[0].why.reversed() && !cuts[0].again && cuts[0].at < 420.0, "{nm} Nm, {weight}: {cuts:?}");
        }
        let (mut g, mut rig) = (ready(), Rig { reversed: true, deg: 20.0, ..Rig::new() });
        rig.run(&mut g, 1.4, cornering, |_, _, _| 0.0);
        assert_eq!(g.cuts, 1);
        // still at the end 5 s later: the force stays away until the rim is brought back
        rig.run(&mut g, 5.0, cornering, |_, _, _| 0.0);
        assert!(rig.deg > 270.0 && g.cut.is_some_and(|(t, h)| t <= h + DT), "{} {:?}", rig.deg, g.cut);
        // brought back by hand: the force returns slowly, runs away again, and is cut for longer
        rig.run(&mut g, 1.0, cornering, hand_to(4.0, |_| 30.0));
        let cuts = rig.run(&mut g, 4.0, cornering, |_, _, _| 0.0);
        assert!(cuts.len() == 1 && cuts[0].again, "{cuts:?}");
        assert_eq!(g.cuts, 2);
    }

    #[test]
    fn the_wrong_way_round_is_also_seen_on_a_full_range_wheel_without_a_soft_lock() {
        for (nm, weight) in WHEELS {
            let (mut g, mut rig) = (ready(), Rig { reversed: true, deg: 20.0, end: 450.0, nm, weight, ..Rig::new() });
            let cuts = rig.run(&mut g, 1.4, cornering, |_, _, _| 0.0);
            assert!(cuts.len() == 1 && cuts[0].why == Why::AgainstTheForce, "{nm} Nm, {weight}: {cuts:?}");
        }
    }

    #[test]
    fn parked_against_the_soft_lock_the_wrong_way_round_is_seen_too() {
        let (mut g, mut rig) = (ready(), Rig { reversed: true, speed: 0.0, ..Rig::new() });
        let cuts = rig.run(&mut g, 2.0, |_| 0.0, hand_to(2.0, |t| (t * 400.0).min(290.0)));
        assert!(cuts.len() == 1 && cuts[0].why == Why::ThroughTheWall, "{cuts:?}");
    }

    #[test]
    fn quick_hands_do_not_cut_the_force() {
        for (nm, (base, weight)) in [3.0, 6.0, 10.0].into_iter().flat_map(|n| WHEELS.map(|w| (n, w))) {
            for to in [120.0, 200.0, 270.0, 330.0] {
                // thrown to one side, held, and back to the other
                let (mut g, mut rig) = (ready(), Rig { nm: base, weight, ..Rig::new() });
                let cuts = rig.run(&mut g, 4.0, cornering, hand_to(nm, move |t| if t < 1.0 { 0.0 } else if t < 2.0 { to } else { -to }));
                assert!(cuts.is_empty(), "{nm} Nm to {to}, base {base} Nm, {weight}: {cuts:?}");
                // and a 900 degree wheel without a soft lock
                let (mut g, mut rig) = (ready(), Rig { end: 450.0, nm: base, weight, ..Rig::new() });
                let cuts = rig.run(&mut g, 4.0, cornering, hand_to(nm, move |t| if t < 1.0 { 0.0 } else if t < 2.0 { to * 1.6 } else { -to * 1.6 }));
                assert!(cuts.is_empty(), "{nm} Nm to {} without a soft lock, base {base} Nm, {weight}: {cuts:?}", to * 1.6);
            }
        }
    }

    #[test]
    fn a_drift_that_spins_the_wheel_to_the_countersteer_is_left_alone() {
        // the rear goes: the tyres swing the rim to 240 degrees by themselves, hands off, then back as the slide is caught
        for (nm, weight) in WHEELS {
            let (mut g, mut rig) = (ready(), Rig { nm, weight, sliding: true, ..Rig::new() });
            let cuts = rig.run(&mut g, 0.8, |deg| ((240.0 - deg) / 60.0).clamp(-0.9, 0.9), |_, _, _| 0.0);
            assert!(rig.far > 230.0, "{}", rig.far);
            assert!(cuts.is_empty(), "{nm} Nm, {weight}: {cuts:?}");
            rig.sliding = false;
            let cuts = rig.run(&mut g, 0.8, |deg| ((-200.0 - deg) / 60.0).clamp(-0.9, 0.9), |_, _, _| 0.0);
            assert!(cuts.is_empty(), "swinging back past the centre, {nm} Nm, {weight}: {cuts:?}");
        }
    }

    #[test]
    fn a_force_that_pushes_the_wheel_out_without_a_slide_is_cut() {
        let (mut g, mut rig) = (ready(), Rig { deg: 5.0, ..Rig::new() });
        let cuts = rig.run(&mut g, 1.0, |_| 0.7, |_, _, _| 0.0);
        assert!(cuts.len() == 1 && cuts[0].why == Why::WithTheForce && !cuts[0].why.reversed(), "{cuts:?}");
        assert!(cuts[0].at < 260.0, "before the end of the steering: {}", cuts[0].at);
    }

    #[test]
    fn the_message_says_which_way_to_set_the_force_direction() {
        let cut = Cut { why: Why::ThroughTheWall, ran: 300.0, at: 330.0, speed: 1500.0, force: -1.0, again: false };
        let (line, say) = tell(&Event::Cut(cut), false);
        assert!(line.contains("try Reverse force direction on") && say.unwrap().ends_with("Reverse force direction on"), "{line}");
        assert!(tell(&Event::Cut(cut), true).0.contains("try Reverse force direction off"));
        let pushed = tell(&Event::Cut(Cut { why: Why::WithTheForce, ..cut }), true);
        assert!(!pushed.0.contains("Reverse") && !pushed.1.unwrap().contains("Reverse"));
        assert_eq!(tell(&Event::EaseIn(f32::INFINITY), false), ("force safety: the forces come back over 1 s".to_string(), None));
    }

    #[test]
    fn after_a_cut_the_force_comes_back_slowly() {
        let (mut g, mut rig) = (ready(), Rig { deg: 5.0, ..Rig::new() });
        rig.run(&mut g, 1.0, |_| 0.7, |_, _, _| 0.0);
        assert_eq!(g.cuts, 1);
        let mut last = 0.0;
        let mut back = None;
        for k in 0..400 {
            let (s, _, _) = g.step(DT, &at_rest());
            assert!(s - last < 0.02, "no step");
            last = s;
            if s >= 1.0 && back.is_none() {
                back = Some(k as f32 * DT);
            }
        }
        assert!(back.is_some_and(|b| (1.0..3.0).contains(&b)), "{back:?}");
    }
}
