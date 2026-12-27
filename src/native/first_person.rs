//! First person in the car: the switch into and out of the game's first person view for the change camera button.
//!
//! The view is a number in the game's view object (accessor game+0x5073c20, +0x98), 2 = first person. jaxe and WheelFFB
//! both switch by writing it on the camera's thread; so does this, once per press. In first person it is done where
//! every finished camera goes through one call, game+0x420c5a1 to game+0xfbcf70 (reqlay's fp-drivecam, MIT, also in
//! WheelFFB). That call runs in first person only (his logs of 2026-12-27), so from outside it is done from the outside
//! camera's update (`camera::auto_center`): without that the button never knew the view outside, and left first person
//! out. The camera itself is not touched. jaxe leaves a first person view it did not start alone, but one it did start
//! (its V key, or its own setting) it puts back: then its V key is tapped once, which is how it is told to let go.

use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicU8, AtomicUsize, Ordering::Relaxed};

use super::hook::{self, Prepared, Regs};
use super::{image, log, tick};
use crate::drive_cam::{self, Step};

const FINALIZE_CALL: usize = 0x420_c5a1;
const FINALIZE: usize = 0xfb_cf70;
const VIEW_OBJECT: usize = 0x507_3c20;
const VIEW: usize = 0x98;
/// 1 while the game waits to go back into first person by itself.
const RETURNS: usize = 0xd4;
const FIRST_PERSON: u32 = 2;
/// The director whose camera is on the screen, and the one of normal play.
const DIRECTOR_ON: usize = 0x98c_14e8;
const DIRECTOR_PLAY: usize = 0x99f_ece8;

pub static INSTALLED: AtomicBool = AtomicBool::new(false);
static BASE: AtomicUsize = AtomicUsize::new(0);

/// 0 nothing, 1 into first person, 2 out of it.
static ASKED: AtomicU8 = AtomicU8::new(0);

/// The view number as last seen, and when (ms). `u32::MAX`: not known.
static SEEN: AtomicU32 = AtomicU32::new(u32::MAX);
static SEEN_AT: AtomicU64 = AtomicU64::new(0);
/// The outside view to go back to.
static OUTSIDE: AtomicU32 = AtomicU32::new(0);
/// The view object could not be used.
static NO_VIEW: AtomicBool = AtomicBool::new(false);
static VIEW_CHECKED: AtomicBool = AtomicBool::new(false);

// For the log: cameras finished, and those of normal play.
static RUNS: AtomicU32 = AtomicU32::new(0);
static PLAY: AtomicU32 = AtomicU32::new(0);
/// Outside camera updates that read the view, and those of them outside normal play.
static OUTSIDE_RUNS: AtomicU32 = AtomicU32::new(0);
static OUTSIDE_NOT_PLAY: AtomicU32 = AtomicU32::new(0);

/// Checks the game's code and prepares the call.
///
/// # Safety
/// `base` is the mapped game image.
pub unsafe fn prepare(base: usize) -> anyhow::Result<Prepared> {
    BASE.store(base, Relaxed);
    // SAFETY: the caller's image; the call itself is checked in there.
    unsafe { hook::prepare_call_with_rsi(base + FINALIZE_CALL, base + FINALIZE, before) }
}

/// The view on the screen is the game's normal play, not a cutscene's or a script's camera.
unsafe fn in_play(base: usize) -> bool {
    // SAFETY: two pointers in the game's own data.
    let (on, play) = unsafe { (((base + DIRECTOR_ON) as *const usize).read_volatile(), ((base + DIRECTOR_PLAY) as *const usize).read_volatile()) };
    on != 0 && on == play
}

/// The game's view object, checked once.
unsafe fn view_object(base: usize) -> Option<usize> {
    if NO_VIEW.load(Relaxed) {
        return None;
    }
    // SAFETY: the game's own accessor, no arguments, on the camera's thread (jaxe calls it from there too).
    let vs = unsafe { std::mem::transmute::<usize, extern "C" fn() -> usize>(base + VIEW_OBJECT)() };
    // (nothing there yet, while the game loads: asked again next time)
    if vs != 0 && !VIEW_CHECKED.swap(true, Relaxed) {
        let mode = image::read(vs.wrapping_add(VIEW), 4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]));
        let ok = vs != 0 && image::readable(vs, 0x100) && mode.is_some_and(|m| m < 16);
        NO_VIEW.store(!ok, Relaxed);
        log::line(if ok {
            format!("first person: the game's view object is there (view {})", mode.unwrap_or(0))
        } else {
            format!("first person: the game's view object is not as expected (view {mode:?}): the camera button leaves first person out")
        });
        return ok.then_some(vs);
    }
    (vs != 0).then_some(vs)
}

/// Before the game finishes a camera.
///
/// # Safety
/// Called only by the call's thunk, on the game's camera thread; the caller's rsi, the camera, is not used.
unsafe extern "C" fn before(_regs: *mut Regs, _cam: u64) {
    let _inside = super::watchdog::Inside::new(super::watchdog::IN_CAMERA);
    let base = BASE.load(Relaxed);
    let now = tick::now_ms();
    RUNS.fetch_add(1, Relaxed);
    // SAFETY: the game's image, on its camera thread.
    unsafe {
        if !in_play(base) {
            return;
        }
        PLAY.fetch_add(1, Relaxed);
        if let Some(vs) = view_object(base) {
            view(vs, now);
        }
    }
}

/// Every update of the outside camera: the view is read, and switched when asked, there too.
///
/// # Safety
/// On the game's camera thread, from the outside camera's update.
pub unsafe fn from_outside(now: u64) {
    let base = BASE.load(Relaxed);
    if base == 0 || !INSTALLED.load(Relaxed) {
        return;
    }
    // SAFETY: the game's image (its build is checked before the hooks go in), on its camera thread.
    unsafe {
        // (only counted: this update is the driving camera's own, whatever else is on the screen)
        if !in_play(base) {
            OUTSIDE_NOT_PLAY.fetch_add(1, Relaxed);
        }
        if let Some(vs) = view_object(base) {
            OUTSIDE_RUNS.fetch_add(1, Relaxed);
            view(vs, now);
        }
    }
}

/// Reads the view, and switches it when asked.
///
/// # Safety
/// `vs` is the game's view object, on the camera's thread.
unsafe fn view(vs: usize, now: u64) {
    let at = (vs + VIEW) as *mut u32;
    // SAFETY: the caller's promise.
    let mode = unsafe { at.read_volatile() };
    if mode != FIRST_PERSON {
        OUTSIDE.store(mode, Relaxed);
    }
    let want = match ASKED.swap(0, Relaxed) {
        1 => FIRST_PERSON,
        2 => {
            let returns = (vs + RETURNS) as *mut u8;
            // SAFETY: as above: the byte jaxe clears when it leaves first person.
            unsafe {
                if returns.read_volatile() == 1 {
                    returns.write_volatile(0);
                }
            }
            if mode == FIRST_PERSON { OUTSIDE.load(Relaxed) } else { mode }
        }
        _ => mode,
    };
    if want != mode {
        // SAFETY: as above.
        unsafe { at.write_volatile(want) };
    }
    SEEN.store(want, Relaxed);
    SEEN_AT.store(now, Relaxed);
}

/// The counts since the last call, for the log.
pub fn report() -> Option<String> {
    let (runs, play) = (RUNS.swap(0, Relaxed), PLAY.swap(0, Relaxed));
    let view = match SEEN.load(Relaxed) {
        u32::MAX => "not known".to_string(),
        FIRST_PERSON => "first person".to_string(),
        v => format!("outside {v}"),
    };
    let (outside, not_play) = (OUTSIDE_RUNS.swap(0, Relaxed), OUTSIDE_NOT_PLAY.swap(0, Relaxed));
    (runs + outside > 0 && tick::my_car() != 0).then(|| {
        format!("first person: the game finished {runs} cameras, {play} of them in normal play; the outside camera read the view {outside} times ({not_play} of them not in normal play); the view is {view}")
    })
}

/// What the device thread should do about first person this pass.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Act {
    Nothing,
    Ask(u8),
    /// Something holds first person: its own key has to let go.
    TapKey,
    GiveUp,
}

/// The change camera button, on the device thread.
#[derive(Default)]
pub struct Switch {
    /// We put the player into first person: getting out of the car ends it.
    ours: bool,
    /// Going in or out since (ms): into first person or not, and whether the key was tapped.
    going: Option<(bool, u64, bool)>,
}

impl Switch {
    /// Long enough for the camera to have switched, and for a loader to have put its own view back.
    const SETTLED: u64 = 400;

    /// A press: the next camera. The answer is whether the drift camera is on now, and what to call the new camera.
    pub fn press(&mut self, drift: bool, now: u64) -> (bool, &'static str) {
        let first = in_first_person(now);
        let step = drive_cam::next(first == Some(true), drift, first.is_some());
        match step {
            Step::Outside { drift } => {
                if first.is_none() {
                    log::line(format!(
                        "camera button: first person is left out: {}",
                        if NO_VIEW.load(Relaxed) { "the game's view object is not as expected" } else if !INSTALLED.load(Relaxed) { "its hook is not in" } else { "the game has not told its view in the last half second" }
                    ));
                }
                if first == Some(true) {
                    self.go(false, now);
                }
                (drift, if drift { "drift camera" } else { "normal camera" })
            }
            Step::FirstPerson => {
                self.go(true, now);
                (false, "first person")
            }
        }
    }

    fn go(&mut self, inside: bool, now: u64) {
        self.ours = inside;
        self.going = Some((inside, now, false));
        ASKED.store(if inside { 1 } else { 2 }, Relaxed);
    }

    fn decide(&mut self, in_car: bool, first: Option<bool>, now: u64) -> Act {
        if let Some((inside, since, tapped)) = self.going {
            if now.saturating_sub(since) < Self::SETTLED {
                return Act::Nothing;
            }
            if first == Some(inside) || first.is_none() {
                self.going = None;
            } else if inside || tapped {
                self.going = None;
                self.ours = false;
                return Act::GiveUp;
            } else {
                self.going = Some((inside, now, true));
                return Act::TapKey;
            }
        }
        if self.ours && !in_car && first == Some(true) {
            self.ours = false;
            self.going = Some((false, now, false));
            return Act::Ask(2);
        }
        if first == Some(false) {
            self.ours = false;
        }
        Act::Nothing
    }

    /// One pass.
    pub fn step(&mut self, in_car: bool, game_focused: bool, now: u64) {
        match self.decide(in_car, in_first_person(now), now) {
            Act::Nothing => {}
            Act::Ask(what) => ASKED.store(what, Relaxed),
            Act::TapKey => {
                let tapped = game_focused && loader_is_jaxe() && tap_v();
                log::line(if tapped {
                    "camera button: jaxe holds first person itself; tapped its camera key (V) to let go"
                } else {
                    "camera button: something else holds first person; its own key has to let go"
                });
                if !tapped {
                    self.going = None;
                    super::overlay::message("first person is held by the loader: use its own camera key", 3.0);
                }
            }
            Act::GiveUp => {
                log::line("camera button: the game did not change the view");
                super::overlay::message("the game did not change the camera", 2.0);
            }
        }
    }
}

/// Whether the game is in first person; `None` when that is not known right now.
fn in_first_person(now: u64) -> Option<bool> {
    let fresh = INSTALLED.load(Relaxed) && !NO_VIEW.load(Relaxed) && now.saturating_sub(SEEN_AT.load(Relaxed)) < 500;
    let seen = SEEN.load(Relaxed);
    (fresh && seen != u32::MAX).then_some(seen == FIRST_PERSON)
}

/// Whether the program runs from a jaxe folder (it ships as `jaxe\bin`).
fn loader_is_jaxe() -> bool {
    static IS: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *IS.get_or_init(|| std::env::current_exe().is_ok_and(|p| p.to_string_lossy().to_ascii_lowercase().contains("jaxe")))
}

/// Presses and lets go of V, jaxe's camera key as it comes.
fn tap_v() -> bool {
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{SendInput, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYEVENTF_KEYUP};
    const V: (u16, u16) = (0x56, 0x2F);
    let key = |flags| INPUT { r#type: INPUT_KEYBOARD, Anonymous: INPUT_0 { ki: KEYBDINPUT { wVk: V.0, wScan: V.1, dwFlags: flags, time: 0, dwExtraInfo: 0 } } };
    let both = [key(0), key(KEYEVENTF_KEYUP)];
    // SAFETY: two filled-in key events of ours.
    unsafe { SendInput(2, both.as_ptr(), std::mem::size_of::<INPUT>() as i32) == 2 }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    #[test]
    fn a_view_jaxe_holds_gets_its_key_once_and_no_more() {
        let mut s = Switch { ours: false, going: Some((false, 1000, false)) };
        assert_eq!(s.decide(true, Some(true), 1200), Act::Nothing, "not settled yet");
        assert_eq!(s.decide(true, Some(true), 1450), Act::TapKey);
        assert_eq!(s.decide(true, Some(true), 1500), Act::Nothing);
        assert_eq!(s.decide(true, Some(true), 1900), Act::GiveUp, "never a second tap");
        assert_eq!(s.decide(true, Some(true), 5000), Act::Nothing);
        // the usual way: it is out at once
        let mut s = Switch { ours: false, going: Some((false, 1000, false)) };
        assert_eq!(s.decide(true, Some(false), 1450), Act::Nothing);
        assert!(s.going.is_none());
    }

    #[test]
    fn first_person_from_the_button_ends_with_the_drive() {
        let mut s = Switch { ours: true, going: None };
        assert_eq!(s.decide(true, Some(true), 9000), Act::Nothing);
        assert_eq!(s.decide(false, Some(true), 9100), Act::Ask(2));
        assert_eq!(s.decide(false, Some(false), 9600), Act::Nothing);
        // first person by the loader's own key is none of ours, on foot or not
        let mut s = Switch::default();
        assert_eq!(s.decide(false, Some(true), 9000), Act::Nothing);
        // out by that key: it is not ours any more
        let mut s = Switch { ours: true, going: None };
        assert_eq!(s.decide(true, Some(false), 9000), Act::Nothing);
        assert_eq!(s.decide(false, Some(true), 9100), Act::Nothing);
    }

    /// (the view and what is asked of it are the mod's one and only)
    static VIEW_IS_OURS: Mutex<()> = Mutex::new(());

    /// His log of 2026-12-27: from outside the button went between normal and drift only. The view was read in first person
    /// alone, so from outside it was not known. Now the outside camera's update reads it.
    #[test]
    fn the_button_reaches_first_person_from_outside_and_goes_round() {
        let _one = VIEW_IS_OURS.lock().unwrap_or_else(|e| e.into_inner());
        INSTALLED.store(true, Relaxed);
        let mut obj = vec![0u32; 64];
        obj[VIEW / 4] = 1;
        let vs = obj.as_mut_ptr() as usize;
        let mode = |o: &Vec<u32>| unsafe { std::ptr::read_volatile(&o[VIEW / 4]) };
        let (mut s, mut drift, mut names) = (Switch::default(), false, Vec::new());
        for press in 0..7u64 {
            let now = 100_000 + press * 2000;
            // SAFETY: an object of ours, as big as the game's fields used; what the outside camera's update does.
            unsafe { view(vs, now) };
            let (d, name) = s.press(drift, now + 10);
            drift = d;
            names.push(name);
            unsafe { view(vs, now + 40) };
            assert_eq!(mode(&obj), if name == "first person" { FIRST_PERSON } else { 1 }, "{names:?}");
            assert_eq!(s.decide(true, in_first_person(now + 450), now + 450), Act::Nothing, "{names:?}");
        }
        assert_eq!(names, ["drift camera", "first person", "normal camera", "drift camera", "first person", "normal camera", "drift camera"]);
        // nothing read for a while (a menu, a cutscene): first person is left out
        assert_eq!(s.press(true, 200_000), (false, "normal camera"));
        INSTALLED.store(false, Relaxed);
    }

    #[test]
    fn the_view_is_written_once_per_press_and_goes_back_to_what_it_was() {
        let _one = VIEW_IS_OURS.lock().unwrap_or_else(|e| e.into_inner());
        let mut obj = vec![0u32; 64];
        obj[VIEW / 4] = 1;
        let vs = obj.as_mut_ptr() as usize;
        let mode = |o: &Vec<u32>| unsafe { std::ptr::read_volatile(&o[VIEW / 4]) };
        // SAFETY: an object of ours, as big as the game's fields used.
        unsafe {
            view(vs, 10);
            ASKED.store(1, Relaxed);
            view(vs, 20);
            assert_eq!(mode(&obj), FIRST_PERSON);
            obj[VIEW / 4] = 0; // the game goes elsewhere by itself: not fought
            view(vs, 30);
            assert_eq!(mode(&obj), 0);
            obj[VIEW / 4] = FIRST_PERSON;
            view(vs, 40);
            (vs as *mut u8).add(RETURNS).write_volatile(1);
            ASKED.store(2, Relaxed);
            view(vs, 50);
            assert_eq!(mode(&obj), 0, "the last outside view");
            assert_eq!((vs as *const u8).add(RETURNS).read_volatile(), 0);
        }
    }
}

/// The call as the game makes it, with stand-ins for the function and the camera, on Windows (or under Wine).
#[cfg(all(test, windows))]
mod hooked {
    use super::*;
    use windows_sys::Win32::System::Memory::{VirtualAlloc, MEM_COMMIT, MEM_RESERVE, PAGE_EXECUTE_READWRITE};

    static CAM: AtomicU64 = AtomicU64::new(0);

    unsafe extern "C" fn seen(_regs: *mut Regs, cam: u64) {
        CAM.store(cam, Relaxed);
    }

    #[test]
    fn the_hook_gets_the_camera_the_caller_holds_and_the_call_goes_on() {
        // push rsi; sub rsp,0x20; mov rsi,rcx; call +8; add rsp,0x20; pop rsi; ret; int3; int3 | vaddss xmm0,xmm1,xmm1; ret
        let code = [
            0x56, 0x48, 0x83, 0xEC, 0x20, 0x48, 0x89, 0xCE, 0xE8, 0x08, 0, 0, 0, 0x48, 0x83, 0xC4, 0x20, 0x5E, 0xC3, 0xCC, 0xCC, 0xC5, 0xF2, 0x58, 0xC1, 0xC3,
        ];
        // SAFETY: a fresh page of ours, not running.
        let page = unsafe {
            let p = VirtualAlloc(std::ptr::null(), 4096, MEM_COMMIT | MEM_RESERVE, PAGE_EXECUTE_READWRITE) as *mut u8;
            std::ptr::copy_nonoverlapping(code.as_ptr(), p, code.len());
            assert!(hook::prepare_call_with_rsi(p as usize + 8, p as usize + 22, seen).is_err(), "another target: refused");
            let hooked = hook::prepare_call_with_rsi(p as usize + 8, p as usize + 21, seen).unwrap();
            std::ptr::copy_nonoverlapping(hooked.bytes.as_ptr(), hooked.at as *mut u8, hooked.bytes.len());
            p
        };
        // SAFETY: the code above.
        let game: extern "C" fn(u64, f32) -> f32 = unsafe { std::mem::transmute(page) };
        assert_eq!(game(0x1234_5670, 1.5), 3.0, "the function still runs, with its own arguments");
        assert_eq!(CAM.load(Relaxed), 0x1234_5670);
    }
}
