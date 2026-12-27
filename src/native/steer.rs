//! Raw steering: the game's own steering never overrides the wheel.
//!
//! What 0.9.4's hunt found (build 1.0.2.1): every car keeps a table of requested inputs, and one game function
//! writes into it (game+0x5299ca0: the car's input component in rcx, the input's key in the high half of rdx, a
//! pointer to the value in r8). Each frame two callers write steering for the player's car: the mod (through
//! `SET_VEHICLE_CONTROL_INPUT_FLOAT`, exactly the wheel) and the game's own player-steering code, whose value
//! differs by about 0.2 while sliding (it countersteers on its own). Whichever came last won, so the car steered
//! partly by itself.
//!
//! This hook sits at that function's start. The game adds its input sources together (the wheel's value
//! here plus the mod's own write steered twice as far), and the mod's own write lasts only the frame it lands in
//! (0.11.3's log: the car's steering read exactly 0 for 40-140 ms in slides, frames the mod's tick missed, while
//! this hook zeroed the game's share). So since 0.11.4 the wheel steers through the game's own write alone: while
//! the wheel's value is current, every steering write the game makes for the player's car carries the wheel's value,
//! centre included, and the mod writes no steering of its own. One source, written every frame by the game itself.
//!
//! The game writes steering twice a frame from two places in its code, and adds both (0.11.4's log: +0.45
//! sent, +1.00 read; +0.10 sent, +0.20 read). So the wheel rides in one of them only: the hook learns the writers by
//! their return address, the busiest one carries the wheel (once a frame, frames told apart by the rhythm of the writes since 0.13), and every other write is zeroed. Until it has learned, the mod writes steering itself as in 0.11.3.

use std::cell::Cell;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering::Relaxed};

use super::hook::Regs;
use super::tick;

pub const SETTER: usize = 0x529_9ca0;
/// push r15; push r14; push r13: whole instructions, nothing position-dependent.
pub const SETTER_PROLOGUE: [u8; 6] = [0x41, 0x57, 0x41, 0x56, 0x41, 0x55];
const STEER_KEY: u32 = 0x74D5_E091;

/// The setting ("Raw steering").
pub static ENABLED: AtomicBool = AtomicBool::new(true);
/// The player's car's input component (set by the tick when it finds the car).
pub static PLAYER_COMP: AtomicU64 = AtomicU64::new(0);
/// The wheel's steering as last sent (f32 bits), and whether it is current.
pub static WHEEL: AtomicU32 = AtomicU32::new(0);
pub static WHEEL_VALID: AtomicBool = AtomicBool::new(false);

/// The tandem partner's input component while the mod drives that car (0: nobody's), and until when (ms). The game's own
/// driver sits in it and writes steering, gas and brakes too, and the game adds what it is given: his are zeroed, the
/// mod's pass.
pub static PARTNER_COMP: AtomicU64 = AtomicU64::new(0);
pub static PARTNER_UNTIL: AtomicU64 = AtomicU64::new(0);
/// The game's writes zeroed in that car: steering, gas, brake, handbrake. For the log.
pub static PARTNER_ZEROED: [AtomicU64; 4] = [const { AtomicU64::new(0) }; 4];
/// Steering, gas, brake, handbrake.
pub const KEYS: [u32; 4] = [STEER_KEY, 0xEA01_51DC, 0x0E83_633C, 0x281E_61A5];

thread_local! {
    /// Set while the mod's own input write runs on this thread.
    static OURS: Cell<bool> = const { Cell::new(false) };
}

/// Runs `f` marked as the mod's own write (it passes the hook untouched).
pub fn ours<T>(f: impl FnOnce() -> T) -> T {
    OURS.with(|o| o.set(true));
    let out = f();
    OURS.with(|o| o.set(false));
    out
}

/// When the hook last put the wheel's value into a game write (ms): the mod's own steering write stays off while
/// this is recent, so the two never add up.
pub static LAST_REPLACE_MS: AtomicU64 = AtomicU64::new(0);
/// When the wheel's value was last set (ms); older than [`FRESH_FOR_MS`] it is not used.
pub static WHEEL_AT_MS: AtomicU64 = AtomicU64::new(0);
const FRESH_FOR_MS: u64 = 250;

/// The game code writing the player's steering: return addresses and how many writes each made, for choosing the
/// carrier (the busiest).
static WRITERS: [AtomicU64; 4] = [const { AtomicU64::new(0) }; 4];
static WRITER_COUNTS: [AtomicU64; 4] = [const { AtomicU64::new(0) }; 4];
/// The writer chosen to carry the wheel (a return address), 0 while learning.
static CARRIER: AtomicU64 = AtomicU64::new(0);
/// Writes seen while learning.
static LEARNED_FROM: AtomicU64 = AtomicU64::new(0);
const LEARN_WRITES: u64 = 60;
/// Frames, as the game's steering writes for the player's car mark them (see [`starts_frame`]), and
/// when the last one began: the mod's tick runs once a frame by these while driving.
pub static FRAMES: AtomicU64 = AtomicU64::new(0);
pub static FRAME_AT_MS: AtomicU64 = AtomicU64::new(0);
static LAST_WRITE_US: AtomicU64 = AtomicU64::new(0);
/// The gap before the last write (microseconds), to tell a frame's second write from the next frame's first.
static LAST_GAP_US: AtomicU64 = AtomicU64::new(0);
/// The usual frame length (microseconds), averaged from the gaps that started frames; 0 until known.
static FRAME_US: AtomicU64 = AtomicU64::new(0);
/// The frame the mod's own (non-zero) steering write last landed in.
static OURS_FRAME: AtomicU64 = AtomicU64::new(u64::MAX);

/// Whether a write `gap` microseconds after the previous one starts a frame, given the gap before that one and the
/// usual frame length: clearly longer than the gap before (a frame's two writes are close together; one write a frame
/// gives gaps alike), or over half a usual frame (the first frame after a hitch, whose gap looks short next to the
/// hitch's: 0.13.0 zeroed that frame's steering).
fn starts_frame(gap: u64, prev_gap: u64, frame: u64) -> bool {
    gap > 1_000 && (gap * 10 > prev_gap * 6 || (frame > 0 && gap * 2 > frame))
}

fn now_us() -> u64 {
    static EPOCH: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();
    EPOCH.get_or_init(std::time::Instant::now).elapsed().as_micros() as u64 + 1
}

/// Counts a write from `ret`.
fn note_writer(ret: u64) {
    for i in 0..WRITERS.len() {
        let w = WRITERS[i].load(Relaxed);
        if w == ret || (w == 0 && WRITERS[i].compare_exchange(0, ret, Relaxed, Relaxed).is_ok()) || WRITERS[i].load(Relaxed) == ret {
            WRITER_COUNTS[i].fetch_add(1, Relaxed);
            return;
        }
    }
}

/// After enough writes, the busiest writer becomes the carrier.
fn maybe_choose() {
    if CARRIER.load(Relaxed) != 0 || LEARNED_FROM.fetch_add(1, Relaxed) + 1 < LEARN_WRITES {
        return;
    }
    let best = (0..WRITERS.len()).max_by_key(|&i| WRITER_COUNTS[i].load(Relaxed));
    if let Some(i) = best {
        let writer = WRITERS[i].load(Relaxed);
        CARRIER.store(writer, Relaxed);
        super::log::line(format!("raw steering: the wheel rides in the game's own steering write at game+{:#x}", writer.wrapping_sub(super::image::base() as u64)));
    }
}

/// Whether the hook is carrying the wheel's steering right now (so the mod must not write steering itself).
pub fn carrying(now: u64) -> bool {
    ENABLED.load(Relaxed) && PLAYER_COMP.load(Relaxed) != 0 && now.saturating_sub(LAST_REPLACE_MS.load(Relaxed)) < 200
}

/// Before the game's input setter.
///
/// # Safety
/// Called only by the hook's thunk, with its saved registers.
pub unsafe extern "C" fn before(regs: *mut Regs) {
    if HOOK_DEAD.load(Relaxed) {
        return;
    }
    let _inside = super::watchdog::Inside::new(super::watchdog::IN_STEER);
    // SAFETY: as for the body; a panic is caught here (one leaving an `extern "C"` function aborts the game).
    if std::panic::catch_unwind(|| unsafe { before_body(regs) }).is_err() {
        HOOK_DEAD.store(true, Relaxed);
        super::log::line("raw steering: its hook panicked (see the line above); raw steering is off for the rest of this run");
    }
}

/// A panic in the steering hook: it stands aside for the rest of the run.
static HOOK_DEAD: AtomicBool = AtomicBool::new(false);

/// # Safety
/// Called only from [`before`], with the thunk's saved registers.
unsafe fn before_body(regs: *mut Regs) {
    // SAFETY: the thunk's saved registers.
    let r = unsafe { &*regs };
    let partner = PARTNER_COMP.load(Relaxed);
    if partner != 0 && r.rcx == partner {
        let key = (r.rdx >> 32) as u32;
        let ours = OURS.with(|o| o.get()) || tick::now_ms() > PARTNER_UNTIL.load(Relaxed);
        if let Some(i) = KEYS.iter().position(|k| *k == key).filter(|_| !ours && r.r8 != 0) {
            // SAFETY: the setter reads its value through this pointer right after; the caller's own variable.
            unsafe { (r.r8 as *mut u32).write_volatile(0) };
            PARTNER_ZEROED[i].fetch_add(1, Relaxed);
        }
        return;
    }
    if (r.rdx >> 32) as u32 != STEER_KEY || !ENABLED.load(Relaxed) {
        return;
    }
    let comp = PLAYER_COMP.load(Relaxed);
    if comp == 0 || r.rcx != comp || r.r8 == 0 {
        return;
    }
    if OURS.with(|o| o.get()) {
        // SAFETY: the value the setter is about to read (the float in the qword at r8).
        let v = unsafe { (r.r8 as *const f32).read_volatile() };
        if v != 0.0 {
            OURS_FRAME.store(FRAMES.load(Relaxed), Relaxed);
        }
        return;
    }
    let now = tick::now_ms();
    // A new frame by the rhythm of the writes, not a fixed time (a 4 ms gate let both writes of a frame carry
    // the wheel when a hitch spread them apart: the car steered twice as far for a moment). The game writes twice a
    // frame, close together; frames are further apart. A write after a gap clearly longer than the gap before it
    // starts a frame (a lone write a frame, gaps alike, starts one too); at any frame rate, through hitches.
    let us0 = now_us();
    let gap = us0.saturating_sub(LAST_WRITE_US.swap(us0, Relaxed));
    let prev_gap = LAST_GAP_US.swap(gap, Relaxed);
    let frame = FRAME_US.load(Relaxed);
    let first_of_frame = starts_frame(gap, prev_gap, frame);
    if first_of_frame {
        // the usual frame length, from frame-to-frame gaps (hitches only nudge it)
        if (2_000..200_000).contains(&gap) {
            FRAME_US.store(if frame == 0 { gap } else { (frame * 7 + gap) / 8 }, Relaxed);
        }
        FRAMES.fetch_add(1, Relaxed);
        FRAME_AT_MS.store(now, Relaxed);
    }
    if !WHEEL_VALID.load(Relaxed) || now.saturating_sub(WHEEL_AT_MS.load(Relaxed)) > FRESH_FOR_MS {
        return;
    }
    if CARRIER.load(Relaxed) == 0 {
        note_writer(r.ret);
        maybe_choose();
    }
    let carrier = CARRIER.load(Relaxed);
    // The carrier, once a frame (its own second write would add the wheel again). Not in a frame where the mod's own
    // steering write already landed (taking over from it): zeroed, but the carry claimed, so the mod stops its own
    // writes from the next tick and the two never add up.
    let ours_this_frame = OURS_FRAME.load(Relaxed) == FRAMES.load(Relaxed);
    let eligible = carrier != 0 && r.ret == carrier && first_of_frame;
    let carry = eligible && !ours_this_frame;
    if eligible && ours_this_frame {
        LAST_REPLACE_MS.store(now, Relaxed);
    }
    let value = if carry { WHEEL.load(Relaxed) } else { 0 };
    // SAFETY: the setter reads its value through this pointer (a qword at r8, the float in its low half) right
    // after; the caller's own variable, writable.
    unsafe { (r.r8 as *mut u32).write_volatile(value) };
    if carry {
        LAST_REPLACE_MS.store(now, Relaxed);
    }
}

#[cfg(test)]
mod tests {
    use super::starts_frame;

    #[test]
    fn frames_are_told_by_the_rhythm_at_any_frame_rate() {
        let f30 = 33_000;
        // 30 fps, two writes 0.3 ms apart: the first of each pair starts a frame, the second does not
        assert!(starts_frame(33_000, 300, f30));
        assert!(!starts_frame(300, 33_000, f30));
        // a hitch spreads a frame's writes 6 ms apart: still one frame (0.12's 4 ms gate carried both)
        assert!(starts_frame(40_000, 300, f30));
        assert!(!starts_frame(6_000, 40_000, f30));
        // the frame after a 100 ms hitch still starts a frame (0.13.0 zeroed it)
        assert!(starts_frame(33_000, 100_000, f30));
        // 240 fps
        assert!(starts_frame(4_000, 200, 4_200));
        assert!(!starts_frame(200, 4_000, 4_200));
        // one write a frame: every write starts one
        assert!(starts_frame(33_000, 33_500, f30));
        assert!(starts_frame(16_500, 16_700, 16_600));
        // before the frame length is known
        assert!(starts_frame(33_000, 300, 0));
        assert!(!starts_frame(300, 33_000, 0));
    }

}
