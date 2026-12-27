//! The "IKT model": our own GTA VI implementation of ikt's FFB v3 formula and research from his Manual
//! Transmission mod for GTA V; the model's design is his. Written from his public notes, the descriptions of his
//! settings, his defaults and telemetry from his mod (a GTA V drive on a 4 Nm setting, December 2026); none of his
//! code is used.
//!
//! What his model does, and the numbers his CSV showed (his defaults):
//!
//! - **Rack**: the steered tyres' sideways force, summed, over the car's mass: the front's sideways acceleration
//!   (m/s²). Full force at 15 m/s² (`LateralAccelerationAtFullFFB` against `SATAmpMult`). Past the grip peak each
//!   front's force fades, to 25% by 1.5 times the peak, weighted by the tyres' loads. A locking tyre loses its part.
//! - **Normal load**: front-right load minus front-left (N), split into bands at 1 Hz and 10 Hz, mixed 0.5 / 1 / 0
//!   (low, mid, high), on the same scale as the rack (N over mass, over 15). It adds to the rack in a corner.
//! - **Viscous damping**: -0.005 Nm per degree a second of rim speed, at most 0.1 Nm. Small.
//! - **Rack resistance**: 0.2 Nm against the rim's motion, easing in from about 8 to 60 degrees a second.
//! - **Tyre scrub**: standing and slow, the parked tyre holds the steering like a spring and breaks away at about
//!   1 Nm; gone by about 3 m/s.
//! - Everything in Nm, against the wheelbase's rated torque; the parts simply added, then clipped.
//!
//! What GTA VI gives us instead: no per-tyre sideways force has been found yet, so the rack uses its physical
//! equivalent from the game's own numbers: the front axle's share of the load (the game's tyre loads, +0xBBC) times
//! the front axle's sideways acceleration (the car's sideways acceleration plus its yaw acceleration at the axle).
//! With the usual weight spread along a car (yaw inertia about mass x a x b) the two are the same. When the tyre force
//! field turns up, it replaces this stand-in.

use crate::ffb::{smoothstep, Forces, Telemetry, Wheel};
use std::time::Duration;

/// The game reading is too old to drive the wheel.
/// The soft lock's wall at its firmest, Nm: the base's full force when it is weaker.
const WALL_NM: f32 = 4.0;
const STALE_AFTER: Duration = crate::ffb::STALE_AFTER;
/// Distance from the centre of mass to the front axle, metres (the same stand-in the older model uses).
const FRONT_AXLE_M: f32 = 1.3;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct V3Tuning {
    /// The wheelbase's rated torque: 1.0 of output (DirectInput 10000).
    pub wheelbase_nm: f32,
    /// The front's sideways acceleration that gives full force, m/s².
    pub full_lat: f32,
    /// The rack's strength (his SATAmpMult).
    pub rack: f32,
    /// Overall strength and this car's share (the older model's Strength and per-car force), 0..1.
    pub strength: f32,
    /// Where the understeer fade ends (a multiple of the grip peak) and what is left there.
    pub fade_end: f32,
    pub fade_min: f32,
    /// The grip peak, radians of slip (the game's tyre data when found, else a stand-in).
    pub slip_peak: f32,
    /// Normal load bands: strengths of the slow, middle and quick parts; crossovers, Hz.
    pub load_low: f32,
    pub load_mid: f32,
    pub load_high: f32,
    pub load_low_hz: f32,
    pub load_high_hz: f32,
    /// Viscous damping, Nm per degree a second, and its cap, Nm.
    pub viscous: f32,
    pub viscous_max: f32,
    /// Rack resistance, Nm, and the rim speeds it eases in over, degrees a second.
    pub resist: f32,
    pub resist_from: f32,
    pub resist_full: f32,
    /// Tyre scrub: strength (0..1), stiffness (Nm per degree of road-wheel angle), breakaway (Nm), relaxation
    /// length (m), full strength below and none above these speeds (m/s).
    pub scrub: f32,
    pub scrub_stiff: f32,
    pub scrub_break: f32,
    pub scrub_relax: f32,
    pub scrub_full_speed: f32,
    pub scrub_zero_speed: f32,
    /// Main steering torque below this does not release the rack friction, Nm (his main-force dead zone).
    pub resist_deadband: f32,
    /// Suspension: strength (share of full force per m/s of left-against-right compression speed) and averaging, s.
    pub suspension: f32,
    pub suspension_time: f32,
    /// Collision knock strength, 0..1 of full force at most.
    pub collision: f32,
    /// Smoothing of the forces that come from the game's readings (rack and tyre load), seconds. The game
    /// gives a new tyre force every 25-40 ms; held, that is a staircase a direct-drive rim plays as cogging.
    pub smoothing: f32,
    /// The car's mass, kg (the game's).
    pub mass: f32,
    /// Surface: the rough ground the game reports under the front tyres, as uneven jolts at the rim.
    pub road: f32,
}

impl Default for V3Tuning {
    fn default() -> Self {
        V3Tuning {
            wheelbase_nm: 4.0,
            full_lat: 15.0,
            rack: 1.0,
            strength: 1.0,
            fade_end: 1.5,
            fade_min: 0.25,
            slip_peak: 0.155,
            load_low: 0.5,
            load_mid: 1.0,
            load_high: 0.0,
            load_low_hz: 1.0,
            load_high_hz: 10.0,
            viscous: 0.005,
            viscous_max: 0.1,
            resist: 0.2,
            resist_from: 5.0,
            resist_full: 60.0,
            resist_deadband: 0.05,
            suspension: 0.0,
            suspension_time: 0.1,
            scrub: 1.0,
            scrub_stiff: 0.5,
            scrub_break: 1.0,
            scrub_relax: 0.25,
            scrub_full_speed: 0.1,
            scrub_zero_speed: 2.0,
            collision: 1.0,
            smoothing: 0.0,
            mass: 1500.0,
            road: 0.0,
        }
    }
}

impl V3Tuning {
    pub fn from_settings(s: &crate::profile::Settings) -> V3Tuning {
        let pct = |v: u32| v as f32 / 100.0;
        V3Tuning {
            wheelbase_nm: (s.v3_wheelbase_nm10.clamp(5, 300)) as f32 / 10.0,
            full_lat: (s.v3_full_lat10.clamp(10, 500)) as f32 / 10.0,
            rack: pct(s.v3_rack.min(300)),
            strength: pct(s.ffb_strength.min(100)),
            fade_end: pct(s.v3_fade_end.clamp(101, 500)),
            fade_min: pct(s.v3_fade_min.min(100)),
            load_low: pct(s.v3_load_low.min(300)),
            load_mid: pct(s.v3_load_mid.min(300)),
            load_high: pct(s.v3_load_high.min(300)),
            load_low_hz: (s.v3_load_low_hz10.clamp(1, 200)) as f32 / 10.0,
            load_high_hz: (s.v3_load_high_hz.clamp(1, 60)) as f32,
            viscous: s.v3_viscous.min(200) as f32 / 1000.0,
            viscous_max: pct(s.v3_viscous_max.min(500)),
            resist: pct(s.v3_resist.min(200)),
            resist_from: s.v3_resist_from.min(500) as f32,
            resist_full: (s.v3_resist_full.max(s.v3_resist_from + 1)).min(1000) as f32,
            resist_deadband: pct(s.v3_resist_deadband.min(400)),
            scrub: pct(s.v3_scrub.min(200)),
            scrub_stiff: pct(s.v3_scrub_stiff.min(500)),
            scrub_break: pct(s.v3_scrub_break.min(500)),
            scrub_relax: pct(s.v3_scrub_relax.clamp(5, 500)),
            scrub_full_speed: s.v3_scrub_full10.min(100) as f32 / 10.0,
            scrub_zero_speed: (s.v3_scrub_zero10.max(s.v3_scrub_full10 + 1)).min(200) as f32 / 10.0,
            suspension: pct(s.v3_suspension.min(300)),
            suspension_time: pct(s.v3_suspension_time.clamp(1, 100)),
            collision: pct(s.v3_collision.min(200)),
            smoothing: s.v3_smooth_ms.min(100) as f32 / 1000.0,
            road: pct(s.ffb_road.min(200)),
            ..V3Tuning::default()
        }
    }
}

/// The soft lock's wall, -1..1 of a base of `full` Nm, for a rim `beyond` the lock (a share of its angle, signed).
/// In newton-metres, not the base's full force: a full 8 Nm pushed the rim back off the lock (onepunchdoge, RS50);
/// WALL_NM is firm on any base and the most a 4 Nm base gives.
pub fn wall(beyond: f32, full: f32) -> f32 {
    if beyond != 0.0 { -(beyond / 0.06).clamp(-1.0, 1.0) * (WALL_NM / full.max(0.5)).min(1.0) } else { 0.0 }
}

/// Each part of the last step, in Nm at the rim (positive pushes the rim right), for the log.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Parts {
    pub rack: f32,
    pub load: f32,
    pub viscous: f32,
    pub resist: f32,
    pub scrub: f32,
    pub collision: f32,
    pub total: f32,
    /// The front's sideways acceleration the rack used, m/s², and the understeer factor.
    pub front_lat: f32,
    pub understeer: f32,
    /// The front axle's share of the load (from the game's tyre loads, 0.5 when not read).
    pub share: f32,
    pub rim_dps: f32,
    pub suspension: f32,
    /// Whether the rack came from the game's own tyre forces (true) or the stand-in; and the stand-in's value, to
    /// compare.
    pub from_tyres: bool,
    pub stand_in: f32,
}

#[derive(Default)]
pub struct ModelV3 {
    out: Forces,
    pub parts: Parts,
    clock: f32,
    // game readings
    last_values: Option<[f32; 4]>,
    last_reading_clock: f32,
    /// Rates of change of the sideways and forward speeds (m/s²) and of the yaw rate, from readings.
    a_side: f32,
    yaw_acc: f32,
    a_fwd: f32,
    // normal load bands
    load_lower: f32,
    load_mid: f32,
    load_ready: bool,
    // rim
    rim_last: Option<f32>,
    rim_dps: f32,
    // scrub: where the parked tyre's patch points, degrees of road-wheel angle
    patch: Option<f32>,
    // suspension, averaged
    susp: f32,
    // the game-driven forces (rack and tyre load), smoothed
    smooth: f32,
    // collision
    knock: f32,
    knock_sign: f32,
    // surface: metres rolled
    rolled: f32,
}

/// A repeatable random height in -1..1 for bump number `k` of a layer.
fn bump_height(k: i64, seed: u64) -> f32 {
    let mut x = (k as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ seed;
    x ^= x >> 31;
    x = x.wrapping_mul(0xBF58_476D_1CE4_E5B9);
    x ^= x >> 27;
    x = x.wrapping_mul(0x94D0_49BB_1331_11EB);
    x ^= x >> 31;
    (x >> 40) as f32 / (1u64 << 23) as f32 - 1.0
}

/// Uneven ground as the rim feels it at `m` metres rolled: bumps of random size and side, `spacing` metres apart,
/// eased from one to the next (no corners, so no buzz), with every third bump of a layer skipped to break the rhythm.
fn ground_at(m: f32, layers: &[(f32, f32, u64)]) -> f32 {
    layers
        .iter()
        .map(|&(spacing, weight, seed)| {
            let x = m / spacing;
            let k = x.floor() as i64;
            let f = x - k as f32;
            let h = |k: i64| if bump_height(k, seed ^ 0x5555).abs() < 0.33 { 0.0 } else { bump_height(k, seed) };
            let ease = (1.0 - (f * std::f32::consts::PI).cos()) / 2.0;
            weight * (h(k) + (h(k + 1) - h(k)) * ease)
        })
        .sum()
}

/// Rough ground: big jolts about 2.5 m apart, smaller ones about 0.9 m apart (at 10 m/s, about 4 and 11 a second).
const ROUGH: [(f32, f32, u64); 2] = [(2.5, 0.7, 0x51), (0.9, 0.3, 0x52)];

impl ModelV3 {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn step(&mut self, dt: f32, telemetry: Option<(Telemetry, Duration)>, wheel: Wheel, rim_deg: f32, t: &V3Tuning) -> Forces {
        let dt = dt.clamp(0.0005, 0.1);
        self.clock += dt;
        let full = t.wheelbase_nm.max(0.5);
        // the soft lock, as in the older model: the wheel's own end stop, even standing still
        let wall = wall(wheel.beyond, full);

        // the rim's speed, degrees a second (lightly smoothed: the wheel is read every 8 ms)
        if let Some(prev) = self.rim_last {
            let raw = (rim_deg - prev) / dt;
            self.rim_dps += (raw - self.rim_dps) * (dt / (dt + 0.02));
        }
        self.rim_last = Some(rim_deg);
        let dps = self.rim_dps;
        // viscous damping and rack resistance work whenever the wheel is driven
        let viscous = (-t.viscous * dps).clamp(-t.viscous_max, t.viscous_max);

        let fresh = telemetry.filter(|(_, age)| *age <= STALE_AFTER);
        let Some((tel, _)) = fresh else {
            // no car, paused or stale: everything from the car fades out; the soft lock stays
            let k = 3.0 * dt;
            let c = self.out.constant + (wall - self.out.constant).clamp(-k.max(if wall != 0.0 { 1.0 } else { 0.0 }), k);
            self.out = Forces { constant: c, vibration: (self.out.vibration - k).max(0.0), ..Forces::default() };
            self.last_values = None;
            self.load_ready = false;
            self.patch = None;
            self.smooth = 0.0;
            self.parts = Parts::default();
            return self.out;
        };

        let speed = tel.speed_fwd.abs();
        // a new game reading: the car's accelerations (the readings come 20 to 60 times a second)
        let values = [tel.speed_fwd, tel.speed_side, tel.yaw_rate, tel.speed_up];
        if self.last_values != Some(values) {
            if let Some(p) = self.last_values {
                let gap = (self.clock - self.last_reading_clock).clamp(0.008, 0.2);
                // in the car's frame: right-positive sideways, forward-positive; yaw positive to the left. The rates
                // of change come from readings (20 to 60 a second, so lightly averaged, about 40 ms); the turning part
                // (yaw times speed) is worked out every step below.
                let dside = (tel.speed_side - p[1]) / gap;
                let dfwd = (tel.speed_fwd - p[0]) / gap;
                let yaw_acc = (tel.yaw_rate - p[2]) / gap;
                let k = gap / (gap + 0.04);
                let jerk = (dside - self.a_side).hypot(dfwd - self.a_fwd) / gap;
                // a collision, as his: the acceleration past 75 m/s² and the jerk past 10^3.3 m/s³; the force grows
                // to its limit (full) by a jerk of 10^5.3 (building impacts are about 5.3)
                let accel = dside.hypot(dfwd);
                let jlog = jerk.max(1.0).log10();
                if accel >= 75.0 && jlog >= 3.3 && !tel.in_air {
                    let size = ((jlog - 3.3) / (5.3 - 3.3)).clamp(0.05, 1.0);
                    if size > self.knock {
                        self.knock = size;
                        self.knock_sign = if (dside - self.a_side).abs() > 1.0 { (dside - self.a_side).signum() } else { 1.0 };
                    }
                }
                self.a_side += (dside - self.a_side) * k;
                self.a_fwd += (dfwd - self.a_fwd) * k;
                self.yaw_acc += (yaw_acc - self.yaw_acc) * k;
            }
            self.last_values = Some(values);
            self.last_reading_clock = self.clock;
        }
        let tyres = tel.tyres;
        let ground = tyres.map_or(if tel.in_air { 0.0 } else { 1.0 }, |ty| ty.ground);

        // ---- rack: the front tyres' sideways force over the car's mass
        let share = tyres
            .and_then(|ty| ty.front_loads.map(|l| (l[0] + l[1]) / ty.total_load.max(1.0)))
            .filter(|s| (0.2..=0.8).contains(s))
            .unwrap_or(0.5);
        // the car's sideways acceleration (rate of sideways speed, minus yaw times forward speed), and at the front axle
        let a_side = self.a_side - tel.yaw_rate * tel.speed_fwd;
        let front_side = a_side - FRONT_AXLE_M * self.yaw_acc;
        let stand_in = share * front_side * ground * smoothstep(0.5, 3.0, speed);
        // the game's own tyre forces when read: the two fronts' sideways force over the car's mass, as his
        let from_tyres = tyres.and_then(|ty| ty.front_fy);
        let slip = tyres.map_or(0.0, |ty| ty.slip.abs());
        let front_lat = from_tyres.map_or(stand_in, |f| (f[0] + f[1]) / t.mass.max(100.0));
        let u = slip / t.slip_peak.max(0.02);
        let understeer = if u <= 1.0 { 1.0 } else { 1.0 - (1.0 - t.fade_min) * smoothstep(1.0, t.fade_end.max(1.01), u) };
        let lock = tyres.map_or(0.0, |ty| ty.lock).clamp(0.0, 1.0);
        let rack_frac = -front_lat * understeer * (1.0 - lock) * t.rack / t.full_lat.max(1.0);
        let rack = rack_frac.clamp(-1.0, 1.0) * full;

        // ---- normal load: right front minus left front, in bands
        let mut load = 0.0;
        if let Some(l) = tyres.and_then(|ty| ty.front_loads) {
            let signed = l[1] - l[0];
            if !self.load_ready {
                self.load_lower = signed;
                self.load_mid = 0.0;
                self.load_ready = true;
            }
            let a_lo = dt / (dt + 1.0 / (std::f32::consts::TAU * t.load_low_hz.max(0.05)));
            let a_hi = dt / (dt + 1.0 / (std::f32::consts::TAU * t.load_high_hz.max(0.5)));
            self.load_lower += (signed - self.load_lower) * a_lo;
            let high_passed = signed - self.load_lower;
            self.load_mid += (high_passed - self.load_mid) * a_hi;
            let upper = high_passed - self.load_mid;
            let blended = self.load_lower * t.load_low + self.load_mid * t.load_mid + upper * t.load_high;
            load = (blended / t.mass.max(100.0) / t.full_lat.max(1.0)).clamp(-1.0, 1.0) * full * ground;
        } else {
            self.load_ready = false;
        }

        // ---- rack friction: always against the rim's motion, released when the main force is what turns the wheel
        // ---- smoothing: the rack and tyre load come in steps, one per game reading; a direct-drive rim
        // plays the staircase as cogging. Rounded over the set time (about one reading); damping, friction, scrub and
        // the soft lock are worked out from the rim every step and stay instant.
        let game = rack + load;
        self.smooth = if t.smoothing > 0.0 { self.smooth + (game - self.smooth) * (dt / (dt + t.smoothing)) } else { game };
        let main = self.smooth;
        let released = main.abs() > t.resist_deadband && main.signum() == dps.signum();
        let resist = if released { 0.0 } else { -t.resist * smoothstep(t.resist_from, t.resist_full, dps.abs()) * dps.signum() };

        // ---- suspension: left against right compression speed, averaged (his default strength is 0)
        let bump = tyres.and_then(|ty| ty.bump).unwrap_or(0.0);
        self.susp += (bump - self.susp) * (dt / (dt + t.suspension_time.max(0.005)));
        let suspension = (self.susp * t.suspension * 0.25).clamp(-0.5, 0.5) * full * ground;

        // ---- tyre scrub: standing and slow, the tyre's patch holds the steering
        let road_deg = wheel.input * wheel.lock_rad.to_degrees();
        let scrub_k = t.scrub * (1.0 - smoothstep(t.scrub_full_speed, t.scrub_zero_speed, speed)) * ground;
        let mut scrub = 0.0;
        if scrub_k > 0.0 && t.scrub_stiff > 0.0 {
            let mut patch = self.patch.unwrap_or(road_deg);
            // rolling lets the patch follow the steering over the relaxation length
            patch += (road_deg - patch) * (speed * dt / t.scrub_relax.max(0.05)).min(1.0);
            let mut torque = -t.scrub_stiff * (road_deg - patch);
            if torque.abs() > t.scrub_break {
                // past breakaway the patch slides: it stays at the breakaway angle behind the steering
                torque = t.scrub_break * torque.signum();
                patch = road_deg + torque / t.scrub_stiff;
            }
            self.patch = Some(patch);
            // the parked tyre is a stiff spring; on a light direct-drive rim it bounces (a tester's RS50). Its own
            // damping (ours): about critical for the spring, never more than the breakaway
            let damp = (-0.05 * t.scrub_stiff * dps).clamp(-t.scrub_break, t.scrub_break);
            scrub = (torque + damp) * scrub_k;
        } else {
            self.patch = None;
        }

        // ---- collision knock
        let collision = self.knock * self.knock_sign * t.collision * full;
        // his collision duration: 0.1 s
        self.knock = (self.knock - dt / 0.1).max(0.0);

        let total = main + viscous + resist + scrub + collision + suspension;
        let constant = ((total / full) * t.strength + wall).clamp(-1.0, 1.0);

        // Surface: the rough ground the game reports under the front tyres, as uneven jolts through the
        // steering (a torque, not a vibration: 0.24.2's steady shake felt like a buzz), as big as the game makes that
        // ground's bumps. Smooth road: nothing.
        self.rolled = (self.rolled + speed.abs() * dt) % 100_000.0;
        let rough = tyres.and_then(|ty| ty.surface).map_or(0.0, |sf| sf.rough);
        let moving = smoothstep(0.5, 6.0, speed.abs()) * ground;
        let surface = t.road * 0.35 * rough * ground_at(self.rolled, &ROUGH) * moving;
        let constant = (constant + surface / full * t.strength).clamp(-1.0, 1.0);
        self.parts = Parts {
            rack,
            load,
            viscous,
            resist,
            scrub,
            collision,
            total,
            front_lat,
            understeer,
            share,
            rim_dps: dps,
            suspension,
            from_tyres: from_tyres.is_some(),
            stand_in,
        };
        self.out = Forces { constant, spring: 0.0, damper: 0.0, vibration: 0.0, vibration_hz: 0.0 };
        self.out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ffb::Tyres;

    fn tel(speed: f32, side: f32, yaw: f32) -> Telemetry {
        Telemetry {
            speed_fwd: speed,
            speed_side: side,
            yaw_rate: yaw,
            tyres: Some(Tyres { ground: 1.0, front_loads: Some([4000.0, 4000.0]), total_load: 16000.0, ..Default::default() }),
            ..Default::default()
        }
    }
    fn wheel(input: f32) -> Wheel {
        Wheel { input, lock_rad: 0.6, beyond: 0.0 }
    }
    fn run(m: &mut ModelV3, te: Telemetry, w: Wheel, rim: f32, secs: f32, t: &V3Tuning) -> Forces {
        let mut f = Forces::default();
        let mut s = 0.0;
        while s < secs {
            f = m.step(0.008, Some((te, Duration::ZERO)), w, rim, t);
            s += 0.008;
        }
        f
    }

    #[test]
    fn a_steady_left_turn_pushes_the_rim_back_to_the_right() {
        // 25 m/s turning left at 0.32 rad/s: 8 m/s² to the left; half the load on the front: 4 m/s² at the front
        let t = V3Tuning::default();
        let f = run(&mut ModelV3::new(), tel(25.0, 0.0, 0.32), wheel(-0.1), -45.0, 0.5, &t);
        assert!(f.constant > 0.2 && f.constant < 0.35, "{f:?}");
    }

    #[test]
    fn surface_follows_the_games_ground() {
        let mut t = V3Tuning::default();
        t.road = 1.0;
        // the spread of the force over 3 s at 15 m/s, straight ahead
        let spread = |rough: Option<f32>, t: &V3Tuning| {
            let mut te = tel(15.0, 0.0, 0.0);
            te.tyres.as_mut().unwrap().surface = rough.map(|r| crate::ffb::Surface { rough: r, grip: 1.0 });
            let mut m = ModelV3::new();
            let (mut lo, mut hi) = (f32::MAX, f32::MIN);
            for i in 0..375 {
                let f = m.step(0.008, Some((te, Duration::ZERO)), wheel(0.0), 0.0, t);
                if i > 60 {
                    lo = lo.min(f.constant);
                    hi = hi.max(f.constant);
                }
                assert_eq!(f.vibration, 0.0, "no shaking effect, only torque");
            }
            hi - lo
        };
        assert!(spread(Some(0.0), &t) < 0.01, "smooth road: nothing");
        let rough = spread(Some(1.0), &t);
        assert!(rough > 0.08, "rough ground jolts the rim: {rough}");
        assert!(spread(Some(1.6), &t) > rough, "gravel more than grass");
    }

    #[test]
    fn ground_bumps_are_eased_and_uneven() {
        // no step between two points a centimetre apart, and not the same bump over and over
        let mut worst = 0.0f32;
        let mut seen = Vec::new();
        for i in 0..2000 {
            let m = i as f32 * 0.01;
            worst = worst.max((ground_at(m + 0.01, &ROUGH) - ground_at(m, &ROUGH)).abs());
            seen.push((ground_at(m, &ROUGH) * 10.0).round() as i32);
        }
        assert!(worst < 0.05, "a step of {worst}");
        seen.sort();
        seen.dedup();
        assert!(seen.len() > 8, "{seen:?}");
    }

    #[test]
    fn the_game_tyre_forces_drive_the_rack_when_read() {
        // 1500 kg, the two fronts pushing 3000 N each to the left: 4 m/s² of front sideways force, as his model
        let t = V3Tuning::default();
        let mut te = tel(25.0, 0.0, 0.0);
        te.tyres.as_mut().unwrap().front_fy = Some([-3000.0, -3000.0]);
        let mut m = ModelV3::new();
        let f = run(&mut m, te, wheel(-0.1), -45.0, 0.5, &t);
        assert!((f.constant - 4.0 / 15.0).abs() < 0.01 && m.parts.from_tyres, "{f:?} {:?}", m.parts);
    }

    #[test]
    fn the_rack_friction_lets_go_when_the_main_force_turns_the_wheel() {
        let t = V3Tuning { scrub: 0.0, viscous: 0.0, ..Default::default() };
        let mut te = tel(25.0, 0.0, 0.0);
        // the rack pushes right (fronts pushing left) and the rim moves right with it: no friction
        te.tyres.as_mut().unwrap().front_fy = Some([-3000.0, -3000.0]);
        let mut m = ModelV3::new();
        let mut rim = 0.0;
        for _ in 0..60 {
            rim += 100.0 * 0.008;
            m.step(0.008, Some((te, Duration::ZERO)), wheel(0.0), rim, &t);
        }
        assert_eq!(m.parts.resist, 0.0, "{:?}", m.parts);
        // turning against it: friction
        for _ in 0..60 {
            rim -= 100.0 * 0.008;
            m.step(0.008, Some((te, Duration::ZERO)), wheel(0.0), rim, &t);
        }
        assert!((m.parts.resist - t.resist).abs() < 0.01, "{:?}", m.parts);
    }

    #[test]
    fn smoothing_rounds_the_steps_between_game_readings() {
        // the game's tyre force jumps from 0 to a turn: held, the rack steps at once; smoothed over 20 ms it gets
        // there in about a reading (35 ms) without a step, and damping is not slowed
        let base = V3Tuning { viscous: 0.0, resist: 0.0, scrub: 0.0, ..Default::default() };
        let smooth = V3Tuning { smoothing: 0.02, ..base };
        let mut te = tel(25.0, 0.0, 0.0);
        te.tyres.as_mut().unwrap().front_fy = Some([0.0, 0.0]);
        let (mut a, mut b) = (ModelV3::new(), ModelV3::new());
        let _ = run(&mut a, te, wheel(0.0), 0.0, 0.2, &base);
        let _ = run(&mut b, te, wheel(0.0), 0.0, 0.2, &smooth);
        te.tyres.as_mut().unwrap().front_fy = Some([-2000.0, -2000.0]);
        let held = a.step(0.008, Some((te, Duration::ZERO)), wheel(0.0), 0.0, &base).constant;
        let first = b.step(0.008, Some((te, Duration::ZERO)), wheel(0.0), 0.0, &smooth).constant;
        assert!(held > 0.1, "{held}");
        assert!(first < held * 0.4, "smoothed first step {first} of {held}");
        let after = run(&mut b, te, wheel(0.0), 0.0, 0.035, &smooth).constant;
        assert!(after > held * 0.75, "after a reading {after} of {held}");
        // damping is instant either way
        let damp = V3Tuning { viscous: 0.005, viscous_max: 0.1, ..smooth };
        let mut c = ModelV3::new();
        let _ = c.step(0.008, Some((tel(25.0, 0.0, 0.0), Duration::ZERO)), wheel(0.0), 0.0, &damp);
        let f = c.step(0.008, Some((tel(25.0, 0.0, 0.0), Duration::ZERO)), wheel(0.0), 0.4, &damp);
        assert!(f.constant < -0.005, "{f:?}");
    }

    #[test]
    fn a_parked_rim_does_not_bounce_on_the_scrub() {
        // a light rim on the scrub spring, let go off centre: it must settle, not swing
        let t = V3Tuning { viscous: 0.0, resist: 0.0, ..Default::default() };
        let mut m = ModelV3::new();
        let _ = m.step(0.008, Some((tel(0.0, 0.0, 0.0), Duration::ZERO)), wheel(0.0), 0.0, &t);
        // rim degrees and degrees a second: let go 20 degrees of rim off where the tyre holds (about 2 degrees of road wheel at 9:1)
        let (mut pos, mut vel) = (20.0f32, 0.0f32);
        let mut crossings = 0;
        let mut last = pos.signum();
        for _ in 0..1000 {
            let w = Wheel { input: pos / 9.0 / 34.4, lock_rad: 0.6, beyond: 0.0 };
            let f = m.step(0.008, Some((tel(0.0, 0.0, 0.0), Duration::ZERO)), w, pos, &t);
            // a light direct-drive rim: 0.03 kg m², torque = constant x 4 Nm
            let acc = (f.constant * 4.0 / 0.03).to_degrees();
            vel += acc * 0.008;
            pos += vel * 0.008;
            if pos.signum() != last && pos.abs() > 0.5 {
                crossings += 1;
                last = pos.signum();
            }
        }
        assert!(crossings <= 2, "{crossings} swings; ends at {pos:.1} deg");
    }

    #[test]
    fn full_force_comes_at_the_set_front_acceleration() {
        let t = V3Tuning { full_lat: 4.0, ..Default::default() };
        let f = run(&mut ModelV3::new(), tel(25.0, 0.0, 0.32), wheel(-0.1), -45.0, 0.5, &t);
        assert!(f.constant > 0.95, "{f:?}");
    }

    #[test]
    fn past_the_grip_peak_the_rack_fades_to_its_minimum() {
        let t = V3Tuning::default();
        let mut sliding = tel(25.0, 0.0, 0.32);
        sliding.tyres.as_mut().unwrap().slip = t.slip_peak * 2.0;
        let grip = run(&mut ModelV3::new(), tel(25.0, 0.0, 0.32), wheel(-0.1), -45.0, 0.5, &t).constant;
        let slide = run(&mut ModelV3::new(), sliding, wheel(-0.1), -45.0, 0.5, &t).constant;
        assert!((slide / grip - t.fade_min).abs() < 0.02, "{grip} {slide}");
    }

    #[test]
    fn turning_the_rim_meets_small_damping_and_resistance() {
        let t = V3Tuning { scrub: 0.0, ..Default::default() };
        let mut m = ModelV3::new();
        let mut rim = 0.0;
        let mut f = Forces::default();
        for _ in 0..60 {
            rim += 100.0 * 0.008; // 100 degrees a second to the right
            f = m.step(0.008, Some((tel(20.0, 0.0, 0.0), Duration::ZERO)), wheel(0.0), rim, &t);
        }
        // 0.1 Nm damping (capped) + 0.2 Nm resistance against it, on a 4 Nm wheel
        assert!((f.constant + 0.3 / 4.0).abs() < 0.01, "{f:?} {:?}", m.parts);
    }

    #[test]
    fn standing_still_the_tyre_holds_the_steering_and_breaks_away() {
        let t = V3Tuning::default();
        let mut m = ModelV3::new();
        let _ = m.step(0.008, Some((tel(0.0, 0.0, 0.0), Duration::ZERO)), wheel(0.0), 0.0, &t);
        let small = m.step(0.008, Some((tel(0.0, 0.0, 0.0), Duration::ZERO)), wheel(0.05), 0.0, &t);
        // 0.05 of a 34 degree lock = 1.7 degrees, at his 0.5 Nm per degree: 0.86 Nm back to the left (of 4 Nm)
        assert!((small.constant + 0.215).abs() < 0.01, "{small:?}");
        let far = m.step(0.008, Some((tel(0.0, 0.0, 0.0), Duration::ZERO)), wheel(0.5), 0.0, &t);
        assert!((far.constant + t.scrub_break / 4.0).abs() < 0.01, "{far:?}");
    }

    #[test]
    fn the_outside_tyre_loading_up_adds_to_the_rack() {
        let t = V3Tuning::default();
        let mut te = tel(25.0, 0.0, 0.32);
        // left turn: the right front (outside) carries more
        te.tyres.as_mut().unwrap().front_loads = Some([3000.0, 5000.0]);
        let plain = run(&mut ModelV3::new(), tel(25.0, 0.0, 0.32), wheel(-0.1), -45.0, 2.0, &t).constant;
        let loaded = run(&mut ModelV3::new(), te, wheel(-0.1), -45.0, 2.0, &t).constant;
        // 2000 N left against right, half of it through the slow band: 1000 N over 1500 kg over 15 m/s² = 0.044
        assert!((loaded - plain - 0.0444).abs() < 0.005, "{plain} {loaded}");
    }

    #[test]
    fn no_reading_fades_out_but_keeps_the_soft_lock() {
        let t = V3Tuning::default();
        let mut m = ModelV3::new();
        let _ = run(&mut m, tel(25.0, 0.0, 0.32), wheel(-0.1), -45.0, 0.3, &t);
        let mut f = Forces::default();
        for _ in 0..200 {
            f = m.step(0.008, None, wheel(0.0), -45.0, &t);
        }
        assert!(f.constant.abs() < 0.01, "{f:?}");
        let w = m.step(0.008, None, Wheel { beyond: 0.06, ..wheel(1.0) }, -45.0, &t);
        assert!(w.constant < -0.9, "{w:?}");
    }
}
