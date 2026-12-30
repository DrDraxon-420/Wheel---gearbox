//! Tyre smoke in the game, on any graphics card: jaxe hands every picture to AMD's FSR with one call (`ffxDispatch` of
//! `amd_fidelityfx_loader_dx12.dll`), with the picture, its depth and the list of work it is part of. The mod stands
//! in that call: it draws the smoke into a copy of the picture and passes the call on with the copy. The game's own
//! picture is not touched, and no code is patched: jaxe keeps the call's address in its data, and that one address is
//! exchanged (`crate::smoke::find_call`). A mod that already stands there gets every call after us.
//!
//! The camera is the game's own record of the picture being drawn (found by jaxe: `Viewports` in
//! `jaxe-game/src/hooks.rs`, GPL-3.0-or-later); it is only used when its lens is the one the FSR call names. The car,
//! its tyres and their slide, the other cars and the light's direction are the game's too. Nothing of the game's is written.
//!
//! Under WingVIn there is no such call to stand in: `smoke_wing` draws there.
//!
//! With the smoke off in the menu nothing here runs, and the call is not even looked for until it is first on.

#![cfg_attr(not(windows), allow(dead_code))]

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicUsize, Ordering::Relaxed};
use std::sync::Mutex;

use super::image::safe_read;
use super::natives::{self, Native};
use super::{carfx, carmap, game_smoke, ground_under, log, tick};
use crate::cars::joaat;
use crate::smoke::{add, dot, finite, len, mul, sub, Car, Other, V3};

/// The menu's: how much (`crate::smoke::AMOUNTS`, 0 off) and how bright (percent).
pub static AMOUNT: AtomicU32 = AtomicU32::new(0);
pub static BRIGHT: AtomicU32 = AtomicU32::new(100);

// ------------------------------------------------------------------------------------------------ the game's side

/// The car in one of the game's frames, and where the camera stood. `None`: on foot.
#[derive(Clone, Copy)]
pub(super) struct Seen {
    pub(super) cam: V3,
    pub(super) car: Option<Car>,
}

pub(super) static SEEN: Mutex<VecDeque<Seen>> = Mutex::new(VecDeque::new());
/// The last tick, whatever it saw: when these stop, the game is paused.
pub(super) static SEEN_MS: AtomicU64 = AtomicU64::new(0);

/// What stays the same for a car.
#[derive(Clone, Copy)]
struct Body {
    car: [u64; 2],
    bones: [i32; 4],
    low: V3,
    high: V3,
}
static BODY: Mutex<Option<Body>> = Mutex::new(None);

fn f(b: &[u8], at: usize) -> f32 {
    f32::from_le_bytes([b[at], b[at + 1], b[at + 2], b[at + 3]])
}
fn v3(b: &[u8], at: usize) -> V3 {
    [f(b, at), f(b, at + 4), f(b, at + 8)]
}

/// Once a frame, from the tick: where the car and its tyres are. `car` is [0, 0] on foot.
///
/// # Safety
/// On a game script thread, inside the game's update.
pub unsafe fn update(car: [u64; 2], now: u64) {
    let level = AMOUNT.load(Relaxed);
    if level == 0 {
        // SAFETY: the caller's promise. It stops what it may have running.
        unsafe { game_smoke::update([0, 0], None, 0, now) };
        return;
    }
    // SAFETY: the caller's promise; no arguments, a vector back.
    let cam = unsafe { natives::call(Native::GET_FINAL_RENDERED_CAM_COORD, &[]) }.map_or([f32::NAN; 3], natives::vec3);
    // SAFETY: the caller's promise.
    let seen = Seen { cam, car: if car == [0, 0] { None } else { unsafe { read_car(car) } } };
    // SAFETY: the caller's promise.
    unsafe { game_smoke::update(car, seen.car.as_ref(), level, now) };
    if game_smoke::KIND.load(Relaxed) != 0 {
        return;
    }
    if let Ok(mut s) = SEEN.lock() {
        s.push_front(seen);
        s.truncate(8);
    }
    SEEN_MS.store(now, Relaxed);
}

/// How wet the road counts for smoke, dust and spray. The rain is asked for twice a second. What was read is said in the
/// log at first and when it has changed much.
///
/// # Safety
/// On a game script thread, inside the game's update.
unsafe fn wet() -> f32 {
    struct Rain {
        asked: Option<u64>,
        level: f32,
        said: Option<(u64, [f32; 2])>,
    }
    static RAIN: Mutex<Rain> = Mutex::new(Rain { asked: None, level: f32::NAN, said: None });
    let road = carfx::wetness()[0];
    let Ok(mut r) = RAIN.lock() else { return crate::ground::how_wet(road, 0.0) };
    let now = tick::now_ms();
    if r.asked.is_none_or(|t| now.saturating_sub(t) >= 500) {
        r.asked = Some(now);
        // SAFETY: the caller's promise; no arguments, a number (f32) back.
        r.level = unsafe { natives::call(Native::GET_RAIN_LEVEL, &[]) }.map_or(f32::NAN, |v| f32::from_bits(v[0] as u32));
    }
    let wet = crate::ground::how_wet(road, r.level);
    let read = [road, r.level];
    let changed = |was: [f32; 2]| was.iter().zip(read).any(|(a, b)| a.is_nan() != b.is_nan() || (a - b).abs() >= 0.2);
    if r.said.is_none_or(|(t, was)| now.saturating_sub(t) >= 3000 && changed(was)) {
        r.said = Some((now, read));
        log::line(format!("ground: the game's road wetness {road:.2}, rain {:.2}; taken as {wet:.2} wet (spray from 0.15, in full from 0.60)", r.level));
    }
    wet
}

unsafe fn read_car(handle: [u64; 2]) -> Option<Car> {
    let ent = tick::vehicle_object() as usize;
    let mut raw = [0u8; 0xA0];
    if ent == 0 || !safe_read(ent, &mut raw) {
        return None;
    }
    let mut body = BODY.lock().ok()?;
    if body.is_none_or(|b| b.car != handle) {
        let mut size = [0u8; 0x1C];
        let model = u64::from_le_bytes(raw[0x20..0x28].try_into().ok()?) as usize;
        if model == 0 || !safe_read(model + 0x30, &mut size) {
            return None;
        }
        let (low, high) = (v3(&size, 0), v3(&size, 16));
        if !(0..3).all(|i| (0.2..40.0).contains(&(high[i] - low[i]))) {
            return None;
        }
        let bones = ["wheel_lf", "wheel_rf", "wheel_lr", "wheel_rr"].map(|n| {
            // SAFETY: the caller's promise; entity = 2 cells, the name's hash; a number back (-1: no such bone).
            unsafe { natives::call(Native::GET_ENTITY_BONE_INDEX_BY_NAME, &[handle[0], handle[1], u64::from(joaat(n))]) }.map_or(-1, |r| r[0] as i32)
        });
        log::line(format!("smoke: this car's wheels are its bones {bones:?}, its body {:.1} x {:.1} x {:.1} m", high[0] - low[0], high[1] - low[1], high[2] - low[2]));
        *body = Some(Body { car: handle, bones, low, high });
    }
    let b = (*body)?;
    let cell = |at: usize| f32::from(i16::from_le_bytes([raw[at], raw[at + 1]])) * 32.0;
    let (right, fwd, up) = (v3(&raw, 0x40), v3(&raw, 0x50), v3(&raw, 0x60));
    let at = add(v3(&raw, 0x70), [cell(0x7C), cell(0x7E), 0.0]);
    if ![right, fwd, up, at].iter().all(|v| finite(*v)) || [right, fwd, up].iter().any(|a| (len(*a) - 1.0).abs() > 0.05) {
        return None;
    }
    let out = |p: V3| add(at, add(mul(right, p[0]), add(mul(fwd, p[1]), mul(up, p[2]))));
    // The body stands clear of the road; the mirrors do not count.
    let floor = b.low[2] + 0.28 * (b.high[2] - b.low[2]);
    let middle = [(b.low[0] + b.high[0]) / 2.0, (b.low[1] + b.high[1]) / 2.0, (floor + b.high[2]) / 2.0];
    let half = [(b.high[0] - b.low[0]) * 0.43, (b.high[1] - b.low[1]) * 0.48, (b.high[2] - floor) * 0.45];
    let telemetry = |i: usize| f32::from_bits(tick::TELEM[i].load(Relaxed));
    let (ahead, side, rise) = (telemetry(0), telemetry(1), telemetry(2));
    let mut tyres = carmap::smoke_tyres();
    let mut contact = [at; 4];
    for (i, bone) in b.bones.iter().enumerate() {
        // SAFETY: as above; entity = 2 cells, the bone's number; a vector back.
        let hub = (*bone >= 0).then(|| unsafe { natives::call(Native::GET_WORLD_POSITION_OF_ENTITY_BONE, &[handle[0], handle[1], *bone as u32 as u64]) }).flatten().map(natives::vec3);
        match hub.filter(|h| finite(*h) && len(sub(*h, at)) < 12.0) {
            Some(h) => contact[i] = sub(h, mul(up, tyres[i].radius.clamp(0.15, 1.5))),
            // No place for it: it does not smoke, and its height does not count as the road's.
            None => {
                tyres[i].on_ground = false;
                contact[i] = out([0.0, 0.0, b.low[2]]);
            }
        }
    }
    let under = if ground_under::ON.load(Relaxed) && game_smoke::KIND.load(Relaxed) == 0 {
        // SAFETY: the caller's promise.
        unsafe { ground_under::update(handle, &contact, tyres.map(|t| t.on_ground), tyres.map(|t| t.rough)) }
    } else {
        [Default::default(); 4]
    };
    for (t, g) in tyres.iter_mut().zip(under) {
        // no rubber smoke on loose ground
        t.rough |= g != crate::ground::Ground::Hard;
    }
    let from = |p: V3| {
        let d = sub(p, at);
        [dot(d, right), dot(d, fwd), dot(d, up)]
    };
    Some(Car {
        local: contact.map(from),
        under,
        // SAFETY: the caller's promise.
        wet: unsafe { wet() },
        at: out(middle),
        right,
        fwd,
        up,
        half,
        vel: add(mul(fwd, ahead), add(mul(right, side), mul(up, rise))),
        yaw: telemetry(3),
        contact,
        tyres,
        smoke: [0.0; 4],
    })
}

// ------------------------------------------------------------------------------------------------ the picture's side

/// `ffxDispatchDescUpscale` of AMD's public FidelityFX API (ffx_upscale.h), as far as it is used here.
#[repr(C)]
#[derive(Clone, Copy)]
pub(super) struct Resource {
    pub(super) resource: *mut core::ffi::c_void,
    /// kind, format, width, height, depth, mips, flags, usage
    description: [u32; 8],
    state: u32,
}
#[repr(C)]
#[derive(Clone, Copy)]
pub(super) struct Upscale {
    kind: u64,
    next: *mut core::ffi::c_void,
    list: *mut core::ffi::c_void,
    /// colour, depth, motion vectors, exposure, reactive, transparency, output
    pub(super) resources: [Resource; 7],
    jitter: [f32; 2],
    vectors_scale: [f32; 2],
    pub(super) render: [u32; 2],
    pub(super) upscale: [u32; 2],
    sharpen: u8,
    sharpness: f32,
    frame_ms: f32,
    pre_exposure: f32,
    reset: u8,
    pub(super) planes: [f32; 2],
    pub(super) fov: f32,
    meters: f32,
    flags: u32,
}
const _: () = {
    assert!(std::mem::size_of::<Resource>() == 0x30);
    assert!(std::mem::offset_of!(Upscale, jitter) == 0x168);
    assert!(std::mem::offset_of!(Upscale, planes) == 0x19C);
    assert!(std::mem::size_of::<Upscale>() == 0x1B0);
};
pub(super) const DISPATCH_UPSCALE: u64 = 0x0001_0001;
const STATE_COMPUTE_READ: u32 = 1 << 2;
const LOADER: &str = "amd_fidelityfx_loader_dx12.dll";

/// The game's records of the pictures it draws (jaxe: `Viewports`, build 1.0.2.1): the records, one's size, the number
/// of the one the drawing threads use and of the one the game's own thread uses; in a record, the camera and its lens.
pub(super) const VIEWS: usize = 0xA94_BBB0;
pub(super) const VIEW_SIZE: usize = 0x730;
pub(super) const VIEW_DRAWN: usize = 0xA21_0D14;
pub(super) const VIEW_CAMERA: usize = 0xC0;
pub(super) const VIEW_LENS: usize = 0x6D0;

pub(super) type Dispatch = unsafe extern "C" fn(*mut *mut core::ffi::c_void, *const core::ffi::c_void) -> u32;
/// Where every call goes on to: AMD's function, or the mod that stood there before.
static NEXT: AtomicUsize = AtomicUsize::new(0);
pub(super) static GAME: AtomicUsize = AtomicUsize::new(0);
pub(super) static BROKEN: AtomicBool = AtomicBool::new(false);
/// FSR calls seen while on, for the log.
static CALLS: AtomicU64 = AtomicU64::new(0);

/// A reason the smoke is not drawn, said once each.
pub(super) fn once(why: &'static str) {
    static SAID: Mutex<Vec<&'static str>> = Mutex::new(Vec::new());
    if let Ok(mut s) = SAID.lock() {
        if !s.contains(&why) {
            s.push(why);
            log::line(format!("smoke: not drawn: {why} (said once)"));
        }
    }
}

/// The direction to the sun or the moon, kept by the game for its own lighting: read, never written, and only when the
/// game's function that hands it out still names that very place (found by Volumetriks, MIT, build 1.0.2.1).
const LIGHT: usize = 0x861_7F90;
const LIGHT_CODE: usize = 0x533_9370;
pub(super) fn light() -> Option<V3> {
    static KNOWN: AtomicU32 = AtomicU32::new(0); // 1 yes, 2 no
    let base = GAME.load(Relaxed);
    if KNOWN.load(Relaxed) == 0 {
        let mut code = [0u8; 13];
        // vmovaps xmm0, [rip + there]; vmovups or vmovaps [rcx], xmm0; ret
        let ok = safe_read(base + LIGHT_CODE, &mut code) && names_light(&code);
        KNOWN.store(if ok { 1 } else { 2 }, Relaxed);
        log::line(if ok { "smoke: lit from where the game's sun or moon stands" } else { "smoke: the game's light is not where expected; the smoke is lit from above" });
    }
    let mut raw = [0u8; 12];
    (KNOWN.load(Relaxed) == 1 && safe_read(base + LIGHT, &mut raw)).then(|| v3(&raw, 0))
}
fn names_light(code: &[u8; 13]) -> bool {
    let to = i32::from_le_bytes([code[4], code[5], code[6], code[7]]);
    code[..4] == [0xC5, 0xF8, 0x28, 0x05] && code[8..10] == [0xC5, 0xF8] && (LIGHT_CODE as i64 + 8 + i64::from(to)) == LIGHT as i64
}

/// The other cars near yours and when they were read (`tick::now_ms`), kept fresh while there is smoke.
static OTHERS: Mutex<(u64, Vec<crate::lead::Vehicle>)> = Mutex::new((0, Vec::new()));
/// Until when they are wanted.
static WANTED_MS: AtomicU64 = AtomicU64::new(0);

pub(super) fn others() -> Vec<Other> {
    WANTED_MS.store(tick::now_ms() + 500, Relaxed);
    let Ok(o) = OTHERS.lock() else { return Vec::new() };
    let ago = tick::now_ms().saturating_sub(o.0);
    if ago > 300 { Vec::new() } else { o.1.iter().map(|v| crate::smoke::other(v, ago as f32 / 1000.0)).collect() }
}

/// Reads the other cars on the smoke's own thread, so that neither the game nor its picture waits for it.
fn watch_cars(base: usize) {
    let mut traffic = super::traffic::Traffic::find(base);
    let mut said = false;
    loop {
        ground_under::work_out();
        let now = tick::now_ms();
        if now > WANTED_MS.load(Relaxed) || traffic.is_none() {
            std::thread::sleep(std::time::Duration::from_millis(200));
            continue;
        }
        let own = tick::vehicle_object() as usize;
        let at = SEEN.lock().ok().and_then(|s| s.front().and_then(|s| s.car)).map(|c| c.at);
        if let (Some(t), Some(at)) = (&mut traffic, at) {
            let mine = super::traffic::index_of(own);
            let near: Vec<_> = t
                .around((at[0], at[1], at[2]))
                .into_iter()
                .filter(|v| Some(v.index) != mine && len(sub([v.pos.0, v.pos.1, v.pos.2], at)) < crate::smoke::CARS_WITHIN)
                .collect();
            if !near.is_empty() && !std::mem::replace(&mut said, true) {
                log::line(format!("smoke: {} other car(s) near yours push the smoke too (said once)", near.len()));
            }
            if let Ok(mut o) = OTHERS.lock() {
                *o = (now, near);
            }
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
}

/// The camera of the picture the calling thread draws, and its lens (`crate::smoke::view`).
pub(super) fn camera_record() -> Result<([[f32; 4]; 4], [f32; 4]), &'static str> {
    let base = GAME.load(Relaxed);
    let mut number = [0u8; 4];
    if base == 0 || !safe_read(base + VIEW_DRAWN, &mut number) {
        return Err("the game's camera record is not readable");
    }
    let number = i32::from_le_bytes(number);
    if !(0..16).contains(&number) {
        return Err("the game's camera record has no valid number");
    }
    let record = base + VIEWS + number as usize * VIEW_SIZE;
    let (mut m, mut lens) = ([0u8; 64], [0u8; 16]);
    if !safe_read(record + VIEW_CAMERA, &mut m) || !safe_read(record + VIEW_LENS, &mut lens) {
        return Err("the game's camera record is not readable");
    }
    let m: [[f32; 4]; 4] = std::array::from_fn(|r| std::array::from_fn(|c| f(&m, r * 16 + c * 4)));
    Ok((m, std::array::from_fn(|i| f(&lens, i * 4))))
}

/// The same, checked against what the FSR call says of it.
fn camera(planes: [f32; 2], fov: f32) -> Result<crate::smoke::View, &'static str> {
    let (m, lens) = camera_record()?;
    crate::smoke::view(&m, lens, planes, fov)
}

#[cfg(windows)]
mod draw {
    use super::*;
    use crate::native::smoke_gpu::SmokeGpu;
    use crate::smoke::{low_size, matching, Around, Smoke, LONGEST};
    use std::time::Instant;
    use windows::core::Interface;
    use windows::Win32::Graphics::Direct3D12::{ID3D12Device, ID3D12GraphicsCommandList, ID3D12Resource, D3D12_RESOURCE_DIMENSION_TEXTURE2D};

    enum Card {
        Not,
        /// Being made on a thread of its own: that takes a moment, and the picture does not wait for it.
        Making,
        Ready(Box<SmokeGpu>),
    }
    struct Drawer {
        card: Card,
        smoke: Option<Smoke>,
        last: Option<Instant>,
        cost: (f64, u32, f64),
        said: Option<Instant>,
        first: bool,
    }
    static DRAWER: Mutex<Drawer> = Mutex::new(Drawer { card: Card::Not, smoke: None, last: None, cost: (0.0, 0, 0.0), said: None, first: true });

    fn make(device: ID3D12Device) {
        struct Carried(ID3D12Device);
        // SAFETY: a D3D12 device may be used from any thread.
        unsafe impl Send for Carried {}
        let carried = Carried(device);
        let _ = std::thread::Builder::new().name("wheel-gearbox-smoke-make".into()).spawn(move || {
            let carried = carried;
            let started = Instant::now();
            match SmokeGpu::new(&carried.0) {
                Ok(gpu) => {
                    if let Ok(mut d) = DRAWER.lock() {
                        d.card = Card::Ready(Box::new(gpu));
                    }
                    log::line(format!("smoke: ready on the graphics card ({} ms)", started.elapsed().as_millis()));
                }
                Err(e) => {
                    BROKEN.store(true, Relaxed);
                    log::line(format!("smoke: off, the graphics card refused it ({e})"));
                }
            }
        });
    }

    /// Draws the smoke for one FSR call. The answer is the picture to upscale in place of the game's.
    pub unsafe fn picture(d: &Upscale) -> Option<ID3D12Resource> {
        let level = AMOUNT.load(Relaxed);
        // SAFETY: the call's own list and textures, alive while it runs; borrowed, not counted.
        let (list, color, depth) = unsafe {
            (ID3D12GraphicsCommandList::from_raw_borrowed(&d.list)?, ID3D12Resource::from_raw_borrowed(&d.resources[0].resource)?, ID3D12Resource::from_raw_borrowed(&d.resources[1].resource)?)
        };
        if (d.resources[0].state & d.resources[1].state) & STATE_COMPUTE_READ == 0 {
            once("the picture or its depth is not in a readable state");
            return None;
        }
        let mut drawer = DRAWER.lock().ok()?;
        let drawer = &mut *drawer;
        let gpu = match &mut drawer.card {
            Card::Ready(g) => g,
            Card::Making => return None,
            Card::Not => {
                let mut device: Option<ID3D12Device> = None;
                // SAFETY: a live list.
                if unsafe { list.GetDevice(&mut device) }.is_ok() {
                    drawer.card = Card::Making;
                    make(device?);
                }
                return None;
            }
        };
        let view = match camera(d.planes, d.fov) {
            Ok(v) => v,
            Err(why) => {
                once(why);
                return None;
            }
        };
        // SAFETY: live textures.
        let (c, z) = unsafe { (color.GetDesc(), depth.GetDesc()) };
        let flat = |t: &windows::Win32::Graphics::Direct3D12::D3D12_RESOURCE_DESC| {
            t.Dimension == D3D12_RESOURCE_DIMENSION_TEXTURE2D && t.DepthOrArraySize == 1 && t.SampleDesc.Count == 1 && t.Width >= u64::from(d.render[0]) && t.Height >= d.render[1]
        };
        if !flat(&c) || !flat(&z) || d.render[0] < 64 || d.render[1] < 64 {
            once("the picture's sizes are not as expected");
            return None;
        }
        let now = Instant::now();
        let passed = drawer.last.replace(now).map_or(0.0, |t| now.duration_since(t).as_secs_f32());
        let paused = tick::now_ms().saturating_sub(SEEN_MS.load(Relaxed)) > 250;
        // Slow motion slows the smoke with everything else.
        let dt = if paused { 0.0 } else { (passed * crate::native::drift::time_scale()).min(LONGEST) };
        let (car, back) = {
            let seen = SEEN.lock().ok()?;
            let cams: Vec<V3> = seen.iter().map(|s| s.cam).collect();
            // A cutscene's camera, or none read: the newest will do.
            let back = matching(&cams, view.at).filter(|m| m.1 < 40.0);
            (seen.get(back.map_or(0, |b| b.0)).and_then(|s| s.car), back)
        };
        let smoke = drawer.smoke.get_or_insert_with(Smoke::default);
        game_smoke::DRAWN_MS.store(tick::now_ms(), Relaxed);
        let around = Around { ground: ground_under::ON.load(Relaxed), light: light(), others: if smoke.resting() { Vec::new() } else { others() } };
        let frame = smoke.frame(car, &view, dt, level, BRIGHT.load(Relaxed) as f32 / 100.0, d.render, &around)?;
        let out = match gpu.record(list, color, depth, &frame) {
            Ok(o) => o,
            Err(e) => {
                BROKEN.store(true, Relaxed);
                log::line(format!("smoke: off for the rest of this run, recording failed ({e})"));
                return None;
            }
        };
        if std::mem::take(&mut drawer.first) {
            log::line(format!(
                "smoke: first picture with smoke: {}x{} to {}x{}, drawn at {:?}, colour format {}, depth format {}; the camera is the one of {}",
                d.render[0],
                d.render[1],
                d.upscale[0],
                d.upscale[1],
                low_size(d.render),
                c.Format.0,
                z.Format.0,
                back.map_or("no frame read lately".into(), |(i, m)| format!("{i} frames ago, {m:.2} m off"))
            ));
        }
        if let Some(ms) = gpu.cost_ms() {
            drawer.cost = (drawer.cost.0 + ms, drawer.cost.1 + 1, drawer.cost.2.max(ms));
        }
        if drawer.cost.1 > 0 && drawer.said.is_none_or(|t| t.elapsed().as_secs() >= 30) {
            let ground = if frame.dusty > 0.0 { format!("; {} bits in the air, dust from the tyres {:.2} {:.2} {:.2} {:.2}", smoke.bits(), frame.dirt[0][0], frame.dirt[1][0], frame.dirt[2][0], frame.dirt[3][0]) } else { String::new() };
            log::line(format!("smoke: costs the graphics card {:.2} ms a picture, at most {:.2} ({} pictures){ground}", drawer.cost.0 / f64::from(drawer.cost.1), drawer.cost.2, drawer.cost.1));
            drawer.cost = (0.0, 0, 0.0);
            drawer.said = Some(now);
        }
        Some(out)
    }
}

/// In place of `ffxDispatch` in jaxe's data.
unsafe extern "C" fn dispatch(context: *mut *mut core::ffi::c_void, desc: *const core::ffi::c_void) -> u32 {
    // SAFETY: the address that was there before ours, of this very signature.
    let next: Dispatch = unsafe { std::mem::transmute(NEXT.load(Relaxed)) };
    // SAFETY: every description starts with its kind.
    let ours = !desc.is_null() && unsafe { desc.cast::<u64>().read_unaligned() } == DISPATCH_UPSCALE;
    if !ours || AMOUNT.load(Relaxed) == 0 || game_smoke::KIND.load(Relaxed) != 0 || BROKEN.load(Relaxed) {
        // SAFETY: the call as it came.
        return unsafe { next(context, desc) };
    }
    CALLS.fetch_add(1, Relaxed);
    #[cfg(windows)]
    {
        let _inside = super::watchdog::Inside::new(super::watchdog::IN_SMOKE);
        // SAFETY: a description of the kind it says.
        let mut d = unsafe { desc.cast::<Upscale>().read_unaligned() };
        // SAFETY: as above.
        match std::panic::catch_unwind(|| unsafe { draw::picture(&d) }) {
            Ok(Some(picture)) => {
                use windows::core::Interface;
                // SAFETY: our own live texture.
                let size = unsafe { picture.GetDesc() };
                const RGBA16F: u32 = 4;
                const TEXTURE_2D: u32 = 2;
                const USAGE_UAV: u32 = 1 << 1;
                d.resources[0] = Resource { resource: picture.as_raw(), description: [TEXTURE_2D, RGBA16F, size.Width as u32, size.Height, 1, 1, 0, USAGE_UAV], state: STATE_COMPUTE_READ };
                // SAFETY: the call as it came, but for the colour; `picture` outlives it.
                return unsafe { next(context, (&raw const d).cast()) };
            }
            Ok(None) => {}
            Err(_) => {
                BROKEN.store(true, Relaxed);
                log::line("smoke: off for the rest of this run (a panic while drawing it)");
            }
        }
    }
    // SAFETY: the call as it came.
    unsafe { next(context, desc) }
}

/// Puts [`dispatch`] where the program keeps `ffxDispatch`, once AMD's loader is in. `Ok(false)`: not in yet.
fn connect() -> Result<bool, String> {
    use windows_sys::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
    let wide: Vec<u16> = LOADER.encode_utf16().chain(Some(0)).collect();
    // SAFETY: a terminated name.
    let loader = unsafe { GetModuleHandleW(wide.as_ptr()) };
    if loader.is_null() {
        return Ok(false);
    }
    let names = [c"ffxCreateContext", c"ffxDestroyContext", c"ffxConfigure", c"ffxQuery", c"ffxDispatch"];
    // SAFETY: a loaded module and terminated names.
    let calls = names.map(|n| unsafe { GetProcAddress(loader, n.as_ptr().cast()) }.map_or(0, |a| a as usize));
    if calls.contains(&0) {
        return Err(format!("{LOADER} has not the calls expected"));
    }
    let mut found = Vec::new();
    for (start, size) in writable_parts() {
        let mut raw = vec![0u8; size];
        if !raw.chunks_mut(0x10000).enumerate().all(|(i, part)| safe_read(start + i * 0x10000, part)) {
            continue;
        }
        let words: Vec<usize> = raw.chunks_exact(8).map(|w| usize::from_le_bytes(w.try_into().unwrap_or_default())).collect();
        found.extend(crate::smoke::find_call(&words, &calls, |a| super::hook::owner(a).is_some()).map(|i| start + i * 8));
    }
    let [slot] = found[..] else {
        // jaxe fills it in just after loading the library: worth another look.
        return if found.is_empty() { Ok(false) } else { Err("the FSR call is kept in more than one place".into()) };
    };
    // SAFETY: an aligned word of the program's writable data, read and written whole.
    let cell = unsafe { &*(slot as *const AtomicUsize) };
    let before = cell.load(Relaxed);
    NEXT.store(before, Relaxed);
    if cell.compare_exchange(before, dispatch as *const () as usize, std::sync::atomic::Ordering::SeqCst, Relaxed).is_err() {
        return Ok(false);
    }
    if before != calls[4] {
        log::line(format!("smoke: another mod stands in the FSR call too ({}); it gets every call after ours", super::hook::owner(before).unwrap_or_else(|| "not sure which".into())));
    }
    Ok(true)
}

/// The program's writable data, as (address, size).
fn writable_parts() -> Vec<(usize, usize)> {
    use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
    // SAFETY: the program itself.
    let base = unsafe { GetModuleHandleW(std::ptr::null()) } as usize;
    let mut head = [0u8; 0x1000];
    if base == 0 || !safe_read(base, &mut head) {
        return Vec::new();
    }
    let u32_at = |at: usize| head.get(at..at + 4).map_or(0, |b| u32::from_le_bytes(b.try_into().unwrap_or_default())) as usize;
    let u16_at = |at: usize| head.get(at..at + 2).map_or(0, |b| u16::from_le_bytes(b.try_into().unwrap_or_default())) as usize;
    let nt = u32_at(0x3C);
    let sections = nt + 24 + u16_at(nt + 20);
    const WRITABLE: usize = 0x8000_0000;
    (0..u16_at(nt + 6))
        .map(|i| sections + i * 40)
        .filter(|s| u32_at(s + 36) & WRITABLE != 0)
        .map(|s| (base + u32_at(s + 12), u32_at(s + 8) & !7))
        .filter(|(_, size)| (40..0x1000_0000).contains(size))
        .collect()
}

/// The smoke's own thread: waits until it is first switched on, connects, then only reports.
pub fn run(base: usize) {
    GAME.store(base, Relaxed);
    let pause = |s: u64| std::thread::sleep(std::time::Duration::from_secs(s));
    while AMOUNT.load(Relaxed) == 0 || game_smoke::KIND.load(Relaxed) != 0 {
        pause(1);
    }
    if super::wingvin::hosted() {
        #[cfg(windows)]
        match super::smoke_wing::connect(base) {
            Ok(()) => {
                super::smoke_wing::watch();
                watch_cars(base);
            }
            Err(why) => {
                log::line(format!("smoke: off, not connected to WingVIn ({why})"));
                super::overlay::message("3D tyre smoke could not connect to WingVIn (see the log)", 8.0);
            }
        }
        return;
    }
    let mut tries = 0;
    loop {
        match connect() {
            Ok(true) => break,
            Ok(false) => {
                tries += 1;
                if tries == 20 {
                    log::line("smoke: waiting for FSR. It is drawn in jaxe's FSR step: the launcher's upscaler has to be FSR (XeSS, DLSS or off have no such step)");
                    super::overlay::message("tyre smoke needs FSR as jaxe's upscaler", 8.0);
                }
                pause(if tries < 60 { 1 } else { 10 });
            }
            Err(why) => {
                log::line(format!("smoke: off, not connected ({why})"));
                return;
            }
        }
    }
    log::line("smoke: connected to jaxe's FSR step");
    pause(20);
    if AMOUNT.load(Relaxed) != 0 && CALLS.load(Relaxed) == 0 {
        log::line("smoke: connected, but no picture has come through FSR in 20 s");
    }
    watch_cars(base);
}

#[cfg(all(test, windows))]
mod tests {
    //! The whole way of a picture without the game: a stand-in for AMD's loader (a DLL that keeps what it is called
    //! with), a stand-in for jaxe's table of its calls, a camera record where the game has it, a car on a burnout.
    //! `SMOKE_LOADER` names the stand-in DLL (`src/smoke/stand-in-loader.c`).
    use super::*;
    use crate::native::smoke_gpu::tests as rig;
    use windows::core::Interface;
    use windows::Win32::Graphics::Direct3D12::ID3D12Resource;
    use windows_sys::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};

    static TABLE: [AtomicUsize; 7] = [const { AtomicUsize::new(0) }; 7];

    #[test]
    fn the_light_is_only_read_when_the_games_own_function_names_the_place() {
        let to = (LIGHT as i64 - LIGHT_CODE as i64 - 8) as i32;
        let mut code = [0xC5, 0xF8, 0x28, 0x05, 0, 0, 0, 0, 0xC5, 0xF8, 0x29, 0x01, 0xC3];
        code[4..8].copy_from_slice(&to.to_le_bytes());
        assert!(names_light(&code));
        code[4] ^= 16;
        assert!(!names_light(&code), "another place");
        assert!(!names_light(&[0; 13]), "another build");
    }

    #[test]
    #[ignore = "needs a graphics card (or a software one) and the stand-in loader"]
    fn fsr_gets_the_picture_with_smoke_and_everything_else_as_it_was() {
        assert_eq!(connect(), Ok(false), "no loader yet");
        let path: Vec<u16> = std::env::var("SMOKE_LOADER").unwrap().encode_utf16().chain(Some(0)).collect();
        let dll = unsafe { LoadLibraryW(path.as_ptr()) };
        assert!(!dll.is_null());
        assert_eq!(connect(), Ok(false), "the loader is in, jaxe has not kept its calls yet");
        let export = |n: &std::ffi::CStr| unsafe { GetProcAddress(dll, n.as_ptr().cast()) }.unwrap() as usize;
        for (cell, n) in TABLE[1..].iter().zip([c"ffxCreateContext", c"ffxDestroyContext", c"ffxConfigure", c"ffxQuery", c"ffxDispatch"]) {
            cell.store(export(n), Relaxed);
        }
        // The search reads the table as raw memory: the compiler has to know that somebody else looks at it.
        std::hint::black_box(&TABLE);
        assert_eq!(connect(), Ok(true));
        assert_eq!(TABLE[5].load(Relaxed), dispatch as *const () as usize);
        let got = || unsafe { (export(c"last") as *const Upscale).read_unaligned() };

        let mut rig = rig::Rig::new();
        let size = [320u32, 180];
        let car = rig::car([3000.0, -1200.0, 30.6], 0.0, [0.0; 3], 0.0, 14.0);
        let view = rig::look([3005.0, -1208.0, 33.0], [3000.0, -1200.5, 30.9]);
        let (color, depth) = rig::textures(&mut rig, &view, &car, size);
        // the game's camera record, where the game has it
        let mut game = vec![0u8; VIEWS + 16 * VIEW_SIZE];
        let mut put = |at: usize, v: &[f32]| v.iter().enumerate().for_each(|(i, x)| game[at + i * 4..at + i * 4 + 4].copy_from_slice(&x.to_le_bytes()));
        let record = VIEWS + 3 * VIEW_SIZE;
        for (i, row) in [view.right, view.up, mul(view.fwd, -1.0), view.at].iter().enumerate() {
            put(record + VIEW_CAMERA + i * 16, row);
        }
        put(record + VIEW_LENS, &[0.1, 5000.0, 50.0, 16.0 / 9.0]);
        game[VIEW_DRAWN] = 3;
        GAME.store(game.as_ptr() as usize, Relaxed);

        let game_side = |r: &ID3D12Resource| Resource { resource: r.as_raw(), description: [2, 4, size[0], size[1], 1, 1, 0, 0], state: STATE_COMPUTE_READ };
        // SAFETY: plain numbers and null pointers.
        let mut d: Upscale = unsafe { std::mem::zeroed() };
        d.kind = DISPATCH_UPSCALE;
        d.list = rig.list.as_raw();
        d.resources[0] = game_side(&color);
        d.resources[1] = game_side(&depth);
        (d.render, d.upscale, d.planes, d.fov) = (size, [640, 360], [5000.0, 0.1], 50f32.to_radians());
        (d.jitter, d.sharpness, d.pre_exposure, d.meters, d.flags) = ([0.25, -0.25], 0.3, 1.5, 1.0, 7);
        let call = |d: &Upscale| {
            let f: Dispatch = unsafe { std::mem::transmute(TABLE[5].load(Relaxed)) };
            assert_eq!(unsafe { f(std::ptr::null_mut(), (d as *const Upscale).cast()) }, 0, "the loader's own answer comes back");
        };
        let see = |car: Option<Car>| {
            let mut s = SEEN.lock().unwrap();
            s.push_front(Seen { cam: view.at, car });
            s.truncate(8);
            SEEN_MS.store(tick::now_ms(), Relaxed);
        };

        call(&d);
        assert_eq!(got().resources[0].resource, color.as_raw(), "off: the call as it came");
        AMOUNT.store(2, Relaxed);
        let started = std::time::Instant::now();
        let mut with = None;
        while with.is_none() && started.elapsed().as_secs() < 60 {
            see(Some(car));
            call(&d);
            rig.go();
            let g = got();
            if g.resources[0].resource != color.as_raw() {
                with = Some(g);
            }
        }
        let g = with.expect("a picture with smoke");
        assert_eq!((g.resources[0].description[1], g.resources[0].state), (4, STATE_COMPUTE_READ));
        assert_eq!(g.resources[1].resource, depth.as_raw());
        assert_eq!((g.render, g.upscale, g.jitter, g.planes, g.fov, g.sharpness, g.pre_exposure, g.meters, g.flags), (d.render, d.upscale, d.jitter, d.planes, d.fov, d.sharpness, d.pre_exposure, d.meters, d.flags));
        assert_eq!(d.resources[0].resource, color.as_raw(), "jaxe's own description is not changed");
        // a picture whose lens is not the camera record's (a phone, a map): left alone
        let other = Upscale { fov: 0.3, ..d };
        see(Some(car));
        call(&other);
        assert_eq!(got().resources[0].resource, color.as_raw());
        // frame generation and the rest are passed on untouched
        let kind = Upscale { kind: 0x0002_0003, ..d };
        call(&kind);
        assert_eq!((got().kind, got().resources[0].resource), (0x0002_0003, color.as_raw()));
        assert!(!BROKEN.load(Relaxed));
    }
}
