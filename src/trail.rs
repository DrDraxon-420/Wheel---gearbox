//! Sim steering: the front tyres' sideways force times the two levers it has on the steering, the way sims do it.
//!
//! - **Caster** puts the tyre's patch behind the axis it steers around. That lever is the suspension's: it is the same in a
//!   slide, and it is what turns the wheel into the countersteer.
//! - **The tyre's own lever** (pneumatic trail) is there while the patch still grips along its front. It is longest straight
//!   ahead and gone where the tyre gives its most, so the wheel goes lighter just before the front lets go.
//!
//! Written from public descriptions: Kunos on Assetto Corsa ("simulating directly the forces from the tyres through the
//! suspension", nothing made up on top), Forza's wheel page (mechanical and pneumatic trail) and tyre textbooks. No code of
//! any of them. The sideways force and the loads are the game's, the angle where the tyre gives its most is read per car;
//! neither lever was found in the game, so the caster is a setting and the tyre's lever one usual length.

/// The tyre's own lever straight ahead under a quarter of the car's weight, metres (published tyre data: about 3 cm).
const TYRE_M: f32 = 0.030;
/// The wheel's radius that turns a caster angle into a lever, metres.
const RADIUS_M: f32 = 0.33;
/// The caster a new profile has, degrees.
pub const CASTER_DEG: f32 = 5.0;
/// With that caster, the lever at the angle where force times lever is at its most. Measured against it, the hardest pull
/// before the front lets go is as strong as without sim steering, and Cornering for full force means the same in both.
const USUAL_M: f32 = 0.0332;

/// What a front tyre is doing.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tyre {
    /// Its slip angle as a share of the one where it gives its most: 1 there, more in a slide.
    pub slip: f32,
    /// Its load over a quarter of the car's weight.
    pub load: f32,
    /// How far it is locked, 0..1.
    pub lock: f32,
}

/// Both levers together, 1 = the usual. `caster` in radians, `forward` the car's speed ahead, m/s (negative backwards).
pub fn lever(t: Tyre, caster: f32, forward: f32) -> f32 {
    // a longer patch under more load: the weight on the nose is felt once in the force and a little in the lever, as in a car
    let patch = t.load.clamp(0.25, 3.0).sqrt();
    let grips = (1.0 - t.slip.abs()).max(0.0) * (1.0 - t.lock.clamp(0.0, 1.0));
    // the tyre's lever trails the way it rolls: backwards it is in front of the axis
    let tyre = TYRE_M * patch * grips * forward.clamp(-1.0, 1.0);
    (RADIUS_M * caster.sin() + tyre) / USUAL_M
}

/// What the grip's firmer middle needs to stay calm, Nm: against the rim's turning (`dps`, degrees a second). The game's
/// readings are 30 ms old and more, which swings a light rim with nobody holding it. Only while the fronts grip: in a slide
/// the wheel runs free.
pub fn calm(dps: f32, slip: f32, speed: f32) -> f32 {
    (-0.003 * dps).clamp(-0.4, 0.4) * (1.0 - slip.abs()).max(0.0) * crate::ffb::smoothstep(5.0, 20.0, speed.abs())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(slip: f32) -> Tyre {
        Tyre { slip, load: 1.0, lock: 0.0 }
    }
    fn caster(deg: f32) -> f32 {
        deg.to_radians()
    }
    /// A tyre's force over its slip, 1 at its most and flat past it, as the game's own curve is.
    fn force(slip: f32) -> f32 {
        let s = slip.min(1.0);
        1.5 * s - 0.5 * s * s * s
    }
    /// The hardest pull up to the grip's end, and the slip it comes at.
    fn hardest(deg: f32) -> (f32, f32) {
        (0..=200).map(|i| i as f32 / 200.0).map(|s| (force(s) * lever(at(s), caster(deg), 20.0), s)).fold((0.0, 0.0), |a, b| if b.0 > a.0 { b } else { a })
    }

    #[test]
    fn the_hardest_corner_is_as_heavy_as_without_it() {
        let (most, _) = hardest(CASTER_DEG);
        assert!((most - 1.0).abs() < 0.01, "{most}");
    }

    #[test]
    fn the_wheel_gets_lighter_before_the_front_lets_go() {
        let (most, slip) = hardest(CASTER_DEG);
        let slide = lever(at(1.0), caster(CASTER_DEG), 20.0);
        assert!((0.5..0.9).contains(&slip) && slide < 0.92 * most, "{most} at {slip}, {slide} in the slide");
        // less caster, more of a warning: the tyre's own lever is more of what there is
        let share = |deg: f32| lever(at(1.0), caster(deg), 20.0) / hardest(deg).0;
        assert!(share(2.0) < 0.65 && share(8.0) > 0.93, "{} {}", share(2.0), share(8.0));
    }

    #[test]
    fn a_tyre_alone_pulls_hardest_at_a_few_degrees_and_not_at_all_in_a_slide() {
        let most = (0..=100).map(|i| i as f32 / 100.0).max_by(|a, b| (force(*a) * lever(at(*a), 0.0, 20.0)).total_cmp(&(force(*b) * lever(at(*b), 0.0, 20.0)))).unwrap();
        // the cars read so far have their most grip at 5.5 to 8.5 degrees
        assert!(most * 5.5 > 2.0 && most * 8.5 < 4.0, "{most}");
        assert_eq!(lever(at(1.0), 0.0, 20.0), 0.0);
        assert_eq!(lever(at(6.0), 0.0, 20.0), 0.0);
    }

    #[test]
    fn the_pull_stays_the_same_however_deep_the_slide() {
        let c = caster(CASTER_DEG);
        assert_eq!(lever(at(1.2), c, 15.0), lever(at(7.0), c, 15.0));
        assert_eq!(lever(at(3.0), c, 15.0), lever(Tyre { load: 1.4, ..at(3.0) }, c, 15.0), "the weight on it is in the force already");
        assert!(lever(at(3.0), caster(8.0), 15.0) > 1.5 * lever(at(3.0), c, 15.0));
    }

    #[test]
    fn a_locked_tyre_and_driving_backwards_have_no_tyre_lever_that_helps() {
        let c = caster(CASTER_DEG);
        assert_eq!(lever(Tyre { lock: 1.0, ..at(0.2) }, c, 20.0), lever(at(1.0), c, 20.0));
        assert!(lever(at(0.2), c, -5.0) < 0.3 * lever(at(0.2), c, 5.0));
    }

    #[test]
    fn in_a_slide_the_wheel_swings_round_freely() {
        assert_eq!(calm(600.0, 1.0, 20.0), 0.0);
        assert!(calm(100.0, 0.0, 25.0) < -0.25 && calm(-100.0, 0.0, 25.0) > 0.25 && calm(5000.0, 0.0, 25.0) >= -0.4);
        assert_eq!(calm(100.0, 0.0, 3.0), 0.0, "and when parking");
    }
}
