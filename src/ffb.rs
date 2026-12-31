//! What the force feedback is made from and how it is played: the car's readings ([`Telemetry`]), the force
//! ([`Forces`]) and the wheel's force-feedback device ([`FfbDriver`]). The force itself is worked out in `ffb3`.
//!
//! Sign convention everywhere: **positive = toward the wheel's right**. Telemetry follows the game's: x right,
//! y forward, z up, yaw rate positive turning left.

use std::time::{Duration, Instant};

use crate::haptic::{asking, Asked, Effect, Player};
use crate::profile::DeviceKey;
use crate::sdl::Sdl;

/// What the game said about the car.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Telemetry {
    /// Forward speed, m/s (negative when reversing).
    pub speed_fwd: f32,
    /// Sideways speed, m/s (positive = sliding to the right).
    pub speed_side: f32,
    /// Vertical speed in the car's frame, m/s.
    pub speed_up: f32,
    /// Turning rate, rad/s, positive turning left.
    pub yaw_rate: f32,
    pub in_air: bool,
    /// The front tyres, from the game's own wheel objects (the car map), when read.
    pub tyres: Option<Tyres>,
}

impl Telemetry {
    /// Sliding, or off the ground: the rear tyres past about 7 degrees of slip, or the car moving that far sideways.
    pub fn sliding(&self) -> bool {
        self.in_air || self.tyres.is_some_and(|t| t.rear_slip.abs() > 0.12) || self.speed_side.abs() > (0.12 * self.speed_fwd.abs()).max(1.0)
    }
}

/// The front tyres as the game has them.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Tyres {
    /// The front tyres' sideways slip angle, radians (the two averaged, only those touching the ground).
    pub slip: f32,
    /// The share of the front tyres touching the ground: 1 both, 0.5 one, 0 none.
    pub ground: f32,
    /// A front tyre locked or slipping under braking (1 locked), confirmed.
    pub lock: f32,
    /// The rear tyres' slip angle, radians.
    pub rear_slip: f32,
    /// The two front tyres' loads, newtons (left, right), and all four's together (None / 0 when not read).
    pub front_loads: Option<[f32; 2]>,
    pub total_load: f32,
    /// The two front tyres' sideways forces, newtons, right-positive (the game's, 0.20.1; None when not read).
    pub front_fy: Option<[f32; 2]>,
    /// Their lengthwise forces, newtons, forward-positive (None until `tug::Check` has seen that they are).
    pub front_fx: Option<[f32; 2]>,
    /// How rough the ground under the front tyres is, from the game's wheel data (None when not read): 0 on smooth road to
    /// about 1 on the roughest ground seen.
    pub rough: Option<f32>,
    /// How fast the two front wheels move up on their suspension and the water they stand in (None when not read).
    pub fronts: Option<crate::road_feel::Fronts>,
}

/// Where the wheel is, for the model.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Wheel {
    /// The steering input the game gets, -1..1, positive = right.
    pub input: f32,
    /// The car's steering lock, radians (full input turns the front wheels this far).
    pub lock_rad: f32,
    /// How far past the soft lock the rim is, as a share of the soft lock angle (signed, right +; 0 inside).
    pub beyond: f32,
}

pub fn smoothstep(lo: f32, hi: f32, x: f32) -> f32 {
    let t = ((x - lo) / (hi - lo)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Telemetry older than this counts as lost; the forces fade out.
pub const STALE_AFTER: Duration = Duration::from_millis(600);
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Forces {
    /// -1..1, positive pushes the wheel to the right.
    pub constant: f32,
    /// 0..1: how hard the centring spring pulls at full lock.
    pub spring: f32,
    /// 0..1.
    pub damper: f32,
    /// 0..1 vibration strength and its frequency.
    pub vibration: f32,
    pub vibration_hz: f32,
}

// ---------------------------------------------------------------------------------------------- playing it

const FULL: f32 = 32767.0;
/// Changes smaller than this (a share of full scale) are not worth another USB message: 0.004 Nm on a 3.9 Nm wheel. It was
/// 0.003 until 0.68.0: a force that built up slowly went out every second or third time, in bigger steps.
const MIN_CHANGE: f32 = 0.001;
/// The same for spring, damper and vibration.
const SLOW_CHANGE: f32 = 0.006;
/// Even without changes, send the state at least this often.
const REFRESH: Duration = Duration::from_millis(250);
/// Spring, damper and vibration change slowly: at most this often.
const SLOW_INTERVAL: Duration = Duration::from_millis(100);
/// And unchanged, each this often.
const SLOW_REFRESH: Duration = Duration::from_secs(1);

/// The effects are started again this long after their last start, once the steering force is under [`RENEW_BELOW`]...
///
/// Why (Biqjunior's Simagic Alpha EVO Sport, 2026-12-27: no force after "exactly 35 secs", F4 brings it back): SDL turns
/// our "forever" into 4294966296 microseconds, 999 short of the value Windows takes for forever. In milliseconds, cut to
/// 16 bits, that is 35.1 s. The wheel goes on saying the effects play, so asking it does not help.
const RENEW_AFTER: Duration = Duration::from_secs(20);
/// ...and at this age whatever the force is. Below 32.767 s too, where other wheels' timers are said to end.
const RENEW_LATEST: Duration = Duration::from_secs(28);
/// A share of full force.
const RENEW_BELOW: f32 = 0.10;
/// A start the wheel refused is tried again after this long.
const RENEW_RETRY: Duration = Duration::from_secs(1);

/// Where the steering force's updates went, for the log.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Timing {
    /// Sent to the wheel.
    pub sent: u32,
    /// Not sent although the force had changed: too soon after the last one.
    pub early: u32,
    /// Not sent because the force was the same, near enough.
    pub same: u32,
}

/// The wheel's force-feedback device with the four effects this plugin plays.
pub struct FfbDriver {
    dev: Box<dyn Player>,
    constant: Option<i32>,
    spring: Option<i32>,
    damper: Option<i32>,
    sine: Option<i32>,
    sent: Forces,
    sent_center: i16,
    sent_at: Instant,
    /// When spring, damper and vibration were last sent, each for itself.
    slow_at: [Instant; 3],
    /// Which effect [`FfbDriver::check_one`] asks about next.
    asked: usize,
    timing: Timing,
    failures: u32,
    /// Updates sent to the wheel and how many the driver refused, since the last [`FfbDriver::take_counts`].
    sent_count: u32,
    failed_count: u32,
    /// The steering force the wheel was last sent, a share of full (`sent` is overwritten to force a resend).
    playing_force: f32,
    /// The same with its sign, for the recording.
    last_force: f32,
    /// When all effects were last started, and when a renewal the wheel refused is tried again.
    started_at: Instant,
    retry_at: Option<Instant>,
}

impl FfbDriver {
    /// Opens the device through SDL and starts the effects at zero strength. The text says what the wheel supports.
    pub fn open(sdl: &mut Sdl, key: &DeviceKey, flip: bool) -> Result<(FfbDriver, String), String> {
        FfbDriver::start(Box::new(sdl.open_haptic(key)?), flip, Instant::now())
    }

    /// The same on a device that is already open.
    pub fn start(dev: Box<dyn Player>, flip: bool, now: Instant) -> Result<(FfbDriver, String), String> {
        let make = |e: Effect| {
            if !dev.supports(e) {
                return None;
            }
            let _a = asking(Asked::Make);
            let id = dev.create(e, flip).ok()?;
            let _a = asking(Asked::Start);
            dev.run(id).then_some(id)
        };
        let constant = make(Effect::Constant { level: 0 });
        let spring = make(Effect::Spring { coeff: 0, sat: 0, center: 0 });
        let damper = make(Effect::Damper { coeff: 0, sat: 0 });
        let sine = make(Effect::Sine { period_ms: 25, magnitude: 0 });
        dev.set_gain(100);
        let list = [("constant force", constant), ("spring", spring), ("damper", damper), ("vibration", sine)];
        let have: Vec<&str> = list.iter().filter(|(_, id)| id.is_some()).map(|(n, _)| *n).collect();
        let text = format!("force feedback on {}: {} ({})", dev.name(), if have.is_empty() { "no usable effects".to_string() } else { have.join(", ") }, dev.how());
        if constant.is_none() && spring.is_none() {
            return Err(format!("{} reports no constant force or spring, so there is nothing to drive", dev.name()));
        }
        let driver = FfbDriver {
            dev,
            constant,
            spring,
            damper,
            sine,
            sent: Forces::default(),
            sent_center: 0,
            sent_at: now - REFRESH,
            slow_at: [now - SLOW_REFRESH; 3],
            asked: 0,
            timing: Timing::default(),
            failures: 0,
            sent_count: 0,
            failed_count: 0,
            playing_force: 0.0,
            last_force: 0.0,
            started_at: now,
            retry_at: None,
        };
        Ok((driver, text))
    }

    pub fn name(&self) -> &str {
        self.dev.name()
    }

    /// "DirectInput" or "SDL".
    pub fn way(&self) -> &'static str {
        self.dev.short()
    }

    /// True once the device stopped taking updates (unplugged, driver restarted): the caller should reopen.
    /// (updates sent, updates refused) since the last call.
    pub fn take_counts(&mut self) -> (u32, u32) {
        (std::mem::take(&mut self.sent_count), std::mem::take(&mut self.failed_count))
    }

    /// The steering force as the wheel was last sent it, -1..1.
    pub fn sent_force(&self) -> f32 {
        self.last_force
    }

    pub fn take_timing(&mut self) -> Timing {
        std::mem::take(&mut self.timing)
    }

    pub fn lost(&self) -> bool {
        self.failures >= 40
    }

    /// Plays `f`. `center` is where the spring pulls to (raw axis units); `flip` reverses constant forces.
    ///
    /// Each update is a USB message to the wheel (and a trip through its driver), so only what changed is sent: the
    /// constant force once a beat, the spring, damper and vibration each at most 10 times a second. Only one of those three
    /// goes with a beat: all three at once made that beat's force the longest under way.
    pub fn apply(&mut self, f: &Forces, center: i16, flip: bool, now: Instant) {
        let _a = asking(Asked::Change);
        let since = now.saturating_duration_since(self.sent_at);
        let level = |v: f32| (v.clamp(-1.0, 1.0) * FULL).round() as i16;
        let mut ok = true;
        let mut sent_any = false;

        let changed = (f.constant - self.sent.constant).abs() > MIN_CHANGE || since >= REFRESH;
        let soon = since < crate::beat::AT_MOST;
        self.timing.early += u32::from(changed && soon);
        self.timing.same += u32::from(!changed);
        if changed && !soon {
            self.timing.sent += 1;
            if let Some(id) = self.constant {
                ok &= self.dev.update(id, Effect::Constant { level: level(f.constant) }, flip);
            }
            self.sent.constant = f.constant;
            (self.playing_force, self.last_force) = (f.constant.abs(), f.constant);
            self.sent_at = now;
            sent_any = true;
        }

        if let Some(taken) = self.apply_slow(f, center, flip, now) {
            ok &= taken;
            sent_any = true;
        }
        if sent_any {
            self.sent_count += 1;
            if ok {
                self.failures = 0;
            } else {
                self.failures += 1;
                self.failed_count += 1;
            }
        }
    }

    /// Sends spring, damper or vibration, one of them, if one is due. Whether the wheel took it; `None`: nothing was due.
    fn apply_slow(&mut self, f: &Forces, center: i16, flip: bool, now: Instant) -> Option<bool> {
        let level = |v: f32| (v.clamp(-1.0, 1.0) * FULL).round() as i16;
        let apart = |a: f32, b: f32| (a - b).abs() > SLOW_CHANGE;
        let slow = [
            self.spring.map(|id| {
                let sat = (f.spring.clamp(0.0, 1.0) * 65535.0).round() as u16;
                (id, apart(f.spring, self.sent.spring) || center != self.sent_center, Effect::Spring { coeff: level(f.spring), sat, center })
            }),
            self.damper.map(|id| {
                let sat = (f.damper.clamp(0.0, 1.0) * 65535.0).round() as u16;
                (id, apart(f.damper, self.sent.damper), Effect::Damper { coeff: level(f.damper), sat })
            }),
            self.sine.map(|id| {
                let period = (1000.0 / f.vibration_hz.clamp(10.0, 80.0)).round() as u16;
                let changed = apart(f.vibration, self.sent.vibration) || (f.vibration_hz - self.sent.vibration_hz).abs() > 3.0;
                (id, changed, Effect::Sine { period_ms: period.max(1), magnitude: level(f.vibration) })
            }),
        ];
        // of those that are due: a changed one first, then the one that has waited longest
        let due = (0..3)
            .filter_map(|i| slow[i].map(|s| (i, now.saturating_duration_since(self.slow_at[i]), s)))
            .filter(|(_, waited, (_, changed, _))| *waited >= if *changed { SLOW_INTERVAL } else { SLOW_REFRESH })
            .max_by_key(|(i, waited, (_, changed, _))| (*changed, *waited, 3 - *i));
        let (i, _, (id, _, effect)) = due?;
        let taken = self.dev.update(id, effect, flip);
        match i {
            0 => (self.sent.spring, self.sent_center) = (f.spring, center),
            1 => self.sent.damper = f.damper,
            _ => (self.sent.vibration, self.sent.vibration_hz) = (f.vibration, f.vibration_hz),
        }
        self.slow_at[i] = now;
        Some(taken)
    }

    /// Starts again every effect the device stopped by itself (some drivers stop all effects when the game pauses or
    /// loses focus, and an update alone does not start them again). With `force`, restarts all of them. Returns how
    /// many were started.
    pub fn keep_alive(&mut self, force: bool, now: Instant) -> u32 {
        let mut started = 0;
        let mut main_started = false;
        for id in [self.constant, self.spring, self.damper, self.sine].into_iter().flatten() {
            let _a = asking(Asked::Status);
            let stopped = self.dev.playing(id) == Some(false);
            let _a = asking(Asked::Start);
            if force || stopped {
                if self.dev.run(id) {
                    started += 1;
                    main_started |= Some(id) == self.main();
                }
            }
        }
        if force && main_started {
            self.started_at = now;
            self.retry_at = None;
        }
        if started > 0 {
            self.resend(now);
        }
        started
    }

    /// The same for one effect, the next in turn: called four times a second, every effect is looked at once a second and no
    /// beat has to wait for four answers from the wheel's driver.
    pub fn check_one(&mut self, now: Instant) -> u32 {
        let all = [self.constant, self.spring, self.damper, self.sine];
        self.asked = (self.asked + 1) % all.len();
        let Some(id) = all[self.asked] else { return 0 };
        let stopped = {
            let _a = asking(Asked::Status);
            self.dev.playing(id) == Some(false)
        };
        // where one stopped the others probably did too
        if stopped { self.keep_alive(false, now) } else { 0 }
    }

    /// The effect that does the steering: the constant force, or the spring on a wheel without one.
    fn main(&self) -> Option<i32> {
        self.constant.or(self.spring)
    }

    /// Sends every effect's strength again at the next apply.
    fn resend(&mut self, now: Instant) {
        self.sent = Forces { constant: 9.0, spring: 9.0, damper: 9.0, vibration: 9.0, vibration_hz: 0.0 };
        self.sent_at = now - REFRESH;
        self.slow_at = [now - SLOW_REFRESH; 3];
    }

    /// Starts every effect again before the wheel's driver can end it unasked (see [`RENEW_AFTER`]). The wheel stays
    /// open. Call it after each apply; the text is for the log.
    pub fn renew(&mut self, now: Instant) -> Option<String> {
        if self.dev.for_ever() {
            return None;
        }
        let age = now.saturating_duration_since(self.started_at);
        let due = match self.retry_at {
            Some(t) => now >= t,
            None => age >= RENEW_LATEST || age >= RENEW_AFTER && self.playing_force < RENEW_BELOW,
        };
        if !due {
            return None;
        }
        let (mut started, mut all, mut main_started) = (0, 0, false);
        let mut error = String::new();
        let _a = asking(Asked::Start);
        for id in [self.constant, self.spring, self.damper, self.sine].into_iter().flatten() {
            all += 1;
            if self.dev.run(id) {
                started += 1;
                main_started |= Some(id) == self.main();
            } else {
                error = format!("; the wheel refused: {}", self.dev.error());
            }
        }
        if started > 0 {
            self.resend(now);
        }
        let what = format!("after {:.1} s at {:.0}% steering force ({started} of {all}{error})", age.as_secs_f32(), self.playing_force * 100.0);
        if main_started {
            self.started_at = now;
            self.retry_at = None;
            return Some(format!("force feedback: effects started again {what}"));
        }
        // said once, not every second
        let first = self.retry_at.is_none();
        self.retry_at = Some(now + RENEW_RETRY);
        first.then(|| format!("force feedback: the steering force could NOT be started again {what}; trying every second"))
    }

    /// Zero strength on everything, at once.
    pub fn silence(&mut self, flip: bool, now: Instant) {
        self.resend(now);
        self.rest(flip, now);
        // the other two of the three slow ones, without waiting for the next beats
        let still = Forces { vibration_hz: self.sent.vibration_hz.max(10.0), ..Forces::default() };
        for _ in 0..2 {
            let _a = asking(Asked::Change);
            self.apply_slow(&still, self.sent_center, flip, now);
        }
    }

    /// Keeps the wheel limp while something else drives (a controller, the wheel switched off). It stays open: letting
    /// go of it can hang in the wheel's driver, and the whole mod with it (Biqjunior, 0.58.0, F8). [`FfbDriver::wake`]
    /// brings the force back.
    pub fn rest(&mut self, flip: bool, now: Instant) {
        self.apply(&Forces { vibration_hz: self.sent.vibration_hz.max(10.0), ..Forces::default() }, self.sent_center, flip, now);
    }

    /// After a rest: starts every effect again and sends every strength anew. The text is for the log; none: the wheel
    /// started nothing and has to be opened again.
    pub fn wake(&mut self, now: Instant) -> Option<String> {
        let all = [self.constant, self.spring, self.damper, self.sine].iter().flatten().count();
        let n = self.keep_alive(true, now);
        (n > 0).then(|| format!("force feedback: the wheel pushes again, without having been closed ({n} of {all} effects)"))
    }
}

impl Drop for FfbDriver {
    fn drop(&mut self) {
        for id in [self.constant, self.spring, self.damper, self.sine].into_iter().flatten() {
            let _a = asking(Asked::Stop);
            self.dev.stop(id);
            let _a = asking(Asked::Unload);
            self.dev.destroy(id);
        }
        let _a = asking(Asked::StopAll);
        self.dev.stop_all();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::haptic::short_timer::{plug_in, WHEEL};

    const STEP: Duration = Duration::from_millis(8);

    /// Drives `seconds` as the device thread does, with `force` of the time as steering force. Gives the log lines with
    /// their time, and for how long the wheel did not push.
    fn drive(d: &mut FfbDriver, from: Instant, seconds: f32, force: impl Fn(f32) -> f32) -> (Vec<(f32, String)>, Duration) {
        let (mut lines, mut slack) = (Vec::new(), Duration::ZERO);
        for i in 0..(seconds / STEP.as_secs_f32()) as u32 {
            let now = from + STEP * i;
            let t = (STEP * i).as_secs_f32();
            WHEEL.with_borrow_mut(|w| w.now = Some(now));
            if i % 125 == 0 {
                d.keep_alive(false, now);
            }
            d.apply(&Forces { constant: force(t), ..Forces::default() }, 0, false, now);
            lines.extend(d.renew(now).map(|l| (t, l)));
            if !WHEEL.with_borrow(|w| (0..4).all(|id| w.pushes(id))) {
                slack += STEP;
            }
        }
        (lines, slack)
    }

    /// The bug itself: without the renewal the stand-in goes slack at 35.1 s and still says it plays.
    #[test]
    fn a_simagic_ends_our_forever_after_35_seconds_and_does_not_say_so() {
        let t0 = Instant::now();
        let (mut d, _) = FfbDriver::start(Box::new(plug_in(t0)), false, t0).unwrap();
        let at = |s: f32| WHEEL.with_borrow_mut(|w| w.now = Some(t0 + Duration::from_secs_f32(s)));
        at(35.0);
        assert!(WHEEL.with_borrow(|w| w.pushes(0)));
        at(35.2);
        assert!(!WHEEL.with_borrow(|w| w.pushes(0)), "slack");
        assert_eq!(d.keep_alive(false, t0 + Duration::from_secs(36)), 0, "it says it plays, so the old check starts nothing");
    }

    #[test]
    fn simagic_force_does_not_cut_out_after_35_seconds() {
        // a drive with corners, and the worst case: never under 10%
        for force in [(|t: f32| (t * 0.7).sin() * 0.8) as fn(f32) -> f32, |_| 0.6] {
            let t0 = Instant::now();
            let (mut d, _) = FfbDriver::start(Box::new(plug_in(t0)), false, t0).unwrap();
            let (lines, slack) = drive(&mut d, t0, 600.0, force);
            assert_eq!(slack, Duration::ZERO, "{lines:?}");
            assert!((21..=30).contains(&lines.len()), "{lines:?}");
            WHEEL.with_borrow(|w| assert_eq!((w.opened, w.closed), (1, 0), "never closed and reopened"));
        }
    }

    /// Biqjunior, 0.58.0: "If i Press f8 wheel stop working and cant even open the wheel menu". Letting go of the wheel
    /// never came back. Now it is not let go of: limp while off, and pushing again afterwards, however long it was.
    #[test]
    fn f8_and_a_controller_taking_over_do_not_close_the_wheel() {
        let t0 = Instant::now();
        let (mut d, _) = FfbDriver::start(Box::new(plug_in(t0)), false, t0).unwrap();
        let mut at = t0;
        for minutes in [0.05, 1.0, 10.0] {
            drive(&mut d, at, 5.0, |_| 0.6);
            at += Duration::from_secs(5);
            assert!(WHEEL.with_borrow(|w| w.level > 19_000));
            d.silence(false, at);
            assert_eq!(WHEEL.with_borrow(|w| w.level), 0, "limp at once");
            for _ in 0..(minutes * 60.0 / STEP.as_secs_f32()) as u32 {
                at += STEP;
                d.rest(false, at);
                assert_eq!(WHEEL.with_borrow(|w| w.level), 0);
            }
            WHEEL.with_borrow_mut(|w| w.now = Some(at));
            assert_eq!(d.wake(at).unwrap(), "force feedback: the wheel pushes again, without having been closed (4 of 4 effects)");
            d.apply(&Forces { constant: 0.6, ..Forces::default() }, 0, false, at);
            assert!(WHEEL.with_borrow(|w| w.level > 19_000 && (0..4).all(|id| w.pushes(id))), "the force is back with the first update");
        }
        WHEEL.with_borrow(|w| assert_eq!((w.opened, w.closed), (1, 0)));
        // a wheel that starts nothing any more has to be opened again
        WHEEL.with_borrow_mut(|w| w.refuse = vec![0, 1, 2, 3]);
        assert_eq!(d.wake(at), None);
        // and the device thread lets go only where it has to: restarted by hand, switched off or gone, the game closing
        let src = include_str!("native/input.rs");
        assert_eq!(src.matches("let_go(&mut ffb)").count(), 4, "restart, refused to wake, off or gone, closing");
        assert_eq!(src.matches("ffb = None").count(), 1, "only in let_go");
    }

    /// The spring, damper and vibration went out together with the steering force, four messages in one beat.
    #[test]
    fn the_slow_effects_do_not_hold_up_the_steering_force() {
        let sent = || WHEEL.with_borrow_mut(|w| std::mem::take(&mut w.updates));
        let t0 = Instant::now();
        let (mut d, _) = FfbDriver::start(Box::new(plug_in(t0)), false, t0).unwrap();
        sent();
        let mut seen = [0; 4];
        for i in 1..=1250u32 {
            let t = i as f32 * 0.008;
            let f = Forces { constant: (t * 9.0).sin() * 0.5, spring: (t * 3.0).sin().abs(), damper: (t * 2.0).sin().abs(), vibration: (t * 4.0).sin().abs(), vibration_hz: 30.0 };
            d.apply(&f, 0, false, t0 + STEP * i);
            let now = sent();
            assert!(now.len() <= 2, "beat {i}: {now:?}");
            now.iter().for_each(|id| seen[*id as usize] += 1);
        }
        assert!(seen[0] > 1100, "{seen:?}");
        assert!(seen[1..].iter().all(|n| (70..=101).contains(n)), "each up to ten times a second: {seen:?}");
        // letting go: everything at once, not one a beat
        d.silence(false, t0 + STEP * 1251);
        let mut now = sent();
        now.sort();
        assert_eq!(now, [0, 1, 2, 3]);
    }

    #[test]
    fn an_effect_the_wheel_stopped_is_found_within_a_second() {
        let t0 = Instant::now();
        let (mut d, _) = FfbDriver::start(Box::new(plug_in(t0)), false, t0).unwrap();
        for id in 0..4 {
            WHEEL.with_borrow_mut(|w| w.stopped = vec![id]);
            let n: Vec<u32> = (0..4).map(|_| d.check_one(t0)).collect();
            assert_eq!(n.iter().sum::<u32>(), 1, "effect {id}: {n:?}");
            assert!(WHEEL.with_borrow(|w| w.stopped.is_empty()));
        }
        // all of them stopped: all started again with the first look
        WHEEL.with_borrow_mut(|w| w.stopped = vec![0, 1, 2, 3]);
        assert_eq!(d.check_one(t0), 4);
    }

    #[test]
    fn effects_are_renewed_when_the_force_is_low_and_at_28_seconds_at_the_latest() {
        let run = |force: fn(f32) -> f32| {
            let t0 = Instant::now();
            let (mut d, _) = FfbDriver::start(Box::new(plug_in(t0)), false, t0).unwrap();
            drive(&mut d, t0, 40.0, force).0
        };
        let low = run(|_| 0.05);
        assert!((low[0].0 - 20.0).abs() < 0.05, "{low:?}");
        let later = run(|t| if t < 23.0 { -0.5 } else { -0.05 });
        assert!((later[0].0 - 23.0).abs() < 0.05, "{later:?}");
        let never = run(|_| -0.5);
        assert!((never[0].0 - 28.0).abs() < 0.05, "{never:?}");
        assert_eq!(never[0].1, "force feedback: effects started again after 28.0 s at 50% steering force (4 of 4)");
        assert_eq!(never.len(), 1);
    }

    #[test]
    fn a_restart_after_a_pause_starts_the_20_seconds_anew() {
        let t0 = Instant::now();
        let (mut d, _) = FfbDriver::start(Box::new(plug_in(t0)), false, t0).unwrap();
        assert!(drive(&mut d, t0, 15.0, |_| 0.0).0.is_empty());
        let t1 = t0 + Duration::from_secs(15);
        WHEEL.with_borrow_mut(|w| w.now = Some(t1));
        assert_eq!(d.keep_alive(true, t1), 4);
        let (lines, _) = drive(&mut d, t1, 30.0, |_| 0.0);
        assert!((lines[0].0 - 20.0).abs() < 0.05, "{lines:?}");
    }

    #[test]
    fn a_refused_restart_is_said_once_and_tried_every_second() {
        let t0 = Instant::now();
        let (mut d, _) = FfbDriver::start(Box::new(plug_in(t0)), false, t0).unwrap();
        WHEEL.with_borrow_mut(|w| w.refuse = vec![0]);
        let (lines, _) = drive(&mut d, t0, 25.5, |_| 0.0);
        assert_eq!(lines.len(), 1, "{lines:?}");
        assert!(lines[0].1.contains("could NOT be started again after 20.0 s") && lines[0].1.contains("(3 of 4; the wheel refused: not acquired)"), "{lines:?}");
        WHEEL.with_borrow_mut(|w| {
            assert_eq!(w.runs, 4 + 6 * 4, "at 20, 21, 22, 23, 24 and 25 s");
            w.refuse.clear();
        });
        let (lines, _) = drive(&mut d, t0 + Duration::from_secs_f32(25.5), 10.0, |_| 0.0);
        assert_eq!(lines.len(), 1, "{lines:?}");
        assert!(lines[0].1.starts_with("force feedback: effects started again after 26"), "{lines:?}");
    }
}
