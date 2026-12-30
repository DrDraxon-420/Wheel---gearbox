//! WingVIn (PengVIn for Windows) loads a DLL as its mod only when it exports `pengvin_mod_entry`; without it its launcher
//! says "Made for another mod loader". This is that function. It starts nothing: `DllMain` has started the mod by then, as
//! under every loader, and [`super::start`] asks here what the loader said.
//!
//! WingVIn loads its mods while the game is in memory but not running yet, and puts changes of its own into the game's code
//! after that. Its first frame call says that this is over, so our hooks wait for it.
//!
//! The layouts are the start of `HostApi` and all of `ModCallbacks` in its `crates/pengvin-mod` (mod interface 1, MIT, see
//! licenses/PengVIn-mod-MIT.txt), and the front of its table for code near the game (`code`, since interface 1.6).
//!
//! That table is there for the hooks. By its first frame the game has taken every free address within a jump's reach of
//! its code (0.64.0's log: "no free page near the image" for every hook), so the pages for our thunks are taken in
//! [`pengvin_mod_entry`], before the game runs. WingVIn also writes the hooks, with the game's threads stopped its way.

use std::sync::atomic::{AtomicBool, AtomicU8, AtomicUsize, Ordering::{Acquire, Relaxed, Release}};
use std::sync::OnceLock;
use std::time::{Duration, Instant};

use super::hook::{self, Prepared};
use super::{image, log, xinput};
use crate::seats::SeatPad;

/// The mod interface this is written for; the host refuses to change it without a new number.
const INTERFACE: u32 = 1;

#[repr(C)]
#[derive(Clone, Copy)]
pub struct Text {
    data: *const u8,
    len: usize,
}

/// The first fields of what the host hands over. `size` says how much there is.
#[repr(C)]
pub struct Host {
    interface: u32,
    size: u32,
    game: usize,
    game_size: u32,
    game_stamp: u32,
    mod_id: Text,
    data_dir: Text,
    ctx: usize,
    log: unsafe extern "C" fn(usize, u8, Text),
}

/// Where [`Code`] lies in what the host hands over.
const CODE_AT: usize = 1336;

/// The front of the host's table for code near the game. All of it may be called from any thread.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Code {
    ctx: usize,
    alloc: unsafe extern "C" fn(usize, usize, u32) -> usize,
    protect: unsafe extern "C" fn(usize, usize, usize, u32) -> bool,
    free: usize,
    patch: unsafe extern "C" fn(usize, *const Patch, usize, u32) -> u32,
}

/// One change of the game's code, lent for the call.
#[repr(C)]
pub struct Patch {
    size: u32,
    len: u32,
    at: usize,
    expected: usize,
    bytes: *const u8,
    previous: usize,
}

/// Where [`World`] lies in what the host hands over.
const WORLD_AT: usize = 648;

/// The host's table for the game's files and pictures, as far as it is used. May be called from any thread.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct World {
    ctx: usize,
    /// Files: not used.
    others: [usize; 4],
    before_upscaling: unsafe extern "C" fn(usize, BeforeUpscaling, usize) -> u64,
    not_any_more: usize,
}

/// The game's picture on its way to WingVIn's upscaler, all Vulkan.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Picture {
    pub size: u32,
    pub device: usize,
    pub physical_device: usize,
    pub get_device_proc_addr: Option<unsafe extern "system" fn(usize, *const core::ffi::c_char) -> Option<unsafe extern "system" fn()>>,
    /// A command buffer that is being recorded.
    pub cmd: usize,
    pub color_image: u64,
    pub color_width: u32,
    pub color_height: u32,
    pub depth_image: u64,
    pub motion_image: u64,
    pub output_image: u64,
}
pub type BeforeUpscaling = unsafe extern "C" fn(usize, *const Picture);

static WORLD: OnceLock<World> = OnceLock::new();

/// Has WingVIn call `f` with every picture, just before its upscaler (FSR or DLSS) takes it.
pub fn before_upscaling(f: BeforeUpscaling) -> Result<(), String> {
    let w = WORLD.get().ok_or("this WingVIn does not hand its pictures to mods: it is too old")?;
    // SAFETY: the host's own function, with its own context.
    match unsafe { (w.before_upscaling)(w.ctx, f, 0) } {
        0 => Err("WingVIn refused to hand its pictures over".into()),
        _ => Ok(()),
    }
}

/// Puts `new` in the place of the address kept at `at` in the game, if `old` still stands there.
pub fn exchange(at: usize, old: usize, new: usize) -> Result<(), String> {
    let c = CODE.get().ok_or("this WingVIn does not let mods change the game: it is too old")?;
    let (old, new) = (old.to_le_bytes(), new.to_le_bytes());
    let patch = Patch { size: size_of::<Patch>() as u32, len: 8, at, expected: old.as_ptr() as usize, bytes: new.as_ptr(), previous: 0 };
    // SAFETY: as in `write`.
    match unsafe { apply(c, &[patch]) } {
        WRITTEN => Ok(()),
        answer => Err(format!("WingVIn did not exchange the address at {at:#x}, its answer: {answer}")),
    }
}

/// Asks again while a thread stands in the way.
unsafe fn apply(c: &Code, patches: &[Patch]) -> u32 {
    let mut answer = BUSY;
    for _ in 0..100 {
        // SAFETY: the host's own function; the patches and their bytes live through the call.
        answer = unsafe { (c.patch)(c.ctx, patches.as_ptr(), patches.len(), 4) };
        if answer != BUSY {
            break;
        }
        std::thread::sleep(Duration::from_millis(2));
    }
    answer
}

const WRITTEN: u32 = 0;
/// A thread stood in the bytes all along.
const BUSY: u32 = 3;
const READ_WRITE: u32 = 0x04;
const EXECUTE_READ: u32 = 0x20;

/// Room for our thunks, a page each. About 75 are used, most of them for the wheel's buttons (`actions`, `padwriter`).
const PAGES: usize = 256;

static CODE: OnceLock<Code> = OnceLock::new();
/// The kept pages, for the log (it is not open yet when they are taken).
static KEPT_AT: AtomicUsize = AtomicUsize::new(0);

type Frame = unsafe extern "C" fn(usize, u32, f64, bool);
type Gamepad = unsafe extern "C" fn(usize, u32, bool, *mut SeatPad) -> u32;

/// What the host calls later; all of it may stay empty.
#[repr(C)]
pub struct Callbacks {
    size: u32,
    user: usize,
    frame: Option<Frame>,
    /// Overlay, key and mouse: not used.
    others: [usize; 3],
    gamepad: Option<Gamepad>,
    shutdown: usize,
}

const NOT_ASKED: u8 = 0;
const TAKEN: u8 = 1;
const REFUSED: u8 = 2;

/// What [`pengvin_mod_entry`] answered.
static ANSWER: AtomicU8 = AtomicU8::new(NOT_ASKED);
static GAME: AtomicUsize = AtomicUsize::new(0);
static FRAME_SEEN: AtomicBool = AtomicBool::new(false);

/// Kept in the process' environment, which every copy of this DLL in it can read.
const LOADED: &str = "WHEEL_GEARBOX_LOADED_IN";

/// This process runs under WingVIn, which took the mod.
pub fn hosted() -> bool {
    ANSWER.load(Acquire) == TAKEN
}

/// WingVIn was told no (another game version, or a second copy of this DLL): this copy must not touch the game.
pub fn refused() -> bool {
    ANSWER.load(Acquire) == REFUSED
}

/// Where WingVIn put the game.
pub fn game() -> usize {
    GAME.load(Relaxed)
}

/// Whether the call that comes back to `ret` is the game's own: its code, or its script modules on its heap. WingVIn and
/// the mods lie above both.
fn is_game_code(ret: usize) -> bool {
    (0x1_0000..0x5000_0000_0000).contains(&ret)
}

/// Under WingVIn, whether a call of a game function was made by WingVIn or another mod. It guards such calls: one that
/// goes wrong is cut off without a word, and work of ours inside it would never finish. Always no under other loaders.
pub fn a_guarded_call(ret: usize) -> bool {
    if !hosted() || is_game_code(ret) {
        return false;
    }
    static TOLD: AtomicBool = AtomicBool::new(false);
    if !TOLD.swap(true, Relaxed) {
        log::line("frame tick: WingVIn or another mod asked for the player too; the tick runs on the game's own calls only");
    }
    true
}

/// Takes the pages for the thunks. Called before the game runs.
fn take_pages(game: usize, size: usize) {
    const LEN: usize = PAGES * 4096;
    // SAFETY: the host's own function, with its own context.
    let theirs = CODE.get().map(|c| unsafe { (c.alloc)(c.ctx, LEN, READ_WRITE) }).filter(|&at| at != 0);
    if let Some(at) = theirs.or_else(|| hook::block_beside(game..game + size, LEN)) {
        hook::keep(at, LEN);
        KEPT_AT.store(at, Relaxed);
    }
}

/// Makes a page of ours that came from WingVIn code. False for any other page, and under other loaders.
pub fn seal(page: usize, len: usize) -> bool {
    // SAFETY: the host's own function; it looks the page up among those it gave us.
    CODE.get().is_some_and(|c| unsafe { (c.protect)(c.ctx, page, len, EXECUTE_READ) })
}

/// Has WingVIn write the hooks, all or none, while the game's threads stand still outside of them. False when it did not
/// (the log says why), and under other loaders.
///
/// # Safety
/// As [`hook::commit`].
pub unsafe fn write(hooks: &[Prepared]) -> bool {
    let Some(c) = CODE.get() else { return false };
    let patches: Vec<Patch> = hooks
        .iter()
        .map(|h| Patch { size: size_of::<Patch>() as u32, len: h.bytes.len() as u32, at: h.at, expected: 0, bytes: h.bytes.as_ptr(), previous: 0 })
        .collect();
    // SAFETY: the caller's promise.
    let answer = unsafe { apply(c, &patches) };
    let (used, left) = hook::kept();
    log::line(match answer {
        WRITTEN => format!("WingVIn: it wrote {} hooks; {used} kept pages used, {left} left", hooks.len()),
        _ => format!("WingVIn: it did not write the {} hooks (its answer: {answer}); trying it our own way", hooks.len()),
    });
    answer == WRITTEN
}

/// Waits until the game draws its first frame with scripts, or `most` is over. Whether the frame came.
pub fn wait_for_a_frame(most: Duration) -> bool {
    let from = Instant::now();
    while !FRAME_SEEN.load(Relaxed) {
        if from.elapsed() > most {
            return false;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    true
}

unsafe extern "C" fn frame(_user: usize, _frame: u32, _dt: f64, _player_ready: bool) {
    FRAME_SEEN.store(true, Relaxed);
}

/// A controller on its way to the game. What we take out or add is written into `pad`; the answer is what WingVIn should
/// take out besides.
unsafe extern "C" fn gamepad(_user: usize, slot: u32, connected: bool, pad: *mut SeatPad) -> u32 {
    // SAFETY: WingVIn's own struct, ours to change during the call.
    if let Some(pad) = unsafe { pad.as_mut() } {
        xinput::seat(slot as usize, connected, pad);
    }
    0
}

/// Why the mod does not start here, if it does not.
fn why_not(stamp: u32, size: u32, second: bool) -> Option<String> {
    if (stamp, size) != (image::TIMESTAMP, image::IMAGE_SIZE) {
        return Some(format!("made for GTA VI {}; this is another version of the game", image::BUILD));
    }
    second.then(|| "another copy of this mod is loaded already: keep only one in the mods folder".into())
}

/// WingVIn's way in. Its loader calls it once, before the game runs.
///
/// # Safety
/// Called by the host with its own table and callbacks, as its `EntryFn` says.
#[no_mangle]
pub unsafe extern "C" fn pengvin_mod_entry(host: *const Host, callbacks: *mut Callbacks) -> bool {
    if host.is_null() || callbacks.is_null() {
        return false;
    }
    // SAFETY: the host's table and callbacks; both sizes are looked at before anything behind them.
    let (interface, size, room) = unsafe { ((*host).interface, (*host).size as usize, (*callbacks).size as usize) };
    if interface != INTERFACE || size < size_of::<Host>() || room < size_of::<Callbacks>() {
        ANSWER.store(REFUSED, Release);
        return false;
    }
    // SAFETY: only where the host says its table reaches that far. Its functions stay valid while the mod is loaded.
    let code = (size >= CODE_AT + size_of::<Code>()).then(|| unsafe { host.cast::<u8>().add(CODE_AT).cast::<Code>().read() });
    // SAFETY: as above.
    let world = (size >= WORLD_AT + size_of::<World>()).then(|| unsafe { host.cast::<u8>().add(WORLD_AT).cast::<World>().read() });
    // SAFETY: at least that large, and the host's to read during this call.
    let host = unsafe { &*host };
    let me = std::process::id().to_string();
    let second = std::env::var(LOADED).is_ok_and(|p| p == me);
    let why = why_not(host.game_stamp, host.game_size, second);
    let said = why.clone().unwrap_or_else(|| format!("{} {} loaded; its own log is {} in the folder beside the DLL", super::NAME, super::VERSION, super::LOG_FILE));
    // 0 is an error, 2 a plain line.
    // SAFETY: the host's own function; the text is only read during the call.
    unsafe { (host.log)(host.ctx, if why.is_some() { 0 } else { 2 }, Text { data: said.as_ptr(), len: said.len() }) };
    if why.is_some() {
        ANSWER.store(REFUSED, Release);
        return false;
    }
    std::env::set_var(LOADED, me);
    GAME.store(host.game, Relaxed);
    if let Some(code) = code {
        let _ = CODE.set(code);
    }
    if let Some(world) = world {
        let _ = WORLD.set(world);
    }
    take_pages(host.game, host.game_size as usize);
    // SAFETY: large enough, and the host's for us to fill in.
    unsafe {
        (*callbacks).frame = Some(frame);
        (*callbacks).gamepad = Some(gamepad);
    }
    ANSWER.store(TAKEN, Release);
    true
}

/// The part of the start that only WingVIn needs: whether to go on, and where the game is.
pub fn settle(found: usize) -> Option<usize> {
    if refused() {
        log::line("WingVIn: this copy stays off (another game version, or a second copy of the mod; WingVIn's own log for this mod says which)");
        return None;
    }
    if !hosted() {
        return Some(found);
    }
    log::line("loader: WingVIn, through its own start function. Waiting for the game's first frame before anything is hooked");
    log::line(match (KEPT_AT.load(Relaxed), CODE.get()) {
        (0, _) => "WingVIn: no room for hooks beside the game, even before it ran; they are looked for again now".to_string(),
        (at, Some(_)) => format!("WingVIn: {PAGES} pages for hooks kept at {at:#x} before the game ran"),
        (at, None) => format!("WingVIn: {PAGES} pages for hooks kept at {at:#x} before the game ran (an older WingVIn: taken without its help)"),
    });
    const MOST: Duration = Duration::from_secs(120);
    if wait_for_a_frame(MOST) {
        log::line("WingVIn: the game runs");
    } else {
        log::line(format!("WingVIn: no frame from it in {} s; going on without", MOST.as_secs()));
    }
    let base = game();
    if base != 0 && base != found {
        log::line(format!("WingVIn: it has the game at {base:#x}, not at {found:#x}; its word counts"));
        image::set_base(base);
        return Some(base);
    }
    Some(found)
}

/// A stand-in for WingVIn, for the test of the smoke's way through it.
#[cfg(all(test, windows))]
pub mod stand_in {
    use super::*;
    pub static ASKED_FOR: OnceLock<BeforeUpscaling> = OnceLock::new();

    unsafe extern "C" fn patch(_: usize, p: *const Patch, count: usize, _: u32) -> u32 {
        // SAFETY: the test's own memory.
        unsafe {
            let p = &*p;
            assert_eq!((count, p.len, p.at % 8), (1, 8, 0));
            if *(p.at as *const u64) != (p.expected as *const u64).read_unaligned() {
                return 2;
            }
            *(p.at as *mut u64) = p.bytes.cast::<u64>().read_unaligned();
        }
        WRITTEN
    }
    unsafe extern "C" fn register(_: usize, f: BeforeUpscaling, _: usize) -> u64 {
        let _ = ASKED_FOR.set(f);
        1
    }
    unsafe extern "C" fn alloc(_: usize, _: usize, _: u32) -> usize {
        0
    }
    unsafe extern "C" fn protect(_: usize, _: usize, _: usize, _: u32) -> bool {
        false
    }
    pub fn start() {
        let _ = CODE.set(Code { ctx: 0, alloc, protect, free: 0, patch });
        let _ = WORLD.set(World { ctx: 0, others: [0; 4], before_upscaling: register, not_any_more: 0 });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::mem::offset_of;

    #[test]
    fn wingvin_reads_the_same_places_as_we_do() {
        // From the layout test of its crates/pengvin-mod/src/lib.rs.
        assert_eq!([offset_of!(Host, size), offset_of!(Host, game), offset_of!(Host, game_size), offset_of!(Host, game_stamp)], [4, 8, 16, 20]);
        assert_eq!([offset_of!(Host, mod_id), offset_of!(Host, data_dir), offset_of!(Host, ctx), offset_of!(Host, log)], [24, 40, 56, 64]);
        assert_eq!([offset_of!(Code, alloc), offset_of!(Code, protect), offset_of!(Code, patch)], [8, 16, 32]);
        assert_eq!([offset_of!(Patch, at), offset_of!(Patch, expected), offset_of!(Patch, bytes), size_of::<Patch>()], [8, 16, 24, 40]);
        // From its crates/pengvin-mod/src/events.rs and the place of `world` in `HostApi`.
        assert_eq!([WORLD_AT + offset_of!(World, before_upscaling), WORLD_AT + size_of::<World>()], [688, 704]);
        assert_eq!([offset_of!(Picture, device), offset_of!(Picture, get_device_proc_addr), offset_of!(Picture, cmd), offset_of!(Picture, color_image)], [8, 24, 32, 40]);
        assert_eq!([offset_of!(Picture, color_width), offset_of!(Picture, depth_image), offset_of!(Picture, output_image), size_of::<Picture>()], [48, 56, 72, 80]);
        assert_eq!([offset_of!(Callbacks, user), offset_of!(Callbacks, frame), offset_of!(Callbacks, gamepad), size_of::<Callbacks>()], [8, 16, 48, 64]);
    }

    /// Work inside a call WingVIn guards can be cut off halfway; the tick would then wait for itself for the rest of the run.
    #[test]
    fn the_tick_does_not_run_inside_a_call_wingvin_can_cut_off() {
        assert!(is_game_code(0x1_4450_4480) && is_game_code(0x23_4567_89AB), "the game and its scripts");
        assert!(!is_game_code(0x7FF6_1234_5678), "WingVIn and the mods");
        assert!(!a_guarded_call(0x7FF6_1234_5678), "other loaders: every call counts, as before");
    }

    #[test]
    fn two_copies_or_another_game_version_do_not_start() {
        assert_eq!(why_not(image::TIMESTAMP, image::IMAGE_SIZE, false), None);
        assert!(why_not(image::TIMESTAMP, image::IMAGE_SIZE, true).is_some_and(|w| w.contains("another copy")));
        assert!(why_not(image::TIMESTAMP + 1, image::IMAGE_SIZE, false).is_some_and(|w| w.contains("another version")));
    }
}
