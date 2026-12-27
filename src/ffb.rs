//! What the force feedback is made from and how it is played: the car's readings ([`Telemetry`]), the force
//! ([`Forces`]) and the wheel's force-feedback device ([`FfbDriver`]). The force itself is worked out in `ffb3`.
//!
//! Sign convention everywhere: **positive = toward the wheel's right**. Telemetry follows the game's: x right,
//! y forward, z up, yaw rate positive turning left.

use std::time::{Duration, Instant};

use crate::haptic::{Effect, HapticDevice};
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
/// Changes smaller than this (a share of full scale) are not worth another USB message.
const MIN_CHANGE: f32 = 0.003;
/// Even without changes, send the state at least this often.
const REFRESH: Duration = Duration::from_millis(250);
/// At most this often.
const MIN_INTERVAL: Duration = Duration::from_millis(8);
/// Spring, damper and vibration change slowly: at most this often.
const SLOW_INTERVAL: Duration = Duration::from_millis(100);

/// The wheel's force-feedback device with the four effects this plugin plays.
pub struct FfbDriver {
    dev: HapticDevice,
    constant: Option<i32>,
    spring: Option<i32>,
    damper: Option<i32>,
    sine: Option<i32>,
    sent: Forces,
    sent_center: i16,
    sent_at: Instant,
    slow_at: Instant,
    failures: u32,
    /// Updates sent to the wheel and how many the driver refused, since the last [`FfbDriver::take_counts`].
    sent_count: u32,
    failed_count: u32,
}

impl FfbDriver {
    /// Opens the device and starts the effects at zero strength. The text says what the wheel supports.
    pub fn open(sdl: &mut Sdl, key: &DeviceKey, flip: bool) -> Result<(FfbDriver, String), String> {
        let dev = sdl.open_haptic(key)?;
        let make = |e: Effect| {
            if !dev.supports(e) {
                return None;
            }
            let id = dev.create(e, flip).ok()?;
            dev.run(id).then_some(id)
        };
        let constant = make(Effect::Constant { level: 0 });
        let spring = make(Effect::Spring { coeff: 0, sat: 0, center: 0 });
        let damper = make(Effect::Damper { coeff: 0, sat: 0 });
        let sine = make(Effect::Sine { period_ms: 25, magnitude: 0 });
        dev.set_gain(100);
        let list = [("constant force", constant), ("spring", spring), ("damper", damper), ("vibration", sine)];
        let have: Vec<&str> = list.iter().filter(|(_, id)| id.is_some()).map(|(n, _)| *n).collect();
        let text = format!("force feedback on {}: {}", dev.name, if have.is_empty() { "no usable effects".to_string() } else { have.join(", ") });
        if constant.is_none() && spring.is_none() {
            return Err(format!("{} reports no constant force or spring, so there is nothing to drive", dev.name));
        }
        let now = Instant::now();
        Ok((
            FfbDriver { dev, constant, spring, damper, sine, sent: Forces::default(), sent_center: 0, sent_at: now - REFRESH, slow_at: now - REFRESH * 4, failures: 0, sent_count: 0, failed_count: 0 },
            text,
        ))
    }

    pub fn name(&self) -> &str {
        &self.dev.name
    }

    /// True once the device stopped taking updates (unplugged, driver restarted): the caller should reopen.
    /// (updates sent, updates refused) since the last call.
    pub fn take_counts(&mut self) -> (u32, u32) {
        (std::mem::take(&mut self.sent_count), std::mem::take(&mut self.failed_count))
    }

    pub fn lost(&self) -> bool {
        self.failures >= 40
    }

    /// Plays `f`. `center` is where the spring pulls to (raw axis units); `flip` reverses constant forces.
    ///
    /// Each update is a USB message to the wheel (and a trip through its driver), so only what changed is sent: the
    /// constant force at most 60 times a second, the spring, damper and vibration at most 10 times a second.
    pub fn apply(&mut self, f: &Forces, center: i16, flip: bool, now: Instant) {
        let since = now.saturating_duration_since(self.sent_at);
        let since_slow = now.saturating_duration_since(self.slow_at);
        let level = |v: f32| (v.clamp(-1.0, 1.0) * FULL).round() as i16;
        let mut ok = true;
        let mut sent_any = false;

        let constant_due = since >= MIN_INTERVAL && ((f.constant - self.sent.constant).abs() > MIN_CHANGE || since >= REFRESH);
        if constant_due {
            if let Some(id) = self.constant {
                ok &= self.dev.update(id, Effect::Constant { level: level(f.constant) }, flip);
            }
            self.sent.constant = f.constant;
            self.sent_at = now;
            sent_any = true;
        }

        let slow_changed = (f.spring - self.sent.spring).abs() > MIN_CHANGE * 2.0
            || (f.damper - self.sent.damper).abs() > MIN_CHANGE * 2.0
            || (f.vibration - self.sent.vibration).abs() > MIN_CHANGE * 2.0
            || (f.vibration_hz - self.sent.vibration_hz).abs() > 3.0
            || center != self.sent_center;
        if since_slow >= SLOW_INTERVAL && (slow_changed || since_slow >= REFRESH * 4) {
            if let Some(id) = self.spring {
                let sat = (f.spring.clamp(0.0, 1.0) * 65535.0).round() as u16;
                ok &= self.dev.update(id, Effect::Spring { coeff: level(f.spring), sat, center }, flip);
            }
            if let Some(id) = self.damper {
                let dsat = (f.damper.clamp(0.0, 1.0) * 65535.0).round() as u16;
                ok &= self.dev.update(id, Effect::Damper { coeff: level(f.damper), sat: dsat }, flip);
            }
            if let Some(id) = self.sine {
                let period = (1000.0 / f.vibration_hz.clamp(10.0, 80.0)).round() as u16;
                ok &= self.dev.update(id, Effect::Sine { period_ms: period.max(1), magnitude: level(f.vibration) }, flip);
            }
            self.sent.spring = f.spring;
            self.sent.damper = f.damper;
            self.sent.vibration = f.vibration;
            self.sent.vibration_hz = f.vibration_hz;
            self.sent_center = center;
            self.slow_at = now;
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

    /// Starts again every effect the device stopped by itself (some drivers stop all effects when the game pauses or
    /// loses focus, and an update alone does not start them again). With `force`, restarts all of them. Returns how
    /// many were started.
    pub fn keep_alive(&mut self, force: bool) -> u32 {
        let mut started = 0;
        for id in [self.constant, self.spring, self.damper, self.sine].into_iter().flatten() {
            let stopped = self.dev.playing(id) == Some(false);
            if force || stopped {
                if self.dev.run(id) {
                    started += 1;
                }
            }
        }
        if started > 0 {
            // send every effect's strength again at the next apply
            self.sent = Forces { constant: 9.0, spring: 9.0, damper: 9.0, vibration: 9.0, vibration_hz: 0.0 };
            self.sent_at = Instant::now() - REFRESH;
            self.slow_at = Instant::now() - REFRESH * 4;
        }
        started
    }

    /// Zero strength on everything, at once.
    pub fn silence(&mut self, flip: bool) {
        self.apply(&Forces { vibration_hz: self.sent.vibration_hz.max(10.0), ..Forces::default() }, self.sent_center, flip, Instant::now() + REFRESH * 4);
    }
}

impl Drop for FfbDriver {
    fn drop(&mut self) {
        for id in [self.constant, self.spring, self.damper, self.sine].into_iter().flatten() {
            self.dev.stop(id);
            self.dev.destroy(id);
        }
        self.dev.stop_all();
    }
}
