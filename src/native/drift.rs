//! Slow motion, through the game's own natives, on its script thread. One press of its button switches it on, the next
//! off; it is also taken back when you leave the car, or when the wheel goes quiet.

use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering::Relaxed};
use std::sync::Mutex;

use super::natives::{self, Native};
use super::{log, overlay, tick};
use crate::drift::{slow_free, slow_scale};

/// Wanted now (from the device thread, void after [`STALE_MS`]).
static WANTED: AtomicBool = AtomicBool::new(false);
static WANTED_AT: AtomicU64 = AtomicU64::new(0);
static SLOW_PERCENT: AtomicU32 = AtomicU32::new(40);
const STALE_MS: u64 = 500;

/// The game would not, or took its speed over: the button's switch goes off with it.
static GAVE_UP: AtomicBool = AtomicBool::new(false);

pub fn gave_up() -> bool {
    GAVE_UP.swap(false, Relaxed)
}

pub fn want(on: bool, slow_percent: u32) {
    WANTED.store(on, Relaxed);
    SLOW_PERCENT.store(slow_percent, Relaxed);
    WANTED_AT.store(tick::now_ms(), Relaxed);
}

/// The share of normal speed the game runs at by our doing (f32 bits); 1 when slow motion is off.
static SCALE: AtomicU32 = AtomicU32::new(0x3F80_0000);
pub fn time_scale() -> f32 {
    f32::from_bits(SCALE.load(Relaxed))
}

struct State {
    /// The time scale we set.
    slow: Option<f32>,
    /// Refused or taken over by the game: not tried again until it is switched on again.
    slow_refused: bool,
}
static STATE: Mutex<State> = Mutex::new(State { slow: None, slow_refused: false });

fn bits(v: f32) -> u64 {
    u64::from(v.to_bits())
}

/// Every tick; `car` is the vehicle the player drives, [0, 0] when none.
///
/// # Safety
/// On the game's script thread, inside its update.
pub unsafe fn update(car: [u64; 2], now: u64) {
    let Ok(mut st) = STATE.try_lock() else { return };
    let fresh = now.saturating_sub(WANTED_AT.load(Relaxed)) < STALE_MS;
    let wanted = fresh && car != [0, 0] && WANTED.load(Relaxed);
    let refused = st.slow_refused;
    // SAFETY: the caller's promise.
    unsafe { slow(&mut st, wanted) };
    if st.slow_refused && !refused {
        GAVE_UP.store(true, Relaxed);
    }
    SCALE.store(st.slow.unwrap_or(1.0).to_bits(), Relaxed);
}

unsafe fn slow(st: &mut State, wanted: bool) {
    if !wanted {
        st.slow_refused = false;
        if st.slow.is_none() {
            return;
        }
    }
    // SAFETY: the caller's promise; no arguments, a float back.
    let Some(is) = (unsafe { natives::call(Native::GET_SCRIPT_TIME_SCALE, &[]) }).map(|r| f32::from_bits(r[0] as u32)) else { return };
    if let Some(ours) = st.slow {
        if (is - ours).abs() > 0.01 {
            // a script of the game set its own meanwhile: it keeps it
            log::line(format!("slow motion: the game set its own speed ({is:.2}); left to it"));
            (st.slow, st.slow_refused) = (None, wanted);
            return;
        }
        if !wanted {
            // SAFETY: the caller's promise; one float.
            unsafe { natives::call(Native::SET_TIME_SCALE, &[bits(1.0)]) };
            st.slow = None;
            log::line("slow motion: off, normal speed again");
        }
        return;
    }
    if st.slow_refused {
        return;
    }
    if !slow_free(is) {
        st.slow_refused = true;
        log::line(format!("slow motion: not now, the game is already at {is:.2} of its speed"));
        overlay::message("slow motion: the game is using it right now", 2.0);
        return;
    }
    let want = slow_scale(SLOW_PERCENT.load(Relaxed));
    // SAFETY: as above.
    let after = unsafe {
        if natives::call(Native::SET_TIME_SCALE, &[bits(want)]).is_none() {
            st.slow_refused = true;
            return;
        }
        natives::call(Native::GET_SCRIPT_TIME_SCALE, &[]).map_or(f32::NAN, |r| f32::from_bits(r[0] as u32))
    };
    if (after - want).abs() > 0.01 {
        st.slow_refused = true;
        log::line(format!("slow motion: refused, the game still reads {after:.2} (another mod may have locked it)"));
        return;
    }
    st.slow = Some(want);
    log::line(format!("slow motion: on, {:.0}% of normal speed", want * 100.0));
}
