//! Force feedback: a small driving-force model and the code that plays it on the wheel.
//!
//! Like IKT's GTA V mod, the forces come from the **front tyres only**: the rear of the car is not felt directly
//! (a tail slide still reaches the wheel, through where the front tyres end up travelling). The model only needs what
//! the game's natives give a script (speed in the car's own frame, yaw rate, vertical speed, in the air), so it is an
//! approximation, not a tyre simulation:
//!
//! * **front tyre weight** (self-aligning torque): the wheel is pulled toward the direction the front axle is really
//!   travelling. Steer into a corner and it pushes back; let go and it returns; when the car slides, the front axle
//!   travels sideways and the wheel is drawn into the counter-steer by itself;
//! * **front scrub**: past the grip peak (steering more than the front tyres can follow) the weight drops away, so
//!   understeer feels light;
//! * a damper that blends from its standstill to its at-speed strength, an optional centring spring,
//! * road and engine vibration (the engine's revs from the gearbox), bumps and knocks,
//! * with 1:1 steering, a soft lock: a wall of force where the car's steering lock ends.
//!
//! Raw by default: every game reading goes straight into the force. A response curve (linear, gamma, boosted),
//! anti-deadzone, averaging over readings and a rate limit are there when asked for (the tuning menu).
//!
//! Sign convention everywhere in this module: **positive = toward the wheel's right**. Telemetry follows the game's:
//! x right, y forward, z up, yaw rate positive turning left.
//!
//! Safety: everything fades to nothing when the telemetry goes stale or you are not in a car, and nothing ever exceeds
//! full scale.

use std::time::{Duration, Instant};

use crate::haptic::{Effect, HapticDevice};
use crate::profile::{DeviceKey, Settings};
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
    /// The body's pitch (nose up positive) and roll (radians), from the car's own orientation; 0 when unknown.
    pub pitch: f32,
    pub roll: f32,
    /// Engine speed as a share of the gear's top revs and in rpm, when Manual 6's HUD file is being read.
    pub engine: Option<Engine>,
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
    /// A front tyre locked or slipping under braking (1 locked), and spinning under power, confirmed.
    pub lock: f32,
    pub spin: f32,
    /// The rear tyres' slip angle, radians.
    pub rear_slip: f32,
    /// The front suspension, left compressing faster than right, m/s (None when not read).
    pub bump: Option<f32>,
    /// The fronts' load against half the car's, from the game's tyre loads (None when not read).
    pub load: Option<f32>,
    /// The two front tyres' loads, newtons (left, right), and all four's together (None / 0 when not read).
    pub front_loads: Option<[f32; 2]>,
    pub total_load: f32,
    /// The two front tyres' sideways forces, newtons, right-positive (the game's, 0.20.1; None when not read).
    pub front_fy: Option<[f32; 2]>,
    /// The ground under the front tyres, from the game's wheel data (None when not read): how rough it is,
    /// 0 on smooth road to about 1 on the roughest ground seen, and the grip the ground gives (1 on road).
    pub surface: Option<Surface>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Surface {
    pub rough: f32,
    pub grip: f32,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Engine {
    pub revs: f32,
    pub rpm: f32,
}

/// The tuning, from the profile's settings.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tuning {
    /// Overall, 0..1.
    pub strength: f32,
    /// Front tyre force (self-aligning torque), 0..2.
    pub tyre: f32,
    /// How much the tyre force falls off past the grip peak, 0..2.
    pub grip_loss: f32,
    /// Centring spring, 0..2.
    pub centering: f32,
    /// Damper at a standstill and at speed, 0..2.
    pub damper_max: f32,
    pub damper_min: f32,
    pub road: f32,
    pub bumps: f32,
    pub curve: Curve,
    pub antideadzone: f32,
    /// Readings to average the tyre force over (0 or 1 = raw).
    pub smoothing: usize,
    /// How gradually the tyre force builds as the slip grows, 0..1: 0 follows the slip at once.
    pub buildup: f32,
    /// The front slip angle where the tyres give most grip, radians: the game's own tyre data (its fPeakSlipAngle,
    /// 0.18.8) when found, else the default.
    pub slip_peak: f32,
    /// Fastest change of the tyre force per second (None = no limit).
    pub rate_limit: Option<f32>,
    /// Prediction: how many game readings ahead the front axle's direction is projected (0 = none).
    pub lead: f32,
    /// Load transfer, from the body's movement on its suspension (GTA IV style: soft, visible): how much the nose
    /// diving loads the front tyres (and lifting unloads them), how much body roll adds weight in a corner, and how
    /// much the suspension's quick movements come through.
    pub load: f32,
    pub roll_weight: f32,
    pub suspension: f32,
    /// Use the game's front tyre data when it has been checked (see [`Tyres`]).
    pub game_tyres: bool,
    /// The front tyres locking or spinning as a judder in the rim, 0..2.
    pub slip_feel: f32,
}

/// The response curve on the final constant force.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Curve {
    Linear,
    /// |x|^g (below 1: more force early, above 1: less).
    Gamma(f32),
    /// 1 - (1 - |x|)^k: a steep start that tapers off.
    Boosted(f32),
}

impl Curve {
    pub fn apply(self, x: f32) -> f32 {
        let a = x.abs().min(1.0);
        let y = match self {
            Curve::Linear => a,
            Curve::Gamma(g) => a.powf(g.clamp(0.2, 5.0)),
            Curve::Boosted(k) => 1.0 - (1.0 - a).powf(k.clamp(1.0, 6.0)),
        };
        y.copysign(x)
    }
}

impl Tuning {
    pub fn from_settings(s: &Settings) -> Tuning {
        let p = |v: u32| (v.min(200) as f32) / 100.0;
        // the menu was slimmed down; curve, anti-deadzone, smoothing, rate limit, prediction, centre spring
        // and the tyres-from-the-game switch are fixed (raw, off, game's tyres). Roll follows "Weight transfer" and the
        // suspension kicks follow "Bumps and kerbs". The old fields stay in the profile, unused.
        Tuning {
            strength: p(s.ffb_strength).min(1.0),
            tyre: p(s.ffb_cornering),
            grip_loss: p(s.ffb_slide),
            centering: 0.0,
            damper_max: p(s.ffb_damper),
            damper_min: p(s.ffb_damper_min),
            road: p(s.ffb_road),
            bumps: p(s.ffb_bumps),
            curve: Curve::Linear,
            antideadzone: 0.0,
            smoothing: 0,
            buildup: (s.ffb_buildup.min(100) as f32) / 100.0,
            slip_peak: SLIP_PEAK,
            rate_limit: None,
            lead: 0.0,
            load: p(s.ffb_load),
            roll_weight: p(s.ffb_load) * 0.5,
            suspension: p(s.ffb_bumps) * 0.5,
            game_tyres: true,
            slip_feel: p(s.ffb_slip_feel),
        }
    }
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

impl Forces {
    pub fn is_silent(&self) -> bool {
        self.constant.abs() < 0.002 && self.spring < 0.002 && self.damper < 0.002 && self.vibration < 0.002
    }
}

/// Linear up to 0.8, then rounded off toward 1 (a soft limiter): force past the wheel's top still shows as a little
/// more, instead of every peak clipping flat at the same level.
fn soft_limit(x: f32) -> f32 {
    const KNEE: f32 = 0.8;
    let a = x.abs();
    if a <= KNEE {
        x
    } else {
        (KNEE + (1.0 - KNEE) * ((a - KNEE) / (1.0 - KNEE)).tanh()).copysign(x)
    }
}

pub fn smoothstep(lo: f32, hi: f32, x: f32) -> f32 {
    let t = ((x - lo) / (hi - lo)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Moves `from` toward `to` by at most `max_step`.
fn approach(from: f32, to: f32, max_step: f32) -> f32 {
    from + (to - from).clamp(-max_step, max_step)
}

/// Telemetry older than this counts as lost; the forces fade out.
pub const STALE_AFTER: Duration = Duration::from_millis(600);
/// Distance from the car's centre to its front axle, metres.
const FRONT_AXLE_M: f32 = 1.3;
/// Front slip angle where the tyres give the most force, radians (about 7 degrees).
const SLIP_PEAK: f32 = 0.12;
/// How fast everything fades out when there is no telemetry, per second (a safety ramp, not smoothing).
const FADE_PER_SECOND: f32 = 2.5;
/// The soft lock's wall: full force this far (share of the lock angle) past it.
const SOFT_LOCK_RAMP: f32 = 0.04;

/// The soft lock's wall, -1..1, for a rim `beyond` the lock (a share of its angle, signed).
pub fn wall(beyond: f32) -> f32 {
    if beyond != 0.0 { -(beyond / SOFT_LOCK_RAMP).clamp(-1.0, 1.0) } else { 0.0 }
}

/// The model's memory between steps.
#[derive(Clone, Debug, Default)]
pub struct Model {
    out: Forces,
    /// Recent front-axle directions (one per game reading), for the optional averaging.
    readings: std::collections::VecDeque<f32>,
    /// The last two raw front-axle directions, for the prediction.
    raw_last: Option<f32>,
    raw_prev: Option<f32>,
    tyre: f32,
    /// The tyre force as it builds.
    tyre_built: f32,
    airborne: bool,
    /// The game's tyre slip against the model's: its sign once settled (0 = not yet), and the running tally.
    sign_votes: (i32, u32),
    bump: f32,
    last_up: Option<f32>,
    last_fwd: Option<f32>,
    last_values: Option<[f32; 6]>,
    last_change_clock: f32,
    /// Seconds between the game's readings, learned as it goes.
    reading_interval: f32,
    clock: f32,
    /// The body's resting pitch and roll (a slow average: the road's slope and the car's stance), and the last
    /// movement around it, for the load model.
    pitch_rest: Option<f32>,
    roll_rest: f32,
    body_last: Option<(f32, f32)>,
    /// The suspension's quick movement (a kick that fades), signed.
    kick: f32,
    /// Since when (model clock) the readings have said "in the air", and the grip share it ramps (1 on the ground).
    air_since: Option<f32>,
    ground: f32,
    /// The force about 50 ms ago, for spotting a snap toward centre while sliding.
    snap_ref: Option<(f32, f32)>,
    pub snaps: SnapStats,
    /// The load on the front tyres as a share of normal (1), ramped: weight builds and drains with the body's
    /// movement instead of stepping with each reading.
    weight: f32,
    /// What each layer of the force did since the last [`Model::take_mix`], for the log.
    mix: Mix,
}

/// The force's layers over a stretch of driving, for the log: how hard the rack force (the front tyres) pulled on
/// average and at most, how far the load moved it (heavier and lighter), and how big the bumps were next to it.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Mix {
    pub steps: u32,
    pub rack_sum: f32,
    pub rack_max: f32,
    pub heavier_max: f32,
    pub lighter_max: f32,
    pub bumps_sum: f32,
    pub bumps_max: f32,
    /// Steps where the rack used the game's tyre slip, and the sign learnt for it (0 = still checking).
    pub game_tyre_steps: u32,
    pub tyre_sign: f32,
    /// How often the game's slip and the model's agreed in sign while checking (share, 0..1), and how many checks.
    pub agree: f32,
    pub checks: u32,
    /// Seconds the rim juddered for a front tyre locking and for one spinning.
    pub lock_secs: f32,
    pub spin_secs: f32,
}

/// Quick swings of the force toward centre while sliding, and what was going on at each (for the log).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct SnapStats {
    pub count: u32,
    /// The prediction was pushing hard, the car had just been flagged in the air, a suspension kick,
    /// or none of those (the game's own reading jumped).
    pub prediction: u32,
    pub air: u32,
    pub kick: u32,
    pub reading: u32,
}

impl Model {
    pub fn new() -> Self {
        Self { reading_interval: 0.035, ground: 1.0, weight: 1.0, ..Self::default() }
    }

    /// The layers' figures since the last call.
    pub fn take_mix(&mut self) -> Mix {
        std::mem::take(&mut self.mix)
    }

    /// Seconds between the game's readings, as learned.
    pub fn reading_interval(&self) -> f32 {
        self.reading_interval
    }

    /// The snap counts since the last call.
    pub fn take_snaps(&mut self) -> SnapStats {
        std::mem::take(&mut self.snaps)
    }

    /// Forgets everything (new car, or the effects were just stopped).
    pub fn reset(&mut self) {
        let (snaps, mix) = (self.snaps, self.mix);
        *self = Self::new();
        self.snaps = snaps;
        self.mix = mix;
    }

    /// One step of `dt` seconds. `telemetry` is the newest reading with its age (None when you are not in a car).
    pub fn step(&mut self, dt: f32, telemetry: Option<(Telemetry, Duration)>, wheel: Wheel, t: &Tuning) -> Forces {
        let dt = dt.clamp(0.0005, 0.1);
        self.clock += dt;
        // The soft lock works even standing still and on bad readings: it is the wheel's own end stop.
        let wall = wall(wheel.beyond);
        let fresh = telemetry.filter(|(_, age)| *age <= STALE_AFTER);
        let Some((tel, _)) = fresh else {
            // No car, or the game stopped answering: fade out (a safety ramp), never hold a force.
            let k = FADE_PER_SECOND * dt;
            self.out = Forces {
                constant: approach(self.out.constant, wall * t.strength, k.max(if wall != 0.0 { 1.0 } else { 0.0 })),
                spring: approach(self.out.spring, 0.0, k),
                damper: approach(self.out.damper, 0.0, k),
                vibration: approach(self.out.vibration, 0.0, k),
                vibration_hz: self.out.vibration_hz,
            };
            self.readings.clear();
            self.raw_last = None;
            self.raw_prev = None;
            self.tyre = 0.0;
            self.bump = 0.0;
            self.last_up = None;
            self.last_fwd = None;
            self.last_values = None;
            self.pitch_rest = None;
            self.body_last = None;
            self.kick = 0.0;
            self.air_since = None;
            self.ground = 1.0;
            self.snap_ref = None;
            return self.out;
        };

        let speed = tel.speed_fwd.abs();
        let sn = smoothstep(0.0, 30.0, speed);
        let motion_tyres = tel.tyres;

        // A new game reading? (the model runs faster than they arrive)
        let values = [tel.speed_fwd, tel.speed_side, tel.speed_up, tel.yaw_rate, tel.pitch, tel.roll];
        let new_reading = self.last_values != Some(values);
        if new_reading {
            if self.last_values.is_some() {
                let gap = self.clock - self.last_change_clock;
                if (0.004..0.12).contains(&gap) {
                    self.reading_interval = 0.8 * self.reading_interval + 0.2 * gap;
                }
            }
            if let Some(prev) = self.last_up {
                let jolt = ((tel.speed_up - prev) / self.reading_interval).abs();
                self.bump = self.bump.max(((jolt - 6.0) / 30.0).clamp(0.0, 1.0));
            }
            if let Some(prev) = self.last_fwd {
                let knock = ((tel.speed_fwd - prev) / self.reading_interval).abs();
                if knock > 25.0 {
                    self.bump = self.bump.max(((knock - 25.0) / 50.0).clamp(0.3, 1.0));
                }
            }
            // The body on its springs: the slow average is the road and the stance, what is left is the suspension
            // working (dive, squat, roll). Its quick changes are kicks through the wheel.
            let gap = self.reading_interval.max(0.01);
            match self.pitch_rest {
                None => {
                    self.pitch_rest = Some(tel.pitch);
                    self.roll_rest = tel.roll;
                }
                Some(p) => {
                    let k = (gap / 1.5).min(1.0);
                    self.pitch_rest = Some(p + (tel.pitch - p) * k);
                    self.roll_rest += (tel.roll - self.roll_rest) * k;
                }
            }
            let body = (tel.pitch - self.pitch_rest.unwrap_or(tel.pitch), tel.roll - self.roll_rest);
            if let Some((lp, lr)) = self.body_last {
                // roll's rate sets the direction, pitch's adds to its size
                let roll_rate = (body.1 - lr) / gap;
                let rate = roll_rate + ((body.0 - lp) / gap).abs().copysign(roll_rate);
                if rate.abs() > 0.15 {
                    self.kick = (rate / 1.5).clamp(-1.0, 1.0);
                }
            }
            self.body_last = Some(body);
            self.last_up = Some(tel.speed_up);
            self.last_fwd = Some(tel.speed_fwd);
            self.last_values = Some(values);
            self.last_change_clock = self.clock;
            // A moment "in the air" mid-slide is usually a wheel skipping: only a tenth of a second counts (by time, so
            // the same at any frame rate).
            self.air_since = if tel.in_air { Some(self.air_since.unwrap_or(self.clock)) } else { None };
            // Where the front axle travels: the car's sideways speed plus its spin times the distance to the axle.
            let front_side = tel.speed_side - FRONT_AXLE_M * tel.yaw_rate;
            let dir = front_side.atan2(tel.speed_fwd.max(1.0));
            self.raw_prev = self.raw_last;
            self.raw_last = Some(dir);
            self.readings.push_back(dir);
            while self.readings.len() > t.smoothing.max(1) {
                self.readings.pop_front();
            }
        }
        self.bump = (self.bump - 5.0 * dt).max(0.0);
        self.kick = approach(self.kick, 0.0, 6.0 * dt);
        // The suspension itself (as IKT): a front wheel compressing faster than the other turns the rim,
        // the way a kerb or pothole under one wheel does. Taken over the body's movement when it is read.
        if let Some(b) = motion_tyres.and_then(|ty| ty.bump).filter(|b| b.is_finite()) {
            if b.abs() > 0.1 && b.abs() / 1.5 > self.kick.abs() {
                self.kick = (-b / 1.5).clamp(-1.0, 1.0);
            }
        }
        self.airborne = self.air_since.is_some_and(|t| self.clock - t >= 0.1);
        // Ramped, so landing or taking off never drops or slams the force in one step. With the game's tyres, a front
        // wheel off the ground takes half the rack's grip away.
        let tyres = motion_tyres.filter(|_| t.game_tyres);
        let ground_target = if self.airborne {
            0.1
        } else if let Some(ty) = tyres {
            0.1 + 0.9 * ty.ground.clamp(0.0, 1.0)
        } else {
            1.0
        };
        self.ground = approach(self.ground, ground_target, 8.0 * dt);
        let grounded = self.ground;

        // Front tyre force: the wheel is pulled toward where the front axle really travels.
        let mut front_dir = if self.readings.is_empty() { 0.0 } else { self.readings.iter().sum::<f32>() / self.readings.len() as f32 };
        let wheels = wheel.input * wheel.lock_rad.max(0.1);
        // How far past the grip peak the front is before any prediction: a slide.
        let sliding = smoothstep(1.0, 2.0, ((front_dir - wheels) / t.slip_peak).abs());
        // Prediction: the game reports about 30 times a second and the wheel is driven 120 times, so between
        // readings the direction is carried on along its last trend (a ramp instead of steps), plus `lead` readings
        // ahead to make up for the game's own delay. Capped, so a bad reading cannot fling the wheel.
        let mut ahead = 0.0;
        if let (Some(last), Some(prev), true) = (self.raw_last, self.raw_prev, t.lead > 0.0) {
            let per_reading = last - prev;
            let since = ((self.clock - self.last_change_clock) / self.reading_interval.max(0.01)).min(1.0);
            ahead = (per_reading * (since + t.lead)).clamp(-0.15, 0.15);
            front_dir += ahead;
        }
        // The front tyres' slip: the model's (where the front axle travels against where the wheels point), or the game's
        // own once its sign has been checked against the model's: 200 checks, over 70% agreeing.
        let model_slip = front_dir - wheels;
        let moving_now = smoothstep(1.0, 10.0, tel.speed_fwd);
        if let Some(ty) = tyres {
            // The sign is fixed: the game's slip runs opposite the model's on every car checked (Elegy,
            // Coquette, V-STR, Sultan). 0.16.2 to 0.18.2 learnt it from votes, which a wrong lock could turn (0.18.2's
            // Sultan: lock measured 18 degrees for 64, sign +1, the rack pushed to full lock). The votes are only
            // counted now, for the log.
            if moving_now > 0.5 && grounded > 0.9 && (model_slip - ahead).abs() > 0.03 && ty.slip.abs() > 0.02 {
                let v = &mut self.sign_votes;
                v.0 += if (model_slip - ahead) * ty.slip * GAME_SLIP_SIGN > 0.0 { 1 } else { -1 };
                v.1 += 1;
            }
        }
        let game_slip = tyres.map(|ty| ty.slip * GAME_SLIP_SIGN + ahead);
        let slip = game_slip.unwrap_or(model_slip) / t.slip_peak;
        let loss = (0.65 * t.grip_loss).clamp(0.0, 0.95);
        let shape = if slip.abs() <= 1.0 { slip } else { slip.signum() * (1.0 - loss * smoothstep(1.0, 3.0, slip.abs())) };
        let moving = smoothstep(1.0, 10.0, tel.speed_fwd) * (0.65 + 0.35 * smoothstep(10.0, 35.0, tel.speed_fwd));
        // The force has an order, as in a real car:
        // 1. The rack: the front tyres' pull toward where they are really going (above). It is the steering force.
        // 2. Load: how heavy that pull is. Weight on the front tyres makes it heavier, weight off them lighter; it
        //    shapes the rack force and never stands in for it. The nose diving loads the front (2 degrees = full,
        //    +25% at 100%), lifting unloads it; body roll adds up to 20% as a corner settles (3 degrees = full).
        //    Together held to 0.75-1.35 of the rack force, and ramped with the body (about a tenth of a second):
        //    flicking from one corner into the next, the roll drains through the middle and builds again on the
        //    other side, so the wheel goes light for a moment and reloads, the way the body moves.
        // 3. Detail: the suspension's kicks, in the room the rack force leaves (below).
        // the game's own tyre loads when read (as IKT: "FFB takes weight transfer/tyre loads in account"): the
        // fronts' share of the car's load, so braking, power, crests and a nose-heavy car all come from the game.
        // Without them, the body's pitch and roll stand in, as before.
        let weight_target = match tyres.and_then(|ty| ty.load) {
            Some(f) => (1.0 + t.load * (f - 1.0)).clamp(0.5, 1.6),
            None => {
                let (dive, roll) = self.body_last.unwrap_or((0.0, 0.0));
                let front_load = 1.0 - t.load * 0.25 * (dive / 0.035).clamp(-1.0, 1.0);
                let roll_load = 1.0 + t.roll_weight * 0.2 * (roll.abs() / 0.052).min(1.0);
                (front_load * roll_load).clamp(0.75, 1.35)
            }
        };
        self.weight += (weight_target - self.weight) * (1.0 - (-dt / 0.12).exp());
        let tyre_target = shape * 0.6 * t.tyre * moving * grounded * self.weight;
        // Build-up: a real tyre's force builds over about its own relaxation length of rolling as it takes a
        // set, rather than jumping with the slip (0.18.4's "an immediate force, where a sim ramps and loads it as you
        // load the tyre"). Up to 3 m of rolling at 100%: 0.15 s at 72 km/h, held to 0.3 s when slow.
        let tau = (3.0 * t.buildup / speed.max(3.0)).min(0.3);
        self.tyre_built = if tau > 0.001 { self.tyre_built + (tyre_target - self.tyre_built) * (1.0 - (-dt / tau).exp()) } else { tyre_target };
        self.tyre = match t.rate_limit {
            Some(r) => approach(self.tyre, self.tyre_built, r * dt),
            None => self.tyre_built,
        };

        // Curve and anti-deadzone on the tyre force, then the soft lock wall on top.
        let mut c = t.curve.apply(soft_limit(self.tyre * t.strength));
        if t.antideadzone > 0.0 && c.abs() > 0.002 {
            c = (t.antideadzone + (1.0 - t.antideadzone) * c.abs()).copysign(c);
        }
        // Detail rides in the room the rack force leaves: with the wheel loaded near its top the kicks shrink rather
        // than fight the steering force for the last bit of the motor (never below a fifth, so a kerb mid-corner still
        // shows).
        let headroom = (1.0 - c.abs()).clamp(0.2, 1.0);
        let suspension = self.kick * 0.10 * t.suspension * t.strength * grounded * smoothstep(2.0, 8.0, speed) * headroom;
        let constant = (soft_limit(c + suspension) + wall * t.strength.max(0.5)).clamp(-1.0, 1.0);
        if moving > 0.3 && grounded > 0.9 {
            let m = &mut self.mix;
            m.steps += 1;
            m.rack_sum += c.abs();
            m.rack_max = m.rack_max.max(c.abs());
            m.heavier_max = m.heavier_max.max(self.weight - 1.0);
            m.lighter_max = m.lighter_max.max(1.0 - self.weight);
            m.bumps_sum += suspension.abs();
            m.bumps_max = m.bumps_max.max(suspension.abs());
            if game_slip.is_some() {
                m.game_tyre_steps += 1;
            }
            m.tyre_sign = GAME_SLIP_SIGN;
            if self.sign_votes.1 > 0 {
                m.checks = self.sign_votes.1;
                m.agree = (self.sign_votes.0 as f32 / self.sign_votes.1 as f32 + 1.0) / 2.0;
            }
        }

        // A snap: in a slide at speed, the force swinging toward centre by over a quarter within about 50 ms.
        match self.snap_ref {
            Some((at, then)) if self.clock - at >= 0.05 => {
                let toward_centre = then.abs() > 0.2 && (then - constant) * then.signum() > 0.25;
                if toward_centre && sliding > 0.5 && speed > 5.0 && wall == 0.0 {
                    let s = &mut self.snaps;
                    s.count += 1;
                    if ahead.abs() > 0.06 {
                        s.prediction += 1;
                    } else if grounded < 0.95 {
                        s.air += 1;
                    } else if suspension.abs() > 0.04 {
                        s.kick += 1;
                    } else {
                        s.reading += 1;
                    }
                }
                self.snap_ref = Some((self.clock, constant));
            }
            None => self.snap_ref = Some((self.clock, constant)),
            _ => {}
        }

        let spring = (t.centering * (0.04 + 0.12 * sn) * grounded * t.strength).clamp(0.0, 1.0);
        // Not scaled by the strength: more force should not also mean a heavier, slower wheel.
        let damper = (t.damper_max + (t.damper_min - t.damper_max) * smoothstep(0.0, 20.0, speed)).clamp(0.0, 1.0);

        let road = t.road * (0.01 + 0.035 * sn) * grounded;
        let (mut vib, mut hz) = (road, 18.0 + 40.0 * sn);
        if let Some(e) = tel.engine {
            // faded with the wheels off the ground: in the air the engine runs into the limiter, which
            // buzzed the rim like a rumble strip
            let engine = t.road * 0.05 * (0.4 + 0.6 * e.revs.clamp(0.0, 1.2)) * (1.0 - 0.7 * sn) * grounded;
            if engine > vib {
                vib = engine;
                hz = (e.rpm / 30.0).clamp(14.0, 60.0);
            }
        }
        let bump = self.bump * 0.6 * t.bumps;
        if bump > vib {
            vib = bump;
            hz = 28.0;
        }
        // The front tyres locking (a judder that grows to a lock) or spinning (a lighter, slower shudder), from the
        // game's own wheels. Only the fronts: the rear tyres spinning in a drift are not in the rim.
        if let Some(ty) = tyres.filter(|_| t.slip_feel > 0.0) {
            let lock = 0.28 * t.slip_feel * ty.lock.clamp(0.0, 1.0) * grounded;
            // Not while the car is sideways: an AWD car's fronts spin through a whole drift, and the shudder
            // ran 10-17 s of every 30 (0.18.8's Elegy), a buzz on top of the steering. Gone past 10 degrees of slide.
            let body_slip = tel.speed_side.abs().atan2(tel.speed_fwd.abs().max(1.0));
            let straight = 1.0 - smoothstep(0.08, 0.17, body_slip);
            let spin = 0.14 * t.slip_feel * ty.spin.clamp(0.0, 1.0) * grounded * straight;
            if lock > 0.0 {
                self.mix.lock_secs += dt;
            }
            if spin > 0.0 {
                self.mix.spin_secs += dt;
            }
            if lock > vib && lock >= spin {
                vib = lock;
                hz = 34.0;
            } else if spin > vib {
                vib = spin;
                hz = 22.0;
            }
        }

        self.out = Forces {
            constant,
            spring,
            damper,
            vibration: (vib * t.strength).clamp(0.0, 0.5),
            vibration_hz: hz.clamp(10.0, 80.0),
        };
        self.out
    }
}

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

/// Which way the wheel moves when the force changes: settles whether "Reverse force direction" is right for
/// this wheel, from the wheel itself. A change of force moves the rim within a few hundredths of a second, far faster
/// than hands do, so the force's changes are compared with the change of the rim's speed `LAG` steps later. With the
/// direction right, the rim speeds up the way the force pushes (positive); reversed, the other way (negative).
#[derive(Clone, Debug, Default)]
pub struct DirCheck {
    hist: std::collections::VecDeque<(f32, f32)>,
    sxy: f64,
    sxx: f64,
    syy: f64,
    n: u32,
}

impl DirCheck {
    const LAG: usize = 4;

    /// One step: the force sent (as the model gives it: positive pushes the wheel toward positive input) and where
    /// the wheel is (-1..1).
    pub fn push(&mut self, force: f32, input: f32) {
        self.hist.push_back((force, input));
        if self.hist.len() > Self::LAG + 2 {
            self.hist.pop_front();
        }
        if self.hist.len() < Self::LAG + 2 {
            return;
        }
        let h = &self.hist;
        let k = h.len() - 1;
        let df = h[1].0 - h[0].0;
        let (v_then, v_now) = (h[1].1 - h[0].1, h[k].1 - h[k - 1].1);
        let dv = v_now - v_then;
        if df.abs() > 0.003 && df.is_finite() && dv.is_finite() {
            self.sxy += f64::from(df) * f64::from(dv);
            self.sxx += f64::from(df) * f64::from(df);
            self.syy += f64::from(dv) * f64::from(dv);
            self.n += 1;
        }
    }

    /// How well the rim followed the force since the last call (-1..1) and over how many changes; starts again.
    pub fn take(&mut self) -> (f32, u32) {
        let c = if self.sxx > 0.0 && self.syy > 0.0 { (self.sxy / (self.sxx * self.syy).sqrt()) as f32 } else { 0.0 };
        let n = self.n;
        (self.sxy, self.sxx, self.syy, self.n) = (0.0, 0.0, 0.0, 0);
        (c, n)
    }
}

/// The game's front tyre slip runs opposite the model's (its sign, checked on four cars; 0.18.3).
pub const GAME_SLIP_SIGN: f32 = -1.0;

/// How much heavier the wheel gets for a heavier car: the square root of its mass over a typical car's
/// (1500 kg), by `share` (0 = every car alike), held to 0.6..1.5. A 1000 kg car at full share: 0.82; 2500 kg: 1.29.
pub fn mass_factor(mass_kg: f32, share: f32) -> f32 {
    if !(mass_kg > 0.0) {
        return 1.0;
    }
    (1.0 + share.clamp(0.0, 1.0) * ((mass_kg / 1500.0).sqrt() - 1.0)).clamp(0.6, 1.5)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tuning() -> Tuning {
        Tuning::from_settings(&Settings { ffb_strength: 100, ..Settings::default() })
    }

    fn wheel(input: f32) -> Wheel {
        Wheel { input, lock_rad: 0.6, beyond: 0.0 }
    }

    fn run(model: &mut Model, tel: Telemetry, w: Wheel, secs: f32, t: &Tuning) -> Forces {
        let dt = 0.01;
        let mut f = Forces::default();
        for i in 0..(secs / dt) as usize {
            // a fresh game reading every 3 steps (values nudged so each counts as new)
            let mut tel = tel;
            tel.speed_up += (i / 3) as f32 * 1e-6;
            f = model.step(dt, Some((tel, Duration::from_millis(20))), w, t);
        }
        f
    }

    fn cruising() -> Telemetry {
        Telemetry { speed_fwd: 25.0, ..Telemetry::default() }
    }

    #[test]
    fn the_games_tyre_slip_is_used_with_its_fixed_sign() {
        let t = tuning();
        let mut m = Model::new();
        // a steady corner: the model sees the front sliding one way; the game's tyres say the same, with its own sign
        let corner = Telemetry { speed_fwd: 20.0, speed_side: 1.0, ..Telemetry::default() };
        let tyres = |slip| Telemetry { tyres: Some(Tyres { slip, ground: 1.0, ..Default::default() }), ..corner };
        run(&mut m, tyres(-0.05), wheel(0.0), 3.0, &t);
        let mix = m.take_mix();
        assert_eq!(mix.tyre_sign, -1.0, "the game's sign is opposite the model's, always");
        assert!(mix.checks > 0 && mix.agree > 0.9, "and the checks agree: {mix:?}");
        // now the game says the front grips more than the movement suggests: the rack follows the game
        let with_game = run(&mut m, tyres(-0.02), wheel(0.0), 0.5, &t).constant.abs();
        let mut plain = Model::new();
        let model_only = run(&mut plain, corner, wheel(0.0), 3.5, &t).constant.abs();
        assert!(with_game < model_only, "game {with_game} vs model {model_only}");
    }

    #[test]
    fn a_front_wheel_off_the_ground_lightens_the_rack_and_the_switch_turns_it_off() {
        let corner = Telemetry { speed_fwd: 20.0, speed_side: 1.0, ..Telemetry::default() };
        let on = |ground| Telemetry { tyres: Some(Tyres { slip: -0.05, ground, ..Default::default() }), ..corner };
        let t = tuning();
        let both = run(&mut Model::new(), on(1.0), wheel(0.0), 2.0, &t).constant.abs();
        let one = run(&mut Model::new(), on(0.5), wheel(0.0), 2.0, &t).constant.abs();
        assert!(both > 0.01 && one < both * 0.7, "one front up {one} vs both down {both}");
        let off = Tuning { game_tyres: false, ..t };
        let ignored = run(&mut Model::new(), on(0.5), wheel(0.0), 2.0, &off).constant.abs();
        let model_only = run(&mut Model::new(), corner, wheel(0.0), 2.0, &off).constant.abs();
        assert!((ignored - model_only).abs() < 1e-4, "switched off: the game's tyres ignored, {ignored} vs {model_only}");
    }

    #[test]
    fn the_direction_check_tells_a_reversed_wheel() {
        // a rim with some mass, held loosely, the force changing; the hands move it slowly on their own
        let rim = |reversed: bool| {
            let (mut x, mut v) = (0.0f32, 0.0f32);
            let mut d = DirCheck::default();
            for i in 0..3000 {
                let t = i as f32 * 0.008;
                let force = 0.3 * (t * 9.0).sin() + 0.2 * (t * 23.0).sin();
                let push = if reversed { -force } else { force };
                v += (push * 0.5 - v * 2.0) * 0.008;
                let hands = 0.2 * (t * 0.7).sin();
                x = (x + v * 0.008).clamp(-1.0, 1.0);
                d.push(force, x + hands);
            }
            d.take()
        };
        let (right, n) = rim(false);
        let (wrong, _) = rim(true);
        assert!(right > 0.3 && wrong < -0.3 && n > 1000, "right {right}, reversed {wrong}, {n} changes");
    }

    #[test]
    fn the_tyre_force_builds_with_buildup_and_jumps_without() {
        let corner = Telemetry { speed_fwd: 20.0, tyres: Some(Tyres { slip: -0.08, ground: 1.0, ..Default::default() }), ..Telemetry::default() };
        let instant = Tuning { buildup: 0.0, ..tuning() };
        let gradual = Tuning { buildup: 1.0, ..tuning() };
        let a = run(&mut Model::new(), corner, wheel(0.0), 0.05, &instant).constant.abs();
        let b = run(&mut Model::new(), corner, wheel(0.0), 0.05, &gradual).constant.abs();
        assert!(b < a * 0.6, "50 ms in: built {b} vs instant {a}");
        let settled = run(&mut Model::new(), corner, wheel(0.0), 1.5, &gradual).constant.abs();
        assert!((settled - run(&mut Model::new(), corner, wheel(0.0), 1.5, &instant).constant.abs()).abs() < 0.02, "the same in the end");
    }

    #[test]
    fn heavier_cars_steer_heavier() {
        assert_eq!(mass_factor(1500.0, 1.0), 1.0);
        assert!((mass_factor(1000.0, 1.0) - 0.8165).abs() < 1e-3);
        assert!((mass_factor(2500.0, 1.0) - 1.291).abs() < 1e-3);
        assert!((mass_factor(2500.0, 0.5) - 1.1455).abs() < 1e-3, "half share");
        assert_eq!(mass_factor(17_000.0, 1.0), 1.5, "a bus is held");
        assert_eq!(mass_factor(0.0, 1.0), 1.0, "not read: as before");
        assert_eq!(mass_factor(2500.0, 0.0), 1.0, "off");
    }

    #[test]
    fn a_front_tyre_locking_or_spinning_judders_the_rim() {
        let t = tuning();
        let braking = |lock, spin| Telemetry { speed_fwd: 20.0, tyres: Some(Tyres { ground: 1.0, lock, spin, ..Default::default() }), ..Telemetry::default() };
        let calm = run(&mut Model::new(), braking(0.0, 0.0), wheel(0.0), 0.5, &t);
        let mut m = Model::new();
        let locked = run(&mut m, braking(1.0, 0.0), wheel(0.0), 0.5, &t);
        assert!(locked.vibration > calm.vibration * 2.0 && locked.vibration_hz == 34.0, "{locked:?} vs {calm:?}");
        assert!(m.take_mix().lock_secs > 0.4);
        let spinning = run(&mut Model::new(), braking(0.0, 1.0), wheel(0.0), 0.5, &t);
        assert!(spinning.vibration > calm.vibration && spinning.vibration < locked.vibration && spinning.vibration_hz == 22.0, "{spinning:?}");
        let off = Tuning { slip_feel: 0.0, ..t };
        let quiet = run(&mut Model::new(), braking(1.0, 1.0), wheel(0.0), 0.5, &off);
        assert_eq!(quiet.vibration, calm.vibration, "switched off");
    }

    #[test]
    fn wheelspin_does_not_shudder_while_sideways() {
        let t = tuning();
        let spin = |side| Telemetry { speed_fwd: 15.0, speed_side: side, tyres: Some(Tyres { ground: 1.0, spin: 1.0, ..Default::default() }), ..Telemetry::default() };
        let launch = run(&mut Model::new(), spin(0.0), wheel(0.0), 0.5, &t);
        let drift = run(&mut Model::new(), spin(6.0), wheel(0.0), 0.5, &t);
        assert!(launch.vibration_hz == 22.0 && drift.vibration_hz != 22.0, "{launch:?} {drift:?}");
    }

    #[test]
    fn steering_into_a_corner_pushes_back_and_a_slide_pulls_into_the_counter_steer() {
        let t = tuning();
        let f = run(&mut Model::new(), cruising(), wheel(0.1), 1.0, &t);
        assert!(f.constant < -0.05, "right input, car straight: pushes left ({})", f.constant);
        let slide = Telemetry { speed_fwd: 20.0, speed_side: 5.0, yaw_rate: 0.5, ..Telemetry::default() };
        let f = run(&mut Model::new(), slide, wheel(0.0), 1.0, &t);
        assert!(f.constant > 0.05, "tail out to the right: pulls right ({})", f.constant);
    }

    #[test]
    fn with_build_up_off_there_is_no_lag_between_steps() {
        // (the build-up is on by default; at 0 the force is raw, as before)
        let t = Tuning { buildup: 0.0, ..tuning() };
        let mut m = Model::new();
        run(&mut m, cruising(), wheel(0.0), 0.5, &t);
        // the wheel jumps: the very next step already has the full force
        let f = m.step(0.01, Some((cruising(), Duration::ZERO)), wheel(0.1), &t);
        let settled = run(&mut m, cruising(), wheel(0.1), 0.5, &t);
        assert!((f.constant - settled.constant).abs() < 0.01, "{} vs {}", f.constant, settled.constant);
    }

    #[test]
    fn rate_limit_and_smoothing_only_when_asked() {
        let mut t = tuning();
        t.rate_limit = Some(1.0);
        let mut m = Model::new();
        run(&mut m, cruising(), wheel(0.0), 0.5, &t);
        let f = m.step(0.01, Some((cruising(), Duration::ZERO)), wheel(0.2), &t);
        assert!(f.constant.abs() <= 0.011, "limited to 1 per second ({})", f.constant);
    }

    #[test]
    fn steering_past_the_grip_peak_goes_light() {
        let t = tuning();
        let at_peak = run(&mut Model::new(), cruising(), wheel(SLIP_PEAK / 0.6), 1.0, &t).constant.abs();
        let past = run(&mut Model::new(), cruising(), wheel(0.8), 1.0, &t).constant.abs();
        assert!(past < at_peak * 0.7, "{past} vs {at_peak}");
    }

    #[test]
    fn curves_shape_the_force() {
        assert!((Curve::Linear.apply(0.3) - 0.3).abs() < 1e-6);
        assert!(Curve::Boosted(3.0).apply(0.2) > 0.4, "boosted: steep start");
        assert!(Curve::Gamma(0.5).apply(0.25) > 0.45);
        assert!(Curve::Boosted(3.0).apply(-0.2) < 0.0, "sign kept");
        assert!((Curve::Boosted(3.0).apply(1.0) - 1.0).abs() < 1e-6);
    }

    #[test]
    fn the_soft_lock_is_a_wall_even_standing_still() {
        let t = tuning();
        let w = Wheel { input: 1.0, lock_rad: 0.6, beyond: 0.05 };
        let f = run(&mut Model::new(), Telemetry::default(), w, 0.5, &t);
        assert!(f.constant < -0.4, "pushes back left ({})", f.constant);
        let f = run(&mut Model::new(), Telemetry::default(), Wheel { beyond: -0.05, ..w }, 0.5, &t);
        assert!(f.constant > 0.4);
    }

    #[test]
    fn stale_telemetry_fades_out() {
        let t = tuning();
        let mut m = Model::new();
        run(&mut m, cruising(), wheel(0.2), 1.0, &t);
        let mut f = Forces::default();
        for _ in 0..200 {
            f = m.step(0.01, Some((cruising(), Duration::from_secs(2))), wheel(0.2), &t);
        }
        assert!(f.is_silent(), "{f:?}");
    }

    #[test]
    fn the_damper_blends_from_standstill_to_speed() {
        let t = tuning();
        let still = run(&mut Model::new(), Telemetry::default(), wheel(0.0), 0.3, &t).damper;
        let fast = run(&mut Model::new(), cruising(), wheel(0.0), 0.3, &t).damper;
        assert!((still - 0.25).abs() < 0.01 && (fast - 0.20).abs() < 0.01, "{still} {fast}");
    }

    #[test]
    fn the_soft_limit_rounds_off_the_top_without_steps() {
        assert_eq!(soft_limit(0.5), 0.5);
        let mut last = 0.0;
        for i in 1..=300 {
            let v = soft_limit(i as f32 / 100.0);
            assert!(v >= last && v < 1.0 + 1e-6, "{i} {v}");
            last = v;
        }
        assert!(soft_limit(-3.0) < -0.99);
    }

    #[test]
    fn one_in_air_reading_mid_slide_keeps_the_force() {
        let t = tuning();
        let mut m = Model::new();
        let slide = Telemetry { speed_fwd: 20.0, speed_side: 6.0, ..Telemetry::default() };
        let before = run(&mut m, slide, wheel(0.0), 1.0, &t).constant;
        let mut air = slide;
        air.in_air = true;
        air.speed_up = 0.5;
        let during = run(&mut m, air, wheel(0.0), 0.03, &t).constant;
        assert!(before.abs() > 0.2 && (during - before).abs() < 0.05, "{before} {during}");
    }

    #[test]
    fn roll_weight_ramps_through_a_transition_instead_of_stepping() {
        let t = tuning();
        let mut m = Model::new();
        let corner = Telemetry { speed_fwd: 20.0, speed_side: 1.0, roll: 0.05, ..Telemetry::default() };
        // level first, so the resting stance is level; then into the corner
        run(&mut m, Telemetry { roll: 0.0, ..corner }, wheel(0.0), 1.0, &t);
        run(&mut m, corner, wheel(0.0), 0.6, &t);
        let loaded = m.weight;
        // flicked level (the middle of a left-right): the weight drains, but not in one step
        let level = Telemetry { roll: 0.0, ..corner };
        run(&mut m, level, wheel(0.0), 0.03, &t);
        let just_after = m.weight;
        run(&mut m, level, wheel(0.0), 0.6, &t);
        let drained = m.weight;
        assert!(loaded > 1.05, "{loaded}");
        assert!(just_after > drained + 0.5 * (loaded - drained), "stepped: {loaded} -> {just_after} -> {drained}");
        assert!(drained < loaded - 0.03, "{loaded} {drained}");
    }

    #[test]
    fn a_diving_nose_makes_the_wheel_heavier() {
        let t = tuning();
        let run_with = |pitch_end: f32| {
            let mut m = Model::new();
            let mut f = Forces::default();
            for i in 0..40 {
                // level for a while, then the nose dips (braking) or lifts
                let pitch = if i < 30 { 0.0 } else { pitch_end };
                let tel = Telemetry { speed_fwd: 20.0, speed_side: 1.0, pitch, ..Telemetry::default() };
                for _ in 0..3 {
                    f = m.step(0.011, Some((tel, Duration::ZERO)), wheel(0.0), &t);
                }
            }
            f.constant.abs()
        };
        let level = run_with(0.0);
        assert!(run_with(-0.03) > level * 1.1, "dive {} level {level}", run_with(-0.03));
        assert!(run_with(0.03) < level * 0.9, "lift {} level {level}", run_with(0.03));
    }

    #[test]
    fn the_damper_does_not_grow_with_the_strength() {
        let weak = Tuning::from_settings(&Settings { ffb_strength: 20, ..Settings::default() });
        let strong = Tuning::from_settings(&Settings { ffb_strength: 100, ..Settings::default() });
        let a = run(&mut Model::new(), Telemetry::default(), wheel(0.0), 0.3, &weak).damper;
        let b = run(&mut Model::new(), Telemetry::default(), wheel(0.0), 0.3, &strong).damper;
        assert!((a - b).abs() < 1e-6, "{a} {b}");
    }

    #[test]
    fn prediction_runs_ahead_of_a_growing_slide() {
        let mut t = tuning();
        let step = |m: &mut Model, side: f32, t: &Tuning| {
            let tel = Telemetry { speed_fwd: 20.0, speed_side: side, ..Telemetry::default() };
            let mut f = Forces::default();
            for _ in 0..3 {
                f = m.step(0.011, Some((tel, Duration::ZERO)), wheel(0.0), t);
            }
            f.constant
        };
        t.lead = 0.0;
        let mut plain = Model::new();
        let mut a = 0.0;
        for i in 0..6 {
            a = step(&mut plain, 0.2 * i as f32, &t);
        }
        t.lead = 1.0;
        let mut ahead = Model::new();
        let mut b = 0.0;
        for i in 0..6 {
            b = step(&mut ahead, 0.2 * i as f32, &t);
        }
        assert!(b > a + 0.01, "predicted {b} vs plain {a}");
    }

    #[test]
    fn antideadzone_lifts_small_forces() {
        let mut t = tuning();
        t.antideadzone = 0.1;
        let f = run(&mut Model::new(), cruising(), wheel(0.01), 1.0, &t);
        assert!(f.constant.abs() >= 0.1, "{}", f.constant);
    }
}
