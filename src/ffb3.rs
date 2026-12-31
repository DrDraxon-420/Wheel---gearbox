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
//! - **Normal load**: front-right load minus front-left (N), in three bands, on the same scale as the rack. Ours had it
//!   until 0.48.0 (Body roll, Road feel, Quick detail): driven without, nothing was missing, and it is gone. Kerbs come
//!   from the suspension (`road_feel`).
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

/// The soft lock's wall at its firmest, Nm: the base's full force when it is weaker.
const WALL_NM: f32 = 4.0;
/// The game reading is too old to drive the wheel.
const STALE_AFTER: Duration = crate::ffb::STALE_AFTER;
/// Distance from the centre of mass to the front axle, metres.
const FRONT_AXLE_M: f32 = 1.3;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct V3Tuning {
    /// The wheelbase's rated torque: 1.0 of output (DirectInput 10000).
    pub wheelbase_nm: f32,
    /// The front's sideways acceleration that gives full force, m/s².
    pub full_lat: f32,
    /// The rack's strength (his SATAmpMult).
    pub rack: f32,
    /// Overall strength and this car's share, 0..1.
    pub strength: f32,
    /// Where the understeer fade ends (a multiple of the grip peak) and what is left there.
    pub fade_end: f32,
    pub fade_min: f32,
    /// The grip peak, radians of slip (the game's tyre data when found, else a stand-in).
    pub slip_peak: f32,
    /// How much of that fade counts, 0..1: below 1 while a car's first reading comes in.
    pub fade_share: f32,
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
    /// Collision knock strength, 0..1 of full force at most.
    pub collision: f32,
    /// Smoothing of the force that comes from the game's readings (the rack), seconds. The game
    /// gives a new tyre force every 25-40 ms; held, that is a staircase a direct-drive rim plays as cogging.
    pub smoothing: f32,
    /// The car's mass, kg (the game's).
    pub mass: f32,
    /// Go from one game reading to the next over the time between them, instead of jumping (`surface::Glide`).
    pub glide: bool,
    /// Weight transfer: how much heavier the rack gets with the nose loaded, and lighter with it lifted. 1 = 100%.
    pub nose: f32,
    /// Sim steering: the caster angle, radians; `None` steers the way ikt's model does (`fade_*` and `nose`).
    pub caster: Option<f32>,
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
            fade_share: 1.0,
            viscous: 0.005,
            viscous_max: 0.1,
            resist: 0.2,
            resist_from: 5.0,
            resist_full: 60.0,
            resist_deadband: 0.05,
            scrub: 1.0,
            scrub_stiff: 0.5,
            scrub_break: 1.0,
            scrub_relax: 0.25,
            scrub_full_speed: 0.1,
            scrub_zero_speed: 2.0,
            collision: 1.0,
            smoothing: 0.0,
            mass: 1500.0,
            glide: false,
            nose: 0.0,
            caster: None,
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
            collision: pct(s.v3_collision.min(200)),
            smoothing: s.v3_smooth_ms.min(100) as f32 / 1000.0,
            glide: s.v3_glide,
            nose: pct(s.v3_nose.min(200)),
            caster: s.sim_steering.then(|| (s.caster10.min(150) as f32 / 10.0).to_radians()),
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
    /// The rack after Fill in the force and Force smoothing: what counts.
    pub main: f32,
    pub viscous: f32,
    pub resist: f32,
    pub scrub: f32,
    pub collision: f32,
    pub total: f32,
    /// The front's sideways acceleration the rack used, m/s², and the understeer factor.
    pub front_lat: f32,
    pub understeer: f32,
    /// What the weight on the nose does to the rack: 1 as it is, above heavier, below lighter.
    pub nose: f32,
    /// The fronts' slip over their grip peak: 1 there, more in a slide (0 until the peak is read).
    pub slip: f32,
    /// Whether the rack came from the game's own tyre forces (true) or the stand-in.
    pub from_tyres: bool,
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
    // rim
    rim_last: Option<f32>,
    rim_dps: f32,
    // scrub: where the parked tyre's patch points, degrees of road-wheel angle
    patch: Option<f32>,
    // the rack, smoothed
    smooth: f32,
    // the time between the game's readings: seconds together, and how many
    gaps: (f32, u32),
    // collision
    knock: f32,
    knock_sign: f32,
    // weight transfer
    nose: crate::road_feel::Nose,
    // the rack, from one game reading to the next
    glide: crate::surface::Glide,
}

/// A repeatable random height in -1..1 for bump number `k` of a layer.
pub(crate) fn bump_height(k: i64, seed: u64) -> f32 {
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
pub(crate) fn ground_at(m: f32, layers: &[(f32, f32, u64)]) -> f32 {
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

impl ModelV3 {
    pub fn new() -> Self {
        Self::default()
    }

    /// The seconds between the game's readings since the last call, on average (`None` without any); starts again.
    pub fn take_interval(&mut self) -> Option<f32> {
        let (secs, n) = std::mem::take(&mut self.gaps);
        (n > 0).then(|| secs / n as f32)
    }

    pub fn step(&mut self, dt: f32, telemetry: Option<(Telemetry, Duration)>, wheel: Wheel, rim_deg: f32, t: &V3Tuning) -> Forces {
        let dt = dt.clamp(0.0005, 0.1);
        self.clock += dt;
        let full = t.wheelbase_nm.max(0.5);
        // the soft lock: the wheel's own end stop, even standing still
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
            self.patch = None;
            self.smooth = 0.0;
            self.glide = Default::default();
            self.nose = Default::default();
            self.parts = Parts { nose: 1.0, ..Parts::default() };
            return self.out;
        };

        let speed = tel.speed_fwd.abs();
        // a new game reading: the car's accelerations (the readings come 20 to 60 times a second)
        let values = [tel.speed_fwd, tel.speed_side, tel.yaw_rate, tel.speed_up];
        if self.last_values != Some(values) {
            if let Some(p) = self.last_values {
                let gap = (self.clock - self.last_reading_clock).clamp(0.008, 0.2);
                (self.gaps.0, self.gaps.1) = (self.gaps.0 + gap, self.gaps.1 + 1);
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
        let understeer = if u <= 1.0 { 1.0 } else { 1.0 - t.fade_share * (1.0 - t.fade_min) * smoothstep(1.0, t.fade_end.max(1.01), u) };
        let lock = tyres.map_or(0.0, |ty| ty.lock).clamp(0.0, 1.0);
        // ---- weight transfer: the nose down under braking makes the rack heavier, up on the gas lighter
        let read = tyres.and_then(|ty| ty.front_loads.map(|l| (l[0] + l[1]) / ty.total_load.max(1.0)));
        let nose = self.nose.step(dt, read, self.a_fwd, crate::road_feel::slide(tyres.map_or(0.0, |ty| ty.rear_slip)), t.nose);
        // ---- sim steering: the same tyre force, on its two levers, instead of that fade and that weight. A car's first
        // grip reading comes in slowly here too
        let (front_pull, understeer, nose) = match t.caster {
            None => (front_lat * understeer * (1.0 - lock) * nose, understeer, nose),
            Some(caster) => {
                let quarter = t.mass.max(100.0) * 9.81 / 4.0;
                let lever = |load: Option<f32>| {
                    let tyre = crate::trail::Tyre { slip: u, load: load.map_or(1.0, |l| l / quarter), lock };
                    1.0 + t.fade_share * (crate::trail::lever(tyre, caster, tel.speed_fwd) - 1.0)
                };
                let loads = tyres.and_then(|ty| ty.front_loads);
                let pull = match from_tyres {
                    Some(f) => (0..2).map(|i| f[i] * lever(loads.map(|l| l[i]))).sum::<f32>() / t.mass.max(100.0),
                    None => stand_in * lever(None),
                };
                (pull, if front_lat.abs() > 0.1 { pull / front_lat } else { 1.0 }, 1.0)
            }
        };
        let rack_frac = -front_pull * t.rack / t.full_lat.max(1.0);
        let rack = rack_frac.clamp(-1.0, 1.0) * full;

        // ---- rack friction: always against the rim's motion, released when the main force is what turns the wheel
        // ---- smoothing: the rack comes in steps, one per game reading; a direct-drive rim
        // plays the staircase as cogging. Rounded over the set time (about one reading); damping, friction, scrub and
        // the soft lock are worked out from the rim every step and stay instant.
        let rack_now = if t.glide {
            self.glide.step(dt, rack)
        } else {
            self.glide = Default::default();
            rack
        };
        self.smooth = if t.smoothing > 0.0 { self.smooth + (rack_now - self.smooth) * (dt / (dt + t.smoothing)) } else { rack_now };
        let main = self.smooth;
        let released = main.abs() > t.resist_deadband && main.signum() == dps.signum();
        let resist = if released { 0.0 } else { -t.resist * smoothstep(t.resist_from, t.resist_full, dps.abs()) * dps.signum() };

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
            // damping (ours): about critical for the spring, and only on the way back, when the spring pushes the rim.
            // Turning against it the weight is the spring's alone: until 0.71.0 the damping came on top there, as much
            // again, and was gone whenever the hand slowed ("like it let loose and was back again like a stair")
            let back = torque * dps > 0.0;
            let damp = if back { (-0.05 * t.scrub_stiff * dps).clamp(-t.scrub_break, t.scrub_break) } else { 0.0 };
            scrub = (torque + damp) * scrub_k;
        } else {
            self.patch = None;
        }

        // ---- collision knock
        let collision = self.knock * self.knock_sign * t.collision * full;
        // his collision duration: 0.1 s
        self.knock = (self.knock - dt / 0.1).max(0.0);

        // sim steering is firmer around the middle: what keeps the rim from swinging there, by itself
        let viscous = if t.caster.is_some() { viscous + t.fade_share * crate::trail::calm(dps, u, speed) } else { viscous };
        let total = main + viscous + resist + scrub + collision;
        let constant = ((total / full) * t.strength + wall).clamp(-1.0, 1.0);

        self.parts = Parts {
            rack,
            main,
            viscous,
            resist,
            scrub,
            collision,
            total,
            front_lat,
            understeer,
            nose,
            slip: u,
            from_tyres: from_tyres.is_some(),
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

    const GROUND: [(f32, f32, u64); 2] = [(2.5, 0.7, 0x51), (0.9, 0.3, 0x52)];

    #[test]
    fn ground_bumps_are_eased_and_uneven() {
        // no step between two points a centimetre apart, and not the same bump over and over
        let mut worst = 0.0f32;
        let mut seen = Vec::new();
        for i in 0..2000 {
            let m = i as f32 * 0.01;
            worst = worst.max((ground_at(m + 0.01, &GROUND) - ground_at(m, &GROUND)).abs());
            seen.push((ground_at(m, &GROUND) * 10.0).round() as i32);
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

    /// DrDraxon at 43 frames a second: "a little notchy at times". The force stood still for a reading and then jumped.
    #[test]
    fn the_force_was_notchy_because_it_jumped_at_every_game_reading() {
        let still = V3Tuning { viscous: 0.0, resist: 0.0, scrub: 0.0, ..Default::default() };
        let worst = |t: &V3Tuning| {
            let mut m = ModelV3::new();
            let (mut last, mut worst) = (0.0f32, 0.0f32);
            for i in 0..120 {
                // a corner building up over a second, a reading every three steps
                let mut te = tel(25.0, 0.0, 0.0);
                te.tyres.as_mut().unwrap().front_fy = Some([-30.0 * (i / 3 * 3) as f32; 2]);
                let now = m.step(0.008, Some((te, Duration::ZERO)), wheel(0.0), 0.0, t).constant;
                if i > 12 {
                    worst = worst.max(now - last);
                }
                last = now;
            }
            (worst, last)
        };
        let (jump, end) = worst(&still);
        let (line, end_line) = worst(&V3Tuning { glide: true, ..still });
        assert!(line < 0.5 * jump, "{line} against {jump}");
        assert!((end - end_line).abs() < 2.0 * jump, "and it keeps up: {end_line} of {end}");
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

    /// DrDraxon, parked, Parked weight 200%: "grainy and had jumps where it like let loose and was back again like a stair".
    /// The weight went from 0.5 to 1.0 Nm and back with the speed of his hand.
    #[test]
    fn the_parked_weight_does_not_let_go_when_the_hand_slows() {
        let t = V3Tuning { wheelbase_nm: 3.9, scrub: 2.0, scrub_stiff: 0.15, scrub_break: 0.25, viscous: 0.0, resist: 0.0, ..Default::default() };
        let lock = 71.0f32;
        let mut m = ModelV3::new();
        let mut rim = 0.0f32;
        let mut weight = Vec::new();
        for i in 0..500 {
            // turning on to the right, 60 degrees a second, 15, and a stop, again and again
            rim += [60.0, 15.0, 0.0][i / 25 % 3] * 0.008;
            let w = Wheel { input: rim / 450.0, lock_rad: lock.to_radians(), beyond: 0.0 };
            m.step(0.008, Some((tel(0.0, 0.0, 0.0), Duration::ZERO)), w, rim, &t);
            weight.push(m.parts.scrub);
        }
        // it builds up over the first 11 degrees and then stays, whatever the hand does
        assert!(weight.windows(2).all(|w| w[1] <= w[0] + 1e-4), "it never lets go on the way");
        assert!(weight[60..].iter().all(|w| (w + 0.5).abs() < 0.002), "{:?}", &weight[60..90]);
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
    fn the_wheel_does_not_change_when_a_cars_first_grip_reading_comes_in_mid_slide() {
        let peak = 6.5f32.to_radians();
        let mut sliding = tel(25.0, 0.0, 0.32);
        sliding.tyres.as_mut().unwrap().slip = peak * 3.0;
        // DrDraxon's 70% left in a slide; the reading comes after 4 s of sliding, or it is there from the start
        let drive = |known: bool| {
            let (mut m, mut ease) = (ModelV3::new(), crate::grip::EaseIn::default());
            let mut force = Vec::new();
            for k in 0..1500 {
                let mut t = V3Tuning { fade_min: 0.7, ..Default::default() };
                (t.slip_peak, t.fade_share) = ease.step(0.008, 1, (known || k >= 500).then_some(peak));
                force.push(m.step(0.008, Some((sliding, Duration::ZERO)), wheel(-0.1), -45.0, &t).constant);
            }
            force
        };
        let (first, later) = (drive(false), drive(true));
        let full = first[499];
        let jump = first.windows(2).skip(400).map(|w| (w[1] - w[0]).abs()).fold(0.0f32, f32::max);
        assert!(full > 0.1 && jump < 0.001 * full, "{full} {jump}");
        assert!((first[1499] / full - 0.7).abs() < 0.01, "in after a few seconds: {} of {full}", first[1499]);
        // the next session: the same as it ended up here, from the first slide on
        assert!((later[499] - first[1499]).abs() < 0.001 * full, "{} {}", later[499], first[1499]);
    }

    /// Fronts at `slip` times their grip peak, pushing `fy` newtons each, `load` newtons on each.
    fn cornering(slip: f32, fy: f32, load: f32) -> Telemetry {
        let mut te = tel(25.0, 0.0, 0.0);
        let ty = te.tyres.as_mut().unwrap();
        (ty.slip, ty.front_fy, ty.front_loads, ty.total_load) = (slip * V3Tuning::default().slip_peak, Some([-fy; 2]), Some([load; 2]), 4.0 * load);
        te
    }

    #[test]
    fn in_a_slide_the_gas_no_longer_halves_the_pull() {
        // DrDraxon asked what the light in the wheel in a drift was: Weight transfer took it to 50% on the gas, on top of his
        // 70% in a slide. The tyres' force has the lighter nose in it already
        let his = V3Tuning { fade_min: 0.7, nose: 1.0, viscous: 0.0, resist: 0.0, ..Default::default() };
        let sim = V3Tuning { caster: Some(crate::trail::CASTER_DEG.to_radians()), ..his };
        let share = |t: &V3Tuning| {
            let mut m = ModelV3::new();
            let steady = run(&mut m, cornering(0.0, 0.0, 3600.0), wheel(0.0), 0.0, 5.0, t).constant;
            assert!(steady.abs() < 0.001);
            // on the gas in a slide: the nose 20% lighter against the back, the tyres' force with it
            let mut te = cornering(4.0, 3000.0, 2900.0);
            let ty = te.tyres.as_mut().unwrap();
            (ty.rear_slip, ty.total_load) = (0.5, 14400.0);
            let f = run(&mut m, te, wheel(0.1), 45.0, 1.0, t).constant;
            f / (6000.0 / 1500.0 / 15.0)
        };
        let (was, now) = (share(&his), share(&sim));
        assert!(was < 0.4 && (0.8..0.95).contains(&now), "{was} {now}");
    }

    #[test]
    fn sim_steering_eases_off_before_the_front_lets_go_and_never_jumps() {
        let t = V3Tuning { caster: Some(crate::trail::CASTER_DEG.to_radians()), viscous: 0.0, resist: 0.0, nose: 1.0, ..Default::default() };
        let force = |slip: f32| {
            let s = slip.min(1.0);
            run(&mut ModelV3::new(), cornering(slip, 3700.0 * (1.5 * s - 0.5 * s * s * s), 3700.0), wheel(-0.1), -45.0, 0.2, &t).constant
        };
        let all: Vec<f32> = (0..=60).map(|i| force(i as f32 / 20.0)).collect();
        let (at, most) = all.iter().enumerate().fold((0, 0.0f32), |a, (i, f)| if *f > a.1 { (i, *f) } else { a });
        assert!((10..19).contains(&at) && all[20] < 0.92 * most, "hardest at {} of the peak: {all:?}", at as f32 / 20.0);
        assert!((all[60] - all[20]).abs() < 0.001, "steady however deep: {all:?}");
        assert!(all.windows(2).all(|w| (w[1] - w[0]).abs() < 0.15 * most), "{all:?}");
        // until a car's peak is read there is no angle to go by: the tyres' force as it is, and the levers come in slowly
        let unread = V3Tuning { slip_peak: f32::INFINITY, fade_share: 0.0, ..t };
        let f = run(&mut ModelV3::new(), cornering(1.0, 3000.0, 3700.0), wheel(-0.1), -45.0, 0.2, &unread).constant;
        assert!((f - 4.0 / 15.0).abs() < 0.001, "{f}");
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
    fn weight_transfer_scales_the_steering_force_and_has_no_push_of_its_own() {
        let t = V3Tuning { nose: 1.0, scrub: 0.0, viscous: 0.0, resist: 0.0, ..Default::default() };
        let at = |fy: f32, front: f32| {
            let mut m = ModelV3::new();
            let mut te = tel(20.0, 0.0, 0.0);
            te.tyres.as_mut().unwrap().front_fy = Some([fy, fy]);
            run(&mut m, te, wheel(-0.1), 0.0, 1.0, &t);
            te.tyres.as_mut().unwrap().front_loads = Some([front, front]);
            // braking: the speed falls with every game reading
            let mut f = Forces::default();
            for i in 0..30 {
                te.speed_fwd -= 0.2;
                f = run(&mut m, te, wheel(-0.1), 0.0, 0.032, &t);
                assert!(i < 5 || m.parts.nose != 1.0 || front == 4000.0);
            }
            f.constant
        };
        let (steady, braking) = (at(-3000.0, 4000.0), at(-3000.0, 4600.0));
        assert!((1.25..1.45).contains(&(braking / steady)), "{braking} against {steady}");
        assert_eq!(at(0.0, 4600.0), 0.0, "straight on there is nothing to make heavier");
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
        assert_eq!(m.parts.nose, 1.0, "the log had \"weight transfer from 0%\" after every stop: that was no car, not a light nose");
        let w = m.step(0.008, None, Wheel { beyond: 0.06, ..wheel(1.0) }, -45.0, &t);
        assert!(w.constant < -0.9, "{w:?}");
    }

    #[test]
    fn the_time_between_readings_in_the_log_was_a_fixed_35_ms() {
        let mut m = ModelV3::new();
        let t = V3Tuning::default();
        assert_eq!(m.take_interval(), None, "nothing read, nothing said");
        for i in 0..300 {
            // a new reading every 6 steps of 8 ms
            let te = tel(20.0 + (i / 6) as f32 * 0.01, 0.0, 0.0);
            m.step(0.008, Some((te, Duration::ZERO)), wheel(0.0), 0.0, &t);
        }
        let s = m.take_interval().unwrap();
        assert!((s - 0.048).abs() < 0.001, "{s}");
        assert_eq!(m.take_interval(), None);
    }
}
