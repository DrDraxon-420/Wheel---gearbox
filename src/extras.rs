//! The plain, tested logic behind the car extras: which weather is rain, the blinkers, cheat codes on the rim, and
//! how a flat tyre or a bare rim feels. The game side is `native::carfx`.

/// The most weather types the game's count is believed at (the game has 168).
const MAX_WEATHER_TYPES: u32 = 512;

/// How many weather types the game says it has. `None` when that cannot be a count.
pub fn weather_count(raw: u32) -> Option<usize> {
    (1..=MAX_WEATHER_TYPES).contains(&raw).then_some(raw as usize)
}

pub const RAIN_LEVELS: &[&str] = &["Light", "Steady", "Heavy"];

/// The game's own names for its rainy weathers, by level: the one wanted, then the next best. Only names the game does
/// not swap for another one (it turns the plain RAIN into one of these), so what it reports back can be compared.
const RAIN_WEATHERS: [[&str; 2]; 3] =
    [["AM_Drizzle", "AM_Shower"], ["AM_Rain", "AM_Shower"], ["AM_HeavyRain", "AM_HeavyShowerA"]];

/// The weather for a rain level (0 light, 1 steady, 2 heavy) among the hashes the game has loaded: its name and hash.
/// `None` when the game has neither of the level's two.
pub fn rain_type(types: &[u32], level: u32) -> Option<(&'static str, u32)> {
    RAIN_WEATHERS[level.min(2) as usize].iter().map(|n| (*n, crate::cars::joaat(n))).find(|(_, h)| types.contains(h))
}

/// The arguments of the game's weather call: hash, now, stay, blend, seconds, lock, dry the ground. A blend goes over
/// `seconds`; 0 is at once. `stay` has to be said: with jaxe's weather fix (from larp-weather-fix) a blend that does
/// not ask to stay goes back to the weather before as soon as it is done.
pub fn weather_args(hash: u32, seconds: f32, stay: bool) -> [u64; 7] {
    let blend = seconds > 0.0;
    [u64::from(hash), u64::from(!blend), u64::from(stay), u64::from(blend), u64::from(seconds.to_bits()), 0, 0]
}

/// How long putting the rain back takes, in seconds. A weather that is kept is a script's: blended over. None kept means
/// the rain was let go a moment ago (jaxe does that to any kept weather after 15 to 120 seconds) and hardly anything
/// has changed yet: at once, so nothing shows.
pub fn rain_back_seconds(kept: u32) -> f32 {
    if kept == 0 { 0.0 } else { 3.0 }
}

/// Whether the game still holds `rain`: as the weather it was told to keep, the one it is blending to, or the next one.
pub fn rain_held(rain: u32, kept: u32, blending_to: u32, next: u32) -> bool {
    [kept, blending_to, next].contains(&rain)
}

/// The blinkers: a press turns a side on (and the other off), again off. Hazards are both.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Blinkers {
    pub left: bool,
    pub right: bool,
    /// The wheel has been turned far enough the blinker's way: straight again cancels it.
    turned: bool,
}

impl Blinkers {
    pub const OFF: Blinkers = Blinkers { left: false, right: false, turned: false };

    pub fn hazards(&self) -> bool {
        self.left && self.right
    }

    pub fn press_left(&mut self) {
        *self = Blinkers { left: !self.left || self.right, ..Self::default() };
    }

    pub fn press_right(&mut self) {
        *self = Blinkers { right: !self.right || self.left, ..Self::default() };
    }

    pub fn press_hazards(&mut self) {
        let on = !self.hazards();
        *self = Blinkers { left: on, right: on, turned: false };
    }

    /// The steering now (-1..1, right +). True when the turn is done and the blinker went off by itself.
    pub fn steer(&mut self, steer: f32) -> bool {
        if self.left == self.right {
            return false;
        }
        let way = if self.right { steer } else { -steer };
        if way > 0.22 {
            self.turned = true;
        } else if self.turned && way < 0.06 {
            *self = Self::default();
            return true;
        }
        false
    }
}

/// Controller buttons (XInput bits) of the cheat codes.
const L: u16 = 0x0004;
const R: u16 = 0x0008;
const U: u16 = 0x0001;
const D: u16 = 0x0002;
const LB: u16 = 0x0100;
const RB: u16 = 0x0200;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cheat {
    Drift,
    Rain,
    Nitrous,
}

/// The codes, on the rim's or a controller's buttons (ours, not the series' old ones).
pub const CODES: [(Cheat, &str, [u16; 8]); 3] = [
    (Cheat::Drift, "left, right, left, right, LB, RB, LB, RB", [L, R, L, R, LB, RB, LB, RB]),
    (Cheat::Rain, "up, down, up, down, LB, RB, LB, RB", [U, D, U, D, LB, RB, LB, RB]),
    (Cheat::Nitrous, "up, up, right, right, LB, LB, RB, RB", [U, U, R, R, LB, LB, RB, RB]),
];
/// The longest pause between two presses of a code.
const CODE_GAP_MS: u64 = 1500;

/// Watches the buttons for a cheat code.
#[derive(Debug, Default)]
pub struct Codes {
    prev: u16,
    last_ms: u64,
    typed: Vec<u16>,
}

impl Codes {
    pub fn update(&mut self, buttons: u16, now_ms: u64) -> Option<Cheat> {
        let fresh = buttons & !self.prev;
        self.prev = buttons;
        if fresh == 0 {
            return None;
        }
        if now_ms.saturating_sub(self.last_ms) > CODE_GAP_MS {
            self.typed.clear();
        }
        self.last_ms = now_ms;
        self.typed.push(fresh);
        if self.typed.len() > 8 {
            self.typed.remove(0);
        }
        let hit = CODES.iter().find(|(_, _, code)| self.typed == code[..]).map(|c| c.0);
        if hit.is_some() {
            self.typed.clear();
        }
        hit
    }
}

/// A tyre as the game has it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Tyre {
    #[default]
    Good,
    Flat,
    /// Burst completely: the rim is on the ground.
    Rim,
}

/// How a flat tyre or a bare rim feels at the wheel. Four tyres: front left, front right, rear left, rear right.
///
/// A front one drags its side: the wheel pulls that way, and each turn of the wheel thumps. A bare rim pulls harder,
/// knocks sharper and grinds, hard and even on road, slower and lumpier on rough ground. A rear one only thumps, faintly.
#[derive(Debug, Default)]
pub struct FlatFeel {
    /// Where each wheel is in its turn, 0..1.
    phase: [f32; 4],
    pull: f32,
    grind: f32,
    grind_phase: f32,
    seed: u32,
}

/// A tyre's way round, metres.
const AROUND_M: f32 = 2.1;

impl FlatFeel {
    /// The extra force now (-1..1 of full, right +). `speed` m/s, `rough` the ground's roughness 0..1, `amount` the setting
    /// (1 = 100%).
    pub fn step(&mut self, dt: f32, tyres: [Tyre; 4], speed: f32, rough: f32, amount: f32) -> f32 {
        let v = speed.abs();
        let dt = dt.clamp(0.0, 0.1);
        let moving = crate::ffb::smoothstep(0.5, 6.0, v);
        let mut pull = 0.0;
        let mut knock = 0.0;
        let mut rims = 0.0f32;
        for (i, t) in tyres.into_iter().enumerate() {
            self.phase[i] = (self.phase[i] + v * dt / AROUND_M).fract();
            if t == Tyre::Good {
                continue;
            }
            let side = if i % 2 == 0 { -1.0 } else { 1.0 };
            let (drag, thump) = if t == Tyre::Rim { (0.17, 0.10) } else { (0.11, 0.075) };
            let share = if i < 2 { 1.0 } else { 0.3 };
            if i < 2 {
                pull += side * drag;
            }
            // one bump a turn; the rim sends at most 125 changes a second, so quick turns blend into the pull
            let at = self.phase[i];
            let bump = if at < 0.25 { (at * 4.0 * std::f32::consts::PI).sin() } else { 0.0 };
            knock += side * thump * share * bump * (1.0 - crate::ffb::smoothstep(18.0, 34.0, v));
            if t == Tyre::Rim {
                rims = rims.max(share);
            }
        }
        // the pull eases in over about a third of a second (a burst, not a snatch)
        self.pull += (pull - self.pull) * (dt / 0.3).min(1.0);
        let rough = rough.clamp(0.0, 1.0);
        self.grind_phase += dt * (34.0 - 20.0 * rough);
        if self.grind_phase >= 1.0 {
            self.grind_phase = self.grind_phase.fract();
            self.seed = self.seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            let uneven = (self.seed >> 16) as f32 / 65535.0;
            self.grind = -self.grind.signum() * (0.6 + 0.4 * uneven) * (0.05 + 0.05 * rough);
        }
        ((self.pull + knock) * moving + self.grind * rims * moving) * amount
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 0.29.0 believed at most 128 weather types; the game has 168, so rain was always "not available".
    #[test]
    fn rain_was_not_available_because_the_game_has_168_weathers() {
        assert_eq!(weather_count(168), Some(168));
        assert_eq!(weather_count(0), None, "not loaded yet");
        assert_eq!(weather_count(0xC000_0000), None, "not a count");
    }

    #[test]
    fn rain_is_picked_by_the_games_own_names() {
        let h = crate::cars::joaat;
        assert_eq!(h("RAIN"), 0x54A6_9840, "hashed as the game hashes them");
        assert_eq!(h("AM_HAIL"), 0x796A_D3D7);
        let t = [h("AM_Clear"), h("RAIN"), h("AM_Drizzle"), h("AM_Rain"), h("AM_HeavyRain"), h("AM_Shower")];
        assert_eq!(rain_type(&t, 0), Some(("AM_Drizzle", h("AM_Drizzle"))));
        assert_eq!(rain_type(&t, 1), Some(("AM_Rain", h("AM_Rain"))));
        assert_eq!(rain_type(&t, 2), Some(("AM_HeavyRain", h("AM_HeavyRain"))));
        assert_eq!(rain_type(&t[5..], 1), Some(("AM_Shower", h("AM_Shower"))), "the next best");
        assert_eq!(rain_type(&t[..2], 1), None, "never the plain RAIN: the game reports another name for it");
        assert_eq!(rain_type(&[], 1), None);
    }

    /// 0.30.0 blended to rain without asking for it to stay: on jaxe it went back each time, every 8 seconds.
    #[test]
    fn rain_asks_to_stay_after_its_blend() {
        assert_eq!(weather_args(9, 6.0, true), [9, 0, 1, 1, u64::from(6.0f32.to_bits()), 0, 0]);
        assert_eq!(weather_args(9, 0.0, true), [9, 1, 1, 0, 0, 0, 0], "at once");
        assert_eq!(weather_args(9, 6.0, false)[2], 0, "the way back does not stay");
    }

    #[test]
    fn rain_jaxe_let_go_of_comes_back_at_once() {
        assert_eq!(rain_back_seconds(0), 0.0);
        assert_eq!(rain_back_seconds(7), 3.0, "over a script's weather: blended");
    }

    #[test]
    fn rain_the_game_still_holds_is_not_set_again() {
        assert!(rain_held(5, 5, 0, 1), "kept");
        assert!(rain_held(5, 0, 5, 1), "blending in");
        assert!(rain_held(5, 0, 0, 5), "the next weather");
        assert!(!rain_held(5, 7, 0, 7), "a script set another");
    }

    #[test]
    fn blinkers_toggle_swap_and_cancel_after_the_turn() {
        let mut b = Blinkers::default();
        b.press_left();
        assert!(b.left && !b.right);
        b.press_right();
        assert!(b.right && !b.left, "the other side takes over");
        assert!(!b.steer(-0.5), "turned the other way: stays");
        assert!(!b.steer(0.02));
        assert!(!b.steer(0.4));
        assert!(b.steer(0.03), "straight again");
        assert_eq!(b, Blinkers::default());
        b.press_hazards();
        assert!(b.hazards());
        assert!(!b.steer(0.5) && !b.steer(0.0), "hazards never cancel");
        b.press_left();
        assert!(b.left && !b.right, "from hazards to a side");
        b.press_left();
        assert_eq!(b, Blinkers::default());
    }

    #[test]
    fn a_code_counts_only_in_order_and_in_time() {
        let mut c = Codes::default();
        let mut enter = |code: &[u16], gap: u64, t: &mut u64| {
            let mut hit = None;
            for &b in code {
                *t += gap;
                hit = hit.or(c.update(b, *t));
                c.update(0, *t + 20);
            }
            hit
        };
        let mut t = 10_000;
        for (cheat, _, code) in CODES {
            assert_eq!(enter(&code, 300, &mut t), Some(cheat));
        }
        assert_eq!(enter(&CODES[0].2, 1600, &mut t), None, "too slow");
        t += 5000;
        assert_eq!(enter(&[L, R, L, R, LB, RB, RB, LB], 200, &mut t), None);
    }

    fn feel(t: [Tyre; 4], v: f32) -> (f32, f32) {
        let mut f = FlatFeel::default();
        let (mut sum, mut peak) = (0.0, 0.0f32);
        for i in 0..1000 {
            let x = f.step(0.008, t, v, 0.0, 1.0);
            if i >= 250 {
                sum += x;
                peak = peak.max(x.abs());
            }
        }
        (sum / 750.0, peak)
    }

    #[test]
    fn a_flat_pulls_to_its_side_and_a_rim_more() {
        use Tyre::*;
        assert_eq!(feel([Good; 4], 20.0), (0.0, 0.0));
        let (right, peak) = feel([Good, Flat, Good, Good], 12.0);
        assert!(right > 0.08 && peak < 0.25, "{right} {peak}");
        let (left, _) = feel([Flat, Good, Good, Good], 12.0);
        assert!((left + right).abs() < 0.01);
        assert!(feel([Good, Rim, Good, Good], 12.0).0 > right);
        let (rear, p) = feel([Good, Good, Good, Flat], 12.0);
        assert!(rear.abs() < 0.02 && p > 0.01 && p < 0.06, "a rear one is faint: {rear} {p}");
        assert!(feel([Rim, Rim, Rim, Rim], 0.0).1 < 1e-3, "nothing when standing");
        assert!(feel([Good, Rim, Good, Good], 60.0).1 < 0.35, "never takes over the wheel");
    }
}
