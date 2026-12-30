//! The 3D smoke in WingVIn, which draws with Vulkan. It calls its mods just before its upscaler (FSR or DLSS) takes the
//! game's picture, with that picture and its depth: there the smoke is drawn, by `crate::smoke_vk`.
//!
//! WingVIn does not say how much of the picture is in use, nor its lens. The game itself does, in the call WingVIn is
//! answering at that moment (`ffxDispatch`). The game keeps that call's address in its table of imports; ours takes its
//! place, looks at what the game says, and hands every call on as it came. A mod already there gets it after us.

use std::cell::Cell;
use std::sync::atomic::{AtomicU32, AtomicU64, AtomicUsize, Ordering::Relaxed};
use std::sync::Mutex;
use std::time::Instant;

use ash::vk;

use super::image::safe_read;
use super::smoke::{self, once, Dispatch, Upscale, AMOUNT, BRIGHT, BROKEN, DISPATCH_UPSCALE, SEEN, SEEN_MS};
use super::wingvin::Picture;
use super::{game_smoke, ground_under, log, tick, wingvin};
use crate::smoke::{low_size, matching, Around, Smoke, LONGEST, V3};
use crate::smoke_vk::{self, Given, SmokeVk};
use crate::wing_smoke;

/// Where the game's call goes on to.
static NEXT: AtomicUsize = AtomicUsize::new(0);
/// The game's upscaler calls seen, and the pictures WingVIn gave us. For the log.
static ASKED: AtomicU64 = AtomicU64::new(0);
static GIVEN: AtomicU64 = AtomicU64::new(0);

thread_local! {
    /// What the game says of the picture that is being upscaled on this thread right now.
    static NOW: Cell<Option<Upscale>> = const { Cell::new(None) };
}

fn wanted() -> bool {
    AMOUNT.load(Relaxed) != 0 && game_smoke::KIND.load(Relaxed) == 0 && !BROKEN.load(Relaxed)
}

/// In place of `ffxDispatch` in the game's imports. Changes nothing.
unsafe extern "C" fn dispatch(context: *mut *mut core::ffi::c_void, desc: *const core::ffi::c_void) -> u32 {
    // SAFETY: the address that was there before ours, of this very signature.
    let next: Dispatch = unsafe { std::mem::transmute(NEXT.load(Relaxed)) };
    // SAFETY: every description starts with its kind.
    let ours = wanted() && !desc.is_null() && unsafe { desc.cast::<u64>().read_unaligned() } == DISPATCH_UPSCALE;
    if ours {
        ASKED.fetch_add(1, Relaxed);
        // SAFETY: a description of the kind it says.
        NOW.set(Some(unsafe { desc.cast::<Upscale>().read_unaligned() }));
    }
    // SAFETY: the call as it came.
    let answer = unsafe { next(context, desc) };
    if ours {
        NOW.set(None);
    }
    answer
}

/// WingVIn's call before its upscaler, on the thread the game draws on.
unsafe extern "C" fn before_upscaling(_user: usize, picture: *const Picture) {
    // SAFETY: WingVIn's own struct, there during the call; its size is looked at first.
    let Some(p) = (unsafe { picture.as_ref() }) else { return };
    if !wanted() || (p.size as usize) < size_of::<Picture>() {
        return;
    }
    GIVEN.fetch_add(1, Relaxed);
    let Some(d) = NOW.get() else { return };
    let _inside = super::watchdog::Inside::new(super::watchdog::IN_SMOKE);
    // SAFETY: live handles, a command buffer that is being recorded.
    if std::panic::catch_unwind(|| unsafe { draw(&d, p) }).is_err() {
        BROKEN.store(true, Relaxed);
        log::line("smoke: off for the rest of this run (a panic while drawing it)");
    }
}

/// The front of the game's own words on one of its textures (`D3D12_RESOURCE_DESC`).
#[repr(C)]
#[derive(Clone, Copy, Default)]
struct Desc {
    dimension: u32,
    _pad: u32,
    alignment: u64,
    width: u64,
    height: u32,
    deep: u16,
    mips: u16,
    format: u32,
    samples: u32,
    quality: u32,
    layout: u32,
    flags: u32,
    _end: u32,
}
const _: () = {
    assert!(std::mem::size_of::<Desc>() == 56);
    assert!(std::mem::offset_of!(Desc, format) == 32);
    assert!(std::mem::offset_of!(Desc, flags) == 48);
};

/// Asks one of the game's textures what it is (`ID3D12Resource::GetDesc`). `None`: not a flat picture of at least `least`.
unsafe fn describe(texture: *mut core::ffi::c_void, least: [u32; 2]) -> Option<Desc> {
    const GET_DESC: usize = 10;
    const FLAT: u32 = 3;
    let word = |at: usize| {
        let mut b = [0u8; 8];
        (at != 0 && safe_read(at, &mut b)).then(|| usize::from_le_bytes(b)).filter(|v| *v != 0)
    };
    let call = word(word(texture as usize)? + GET_DESC * 8)?;
    let mut d = Desc::default();
    // SAFETY: a live texture's own function; a method that hands back a struct writes it where the second argument points.
    unsafe {
        let call: unsafe extern "C" fn(*mut core::ffi::c_void, *mut Desc) -> *mut Desc = std::mem::transmute(call);
        call(texture, &mut d);
    }
    (d.dimension == FLAT && d.deep == 1 && d.samples == 1 && d.width >= u64::from(least[0]) && d.height >= least[1]).then_some(d)
}

enum Card {
    Not,
    /// Being made on a thread of its own: that takes a moment, and the picture does not wait for it.
    Making,
    Ready(Box<SmokeVk>),
}
struct Drawer {
    card: Card,
    device: usize,
    renders_shared: bool,
    smoke: Option<Smoke>,
    last: Option<Instant>,
    cost: (f64, u32, f64),
    said: Option<Instant>,
    first: bool,
}
static DRAWER: Mutex<Drawer> = Mutex::new(Drawer { card: Card::Not, device: 0, renders_shared: false, smoke: None, last: None, cost: (0.0, 0, 0.0), said: None, first: true });

/// What only Vulkan's own library can say of the card. The flag: it can draw into pictures with a shared exponent.
unsafe fn card_of(physical: usize) -> Result<(smoke_vk::Card, bool), String> {
    use windows_sys::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
    let name: Vec<u16> = "vulkan-1.dll".encode_utf16().chain(Some(0)).collect();
    // SAFETY: a terminated name.
    let library = unsafe { GetModuleHandleW(name.as_ptr()) };
    if library.is_null() {
        return Err("vulkan-1.dll is not loaded".into());
    }
    let export = |n: &std::ffi::CStr| {
        // SAFETY: a loaded module and a terminated name.
        unsafe { GetProcAddress(library, n.as_ptr().cast()) }.map(|f| f as usize).ok_or_else(|| format!("vulkan-1.dll has no {}", n.to_string_lossy()))
    };
    let physical = <vk::PhysicalDevice as vk::Handle>::from_raw(physical as u64);
    // SAFETY: Vulkan's functions under their own names, with the card WingVIn uses.
    unsafe {
        let memory: vk::PFN_vkGetPhysicalDeviceMemoryProperties = std::mem::transmute(export(c"vkGetPhysicalDeviceMemoryProperties")?);
        let about: vk::PFN_vkGetPhysicalDeviceProperties = std::mem::transmute(export(c"vkGetPhysicalDeviceProperties")?);
        let kinds: vk::PFN_vkGetPhysicalDeviceFormatProperties = std::mem::transmute(export(c"vkGetPhysicalDeviceFormatProperties")?);
        let can = |format, what: vk::FormatFeatureFlags| {
            let mut p = vk::FormatProperties::default();
            kinds(physical, format, &mut p);
            p.optimal_tiling_features.contains(what)
        };
        if let Some(f) = smoke_vk::WRITTEN.iter().find(|f| !can(**f, vk::FormatFeatureFlags::STORAGE_IMAGE)) {
            return Err(format!("it cannot write textures of format {}", f.as_raw()));
        }
        if let Some(f) = smoke_vk::BLENDED.iter().find(|f| !can(**f, vk::FormatFeatureFlags::SAMPLED_IMAGE_FILTER_LINEAR)) {
            return Err(format!("it cannot blend textures of format {}", f.as_raw()));
        }
        let mut m = vk::PhysicalDeviceMemoryProperties::default();
        memory(physical, &mut m);
        let mut p = vk::PhysicalDeviceProperties::default();
        about(physical, &mut p);
        let shared = can(vk::Format::E5B9G9R9_UFLOAT_PACK32, vk::FormatFeatureFlags::COLOR_ATTACHMENT);
        Ok((smoke_vk::Card { memory: m, ns_per_tick: p.limits.timestamp_period }, shared))
    }
}

fn make(p: Picture) {
    let _ = std::thread::Builder::new().name("wheel-gearbox-smoke-make".into()).spawn(move || {
        let started = Instant::now();
        let made = || -> Result<_, String> {
            let ask = p.get_device_proc_addr.ok_or("WingVIn does not hand over Vulkan's functions")?;
            // SAFETY: WingVIn's live device, which stays as long as the game runs, and its own way to its functions.
            unsafe {
                let (card, shared) = card_of(p.physical_device)?;
                let device = <vk::Device as vk::Handle>::from_raw(p.device as u64);
                let device = ash::Device::load_with(|name| ask(p.device, name.as_ptr()).map_or(std::ptr::null(), |f| f as *const core::ffi::c_void), device);
                Ok((SmokeVk::new(device, card)?, shared))
            }
        };
        // A Vulkan function that is missing is a panic in `ash`.
        match std::panic::catch_unwind(std::panic::AssertUnwindSafe(made)).unwrap_or_else(|_| Err("a panic".into())) {
            Ok((gpu, shared)) => {
                if let Ok(mut d) = DRAWER.lock() {
                    (d.card, d.device, d.renders_shared) = (Card::Ready(Box::new(gpu)), p.device, shared);
                }
                log::line(format!("smoke: ready on the graphics card, with Vulkan ({} ms)", started.elapsed().as_millis()));
            }
            Err(e) => {
                BROKEN.store(true, Relaxed);
                log::line(format!("smoke: off, the graphics card refused it ({e})"));
            }
        }
    });
}

/// The camera of the picture, checked against what the game says of it.
fn camera(d: &Upscale) -> Result<crate::smoke::View, &'static str> {
    let (m, lens) = smoke::camera_record()?;
    if !wing_smoke::same_lens(lens, d.planes, d.fov) {
        static SAID: AtomicU32 = AtomicU32::new(0);
        if SAID.fetch_add(1, Relaxed) == 0 {
            log::line(format!("smoke: the game's camera record says near and far {} and {}, {} degrees, aspect {}; its upscaler call says {:?} and {} degrees", lens[0], lens[1], lens[2], lens[3], d.planes, d.fov.to_degrees()));
        }
        return Err("the camera record is of another picture");
    }
    // The game's depth is 1 near and 0 far: the larger distance first says so.
    crate::smoke::view(&m, lens, [lens[0].max(lens[1]), lens[0].min(lens[1])], lens[2].to_radians())
}

unsafe fn draw(d: &Upscale, p: &Picture) -> Option<()> {
    // Never waited for: WingVIn may cut off a call of ours that goes wrong, and the lock would then stay taken.
    static BUSY: AtomicU32 = AtomicU32::new(0);
    let Ok(mut drawer) = DRAWER.try_lock() else {
        if BUSY.fetch_add(1, Relaxed) == 300 {
            BROKEN.store(true, Relaxed);
            log::line("smoke: off for the rest of this run (an earlier picture was never finished)");
        }
        return None;
    };
    BUSY.store(0, Relaxed);
    let drawer = &mut *drawer;
    let gpu = match &mut drawer.card {
        Card::Ready(g) => g,
        Card::Making => return None,
        Card::Not => {
            drawer.card = Card::Making;
            make(*p);
            return None;
        }
    };
    if drawer.device != p.device {
        once("WingVIn draws on another device than before");
        return None;
    }
    let view = camera(d).map_err(once).ok()?;
    let size = [p.color_width, p.color_height];
    // SAFETY: the game's textures of this very call, alive while it runs.
    let looks = unsafe { (describe(d.resources[0].resource, d.render), describe(d.resources[1].resource, d.render)) };
    let (Some(c), Some(z)) = looks else {
        once("the picture or its depth is not of the kind expected");
        return None;
    };
    if d.render.iter().any(|n| *n < 64) || size[0] < d.render[0] || size[1] < d.render[1] {
        once("the picture's sizes are not as expected");
        return None;
    }
    let color = <vk::Image as vk::Handle>::from_raw(p.color_image);
    let depth = <vk::Image as vk::Handle>::from_raw(p.depth_image);
    // SAFETY: a live picture.
    let bytes = unsafe { gpu.bytes_of(color) };
    let Some(color_format) = wing_smoke::colour_format(c.format, c.flags, drawer.renders_shared, bytes, u64::from(size[0]) * u64::from(size[1])) else {
        static SAID: AtomicU32 = AtomicU32::new(0);
        if SAID.fetch_add(1, Relaxed) == 0 {
            log::line(format!("smoke: the picture is {}x{}, colour format {}, {bytes} bytes", size[0], size[1], c.format));
        }
        once("a picture of a kind we do not know");
        return None;
    };
    let given = Given { color, color_format, size, depth, depth_format: wing_smoke::depth_format(z.format, z.flags) };

    let now = Instant::now();
    let passed = drawer.last.replace(now).map_or(0.0, |t| now.duration_since(t).as_secs_f32());
    let paused = tick::now_ms().saturating_sub(SEEN_MS.load(Relaxed)) > 250;
    // Slow motion slows the smoke with everything else.
    let dt = if paused { 0.0 } else { (passed * super::drift::time_scale()).min(LONGEST) };
    let (car, back) = {
        let seen = SEEN.lock().ok()?;
        let cams: Vec<V3> = seen.iter().map(|s| s.cam).collect();
        // A cutscene's camera, or none read: the newest will do.
        let back = matching(&cams, view.at).filter(|m| m.1 < 40.0);
        (seen.get(back.map_or(0, |b| b.0)).and_then(|s| s.car), back)
    };
    let smoke = drawer.smoke.get_or_insert_with(Smoke::default);
    game_smoke::DRAWN_MS.store(tick::now_ms(), Relaxed);
    let around = Around { ground: ground_under::ON.load(Relaxed), light: smoke::light(), others: if smoke.resting() { Vec::new() } else { smoke::others() } };
    let frame = smoke.frame(car, &view, dt, AMOUNT.load(Relaxed), BRIGHT.load(Relaxed) as f32 / 100.0, d.render, &around)?;
    // SAFETY: WingVIn's command buffer, being recorded; its pictures are in the layout and of the kinds said.
    if let Err(e) = unsafe { gpu.record(<vk::CommandBuffer as vk::Handle>::from_raw(p.cmd as u64), &given, &frame) } {
        BROKEN.store(true, Relaxed);
        log::line(format!("smoke: off for the rest of this run, recording failed ({e})"));
        return None;
    }
    if std::mem::take(&mut drawer.first) {
        log::line(format!(
            "smoke: first picture with smoke: {}x{} to {}x{}, drawn at {:?} with Vulkan, colour format {} (kept as {}), depth format {} (kept as {}); the game's call says {:?} and {:.1} degrees; the camera is the one of {}",
            d.render[0],
            d.render[1],
            d.upscale[0],
            d.upscale[1],
            low_size(d.render),
            c.format,
            color_format.as_raw(),
            z.format,
            given.depth_format.as_raw(),
            d.planes,
            d.fov.to_degrees(),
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
    Some(())
}

/// Stands in the game's upscaler call and asks WingVIn for its pictures.
pub fn connect(base: usize) -> Result<(), String> {
    const LOADER: &str = "amd_fidelityfx_loader";
    let slot = wing_smoke::imported(safe_read, base, LOADER, "ffxDispatch")?;
    let mut raw = [0u8; 8];
    if !safe_read(slot, &mut raw) || raw == [0; 8] {
        return Err("the game's upscaler call has no address yet".into());
    }
    let before = usize::from_le_bytes(raw);
    NEXT.store(before, Relaxed);
    wingvin::exchange(slot, before, dispatch as *const () as usize)?;
    let who = super::hook::owner(before).unwrap_or_else(|| "a page outside any module".into());
    log::line(format!("smoke: standing in the game's upscaler call; every call goes on, unchanged, to {who}"));
    wingvin::before_upscaling(before_upscaling)?;
    log::line("smoke: connected to WingVIn's upscaler step (FSR or DLSS)");
    Ok(())
}

/// Says in the log and on the screen why there is no smoke, when there is none for a while. On a thread of its own.
pub fn watch() {
    let _ = std::thread::Builder::new().name("wheel-gearbox-smoke-watch".into()).spawn(|| {
        for _ in 0..30 {
            std::thread::sleep(std::time::Duration::from_secs(20));
            if !wanted() {
                continue;
            }
            let (asked, given) = (ASKED.load(Relaxed), GIVEN.load(Relaxed));
            let Some(why) = wing_smoke::why_nothing(asked, given) else { return };
            // Loading or a menu: worth another look before anything is said.
            if asked + given > 0 {
                log::line(format!("smoke: none drawn: {why} (the game upscaled {asked} times, WingVIn gave us {given} pictures)"));
                if given == 0 {
                    super::overlay::message("3D tyre smoke needs FSR or DLSS as WingVIn's upscaler", 8.0);
                }
                return;
            }
        }
        log::line("smoke: connected, but no picture was upscaled in ten minutes");
    });
}

#[cfg(test)]
mod tests {
    //! The whole way of a picture without the game: a program that imports the upscaler call, a camera record where the
    //! game has it, textures that say what they are, and a stand-in for WingVIn that hands the picture to mods.
    use super::*;
    use crate::native::smoke::{Seen, GAME, VIEWS, VIEW_CAMERA, VIEW_DRAWN, VIEW_LENS, VIEW_SIZE};
    use crate::smoke::{mul, Car};
    use crate::smoke_scenes::{car, look, scene};
    use crate::smoke_vk::tests::{halves, host, packed, part, Rig};
    use std::ffi::{c_char, c_void};

    static PICTURE: Mutex<Option<Picture>> = Mutex::new(None);
    static LAST: Mutex<Vec<usize>> = Mutex::new(Vec::new());
    /// WingVIn's answer to the game: its mods first, then the upscaler.
    unsafe extern "C" fn wingvins(context: *mut *mut c_void, desc: *const c_void) -> u32 {
        LAST.lock().unwrap().extend([context as usize, desc as usize]);
        if let (Some(p), Some(f)) = (*PICTURE.lock().unwrap(), wingvin::stand_in::ASKED_FOR.get()) {
            unsafe { f(0, &p) };
        }
        7
    }

    #[repr(C)]
    struct Texture {
        calls: *const [usize; 11],
        desc: Desc,
    }
    unsafe extern "C" fn get_desc(this: *mut c_void, out: *mut Desc) -> *mut Desc {
        unsafe { *out = (*this.cast::<Texture>()).desc };
        out
    }

    static PROC: Mutex<usize> = Mutex::new(0);
    unsafe extern "system" fn proc(device: usize, name: *const c_char) -> Option<unsafe extern "system" fn()> {
        let ask: vk::PFN_vkGetDeviceProcAddr = unsafe { std::mem::transmute(*PROC.lock().unwrap()) };
        unsafe { ask(<vk::Device as vk::Handle>::from_raw(device as u64), name) }
    }

    #[test]
    #[ignore = "needs a graphics card (or a software one)"]
    fn wingvins_picture_gets_the_smoke_and_the_games_call_goes_on_as_it_was() {
        let rig = Rig::new();
        let size = [320u32, 180];
        let car = car([3000.0, -1200.0, 30.6], 0.0, [0.0; 3], 0.0, 14.0);
        let view = look([3005.0, -1208.0, 33.0], [3000.0, -1200.5, 30.9]);
        let (sky, ground) = scene(&view, &car, size);

        // the game: its imports and its camera record
        let mut game = vec![0u64; (VIEWS + 16 * VIEW_SIZE) / 8];
        let base = game.as_mut_ptr() as usize;
        let bytes = unsafe { std::slice::from_raw_parts_mut(base as *mut u8, game.len() * 8) };
        bytes[..0x1000].copy_from_slice(&crate::wing_smoke::tests::program(false));
        const SLOT: usize = 0x610;
        bytes[SLOT..SLOT + 8].copy_from_slice(&(wingvins as *const () as usize).to_le_bytes());
        let mut put = |at: usize, v: &[f32]| v.iter().enumerate().for_each(|(i, x)| bytes[at + i * 4..at + i * 4 + 4].copy_from_slice(&x.to_le_bytes()));
        let record = VIEWS + 3 * VIEW_SIZE;
        for (i, row) in [view.right, view.up, mul(view.fwd, -1.0), view.at].iter().enumerate() {
            put(record + VIEW_CAMERA + i * 16, row);
        }
        put(record + VIEW_LENS, &[0.1, 5000.0, 50.0, 16.0 / 9.0]);
        bytes[VIEW_DRAWN] = 3;
        GAME.store(base, Relaxed);

        wingvin::stand_in::start();
        connect(base).expect("connected");
        let slot = || unsafe { ((base + SLOT) as *const usize).read_volatile() };
        assert_eq!(slot(), dispatch as *const () as usize);

        let calls = [get_desc as *const () as usize; 11];
        let texture = |format, flags| Texture { calls: &calls, desc: Desc { dimension: 3, width: u64::from(size[0]), height: size[1], deep: 1, mips: 1, format, samples: 1, flags, ..Default::default() } };
        let (mut color, mut depth) = (texture(10, 5), texture(19, 2));
        // SAFETY: plain numbers and null pointers.
        let mut d: Upscale = unsafe { std::mem::zeroed() };
        // SAFETY: the kind is the description's first word.
        unsafe { (&raw mut d).cast::<u64>().write(DISPATCH_UPSCALE) };
        d.resources[0].resource = (&raw mut color).cast();
        d.resources[1].resource = (&raw mut depth).cast();
        (d.render, d.upscale, d.planes, d.fov) = (size, [640, 360], [0.1, 5000.0], 50f32.to_radians());
        let call = |d: &Upscale| {
            let f: Dispatch = unsafe { std::mem::transmute(slot()) };
            LAST.lock().unwrap().clear();
            assert_eq!(unsafe { f(8 as *mut _, (d as *const Upscale).cast()) }, 7, "WingVIn's own answer comes back");
            assert_eq!(*LAST.lock().unwrap(), [8, d as *const Upscale as usize], "the call as it came");
        };

        let four = vk::Format::R16G16B16A16_SFLOAT;
        let images = [rig.image(four, size, false), rig.image(vk::Format::D32_SFLOAT_S8_UINT, size, true)];
        let texels = u64::from(size[0] * size[1]);
        let (pixels, depths, back) = (host(&rig, texels * 8), host(&rig, texels * 4), host(&rig, texels * 8));
        let raw = packed(&sky, four);
        unsafe {
            std::ptr::copy_nonoverlapping(raw.as_ptr(), pixels.1, raw.len());
            std::ptr::copy_nonoverlapping(ground.as_ptr().cast::<u8>(), depths.1, ground.len() * 4);
            let name: Vec<u16> = "vulkan-1.dll\0".encode_utf16().collect();
            use windows_sys::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
            *PROC.lock().unwrap() = GetProcAddress(GetModuleHandleW(name.as_ptr()), c"vkGetDeviceProcAddr".as_ptr().cast()).unwrap() as usize;
        }
        use vk::Handle;
        *PICTURE.lock().unwrap() = Some(Picture {
            size: size_of::<Picture>() as u32,
            device: rig.dev.handle().as_raw() as usize,
            physical_device: rig.physical.as_raw() as usize,
            get_device_proc_addr: Some(proc),
            cmd: rig.cmd.as_raw() as usize,
            color_image: images[0].as_raw(),
            color_width: size[0],
            color_height: size[1],
            depth_image: images[1].as_raw(),
            motion_image: 0,
            output_image: 0,
        });
        // One picture through the call; how much of it is not as the game drew it.
        let picture = |d: &Upscale, car: Option<Car>| {
            {
                let mut s = SEEN.lock().unwrap();
                s.push_front(Seen { cam: view.at, car });
                s.truncate(8);
                SEEN_MS.store(tick::now_ms(), Relaxed);
            }
            let general = vk::ImageLayout::GENERAL;
            unsafe {
                rig.whole();
                rig.dev.cmd_copy_buffer_to_image(rig.cmd, pixels.0, images[0], general, &part(size, vk::ImageAspectFlags::COLOR));
                rig.dev.cmd_copy_buffer_to_image(rig.cmd, depths.0, images[1], general, &part(size, vk::ImageAspectFlags::DEPTH));
                rig.whole();
                call(d);
                rig.whole();
                rig.dev.cmd_copy_image_to_buffer(rig.cmd, images[0], general, back.0, &part(size, vk::ImageAspectFlags::COLOR));
                rig.whole();
                rig.go();
                let got = halves(std::slice::from_raw_parts(back.1, raw.len()));
                got.iter().zip(halves(&raw)).filter(|(a, b)| (**a - b).abs() > 0.05).count()
            }
        };

        assert_eq!(picture(&d, Some(car)), 0, "off: nothing is drawn");
        assert_eq!(ASKED.load(Relaxed), 0);
        AMOUNT.store(2, Relaxed);
        let started = Instant::now();
        let mut with = 0;
        while with < 1000 && started.elapsed().as_secs() < 60 {
            with = picture(&d, Some(car));
            assert!(!BROKEN.load(Relaxed), "see the log");
        }
        assert!(with >= 1000, "smoke in the picture: {with}");
        assert_eq!(wing_smoke::why_nothing(ASKED.load(Relaxed), GIVEN.load(Relaxed)), None);
        let with_lens = |fov, planes| {
            let mut other = d;
            (other.fov, other.planes) = (fov, planes);
            other
        };
        // the angle across instead of up, as some games say it
        let across = 2.0 * ((25f32.to_radians()).tan() * 16.0 / 9.0).atan();
        assert!(picture(&with_lens(across, [0.0; 2]), Some(car)) >= 1000);
        // another picture's lens (a phone, a map), another kind of call, another kind of picture: left alone
        assert_eq!(picture(&with_lens(0.3, [0.7, 90.0]), Some(car)), 0);
        let mut other = d;
        unsafe { (&raw mut other).cast::<u64>().write(0x0002_0003) };
        assert_eq!(picture(&other, Some(car)), 0);
        let mut plain = texture(28, 5);
        let mut other = d;
        other.resources[0].resource = (&raw mut plain).cast();
        assert_eq!(picture(&other, Some(car)), 0);
        assert!(!BROKEN.load(Relaxed));
        assert!(NOW.get().is_none(), "nothing is kept after the call");
    }
}
