//! The engine, felt lightly in the wheel: a slow, soft beat at idle and a finer one when you give gas at high revs. Plain
//! and tested; revs, idle and gears come from the game's own engine (`native::gearbox`).
//!
//! On purpose there is next to nothing while you cruise: a steady shake in the rim feels like a buzz, not like an engine
//! (0.24.2's rough ground did, and was thrown out). How strong it is in Nm is our own choice.

use crate::drift::Feel;
use crate::ffb::smoothstep;

/// At 100%, in Nm: at idle, and with full gas at the top of the revs.
const IDLE_NM: f32 = 0.08;
const PULL_NM: f32 = 0.22;
/// How quick the beat is at idle and at the top of the revs.
const HZ: (f32, f32) = (18.0, 48.0);
/// Changes ease in over about this long (seconds).
const EASE: f32 = 0.12;

/// What the engine does now.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Engine {
    /// Revs and idle revs as shares of the top revs.
    pub revs: f32,
    pub idle: f32,
    /// The gas, 0..1.
    pub gas: f32,
    /// Forward gears: a car with one is electric.
    pub gears: i32,
    /// All wheels off the ground: nothing reaches the rim.
    pub in_air: bool,
}

/// How strong the beat is, in Nm at 100%.
fn nm(e: &Engine) -> f32 {
    let turning = e.revs.is_finite() && e.idle.is_finite() && e.gas.is_finite() && e.idle > 0.0 && e.idle < 0.6 && e.revs > e.idle * 0.5;
    if !turning || e.gears < 2 || e.in_air {
        return 0.0;
    }
    let revs = e.revs.min(1.0);
    let idling = 1.0 - smoothstep(e.idle * 1.15, e.idle * 1.6 + 0.05, revs);
    let high = smoothstep(0.35, 1.0, revs);
    IDLE_NM * idling + PULL_NM * high * e.gas.clamp(0.0, 1.0)
}

#[derive(Debug, Default)]
pub struct EngineFeel {
    now: f32,
    hz: f32,
}

impl EngineFeel {
    /// `base` is the wheelbase's most, in Nm; `strength` 0..2. `None`: not driving, or nothing known about the engine.
    pub fn step(&mut self, dt: f32, engine: Option<Engine>, base: f32, strength: f32) -> Feel {
        let Some(e) = engine.filter(|_| strength > 0.0 && base > 0.0) else {
            *self = EngineFeel::default();
            return Feel::default();
        };
        self.now += (nm(&e) - self.now) * (dt / EASE).clamp(0.0, 1.0);
        if e.revs.is_finite() {
            self.hz = HZ.0 + (HZ.1 - HZ.0) * e.revs.clamp(0.0, 1.0);
        }
        Feel { push: 0.0, vibration: (self.now * strength / base).clamp(0.0, 0.3), hz: self.hz }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const CAR: Engine = Engine { revs: 0.13, idle: 0.13, gas: 0.0, gears: 6, in_air: false };

    fn settled(e: Engine, strength: f32) -> Feel {
        let mut f = EngineFeel::default();
        (0..200).map(|_| f.step(0.008, Some(e), 3.9, strength)).last().unwrap()
    }

    #[test]
    fn idle_and_full_gas_are_felt_and_cruising_is_not_a_buzz() {
        let idle = settled(CAR, 1.0).vibration * 3.9;
        let cruise = settled(Engine { revs: 0.45, gas: 0.25, ..CAR }, 1.0).vibration * 3.9;
        let pull = settled(Engine { revs: 0.95, gas: 1.0, ..CAR }, 1.0).vibration * 3.9;
        assert!((0.06..0.1).contains(&idle), "{idle}");
        assert!(cruise < 0.01, "{cruise}");
        assert!((0.18..0.25).contains(&pull), "{pull}");
        assert!(settled(Engine { revs: 0.95, ..CAR }, 1.0).vibration < 0.001, "off the gas it rests");
    }

    #[test]
    fn off_electric_in_the_air_or_not_known_there_is_nothing() {
        for e in [Engine { revs: 0.0, ..CAR }, Engine { gears: 1, ..CAR }, Engine { in_air: true, ..CAR }, Engine { idle: 0.0, ..CAR }, Engine { revs: f32::NAN, ..CAR }] {
            assert_eq!(settled(e, 1.0).vibration, 0.0, "{e:?}");
        }
        assert_eq!(settled(CAR, 0.0), Feel::default());
        assert_eq!(EngineFeel::default().step(0.008, None, 3.9, 1.0), Feel::default());
    }

    #[test]
    fn it_eases_in_and_stays_small_on_a_weak_wheel() {
        let mut f = EngineFeel::default();
        let pull = Engine { revs: 1.0, gas: 1.0, ..CAR };
        let first = f.step(0.008, Some(pull), 3.9, 1.0).vibration;
        assert!(first < 0.2 * settled(pull, 1.0).vibration);
        let mut weak = EngineFeel::default();
        assert!((0..200).map(|_| weak.step(0.008, Some(pull), 1.0, 2.0).vibration).fold(0.0, f32::max) <= 0.3);
    }
}
