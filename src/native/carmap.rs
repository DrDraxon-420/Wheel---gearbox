//! The car map, from DriveLab's research (MIT licence, codefloe.com/eswrg1243124srg/DriveLab): the game
//! keeps each car's parts in a component registry, one table per part kind, indexed by the car's entity handle.
//! Slot 50 is the wheels (a list of wheel objects), 16 the transmission, 18 the dynamics (with the engine). With
//! that, nothing is searched for: from the car to each part is a few reads.
//!
//! DriveLab found it in the translated "b99f876b74d4a77f" image (VIctory, LarpCity). Whether jaxe runs the same code
//! is checked, not assumed: the registry is found by the code that reads it (its bytes, wherever they sit), and every
//! step checks what it reads (owner links, sizes, counts, finite values). This version only reads and logs, to check
//! the map on this game before anything relies on it.
//!
//! Per wheel object (DriveLab's offsets): +0x14 spin (rad/s), +0xA0 contact count, +0xB60 sideways slip, +0xB64
//! forward slip ratio, +0xB90 the contact patch's sideways and +0xB94 forward speed (m/s), +0x1160 owner (the car),
//! +0x1188 the wheel itself, +0x1198 flags (0x10 driven), +0x1290 radius (m).

use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU8, AtomicUsize, Ordering::Relaxed};
use std::time::{Duration, Instant};

use super::{image, log, tick};

/// The registry's lookup code (DriveLab: at 0x50572A0, and again at 0x5056860, in its image). From its start, the
/// instructions reading the table width, the mapping and the arrays (7 bytes each, displacement at +3).
const LOOKUP: [u8; 15] = [0x89, 0xc8, 0x25, 0x00, 0x00, 0x3e, 0x00, 0x3d, 0x00, 0x00, 0x04, 0x00, 0x75, 0x3a, 0x81];
const LOOKUP_RVA: usize = 0x50572A0;
const AT_WIDTH: usize = 0x14;
const AT_MAPPING: usize = 0x1B;
const AT_ARRAYS: usize = 0x31;

pub const SLOT_WHEELS: usize = 50;
pub const SLOT_TRANSMISSION: usize = 16;
pub const SLOT_DYNAMICS: usize = 18;

/// The front tyres for the force feedback: slip angle (radians, f32 bits), share on the ground (f32 bits),
/// and when (ms since the mod started).
static FRONT: [AtomicUsize; 3] = [AtomicUsize::new(0), AtomicUsize::new(0), AtomicUsize::new(0)];
static STARTED: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();

fn now_ms() -> usize {
    STARTED.get_or_init(Instant::now).elapsed().as_millis() as usize
}

/// The front tyres as last read, if within 150 ms.
pub fn front_tyres() -> Option<crate::ffb::Tyres> {
    let at = FRONT[2].load(Relaxed);
    if at == 0 || now_ms().saturating_sub(at) > 150 {
        return None;
    }
    let (lock, spin) = (FRONT_FEEL[0].load(Relaxed), FRONT_FEEL[1].load(Relaxed));
    let bump = f32::from_bits(FRONT_FEEL[2].load(Relaxed));
    Some(crate::ffb::Tyres {
        slip: f32::from_bits(FRONT[0].load(Relaxed) as u32),
        ground: f32::from_bits(FRONT[1].load(Relaxed) as u32),
        lock: f32::from_bits(lock),
        spin: f32::from_bits(spin),
        rear_slip: f32::from_bits(FRONT_FEEL[3].load(Relaxed)),
        bump: bump.is_finite().then_some(bump),
        load: Some(f32::from_bits(FRONT_LOAD.load(Relaxed))).filter(|f| f.is_finite()),
        front_loads: {
            let (l, r) = (f32::from_bits(FRONT_LOADS[0].load(Relaxed)), f32::from_bits(FRONT_LOADS[1].load(Relaxed)));
            (l.is_finite() && r.is_finite()).then_some([l, r])
        },
        total_load: f32::from_bits(FRONT_LOADS[2].load(Relaxed)),
        front_fy: {
            let (l, r) = (f32::from_bits(FRONT_FY[0].load(Relaxed)), f32::from_bits(FRONT_FY[1].load(Relaxed)));
            (l.is_finite() && r.is_finite()).then_some([l, r])
        },
        surface: {
            let (rough, grip) = (f32::from_bits(FRONT_GROUND[0].load(Relaxed)), f32::from_bits(FRONT_GROUND[1].load(Relaxed)));
            (rough.is_finite() && grip.is_finite()).then_some(crate::ffb::Surface { rough, grip })
        },
    })
}

/// How far each tyre slips, sideways and along (radians and share together); 0 when not read. In the game's order: front
/// left, front right, rear left, rear right.
static SLIPS: [AtomicU32; 4] = [const { AtomicU32::new(0) }; 4];

pub fn slips() -> [f32; 4] {
    let live = front_tyres().is_some();
    std::array::from_fn(|i| if live { f32::from_bits(SLIPS[i].load(Relaxed)) } else { 0.0 })
}

/// Each tyre for the smoke, in the game's order: sliding sideways and along (m/s), radius, and 1 on the ground plus 2 on
/// rough ground.
static SMOKE: [[AtomicU32; 4]; 4] = [const { [const { AtomicU32::new(0) }; 4] }; 4];

pub fn smoke_tyres() -> [crate::smoke::Tyre; 4] {
    let live = front_tyres().is_some();
    std::array::from_fn(|i| {
        let [side, along, radius, ground] = std::array::from_fn(|k| SMOKE[i][k].load(Relaxed));
        crate::smoke::Tyre {
            side: f32::from_bits(side),
            along: f32::from_bits(along),
            radius: f32::from_bits(radius),
            on_ground: live && ground & 1 != 0,
            rough: ground & 2 != 0,
        }
    })
}

/// Where a wheel stands among front left, front right, rear left, rear right: a bike's two are the left ones.
fn corner(i: usize, count: usize) -> usize {
    if count == 2 { i * 2 } else { i }
}

/// The front tyres' load against half the car's: (front-left + front-right) / (all four / 2), from the game's
/// own tyre loads. 1 = the fronts carry half; above under braking and on a nose-heavy car, below under power. NaN
/// when not read, or when the four do not add up to the car's weight (the field is checked on every car).
static FRONT_LOAD: AtomicU32 = AtomicU32::new(0x7fc0_0000);
/// The front tyres' loads (left, right) and all four's together, newtons, when they check out; NaN otherwise.
/// The front tyres' sideways forces (left, right), newtons, right-positive; NaN when not read.
static FRONT_FY: [AtomicU32; 2] = [AtomicU32::new(0x7fc0_0000), AtomicU32::new(0x7fc0_0000)];
static FRONT_LOADS: [AtomicU32; 3] = [AtomicU32::new(0x7fc0_0000), AtomicU32::new(0x7fc0_0000), AtomicU32::new(0x7fc0_0000)];

/// The front load share from the four tyre loads, if they add up to the car's weight (within half to one and a half
/// of it; on the ground only).
pub fn front_load_factor(w: &[WheelObj], mass_kg: Option<f32>) -> Option<f32> {
    let l: Vec<f32> = w.get(..4)?.iter().map(|x| x.load).collect();
    let total: f32 = l.iter().sum();
    if !total.is_finite() || total < 100.0 || w[..4].iter().any(|x| x.contact == 0) {
        return None;
    }
    if let Some(m) = mass_kg {
        let r = total / (m * 9.81);
        if !(0.5..=1.6).contains(&r) {
            return None;
        }
    }
    Some(((l[0] + l[1]) / (total / 2.0)).clamp(0.3, 1.8))
}

/// The front tyres locking (braking) and spinning (driven), each 0..1, confirmed (f32 bits).
/// [2]: the fronts' suspension, left compressing faster than right (m/s; NaN when not read), 0.18.7. [3]: the rears'
/// slip angle (radians, f32 bits).
/// The ground under the fronts: roughness 0..1 and grip, f32 bits (NaN when not read).
static FRONT_GROUND: [AtomicU32; 2] = [AtomicU32::new(0x7fc0_0000), AtomicU32::new(0x7fc0_0000)];

/// Roughness 0..1 from the ground's bump size: 0.2 (the roughest seen, 0.24.1's log) is 1.
pub fn roughness(bumps: f32) -> f32 {
    (bumps / 0.2).clamp(0.0, 1.5)
}

static FRONT_FEEL: [AtomicU32; 4] = [AtomicU32::new(0), AtomicU32::new(0), AtomicU32::new(0x7fc0_0000), AtomicU32::new(0)];

/// The game's pause flag (DriveLab: the byte the code at 0x4F7B6A0 tests, `cmp byte [rip+x], 0; setne al; ret`).
const PAUSE_RVA: usize = 0x4F7B6A0;
static PAUSE: AtomicUsize = AtomicUsize::new(0);

/// The game is paused (its menu, the map): false when the flag was not found.
pub fn paused() -> bool {
    let at = PAUSE.load(Relaxed);
    at != 0 && image::read(at, 1).is_some_and(|b| b[0] != 0)
}

/// The car's steering lock as measured on its front wheels, degrees (f32 bits; 0 = not yet), and what was
/// measured for each model this session (so getting back in a car knows it at once).
static LOCK: AtomicU32 = AtomicU32::new(0);
static LOCK_BY_MODEL: std::sync::Mutex<Vec<(u32, f32)>> = std::sync::Mutex::new(Vec::new());

/// The car's mass from its body module, kg (f32 bits; 0 = not read).
static MASS: AtomicU32 = AtomicU32::new(0);

/// Road speed over the driven wheels' surface speed, 1 without wheelspin.
static DRIVEN_GRIP: AtomicU32 = AtomicU32::new(0x3F80_0000);

pub fn driven_grip() -> f32 {
    f32::from_bits(DRIVEN_GRIP.load(Relaxed))
}

pub fn current_mass() -> Option<f32> {
    Some(f32::from_bits(MASS.load(Relaxed))).filter(|&m| m > 0.0)
}

/// The game's tyre data the car's front wheels use: its peak slip angle (radians, f32 bits; 0 = not found).
static TYRE_PEAK: AtomicU32 = AtomicU32::new(0);

pub fn tyre_peak_slip() -> Option<f32> {
    Some(f32::from_bits(TYRE_PEAK.load(Relaxed))).filter(|&p| p > 0.0)
}

/// Grip peaks read per car this session (model hash, radians), like the steering lock.
static PEAK_BY_MODEL: std::sync::Mutex<Vec<(u32, f32)>> = std::sync::Mutex::new(Vec::new());

/// The game's own tyre curve: for every degree of front-tyre slip, the game's sideways force over the tyre's
/// load (+0xB40 over +0xBBC), and where it levels off: the grip peak, read from the game rather than guessed. A
/// curve that flattens counts from where it first reaches 95% of its highest; only once the tyres have been past it.
pub struct GripMeter {
    bins: Vec<Vec<f32>>,
    n: u32,
    pub peak: Option<f32>,
}

impl Default for GripMeter {
    fn default() -> Self {
        GripMeter { bins: vec![Vec::new(); GRIP_BINS], n: 0, peak: None }
    }
}

const GRIP_BINS: usize = 30;
const GRIP_MIN_SAMPLES: usize = 30;

impl GripMeter {
    /// One front tyre's reading: its slip angle (radians) and force over load. The peak, the first time it is read.
    pub fn add(&mut self, slip_rad: f32, grip: f32) -> Option<f32> {
        let deg = slip_rad.abs().to_degrees();
        if !(0.25..GRIP_BINS as f32).contains(&deg) || !(0.02..4.0).contains(&grip) {
            return None;
        }
        let v = &mut self.bins[deg as usize];
        if v.len() < 400 {
            v.push(grip);
        } else {
            v[self.n as usize % 400] = grip;
        }
        self.n += 1;
        if self.peak.is_none() && self.n % 200 == 0 {
            self.peak = self.find();
            return self.peak;
        }
        None
    }

    /// Each degree's grip (the upper part of its readings: force falls away under throttle or brakes) and count.
    pub fn curve(&self) -> Vec<(usize, f32, usize)> {
        self.bins
            .iter()
            .enumerate()
            .filter(|(_, v)| v.len() >= GRIP_MIN_SAMPLES)
            .map(|(i, v)| {
                let mut s = v.clone();
                s.sort_by(|a, b| a.total_cmp(b));
                (i, s[(s.len() - 1) * 4 / 5], v.len())
            })
            .collect()
    }

    fn find(&self) -> Option<f32> {
        let c = self.curve();
        let top = c.iter().map(|x| x.1).fold(0.0f32, f32::max);
        if top <= 0.0 || c.len() < 5 {
            return None;
        }
        let at = c.iter().find(|x| x.1 >= 0.95 * top)?.0;
        // seen well past it (two degrees with readings beyond), and the curve rising to it (readings below)
        let beyond = c.iter().filter(|x| x.0 >= at + 2).count();
        let below = c.iter().filter(|x| x.0 < at).count();
        if beyond < 2 || below < 2 || !(2..=25).contains(&at) {
            return None;
        }
        Some((at as f32 + 0.5).to_radians())
    }
}

/// The car's suspension data (the `c746f5ed` handling module's array of `_0xBDAF2DC0`, 0.18.8): per entry the
/// compression and rebound damping and the upper and lower limits.
pub fn suspension_data(ent: usize) -> Option<Vec<[f32; 4]>> {
    let set = super::handling::set_of_pub(ent)?;
    let m = super::handling::module_in(set, 0xC746_F5ED).ok()?;
    let a = image::read(m + 8, 0x10)?;
    let (ptr, count) = (u64_in(&a, 0) as usize, u16::from_le_bytes([a[8], a[9]]) as usize);
    if ptr < 0x1_0000 || !(1..=8).contains(&count) {
        return None;
    }
    (0..count)
        .map(|i| {
            let b = image::read(ptr + i * 0xF0, 0xF0)?;
            Some([f32_in(&b, 0x8), f32_in(&b, 0xC), f32_in(&b, 0x8C), f32_in(&b, 0x90)])
        })
        .collect()
}

/// The lock was changed: the wheels measure it again.
static REMEASURE: AtomicBool = AtomicBool::new(false);

pub fn remeasure_lock() {
    REMEASURE.store(true, Relaxed);
    LOCK.store(0, Relaxed);
    let model = MODEL.load(Relaxed);
    if let Ok(mut m) = LOCK_BY_MODEL.lock() {
        m.retain(|x| x.0 != model);
    }
}

/// The steering lock measured on this car's front wheels, degrees (None until it has been measured).
pub fn measured_lock_deg() -> Option<f32> {
    Some(f32::from_bits(LOCK.load(Relaxed))).filter(|&d| d > 0.0)
}

/// Measures the lock from the front wheels' own steering angle against the steering the game was given: with the
/// wheel held still, angle / input is the lock (both fronts averaged, which evens out Ackermann). The median of 15
/// readings counts.
#[derive(Clone, Debug, Default)]
pub struct LockMeter {
    samples: Vec<f32>,
    last_input: f32,
    done: bool,
    /// For the log while it has not measured: readings held still with enough steering, and the range of the front
    /// wheels' angle over the steering (radians, signed) seen in them.
    pub held: u32,
    pub seen: Option<(f32, f32)>,
    /// The readings that counted: how many had the angle to the same side as the steering.
    same_side: u32,
}

impl LockMeter {
    /// One reading: `input` the steering applied (-1..1, positive left), the car's speed (m/s) and its wheels. Gives
    /// the lock in degrees once it is measured (once).
    pub fn add(&mut self, input: f32, speed: f32, w: &[WheelObj]) -> Option<f32> {
        let steady = (input - self.last_input).abs() < 0.01;
        self.last_input = input;
        if self.done || w.len() < 4 || !steady || input.abs() < 0.25 || speed.abs() > 25.0 {
            return None;
        }
        let ratio = (w[0].steer + w[1].steer) / 2.0 / input;
        self.held += 1;
        self.seen = Some(self.seen.map_or((ratio, ratio), |(lo, hi)| (lo.min(ratio), hi.max(ratio))));
        // the size only: the game may keep the angle with the other sign (both fronts must agree)
        let lock = ratio.abs();
        if w[0].steer * w[1].steer <= 0.0 || !(0.25..=1.6).contains(&lock) {
            return None;
        }
        self.samples.push(lock.to_degrees());
        self.same_side += u32::from(ratio > 0.0);
        if self.samples.len() < 15 {
            return None;
        }
        self.done = true;
        self.samples.sort_by(f32::total_cmp);
        Some(self.samples[self.samples.len() / 2])
    }

    /// Once measured: whether the angle is positive to the left, as the steering is.
    pub fn positive_left(&self) -> bool {
        self.same_side * 2 > self.samples.len() as u32
    }
}

/// The model of the car you are in (its name hash), 0 when not known.
static MODEL: AtomicU32 = AtomicU32::new(0);

pub fn current_model() -> u32 {
    MODEL.load(Relaxed)
}

/// What you are driving, from its wheels: 0 not known yet, 1 a car (three or more wheels), 2 a bike (one or
/// two), 3 something without wheels (a boat, or anything the car map finds no wheels on).
static KIND: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(0);

pub fn vehicle_kind() -> u8 {
    KIND.load(Relaxed)
}

pub fn kind_of_wheels(n: usize) -> u8 {
    match n {
        0 => 3,
        1 | 2 => 2,
        _ => 1,
    }
}

/// A car's model-name hash (DriveLab: the vehicle object +0x20 is its model info, whose +0x68 is the hash).
pub fn model_of(ent: usize) -> Result<u32, String> {
    let info = u64_at(ent + 0x20).ok_or("model info pointer unreadable")? as usize;
    if info < 0x10000 || info & 7 != 0 {
        return Err(format!("model info pointer {info:#x}"));
    }
    let h = u32_at(info + 0x68).ok_or("model hash unreadable")?;
    if h == 0 || h == u32::MAX {
        return Err(format!("model hash {h:#x}"));
    }
    Ok(h)
}

/// The front pair from the four wheels (front-left, front-right first): the slip angle averaged over the fronts on
/// the ground (the game keeps it as sideways over forward speed: atan gives the angle), and the share on the ground.
/// Cars only (four or more wheels): a bike's two are front and rear, not a front pair.
pub fn front_of(w: &[WheelObj]) -> Option<crate::ffb::Tyres> {
    if w.len() < 4 {
        return None;
    }
    let fronts = w.get(..2)?;
    let on: Vec<&WheelObj> = fronts.iter().filter(|x| x.contact > 0).collect();
    let slip = if on.is_empty() { 0.0 } else { on.iter().map(|x| x.side_slip.clamp(-10.0, 10.0).atan()).sum::<f32>() / on.len() as f32 };
    // the rears too: the grip limit is learnt only while the rear is not the one sliding
    let rears: Vec<&WheelObj> = w[2..4].iter().filter(|x| x.contact > 0).collect();
    let rear_slip = if rears.is_empty() { 0.0 } else { rears.iter().map(|x| x.side_slip.clamp(-10.0, 10.0).atan()).sum::<f32>() / rears.len() as f32 };
    Some(crate::ffb::Tyres { slip, rear_slip, ground: on.len() as f32 / 2.0, ..Default::default() })
}

/// 0 not looked for, 1 found, 2 not found, 3 looking.
static STATE: AtomicU8 = AtomicU8::new(0);
/// Where the registry keeps the table width, the mapping pointer and the arrays pointer.
static REG: [AtomicUsize; 3] = [AtomicUsize::new(0), AtomicUsize::new(0), AtomicUsize::new(0)];

fn u16_at(a: usize) -> Option<u16> {
    image::read(a, 2).map(|b| u16::from_le_bytes([b[0], b[1]]))
}
fn u32_at(a: usize) -> Option<u32> {
    image::read(a, 4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
}
fn u64_at(a: usize) -> Option<u64> {
    image::read(a, 8).map(|b| u64::from_le_bytes(b.try_into().unwrap_or([0; 8])))
}
fn f32_in(b: &[u8], at: usize) -> f32 {
    b.get(at..at + 4).map_or(f32::NAN, |x| f32::from_le_bytes([x[0], x[1], x[2], x[3]]))
}
fn u32_in(b: &[u8], at: usize) -> u32 {
    b.get(at..at + 4).map_or(0, |x| u32::from_le_bytes([x[0], x[1], x[2], x[3]]))
}
fn u64_in(b: &[u8], at: usize) -> u64 {
    b.get(at..at + 8).map_or(0, |x| u64::from_le_bytes(x.try_into().unwrap_or([0; 8])))
}

/// Where `pat` first occurs in `buf`.
fn find(buf: &[u8], pat: &[u8]) -> Option<usize> {
    buf.windows(pat.len()).position(|w| w == pat)
}

/// The target of a RIP-relative instruction `len` bytes long with its displacement at `disp`.
fn rip(ins: usize, len: usize, disp: usize) -> Option<usize> {
    let d = image::read(ins + disp, 4).map(|b| i32::from_le_bytes([b[0], b[1], b[2], b[3]]))?;
    usize::try_from(ins as i64 + len as i64 + d as i64).ok()
}

/// Finds the registry on its own thread (the image read once, a megabyte at a time).
pub fn start() {
    if STATE.compare_exchange(0, 3, Relaxed, Relaxed).is_err() {
        return;
    }
    let _ = std::thread::Builder::new().name("wheel-gearbox-carmap".into()).spawn(|| {
        image::background_thread();
        let base = image::base();
        let size = image::IMAGE_SIZE as usize;
        find_pause(base, size);
        let mut at = image::read(base + LOOKUP_RVA, LOOKUP.len()).filter(|b| b[..] == LOOKUP).map(|_| base + LOOKUP_RVA);
        let same_place = at.is_some();
        let mut off = 0;
        while at.is_none() && off < size {
            let len = (1usize << 20).min(size - off);
            let over = (len + LOOKUP.len()).min(size - off);
            if let Some(b) = image::read(base + off, over) {
                if let Some(i) = find(&b, &LOOKUP) {
                    at = Some(base + off + i);
                }
            }
            off += len;
        }
        let Some(code) = at else {
            log::line("car map: the registry's lookup code is not in this game image (jaxe runs different code here); the car map is off");
            STATE.store(2, Relaxed);
            return;
        };
        let regs = [rip(code + AT_WIDTH, 7, 3), rip(code + AT_MAPPING, 7, 3), rip(code + AT_ARRAYS, 7, 3)];
        let in_image = |a: &Option<usize>| a.is_some_and(|a| (base..base + size).contains(&a));
        if !regs.iter().all(in_image) {
            log::line(format!("car map: lookup code at game+{:#x}, but its table addresses lead outside the image; off", code - base));
            STATE.store(2, Relaxed);
            return;
        }
        for (r, v) in REG.iter().zip(regs) {
            r.store(v.unwrap_or(0), Relaxed);
        }
        log::line(format!(
            "car map: registry lookup at game+{:#x}{} (width at game+{:#x}, mapping game+{:#x}, arrays game+{:#x})",
            code - base,
            if same_place { ", where DriveLab found it" } else { " (found by its bytes; DriveLab had it at game+0x50572a0)" },
            regs[0].unwrap_or(0) - base,
            regs[1].unwrap_or(0) - base,
            regs[2].unwrap_or(0) - base
        ));
        STATE.store(1, Relaxed);
    });
}

/// The pause flag, only where DriveLab found it and only if the code there is the same (`cmp byte [rip+x], 0;
/// setne al; ret`): a short pattern like that is too common to search for elsewhere.
fn find_pause(base: usize, size: usize) {
    let code = base + PAUSE_RVA;
    let ok = image::read(code, 11).is_some_and(|b| b[0] == 0x80 && b[1] == 0x3d && b[6..] == [0x00, 0x0f, 0x95, 0xc0, 0xc3]);
    match rip(code, 7, 2).filter(|a| ok && (base..base + size).contains(a)) {
        Some(flag) => {
            PAUSE.store(flag, Relaxed);
            log::line(format!("pause: the game's pause flag at game+{:#x}, where DriveLab found it (forces fade out while paused)", flag - base));
        }
        None => log::line("pause: the game's pause flag is not where DriveLab found it in this game image; forces fade by the telemetry going quiet instead"),
    }
}

/// A car part: its address and the size of each entry in its table.
pub fn component(handle: u32, slot: usize) -> Result<(usize, usize), String> {
    if STATE.load(Relaxed) != 1 {
        return Err("registry not found".into());
    }
    if handle & 0x3E_0000 != 0x4_0000 {
        return Err(format!("handle {handle:#x} is not a vehicle's"));
    }
    let width = u32_at(REG[0].load(Relaxed)).ok_or("width unreadable")? as usize;
    if !(1..=128).contains(&width) || slot >= width {
        return Err(format!("table width {width}"));
    }
    let mapping = u64_at(REG[1].load(Relaxed)).ok_or("mapping unreadable")? as usize;
    let index = u16_at(mapping + (((handle & 0x1_FFFF) as usize) * width + slot) * 2).ok_or("index unreadable")?;
    if index == u16::MAX {
        return Err(format!("this car has no part in slot {slot}"));
    }
    let arrays = u64_at(REG[2].load(Relaxed)).ok_or("arrays unreadable")? as usize;
    let b = image::read(arrays + slot * 16, 16).ok_or("array unreadable")?;
    let (array, stride) = (u64_in(&b, 0) as usize, u64_in(&b, 8) as usize);
    if array == 0 || !(8..=0x1_0000).contains(&stride) {
        return Err(format!("slot {slot}: array {array:#x}, stride {stride:#x}"));
    }
    Ok((array + index as usize * stride, stride))
}

/// Every car's part in `slot` (to see whether a drive handling is shared): the registry's mapping read row by
/// row (one row per entity index) until it ends, the distinct parts in that column.
pub fn slot_parts(slot: usize) -> Result<Vec<usize>, String> {
    if STATE.load(Relaxed) != 1 {
        return Err("registry not found".into());
    }
    let width = u32_at(REG[0].load(Relaxed)).ok_or("width unreadable")? as usize;
    if !(1..=128).contains(&width) || slot >= width {
        return Err(format!("table width {width}"));
    }
    let mapping = u64_at(REG[1].load(Relaxed)).ok_or("mapping unreadable")? as usize;
    let arrays = u64_at(REG[2].load(Relaxed)).ok_or("arrays unreadable")? as usize;
    let b = image::read(arrays + slot * 16, 16).ok_or("array unreadable")?;
    let (array, stride) = (u64_in(&b, 0) as usize, u64_in(&b, 8) as usize);
    if array == 0 || !(8..=0x1_0000).contains(&stride) {
        return Err(format!("slot {slot}: array {array:#x}, stride {stride:#x}"));
    }
    const ROWS: usize = 1024;
    let mut seen = std::collections::BTreeSet::new();
    let mut row = 0;
    while row < 0x2_0000 {
        let Some(chunk) = image::read(mapping + row * width * 2, ROWS * width * 2) else { break };
        for r in 0..ROWS {
            let at = (r * width + slot) * 2;
            let idx = u16::from_le_bytes([chunk[at], chunk[at + 1]]);
            if idx != u16::MAX {
                seen.insert(idx as usize);
            }
        }
        row += ROWS;
    }
    Ok(seen.into_iter().map(|i| array + i * stride).collect())
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct WheelObj {
    pub spin: f32,
    pub radius: f32,
    pub contact: u32,
    pub side_slip: f32,
    pub fwd_slip: f32,
    pub side_speed: f32,
    pub fwd_speed: f32,
    pub driven: bool,
    /// The wheel's steering angle, radians (+0x12bc; 0 when unreadable). Positive LEFT by his log of 2026-12-27 (+26.8
    /// degrees for 0.4 left).
    pub steer: f32,
    /// The suspension's compression (+0x2c4, 0.18.7; 0 at full droop up to about 0.3 at the stop; NaN when
    /// unreadable or out of range). Found by the wheel map: it follows bumps at each wheel, and the fronts against
    /// the rears under braking and throttle.
    pub compress: f32,
    /// The load on the tyre, newtons (+0xBBC, 0.19.2; NaN when unreadable). Found in the 0.16-0.17 wheel maps: 0 in
    /// the air, about a quarter of the car's weight each at rest, moving to the rears under throttle and the fronts
    /// under braking. It sits just after the slip block DriveLab traced through the game's own tyre-force code.
    pub load: f32,
    /// The sideways force the game works out for the tyre, newtons, right-positive in the car (+0xB40, 0.20.1; NaN
    /// when unreadable). Found by 0.19.1's tyre search on the Elegy: follows each front's own slip (+0.75 both sides),
    /// against the car's cornering, up to about 1.35 times a wheel's weight. The force IKT's model is built on.
    pub fy: f32,
    /// The ground under the tyre (found by 0.24.1's surface search on the Sultan): its material number
    /// (+0x128, low byte; the same on all four tyres on one surface, e.g. 0xad, 0xae on road, 0x15 on rough ground),
    /// the rough-ground flag (+0x13c, 1 only off the road), the grip the ground gives (+0xb00: 1.0 on road, 0.68 to
    /// 0.81 off it) and the size of its bumps (+0xb14: 0 on road, 0.15 to 0.19 off it). NaN / 0 when unreadable.
    pub material: u8,
    pub rough: bool,
    pub ground_grip: f32,
    pub ground_bumps: f32,
}

fn decode_wheel(head: &[u8], contact: u32, slip: &[u8], meta: &[u8], radius: f32) -> Result<WheelObj, String> {
    let w = WheelObj {
        spin: f32_in(head, 0x14),
        radius,
        contact,
        side_slip: f32_in(slip, 0),
        fwd_slip: f32_in(slip, 4),
        side_speed: f32_in(slip, 0x30),
        fwd_speed: f32_in(slip, 0x34),
        driven: u32_in(meta, 0x38) & 0x10 != 0,
        steer: 0.0,
        compress: f32::NAN,
        load: f32::NAN,
        fy: f32::NAN,
        material: 0,
        rough: false,
        ground_grip: f32::NAN,
        ground_bumps: f32::NAN,
    };
    let v = [w.spin, w.radius, w.side_slip, w.fwd_slip, w.side_speed, w.fwd_speed];
    if !v.iter().all(|x| x.is_finite()) {
        return Err("non-finite wheel value".into());
    }
    if !((0.1..=3.0).contains(&w.radius) && w.spin.abs() <= 1000.0 && w.fwd_slip.abs() <= 10.001 && w.side_speed.abs().max(w.fwd_speed.abs()) <= 300.0 && w.contact <= 16) {
        return Err(format!("wheel values out of bounds: radius {:.2}, spin {:.1}, contact {}", w.radius, w.spin, w.contact));
    }
    Ok(w)
}

/// Whether the registry of car parts has been found.
pub fn ready() -> bool {
    STATE.load(Relaxed) == 1
}

/// The car's wheel part (slot 50) and its first bytes, its owner checked: also what the game steers the wheels through.
pub fn wheel_part(ent: usize) -> Result<(usize, Vec<u8>), String> {
    let handle = u32_at(ent + 0x9c).ok_or("handle unreadable")?;
    let (c, stride) = component(handle, SLOT_WHEELS)?;
    if stride != 0x400 {
        return Err(format!("wheel part size {stride:#x}, DriveLab's is 0x400"));
    }
    let raw = image::read(c, 0xA0).ok_or("wheel part unreadable")?;
    if (u64_in(&raw, 8) & !15) as usize != ent {
        return Err("the wheel part belongs to another object".into());
    }
    Ok((c, raw))
}

/// The car's wheel objects, through the registry: the wheel part's owner checked, the list's count bounded.
pub fn wheel_ptrs(ent: usize) -> Result<Vec<usize>, String> {
    let (_, raw) = wheel_part(ent)?;
    let count = u32_in(&raw, 0x94) as usize;
    let list = u64_in(&raw, 0x98) as usize;
    if list == 0 || !(1..=16).contains(&count) {
        return Err(format!("wheel count {count}, list {list:#x}"));
    }
    let ptrs = image::read(list, count * 8).ok_or("wheel list unreadable")?;
    let v: Vec<usize> = (0..count).map(|i| u64_in(&ptrs, i * 8) as usize).collect();
    if v.iter().enumerate().any(|(i, p)| *p == 0 || v[..i].contains(p)) {
        return Err("a null or repeated wheel in the list".into());
    }
    Ok(v)
}

/// The car's wheels, read through the registry, every link checked. `ent` is the vehicle object (its +0x9c is the
/// handle).
pub fn wheels(ent: usize) -> Result<Vec<WheelObj>, String> {
    let ptrs = wheel_ptrs(ent)?;
    let mut out = Vec::with_capacity(ptrs.len());
    for (i, &w) in ptrs.iter().enumerate() {
        let head = image::read(w, 0x20).ok_or("wheel unreadable")?;
        let contact = u32_at(w + 0xA0).ok_or("contact unreadable")?;
        let slip = image::read(w + 0xB60, 0x60).ok_or("slip unreadable")?;
        let fy = image::read(w + 0xB40, 4).map(|b| f32_in(&b, 0)).filter(|v| v.is_finite() && v.abs() < 200_000.0).unwrap_or(f32::NAN);
        let meta = image::read(w + 0x1160, 0x40).ok_or("wheel links unreadable")?;
        let radius = image::read(w + 0x1290, 4).map_or(f32::NAN, |b| f32_in(&b, 0));
        let steer = image::read(w + 0x12bc, 4).map(|b| f32_in(&b, 0)).filter(|a| a.is_finite() && a.abs() <= 1.6).unwrap_or(0.0);
        if u64_in(&meta, 0) as usize != ent || u64_in(&meta, 0x28) as usize != w {
            return Err(format!("wheel {i}: owner or self link differs"));
        }
        let compress = image::read(w + 0x2c4, 4).map(|b| f32_in(&b, 0)).filter(|c| (-0.05..=1.5).contains(c)).unwrap_or(f32::NAN);
        let load = Some(f32_in(&slip, 0xBBC - 0xB60)).filter(|n| (0.0..=200_000.0).contains(n)).unwrap_or(f32::NAN);
        let (material, rough, ground_grip, ground_bumps) = match (image::read(w + 0x128, 0x18), image::read(w + 0xB00, 0x18)) {
            (Some(m), Some(g)) => {
                let flag = u32_in(&m, 0x14);
                let grip = f32_in(&g, 0);
                let bumps = f32_in(&g, 0x14);
                if flag <= 1 && (0.05..=2.0).contains(&grip) && (0.0..=1.0).contains(&bumps) {
                    ((u32_in(&m, 0) & 0xFF) as u8, flag == 1, grip, bumps)
                } else {
                    (0, false, f32::NAN, f32::NAN)
                }
            }
            _ => (0, false, f32::NAN, f32::NAN),
        };
        out.push(WheelObj { steer, compress, load, fy, material, rough, ground_grip, ground_bumps, ..decode_wheel(&head, contact, &slip, &meta, radius)? });
    }
    Ok(out)
}

/// The share of the drive that goes to the front wheels, 0..1, as the game deals it out: each wheel's own share is at
/// +0x8, and a car's four add up to 1. `None` while they do not (rain and the handbrake move them), or while the fronts
/// read 0 on a car that drives them: ask again.
pub fn front_share(ent: usize) -> Option<f32> {
    let ptrs = wheel_ptrs(ent).ok()?;
    if ptrs.len() < 3 {
        return None;
    }
    let shares: Vec<f32> = ptrs.iter().map(|w| image::read(w + 0x8, 4).map_or(f32::NAN, |b| f32_in(&b, 0))).collect();
    let driven = wheels(ent).is_ok_and(|w| w.iter().take(2).any(|x| x.driven));
    front_of_shares(&shares).filter(|f| believable(*f, driven))
}

/// A parked Sultan's fronts read 0 half a second after he got in, though they are driven (0.41.0's log, 2026-12-26): it
/// was scored as rear drive for the whole run.
fn believable(front: f32, driven: bool) -> bool {
    front >= 0.005 || !driven
}

fn front_of_shares(shares: &[f32]) -> Option<f32> {
    let all: f32 = shares.iter().sum();
    let fits = shares.iter().all(|s| (0.0..=1.0).contains(s)) && (0.95..=1.05).contains(&all);
    fits.then(|| shares[..2].iter().sum::<f32>() / all)
}

/// What a tyre is doing along the road (DriveLab's `classify_wheel`, MIT): locked or slipping under braking, spinning
/// under power, or neither.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Slip {
    #[default]
    Rolling,
    Braking,
    Lock,
    Spin,
}

/// Classifies one wheel; also gives its slip along the direction of travel (negative braking, positive spinning).
/// `brake` is the pedal (0..1): a locked wheel only counts while braking. `prev` is the confirmed state, for the
/// thresholds' hysteresis.
pub fn classify(w: &WheelObj, brake: f32, prev: Slip) -> (Slip, f32) {
    if w.contact == 0 {
        return (Slip::Rolling, 0.0);
    }
    let rolling = w.spin * w.radius;
    let long = w.fwd_speed;
    // the game's slip ratio must match the wheel's own speeds, or the reading is not trusted
    let calc = ((rolling - long) / long.abs().max(0.3)).clamp(-10.0, 10.0);
    if (w.fwd_slip - calc).abs() > 0.08 + 0.15 * w.fwd_slip.abs() {
        return (Slip::Rolling, 0.0);
    }
    let dir = if long.abs() > 0.3 { long.signum() } else { rolling.signum() };
    let slip = w.fwd_slip * dir;
    let (road, roll) = (long.abs(), rolling.abs());
    if brake > 0.1 && road >= 3.0 {
        if slip <= -0.85 && roll <= (road * 0.1).max(0.4) {
            return (Slip::Lock, slip);
        }
        let th = if matches!(prev, Slip::Braking | Slip::Lock) { -0.1 } else { -0.18 };
        if slip <= th && (1.0 - (roll / road).min(1.0)) * road >= 1.0 {
            return (Slip::Braking, slip);
        }
    }
    let th = if prev == Slip::Spin { 0.1 } else { 0.18 };
    if w.driven && slip >= th && roll - road >= 1.0 && (road >= 1.0 || roll >= 3.0) {
        return (Slip::Spin, slip);
    }
    (Slip::Rolling, slip)
}

#[derive(Clone, Copy, Debug, Default)]
struct WheelSlip {
    family: Slip,
    family_since: f32,
    family_n: u32,
    cand: Slip,
    cand_since: f32,
    cand_n: u32,
    confirmed: Slip,
    last: f32,
}

/// The front pair's locking and spinning, confirmed over time (DriveLab's `SlipDetector`, MIT): a state counts after
/// two readings and 80 ms (a hard spin after 25 ms), so a bump or one bad reading never buzzes the rim.
#[derive(Clone, Debug, Default)]
pub struct SlipWatch {
    wheels: [WheelSlip; 2],
}

impl SlipWatch {
    /// `now` in seconds. Gives (lock, spin), each 0..1: the stronger of the two front tyres.
    pub fn update(&mut self, now: f32, w: &[WheelObj], brake: f32) -> (f32, f32) {
        if w.len() < 4 {
            *self = Self::default();
            return (0.0, 0.0);
        }
        let (mut lock, mut spin) = (0.0f32, 0.0f32);
        for (st, wheel) in self.wheels.iter_mut().zip(w) {
            if !(0.0..=0.3).contains(&(now - st.last)) {
                *st = WheelSlip { family_since: now, cand_since: now, ..Default::default() };
            }
            let (cand, slip) = classify(wheel, brake, st.confirmed);
            let family = if cand == Slip::Lock { Slip::Braking } else { cand };
            if family != st.family {
                (st.family, st.family_since, st.family_n) = (family, now, 0);
            }
            st.family_n += 1;
            if cand != st.cand {
                (st.cand, st.cand_since, st.cand_n) = (cand, now, 0);
            }
            st.cand_n += 1;
            let age = now - st.cand_since;
            let held = st.cand_n >= 2 && (age >= 0.08 || (cand == Slip::Spin && slip >= 0.65 && age >= 0.025));
            st.confirmed = match family {
                Slip::Braking if st.family_n >= 2 && now - st.family_since >= 0.08 => {
                    if cand == Slip::Lock && held {
                        Slip::Lock
                    } else {
                        Slip::Braking
                    }
                }
                Slip::Spin if held || st.confirmed == Slip::Spin => Slip::Spin,
                _ => Slip::Rolling,
            };
            st.last = now;
            match st.confirmed {
                Slip::Lock => lock = 1.0,
                Slip::Braking => lock = lock.max((-slip).clamp(0.0, 1.0)),
                Slip::Spin => spin = spin.max(((slip - 0.1) / 0.6).clamp(0.0, 1.0)),
                Slip::Rolling => {}
            }
        }
        (lock, spin)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Drivetrain {
    pub rpm: f32,
    pub redline: f32,
    pub idle: f32,
    pub gear: u32,
    pub gears: u32,
}

/// The gearbox the game updates for this car (the one the mod hooks): the transmission part +0x10 (0.16.0's log:
/// transmission at 0x26cc68208, the gearbox the old finder locked to at 0x26cc68218).
pub const GEARBOX_IN_TRANSMISSION: usize = 0x10;

pub fn gearbox_of(ent: usize) -> Result<usize, String> {
    let handle = u32_at(ent + 0x9c).ok_or("handle unreadable")?;
    let (t, ts) = component(handle, SLOT_TRANSMISSION)?;
    if ts != 0x108 {
        return Err(format!("transmission part size {ts:#x}"));
    }
    if (u64_at(t + 8).unwrap_or(0) & !15) as usize != ent {
        return Err("the transmission belongs to another object".into());
    }
    Ok(t + GEARBOX_IN_TRANSMISSION)
}

/// Engine speed and gear, through the registry (DriveLab's `engine_revs`).
pub fn drivetrain(ent: usize) -> Result<Drivetrain, String> {
    let handle = u32_at(ent + 0x9c).ok_or("handle unreadable")?;
    let (dynamics, ds) = component(handle, SLOT_DYNAMICS)?;
    let (trans, ts) = component(handle, SLOT_TRANSMISSION)?;
    if ds != 0x218 || ts != 0x108 {
        return Err(format!("part sizes {ds:#x}, {ts:#x} (DriveLab's 0x218, 0x108)"));
    }
    for p in [dynamics, trans] {
        if (u64_at(p + 8).unwrap_or(0) & !15) as usize != ent {
            return Err("a drivetrain part belongs to another object".into());
        }
    }
    let engine = u64_at(dynamics + 0xF0).ok_or("engine unreadable")? as usize;
    if !(dynamics..=dynamics + ds - 0x98).contains(&engine) {
        return Err("engine outside the dynamics part".into());
    }
    let e = image::read(engine, 0x98).ok_or("engine unreadable")?;
    let t = image::read(trans, ts).ok_or("transmission unreadable")?;
    let (omega, max, idle) = (f32_in(&e, 0x34), f32_in(&e, 0x70), f32_in(&e, 0x74));
    let inv_max = f32_in(&t, 0x84);
    let (gear, gears) = (u32_in(&t, 0xD4), u32_in(&t, 0xE4));
    let ok = [omega, max, idle, inv_max].iter().all(|x| x.is_finite())
        && (10.0..=5000.0).contains(&max)
        && (0.0..max).contains(&idle)
        && (0.0..=max * 1.05).contains(&omega)
        && (max * inv_max - 1.0).abs() < 0.01
        && (1..=16).contains(&gears)
        && gear < gears;
    if !ok {
        return Err(format!("engine/transmission values fail the checks (omega {omega:.1}, max {max:.1}, gear {gear}/{gears})"));
    }
    let to_rpm = 60.0 / std::f32::consts::TAU;
    Ok(Drivetrain { rpm: omega * to_rpm, redline: max * to_rpm, idle: idle * to_rpm, gear, gears })
}

/// The check, from the input loop: once per car the map is tried and the result logged, then a 30 s summary.
#[derive(Default)]
pub struct Probe {
    car: usize,
    last_read: Option<Instant>,
    /// The car map's gearbox has been given to the gearbox (once per car), or given up on for this car.
    gearbox_checked: bool,
    gearbox_given_up: bool,
    /// The front tyres locking and spinning.
    slip_watch: SlipWatch,
    /// The steering lock, from the front wheels.
    lock_meter: LockMeter,
    grip: GripMeter,
    /// The fronts' last compressions and when.
    susp_last: Option<(f32, f32, f32)>,
    /// The ground materials logged for this car.
    grounds: Vec<u8>,
}

impl Probe {
    pub fn tick(&mut self, ent: usize, speed: f32) {
        if ent == 0 {
            if self.car != 0 {
                super::gearbox::set_mapped(0);
                MODEL.store(0, Relaxed);
                LOCK.store(0, Relaxed);
                MASS.store(0, Relaxed);
                clear_feel();
            }
            self.car = 0;
            return;
        }
        if STATE.load(Relaxed) == 0 {
            start();
        }
        if STATE.load(Relaxed) != 1 {
            return;
        }
        if REMEASURE.swap(false, Relaxed) && ent == self.car {
            self.lock_meter = LockMeter::default();
        }
        if ent != self.car {
            *self = Probe { car: ent, ..Default::default() };
            MASS.store(super::handling::mass_of(ent).unwrap_or(0.0).to_bits(), Relaxed);
            match super::handling::drive_of(ent).map(|m| (m, super::handling::read_drive(m))) {
                Ok((m, Some(d))) => log::line(format!(
                    "drive handling at {m:#x}: steering lock {:.1} deg, front drive bias {:.2}, brake force {:.2}, handbrake {:.2}, low-speed traction loss {:.2}; mass {}",
                    d.lock.to_degrees(),
                    d.front_bias,
                    d.brake,
                    d.handbrake,
                    d.traction_loss,
                    super::handling::mass_of(ent).map_or("not read".to_string(), |k| format!("{k:.0} kg"))
                )),
                Ok((m, None)) => log::line(format!("drive handling at {m:#x}: values unreadable")),
                Err(e) => log::line(format!("drive handling: not found ({e}); the steering lock comes from the wheels")),
            }
            TYRE_PEAK.store(0, Relaxed);
            match suspension_data(ent) {
                Some(v) => log::line(format!(
                    "suspension data: {}",
                    v.iter().enumerate().map(|(i, s)| format!("#{i} damping {:.2}/{:.2}, upper {:.3}, lower {:.3}", s[0], s[1], s[2], s[3])).collect::<Vec<_>>().join("; ")
                )),
                None => log::line("suspension data: not read from the c746f5ed module"),
            }
            clear_feel();
            LOCK.store(0, Relaxed);
            match model_of(ent) {
                Ok(h) => {
                    MODEL.store(h, Relaxed);
                    if let Some(p) = PEAK_BY_MODEL.lock().ok().and_then(|m| m.iter().find(|x| x.0 == h).map(|x| x.1)) {
                        TYRE_PEAK.store(p.to_bits(), Relaxed);
                        self.grip.peak = Some(p);
                    }
                    if let Some(&(_, d)) = LOCK_BY_MODEL.lock().ok().and_then(|m| m.iter().find(|x| x.0 == h).copied()).as_ref() {
                        LOCK.store(d.to_bits(), Relaxed);
                        self.lock_meter.done = true;
                    }
                    log::line(format!(
                        "car: {} (model {h:08x}{})",
                        crate::cars::label(h),
                        if crate::cars::name(h).is_some() { "" } else { ", not in the name list" }
                    ));
                }
                Err(e) => {
                    MODEL.store(0, Relaxed);
                    log::line(format!("car: model not read ({e}); per-car settings are off for this car"));
                }
            }
            let kind = kind_of_wheels(wheels(ent).map_or(0, |w| w.len()));
            KIND.store(kind, Relaxed);
            log::line(format!("vehicle: {}", ["?", "car", "bike", "no wheels (boat or other)"][kind as usize]));
            match wheels(ent) {
                Ok(w) => log::line(format!(
                    "car map: this car's wheels through the registry: {} wheels, radius {}, driven {}",
                    w.len(),
                    w.iter().map(|x| format!("{:.2} m", x.radius)).collect::<Vec<_>>().join(" "),
                    w.iter().map(|x| if x.driven { "yes" } else { "no" }).collect::<Vec<_>>().join(" ")
                )),
                Err(e) => log::line(format!("car map: wheels not read: {e}")),
            }
            match drivetrain(ent) {
                Ok(d) => log::line(format!("car map: engine {:.0} rpm (idle {:.0}, redline {:.0}), gear {} of {}", d.rpm, d.idle, d.redline, d.gear, d.gears)),
                Err(e) => log::line(format!("car map: drivetrain not read: {e}")),
            }
        }
        // a reading every 16 ms: the force feedback uses the front tyres
        // every 8 ms (was 16): the force feedback takes the front tyres from here, so a reading is at most
        // about a frame old
        if self.last_read.is_some_and(|t| t.elapsed() < Duration::from_millis(8)) {
            return;
        }
        self.last_read = Some(Instant::now());
        match wheels(ent) {
            Ok(w) => {
                // against the steering the game applied, never merely what was sent; none read: no reading
                let applied = tick::applied_steering();
                let measured = applied.and_then(|a| self.lock_meter.add(a, speed, &w));
                // and it must agree with the car's handling: the wheels turn about 0.86 of its lock (0.18.0's logs)
                let measured = measured.and_then(|d| match super::handling::lock_of(ent).map(f32::to_degrees) {
                    Some(h) if !(0.6 * h..=1.15 * h).contains(&d) => {
                        log::line(format!("steering lock: {d:.1} deg measured, but the handling says {h:.1}; measuring again"));
                        self.lock_meter = LockMeter::default();
                        None
                    }
                    _ => Some(d),
                });
                if let Some(d) = measured {
                    LOCK.store(d.to_bits(), Relaxed);
                    let left = self.lock_meter.positive_left();
                    let model = MODEL.load(Relaxed);
                    if model != 0 {
                        if let Ok(mut m) = LOCK_BY_MODEL.lock() {
                            m.retain(|x| x.0 != model);
                            m.push((model, d));
                        }
                    }
                    log::line(format!("steering lock: {d:.1} deg, measured on the front wheels (used for 1:1 steering and the force feedback); their angle is positive to the {}", if left { "left" } else { "RIGHT" }));
                }
                // Road speed over the driven wheels' surface speed: below 1 with wheelspin, so the gearbox's
                // over-rev check can judge a downshift by the road, not by revs the spinning wheels raised.
                let fastest = w.iter().filter(|x| x.driven).map(|x| (x.spin * x.radius).abs()).fold(0.0f32, f32::max);
                let grip = if fastest > 1.0 && speed.abs() > 1.0 { (speed.abs() / fastest).clamp(0.2, 1.0) } else { 1.0 };
                DRIVEN_GRIP.store(grip.to_bits(), Relaxed);
                let brake = f32::from_bits(tick::CTRL[2].load(Relaxed));
                let (lock, spin) = self.slip_watch.update(now_ms() as f32 / 1000.0, &w, brake);
                FRONT_FEEL[0].store(lock.to_bits(), Relaxed);
                FRONT_FEEL[1].store(spin.to_bits(), Relaxed);
                // the ground under the fronts: the rougher of the two on the ground, the lower grip
                let fronts: Vec<&WheelObj> = w.iter().take(2).filter(|x| x.contact > 0 && x.ground_bumps.is_finite()).collect();
                if fronts.is_empty() {
                    FRONT_GROUND[0].store(if w.len() >= 2 && w[0].ground_bumps.is_finite() { 0.0f32 } else { f32::NAN }.to_bits(), Relaxed);
                    FRONT_GROUND[1].store(if w.len() >= 2 && w[0].ground_grip.is_finite() { w[0].ground_grip } else { f32::NAN }.to_bits(), Relaxed);
                } else {
                    let rough = fronts.iter().map(|x| roughness(x.ground_bumps)).fold(0.0f32, f32::max);
                    let grip = fronts.iter().map(|x| x.ground_grip).fold(f32::INFINITY, f32::min);
                    FRONT_GROUND[0].store(rough.to_bits(), Relaxed);
                    FRONT_GROUND[1].store(grip.to_bits(), Relaxed);
                }
                // log each new ground under the front-left once per car, so the materials can be named
                if let Some(fl) = w.first().filter(|x| x.contact > 0 && x.ground_grip.is_finite()) {
                    if !self.grounds.contains(&fl.material) && self.grounds.len() < 64 {
                        self.grounds.push(fl.material);
                        log::line(format!(
                            "ground: material {:#04x} under the front-left: {}, grip {:.2}, bumps {:.3} at {:.0} mph",
                            fl.material,
                            if fl.rough { "rough" } else { "smooth" },
                            fl.ground_grip,
                            fl.ground_bumps,
                            speed.abs() * 2.237
                        ));
                    }
                }
                // the fronts' suspension speed, left against right (IKT's road detail)
                let t_now = now_ms() as f32 / 1000.0;
                // A real suspension moves at most a few m/s; the field jumps when a wheel leaves the road or the game
                // resets it (0.18.8's log: 30 m/s), and each jump kicked the rim. Those readings are dropped,
                // and a wheel off the ground gives none.
                const SUSP_MAX: f32 = 3.0;
                let grounded = w.len() >= 2 && w[0].contact > 0 && w[1].contact > 0;
                let bump = match (w.first().map(|x| x.compress), w.get(1).map(|x| x.compress), self.susp_last) {
                    (Some(l), Some(r), Some((pl, pr, pt))) if grounded && l.is_finite() && r.is_finite() && t_now - pt > 0.002 && t_now - pt < 0.1 => {
                        let (vl, vr) = ((l - pl) / (t_now - pt), (r - pr) / (t_now - pt));
                        if vl.abs() > SUSP_MAX || vr.abs() > SUSP_MAX {
                            f32::NAN
                        } else {
                            vl - vr
                        }
                    }
                    _ => f32::NAN,
                };
                if let (Some(l), Some(r)) = (w.first().map(|x| x.compress), w.get(1).map(|x| x.compress)) {
                    self.susp_last = (l.is_finite() && r.is_finite()).then_some((l, r, t_now));
                }
                FRONT_FEEL[2].store(bump.to_bits(), Relaxed);
                let mass = current_mass();
                let factor = front_load_factor(&w, mass);
                FRONT_LOAD.store(factor.unwrap_or(f32::NAN).to_bits(), Relaxed);
                let loads = factor.map(|_| (w[0].load, w[1].load, w[..4].iter().map(|x| x.load).sum::<f32>()));
                let (l, r, tot) = loads.unwrap_or((f32::NAN, f32::NAN, f32::NAN));
                FRONT_LOADS[0].store(l.to_bits(), Relaxed);
                FRONT_LOADS[1].store(r.to_bits(), Relaxed);
                FRONT_LOADS[2].store(tot.to_bits(), Relaxed);
                // the game's tyre curve: rolling (above 5 m/s), not spinning or locking, on the ground
                for x in w.iter().take(2) {
                    if x.contact > 0 && x.load > 500.0 && x.fy.is_finite() && x.fwd_speed.abs() > 5.0 && x.fwd_slip.abs() < 0.1 {
                        if let Some(p) = self.grip.add(x.side_slip.clamp(-10.0, 10.0).atan(), x.fy.abs() / x.load) {
                            TYRE_PEAK.store(p.to_bits(), Relaxed);
                            if let Ok(mut m) = PEAK_BY_MODEL.lock() {
                                m.retain(|e| e.0 != current_model());
                                m.push((current_model(), p));
                            }
                            let top = self.grip.curve().iter().map(|c| c.1).fold(0.0f32, f32::max);
                            log::line(format!(
                                "grip peak: {:.1} deg of front slip, read from the game's own tyre forces (force over load levels off there, at most {top:.2}); used for the understeer fade",
                                p.to_degrees()
                            ));
                        }
                    }
                }
                // a tyre in the air makes no force; one reading more than three times its load is not a force
                for (i, x) in w.iter().take(2).enumerate() {
                    let ok = x.fy.is_finite() && (x.contact == 0 || !x.load.is_finite() || x.fy.abs() <= 3.0 * x.load.max(500.0));
                    let v = if x.contact == 0 { 0.0 } else { x.fy };
                    FRONT_FY[i].store(if ok { v } else { f32::NAN }.to_bits(), Relaxed);
                }
                for (cell, x) in SLIPS.iter().zip(&w) {
                    let v = if x.contact > 0 { x.side_slip.atan().hypot(x.fwd_slip) } else { 0.0 };
                    cell.store(if v.is_finite() { v } else { 0.0 }.to_bits(), Relaxed);
                }
                for (i, cells) in SMOKE.iter().enumerate() {
                    let x = (0..w.len()).find(|k| corner(*k, w.len()) == i).map(|k| w[k]).unwrap_or_default();
                    let ground = u32::from(x.contact > 0) | u32::from(x.rough) << 1;
                    for (cell, v) in cells.iter().zip([x.side_speed.to_bits(), (x.spin * x.radius - x.fwd_speed).to_bits(), x.radius.to_bits(), ground]) {
                        cell.store(v, Relaxed);
                    }
                }
                if let Some(f) = front_of(&w) {
                    FRONT_FEEL[3].store(f.rear_slip.to_bits(), Relaxed);
                    FRONT[0].store(f.slip.to_bits() as usize, Relaxed);
                    FRONT[1].store(f.ground.to_bits() as usize, Relaxed);
                    FRONT[2].store(now_ms().max(1), Relaxed);
                }
            }
            Err(_) => clear_feel(),
        }
        // the player's gearbox from the car map; if the game never updates it, the old finder takes over
        if !self.gearbox_given_up {
            match gearbox_of(ent) {
                Ok(gb) => {
                    if !self.gearbox_checked {
                        self.gearbox_checked = true;
                        super::gearbox::set_mapped(gb as u64);
                        log::line(format!("gearbox: from the car map: {gb:#x} (the transmission part +0x10)"));
                    } else if super::gearbox::mapped_quiet_ms() > 3000 && speed.abs() > 1.0 {
                        self.gearbox_given_up = true;
                        super::gearbox::set_mapped(0);
                        log::line("gearbox: the car map's gearbox is not the one the game updates here; finding it by the throttle instead");
                    } else {
                        super::gearbox::set_mapped(gb as u64);
                    }
                }
                Err(e) => {
                    if !self.gearbox_checked {
                        self.gearbox_checked = true;
                        log::line(format!("gearbox: not from the car map ({e}); finding it by the throttle"));
                    }
                    super::gearbox::set_mapped(0);
                }
            }
        }
    }
}

fn clear_feel() {
    FRONT_FEEL[0].store(0, Relaxed);
    FRONT_FEEL[1].store(0, Relaxed);
    FRONT_FEEL[2].store(f32::NAN.to_bits(), Relaxed);
    FRONT_FEEL[3].store(0, Relaxed);
    FRONT_LOAD.store(f32::NAN.to_bits(), Relaxed);
    for a in FRONT_LOADS.iter().chain(&FRONT_FY).chain(&FRONT_GROUND) {
        a.store(f32::NAN.to_bits(), Relaxed);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_parked_sultan_is_not_scored_as_rear_drive() {
        assert!(!believable(0.0, true), "driven fronts that read 0: ask again");
        assert!(believable(0.24, true) && believable(0.0, false));
    }

    #[test]
    fn the_front_share_is_only_read_while_the_wheels_shares_add_up() {
        assert_eq!(front_of_shares(&[0.0, 0.0, 0.5, 0.5]), Some(0.0));
        assert!((front_of_shares(&[0.12, 0.12, 0.38, 0.38]).unwrap() - 0.24).abs() < 1e-6);
        assert_eq!(front_of_shares(&[0.12, 0.12, 0.0, 0.0]), None);
        assert_eq!(front_of_shares(&[0.12, f32::NAN, 0.38, 0.38]), None);
    }

    #[test]
    fn the_grip_peak_is_where_the_game_tyre_curve_levels_off() {
        // a tyre curve rising to 1.2 at 9 degrees, then easing to 1.1
        let curve = |deg: f32| if deg < 9.0 { 1.2 * deg / 9.0 } else { 1.2 - 0.1 * ((deg - 9.0) / 10.0).min(1.0) };
        let mut m = GripMeter::default();
        let mut got = None;
        for k in 0..20_000 {
            let deg = 0.5 + (k % 40) as f32 * 0.5; // 0.5..20 degrees
            let noise = 0.85 + 0.15 * ((k * 7919 % 100) as f32 / 100.0); // throttle and brakes take some away
            if let Some(p) = m.add(deg.to_radians(), curve(deg) * noise) {
                got = Some(p);
            }
        }
        let p = got.expect("read").to_degrees();
        assert!((7.5..=9.5).contains(&p), "{p}");
        // only up to the peak: not read
        let mut short = GripMeter::default();
        assert!((0..20_000).all(|k| short.add((0.5 + (k % 14) as f32 * 0.5).to_radians(), 1.0 * (k % 14) as f32 / 14.0 + 0.1).is_none()));
    }

    #[test]
    fn the_vehicle_type_comes_from_its_wheels() {
        assert_eq!((kind_of_wheels(4), kind_of_wheels(6), kind_of_wheels(3)), (1, 1, 1), "cars");
        assert_eq!((kind_of_wheels(2), kind_of_wheels(1)), (2, 2), "bikes");
        assert_eq!(kind_of_wheels(0), 3, "boats and the like");
    }

    #[test]
    fn the_front_load_share_comes_from_the_four_tyre_loads() {
        let w = |load, contact| WheelObj { load, contact, ..Default::default() };
        // 1400 kg, braking: 4500 N on each front, 2300 N on each rear
        let f = front_load_factor(&[w(4500.0, 2), w(4500.0, 2), w(2300.0, 2), w(2300.0, 2)], Some(1400.0)).expect("read");
        assert!((f - 9000.0 / 6800.0).abs() < 1e-4, "{f}");
        assert!(front_load_factor(&[w(4500.0, 0), w(4500.0, 2), w(2300.0, 2), w(2300.0, 2)], Some(1400.0)).is_none(), "a wheel in the air");
        assert!(front_load_factor(&[w(45.0, 2), w(45.0, 2), w(23.0, 2), w(23.0, 2)], Some(1400.0)).is_none(), "not the car's weight: not the load");
        assert!(front_load_factor(&[w(f32::NAN, 2), w(45.0, 2), w(23.0, 2), w(23.0, 2)], None).is_none());
    }

    #[test]
    fn the_front_pair_averages_the_tyres_on_the_ground() {
        let w = |side_slip, contact| WheelObj { side_slip, contact, ..Default::default() };
        let f = front_of(&[w(0.1, 2), w(0.3, 1), w(5.0, 2), w(5.0, 2)]).expect("fronts");
        assert!((f.slip - (0.1f32.atan() + 0.3f32.atan()) / 2.0).abs() < 1e-6 && f.ground == 1.0, "{f:?}");
        let one = front_of(&[w(0.1, 0), w(0.3, 1), w(0.0, 2), w(0.0, 2)]).expect("fronts");
        assert!((one.slip - 0.3f32.atan()).abs() < 1e-6 && one.ground == 0.5, "the wheel in the air does not count: {one:?}");
        let air = front_of(&[w(9.0, 0), w(9.0, 0), w(0.0, 2), w(0.0, 2)]).expect("fronts");
        assert_eq!((air.slip, air.ground), (0.0, 0.0));
        assert_eq!(front_of(&[w(0.1, 2), w(0.1, 2)]), None, "a bike: no front pair");
    }

    fn rolling_at(speed: f32, spin_speed: f32, driven: bool) -> WheelObj {
        let radius = 0.33;
        let fwd_slip = ((spin_speed - speed) / speed.abs().max(0.3)).clamp(-10.0, 10.0);
        WheelObj { spin: spin_speed / radius, radius, contact: 2, fwd_slip, fwd_speed: speed, driven, ..Default::default() }
    }

    #[test]
    fn a_locked_front_is_told_from_braking_and_spinning() {
        assert_eq!(classify(&rolling_at(20.0, 0.0, false), 0.8, Slip::Rolling).0, Slip::Lock);
        assert_eq!(classify(&rolling_at(20.0, 0.0, false), 0.0, Slip::Rolling).0, Slip::Rolling, "no brake, no lock");
        assert_eq!(classify(&rolling_at(20.0, 15.0, false), 0.8, Slip::Rolling).0, Slip::Braking);
        assert_eq!(classify(&rolling_at(20.0, 20.0, true), 0.8, Slip::Rolling).0, Slip::Rolling);
        assert_eq!(classify(&rolling_at(10.0, 16.0, true), 0.0, Slip::Rolling).0, Slip::Spin);
        assert_eq!(classify(&rolling_at(10.0, 16.0, false), 0.0, Slip::Rolling).0, Slip::Rolling, "an undriven wheel does not spin up");
        let mut bad = rolling_at(20.0, 0.0, false);
        bad.fwd_slip = 0.5;
        assert_eq!(classify(&bad, 0.8, Slip::Rolling).0, Slip::Rolling, "a slip that disagrees with the speeds is not trusted");
        let mut air = rolling_at(20.0, 0.0, false);
        air.contact = 0;
        assert_eq!(classify(&air, 0.8, Slip::Rolling).0, Slip::Rolling);
    }

    #[test]
    fn the_watch_needs_the_state_to_hold() {
        let locked = [rolling_at(20.0, 0.0, false), rolling_at(20.0, 20.0, false), rolling_at(20.0, 20.0, true), rolling_at(20.0, 20.0, true)];
        let mut w = SlipWatch::default();
        assert_eq!(w.update(1.0, &locked, 0.9), (0.0, 0.0), "one reading is not enough");
        assert_eq!(w.update(1.016, &locked, 0.9), (0.0, 0.0));
        let mut t = 1.016;
        let mut out = (0.0, 0.0);
        while t < 1.2 {
            t += 0.016;
            out = w.update(t, &locked, 0.9);
        }
        assert_eq!(out, (1.0, 0.0), "held 80 ms: locked");
        let rolling = [rolling_at(20.0, 20.0, false); 4];
        assert_eq!(w.update(t + 0.016, &rolling, 0.9), (0.0, 0.0), "rolling again ends it at once");
        let spinning = [rolling_at(10.0, 20.0, true), rolling_at(10.0, 10.0, true), rolling_at(10.0, 10.0, true), rolling_at(10.0, 10.0, true)];
        let mut w = SlipWatch::default();
        w.update(2.0, &spinning, 0.0);
        let (_, spin) = w.update(2.03, &spinning, 0.0);
        assert!(spin > 0.9, "a hard spin counts after 25 ms: {spin}");
        assert_eq!(SlipWatch::default().update(3.0, &spinning[..2], 0.0), (0.0, 0.0), "a bike: no front pair");
    }

    #[test]
    fn the_lock_is_measured_on_the_front_wheels() {
        let lock = 50f32.to_radians();
        // Ackermann: the inner wheel turns more, the two average to the lock
        let at = |input: f32| {
            let a = input * lock;
            let mut w = [WheelObj::default(); 4];
            w[0].steer = a * 1.08;
            w[1].steer = a * 0.92;
            w
        };
        let mut m = LockMeter::default();
        assert_eq!(m.add(0.1, 5.0, &at(0.1)), None);
        assert_eq!(m.add(0.1, 5.0, &at(0.1)), None, "too little steering to measure");
        let mut got = None;
        for i in 0..40 {
            let input = if i % 10 < 5 { 0.6 } else { -0.4 };
            got = got.or(m.add(input, 8.0, &at(input)));
        }
        let d = got.expect("measured");
        assert!((d - 50.0).abs() < 0.01, "{d}");
        assert_eq!(m.add(0.6, 8.0, &at(0.6)), None, "once");
        assert!(m.positive_left());
        let mut flipped = LockMeter::default();
        let neg = |input: f32| at(input).map(|mut w| {
            w.steer = -w.steer;
            w
        });
        let d = (0..40).find_map(|_| flipped.add(-0.5, 5.0, &neg(-0.5))).expect("the other sign measures too");
        assert!((d - 50.0).abs() < 0.01 && flipped.seen.is_some_and(|(lo, _)| lo < 0.0) && !flipped.positive_left(), "{d}");
        let mut fast = LockMeter::default();
        assert!((0..40).all(|_| fast.add(0.5, 40.0, &at(0.5)).is_none()), "not at speed");
        let mut bike = LockMeter::default();
        assert!((0..40).all(|_| bike.add(0.5, 5.0, &at(0.5)[..2]).is_none()));
    }

    #[test]
    fn the_lookup_code_is_found_by_its_bytes() {
        let mut buf = vec![0u8; 64];
        buf[20..35].copy_from_slice(&LOOKUP);
        assert_eq!(find(&buf, &LOOKUP), Some(20));
        assert_eq!(find(&buf[..30], &LOOKUP), None);
    }

    #[test]
    fn a_wheel_object_decodes_and_is_bounded() {
        let mut head = vec![0u8; 0x20];
        head[0x14..0x18].copy_from_slice(&50.0f32.to_le_bytes());
        let mut slip = vec![0u8; 0x40];
        slip[0..4].copy_from_slice(&0.1f32.to_le_bytes());
        slip[4..8].copy_from_slice(&(-0.2f32).to_le_bytes());
        slip[0x34..0x38].copy_from_slice(&16.0f32.to_le_bytes());
        let mut meta = vec![0u8; 0x40];
        meta[0x38..0x3c].copy_from_slice(&0x10u32.to_le_bytes());
        let w = decode_wheel(&head, 2, &slip, &meta, 0.33).expect("decodes");
        assert_eq!((w.spin, w.side_slip, w.fwd_slip, w.fwd_speed, w.driven, w.contact), (50.0, 0.1, -0.2, 16.0, true, 2));
        assert!(decode_wheel(&head, 2, &slip, &meta, 7.0).is_err(), "a 7 m tyre is not a tyre");
        assert!(decode_wheel(&head, 99, &slip, &meta, 0.33).is_err());
    }
}
