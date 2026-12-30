//! What the tyres throw up off the hard road: which ground they stand on, by the game's own name for it, how much dust,
//! dirt, grass or water each one raises, and the small bits that fly. The drawing is with the smoke (`smoke/smoke.hlsl`).
//!
//! With parts of Volumetriks (sols.hpp, pneus.hpp, pneus_grains.hpp; MIT, Copyright (c) 2026 ztaxEvador,
//! licenses/Volumetriks-MIT.txt): reading a ground from its name, what each ground gives, and how its bits fly.

use crate::cars::joaat;
use crate::smoke::{add, dot, len, mul, sub, Car, View, V3};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Ground {
    /// Roads, concrete, rock: the rubber smokes there, nothing flies.
    #[default]
    Hard,
    Dirt,
    Sand,
    Grass,
    Gravel,
    Mud,
    Snow,
    /// A wet road: spray and drops.
    Water,
}
pub const GROUNDS: usize = 8;

/// What a ground gives. Dust: how much, its own colour, how much of the colour the ground has in the picture, half of it
/// gone after so many seconds, how thick it looks. Bits: how many a second and tyre, radius (m), push, bounce, how long
/// a streak, seconds, colour and how solid. `light`: the share of the light this ground gives back.
#[derive(Clone, Copy, Debug)]
pub struct Gives {
    pub name: &'static str,
    pub dust: f32,
    pub tint: V3,
    pub follow: f32,
    pub half: f32,
    pub thick: f32,
    pub bits: f32,
    pub size: [f32; 2],
    pub push: f32,
    pub bounce: f32,
    pub streak: f32,
    pub life: f32,
    pub color: V3,
    pub solid: f32,
    pub light: f32,
}
#[rustfmt::skip]
pub const GIVES: [Gives; GROUNDS] = [
    Gives { name: "hard", dust: 0.0, tint: [0.60, 0.585, 0.55], follow: 0.35, half: 2.6, thick: 0.60, bits: 0.0, size: [0.005, 0.014], push: 0.85, bounce: 0.25, streak: 1.6, life: 0.7, color: [0.02, 0.02, 0.022], solid: 1.0, light: 0.13 },
    Gives { name: "dirt", dust: 1.0, tint: [0.50, 0.39, 0.27], follow: 0.60, half: 4.5, thick: 0.85, bits: 30.0, size: [0.010, 0.038], push: 1.1, bounce: 0.15, streak: 1.0, life: 0.9, color: [0.15, 0.10, 0.060], solid: 1.0, light: 0.20 },
    Gives { name: "sand", dust: 1.1, tint: [0.50, 0.39, 0.27], follow: 0.60, half: 2.4, thick: 0.76, bits: 48.0, size: [0.008, 0.018], push: 1.3, bounce: 0.0, streak: 2.2, life: 0.7, color: [0.56, 0.43, 0.27], solid: 0.75, light: 0.40 },
    Gives { name: "grass", dust: 0.55, tint: [0.36, 0.31, 0.21], follow: 0.12, half: 2.6, thick: 0.65, bits: 55.0, size: [0.006, 0.016], push: 1.2, bounce: 0.05, streak: 3.2, life: 1.1, color: [0.25, 0.34, 0.09], solid: 1.0, light: 0.10 },
    Gives { name: "gravel", dust: 0.75, tint: [0.50, 0.48, 0.44], follow: 0.45, half: 3.8, thick: 0.75, bits: 28.0, size: [0.012, 0.032], push: 1.2, bounce: 0.45, streak: 1.0, life: 1.1, color: [0.25, 0.235, 0.215], solid: 1.0, light: 0.25 },
    Gives { name: "mud", dust: 0.22, tint: [0.27, 0.20, 0.135], follow: 0.50, half: 1.0, thick: 0.65, bits: 38.0, size: [0.012, 0.050], push: 1.05, bounce: 0.0, streak: 1.6, life: 0.9, color: [0.125, 0.088, 0.056], solid: 1.0, light: 0.10 },
    Gives { name: "snow", dust: 0.60, tint: [0.86, 0.90, 0.96], follow: 0.15, half: 3.2, thick: 0.85, bits: 36.0, size: [0.010, 0.034], push: 1.05, bounce: 0.0, streak: 1.2, life: 0.8, color: [0.80, 0.84, 0.90], solid: 0.9, light: 0.75 },
    Gives { name: "water", dust: 1.0, tint: [0.78, 0.82, 0.86], follow: 0.0, half: 0.75, thick: 0.42, bits: 40.0, size: [0.005, 0.011], push: 1.0, bounce: 0.0, streak: 3.0, life: 0.45, color: [0.62, 0.65, 0.69], solid: 0.6, light: 0.08 },
];

impl Ground {
    pub fn gives(self) -> &'static Gives {
        &GIVES[self as usize]
    }
}

// ------------------------------------------------------------------------------------------------ the ground's name

const FIRST: [&str; 22] = [
    "road", "terrain", "urban", "building", "construction", "nature", "vegetation", "metal", "wood", "stone", "rock", "concrete", "glass", "plastic", "fabric", "ceramic", "vehicle", "prop", "interior", "exterior", "water", "beach",
];
const WORDS: &[&str] = &[
    "tarmac", "asphalt", "concrete", "cement", "pavement", "sidewalk", "curb", "kerb", "gravel", "dirt", "soil", "mud", "sand", "grass", "turf", "lawn", "rock", "stone", "brick", "cobblestone", "marble", "tile", "metal", "wood",
    "plastic", "rubber", "clay", "limestone", "coral", "shell", "shells", "mulch", "leaves", "foliage", "bush", "bushes", "hay", "ground", "dust", "paver", "paving", "slab", "slabs", "gutter", "pothole", "manhole", "cover", "paint",
    "painted", "line", "marking", "marsh", "swamp", "water", "default", "generic", "bridge", "deck", "boardwalk", "path", "track", "driveway", "parking", "plaster", "ceramic", "glass", "carpet", "fabric", "roots", "twigs", "branches",
    "bark", "pebbles", "weeds", "litter", "palm", "fern", "flowers", "hedge", "moss", "rumble", "strip", "rail", "debris", "rubble", "steel", "aluminum", "iron", "grate", "drain", "grid", "leather", "paper", "cardboard", "foam",
    "drywall", "stucco", "shingle", "roof", "fence", "mesh", "corrugated", "panel", "tree", "trunk", "hard", "soft", "wet", "dry", "loose", "compact", "packed", "dusty", "dirty", "clean", "old", "new", "worn", "cracked", "rough",
    "smooth", "deep", "shallow", "small", "large", "medium", "long", "short", "tall", "thick", "thin", "patchy", "light", "heavy", "solid", "hollow", "dead", "lush", "green", "mixed", "fine", "coarse", "street", "highway", "wild",
    "damaged", "broken", "sandy", "muddy", "grassy", "rocky", "seam", "01", "02",
];
/// Names met in the game by Volumetriks: known at once.
const MET: [&str; 15] = [
    "road_tarmac", "road_tarmac_old", "road_tarmac_new", "road_concrete", "road_concrete_slabs", "road_metal_manhole_cover", "terrain_grass_short", "terrain_grass_dead", "terrain_grass_lush", "terrain_gravel_small",
    "terrain_mixed_gravel_grass", "terrain_sand_loose", "terrain_sand_compact", "road_concrete_seam", "road_expansion_joint",
];

/// The game's hash, step by step, so that a longer name goes on from a shorter one.
fn hash_on(mut h: u32, s: &str) -> u32 {
    for c in s.bytes() {
        h = h.wrapping_add(u32::from(c));
        h = h.wrapping_add(h << 10);
        h ^= h >> 6;
    }
    h
}
fn hash_end(mut h: u32) -> u32 {
    h = h.wrapping_add(h << 3);
    h ^= h >> 11;
    h.wrapping_add(h << 15)
}

/// The name behind the game's number of a ground: the known ones, else put together from the words such names are made
/// of. Takes some hundredths of a second: not for the game's own threads.
pub fn name_of(hash: u32) -> Option<String> {
    if let Some(n) = MET.iter().find(|n| joaat(n) == hash) {
        return Some((*n).into());
    }
    for (i, first) in FIRST.iter().enumerate() {
        let a = hash_on(hash_on(0, first), "_");
        for x in WORDS {
            let b = hash_on(a, x);
            if hash_end(b) == hash {
                return Some(format!("{first}_{x}"));
            }
            let b = hash_on(b, "_");
            for y in WORDS {
                let c = hash_on(b, y);
                if hash_end(c) == hash {
                    return Some(format!("{first}_{x}_{y}"));
                }
                if i < 4 {
                    let c = hash_on(c, "_");
                    if let Some(z) = WORDS.iter().find(|z| hash_end(hash_on(c, z)) == hash) {
                        return Some(format!("{first}_{x}_{y}_{z}"));
                    }
                }
            }
        }
    }
    None
}

/// What a name says. "road_..." is a road, with a manhole in it too.
pub fn by_name(n: &str) -> Ground {
    let has = |l: &[&str]| l.iter().any(|w| n.contains(w));
    let nature = ["terrain", "nature", "beach", "vegetation"].iter().any(|p| n.starts_with(p));
    if has(&["concrete", "cement", "pavement", "sidewalk", "curb", "kerb", "slab", "tarmac", "asphalt", "manhole", "metal", "paint", "brick", "tile"]) {
        Ground::Hard
    } else if has(&["gravel", "pebbles"]) {
        Ground::Gravel
    } else if has(&["mud", "marsh", "swamp"]) || nature && has(&["wet"]) {
        Ground::Mud
    } else if has(&["dirt", "soil", "clay", "dust"]) && !has(&["dusty", "dirty"]) {
        Ground::Dirt
    } else if has(&["sand", "shell"]) {
        Ground::Sand
    } else if has(&["snow"]) {
        Ground::Snow
    } else if has(&["grass", "turf", "lawn", "mulch", "leaves", "weeds", "hay", "foliage", "bush"]) {
        Ground::Grass
    } else if has(&["rock", "stone", "coral", "water"]) || !nature {
        Ground::Hard
    } else {
        Ground::Dirt
    }
}

/// The ground under a tyre: by its name when that is known (`None`: not asked or not found), else by whether the game
/// itself calls it rough.
pub fn under(named: Option<Ground>, rough: bool) -> Ground {
    named.unwrap_or(if rough { Ground::Dirt } else { Ground::Hard })
}

// ------------------------------------------------------------------------------------------------ what flies

/// What one tyre raises: of which ground, dust (0..1.5) and bits (0..1.5), and how much it spins (0..1).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Raised {
    pub ground: Ground,
    pub dust: f32,
    pub bits: f32,
    pub spin: f32,
}

fn share(v: f32, lo: f32, hi: f32) -> f32 {
    ((v - lo) / (hi - lo)).clamp(0.0, 1.0)
}

/// How wet the road is, 0..1: the game's own number for the road, or how hard it rains, whichever is more. In a third of
/// the hardest rain dirt is mud, in two fifths of it a road sprays in full (Volumetriks goes by the rain alone, about so).
/// What cannot be read counts as dry.
pub fn how_wet(road: f32, rain: f32) -> f32 {
    let share = |v: f32| if v.is_finite() { v.clamp(0.0, 1.0) } else { 0.0 };
    share(road).max(share(rain * 1.5))
}

/// What each tyre raises now. On a loose ground some flies as soon as the car rolls, more when it slides or spins; the
/// rear tyres raise more than the front ones. On a hard road only a wet one gives anything, by speed.
pub fn raise(c: &Car) -> [Raised; 4] {
    let speed = len(c.vel);
    let wet = if c.wet.is_finite() { c.wet.clamp(0.0, 1.0) } else { 0.0 };
    std::array::from_fn(|i| {
        let t = &c.tyres[i];
        let slide = t.side.hypot(t.along);
        if !t.on_ground || !slide.is_finite() || !speed.is_finite() {
            return Raised::default();
        }
        let rear = i > 1;
        let spin = share(t.along, 1.0, 9.0);
        if c.under[i] == Ground::Hard {
            let m = share(wet, 0.15, 0.6);
            return Raised { ground: Ground::Water, dust: m * share(speed, 7.0, 29.0) * if rear { 0.9 } else { 0.25 }, bits: m * share(speed, 6.0, 26.0) * if rear { 1.0 } else { 0.4 }, spin: 0.0 };
        }
        let ground = if c.under[i] == Ground::Dirt && wet > 0.5 { Ground::Mud } else { c.under[i] };
        let rolls = share(speed, 2.5, 18.5) * if rear { 0.65 } else { 0.28 };
        let flies = (rolls + share(slide, 1.5, 9.0) * 0.9).min(1.5);
        let dry = 1.0 - 0.85 * (wet * 2.0).min(1.0);
        Raised { ground, dust: ground.gives().dust * flies * dry, bits: flies, spin }
    })
}

pub const BITS: usize = 128;

#[derive(Clone, Copy, Debug, Default)]
struct Bit {
    at: V3,
    vel: V3,
    r: f32,
    age: f32,
    life: f32,
    streak: f32,
    ground: Ground,
    tone: u32,
}

/// The bits in the air, and the look of the dust: it slides from one ground's to the next in half a second.
#[derive(Clone, Debug)]
pub struct Flying {
    bits: Vec<Bit>,
    left: [f32; 4],
    seed: u32,
    pub tint: V3,
    pub follow: f32,
    pub half: f32,
    pub thick: f32,
    pub light: f32,
    seen: bool,
}

impl Default for Flying {
    fn default() -> Flying {
        let g = Ground::Dirt.gives();
        Flying { bits: Vec::new(), left: [0.0; 4], seed: 1, tint: g.tint, follow: g.follow, half: g.half, thick: g.thick, light: g.light, seen: false }
    }
}

impl Flying {
    fn dice(&mut self) -> f32 {
        self.seed = self.seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (self.seed >> 8) as f32 / 16_777_216.0
    }
    pub fn count(&self) -> usize {
        self.bits.len()
    }
    pub fn clear(&mut self) {
        self.bits.clear();
        self.left = [0.0; 4];
        self.seen = false;
    }

    /// One picture on. `c` is the car, `None` when nobody drives: what is in the air still falls.
    pub fn step(&mut self, c: Option<(&Car, &[Raised; 4])>, road: impl Fn(V3) -> f32, dt: f32) {
        let mut bits = std::mem::take(&mut self.bits);
        for b in &mut bits {
            let g = b.ground.gives();
            b.age += dt;
            b.vel[2] -= 9.81 * dt;
            b.vel = mul(b.vel, (-dt * (0.12 + 0.004 / b.r.max(0.003))).exp());
            b.at = add(b.at, mul(b.vel, dt));
            let floor = road(b.at) + b.r;
            if b.at[2] < floor && b.vel[2] < 0.0 {
                b.at[2] = floor;
                if g.bounce > 0.0 && b.vel[2] < -0.8 {
                    b.vel = [b.vel[0] * 0.6 + (self.dice() - 0.5) * 0.6, b.vel[1] * 0.6 + (self.dice() - 0.5) * 0.6, -b.vel[2] * g.bounce];
                } else {
                    b.life = b.life.min(b.age + if g.bounce > 0.0 { 0.25 } else { 0.05 });
                    b.vel = [b.vel[0] * 0.4, b.vel[1] * 0.4, 0.0];
                }
            }
        }
        bits.retain(|b| b.age < b.life);
        self.bits = bits;
        let Some((c, raised)) = c.filter(|_| dt > 0.0) else { return };
        for (i, r) in raised.iter().enumerate() {
            self.throw(c, i, r, dt);
        }
        // the dust's look
        let all: f32 = raised.iter().map(|r| r.dust).sum();
        if all > 0.02 {
            let k = if std::mem::replace(&mut self.seen, true) { 1.0 - (-dt / 0.5).exp() } else { 1.0 };
            let mean = |f: &dyn Fn(&Gives) -> f32| raised.iter().map(|r| r.dust * f(r.ground.gives())).sum::<f32>() / all;
            for n in 0..3 {
                self.tint[n] += (mean(&|g| g.tint[n]) - self.tint[n]) * k;
            }
            self.follow += (mean(&|g| g.follow) - self.follow) * k;
            self.half += (mean(&|g| g.half) - self.half) * k;
            self.thick += (mean(&|g| g.thick) - self.thick) * k;
            self.light += (mean(&|g| g.light) - self.light) * k;
        }
    }

    fn throw(&mut self, c: &Car, i: usize, r: &Raised, dt: f32) {
        if r.bits <= 0.05 {
            self.left[i] = 0.0;
            return;
        }
        let g = r.ground.gives();
        let way = if dot(c.vel, c.fwd) < -0.5 { -1.0 } else { 1.0 };
        let speed = len(c.vel).min(30.0);
        self.left[i] += g.bits * r.bits.min(1.5) * if i > 1 { 1.0 } else { 0.6 } * dt;
        while self.left[i] >= 1.0 {
            self.left[i] -= 1.0;
            if self.bits.len() >= BITS {
                self.left[i] = 0.0;
                return;
            }
            let (a, b, side, up) = (self.dice(), self.dice(), self.dice() - 0.5, self.dice());
            let mut bit = Bit { r: g.size[0] + (g.size[1] - g.size[0]) * a * a, life: g.life * (0.6 + 0.8 * b), streak: g.streak, ground: r.ground, tone: (self.dice() * 4.0) as u32 & 3, ..Default::default() };
            // some earth goes with the grass
            if r.ground == Ground::Grass && self.dice() < 0.35 {
                (bit.ground, bit.streak, bit.r) = (Ground::Dirt, 1.0, 0.006 + 0.014 * a);
            }
            bit.at = add(c.contact[i], add(mul(c.right, side * 0.18), mul(c.fwd, -way * (0.08 + 0.15 * b))));
            bit.at[2] += 0.04;
            // torn off backwards and up; at speed it still goes with the car a little
            let back = (1.0 + 5.5 * r.spin + 0.05 * speed) * (0.45 + 0.9 * b) * g.push;
            let rise = (0.8 + 0.075 * speed + 2.2 * r.spin) * (0.25 + 1.25 * up * up) * g.push;
            bit.vel = add(mul(c.vel, 0.50 - 0.25 * r.spin), add(mul(c.fwd, -way * back), add(mul(c.right, side * (1.8 + 0.10 * speed)), [0.0, 0.0, rise])));
            bit.at = add(bit.at, mul(bit.vel, dt * self.dice()));
            self.bits.push(bit);
        }
    }

    /// The bits the camera may see, as the shaders read them: place and radius, streak and what it is (ground x 4 + its
    /// tone, and how much of it is left).
    pub fn seen_by(&self, v: &View) -> Vec<[[f32; 4]; 2]> {
        let mut out = Vec::with_capacity(self.bits.len());
        for b in &self.bits {
            let d = sub(b.at, v.at);
            let z = dot(d, v.fwd);
            let size = len(b.vel) * 0.02 + 0.1;
            if !(0.4..70.0).contains(&z) || dot(d, v.right).abs() > z * v.tan[0] + size || dot(d, v.up).abs() > z * v.tan[1] + size {
                continue;
            }
            let mut streak = mul(b.vel, if b.streak > 1.5 { 0.011 } else { 0.007 });
            let mut r = b.r;
            if b.ground == Ground::Grass {
                // a blade tumbles
                let a = b.age * 17.0 + b.r * 900.0;
                streak = add(mul([a.cos(), a.sin() * 0.6, (a * 1.3).sin()], 0.050 + 3.0 * b.r), mul(streak, 0.3));
                r = 0.012;
            }
            let left = ((b.life - b.age) / 0.12).clamp(0.0, 1.0);
            out.push([[b.at[0], b.at[1], b.at[2], r], [streak[0], streak[1], streak[2], (b.ground as u32 * 4 + b.tone) as f32 + 0.95 * left]]);
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::smoke::tests::car_at;

    fn rolling(under: Ground, speed: f32) -> Car {
        Car { under: [under; 4], ..car_at([0.0; 3], [0.0, speed, 0.0]) }
    }

    #[test]
    fn a_grounds_name_is_found_from_the_games_number_and_read_right() {
        for (n, g) in [
            ("road_tarmac_old", Ground::Hard), ("road_concrete", Ground::Hard), ("terrain_grass_short", Ground::Grass), ("terrain_dirt_dry", Ground::Dirt), ("terrain_sand_loose", Ground::Sand),
            ("terrain_gravel_small", Ground::Gravel), ("terrain_mud", Ground::Mud), ("terrain_rock", Ground::Hard), ("terrain_dirt_packed_dry", Ground::Dirt), ("road_dirt", Ground::Dirt), ("terrain_mixed_gravel_grass", Ground::Gravel),
        ] {
            assert_eq!(name_of(joaat(n)).as_deref(), Some(n));
            assert_eq!(by_name(n), g, "{n}");
        }
        assert_eq!(name_of(12345), None);
    }

    #[test]
    fn a_ground_without_a_name_goes_by_the_games_own_rough_mark() {
        assert_eq!(under(None, true), Ground::Dirt);
        assert_eq!(under(None, false), Ground::Hard);
        assert_eq!(under(Some(Ground::Grass), false), Ground::Grass);
        assert_eq!(under(Some(Ground::Hard), true), Ground::Hard, "rock is rough, but gives no dust");
    }

    #[test]
    fn a_dry_road_raises_nothing_so_the_smoke_there_stays_as_he_liked_it() {
        let mut c = rolling(Ground::Hard, 30.0);
        c.tyres.iter_mut().for_each(|t| t.along = 15.0);
        assert!(raise(&c).iter().all(|r| r.dust == 0.0 && r.bits == 0.0));
        c.wet = f32::NAN;
        assert!(raise(&c).iter().all(|r| r.dust == 0.0 && r.bits == 0.0), "not read: dry");
        c.wet = 1.0;
        let w = raise(&c);
        assert!(w[2].ground == Ground::Water && w[2].dust > w[0].dust && w[0].dust > 0.0, "{w:?}");
    }

    #[test]
    fn rain_makes_spray_also_when_the_games_road_wetness_reads_dry() {
        for road in [0.0, f32::NAN] {
            let mut c = rolling(Ground::Hard, 27.0);
            c.wet = how_wet(road, 0.0);
            assert_eq!(raise(&c)[2].dust, 0.0, "no rain, no spray");
            c.wet = how_wet(road, 0.5);
            assert!(raise(&c)[2].dust > 0.7 && raise(&c)[2].bits > 0.7);
        }
        assert_eq!(how_wet(0.8, 0.0), 0.8, "a road still wet after the rain");
        assert_eq!((how_wet(f32::NAN, f32::NAN), how_wet(-1.0, -1.0), how_wet(9.0, 9.0)), (0.0, 0.0, 1.0));
    }

    #[test]
    fn dust_grows_with_speed_and_slide_and_a_parked_or_flying_car_makes_none() {
        assert!(raise(&rolling(Ground::Dirt, 0.0)).iter().all(|r| r.dust == 0.0));
        let (slow, fast) = (raise(&rolling(Ground::Dirt, 6.0)), raise(&rolling(Ground::Dirt, 18.0)));
        assert!(slow[2].dust < fast[2].dust && fast[0].dust < fast[2].dust);
        let mut c = rolling(Ground::Dirt, 6.0);
        c.tyres[2].along = 12.0;
        assert!(raise(&c)[2].dust > 2.0 * slow[2].dust);
        assert!(raise(&rolling(Ground::Grass, 18.0))[2].dust < 0.6 * fast[2].dust, "grass gives less dust");
        c.tyres[2].on_ground = false;
        assert_eq!(raise(&c)[2], Raised::default());
        c.wet = 1.0;
        assert_eq!(raise(&c)[3].ground, Ground::Mud, "soaked dirt flies as mud");
    }

    #[test]
    fn the_bits_fly_back_fall_down_and_are_never_more_than_the_shader_takes() {
        let mut c = rolling(Ground::Gravel, 12.0);
        c.tyres.iter_mut().for_each(|t| t.along = 14.0);
        let r = raise(&c);
        let mut f = Flying::default();
        for _ in 0..200 {
            f.step(Some((&c, &r)), |_| -0.6, 0.05);
            assert!(f.count() <= BITS);
            assert!(f.bits.iter().all(|b| b.at[2] > -0.65 && b.at[2] < 4.0 && b.vel[1] < 12.0), "neither under the road nor over the roof by far");
        }
        assert!(f.count() > 20);
        for _ in 0..60 {
            f.step(None, |_| -0.6, 0.05);
        }
        assert_eq!(f.count(), 0, "all of it comes down");
    }
}
