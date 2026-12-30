//! Which ground each tyre stands on: the game is asked with one of its own ray tests, straight down through the tyre, one
//! tyre a frame (as Volumetriks does it, MIT). It answers with the hash of the ground's name ("terrain_grass_short");
//! the name is worked out once, on the smoke's own thread (`crate::ground::name_of`). Nothing of the game's is written.

use std::collections::HashMap;
use std::sync::atomic::AtomicBool;
use std::sync::Mutex;

use super::log;
use super::natives::{self, Native};
use crate::ground::{by_name, name_of, under, Ground};
use crate::smoke::V3;

/// The menu's: dust, bits and spray with the 3D smoke.
pub static ON: AtomicBool = AtomicBool::new(true);

#[derive(Clone, Copy, PartialEq)]
enum Known {
    /// Waits for the smoke's thread.
    Asked,
    /// `None`: no name found for it.
    Is(Option<Ground>),
}
static NAMES: Mutex<Option<HashMap<u32, Known>>> = Mutex::new(None);

struct Under {
    car: [u64; 2],
    turn: usize,
    named: [Option<Ground>; 4],
    silent: bool,
}
static UNDER: Mutex<Under> = Mutex::new(Under { car: [0; 2], turn: 0, named: [None; 4], silent: false });

/// The grounds under the car's four tyres; asks about one of them. `rough`: the game's own mark.
///
/// # Safety
/// On a game script thread, inside the game's update.
pub unsafe fn update(car: [u64; 2], contact: &[V3; 4], on_ground: [bool; 4], rough: [bool; 4]) -> [Ground; 4] {
    let Ok(mut u) = UNDER.lock() else { return [Ground::Hard; 4] };
    if u.car != car {
        (u.car, u.named) = (car, [None; 4]);
    }
    u.turn = (u.turn + 1) % 4;
    let i = u.turn;
    if on_ground[i] && !u.silent {
        // SAFETY: the caller's promise.
        match unsafe { ask(car, contact[i]) } {
            Ok(Some(hash)) => match look(hash) {
                Known::Is(g) => u.named[i] = g,
                // until it is known the last one stands
                Known::Asked => {}
            },
            Ok(None) => {}
            Err(n) => {
                u.silent = true;
                log::line(format!("ground: this game has no {n}; loose ground goes by its own rough mark, as dirt"));
            }
        }
    }
    std::array::from_fn(|i| under(u.named[i], rough[i]))
}

fn look(hash: u32) -> Known {
    let Ok(mut names) = NAMES.lock() else { return Known::Asked };
    *names.get_or_insert_with(HashMap::new).entry(hash).or_insert(Known::Asked)
}

/// The hash of the ground's name under a place; `None` when the ray hit nothing or has no answer yet.
unsafe fn ask(car: [u64; 2], at: V3) -> Result<Option<u32>, &'static str> {
    for n in [Native::START_EXPENSIVE_SYNCHRONOUS_SHAPE_TEST_LOS_PROBE, Native::GET_SHAPE_TEST_RESULT_INCLUDING_MATERIAL] {
        if !natives::has(n) {
            return Err(natives::name(n));
        }
    }
    /// The game writes sixteen bytes at a time.
    #[repr(align(16))]
    struct Cells([u64; 2]);
    let (from, to) = (natives::cells([at[0], at[1], at[2] + 0.5]), natives::cells([at[0], at[1], at[2] - 0.9]));
    let (mut hit, mut place, mut slope, mut name, mut entity) = (Cells([0; 2]), Cells([0; 2]), Cells([0; 2]), Cells([0; 2]), Cells([0; 2]));
    let out = |c: &mut Cells| c.0.as_mut_ptr() as u64;
    // SAFETY: the caller's promise; the arguments as the table says, and five places of our own to write to.
    let done = unsafe {
        let Some(probe) = natives::call(Native::START_EXPENSIVE_SYNCHRONOUS_SHAPE_TEST_LOS_PROBE, &[from[0], from[1], to[0], to[1], 1, car[0], car[1], 4]).map(|r| r[0] as i32).filter(|p| *p != 0) else { return Ok(None) };
        natives::call(Native::GET_SHAPE_TEST_RESULT_INCLUDING_MATERIAL, &[u64::from(probe as u32), out(&mut hit), out(&mut place), out(&mut slope), out(&mut name), out(&mut entity)])
    };
    // (the game wrote through the addresses above)
    let read = |c: &Cells| unsafe { std::ptr::from_ref(&c.0[0]).read_volatile() } as u32;
    Ok((done.is_some_and(|r| r[0] as u32 == 2) && read(&hit) & 0xFF != 0).then(|| read(&name)).filter(|h| *h != 0))
}

/// Works out one name that waits, on the smoke's own thread. Each is said once in the log.
pub fn work_out() {
    let next = NAMES.lock().ok().and_then(|n| n.as_ref().and_then(|n| n.iter().find(|(_, k)| **k == Known::Asked).map(|(h, _)| *h)));
    let Some(hash) = next else { return };
    let name = name_of(hash);
    let ground = name.as_deref().map(by_name);
    if let Ok(mut n) = NAMES.lock() {
        let n = n.get_or_insert_with(HashMap::new);
        n.insert(hash, Known::Is(ground));
        if n.len() <= 60 {
            log::line(match (&name, ground) {
                (Some(n), Some(g)) => format!("ground: {n} under a tyre, taken as {}", g.gives().name),
                _ => format!("ground: no name found for {hash:#010x}; dirt where the game calls it rough, else hard"),
            });
        }
    }
}
