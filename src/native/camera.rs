//! The outside car camera: the drift camera, which looks where the car goes. Without it the camera is the game's and the
//! loader's, and the mod changes nothing about it.
//!
//! The camera calls its auto-center update at one place with a flag; with the flag 0 the update springs the camera back
//! behind the vehicle (FiveNine's truekeys, `crates/controls/src/camera.rs`: the call site, the function and its first
//! bytes, for the same build). Until 0.66.0 the mod sent every call past the loader's own hook with the flag at 0 while
//! the wheel drove, so a loader that was told to hold the view (F8 on jaxe) could not. Now every call goes on as it came.
//!
//! The drift camera (off until it is picked) puts its own heading in after that ([`crate::drive_cam`]), while the wheel
//! drives. It lets go as soon as somebody turns the view and eases back after a rest. A mouse does not always go through
//! the game's look actions (WingVIn adds it to the view itself), so it also goes by the heading: next frame it is where
//! it was left, unless a hand moved it.
//! Where the update keeps the heading: jaxe (`mousehook.rs`, which holds the camera still the same way) and WheelFFB
//! (gorys4121). The height of the view stays the game's.

use std::sync::atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering::Relaxed};
use std::sync::Mutex;

use super::hook::{self, Prepared};
use super::tick;
use crate::drive_cam::{self, Motion, Outside, V3};

const AUTO_CENTER_CALL: usize = 0x007C_5EE1;
const AUTO_CENTER: usize = 0x00B6_9900;
/// push rsi/rdi/rbx; sub rsp,0x20; mov rax,[rcx+0xD8]
const AUTO_CENTER_HEAD: [u8; 14] = [0x56, 0x57, 0x53, 0x48, 0x83, 0xEC, 0x20, 0x48, 0x8B, 0x81, 0xD8, 0x00, 0x00, 0x00];
/// After the mouse last looked around, the camera stays where it was left this long.
const MOUSE_IDLE_MS: u64 = 1500;

// The update's object: pointers to the camera's heading and to the answer (heading, pitch, 0, 0), the answer's copy, and
// the heading spring's value and goal.
const HEADING_PTR: usize = 0xD8;
const ANSWER_PTR: usize = 0xE8;
const ANSWER: usize = 0xF0;
const SPRING: usize = 0x80;
const SPRING_GOAL: usize = 0x90;

static BASE: AtomicUsize = AtomicUsize::new(0);
/// Where the call went before ours: the game's function, or another mod's hook on it (jaxe has one), which gets every
/// call as it came.
static CHAIN: AtomicUsize = AtomicUsize::new(0);
pub static INSTALLED: AtomicBool = AtomicBool::new(false);
/// The device thread: the wheel drives a car now.
pub static WHEEL_DRIVING: AtomicBool = AtomicBool::new(false);
/// The device thread: the drift camera's share of the slide, percent (0 = off).
pub static DRIFT_SHARE: AtomicU32 = AtomicU32::new(0);
/// The drift camera from frame to frame, and when it last ran (ms). Only the game's camera update takes it.
static DRIFT: Mutex<(Outside, u64)> = Mutex::new((Outside::NEW, 0));

// For the log: frames, the furthest it looked from the nose, and frames it was left to the game.
static USED: AtomicU32 = AtomicU32::new(0);
static FURTHEST: AtomicU32 = AtomicU32::new(0);
static STOOD_ASIDE: AtomicU32 = AtomicU32::new(0);
static BY_HAND: AtomicU32 = AtomicU32::new(0);
static TOLD_HAND: AtomicBool = AtomicBool::new(false);
// For the log: calls passed on while the wheel drove, and how many of them came with the game's own flag at "hold".
static PASSED: AtomicU32 = AtomicU32::new(0);
static HELD: AtomicU32 = AtomicU32::new(0);
static TOLD: AtomicBool = AtomicBool::new(false);
static ODD: AtomicBool = AtomicBool::new(false);

/// The mouse (or a controller's right stick) has not looked around lately.
pub fn looks_ahead(now: u64) -> bool {
    now.saturating_sub(super::actions::real_look_at()) > MOUSE_IDLE_MS
}

/// The car's motion for the cameras, and when it was read (ms); `None` when it is old.
pub fn motion(now: u64) -> Option<(Motion, u64)> {
    let at = tick::TELEM_STAMP.load(Relaxed);
    let f = |i: usize| f32::from_bits(tick::TELEM[i].load(Relaxed));
    (at != 0 && now.saturating_sub(at) < 200).then(|| (Motion { forward: f(0), side: f(1), yaw: f(3) }, at))
}

/// The player's car's right, forward and up, as the game has them this frame.
pub fn car_axes() -> Option<[V3; 3]> {
    let car = tick::my_car() as usize;
    if car == 0 {
        return None;
    }
    // SAFETY: the car's orientation rows, checked readable when the car was found (`tick::motion`); the game's entity
    // pool stays mapped.
    let row = |r: usize| -> V3 { std::array::from_fn(|i| unsafe { ((car + 0x40 + 0x10 * r + 4 * i) as *const f32).read_volatile() }) };
    let axes = [row(0), row(1), row(2)];
    drive_cam::Camera { right: axes[0], forward: axes[1], up: axes[2], at: [0.0; 3] }.sane().then_some(axes)
}

fn ptr_ok(p: usize) -> bool {
    (0x1_0000..0x7FFF_FFFF_0000).contains(&p) && p % 4 == 0
}

/// The game's heading of a direction: 0 is +y, positive to the left.
fn heading(v: V3) -> f32 {
    (-v[0]).atan2(v[1])
}

/// After the game's own update: turns its answer toward where the car goes.
///
/// # Safety
/// `ac` is the update's object, right after the update ran on it, on the same thread.
unsafe fn drift(ac: usize, share: u32, now: u64) {
    let Ok(mut state) = DRIFT.try_lock() else { return };
    let (Some((m, _)), Some(axes)) = (motion(now), car_axes()) else {
        state.0.let_go();
        return;
    };
    let look = drive_cam::look(m, &drive_cam::outside_look(share.min(100) as f32 / 100.0));
    // SAFETY: the caller's promise.
    unsafe { turn(&mut state, ac, heading(axes[1]), look, !looks_ahead(now), now) };
}

/// Turns the update's answer toward `look` from the car's heading `car`; `hand`: the game says somebody looks around.
///
/// # Safety
/// As [`drift`].
unsafe fn turn(state: &mut (Outside, u64), ac: usize, car: f32, look: f32, hand: bool, now: u64) {
    // SAFETY: the object's own fields; each pointer is looked at before it is used (jaxe reads and writes the same).
    unsafe {
        let ptr = |off: usize| ((ac + off) as *const usize).read_unaligned();
        let (from, answer) = (ptr(HEADING_PTR), ptr(ANSWER_PTR));
        if !ptr_ok(ac) || !ptr_ok(from) || !ptr_ok(answer) {
            return;
        }
        let from = from as *mut f32;
        let cells = [answer as *mut f32, (ac + ANSWER) as *mut f32, (ac + SPRING) as *mut f32, (ac + SPRING_GOAL) as *mut f32];
        let camera = from.read_unaligned();
        // headings, all of them, or this is not what we think it is
        if !std::iter::once(camera).chain(cells.iter().map(|c| c.read_unaligned())).all(|v| v.is_finite() && v.abs() < 7.0) {
            if !ODD.swap(true, Relaxed) {
                super::log::line("drift camera: the game's camera update does not hold what was expected; the camera stays the game's");
            }
            state.0.let_go();
            return;
        }
        let dt = now.saturating_sub(state.1).min(100) as f32 / 1000.0;
        if now.saturating_sub(state.1) > 500 {
            state.0.let_go();
        }
        state.1 = now;
        let Some(new) = state.0.step(camera, car, look, dt, hand) else {
            STOOD_ASIDE.fetch_add(1, Relaxed);
            return;
        };
        from.write_unaligned(new);
        for c in cells {
            c.write_unaligned(new);
        }
        if state.0.free() {
            BY_HAND.fetch_add(1, Relaxed);
            if !TOLD_HAND.swap(true, Relaxed) {
                super::log::line(format!("drift camera: let go, the view was moved by hand (noticed by {}); it eases back after {} s of rest", if hand { "the game's look controls" } else { "the view itself" }, Outside::REST));
            }
            return;
        }
        USED.fetch_add(1, Relaxed);
        FURTHEST.fetch_max((look.abs().to_degrees() * 10.0) as u32, Relaxed);
        if !TOLD.swap(true, Relaxed) {
            super::log::line("drift camera: runs (the game's own camera update, then toward where the car goes)");
        }
    }
}

unsafe extern "system" fn auto_center(ac: usize, flag: u32) -> u64 {
    let now = tick::now_ms();
    {
        let _inside = super::watchdog::Inside::new(super::watchdog::IN_CAMERA);
        // SAFETY: this is the outside camera's update.
        unsafe { super::first_person::from_outside(now) };
    }
    let driving = WHEEL_DRIVING.load(Relaxed);
    let share = DRIFT_SHARE.load(Relaxed);
    if driving && share == 0 {
        PASSED.fetch_add(1, Relaxed);
        HELD.fetch_add(u32::from(flag & 0xFF != 0), Relaxed);
    }
    // SAFETY: the call as it was before ours (the game's, or the other mod's hook, same convention).
    let chain: unsafe extern "system" fn(usize, u32) -> u64 = unsafe { std::mem::transmute(CHAIN.load(Relaxed)) };
    let r = unsafe { chain(ac, flag) };
    if driving && share > 0 {
        let _inside = super::watchdog::Inside::new(super::watchdog::IN_CAMERA);
        // SAFETY: the object the update just ran on.
        unsafe { drift(ac, share, now) };
    }
    r
}

/// The calls passed on since the last report, for the log.
pub fn report_passed() -> Option<String> {
    let (passed, held) = (PASSED.swap(0, Relaxed), HELD.swap(0, Relaxed));
    (passed > 0).then(|| format!("car camera: left to the game and the loader {passed} times while the wheel drove; the game itself held the view in {held} of them"))
}

/// The drift camera's counts since the last call, for the log.
pub fn report(secs: f64) -> Option<String> {
    let used = USED.swap(0, Relaxed);
    let (far, aside, hand) = (FURTHEST.swap(0, Relaxed), STOOD_ASIDE.swap(0, Relaxed), BY_HAND.swap(0, Relaxed));
    (used + aside + hand > 0).then(|| {
        format!(
            "drift camera: turned the view {used} times ({:.0} a second), at the furthest {:.0} degrees from the nose; left to the game (look behind) {aside} times, to your hand {hand} times",
            f64::from(used) / secs.max(0.001),
            f64::from(far) / 10.0,
        )
    })
}

/// The hook, ready for [`hook::commit`], if the function is the supported build's.
///
/// # Safety
/// `base` is the mapped game image.
pub unsafe fn prepare(base: usize) -> Result<Prepared, String> {
    BASE.store(base, Relaxed);
    // SAFETY: inside the mapped game image's code.
    let have = unsafe { std::slice::from_raw_parts((base + AUTO_CENTER) as *const u8, AUTO_CENTER_HEAD.len()) };
    if have != AUTO_CENTER_HEAD {
        return Err(format!("the auto-center update is not as expected: {}", hook::culprit(have, base + AUTO_CENTER)));
    }
    // another mod's hook on the call (jaxe's): it is kept for every call
    // SAFETY: the game's code; a call rel32 is checked for first.
    let Some(target) = (unsafe { hook::call_target(base + AUTO_CENTER_CALL) }) else {
        return Err("the auto-center call is not a call".into());
    };
    CHAIN.store(target, Relaxed);
    if target != base + AUTO_CENTER {
        let who = hook::owner(target).unwrap_or_else(|| {
            // WingVIn turns the view with the mouse there (its crates/rico/src/turn.rs, the same call).
            if super::wingvin::hosted() { "a page outside any module; WingVIn itself hooks this call, so most likely its own" } else { "a page outside any module; not sure which mod" }.into()
        });
        super::log::line(format!("car camera: another mod hooks the auto-center call ({who}, at {target:#x}); it gets every call as it came, and the drift camera comes after it"));
    }
    // SAFETY: the call site, checked as a call to `target` just now.
    unsafe { hook::prepare_redirect(base + AUTO_CENTER_CALL, 0xE8, target, &[], auto_center as *const () as usize) }.map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The update's object as far as the mod touches it: the camera's heading and the answer live outside it.
    struct Game {
        ac: Vec<u64>,
        heading: Box<[f32; 4]>,
        answer: Box<[f32; 4]>,
    }

    impl Game {
        fn new(h: f32) -> Game {
            let mut g = Game { ac: vec![0; 0x40], heading: Box::new([h; 4]), answer: Box::new([h, 0.25, 0.0, 0.0]) };
            g.ac[HEADING_PTR / 8] = g.heading.as_ptr() as u64;
            g.ac[ANSWER_PTR / 8] = g.answer.as_ptr() as u64;
            g.set(ANSWER, h);
            g.set(ANSWER + 4, 0.25);
            g.set(SPRING, h);
            g.set(SPRING_GOAL, h);
            g
        }
        fn at(&self, off: usize) -> f32 {
            unsafe { ((self.ac.as_ptr() as usize + off) as *const f32).read_volatile() }
        }
        fn set(&mut self, off: usize, v: f32) {
            unsafe { ((self.ac.as_mut_ptr() as usize + off) as *mut f32).write_volatile(v) }
        }
        fn turn(&mut self, s: &mut (Outside, u64), look: f32, now: u64) {
            // SAFETY: the object above has every field the routine uses.
            unsafe { turn(s, self.ac.as_mut_ptr() as usize, 0.0, look, false, now) }
        }
        fn headings(&self) -> [f32; 5] {
            let v = |b: &[f32; 4]| unsafe { std::ptr::read_volatile(b.as_ptr()) };
            [v(&self.heading), v(&self.answer), self.at(ANSWER), self.at(SPRING), self.at(SPRING_GOAL)]
        }
    }

    #[test]
    fn the_drift_camera_changes_the_heading_and_leaves_the_height() {
        let mut g = Game::new(0.0);
        let mut s = (Outside::NEW, 0);
        for i in 0..150 {
            g.turn(&mut s, -0.5, 1_000 + i * 33);
        }
        for h in g.headings() {
            assert!((h + 0.5).abs() < 0.01, "{:?}", g.headings());
        }
        assert_eq!((unsafe { std::ptr::read_volatile(&g.answer[1]) }, g.at(ANSWER + 4)), (0.25, 0.25), "up and down is the game's");
        // an object that holds something else is not written to
        let mut g = Game::new(1.0);
        g.set(SPRING, 900.0);
        g.turn(&mut (Outside::NEW, 0), -0.5, 1_000);
        assert_eq!(g.headings(), [1.0, 1.0, 1.0, 900.0, 1.0]);
        let mut g = Game::new(1.0);
        g.ac[ANSWER_PTR / 8] = 0;
        g.turn(&mut (Outside::NEW, 0), -0.5, 1_000);
        assert_eq!(g.at(SPRING), 1.0, "no answer to write: nothing is");
    }

    #[test]
    fn the_drift_camera_leaves_a_view_the_mouse_moved() {
        let mut g = Game::new(0.0);
        let mut s = (Outside::NEW, 0);
        for i in 0..60 {
            g.turn(&mut s, -0.5, 1_000 + i * 33);
        }
        // the loader adds the mouse to the heading; the game's update answers with a view closer to the car
        g.heading[0] = 0.4;
        g.answer[0] = 0.3;
        g.turn(&mut s, -0.5, 3_000);
        assert_eq!(g.headings(), [0.4; 5], "the view is the hand's");
        for i in 0..40 {
            g.answer[0] = 0.3;
            g.turn(&mut s, -0.5, 3_033 + i * 33);
        }
        assert_eq!(g.headings(), [0.4; 5], "and stays there");
        for i in 0..150 {
            g.turn(&mut s, -0.5, 4_353 + i * 33);
        }
        assert!((g.headings()[0] + 0.5).abs() < 0.01, "then back: {:?}", g.headings());
    }

    static LOADER: AtomicU32 = AtomicU32::new(0);
    static GAME: AtomicU32 = AtomicU32::new(0);
    unsafe extern "system" fn loaders_hook(_: usize, flag: u32) -> u64 {
        LOADER.store(flag, Relaxed);
        1
    }
    unsafe extern "system" fn games_update(_: usize, flag: u32) -> u64 {
        GAME.store(flag, Relaxed);
        2
    }

    /// 0.66.0 on jaxe: with the wheel driving the view went back behind the car whatever F8 and the mouse said.
    #[test]
    fn the_view_is_the_loaders_while_the_wheel_drives() {
        BASE.store((games_update as *const () as usize).wrapping_sub(AUTO_CENTER), Relaxed);
        CHAIN.store(loaders_hook as *const () as usize, Relaxed);
        WHEEL_DRIVING.store(true, Relaxed);
        DRIFT_SHARE.store(0, Relaxed);
        for flag in [0x100, 0x101] {
            // SAFETY: the stand-ins above take any object.
            assert_eq!(unsafe { auto_center(0, flag) }, 1, "the loader's hook gets the call");
            assert_eq!((LOADER.load(Relaxed), GAME.load(Relaxed)), (flag, 0), "as it came, and nothing goes past it");
        }
        assert!(report_passed().is_some_and(|l| l.contains("loader 2 times") && l.contains("in 1 of them")));
        WHEEL_DRIVING.store(false, Relaxed);
    }

    #[test]
    fn the_games_headings_are_positive_to_the_left() {
        assert_eq!(heading([0.0, 1.0, 0.0]), 0.0);
        assert!((heading([-1.0, 0.0, 0.0]) - std::f32::consts::FRAC_PI_2).abs() < 1e-6);
    }
}
