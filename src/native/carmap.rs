//! The car map (0.15.6), from DriveLab's research (MIT licence, codefloe.com/eswrg1243124srg/DriveLab): the game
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

use super::{fieldmap, image, log, overlay, tick};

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

/// The front tyres for the force feedback (0.16.2): slip angle (radians, f32 bits), share on the ground (f32 bits),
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
    Some(crate::ffb::Tyres {
        slip: f32::from_bits(FRONT[0].load(Relaxed) as u32),
        ground: f32::from_bits(FRONT[1].load(Relaxed) as u32),
        lock: f32::from_bits(lock),
        spin: f32::from_bits(spin),
    })
}

/// The front tyres locking (braking) and spinning (driven), each 0..1, confirmed (0.17.1; f32 bits).
static FRONT_FEEL: [AtomicU32; 2] = [AtomicU32::new(0), AtomicU32::new(0)];

/// The game's pause flag (DriveLab: the byte the code at 0x4F7B6A0 tests, `cmp byte [rip+x], 0; setne al; ret`).
const PAUSE_RVA: usize = 0x4F7B6A0;
static PAUSE: AtomicUsize = AtomicUsize::new(0);

/// The game is paused (its menu, the map): false when the flag was not found.
pub fn paused() -> bool {
    let at = PAUSE.load(Relaxed);
    at != 0 && image::read(at, 1).is_some_and(|b| b[0] != 0)
}

/// The car's steering lock as measured on its front wheels (0.17.2), degrees (f32 bits; 0 = not yet), and what was
/// measured for each model this session (so getting back in a car knows it at once).
static LOCK: AtomicU32 = AtomicU32::new(0);
static LOCK_BY_MODEL: std::sync::Mutex<Vec<(u32, f32)>> = std::sync::Mutex::new(Vec::new());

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
}

impl LockMeter {
    /// One reading: `input` the steering sent (-1..1, positive right), the car's speed (m/s) and its wheels. Gives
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
        if self.samples.len() < 15 {
            return None;
        }
        self.done = true;
        self.samples.sort_by(f32::total_cmp);
        Some(self.samples[self.samples.len() / 2])
    }
}

/// The model of the car you are in (its name hash), 0 when not known (0.17.1).
static MODEL: AtomicU32 = AtomicU32::new(0);

pub fn current_model() -> u32 {
    MODEL.load(Relaxed)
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
    Some(crate::ffb::Tyres { slip, ground: on.len() as f32 / 2.0, ..Default::default() })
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
    /// The wheel's steering angle, radians, positive right (+0x12bc; 0 when unreadable).
    pub steer: f32,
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

/// The car's wheel objects, through the registry: the wheel part's owner checked, the list's count bounded.
pub fn wheel_ptrs(ent: usize) -> Result<Vec<usize>, String> {
    let handle = u32_at(ent + 0x9c).ok_or("handle unreadable")?;
    let (c, stride) = component(handle, SLOT_WHEELS)?;
    if stride != 0x400 {
        return Err(format!("wheel part size {stride:#x}, DriveLab's is 0x400"));
    }
    let raw = image::read(c, 0xA0).ok_or("wheel part unreadable")?;
    if (u64_in(&raw, 8) & !15) as usize != ent {
        return Err("the wheel part belongs to another object".into());
    }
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
        let slip = image::read(w + 0xB60, 0x40).ok_or("slip unreadable")?;
        let meta = image::read(w + 0x1160, 0x40).ok_or("wheel links unreadable")?;
        let radius = image::read(w + 0x1290, 4).map_or(f32::NAN, |b| f32_in(&b, 0));
        let steer = image::read(w + 0x12bc, 4).map(|b| f32_in(&b, 0)).filter(|a| a.is_finite() && a.abs() <= 1.6).unwrap_or(0.0);
        if u64_in(&meta, 0) as usize != ent || u64_in(&meta, 0x28) as usize != w {
            return Err(format!("wheel {i}: owner or self link differs"));
        }
        out.push(WheelObj { steer, ..decode_wheel(&head, contact, &slip, &meta, radius)? });
    }
    Ok(out)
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
    since: Option<Instant>,
    n: u32,
    errors: u32,
    last_error: String,
    side_slip: Vec<(f32, f32)>,
    fwd_slip: Vec<(f32, f32)>,
    airborne: Vec<u32>,
    driven: Vec<bool>,
    radius: Vec<f32>,
    rolling_vs_speed: (f64, u32),
    gear_seen: Option<(u32, u32, f32)>,
    last_read: Option<Instant>,
    /// Per wheel: the contact patch's forward speed / the car's speed, and the same against the yaw rate (sides).
    patch: Vec<(f64, u32)>,
    patch_series: Vec<Vec<f32>>,
    yaw_series: Vec<f32>,
    /// The car map's gearbox has been given to the gearbox (once per car), or given up on for this car.
    gearbox_checked: bool,
    gearbox_given_up: bool,
    /// Checks logged for this car: the first after 30 s, then every 5 minutes.
    reports: u32,
    /// The front tyres locking and spinning (0.17.1).
    slip_watch: SlipWatch,
    /// The steering lock, from the front wheels (0.17.2).
    lock_meter: LockMeter,
}

impl Probe {
    pub fn tick(&mut self, ent: usize, speed: f32) {
        if ent == 0 {
            if self.car != 0 {
                super::gearbox::set_mapped(0);
                MODEL.store(0, Relaxed);
                LOCK.store(0, Relaxed);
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
        if ent != self.car {
            *self = Probe { car: ent, since: Some(Instant::now()), ..Default::default() };
            clear_feel();
            LOCK.store(0, Relaxed);
            match model_of(ent) {
                Ok(h) => {
                    MODEL.store(h, Relaxed);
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
        // a reading every 16 ms: the force feedback uses the front tyres (0.16.2)
        if self.last_read.is_some_and(|t| t.elapsed() < Duration::from_millis(16)) {
            return;
        }
        self.last_read = Some(Instant::now());
        match wheels(ent) {
            Ok(w) => {
                if let Some(d) = self.lock_meter.add(f32::from_bits(tick::CTRL[0].load(Relaxed)), speed, &w) {
                    LOCK.store(d.to_bits(), Relaxed);
                    let model = MODEL.load(Relaxed);
                    if model != 0 {
                        if let Ok(mut m) = LOCK_BY_MODEL.lock() {
                            m.retain(|x| x.0 != model);
                            m.push((model, d));
                        }
                    }
                    log::line(format!("steering lock: {d:.1} deg, measured on the front wheels (used for 1:1 steering and the force feedback)"));
                }
                let brake = f32::from_bits(tick::CTRL[2].load(Relaxed));
                let (lock, spin) = self.slip_watch.update(now_ms() as f32 / 1000.0, &w, brake);
                FRONT_FEEL[0].store(lock.to_bits(), Relaxed);
                FRONT_FEEL[1].store(spin.to_bits(), Relaxed);
                if let Some(f) = front_of(&w) {
                    FRONT[0].store(f.slip.to_bits() as usize, Relaxed);
                    FRONT[1].store(f.ground.to_bits() as usize, Relaxed);
                    FRONT[2].store(now_ms().max(1), Relaxed);
                }
                self.n += 1;
                if self.side_slip.len() != w.len() {
                    self.side_slip = vec![(f32::INFINITY, f32::NEG_INFINITY); w.len()];
                    self.fwd_slip = vec![(f32::INFINITY, f32::NEG_INFINITY); w.len()];
                    self.airborne = vec![0; w.len()];
                }
                for (i, x) in w.iter().enumerate() {
                    self.side_slip[i] = (self.side_slip[i].0.min(x.side_slip), self.side_slip[i].1.max(x.side_slip));
                    self.fwd_slip[i] = (self.fwd_slip[i].0.min(x.fwd_slip), self.fwd_slip[i].1.max(x.fwd_slip));
                    if x.contact == 0 {
                        self.airborne[i] += 1;
                    }
                }
                self.driven = w.iter().map(|x| x.driven).collect();
                self.radius = w.iter().map(|x| x.radius).collect();
                // checks of the map: each wheel's contact patch moves with the car (wheelspin does not change that,
                // 0.15.6 compared the spin and read 2.0 mid-drift), and in a turn the outer side's patches move faster
                if speed.abs() > 5.0 {
                    if self.patch.len() != w.len() {
                        self.patch = vec![(0.0, 0); w.len()];
                        self.patch_series = vec![Vec::new(); w.len()];
                    }
                    for (i, x) in w.iter().enumerate() {
                        let r = x.fwd_speed / speed;
                        if r.is_finite() {
                            self.patch[i].0 += f64::from(r);
                            self.patch[i].1 += 1;
                            self.patch_series[i].push(r);
                        }
                    }
                    self.yaw_series.push(f32::from_bits(tick::TELEM[3].load(Relaxed)));
                    let r = w[w.len() - 1].spin * w[w.len() - 1].radius / speed;
                    if r.is_finite() {
                        self.rolling_vs_speed.0 += f64::from(r.abs());
                        self.rolling_vs_speed.1 += 1;
                    }
                }
            }
            Err(e) => {
                self.errors += 1;
                self.last_error = e;
                clear_feel();
            }
        }
        if let Ok(d) = drivetrain(ent) {
            self.gear_seen = Some((d.gear, d.gears, d.rpm));
        }
        // the player's gearbox from the car map (0.16.1); if the game never updates it, the old finder takes over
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
        let every = if self.reports == 0 { 30 } else { 300 };
        if self.since.is_some_and(|t| t.elapsed() >= Duration::from_secs(every)) {
            // in the order the game lists them (not yet known which is which)
            let per: Vec<String> = (0..self.side_slip.len())
                .map(|i| {
                    format!(
                        "w{i} side slip {:+.2}..{:+.2}, forward slip {:+.2}..{:+.2}, in the air {} readings",
                        self.side_slip[i].0,
                        self.side_slip[i].1,
                        self.fwd_slip[i].0,
                        self.fwd_slip[i].1,
                        self.airborne[i]
                    )
                })
                .collect();
            let roll = if self.rolling_vs_speed.1 > 0 { format!("{:.2}", self.rolling_vs_speed.0 / f64::from(self.rolling_vs_speed.1)) } else { "-".into() };
            let patch: Vec<String> = self
                .patch
                .iter()
                .zip(&self.patch_series)
                .enumerate()
                .map(|(i, ((sum, n), series))| {
                    let avg = if *n > 0 { sum / f64::from(*n) } else { f64::NAN };
                    format!("w{i} {avg:.2} (against yaw {:+.2})", fieldmap::corr(series, &self.yaw_series))
                })
                .collect();
            log::line(format!(
                "car map: contact patch speed / car speed (1.00 = the map is right; one yaw sign per side): {}",
                if patch.is_empty() { "no readings above 18 km/h".into() } else { patch.join(", ") }
            ));
            log::line(format!(
                "car map: {} readings, {} failed{}; last wheel's spin x radius / car speed {roll} (above 1 with wheelspin); {}{}",
                self.n,
                self.errors,
                if self.errors > 0 { format!(" (last: {})", self.last_error) } else { String::new() },
                per.join("; "),
                self.gear_seen.map_or(String::new(), |(g, n, r)| format!("; gear {g} of {n} at {r:.0} rpm"))
            ));
            if !self.lock_meter.done {
                let m = &self.lock_meter;
                log::line(match m.seen {
                    Some((lo, hi)) => format!(
                        "steering lock: not measured yet; {} readings with the wheel held still past a quarter turn, front wheels' angle / steering {lo:+.2}..{hi:+.2} rad ({:.0}..{:.0} deg at full steering), {} of 15 usable",
                        m.held,
                        lo.to_degrees(),
                        hi.to_degrees(),
                        m.samples.len()
                    ),
                    None => "steering lock: not measured yet (hold the wheel still past a quarter turn below 90 km/h for a moment)".to_string(),
                });
            }
            let (car, gearbox_checked, gearbox_given_up, reports) = (self.car, self.gearbox_checked, self.gearbox_given_up, self.reports + 1);
            let slip_watch = std::mem::take(&mut self.slip_watch);
            let lock_meter = std::mem::take(&mut self.lock_meter);
            *self = Probe { car, gearbox_checked, gearbox_given_up, reports, slip_watch, lock_meter, since: Some(Instant::now()), ..Default::default() };
        }
    }
}

fn clear_feel() {
    FRONT_FEEL[0].store(0, Relaxed);
    FRONT_FEEL[1].store(0, Relaxed);
}

/// "Map the wheel objects" (0.16.0): every field of each wheel object, every frame for 40 s, then what each follows.
pub static WHEEL_MAP_DONE: AtomicBool = AtomicBool::new(false);
static MAP_RUNNING: AtomicBool = AtomicBool::new(false);
static MAP_STOP: AtomicBool = AtomicBool::new(false);
/// Bytes read of each wheel object (DriveLab's last known field, the radius, is at +0x1290).
const OBJ_LEN: usize = 0x1300;
const MAP_SECONDS: u64 = 40;

pub fn stop_wheel_map() {
    MAP_STOP.store(true, Relaxed);
}

pub fn start_wheel_map() {
    if MAP_RUNNING.swap(true, Relaxed) {
        return;
    }
    MAP_STOP.store(false, Relaxed);
    let _ = std::thread::Builder::new().name("wheel-gearbox-wheel-map".into()).spawn(|| {
        image::background_thread();
        map_wheels();
        overlay::status(None);
        MAP_RUNNING.store(false, Relaxed);
        WHEEL_MAP_DONE.store(true, Relaxed);
    });
}

fn map_wheels() {
    let mut frames: Vec<Vec<Vec<f32>>> = Vec::new();
    let mut sig: Vec<fieldmap::Signals> = Vec::new();
    let mut car = 0usize;
    let mut last_v: Option<(Instant, f32)> = None;
    let mut accel = 0.0f32;
    let start = Instant::now();
    log::line("car map: mapping the wheel objects for 40 s (corners both ways, kerbs left and right, a launch, a hard stop)");
    while !MAP_STOP.load(Relaxed) && start.elapsed() < Duration::from_secs(MAP_SECONDS) {
        let left = MAP_SECONDS.saturating_sub(start.elapsed().as_secs());
        overlay::status(Some(format!("WHEEL MAP: corners both ways, kerbs left and right, a launch, a hard stop ({left} s)")));
        std::thread::sleep(Duration::from_millis(33));
        let ent = tick::vehicle_object() as usize;
        if ent == 0 {
            continue;
        }
        if car != 0 && ent != car {
            log::line("car map: another car; the wheel map keeps only the first car's frames");
            break;
        }
        car = ent;
        let Ok(ptrs) = wheel_ptrs(ent) else { continue };
        let rows: Option<Vec<Vec<f32>>> = ptrs
            .iter()
            .map(|p| image::read(*p, OBJ_LEN).map(|b| b.chunks_exact(4).map(|w| f32::from_le_bytes([w[0], w[1], w[2], w[3]])).collect()))
            .collect();
        let Some(rows) = rows else { continue };
        if frames.first().is_some_and(|f| f.len() != rows.len()) {
            continue;
        }
        let f = |i: usize| f32::from_bits(tick::TELEM[i].load(Relaxed));
        let v = tick::forward_speed();
        if let Some((t, lv)) = last_v {
            let dt = t.elapsed().as_secs_f32();
            if dt > 0.005 {
                accel += ((v - lv) / dt - accel) * 0.3;
            }
        }
        last_v = Some((Instant::now(), v));
        frames.push(rows);
        sig.push([v, f32::from_bits(tick::CTRL[0].load(Relaxed)), f(2), f(6), f(5), f(3), v * f(3), accel]);
    }
    log::line(format!("car map: wheel map: {} frames of {} wheels", frames.len(), frames.first().map_or(0, Vec::len)));
    if frames.len() < 60 {
        log::line("car map: too few frames to map (drive for the whole 40 s)");
        return;
    }
    for line in fieldmap::wheel_sections(&frames, &sig, OBJ_LEN / 4) {
        log::line(line);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
        let mut flipped = LockMeter::default();
        let neg = |input: f32| at(input).map(|mut w| {
            w.steer = -w.steer;
            w
        });
        let d = (0..40).find_map(|_| flipped.add(-0.5, 5.0, &neg(-0.5))).expect("the other sign measures too");
        assert!((d - 50.0).abs() < 0.01 && flipped.seen.is_some_and(|(lo, _)| lo < 0.0), "{d}");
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
