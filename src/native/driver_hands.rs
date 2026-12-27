//! The driver's hands on the wheel inside the car (see [`crate::hands`]): the game's side of it.
//!
//! Hooked is the game's pose function (game+0x4da5740: skeleton rcx, animation frame rdx, where each bone's values are in
//! it r8), which runs for every person on screen on the game's worker threads: one comparison for all but the player.
//! The player's skeleton comes from the game's own two functions, checked by their first bytes: a person's object from
//! the handle (game+0x526e340) and the skeleton from the object (game+0x4e258a0). Found by VISE (MIT) and gta6-vr
//! (vilaherba-design, GPL-3.0); facts only.
//!
//! The hands are only kept while the game turns the wheel in the car by the real one (`cabin_wheel`): that call comes
//! from the driving animation, so getting out, being dragged out or a crash that throws the driver end it. Aiming or
//! shooting from the car ends it too.

use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicU8, AtomicUsize, Ordering::Acquire, Ordering::Relaxed, Ordering::Release};
use std::sync::Mutex;

use super::hook::Regs;
use super::natives::{self, Native};
use super::{cabin_wheel, image, log, tick};
use crate::hands::{Counts, Hands, Read, Rig};

pub const POSE: usize = 0x4da_5740;
/// push r15; push r14; push r13; push r12: whole instructions, nothing position-dependent.
pub const POSE_PROLOGUE: [u8; 8] = [0x41, 0x57, 0x41, 0x56, 0x41, 0x55, 0x41, 0x54];

const PED_FROM_HANDLE: usize = 0x526_e340;
const PED_FROM_HANDLE_BYTES: [u8; 16] = [0x56, 0x48, 0x83, 0xEC, 0x20, 0xE8, 0x86, 0x8F, 0x1C, 0xFB, 0x48, 0x85, 0xC0, 0x74, 0x1E, 0x48];
const SKELETON_OF_PED: usize = 0x4e2_58a0;
const SKELETON_OF_PED_BYTES: [u8; 16] = [0x56, 0x48, 0x83, 0xEC, 0x20, 0x48, 0x89, 0xCE, 0xE8, 0x43, 0x00, 0x00, 0x00, 0x48, 0x85, 0xC0];

/// Whether the hook is in.
pub static INSTALLED: AtomicBool = AtomicBool::new(false);

/// From the device thread: the setting, with the wheel in the car turning as the real one.
static WANTED: AtomicBool = AtomicBool::new(false);
/// A hand is needed for something else (aiming or shooting from the car).
static BUSY: AtomicBool = AtomicBool::new(false);
/// The player's skeleton, 0 for none: the hook's first test.
static SKELETON: AtomicUsize = AtomicUsize::new(0);
static HANDS: Mutex<Option<Hands>> = Mutex::new(None);
/// When the player's skeleton was posed last (ms).
static POSED_AT: AtomicU64 = AtomicU64::new(0);
/// Poses of the player's skeleton while another one was still being worked on.
static MISSED: AtomicU32 = AtomicU32::new(0);

/// The setting, from the device thread.
pub fn want(on: bool) {
    WANTED.store(on, Relaxed);
}

/// Before the game poses a person, any person.
///
/// # Safety
/// Called only by the hook's thunk, at the entry of game+0x4da5740, with its saved registers.
pub unsafe extern "C" fn before(regs: *mut Regs) {
    // SAFETY: the thunk's saved registers.
    let r = unsafe { &*regs };
    let mine = SKELETON.load(Acquire);
    if mine == 0 || r.rcx as usize != mine {
        return;
    }
    let _inside = super::watchdog::Inside::new(super::watchdog::IN_HANDS);
    let Ok(mut hands) = HANDS.try_lock() else {
        MISSED.fetch_add(1, Relaxed);
        return;
    };
    let Some(h) = hands.as_mut().filter(|h| h.rig().skeleton == mine) else { return };
    let now = tick::now_ms();
    let dt = now.saturating_sub(POSED_AT.swap(now, Relaxed)).min(1000) as f32;
    let angle = cabin_wheel::shown(now).filter(|_| WANTED.load(Relaxed) && !BUSY.load(Relaxed));
    // SAFETY: the function's own arguments, for the skeleton the rig was read from.
    unsafe { h.before_pose(r.rdx as usize, r.r8 as usize, angle, dt) };
}

struct Game;

impl Read for Game {
    fn bytes(&self, at: usize, len: usize) -> Option<Vec<u8>> {
        image::read(at, len)
    }
}

/// 0 not checked, 1 the two functions are where build 1.0.2.1 has them, 2 they are not.
static CHECKED: AtomicU8 = AtomicU8::new(0);

/// The player's skeleton, the way the game's own natives get to it.
///
/// # Safety
/// On a game script thread, inside the game's update (as natives run).
unsafe fn skeleton(ped: [u64; 2]) -> Result<usize, &'static str> {
    let base = image::base();
    let code_is = |at: usize, want: &[u8]| image::read(base + at, want.len()).is_some_and(|b| b == want);
    if CHECKED.load(Relaxed) == 0 {
        let ok = base != 0 && code_is(PED_FROM_HANDLE, &PED_FROM_HANDLE_BYTES) && code_is(SKELETON_OF_PED, &SKELETON_OF_PED_BYTES);
        CHECKED.store(if ok { 1 } else { 2 }, Relaxed);
    }
    if CHECKED.load(Relaxed) != 1 {
        return Err("the game's code for finding a person's skeleton is not as expected");
    }
    // SAFETY: the game's own functions, checked above: the first takes a pointer to the 16-byte handle and gives the
    // person's object or null, the second takes that object and gives its skeleton or null.
    unsafe {
        let from_handle: unsafe extern "C" fn(*const [u64; 2]) -> usize = std::mem::transmute(base + PED_FROM_HANDLE);
        let skeleton_of: unsafe extern "C" fn(usize) -> usize = std::mem::transmute(base + SKELETON_OF_PED);
        let object = from_handle(&ped);
        if object == 0 {
            return Err("the game gives no object for you");
        }
        match skeleton_of(object) {
            0 => Err("you have no skeleton right now"),
            s => Ok(s),
        }
    }
}

/// The game tick's part: finds the player's skeleton and looks whether a hand is needed elsewhere.
#[derive(Default)]
struct Keeper {
    looked: u64,
    asked: u64,
    /// Since when the hands are not wanted (ms).
    unwanted: Option<u64>,
    /// The last thing said about not finding the arms.
    told: String,
    /// What was said about this skeleton: 1 that it works, 2 that it does not.
    said: u8,
}

static KEEPER: Mutex<Option<Keeper>> = Mutex::new(None);

fn forget() {
    SKELETON.store(0, Release);
    if let Ok(mut h) = HANDS.lock() {
        *h = None;
    }
}

/// Every game tick.
///
/// # Safety
/// On a game script thread, inside the game's update.
pub unsafe fn update(driving: bool, now: u64) {
    if !INSTALLED.load(Relaxed) {
        return;
    }
    let Ok(mut keeper) = KEEPER.lock() else { return };
    let k = keeper.get_or_insert_with(Keeper::default);
    if !driving || !WANTED.load(Relaxed) {
        // The hands get their way back first.
        if now.saturating_sub(*k.unwanted.get_or_insert(now)) > 1000 && SKELETON.load(Relaxed) != 0 {
            forget();
            *k = Keeper { unwanted: k.unwanted, ..Keeper::default() };
        }
        return;
    }
    k.unwanted = None;
    if now.saturating_sub(k.asked) < 100 {
        return;
    }
    k.asked = now;
    // SAFETY: the caller's promise; a person = 2 cells, answered by a bool.
    let me = unsafe { natives::call(Native::PLAYER_PED_ID, &[]) }.map(|r| [r[0], r[1]]).filter(|p| *p != [0, 0]);
    let Some(me) = me else { return };
    // SAFETY: as above.
    BUSY.store(unsafe { natives::call(Native::IS_PED_DOING_DRIVEBY, &me) }.is_some_and(|r| r[0] as u8 != 0), Relaxed);
    if now.saturating_sub(k.looked) >= 500 {
        k.looked = now;
        // SAFETY: the caller's promise.
        let found = unsafe { skeleton(me) }.map_err(str::to_string);
        look(k, &Game, found);
    }
    if let Ok(h) = HANDS.lock() {
        if let Some(h) = h.as_ref() {
            tell(k, h);
        }
    }
}

/// Another skeleton than before, or changed: the arms are looked for again.
fn look(k: &mut Keeper, mem: &impl Read, found: Result<usize, String>) {
    let rig = match found {
        Ok(s) if HANDS.lock().is_ok_and(|h| h.as_ref().is_some_and(|h| h.rig().skeleton == s && h.rig().holds(mem))) => return,
        Ok(s) => {
            forget();
            Rig::read(mem, s)
        }
        Err(e) => {
            forget();
            Err(e)
        }
    };
    match rig {
        Ok(rig) => {
            let line = format!("hands on the wheel: the driver's arms are found ({})", rig.describe());
            if k.told != line {
                log::line(&line);
                k.told = line;
            }
            k.said = 0;
            let at = rig.skeleton;
            if let Ok(mut h) = HANDS.lock() {
                *h = Some(Hands::new(rig));
            }
            SKELETON.store(at, Release);
        }
        Err(e) => {
            let line = format!("hands on the wheel: not possible right now ({e}); the hands stay the game's");
            if k.told != line {
                log::line(&line);
                k.told = line;
            }
        }
    }
}

/// So many comparisons without agreement, and the log is told.
const DOUBT: u32 = 100;

fn tell(k: &mut Keeper, h: &Hands) {
    let ((looks, agreed), c) = (h.trial(), h.counts);
    if h.trusted() && k.said != 1 {
        k.said = 1;
        log::line(format!(
            "hands on the wheel: works out the arms as the game does ({agreed} of {looks} looks, {:.1} cm off at most): past a quarter turn the rim slides through the hands",
            c.worst * 100.0
        ));
    } else if !h.trusted() && k.said == 0 && looks >= DOUBT {
        k.said = 2;
        log::line(format!(
            "hands on the wheel: NOT done, the arms are not where the mod works them out to be ({agreed} of {looks} looks agree, {:.1} cm off at most): the hands stay the game's",
            c.worst * 100.0
        ));
    }
}

/// The counts since the last call, for the log.
pub fn report() -> Option<String> {
    let c = std::mem::take(&mut HANDS.lock().ok()?.as_mut()?.counts);
    words(c, MISSED.swap(0, Relaxed))
}

fn words(c: Counts, missed: u32) -> Option<String> {
    (c.poses > 0).then(|| {
        format!(
            "hands on the wheel: kept in place in {} of {} poses; the game had them there in {} of {} looks ({:.1} cm off at most); left to the game: {} arms without values of their own or out of reach, {missed} poses at the same moment",
            c.held,
            c.poses,
            c.written_agreed,
            c.written_looks,
            c.written_worst * 100.0,
            c.refused
        )
    })
}

/// The hook as the game runs it, over a made-up person, on Windows (or under Wine).
#[cfg(all(test, windows))]
mod hooked {
    use super::*;
    use crate::hands::tests::World;
    use crate::native::hook;
    use windows_sys::Win32::System::Memory::{VirtualAlloc, MEM_COMMIT, MEM_RESERVE, PAGE_EXECUTE_READWRITE};

    #[test]
    fn the_players_hands_stay_and_nobody_elses_are_touched() {
        // push r15; r14; r13; r12 | pop r12; r13; r14; r15; ret
        let mut code = POSE_PROLOGUE.to_vec();
        code.extend([0x41, 0x5C, 0x41, 0x5D, 0x41, 0x5E, 0x41, 0x5F, 0xC3]);
        // SAFETY: a fresh page of ours.
        let entry = unsafe {
            let p = VirtualAlloc(std::ptr::null(), 4096, MEM_COMMIT | MEM_RESERVE, PAGE_EXECUTE_READWRITE) as *mut u8;
            std::ptr::copy_nonoverlapping(code.as_ptr(), p, code.len());
            hook::hook_entry(p as usize, &POSE_PROLOGUE, before).unwrap();
            p
        };
        // SAFETY: the code above.
        let game: extern "C" fn(usize, usize, usize, usize) = unsafe { std::mem::transmute(entry) };
        let (mut me, mut other) = (World::new(), World::new());
        let frame = |me: &mut World, other: &mut World, deg: f32| {
            cabin_wheel::show(deg.to_radians(), tick::now_ms());
            for w in [me, other] {
                w.rim = deg.to_radians();
                w.animate();
                let [s, f, m] = w.arguments();
                game(s, f, m, 0);
                w.pose();
            }
        };
        let mut k = Keeper::default();
        frame(&mut me, &mut other, 0.0);
        want(true);
        look(&mut k, &me, Ok(me.arguments()[0]));
        assert!(k.told.contains("the driver's arms are found"), "{}", k.told);
        for i in 0..30 {
            frame(&mut me, &mut other, i as f32);
            assert!(me.untouched() && other.untouched());
        }
        tell(&mut k, HANDS.lock().unwrap().as_ref().unwrap());
        assert_eq!(k.said, 1);
        let there = me.hands_at();
        for deg in [200.0, 300.0, 700.0] {
            frame(&mut me, &mut other, deg);
            assert!(!me.untouched() && other.untouched());
            for (a, b) in me.hands_at().iter().zip(&there) {
                assert!(crate::hands::len(std::array::from_fn(|i| a[i] - b[i])) < 0.001);
            }
        }
        let told = report().unwrap();
        assert!(told.contains("in 3 of 33 poses") && told.contains("in 2 of 2 looks"), "{told}");
        // The skeleton goes away: nothing is touched any more.
        look(&mut k, &me, Err("you have no skeleton right now".into()));
        frame(&mut me, &mut other, 400.0);
        assert!(me.untouched());
        want(false);
    }
}
