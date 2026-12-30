//! Tyre heat, the plain part: what kind of tyre is on, how hot it gets, how much grip that costs, and when it bursts.
//! The game side is `native::tyre_heat`.
//!
//! Two numbers a tyre. `heat` is the rubber: 0 cold, 1 as hot as it should ever get; it sets the grip and the colour on the
//! gauge. `pressure` is the air inside: it builds while the tyre slides, goes back down while it does not, and at 1 the tyre
//! bursts. How long that takes is the player's own number, in seconds of drifting (Tyre life). The game has no such thing
//! to read.

/// What a tyre is made for. How much of the Tyre life it lasts: [`Kind::stands`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Kind {
    /// Nothing fitted that is in [`PARTS`]: it lasts the whole Tyre life, so that number is true whatever the game says.
    #[default]
    Unknown,
    Drift,
    Road,
    Sport,
    Track,
    Lowrider,
    Muscle,
    Rally,
    OffRoad,
    Drag,
    Vintage,
}

impl Kind {
    pub fn name(self) -> &'static str {
        match self {
            Kind::Unknown => "not known (as drift)",
            Kind::Drift => "drift",
            Kind::Road => "road",
            Kind::Sport => "sport",
            Kind::Track => "track",
            Kind::Lowrider => "lowrider",
            Kind::Muscle => "muscle",
            Kind::Rally => "rally",
            Kind::OffRoad => "off-road",
            Kind::Drag => "drag",
            Kind::Vintage => "vintage",
        }
    }

    /// The share of the Tyre life it lasts.
    pub fn stands(self) -> f32 {
        match self {
            Kind::Drift | Kind::Unknown => 1.0,
            Kind::Road => 0.7,
            Kind::Sport => 0.67,
            Kind::Track | Kind::Lowrider => 0.65,
            Kind::Muscle | Kind::Rally => 0.6,
            Kind::OffRoad | Kind::Drag => 0.55,
            Kind::Vintage => 0.5,
        }
    }
}

/// The game's tyre parts by kind (the parts' names from Kerosene's list of the game's catalogue, MIT). Bike tyres, and parts
/// whose name does not say what they are, are left out.
const PARTS: &[(Kind, &[u32])] = &[
    (Kind::Drift, &[0x2430_ECC0, 0xE687_A456, 0xCE92_4FF9, 0x0E31_CFBD, 0xD368_8FD7, 0x4046_E992, 0x2DE5_C4D0, 0x1C88_2215, 0x1B52_1FA9, 0xC2E2_726B]),
    (Kind::Road, &[0x5581_CD21, 0x3597_EFBE, 0x6DD7_29CB, 0xC26B_0935, 0x458D_74A3, 0x2352_4B33, 0x5654_4852, 0xE00A_A295, 0xAD82_3D7D, 0x56DA_48E9]),
    (Kind::Sport, &[0x080A_35DE, 0x7CCA_CBE0, 0xADBE_67E4, 0x3B76_2D3D, 0xFDE7_8A96]),
    (Kind::Track, &[0xD0E5_E2F3, 0x078A_F893, 0x6BED_A26F, 0xE2F5_6AAD, 0x9318_4C07, 0xA240_EA58, 0xC50B_83F2, 0x8F16_1808]),
    (Kind::Lowrider, &[0xC22F_D790, 0x5171_AB9D, 0xF471_3C16, 0x48FE_5F59, 0x99EF_A6CC]),
    (Kind::Muscle, &[0x84DA_5916, 0xA6F6_60B7, 0x2EF6_707A, 0x0538_1CFE]),
    (Kind::Rally, &[0x0E7F_F8FD, 0x2E1F_CC3C, 0x7EDD_9473, 0x8D7C_31B0]),
    (
        Kind::OffRoad,
        &[
            0x1055_4532, 0x6627_CEB2, 0xFF6B_062A, 0x8660_6725, 0xDA40_67D6, 0x5A7A_A4DE, 0x25EE_3D85, 0x5731_6CF9, 0x4F47_C835, 0x30A6_5122, 0x74DD_7073, 0x17D8_DB0E,
            0x8730_918D, 0x16D2_6476, 0x05C0_040F, 0xBEA8_21D1, 0x4713_5596, 0x40A6_90B3, 0x7314_2716, 0x8545_B58F, 0x5F2D_D5A2, 0x102C_3B11, 0x93D1_AA05, 0xAC74_7C1B,
            0x9388_9580, 0x34E2_3D4F, 0x179A_CBB3, 0x7493_6291, 0xB214_4570, 0xC81D_4E5B, 0xD651_EAC4, 0xD79B_0F83, 0x14D0_6071, 0xA701_04D4, 0x33AB_00CF, 0x9CD6_3C42,
            0x6ABD_5811, 0x786B_0099, 0x421E_1400, 0xC2A8_9517, 0x18C4_F848,
        ],
    ),
    (Kind::Drag, &[0x81A9_52F5, 0x1A7D_7B8C, 0x42BA_6BDF, 0x38CA_57FF, 0x1C86_9F78, 0x262D_B2C6, 0x168C_3D09, 0xE03C_D06B, 0x273D_D8E8]),
    (Kind::Vintage, &[0x6DFE_7ECC, 0x8910_B0C4, 0xE03B_3294]),
];

/// The part that makes tyres bulletproof, in the slot for tyre armour.
pub const BULLETPROOF_PART: u32 = 0x814A_5969;

fn kind_of(part: u32) -> Option<Kind> {
    PARTS.iter().find(|(_, list)| list.contains(&part)).map(|(k, _)| *k)
}

/// The car's places for tyre parts, as the game names them (hashes of these names), in the order of [`Fitted`]'s parts.
pub const SLOTS: [(&str, u32); 6] = [
    ("tyre_presets", 0x90C4_FF07),
    ("tyre_presets_rear", 0x113E_14BB),
    ("tyres_tread", 0x892F_1B11),
    ("tyre_armour", 0xC496_B855),
    ("tyres_wall", 0x1793_7B6A),
    ("tyres_performance", 0x4066_5BB5),
];

/// The tyre parts on a car that none of its [`SLOTS`] shows. A trainer can add a part with the game's own command for it,
/// which leaves it beside the slot: the car has it on, and the slot still says none, or the old one (found by Kerosene, MIT).
pub fn beside(all: &[u32], slots: &Fitted) -> Vec<u32> {
    all.iter().copied().filter(|p| !slots.0.contains(p) && (kind_of(*p).is_some() || *p == BULLETPROOF_PART)).collect()
}

/// The parts in the car's [`SLOTS`] (0: none).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Fitted(pub [u32; 6]);

impl Fitted {
    /// Front and rear; `beside` as [`beside`] finds it. Drift tyres anywhere on the car are drift tyres, and so is the game's
    /// reduced grip. Then the set bought in the shop says it, then the tread, then what is beside them.
    pub fn kinds(&self, beside: &[u32], reduced_grip: bool) -> [Kind; 2] {
        let mut others = beside.iter().filter_map(|p| kind_of(*p));
        if reduced_grip || others.clone().any(|k| k == Kind::Drift) {
            return [Kind::Drift; 2];
        }
        let [set, rear, tread, ..] = self.0;
        let front = kind_of(set).or_else(|| kind_of(tread)).or_else(|| others.next()).unwrap_or_default();
        [front, kind_of(rear).unwrap_or(front)]
    }

    pub fn bulletproof(&self, beside: &[u32]) -> bool {
        self.0[3] == BULLETPROOF_PART || beside.contains(&BULLETPROOF_PART)
    }
}

/// What a tyre does on the road.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Rub {
    /// How fast the rubber slides over the ground, and how fast the car goes (m/s).
    pub slide: f32,
    pub speed: f32,
    pub on_ground: bool,
    /// Grass, sand, dirt: it gives way, and heats a tyre little.
    pub loose: bool,
}

impl Rub {
    /// How much of a drift this is for the tyre, 0 to 1. A real slide is 1 whatever its angle and speed, so that a second of
    /// drifting is a second.
    pub fn work(&self) -> f32 {
        if !(self.on_ground && self.slide.is_finite() && self.speed.is_finite()) {
            return 0.0;
        }
        // a tyre always creeps a little, more at speed: that is rolling, not sliding
        let slide = (self.slide.abs() - 1.0 - 0.04 * self.speed.abs()).max(0.0);
        (slide / FULL_SLIDE).min(1.0) * if self.loose { 0.25 } else { 1.0 }
    }
}

/// Sliding this fast (m/s), on top of the creep of a rolling tyre, counts in full.
const FULL_SLIDE: f32 = 3.0;
/// A second without sliding undoes this much of a second of drifting.
pub const RESTS: f32 = 1.0 / 3.0;
/// As hot as a drift that never ends would get it, and the share of the tyre's life it takes to get about two thirds there
/// (and to cool down as far): 1.3 when it bursts.
const HOTTEST: f32 = 1.5;
const HEATS_IN: f32 = 0.5;
/// Grip starts to go here, and is lowest there; at most this much is lost.
const GRIP_GOES: (f32, f32) = (0.5, 1.5);
pub const MOST_LOST: f32 = 0.2;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Tyre {
    pub heat: f32,
    pub pressure: f32,
}

impl Tyre {
    /// `dt` seconds on. `life`: how many seconds of drifting a drift tyre lasts. Whether it bursts now.
    pub fn step(&mut self, rub: Rub, kind: Kind, life: f32, dt: f32) -> bool {
        if !(rub.slide.is_finite() && rub.speed.is_finite() && dt > 0.0) {
            return false;
        }
        let (work, life) = (rub.work(), (life * kind.stands()).max(1.0));
        self.heat += (HOTTEST * work - self.heat) * (1.0 - (-dt / (HEATS_IN * life)).exp());
        self.pressure = (self.pressure + (work - RESTS * (1.0 - work)) * dt / life).max(0.0);
        if self.pressure < 1.0 {
            return false;
        }
        self.pressure = 1.0;
        true
    }

    /// The share of its grip it still has.
    pub fn grip(&self) -> f32 {
        let t = ((self.heat - GRIP_GOES.0) / (GRIP_GOES.1 - GRIP_GOES.0)).clamp(0.0, 1.0);
        1.0 - MOST_LOST * t * t * (3.0 - 2.0 * t)
    }
}

/// The game's numbers for the wheels: front left, front right, rear left, rear right.
pub const NUMBERS: [u32; 4] = [0, 1, 4, 5];
pub const NAMES: [&str; 4] = ["front left", "front right", "rear left", "rear right"];

/// What a tyre does when it bursts (the menu's choice), as the game's command takes it: down to the rim or not.
pub const BURSTS: &[&str] = &["to the rim", "goes flat"];

#[cfg(test)]
mod tests {
    use super::*;

    const DT: f32 = 1.0 / 60.0;

    /// Seconds until it bursts doing the same thing all the time, up to an hour.
    fn bursts_after(rub: Rub, kind: Kind, life: f32) -> Option<f32> {
        let mut t = Tyre::default();
        (1..60 * 3600).find(|_| t.step(rub, kind, life, DT)).map(|n| n as f32 * DT)
    }
    const BURNOUT: Rub = Rub { slide: 20.0, speed: 0.0, on_ground: true, loose: false };
    /// The rears of a car at 35 mph and 44 degrees: his run of 2026-12-27.
    const DRIFT: Rub = Rub { slide: 10.8, speed: 15.6, on_ground: true, loose: false };
    const ROLLING: Rub = Rub { slide: 0.5, speed: 20.0, on_ground: true, loose: false };

    /// "thats short as hell for a drift car": 100% was about 35 seconds of drifting, and nothing said so.
    #[test]
    fn tyre_life_is_the_seconds_of_drifting_until_it_bursts() {
        for life in [10.0, 60.0, 180.0, 1200.0] {
            for kind in [Kind::Drift, Kind::Unknown] {
                for rub in [DRIFT, BURNOUT] {
                    let took = bursts_after(rub, kind, life).unwrap();
                    assert!((took / life - 1.0).abs() < 0.02, "{kind:?} {life}: {took}");
                }
            }
        }
    }

    #[test]
    fn other_tyres_go_sooner_than_drift_tyres() {
        let of = |k| bursts_after(DRIFT, k, 100.0).unwrap();
        assert!((of(Kind::Road) - 70.0).abs() < 2.0, "{}", of(Kind::Road));
        for k in [Kind::Sport, Kind::Track, Kind::Lowrider, Kind::Muscle, Kind::Rally, Kind::OffRoad, Kind::Drag, Kind::Vintage] {
            assert!(of(k) < of(Kind::Road) && of(k) > 45.0, "{k:?} {}", of(k));
        }
        assert!(of(Kind::Vintage) < of(Kind::Muscle));
    }

    /// Twenty seconds of drifting, five of straight road, over and over: near enough the seconds in the menu.
    #[test]
    fn short_breaks_do_not_make_a_tyre_last_for_ever() {
        let (mut t, mut drifted, mut n) = (Tyre::default(), 0.0, 0);
        loop {
            let sliding = n % (25 * 60) < 20 * 60;
            if t.step(if sliding { DRIFT } else { ROLLING }, Kind::Drift, 180.0, DT) {
                break;
            }
            drifted += if sliding { DT } else { 0.0 };
            n += 1;
            assert!(n < 60 * 3600);
        }
        assert!((180.0..205.0).contains(&drifted), "{drifted}");
        assert!(t.heat > 0.8, "and it is hot by then: {}", t.heat);
    }

    #[test]
    fn driving_hard_without_sliding_never_heats_a_tyre_up() {
        for speed in [5.0, 30.0, 80.0] {
            let mut t = Tyre::default();
            for _ in 0..60 * 300 {
                assert!(!t.step(Rub { slide: 1.0 + 0.04 * speed, speed, on_ground: true, loose: false }, Kind::Vintage, 10.0, DT));
            }
            assert!(t.heat < 0.001 && t.pressure == 0.0, "{t:?}");
        }
    }

    #[test]
    fn rolling_cools_and_lets_the_pressure_down() {
        let mut t = Tyre::default();
        while t.pressure < 0.6 {
            t.step(DRIFT, Kind::Drift, 60.0, DT);
        }
        assert!(t.grip() < 0.95, "{}", t.grip());
        let hot = t;
        // 36 seconds of drifting: a minute of rolling undoes 20 of them
        for _ in 0..60 * 60 {
            t.step(ROLLING, Kind::Drift, 60.0, DT);
        }
        assert!((hot.pressure - t.pressure - 1.0 / 3.0).abs() < 0.01 && t.heat < 0.25, "{t:?}");
        assert_eq!(t.grip(), 1.0, "its grip is all back");
    }

    #[test]
    fn a_wheel_in_the_air_and_a_broken_reading_heat_nothing() {
        let mut t = Tyre::default();
        t.step(Rub { on_ground: false, ..BURNOUT }, Kind::Road, 60.0, 1.0);
        t.step(Rub { slide: f32::NAN, ..BURNOUT }, Kind::Road, 60.0, 1.0);
        t.step(BURNOUT, Kind::Road, 60.0, f32::NAN);
        assert_eq!(t, Tyre::default());
    }

    #[test]
    fn loose_ground_does_not_burst_a_tyre() {
        for k in [Kind::Road, Kind::OffRoad, Kind::Vintage] {
            assert_eq!(bursts_after(Rub { loose: true, ..BURNOUT }, k, 10.0), None, "{k:?}");
        }
    }

    #[test]
    fn a_hot_tyre_never_loses_more_than_it_should() {
        for i in 0..400 {
            let g = Tyre { heat: i as f32 / 100.0, pressure: 0.0 }.grip();
            assert!((1.0 - MOST_LOST - 1e-6..=1.0).contains(&g));
        }
        assert_eq!(Tyre { heat: 0.5, pressure: 0.0 }.grip(), 1.0);
    }

    #[test]
    fn the_frame_rate_does_not_change_when_a_tyre_bursts() {
        let after = |fps: f32| {
            let mut t = Tyre::default();
            (1..).find(|_| t.step(BURNOUT, Kind::Drift, 30.0, 1.0 / fps)).unwrap() as f32 / fps
        };
        assert!((after(20.0) - after(120.0)).abs() < 0.3, "{} {}", after(20.0), after(120.0));
    }

    #[test]
    fn the_fitted_parts_say_the_kind() {
        let none = Fitted::default();
        assert_eq!(none.kinds(&[], false), [Kind::Unknown; 2]);
        assert_eq!(none.kinds(&[], true), [Kind::Drift; 2], "the mod's own Drift tyres count");
        // a shop set the list does not name, on a drift tread; muscle tyres at the back only
        assert_eq!(Fitted([0x1234_5678, 0, 0x4046_E992, 0, 0, 0]).kinds(&[], false), [Kind::Drift; 2]);
        assert_eq!(Fitted([0x5654_4852, 0x2EF6_707A, 0, 0, 0, 0]).kinds(&[], false), [Kind::Road, Kind::Muscle]);
        assert!(Fitted([0, 0, 0, BULLETPROOF_PART, 0, 0]).bulletproof(&[]) && !none.bulletproof(&[]));
    }

    /// "i did do it through a trainer and in shop shows em": his slots as the log of 2026-12-27 has them, the drift tyres
    /// only in the list of all parts.
    #[test]
    fn drift_tyres_a_trainer_put_on_are_seen_though_no_slot_shows_them() {
        let his = Fitted([0, 0, 0xFAE7_4955, 0, 0, 0]);
        let of = |all: &[u32], slots: Fitted| slots.kinds(&beside(all, &slots), false);
        assert_eq!(of(&[0x1111_1111, 0xFAE7_4955], his), [Kind::Unknown; 2]);
        assert_eq!(of(&[0x1111_1111, 0x4046_E992, 0xFAE7_4955], his), [Kind::Drift; 2]);
        // put on over the road tyres a slot still shows
        let road = Fitted([0x5654_4852, 0, 0, 0, 0, 0]);
        assert_eq!(of(&[0x5654_4852, 0xE687_A456], road), [Kind::Drift; 2]);
        assert_eq!(of(&[0x5654_4852], road), [Kind::Road; 2], "a part a slot shows is not beside it");
        // other tyres, and bulletproof ones
        assert_eq!(of(&[0x2EF6_707A], his), [Kind::Muscle; 2]);
        assert!(his.bulletproof(&beside(&[BULLETPROOF_PART], &his)));
    }

    #[test]
    fn a_part_is_of_one_kind_and_the_slots_are_the_games_names() {
        let all: Vec<u32> = PARTS.iter().flat_map(|(_, l)| l.iter().copied()).collect();
        for (i, p) in all.iter().enumerate() {
            assert!(!all[i + 1..].contains(p) && *p != BULLETPROOF_PART, "{p:08x}");
        }
        for (name, hash) in SLOTS {
            assert_eq!(crate::cars::joaat(name), hash, "{name}");
        }
    }
}
