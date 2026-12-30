//! The game's own tyre smoke, used in two ways (Tyre smoke on the Weather & smoke page):
//!
//! * "The game's own, fuller": the effect the game shows at a burning tyre is started once more at each of your tyres
//!   that slides, as big as it slides, and stopped when it grips. It needs no FSR and nothing of ours is drawn.
//! * With the 3D smoke the game's own can be left out, so that there is one smoke and not two: the game is told to use
//!   an effect that does not exist in its place. That counts for every car's tyres while it is on, and is taken back
//!   as soon as the 3D smoke is off, not being drawn, or you are on foot.
//!
//! How an effect is started and scaled in this build: Kerosene (MIT). The effects' names: gta6-volumetric-drift-smoke
//! and Volumetriks (MIT). Only the game's own script functions are called.

use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering::Relaxed};
use std::sync::Mutex;

use super::log;
use super::natives::{self, cells, Native};
use crate::cars::joaat;
use crate::smoke::{amount, dry_share, Car, Heat, Puff, Puffer, V3};

/// The menu's: which smoke (`crate::smoke::KINDS`), and whether the 3D smoke replaces the game's.
pub static KIND: AtomicU32 = AtomicU32::new(0);
pub static HIDE: AtomicBool = AtomicBool::new(true);
/// When the 3D smoke last went through a picture without a fault (`tick::now_ms`).
pub static DRAWN_MS: AtomicU64 = AtomicU64::new(0);

const ASSET: &str = "core";
/// Tried in this order until the game starts one.
const EFFECTS: [&str; 4] = ["wheel_burnout_hard", "wheel_fric_generic_hard", "wheel_burnout_hard_open", "wheel_burnout_hard_bike"];
/// Left out while the 3D smoke is drawn.
const HIDDEN: [&str; 6] = ["wheel_burnout_hard", "wheel_burnout_hard_bike", "wheel_burnout_hard_open", "wheel_burnout_hard_open_lrg", "wheel_fric_generic_hard", "wheel_fric_generic_hard_dusty"];
const NOTHING: &str = "wheel_gearbox_no_effect";
const TYRES: [&str; 4] = ["front left", "front right", "rear left", "rear right"];

#[derive(Default)]
struct State {
    car: [u64; 2],
    heat: Heat,
    puffers: [Puffer; 4],
    /// The game's numbers for the effects running, 0 none.
    handles: [i32; 4],
    /// Which of `EFFECTS`; past the end: none of them starts.
    effect: usize,
    last: u64,
    started: u32,
    check: Option<(u64, i32)>,
    hidden: bool,
    biggest: f32,
}
static STATE: Mutex<Option<State>> = Mutex::new(None);

fn float(v: f32) -> u64 {
    u64::from(v.to_bits())
}
fn number(v: i32) -> u64 {
    u64::from(v as u32)
}

/// The arguments of `_START_PTFX_LOOPED_ON_ENTITY`: effect, entity (2 cells), offset, turn (2 cells each), size, three
/// mirrored axes and one more switch, all off, and a number that is 0.
fn start_cells(effect: u32, car: [u64; 2], at: V3, size: f32) -> [u64; 13] {
    let (at, turn) = (cells(at), cells([0.0; 3]));
    [u64::from(effect), car[0], car[1], at[0], at[1], turn[0], turn[1], float(size), 0, 0, 0, 0, 0]
}

/// Once a frame. `car` is `None` on foot, `handle` the car's.
///
/// # Safety
/// On a game script thread, inside the game's update.
pub unsafe fn update(handle: [u64; 2], car: Option<&Car>, level: u32, now: u64) {
    let Ok(mut state) = STATE.lock() else { return };
    let own = level != 0 && KIND.load(Relaxed) == 1;
    let hide = level != 0 && !own && HIDE.load(Relaxed) && car.is_some() && now.saturating_sub(DRAWN_MS.load(Relaxed)) < 1500;
    if state.is_none() && !own && !hide {
        return;
    }
    let s = state.get_or_insert_with(State::default);
    // SAFETY: the caller's promise.
    unsafe {
        if hide != s.hidden {
            leave_out(s, hide);
        }
        match car.filter(|_| own) {
            Some(c) => {
                if s.car != handle {
                    stop_all(s);
                    (s.car, s.heat) = (handle, Heat::default());
                }
                puff(s, c, level, now);
            }
            None => stop_all(s),
        }
    }
    s.last = now;
}

unsafe fn leave_out(s: &mut State, hide: bool) {
    s.hidden = hide;
    for n in HIDDEN {
        // SAFETY: the caller's promise; two names, or one.
        unsafe {
            if hide {
                natives::call(Native::SET_PARTICLE_FX_OVERRIDE, &[u64::from(joaat(n)), u64::from(joaat(NOTHING))]);
            } else {
                natives::call(Native::RESET_PARTICLE_FX_OVERRIDE, &[u64::from(joaat(n))]);
            }
        }
    }
    let there = natives::has(Native::SET_PARTICLE_FX_OVERRIDE) && natives::has(Native::RESET_PARTICLE_FX_OVERRIDE);
    static SAID: AtomicU32 = AtomicU32::new(0);
    if SAID.fetch_add(1, Relaxed) < 12 {
        log::line(match (there, hide) {
            (false, _) => "game smoke: this game has not the calls that leave its own tyre smoke out; it stays",
            (true, true) => "game smoke: the game is told to leave its own tyre smoke out, the 3D smoke is there",
            (true, false) => "game smoke: the game has its own tyre smoke back",
        });
    }
}

/// Stops what runs. What is in the air already drifts off by itself.
unsafe fn stop_all(s: &mut State) {
    for i in 0..4 {
        s.puffers[i].stop();
        // SAFETY: the caller's promise.
        unsafe { stop(s, i) };
    }
    s.check = None;
}

unsafe fn stop(s: &mut State, i: usize) {
    let h = std::mem::take(&mut s.handles[i]);
    // SAFETY: the caller's promise; the number the game gave, asked for first: it goes with the car.
    unsafe {
        if h != 0 && natives::call(Native::DOES_PARTICLE_FX_LOOPED_EXIST, &[number(h)]).is_some_and(|r| r[0] as u32 != 0) {
            natives::call(Native::STOP_PARTICLE_FX_LOOPED, &[number(h), 0]);
        }
    }
}

unsafe fn puff(s: &mut State, c: &Car, level: u32, now: u64) {
    if s.effect >= EFFECTS.len() {
        return;
    }
    let dt = (now.saturating_sub(s.last) as f32 / 1000.0).min(0.1);
    let gives = amount(level).1;
    let smoke = s.heat.step(&c.tyres, dt).map(|v| v * dry_share(c.wet));
    for i in 0..4 {
        match s.puffers[i].step(smoke[i], gives) {
            Puff::Nothing => {}
            Puff::Start(size) => {
                // SAFETY: the caller's promise.
                let h = unsafe { start(s, c, i, size) };
                s.handles[i] = h;
                if h == 0 {
                    s.puffers[i].stop();
                    if s.effect >= EFFECTS.len() {
                        return;
                    }
                } else {
                    s.started += 1;
                    s.biggest = s.biggest.max(size);
                    if s.started <= 4 {
                        log::line(format!("game smoke: {} started at the {} tyre, size {size:.2}, the game's number {h}", EFFECTS[s.effect], TYRES[i]));
                        s.check = Some((now + 1000, h));
                    } else if s.started % 100 == 0 {
                        log::line(format!("game smoke: started {} times so far, the biggest {:.2}", s.started, s.biggest));
                    }
                }
            }
            Puff::Scale(size) => {
                s.biggest = s.biggest.max(size);
                // SAFETY: the caller's promise; the game's number for it and the size.
                unsafe { natives::call(Native::SET_PARTICLE_FX_LOOPED_SCALE, &[number(s.handles[i]), float(size)]) };
            }
            // SAFETY: the caller's promise.
            Puff::Stop => unsafe { stop(s, i) },
        }
    }
    if let Some((_, h)) = s.check.filter(|(t, h)| now >= *t && s.handles.contains(h)) {
        s.check = None;
        // SAFETY: the caller's promise; a number, a yes or no back.
        let there = unsafe { natives::call(Native::DOES_PARTICLE_FX_LOOPED_EXIST, &[number(h)]) }.is_some_and(|r| r[0] as u32 != 0);
        log::line(format!("game smoke: a second later {h} {}", if there { "is still running" } else { "is gone: the game ended it by itself" }));
    }
}

/// Starts the effect at a tyre; 0 when the game does not, and then the next name's turn comes.
unsafe fn start(s: &mut State, c: &Car, i: usize, size: f32) -> i32 {
    let needed = [Native::USE_PARTICLE_FX_ASSET, Native::_START_PTFX_LOOPED_ON_ENTITY, Native::SET_PARTICLE_FX_LOOPED_SCALE, Native::STOP_PARTICLE_FX_LOOPED, Native::DOES_PARTICLE_FX_LOOPED_EXIST];
    if let Some(n) = needed.iter().find(|n| !natives::has(**n)) {
        s.effect = EFFECTS.len();
        log::line(format!("game smoke: off, this game has no {}", natives::name(*n)));
        return 0;
    }
    let at = [c.local[i][0], c.local[i][1], c.local[i][2] + 0.05];
    // SAFETY: the caller's promise; the asset's name, then the arguments above.
    let h = unsafe {
        natives::call(Native::USE_PARTICLE_FX_ASSET, &[u64::from(joaat(ASSET))]);
        natives::call(Native::_START_PTFX_LOOPED_ON_ENTITY, &start_cells(joaat(EFFECTS[s.effect]), s.car, at, size))
    }
    .map_or(0, |r| r[0] as i32);
    if h > 0 {
        return h;
    }
    log::line(format!("game smoke: the game does not start {} this way (answer {h})", EFFECTS[s.effect]));
    s.effect += 1;
    if s.effect == EFFECTS.len() {
        log::line("game smoke: off, none of the names known starts; the 3D smoke is the way then");
        super::overlay::message("the game's own tyre smoke cannot be started; use 3D smoke", 8.0);
    }
    0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_games_effect_gets_its_arguments_where_it_reads_them() {
        let a = start_cells(7, [11, 12], [1.0, 2.0, 3.0], 0.5);
        assert_eq!(a[..3], [7, 11, 12]);
        assert_eq!(natives::vec3([a[3], a[4], 0, 0]), [1.0, 2.0, 3.0], "the offset is packed as the game packs its own");
        assert_eq!(f32::from_bits(a[7] as u32), 0.5);
        assert!(a.len() <= 16);
        assert_eq!(joaat(ASSET), 0xC27B_FEA1, "the asset that is always loaded");
    }

    #[test]
    fn what_is_left_out_is_never_replaced_by_something_that_exists() {
        assert!(!HIDDEN.contains(&NOTHING) && !EFFECTS.contains(&NOTHING));
        let mut all: Vec<u32> = HIDDEN.iter().chain([&NOTHING]).map(|n| joaat(n)).collect();
        all.sort_unstable();
        all.dedup();
        assert_eq!(all.len(), HIDDEN.len() + 1);
    }
}
