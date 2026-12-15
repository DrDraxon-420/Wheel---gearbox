//! The telemetry hunt (Experiments: "Hunt car telemetry"): looks for the car's own state that force feedback could
//! use (suspension travel, wheel loads, tyre slip, temperatures), which the scripts' natives do not offer.
//!
//! What 0.8.2's code dump showed (build 1.0.2.1): `GET_VEHICLE_STEERING_ANGLE` turns the vehicle's handle into its
//! object (game+0xd35050), takes the id at object+0x9c to a component (game+0x4ec2d10), and reads a value from that
//! component's table of keyed parameters by the same key the mod writes steering with (0x74D5E091). So the car keeps
//! a table of named values; steering is one of them, and the rest may be what force feedback needs.
//!
//! The hunt calls the same two game functions (on the game's script thread, as the native does), then copies the
//! vehicle object, the component and the table at four moments: parked, cruising straight, cornering and sliding.
//! Values that differ between the moments are logged by offset with the four readings, and the table's first bytes
//! raw, so its layout can be read. Nothing in the game is changed.
//!
//! 0.12 adds a fifth step: about 40 s of ordinary driving, sampled every frame. Four snapshots cannot tell suspension
//! travel from the thousands of other numbers that also differ between them; over hundreds of frames, a value that
//! moves with the car's cornering force, its braking and accelerating, its sideways slide or its bumps (correlation)
//! stands out. The best matches for each are logged with their range, for the force feedback to read later.

use std::sync::atomic::{AtomicBool, AtomicU8, Ordering::Relaxed};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use super::{image, log, overlay, tick};

/// Asked for by the input thread (the menu switch); the tick does the work.
pub static WANTED: AtomicBool = AtomicBool::new(false);
pub static DONE: AtomicBool = AtomicBool::new(false);
static RUNNING: AtomicBool = AtomicBool::new(false);
/// Which moments are captured (bits: parked, cruising, cornering, sliding).
static GOT: AtomicU8 = AtomicU8::new(0);

const ENTITY_FROM_HANDLE: usize = 0xd3_5050;
const ENTITY_FROM_HANDLE_BYTES: [u8; 6] = [0x56, 0x48, 0x83, 0xEC, 0x20, 0xE8];
const COMPONENT_BY_ID: usize = 0x4ec_2d10;
const COMPONENT_BY_ID_BYTES: [u8; 7] = [0x89, 0xC8, 0x25, 0x00, 0x00, 0x3E, 0x00];
/// The steering getter (it holds the steering key); its first call is the table lookup.
const STEER_GETTER: usize = 0x549_43e0;

const MOMENTS: [&str; 4] = ["parked", "cruising", "cornering", "sliding"];
/// The vehicle object is 0x100 bytes (0.9.2's dump: the next objects of its pool follow it); what the car's wheels
/// and suspension keep must be behind its pointers, so those are followed (one level, up to 24 regions).
const ENT_LEN: usize = 0x100;
const FOLLOW_LEN: usize = 0x800;
const FOLLOW_MAX: usize = 56;
/// Second level: pointers inside the first level's regions, at most this many from each.
const FOLLOW_PER_REGION: usize = 6;
const COMP_LEN: usize = 0x400;
const TABLE_LEN: usize = 0x1000;

struct Snap {
    /// The regions behind the object's and the component's pointers, in the order of [`FOLLOWED`].
    follow: Vec<Vec<u8>>,
    ent: Vec<u8>,
    comp: Vec<u8>,
    table: Vec<u8>,
    motion: [f32; 4],
}

static SNAPS: Mutex<Vec<(usize, Snap)>> = Mutex::new(Vec::new());
static PTRS: Mutex<(usize, usize, usize, u32)> = Mutex::new((0, 0, 0, 0));
/// The pointers followed, fixed at the first moment so later moments read the same places: (name, address).
static FOLLOWED: Mutex<Vec<(String, usize)>> = Mutex::new(Vec::new());

/// The correlation step: the signals each candidate value is compared with.
/// 0.12.3 adds steering (the front wheels are the ones that follow it), speed (wheel spin) and yaw rate.
const SIGNALS: [&str; 7] = [
    "cornering force (forward speed x yaw)",
    "braking/accelerating",
    "sideways slide",
    "bumps (vertical speed)",
    "steering (the wheel's angle)",
    "speed",
    "yaw rate",
];
const NS: usize = SIGNALS.len();
/// Frames of driving to sample (counted only while moving on the ground), and the time it may take.
const CORR_SAMPLES: u32 = 1200;
const CORR_SECONDS: u64 = 90;
pub static CORR_WANTED: AtomicBool = AtomicBool::new(false);

struct Corr {
    /// (name, address, bytes) of each region read, and whether it has gone (a read failed: freed or moved by the game;
    /// it is left out from then on, and of the results).
    regions: Vec<(String, usize, usize)>,
    gone: Vec<bool>,
    /// Frames each region was read in (they differ once one has gone).
    frames: Vec<u32>,
    buf: Vec<u8>,
    vehicle: [u64; 2],
    n: u32,
    sx: Vec<f64>,
    sxx: Vec<f64>,
    sxy: [Vec<f64>; NS],
    lo: Vec<f32>,
    hi: Vec<f32>,
    sy: [f64; NS],
    syy: [f64; NS],
    last: Option<(f32, Instant)>,
    accel: f32,
}

static CORR: Mutex<Option<Corr>> = Mutex::new(None);

/// Running sums for one correlation (x against y).
#[derive(Clone, Copy, Default)]
struct Acc {
    n: f64,
    sx: f64,
    sy: f64,
    sxx: f64,
    syy: f64,
    sxy: f64,
}

impl Acc {
    fn add(&mut self, x: f32, y: f32) {
        let (x, y) = (f64::from(x), f64::from(y));
        self.n += 1.0;
        self.sx += x;
        self.sy += y;
        self.sxx += x * x;
        self.syy += y * y;
        self.sxy += x * y;
    }
    fn r(&self) -> f64 {
        if self.n < 2.0 {
            return 0.0;
        }
        let vx = self.sxx / self.n - (self.sx / self.n).powi(2);
        let vy = self.syy / self.n - (self.sy / self.n).powi(2);
        let cov = self.sxy / self.n - (self.sx / self.n) * (self.sy / self.n);
        let r = cov / (vx * vy).sqrt();
        if r.is_finite() { r } else { 0.0 }
    }
}

/// The car's parts (0.12.7): a block of matrices every 0xd0 bytes whose first ones are copies of the body's (the
/// skeleton: each part's place and turn in the world). Each part's place relative to the body is worked out every
/// frame: a wheel sits near a corner, its height against the body is its suspension travel, and a front wheel turns
/// with the steering.
const PART_STRIDE: usize = 0xd0;
const PART_FIRST: usize = 0x40;
/// Read this far into the skeleton (about 60 parts; 0.12.7 read 0x800, 9 parts, and stopped short of the wheels:
/// its parts were the body, the steering wheel inside and something on the boot). Shortened if not all readable.
const PARTS_LEN: usize = 0x3000;

#[derive(Clone, Copy, Default)]
struct Part {
    pos_sum: [f64; 3],
    lo: [f32; 3],
    hi: [f32; 3],
    turn_lo: f32,
    turn_hi: f32,
    /// spin: change of the part's angle about its own axle (its up row against the body's), degrees a frame, against
    /// speed (a rolling wheel spins with it)
    spin_last: Option<f32>,
    spin_speed: Acc,
    spin_max: f32,
    /// turn against steering; height against roll, pitch and vertical speed
    turn_steer: Acc,
    z_roll: Acc,
    z_pitch: Acc,
    z_up: Acc,
}

struct Parts {
    name: String,
    at: usize,
    parts: Vec<Part>,
    n: u32,
    buf: Vec<u8>,
}

static PARTS: Mutex<Option<Parts>> = Mutex::new(None);

fn f32s(b: &[u8], off: usize) -> Option<[f32; 3]> {
    let g = |o: usize| b.get(o..o + 4).map(|w| f32::from_le_bytes([w[0], w[1], w[2], w[3]]));
    Some([g(off)?, g(off + 4)?, g(off + 8)?])
}

fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

/// Whether the 4x4 matrix at `off` in `b` is the body's (the first 12 floats within a hair).
fn same_matrix(b: &[u8], off: usize, body: &[u8]) -> bool {
    (0..12).all(|i| {
        let x = f32s(b, off + i * 4).map(|v| v[0]);
        let y = f32s(body, i * 4).map(|v| v[0]);
        matches!((x, y), (Some(x), Some(y)) if x.is_finite() && (x - y).abs() < 1e-3)
    })
}

/// Finds the skeleton among the regions the moments followed: the first whose matrices at +0x40 and +0x110 are both
/// the body's (the vehicle object's own matrix at +0x40).
fn find_parts(ent: usize, regions: &[(String, usize)]) -> Option<Parts> {
    let body = image::read(ent + 0x40, 0x40)?;
    for (name, at) in regions {
        let Some(b) = image::read(*at, 0x200) else { continue };
        if same_matrix(&b, PART_FIRST, &body) && same_matrix(&b, PART_FIRST + PART_STRIDE, &body) {
            let len = [PARTS_LEN, 0x2000, 0x1000, 0x800].into_iter().find(|&l| image::read(*at, l).is_some()).unwrap_or(0x200);
            let count = (len - PART_FIRST) / PART_STRIDE;
            let fresh = Part { lo: [f32::INFINITY; 3], hi: [f32::NEG_INFINITY; 3], turn_lo: f32::INFINITY, turn_hi: f32::NEG_INFINITY, ..Part::default() };
            return Some(Parts { name: name.clone(), at: *at, parts: vec![fresh; count], n: 0, buf: vec![0; len] });
        }
    }
    None
}

/// One frame of the parts: each one's place relative to the body (x right, y forward, z up, metres) and its turn
/// against the body (degrees, left +).
fn parts_sample(steer: f32, roll: f32, pitch: f32, up: f32, speed: f32) {
    let Ok(mut guard) = PARTS.lock() else { return };
    let Some(p) = guard.as_mut() else { return };
    if !image::safe_read(p.at, &mut p.buf) {
        return;
    }
    let b = &p.buf;
    let (Some(r0), Some(f0), Some(u0), Some(o0)) = (f32s(b, PART_FIRST), f32s(b, PART_FIRST + 0x10), f32s(b, PART_FIRST + 0x20), f32s(b, PART_FIRST + 0x30)) else {
        return;
    };
    for (i, part) in p.parts.iter_mut().enumerate() {
        let off = PART_FIRST + i * PART_STRIDE;
        let (Some(f), Some(u), Some(o)) = (f32s(b, off + 0x10), f32s(b, off + 0x20), f32s(b, off + 0x30)) else { continue };
        let d = [o[0] - o0[0], o[1] - o0[1], o[2] - o0[2]];
        let local = [dot(d, r0), dot(d, f0), dot(d, u0)];
        let turn = (-dot(f, r0)).atan2(dot(f, f0)).to_degrees();
        if !local.iter().all(|v| v.is_finite() && v.abs() < 20.0) || !turn.is_finite() {
            continue;
        }
        for k in 0..3 {
            part.pos_sum[k] += f64::from(local[k]);
            part.lo[k] = part.lo[k].min(local[k]);
            part.hi[k] = part.hi[k].max(local[k]);
        }
        let pitch_angle = dot(u, f0).atan2(dot(u, u0)).to_degrees();
        if let Some(last) = part.spin_last {
            let mut d = pitch_angle - last;
            if d > 180.0 {
                d -= 360.0;
            } else if d < -180.0 {
                d += 360.0;
            }
            part.spin_speed.add(d.abs(), speed.abs());
            part.spin_max = part.spin_max.max(d.abs());
        }
        part.spin_last = Some(pitch_angle);
        part.turn_lo = part.turn_lo.min(turn);
        part.turn_hi = part.turn_hi.max(turn);
        part.turn_steer.add(turn, steer);
        part.z_roll.add(local[2], roll);
        part.z_pitch.add(local[2], pitch);
        part.z_up.add(local[2], up);
    }
    p.n += 1;
}

fn parts_report() {
    let Some(p) = PARTS.lock().ok().and_then(|mut g| g.take()) else {
        log::line("telemetry: car parts: no block of part matrices found (none started with two copies of the body's)");
        return;
    };
    log::line(format!(
        "telemetry: car parts at {} (a matrix every {PART_STRIDE:#x} bytes), {} frames; place from the body's centre in metres (right, forward, up)",
        p.name, p.n
    ));
    if p.n < 30 {
        return;
    }
    let n = f64::from(p.n);
    let mut resting = 0;
    for (i, part) in p.parts.iter().enumerate() {
        if part.turn_steer.n < 30.0 {
            continue;
        }
        let m = |k: usize| part.pos_sum[k] / part.turn_steer.n;
        let travel_cm = (part.hi[2] - part.lo[2]) * 100.0;
        let still = (0..3).all(|k| m(k).abs() < 0.01) && travel_cm < 0.1 && part.spin_max < 0.1;
        if still {
            resting += 1;
            continue;
        }
        log::line(format!(
            "telemetry:   part {i} (+{:#x}): at ({:+.2}, {:+.2}, {:+.2}); moves up/down {travel_cm:.1} cm; turns {:+.1} to {:+.1} deg; turn follows steering r {:+.2}; height follows roll r {:+.2}, pitch r {:+.2}, bumps r {:+.2}; spins up to {:.0} deg a frame, spin follows speed r {:+.2}",
            PART_FIRST + i * PART_STRIDE,
            m(0),
            m(1),
            m(2),
            part.turn_lo,
            part.turn_hi,
            part.turn_steer.r(),
            part.z_roll.r(),
            part.z_pitch.r(),
            part.z_up.r(),
            part.spin_max,
            part.spin_speed.r()
        ));
    }
    let _ = n;
    if resting > 0 {
        log::line(format!("telemetry:   ({resting} more parts sit at the body's centre and never moved: not listed)"));
    }
}

/// One frame of the correlation step (the tick, on the game's thread).
fn corr_sample(veh: [u64; 2]) {
    let f = |i: usize| f32::from_bits(tick::TELEM[i].load(Relaxed));
    let (fwd, side, up, yaw, air) = (f(0), f(1), f(2), f(3), f(4));
    let Ok(mut guard) = CORR.lock() else { return };
    if guard.is_none() {
        // The regions: the vehicle object, its component, and every region the moments followed.
        let (ent, comp, _, _) = PTRS.lock().map(|p| *p).unwrap_or_default();
        let mut regions = vec![("vehicle".to_string(), ent, ENT_LEN), ("component".to_string(), comp, COMP_LEN)];
        if let Ok(fl) = FOLLOWED.lock() {
            regions.extend(fl.iter().map(|(n, a)| (n.clone(), *a, FOLLOW_LEN)));
        }
        // Every read goes through Windows' safe copy: a block the game frees mid-drive fails the read instead of
        // crashing the game (0.12.0 crashed at 19%), and nothing is asked of VirtualQuery (0.12.0 stalled 169 ms).
        regions.retain(|r| r.1 != 0);
        let count: usize = regions.iter().map(|r| r.2 / 4).sum();
        let n = regions.len();
        let longest = regions.iter().map(|r| r.2).max().unwrap_or(0);
        *guard = Some(Corr {
            regions,
            gone: vec![false; n],
            frames: vec![0; n],
            buf: vec![0; longest],
            vehicle: veh,
            n: 0,
            sx: vec![0.0; count],
            sxx: vec![0.0; count],
            sxy: std::array::from_fn(|_| vec![0.0; count]),
            lo: vec![f32::INFINITY; count],
            hi: vec![f32::NEG_INFINITY; count],
            sy: [0.0; NS],
            syy: [0.0; NS],
            last: None,
            accel: 0.0,
        });
    }
    let Some(c) = guard.as_mut() else { return };
    if c.vehicle != veh {
        return;
    }
    let now = Instant::now();
    if let Some((f0, t0)) = c.last {
        let dt = now.duration_since(t0).as_secs_f32();
        if dt > 0.002 {
            c.accel += ((fwd - f0) / dt - c.accel) * 0.3;
        }
    }
    c.last = Some((fwd, now));
    if fwd.abs() < 3.0 || air > 0.5 {
        return;
    }
    let steer = f32::from_bits(tick::SENT_STEER.load(Relaxed));
    parts_sample(steer, f(6), f(5), up, fwd);
    let y = [fwd * yaw, c.accel, side, up, steer, fwd, yaw];
    let mut i = 0usize;
    for (r, (_, at, len)) in c.regions.iter().enumerate() {
        let (at, len) = (*at, *len);
        if c.gone[r] || !image::safe_read(at, &mut c.buf[..len]) {
            c.gone[r] = true;
            i += len / 4;
            continue;
        }
        c.frames[r] += 1;
        for off in (0..len).step_by(4) {
            let w = &c.buf[off..off + 4];
            let v = f32::from_le_bytes([w[0], w[1], w[2], w[3]]);
            let v = if v.is_finite() && v.abs() < 1e5 { v } else { 0.0 };
            let x = f64::from(v);
            c.sx[i] += x;
            c.sxx[i] += x * x;
            for k in 0..NS {
                c.sxy[k][i] += x * f64::from(y[k]);
            }
            c.lo[i] = c.lo[i].min(v);
            c.hi[i] = c.hi[i].max(v);
            i += 1;
        }
    }
    for k in 0..NS {
        c.sy[k] += f64::from(y[k]);
        c.syy[k] += f64::from(y[k]) * f64::from(y[k]);
    }
    c.n += 1;
}

fn corr_samples() -> u32 {
    CORR.lock().ok().and_then(|g| g.as_ref().map(|c| c.n)).unwrap_or(0)
}

/// The best matches for each signal, as log lines.
fn corr_report() {
    let Some(c) = CORR.lock().ok().and_then(|mut g| g.take()) else {
        log::line("telemetry: driving step: nothing sampled");
        return;
    };
    let n = f64::from(c.n);
    log::line(format!("telemetry: driving step: {} frames sampled over {} regions", c.n, c.regions.len()));
    if c.n < 60 {
        return;
    }
    // Where each value lives, by index; values of a region that went away mid-drive are left out (their sums stop
    // short of the others').
    let mut names = Vec::new();
    let mut whole = Vec::new();
    let mut inputs = Vec::new();
    for (r, (name, _, len)) in c.regions.iter().enumerate() {
        for off in (0..*len).step_by(4) {
            names.push(format!("{name}+{off:#x}"));
            whole.push(c.frames[r] == c.n);
            // The input table and its sources hold the mod's own steering and pedals: matches there are no news.
            inputs.push(name.starts_with("component->0x20") || name.starts_with("component->0x60"));
        }
    }
    let gone = c.gone.iter().filter(|g| **g).count();
    if gone > 0 {
        log::line(format!("telemetry:   {gone} region(s) went away during the drive (freed or moved by the game) and are left out"));
    }
    for k in 0..NS {
        let vy = c.syy[k] / n - (c.sy[k] / n).powi(2);
        if vy <= 1e-9 {
            log::line(format!("telemetry:   {}: the car never did this", SIGNALS[k]));
            continue;
        }
        let mut best: Vec<(f64, usize)> = (0..c.sx.len())
            .filter(|&i| whole[i] && !inputs[i])
            .filter_map(|i| {
                let vx = c.sxx[i] / n - (c.sx[i] / n).powi(2);
                // A value that barely moves, or moves by a whole lot (a counter, an address), is not a measurement.
                let span = c.hi[i] - c.lo[i];
                if vx <= 1e-10 || !(1e-4..1e4).contains(&span) {
                    return None;
                }
                let cov = c.sxy[k][i] / n - (c.sx[i] / n) * (c.sy[k] / n);
                let r = cov / (vx * vy).sqrt();
                r.is_finite().then_some((r, i))
            })
            .collect();
        best.sort_by(|a, b| b.0.abs().total_cmp(&a.0.abs()));
        let lines: Vec<String> = best
            .iter()
            .take(12)
            .filter(|(r, _)| r.abs() >= 0.5)
            .map(|(r, i)| format!("{} r {:+.2} ({:.3} to {:.3})", names[*i], r, c.lo[*i], c.hi[*i]))
            .collect();
        if lines.is_empty() {
            log::line(format!("telemetry:   {}: no value follows it closely (best |r| under 0.5)", SIGNALS[k]));
        } else {
            log::line(format!("telemetry:   {}: {}", SIGNALS[k], lines.join("; ")));
        }
        // In the listed objects (maybe the wheels) on their own, so the body's many copies cannot crowd them out.
        let listed: Vec<String> = best
            .iter()
            .filter(|(r, i)| names[*i].contains('[') && r.abs() >= 0.3)
            .take(8)
            .map(|(r, i)| format!("{} r {:+.2} ({:.3} to {:.3})", names[*i], r, c.lo[*i], c.hi[*i]))
            .collect();
        if !listed.is_empty() {
            log::line(format!("telemetry:     in the listed objects: {}", listed.join("; ")));
        }
    }
}

/// Heap-looking pointers in `bytes` (8-aligned), not into the game image, readable for `FOLLOW_LEN`.
fn pointers(name: &str, bytes: &[u8], out: &mut Vec<(String, usize)>) {
    pointers_max(name, bytes, out, usize::MAX);
}

fn pointers_max(name: &str, bytes: &[u8], out: &mut Vec<(String, usize)>, max: usize) {
    let before = out.len();
    for off in (0..bytes.len().saturating_sub(7)).step_by(8) {
        let p = u64::from_le_bytes(bytes[off..off + 8].try_into().unwrap_or([0; 8])) as usize;
        if !(0x1_0000_0000..0x7FF0_0000_0000).contains(&p) || p % 8 != 0 || image::in_game(p as u64) {
            continue;
        }
        if out.len() >= FOLLOW_MAX || out.len() - before >= max || out.iter().any(|(_, q)| *q == p) {
            continue;
        }
        if image::read(p, FOLLOW_LEN).is_some() {
            out.push((format!("{name}->{off:#x}"), p));
        }
    }
}

/// A heap pointer (not into the game image), 8-aligned.
fn heap_ptr(p: usize) -> bool {
    (0x1_0000_0000..0x7FF0_0000_0000).contains(&p) && p % 8 == 0 && !image::in_game(p as u64)
}

/// Lists of objects in `bytes`: 4 to 8 pointers in a row to different objects of one type (the same first word, a
/// pointer into the game's code: its vtable). A car keeps its wheels like that.
fn object_lists(bytes: &[u8]) -> Vec<(usize, Vec<usize>, u64)> {
    let word = |o: usize| bytes.get(o..o + 8).map(|w| u64::from_le_bytes(w.try_into().unwrap_or([0; 8])) as usize);
    let vtable = |p: usize| image::read(p, 8).map(|b| u64::from_le_bytes(b.try_into().unwrap_or([0; 8]))).filter(|v| image::in_game(*v));
    let mut out = Vec::new();
    let mut off = 0;
    while off + 8 <= bytes.len() {
        let Some(first) = word(off).filter(|p| heap_ptr(*p)) else {
            off += 8;
            continue;
        };
        let Some(vt) = vtable(first) else {
            off += 8;
            continue;
        };
        let mut objs = vec![first];
        let mut o = off + 8;
        while objs.len() < 8 {
            match word(o) {
                Some(p) if heap_ptr(p) && !objs.contains(&p) && vtable(p) == Some(vt) => objs.push(p),
                _ => break,
            }
            o += 8;
        }
        if objs.len() >= 4 {
            out.push((off, objs.clone(), vt));
            off = o;
        } else {
            off += 8;
        }
    }
    out
}

fn code_is(at: usize, want: &[u8]) -> bool {
    image::read(image::base() + at, want.len()).is_some_and(|b| b == want)
}

/// Starts a hunt (from the input thread).
pub fn start() {
    if RUNNING.swap(true, Relaxed) {
        return;
    }
    if !code_is(ENTITY_FROM_HANDLE, &ENTITY_FROM_HANDLE_BYTES) || !code_is(COMPONENT_BY_ID, &COMPONENT_BY_ID_BYTES) {
        log::line("telemetry: the game's functions are not where build 1.0.2.1 has them; not started");
        overlay::message("telemetry hunt: game code differs, not started", 5.0);
        RUNNING.store(false, Relaxed);
        DONE.store(true, Relaxed);
        return;
    }
    GOT.store(0, Relaxed);
    if let Ok(mut s) = SNAPS.lock() {
        s.clear();
    }
    if let Ok(mut f) = FOLLOWED.lock() {
        f.clear();
    }
    DONE.store(false, Relaxed);
    STOPPED.store(false, Relaxed);
    WANTED.store(true, Relaxed);
    log::line("telemetry: started. Park for a moment, cruise straight, corner, then slide");
    let _ = std::thread::Builder::new().name("wheel-gearbox-telemetry".into()).spawn(|| {
        let started = Instant::now();
        while WANTED.load(Relaxed) && GOT.load(Relaxed) != 0b1111 && started.elapsed() < Duration::from_secs(240) {
            let got = GOT.load(Relaxed);
            let next = (0..4).find(|i| got & (1 << i) == 0).unwrap_or(0);
            let what = ["park the car for a second", "cruise straight above 30 km/h", "take a steady corner", "slide the car"][next];
            overlay::status(Some(format!("TELEMETRY {}/4: {what}", got.count_ones() + 1)));
            std::thread::sleep(Duration::from_millis(250));
        }
        let moments_done = GOT.load(Relaxed) == 0b1111;
        WANTED.store(false, Relaxed);
        overlay::status(None);
        report();
        if moments_done && RUNNING.load(Relaxed) {
            if let Ok(mut c) = CORR.lock() {
                *c = None;
            }
            log::line("telemetry: driving step: drive normally for a while (brake hard, corner both ways, hit some bumps)");
            let (ent, _, _, _) = PTRS.lock().map(|p| *p).unwrap_or_default();
            let regions = FOLLOWED.lock().map(|f| f.clone()).unwrap_or_default();
            if let Ok(mut parts) = PARTS.lock() {
                *parts = find_parts(ent, &regions);
            }
            CORR_WANTED.store(true, Relaxed);
            let begun = Instant::now();
            while !STOPPED.load(Relaxed) && corr_samples() < CORR_SAMPLES && begun.elapsed() < Duration::from_secs(CORR_SECONDS) {
                let done = corr_samples() * 100 / CORR_SAMPLES;
                overlay::status(Some(format!("TELEMETRY 5/5: drive normally, brake, corner, bumps ({done}%)")));
                std::thread::sleep(Duration::from_millis(250));
            }
            CORR_WANTED.store(false, Relaxed);
            overlay::status(None);
            corr_report();
            parts_report();
        }
        overlay::message("telemetry hunt done: send wheel-gearbox.log", 8.0);
        RUNNING.store(false, Relaxed);
        DONE.store(true, Relaxed);
    });
}

pub fn stop() {
    WANTED.store(false, Relaxed);
    STOPPED.store(true, Relaxed);
}

/// Switched off by hand: the driving step ends too.
static STOPPED: AtomicBool = AtomicBool::new(false);

static CHECKED: AtomicU8 = AtomicU8::new(0);

/// The player's vehicle object, its keyed-value component and that component's table, reached the way the
/// steering native reaches them (two game functions, checked once). None if the code differs or a step finds none.
///
/// # Safety
/// On a game script thread, inside the game's update (as natives run).
pub unsafe fn locate(veh: [u64; 2]) -> Option<(usize, usize, usize)> {
    match CHECKED.load(Relaxed) {
        0 => {
            let ok = code_is(ENTITY_FROM_HANDLE, &ENTITY_FROM_HANDLE_BYTES) && code_is(COMPONENT_BY_ID, &COMPONENT_BY_ID_BYTES);
            CHECKED.store(if ok { 1 } else { 2 }, Relaxed);
            if !ok {
                return None;
            }
        }
        2 => return None,
        _ => {}
    }
    if veh == [0, 0] {
        return None;
    }
    let base = image::base();
    // SAFETY: the game's own functions, checked above, called as the steering native calls them: the first takes a
    // pointer to the 16-byte handle and returns the object (or null), the second takes the object's id.
    unsafe {
        let from_handle: unsafe extern "C" fn(*const [u64; 2]) -> usize = std::mem::transmute(base + ENTITY_FROM_HANDLE);
        let by_id: unsafe extern "C" fn(u32) -> usize = std::mem::transmute(base + COMPONENT_BY_ID);
        let handle = veh;
        let ent = from_handle(&handle);
        if ent == 0 {
            return None;
        }
        let id = image::read(ent + 0x9c, 4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]))?;
        let comp = by_id(id);
        if comp == 0 {
            return None;
        }
        let table = image::read(comp + 0x20, 8).map_or(0, |b| u64::from_le_bytes(b.try_into().unwrap_or([0; 8])) as usize);
        Some((ent, comp, table))
    }
}

/// On the game's script thread, every tick while driving: captures a moment when the car is in one.
///
/// # Safety
/// On a game script thread, inside the game's update (as natives run).
pub unsafe fn on_tick(veh: [u64; 2]) {
    if CORR_WANTED.load(Relaxed) {
        corr_sample(veh);
        return;
    }
    if !WANTED.load(Relaxed) {
        return;
    }
    let f = |i: usize| f32::from_bits(tick::TELEM[i].load(Relaxed));
    let (fwd, side, yaw, air) = (f(0), f(1), f(3), f(4));
    let got = GOT.load(Relaxed);
    let moment = if fwd.abs() < 0.2 && side.abs() < 0.2 && got & 1 == 0 {
        0
    } else if fwd > 8.5 && yaw.abs() < 0.06 && side.abs() < 0.4 && got & 2 == 0 {
        1
    } else if fwd > 6.0 && yaw.abs() > 0.45 && side.abs() < 1.2 && got & 4 == 0 {
        2
    } else if side.abs() > 3.0 && got & 8 == 0 {
        3
    } else {
        return;
    };
    // SAFETY: the caller's promise.
    let Some((ent, comp, _)) = (unsafe { locate(veh) }) else { return };
    let count = image::read(comp + 0x1c, 4).map_or(0, |b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]));
    let table = image::read(comp + 0x20, 8).map_or(0, |b| u64::from_le_bytes(b.try_into().unwrap_or([0; 8])) as usize);
    let grab = |at: usize, len: usize| if at == 0 { Vec::new() } else { image::read(at, len).unwrap_or_default() };
    let ent_bytes = grab(ent, ENT_LEN);
    let comp_bytes = grab(comp, COMP_LEN);
    let followed = match FOLLOWED.lock() {
        Ok(mut f) => {
            if f.is_empty() {
                pointers("vehicle", &ent_bytes, &mut f);
                pointers("component", &comp_bytes[..comp_bytes.len().min(0x80)], &mut f);
                // one level deeper: what the first regions point at (wheels and suspension sit further in)
                let first: Vec<(String, usize)> = f.clone();
                for (name, at) in first {
                    if let Some(bytes) = image::read(at, 0x200) {
                        pointers_max(&name, &bytes, &mut f, FOLLOW_PER_REGION);
                    }
                }
                // 0.12.6: lists of same-type objects (how a car keeps its wheels), in every region so far and one
                // step past each (the plain following stops at 56 regions and two steps). Their objects are added on
                // top, up to 24, named with their place in the list.
                let mut places: Vec<(String, usize)> = f.clone();
                for (name, at) in f.clone() {
                    if let Some(bytes) = image::read(at, 0x400) {
                        let mut deeper = Vec::new();
                        pointers_max(&name, &bytes, &mut deeper, 8);
                        places.extend(deeper);
                    }
                }
                let base = image::base() as u64;
                let mut added = 0;
                let mut lists = 0;
                'scan: for (name, at) in places {
                    let Some(bytes) = image::read(at, FOLLOW_LEN) else { continue };
                    for (off, objs, vt) in object_lists(&bytes) {
                        log::line(format!(
                            "telemetry: list of {} objects of one type (game+{:#x}) at {name}+{off:#x}: maybe the wheels",
                            objs.len(),
                            vt.wrapping_sub(base)
                        ));
                        for (i, p) in objs.iter().enumerate() {
                            if added < 24 && !f.iter().any(|q| q.1 == *p) {
                                f.push((format!("{name}+{off:#x}[{i}]"), *p));
                                added += 1;
                            }
                        }
                        lists += 1;
                        if lists >= 4 || added >= 24 {
                            break 'scan;
                        }
                    }
                }
                if lists == 0 {
                    log::line("telemetry: no list of same-type objects found (no wheel list within reach)");
                }
            }
            f.clone()
        }
        Err(_) => Vec::new(),
    };
    let follow = followed.iter().map(|(_, p)| grab(*p, FOLLOW_LEN)).collect();
    let snap = Snap { follow, ent: ent_bytes, comp: comp_bytes, table: grab(table, TABLE_LEN), motion: [fwd, side, yaw, air] };
    if let Ok(mut p) = PTRS.lock() {
        *p = (ent, comp, table, count);
    }
    if let Ok(mut s) = SNAPS.lock() {
        s.push((moment, snap));
    }
    GOT.fetch_or(1 << moment, Relaxed);
}

fn f32_at(b: &[u8], off: usize) -> Option<f32> {
    b.get(off..off + 4).map(|w| f32::from_le_bytes([w[0], w[1], w[2], w[3]]))
}

/// Offsets whose float differs between the moments (all plausible numbers), as log lines.
fn changes(name: &str, regions: &[(usize, &[u8])], limit: usize) -> Vec<String> {
    let len = regions.iter().map(|r| r.1.len()).min().unwrap_or(0);
    let mut out = Vec::new();
    for off in (0..len).step_by(4) {
        let vals: Vec<f32> = regions.iter().filter_map(|r| f32_at(r.1, off)).collect();
        // plausible numbers, not world coordinates (hundreds to thousands of metres)
        if vals.len() != regions.len() || !vals.iter().all(|v| v.is_finite() && v.abs() < 400.0 && (*v == 0.0 || v.abs() > 1e-6)) {
            continue;
        }
        let lo = vals.iter().copied().fold(f32::MAX, f32::min);
        let hi = vals.iter().copied().fold(f32::MIN, f32::max);
        if hi - lo < 1e-4 {
            continue;
        }
        let row = regions.iter().zip(&vals).map(|((m, _), v)| format!("{} {v:.4}", MOMENTS[*m])).collect::<Vec<_>>().join("  ");
        out.push(format!("telemetry: {name}+{off:#x}: {row}"));
        if out.len() >= limit {
            out.push(format!("telemetry: {name}: more changed values not listed"));
            break;
        }
    }
    out
}

fn report() {
    let snaps = SNAPS.lock().map(|s| s.iter().map(|(m, s)| (*m, Snap { follow: s.follow.clone(), ent: s.ent.clone(), comp: s.comp.clone(), table: s.table.clone(), motion: s.motion })).collect::<Vec<_>>()).unwrap_or_default();
    let (ent, comp, table, count) = PTRS.lock().map(|p| *p).unwrap_or_default();
    if snaps.is_empty() {
        log::line("telemetry: nothing captured (the car never got into one of the moments)");
        return;
    }
    log::line(format!("telemetry: vehicle object {ent:#x}, component {comp:#x}, its table {table:#x} with {count} entries; moments captured: {}", snaps.len()));
    for (m, s) in &snaps {
        log::line(format!("telemetry:   {}: forward {:+.1} m/s, sideways {:+.1}, yaw {:+.2} rad/s", MOMENTS[*m], s.motion[0], s.motion[1], s.motion[2]));
    }
    let hex = |b: &[u8]| b.iter().map(|x| format!("{x:02x}")).collect::<Vec<_>>().join(" ");
    if let Some((_, s)) = snaps.first() {
        log::line(format!("telemetry: component's first 0x60 bytes: {}", hex(&s.comp[..s.comp.len().min(0x60)])));
        log::line(format!("telemetry: table's first 0x100 bytes: {}", hex(&s.table[..s.table.len().min(0x100)])));
    }
    if let Some(code) = image::read(image::base() + STEER_GETTER, 0x60) {
        log::line(format!("telemetry: steering getter at game+{STEER_GETTER:#x}: {}", hex(&code)));
    }
    let take = |f: fn(&Snap) -> &[u8]| snaps.iter().map(|(m, s)| (*m, f(s))).collect::<Vec<_>>();
    for line in changes("table", &take(|s| &s.table), 40)
        .into_iter()
        .chain(changes("component", &take(|s| &s.comp[..s.comp.len().min(0x100)]), 40))
        .chain(changes("vehicle", &take(|s| &s.ent), 60))
    {
        log::line(line);
    }
    // Behind the pointers: where the wheels, suspension and tyres should be.
    let followed = FOLLOWED.lock().map(|f| f.clone()).unwrap_or_default();
    log::line(format!("telemetry: following {} pointer(s) from the vehicle object and the component", followed.len()));
    for (i, (name, addr)) in followed.iter().enumerate() {
        let regions: Vec<(usize, &[u8])> = snaps.iter().filter_map(|(m, s)| s.follow.get(i).map(|b| (*m, b.as_slice()))).collect();
        let lines = changes(name, &regions, 40);
        if lines.is_empty() {
            continue;
        }
        log::line(format!("telemetry: {name} = {addr:#x}: {} value(s) changed", lines.iter().filter(|l| !l.contains("not listed")).count()));
        for line in lines {
            log::line(line);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_values_that_change_are_listed() {
        let a: Vec<u8> = [1.0f32, 2.0, 0.5].iter().flat_map(|v| v.to_le_bytes()).collect();
        let b: Vec<u8> = [1.0f32, 3.0, 0.5].iter().flat_map(|v| v.to_le_bytes()).collect();
        let lines = changes("t", &[(0, &a), (1, &b)], 10);
        assert_eq!(lines.len(), 1);
        assert!(lines[0].contains("t+0x4") && lines[0].contains("parked 2.0000") && lines[0].contains("cruising 3.0000"));
    }
}
