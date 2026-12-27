//! Two jolts through the wheel: the front wheels landing, and the nitrous firing. Plain and tested; when they play comes
//! from the game, how hard is worked out here. That the two are worth having was seen in wheel-bridge.

use crate::drift::Feel;

/// Each push: long enough for a wheel that takes 40 to 60 forces a second.
const PUSH: f32 = 0.05;

/// Pushes to and fro, each smaller than the last, that leave the rim where it was.
fn shake(t: f32, pushes: &[f32]) -> Option<f32> {
    pushes.get((t / PUSH) as usize).copied()
}

/// In the air at least this long, and falling at least this fast (m/s): less is a crest or a kerb. 1.5 m/s is a fall of
/// about 12 cm, 7 m/s one of 2.5 m.
const AIR: f32 = 0.12;
const FALL: (f32, f32) = (1.5, 7.0);
/// Both fronts down within this long of each other.
const TOGETHER: f32 = 0.3;

/// A thump when both front wheels come down after a jump, harder the faster the car fell.
#[derive(Debug, Default)]
pub struct Landing {
    air: f32,
    fall: f32,
    /// One wheel down, the other not yet: how long.
    one: Option<f32>,
    playing: Option<(f32, f32)>,
    pub count: u32,
    /// The last one's fall (m/s) and time in the air (s), for the log.
    pub last: (f32, f32),
}

impl Landing {
    /// The thump is playing now.
    pub fn active(&self) -> bool {
        self.playing.is_some()
    }

    /// Coming down, from the first wheel on the ground to the end of the thump: other knocks leave this hit to it.
    pub fn settling(&self) -> bool {
        self.active() || self.one.is_some()
    }

    /// `ground` the share of the front wheels on the ground (0, 0.5 or 1; None when not in a car), `up` the car's speed
    /// upward (m/s). `strength` 0..2.
    pub fn step(&mut self, dt: f32, ground: Option<f32>, up: f32, strength: f32) -> Feel {
        let Some(ground) = ground.filter(|_| strength > 0.0 && up.is_finite()) else {
            *self = Landing { count: self.count, last: self.last, ..Default::default() };
            return Feel::default();
        };
        if ground < 0.25 {
            self.air += dt;
            // near the end of the fall: a jump's way up does not count, nor a fall long over
            self.fall = (self.fall - 10.0 * dt).max(-up);
            self.one = None;
        } else if self.air > 0.0 {
            let one = self.one.map_or(0.0, |o| o + dt);
            self.one = Some(one);
            if ground > 0.75 || one > TOGETHER {
                if ground > 0.75 && self.air >= AIR && self.fall > FALL.0 {
                    let size = 0.2 + 0.5 * ((self.fall - FALL.0) / (FALL.1 - FALL.0)).min(1.0);
                    self.playing = Some((0.0, size));
                    self.count += 1;
                    self.last = (self.fall, self.air);
                }
                (self.air, self.fall, self.one) = (0.0, 0.0, None);
            }
        }
        play(&mut self.playing, dt, &[1.0, -1.0, 0.4, -0.4], strength)
    }
}

/// A shudder as the nitrous fires.
#[derive(Debug, Default)]
pub struct Nitrous {
    was: bool,
    off_for: f32,
    playing: Option<(f32, f32)>,
    pub count: u32,
}

impl Nitrous {
    /// `on` whether it fires now (None when not in a car). `strength` 0..2.
    pub fn step(&mut self, dt: f32, on: Option<bool>, strength: f32) -> Feel {
        let Some(on) = on.filter(|_| strength > 0.0) else {
            *self = Nitrous { count: self.count, was: true, ..Default::default() };
            return Feel::default();
        };
        self.off_for = if self.was { 0.0 } else { self.off_for + dt };
        // a flicker in the game's answer is not another shot
        if on && !self.was && self.off_for >= 0.25 {
            self.playing = Some((0.0, 0.3));
            self.count += 1;
        }
        self.was = on;
        play(&mut self.playing, dt, &[1.0, -1.0, 0.7, -0.7, 0.4, -0.4], strength)
    }
}

fn play(playing: &mut Option<(f32, f32)>, dt: f32, pushes: &[f32], strength: f32) -> Feel {
    let Some((t, size)) = *playing else { return Feel::default() };
    let push = shake(t, pushes);
    *playing = push.map(|_| (t + dt, size));
    Feel { push: push.unwrap_or(0.0) * size * strength, ..Default::default() }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DT: f32 = 0.008;

    /// A jump: so long in the air, then down at that speed, the second front wheel `apart` seconds after the first.
    fn jump(f: &mut Landing, air: f32, fall: f32, apart: f32) -> Vec<f32> {
        let mut out = vec![f.step(DT, Some(1.0), 0.0, 1.0).push];
        let n = (air / DT) as usize;
        for i in 0..n {
            let up = fall - 2.0 * fall * i as f32 / n as f32;
            out.push(f.step(DT, Some(0.0), up, 1.0).push);
        }
        for _ in 0..(apart / DT) as usize {
            out.push(f.step(DT, Some(0.5), 0.0, 1.0).push);
        }
        for _ in 0..60 {
            out.push(f.step(DT, Some(1.0), 0.0, 1.0).push);
        }
        out
    }
    fn most(v: &[f32]) -> f32 {
        v.iter().fold(0.0f32, |m, p| m.max(p.abs()))
    }

    #[test]
    fn both_fronts_landing_thump_and_harder_from_higher() {
        let mut f = Landing::default();
        let (low, high) = (jump(&mut f, 0.4, 2.0, 0.0), jump(&mut f, 1.2, 6.0, 0.05));
        assert_eq!(f.count, 2);
        assert!(most(&low) > 0.15 && most(&high) > 1.8 * most(&low) && most(&high) <= 0.7, "{} {}", most(&low), most(&high));
        assert_eq!(*high.last().unwrap(), 0.0, "and over");
        assert!(high.iter().sum::<f32>().abs() < 1.0, "to and fro, the rim ends where it was");
    }

    #[test]
    fn a_kerb_a_crest_and_one_wheel_down_do_not_thump() {
        let mut f = Landing::default();
        jump(&mut f, 0.05, 3.0, 0.0);
        jump(&mut f, 0.3, 1.0, 0.0);
        jump(&mut f, 0.8, 4.0, 0.6);
        assert_eq!(f.count, 0);
    }

    #[test]
    fn getting_in_mid_air_or_switched_off_is_no_landing() {
        let mut f = Landing::default();
        for (ground, s) in [(Some(0.0), 0.0), (None, 1.0), (Some(1.0), 1.0)] {
            for _ in 0..50 {
                assert_eq!(f.step(DT, ground, -5.0, s).push, 0.0);
            }
        }
        assert_eq!(f.count, 0);
    }

    #[test]
    fn nitrous_kicks_once_as_it_fires() {
        let mut f = Nitrous::default();
        let mut run = |on: Option<bool>, secs: f32| (0..(secs / DT) as usize).map(|_| f.step(DT, on, 1.0).push).collect::<Vec<_>>();
        assert_eq!(most(&run(Some(true), 0.5)), 0.0, "firing already when he gets in");
        run(Some(false), 0.5);
        let shot = run(Some(true), 3.0);
        assert!(most(&shot) > 0.25 && shot[60..].iter().all(|p| *p == 0.0));
        run(Some(false), 0.1);
        assert_eq!(most(&run(Some(true), 0.5)), 0.0, "a flicker");
        run(Some(false), 1.0);
        run(Some(true), 0.5);
        assert_eq!(f.count, 2);
    }
}
