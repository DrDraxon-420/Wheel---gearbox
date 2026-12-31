//! Which wheels the handbrake stops. The light on the gauge ("REARS LOCKED") and, after every pull, what each of the four
//! tyres did, for the log. It only looks: nothing here changes how the handbrake brakes.

/// One wheel now, from the game's own wheel object.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Wheel {
    /// How fast the road passes under it, along the way it points and across, and how fast its tread turns (m/s).
    pub road: f32,
    pub side: f32,
    pub roll: f32,
    pub on_ground: bool,
}

/// Under this much road along the wheel (m/s) its turning says nothing: standing still, or going sideways.
const TELLS: f32 = 1.5;
/// Locked: the tread turns at no more than a tenth of the road, or a crawl.
const SHARE: f32 = 0.1;
const CRAWL: f32 = 0.4;
/// Slowed, not locked: the tread was once under this share of the road.
const SLOWED: f32 = 0.7;
/// A wheel counts as locked in a pull from this long on, seconds.
const COUNTS: f32 = 0.08;
/// The light stays on this long after a wheel turned again, so that it does not flicker.
const LINGERS: f32 = 0.1;
/// Pulls that get a line: at least this long, and the car rolling at least this fast (m/s).
const PULL_LEAST: f32 = 0.1;
const ROLLING: f32 = 2.0;
/// The second line: a look every so often, and so many at most.
const EVERY: f32 = 0.1;
const LOOKS: usize = 20;
/// The game's own word on the handbrake comes ten times a second: this long after the lever was let go it may be an old one.
const OLD_WORD: f32 = 0.3;
const MPH: f32 = 2.236_94;

impl Wheel {
    /// Whether it stands still on the moving road; `None` when that cannot be told. `was`: it did a moment ago. A car gone
    /// sideways has hardly any road along its wheels, so there a locked one stays locked until it turns.
    fn locked(&self, was: bool) -> Option<bool> {
        let (road, roll) = (self.road.abs(), self.roll.abs());
        if !self.on_ground || !(road + roll + self.side).is_finite() {
            None
        } else if road >= TELLS {
            Some(roll <= (SHARE * road).max(CRAWL))
        } else if self.side.abs() >= TELLS {
            Some(was && roll <= CRAWL)
        } else {
            None
        }
    }
}

/// The light on the gauge.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Light {
    #[default]
    Off,
    Rears,
    /// The fronts stand still too.
    All,
}

impl Light {
    pub fn from_u32(v: u32) -> Light {
        [Light::Off, Light::Rears, Light::All][v.min(2) as usize]
    }
    pub fn word(self) -> Option<&'static str> {
        match self {
            Light::Off => None,
            Light::Rears => Some("REARS LOCKED"),
            Light::All => Some("ALL LOCKED"),
        }
    }
}

/// What the driver does.
#[derive(Clone, Copy, Debug, Default)]
pub struct Inputs {
    /// The handbrake lever (0..1), 0 without one; and the game's own word that the handbrake is on.
    pub lever: f32,
    pub on: bool,
    /// Gas and foot brake (0..1), where the mod knows them.
    pub pedals: Option<[f32; 2]>,
    pub clutch: bool,
}

/// One pull so far. Wheels: front left, front right, rear left, rear right.
#[derive(Clone, Debug, Default)]
struct Pull {
    t: f32,
    from: f32,
    lever: f32,
    pedals: Option<[f32; 2]>,
    clutch: f32,
    locked: [f32; 4],
    /// The tread's smallest share of the road's speed; none while it could not be told.
    least: [Option<f32>; 4],
    /// The fronts' fastest slide sideways, m/s.
    side: f32,
    looks: Vec<[f32; 5]>,
}

#[derive(Clone, Debug, Default)]
pub struct Watch {
    pull: Option<Pull>,
    was: [bool; 4],
    light: Light,
    /// How long ago the light was last earned, and the lever last pulled.
    unearned: f32,
    let_go: Option<f32>,
    pub pulls: u32,
}

impl Watch {
    /// Each reading of the wheels (`None`: not read, or not four of them); `speed` the car's over the road, m/s. The light,
    /// and at the end of a pull its lines for the log.
    pub fn step(&mut self, dt: f32, i: &Inputs, wheels: Option<&[Wheel; 4]>, speed: f32) -> (Light, Vec<String>) {
        let lever = i.lever > 0.02;
        self.let_go = if lever { Some(0.0) } else { self.let_go.map(|t| t + dt).filter(|t| *t < OLD_WORD) };
        let on = lever || (i.on && self.let_go.is_none());
        let Some(w) = wheels.filter(|_| on) else {
            (self.was, self.light) = ([false; 4], Light::Off);
            return (Light::Off, self.pull.take().map_or_else(Vec::new, |p| self.told(p, speed)));
        };
        let now: [Option<bool>; 4] = std::array::from_fn(|k| w[k].locked(self.was[k]));
        self.was = now.map(|l| l == Some(true));

        // a wheel in the air does not keep its pair from counting
        let pair = |a: usize| (now[a] != Some(false) && now[a + 1] != Some(false)) && (self.was[a] || self.was[a + 1]);
        let earned = match (pair(2), pair(0)) {
            (true, true) => Light::All,
            (true, false) => Light::Rears,
            _ => Light::Off,
        };
        if earned != Light::Off {
            (self.light, self.unearned) = (earned, 0.0);
        } else {
            self.unearned += dt;
            if self.unearned > LINGERS {
                self.light = Light::Off;
            }
        }

        let p = self.pull.get_or_insert_with(|| Pull { from: speed, ..Default::default() });
        if p.t >= p.looks.len() as f32 * EVERY && p.looks.len() < LOOKS {
            p.looks.push([speed, w[0].roll, w[1].roll, w[2].roll, w[3].roll]);
        }
        p.t += dt;
        p.lever = p.lever.max(i.lever);
        if let Some(now) = i.pedals {
            let most = p.pedals.get_or_insert([0.0; 2]);
            *most = [most[0].max(now[0]), most[1].max(now[1])];
        }
        p.clutch += if i.clutch { dt } else { 0.0 };
        for k in 0..4 {
            p.locked[k] += if self.was[k] { dt } else { 0.0 };
            if now[k].is_some() && w[k].road.abs() >= TELLS {
                let share = w[k].roll.abs() / w[k].road.abs();
                p.least[k] = Some(p.least[k].map_or(share, |l| l.min(share)));
            }
            if k < 2 && w[k].on_ground && w[k].side.is_finite() {
                p.side = p.side.max(w[k].side.abs());
            }
        }
        (self.light, Vec::new())
    }

    fn told(&mut self, p: Pull, speed: f32) -> Vec<String> {
        if p.t < PULL_LEAST || p.from < ROLLING {
            return Vec::new();
        }
        self.pulls += 1;
        let each = |f: &dyn Fn(usize) -> String| (0..4).map(f).collect::<Vec<_>>().join(", ");
        let n = self.pulls;
        let first = format!(
            "handbrake pull {n}: {:.1} s, {}, car {:.0} to {:.0} mph: {}. Front left, front right, rear left, rear right: slowest against the road {}; locked for {} s. Fronts sideways up to {:.0} mph; {}, clutch in for {:.1} s",
            p.t,
            if p.lever > 0.02 { format!("lever {:.0}% at most", p.lever * 100.0) } else { "by a button or a key".into() },
            p.from * MPH,
            speed * MPH,
            verdict(&p),
            each(&|k| p.least[k].map_or("not told".into(), |l| format!("{:.0}%", l * 100.0))),
            each(&|k| format!("{:.1}", p.locked[k])),
            p.side * MPH,
            p.pedals.map_or("pedals not known".into(), |[g, b]| format!("gas {:.0}% and foot brake {:.0}% at most", g * 100.0, b * 100.0)),
            p.clutch
        );
        let looks: Vec<String> = p.looks.iter().map(|l| format!("{:.0}: {:.0}/{:.0}/{:.0}/{:.0}", l[0] * MPH, l[1] * MPH, l[2] * MPH, l[3] * MPH, l[4] * MPH)).collect();
        vec![first, format!("handbrake pull {n}, every 0.1 s, car mph: tyres mph (front left/front right/rear left/rear right): {}", looks.join(", "))]
    }
}

/// Which wheels stood still, in words.
fn verdict(p: &Pull) -> String {
    let locked = |k: usize| p.locked[k] >= COUNTS;
    let (fronts, rears) = (locked(0) || locked(1), locked(2) || locked(3));
    let slowed = p.least[..2].iter().flatten().any(|l| *l < SLOWED);
    let seen = p.least[..2].iter().any(Option::is_some);
    let said = match (rears, fronts) {
        (true, true) => "THE FRONTS LOCKED TOO",
        (true, false) if slowed => "the rears locked, the fronts were SLOWED too",
        (true, false) if !seen => "the rears locked, the fronts could not be told",
        (true, false) => "ONLY THE REARS LOCKED",
        (false, true) => "the FRONTS locked, the rears did not",
        (false, false) => "no wheel locked",
    };
    let foot = p.pedals.is_some_and(|b| b[1] > 0.1) && (fronts || slowed);
    format!("{said}{}", if foot { " (the foot brake was on, that can be why)" } else { "" })
}

#[cfg(test)]
mod tests {
    use super::*;

    const DT: f32 = 0.008;

    fn rolls(road: f32, share: [f32; 4]) -> [Wheel; 4] {
        share.map(|s| Wheel { road, side: 0.0, roll: road * s, on_ground: true })
    }
    fn lever(lever: f32) -> Inputs {
        Inputs { lever, on: lever > 0.0, pedals: Some([0.0; 2]), clutch: true }
    }
    /// A pull of a second with these wheels, then the lever let go: the last light of the pull and the lines.
    fn pull(i: Inputs, w: [Wheel; 4]) -> (Light, Vec<String>) {
        let mut watch = Watch::default();
        let mut light = Light::Off;
        for _ in 0..125 {
            let (l, lines) = watch.step(DT, &i, Some(&w), 18.0);
            assert!(lines.is_empty(), "only at the end");
            light = l;
        }
        let (off, lines) = watch.step(DT, &Inputs { on: true, ..lever(0.0) }, Some(&w), 12.0);
        assert_eq!(off, Light::Off, "off with the lever");
        // the game still says "on" for a moment: that is no second pull
        for k in 0..60 {
            let (l, more) = watch.step(DT, &Inputs { on: k < 12, ..lever(0.0) }, Some(&w), 12.0);
            assert!(l == Light::Off && more.is_empty(), "{more:?}");
        }
        (light, lines)
    }

    #[test]
    fn it_was_hard_to_tell_whether_the_rears_lock() {
        let (light, lines) = pull(lever(1.0), rolls(18.0, [1.0, 0.98, 0.0, 0.02]));
        assert_eq!((light, light.word()), (Light::Rears, Some("REARS LOCKED")));
        assert_eq!(lines.len(), 2, "{lines:?}");
        assert!(lines[0].contains("pull 1: 1.0 s, lever 100% at most, car 40 to 27 mph: ONLY THE REARS LOCKED."), "{}", lines[0]);
        assert!(lines[0].contains("100%, 98%, 0%, 2%; locked for 0.0, 0.0, 1.0, 1.0 s"), "{}", lines[0]);
        assert!(lines[1].contains("40: 40/39/0/1, 40:") && lines[1].matches("40: ").count() == 10, "{}", lines[1]);
    }

    #[test]
    fn fronts_that_lock_or_slow_are_said_so() {
        let (light, lines) = pull(lever(1.0), rolls(18.0, [0.0; 4]));
        assert!(light == Light::All && lines[0].contains("THE FRONTS LOCKED TOO."), "{lines:?}");
        let (light, lines) = pull(lever(1.0), rolls(18.0, [0.5, 0.6, 0.0, 0.0]));
        assert!(light == Light::Rears && lines[0].contains("the fronts were SLOWED too."), "{lines:?}");
        let braked = Inputs { pedals: Some([0.0, 0.8]), ..lever(1.0) };
        assert!(pull(braked, rolls(18.0, [0.0; 4])).1[0].contains("the foot brake was on"));
        assert!(!pull(braked, rolls(18.0, [1.0, 1.0, 0.0, 0.0])).1[0].contains("the foot brake was on"));
    }

    #[test]
    fn a_light_pull_does_not_light_it() {
        let (light, lines) = pull(lever(0.3), rolls(18.0, [1.0, 1.0, 0.6, 0.6]));
        assert!(light == Light::Off && lines[0].contains("no wheel locked"), "{lines:?}");
        let one = pull(lever(0.5), rolls(18.0, [1.0, 1.0, 0.0, 0.6]));
        assert_eq!(one.0, Light::Off, "one rear alone is not the rears");
    }

    #[test]
    fn locked_rears_stay_locked_when_the_car_goes_sideways() {
        let mut watch = Watch::default();
        let mut go = |road: f32, side: f32, roll: f32| {
            let w = [1.0, 1.0, roll, roll].map(|r| Wheel { road, side, roll: r * road, on_ground: true });
            (0..40).map(|_| watch.step(DT, &lever(1.0), Some(&w), 15.0).0).last().unwrap()
        };
        assert_eq!(go(15.0, 0.0, 0.0), Light::Rears);
        assert_eq!(go(0.5, 15.0, 0.0), Light::Rears, "hardly any road along the wheels");
        assert_eq!(go(15.0, 2.0, 1.0), Light::Off, "they turn again");
        assert_eq!(go(0.5, 15.0, 0.0), Light::Off, "sideways, a wheel that turned does not count as locked");
    }

    #[test]
    fn a_parked_car_a_twitch_and_the_air_say_nothing() {
        let mut watch = Watch::default();
        for _ in 0..100 {
            assert_eq!(watch.step(DT, &lever(1.0), Some(&rolls(0.0, [0.0; 4])), 0.0).0, Light::Off);
        }
        assert!(watch.step(DT, &lever(0.0), None, 0.0).1.is_empty(), "parked");
        for _ in 0..5 {
            watch.step(DT, &lever(1.0), Some(&rolls(18.0, [1.0; 4])), 18.0);
        }
        assert!(watch.step(DT, &lever(0.0), None, 18.0).1.is_empty(), "a twitch");
        let mut w = rolls(18.0, [1.0, 1.0, 0.0, 0.0]);
        w[2].on_ground = false;
        assert_eq!(pull(lever(1.0), w).0, Light::Rears, "one rear in the air, the other locked");
        w[3].on_ground = false;
        assert_eq!(pull(lever(1.0), w).0, Light::Off);
        let odd = [Wheel { road: f32::NAN, side: 0.0, roll: 1.0, on_ground: true }; 4];
        assert_eq!(pull(lever(1.0), odd).0, Light::Off);
    }

    #[test]
    fn a_handbrake_on_a_button_counts_too() {
        let i = Inputs { lever: 0.0, on: true, pedals: None, clutch: false };
        let mut watch = Watch::default();
        for _ in 0..50 {
            watch.step(DT, &i, Some(&rolls(18.0, [1.0, 1.0, 0.0, 0.0])), 18.0);
        }
        let lines = watch.step(DT, &Inputs::default(), Some(&rolls(18.0, [1.0; 4])), 15.0).1;
        assert!(lines[0].contains("by a button or a key") && lines[0].contains("pedals not known"), "{lines:?}");
    }
}
