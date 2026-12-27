//! The game's own actions for the wheel's controller state (first in the 0.23.0 actions build). Method and
//! addresses from FiveNine's truekeys (GPL-3.0, github.com/FiveNine/truekeys, `crates/controls/src/hooks.rs`), for the
//! same game build; reimplemented here on our hook code. Which actions each pad input drives: `crate::actions`.
//!
//! **Action values.** An action keeps its input in rows of 48 bytes (`state+0x8`, `state` = action+0xD0): `+0x4` the
//! value now, `+0xC` the value last frame. The game reads a row through one function (`ACTION_ROW_READ`); at its
//! current-value and previous-value call sites the caller holds `state` in RDI (RSI at the history reads). Our stub
//! hands that on. For an action the wheel drives the reader gets a copy of the row with our value (the larger of ours
//! and the real one, so a controller or the keyboard still works) and a short history (changes with their times, for
//! hold and tap checks). An action the wheel leaves alone reads exactly as the game has it.
//!
//! **Pressed bit.** Some code asks `DIGITAL_PRESS` (bit 0 of `action+0x158`) instead; its calls and two tail jumps
//! go through [`digital_press`], which adds the held actions.
//!
//! **The real input.** The driving and walking actions (`crate::actions::WATCH`) are always looked up: their real
//! value (a controller's or the keyboard's, never ours) says when someone drives or walks without the wheel.
//!
//! Every site is checked byte for byte (a `call`/`jmp rel32` to the stock function) before anything is written; if
//! another mod (truekeys itself) already redirected them, nothing here is installed and the wheel's buttons are not
//! pressed in the game (the log says so).

use std::cell::UnsafeCell;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicUsize, Ordering::Acquire, Ordering::Relaxed, Ordering::Release};

use super::hook::{self, Prepared, MOV_R9_RDI, MOV_R9_RSI};
use super::log;
use crate::actions::{ACTION_COUNT, WATCH};

const ACTION_ROW_READ: usize = 0x04DB_8680;
const ROW_READ_CURRENT: usize = 0x04DB_8656;
const ROW_READ_PREVIOUS: usize = 0x0501_BD26;
const ROW_READ_HISTORY: [usize; 5] = [0x004B_7E1E, 0x00B6_0186, 0x00B6_0298, 0x00BE_9C60, 0x043A_2526];
/// The input clock (ms) the game stamps history entries with.
const INPUT_CLOCK: usize = 0x09AB_1C74;
/// Input source written into rows (what the game itself uses for "none").
const SOURCE: u32 = 0x00F0_00FF;

/// The game's input update (polls the devices, moves the input clock, takes the queued key events) and its one call,
/// from the game's update (truekeys' INPUT_UPDATE / INPUT_UPDATE_CALL). The step runs right after it: exactly once a
/// frame, before the frame's code reads the actions. A press is "just pressed" for the one frame where an action's
/// value now and last frame differ, so a step that is not once a frame makes taps count twice (a toggle on and off
/// again) or not at all (before, the step ran from the script tick).
const INPUT_UPDATE: usize = 0x041C_B8E0;
const INPUT_UPDATE_CALL: usize = 0x0223_303A;
static INPUT_HOOKED: AtomicBool = AtomicBool::new(false);
static INPUT_PREPARED: AtomicBool = AtomicBool::new(false);
pub static INPUT_STEPS: AtomicU32 = AtomicU32::new(0);

const DIGITAL_PRESS: usize = 0x007C_CB90;
const DIGITAL_CALLS: [usize; 40] = [
    0x0042_D83C, 0x0042_D967, 0x0042_D9C1, 0x0042_DA48, 0x0042_DAB0, 0x006A_C790, 0x007C_CB76, 0x0088_0687,
    0x0088_077F, 0x0094_F143, 0x0097_C28B, 0x00A2_5296, 0x00BC_11A5, 0x00BC_4EFB, 0x00CD_C8C9, 0x0159_56A5,
    0x0159_56DD, 0x018A_80BE, 0x018A_80FA, 0x018A_91F1, 0x0204_0C03, 0x0204_2A1A, 0x0204_2C24, 0x0204_2CF5,
    0x02EA_E375, 0x02FE_0F66, 0x0305_1B7E, 0x0305_1BBB, 0x0305_1ECF, 0x0305_1F07, 0x036A_C160, 0x036B_62B8,
    0x036C_3343, 0x0382_246F, 0x0430_D6A6, 0x0465_31C5, 0x0466_42D3, 0x0475_6414, 0x0475_6450,
    // the held-input watcher's check (an object that keeps going while its action stays pressed)
    0x04FA_545A,
];
const DIGITAL_JUMPS: [usize; 2] = [0x0223_DA40, 0x04AC_D9D5];

/// The player's control object, and the game's lookup from a binding to its action object.
const PAD_ONE: usize = 0x0AB7_78D0;
const RESOLVE_ACTION: usize = 0x0501_BDD0;

/// History entries kept per action.
const RING: usize = 8;
/// Actions driven at once.
const SLOTS: usize = 96;

/// What the game may see of the real input while the menu is open or buttons are being set up.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Block {
    None,
    /// The menu: driving and walking still work; the mouse, the camera and every button stay with the menu.
    Menu,
    /// Setting up buttons: nothing.
    All,
}
static BLOCK: AtomicU32 = AtomicU32::new(0);
static BLOCK_AT: AtomicU64 = AtomicU64::new(0);

/// The device thread, every pass (a block not renewed for half a second ends by itself).
pub fn set_block(b: Block) {
    BLOCK.store(b as u32, Relaxed);
    BLOCK_AT.store(super::tick::now_ms(), Relaxed);
}

pub fn block() -> Block {
    match BLOCK.load(Relaxed) {
        0 => Block::None,
        _ if super::tick::now_ms().saturating_sub(BLOCK_AT.load(Relaxed)) > 500 => Block::None,
        1 => Block::Menu,
        _ => Block::All,
    }
}

/// Whether the game may not see this action now (`state` = its row's owner; only the watched ones are known by name).
fn hidden(state: usize) -> bool {
    match block() {
        Block::None => false,
        Block::All => true,
        Block::Menu => !find_slot(state).is_some_and(|s| crate::actions::DRIVE_AND_WALK.contains(&(s.id.load(Relaxed) as u16))),
    }
}

static BASE: AtomicUsize = AtomicUsize::new(0);
static ROWS_ON: AtomicBool = AtomicBool::new(false);
static PRESS_ON: AtomicBool = AtomicBool::new(false);

// ---- what the device thread wants: a value per action (f32 bits; 0 = not driven)

static WANT: [AtomicU32; ACTION_COUNT] = [const { AtomicU32::new(0) }; ACTION_COUNT];
static WANT_IDS: std::sync::Mutex<Vec<u16>> = std::sync::Mutex::new(Vec::new());

/// The device thread: the action values the wheel presses now (anything not listed goes back to 0).
pub fn set_wanted(values: &[(u16, f32)]) {
    let Ok(mut ids) = WANT_IDS.lock() else { return };
    for &id in ids.iter() {
        if !values.iter().any(|v| v.0 == id) {
            WANT[usize::from(id)].store(0, Relaxed);
        }
    }
    ids.clear();
    for &(id, v) in values {
        if let Some(w) = WANT.get(usize::from(id)) {
            w.store(v.to_bits(), Relaxed);
            ids.push(id);
        }
    }
}

// ---- the published slots (two banks: readers may still be in the previous one)

struct Slot {
    state: AtomicUsize,
    id: AtomicU32,
    cur: AtomicU32,
    prev: AtomicU32,
    /// The wheel drives it now or changed it lately (else the row reads as the game has it).
    ours: AtomicBool,
    /// (value bits << 32) | time, oldest first; `ring_n` used.
    ring: [AtomicU64; RING],
    ring_n: AtomicU32,
}

const SLOT: Slot = Slot {
    state: AtomicUsize::new(0),
    id: AtomicU32::new(0),
    cur: AtomicU32::new(0),
    prev: AtomicU32::new(0),
    ours: AtomicBool::new(false),
    ring: [const { AtomicU64::new(0) }; RING],
    ring_n: AtomicU32::new(0),
};
static BANKS: [[Slot; SLOTS]; 2] = [[SLOT; SLOTS], [SLOT; SLOTS]];
static COUNT: [AtomicUsize; 2] = [AtomicUsize::new(0), AtomicUsize::new(0)];
static LIVE: AtomicUsize = AtomicUsize::new(0);

/// Reads of driven rows and pressed bits since the last report; when a watched action last had a real value (ms).
static READS: AtomicU32 = AtomicU32::new(0);
/// Reads per action while the wheel drives it (for the car buttons' press report).
static READS_BY: [AtomicU32; ACTION_COUNT] = [const { AtomicU32::new(0) }; ACTION_COUNT];
static PRESSES_BY: [AtomicU32; ACTION_COUNT] = [const { AtomicU32::new(0) }; ACTION_COUNT];
static PRESSES: AtomicU32 = AtomicU32::new(0);
static REAL_DRIVE_AT: AtomicU64 = AtomicU64::new(0);
static REAL_WALK_AT: AtomicU64 = AtomicU64::new(0);
static REAL_LOOK_AT: AtomicU64 = AtomicU64::new(0);

/// When a controller or the keyboard last drove (accelerate, brake, steer, handbrake) or walked, in `tick::now_ms`.
pub fn real_drive_at() -> u64 {
    REAL_DRIVE_AT.load(Relaxed)
}
pub fn real_walk_at() -> u64 {
    REAL_WALK_AT.load(Relaxed)
}
/// When the mouse (or a real right stick) last looked around.
pub fn real_look_at() -> u64 {
    REAL_LOOK_AT.load(Relaxed)
}

#[inline]
fn find_slot(state: usize) -> Option<&'static Slot> {
    let b = LIVE.load(Acquire);
    let n = COUNT[b].load(Relaxed).min(SLOTS);
    BANKS[b][..n].iter().find(|s| s.state.load(Relaxed) == state)
}

// ---- the tick: resolve, step, publish

struct Track {
    id: u16,
    cur: f32,
    changed: u32,
    history: Vec<(f32, u32)>,
}

static TRACKS: std::sync::Mutex<Vec<Track>> = std::sync::Mutex::new(Vec::new());

/// A row keeps our history this long after the wheel let go (ms of the game's input clock): taps and releases.
const KEEP_MS: u32 = 1500;

/// The action object's state (`action+0xD0`) for action `id` in the player's controls, if the current control
/// scheme binds it.
///
/// # Safety
/// `base` is the supported game image; on a game thread.
unsafe fn action_state(base: usize, id: usize) -> Option<usize> {
    let pad = (base + PAD_ONE) as *const u8;
    let binding = 0x2A50 + 4 * id;
    // SAFETY: the player's control object in the supported build (truekeys' layout).
    unsafe {
        let actions = pad.add(0x308).cast::<*const u8>().read_unaligned();
        let scheme = pad.add(0x2A45).read();
        let index = pad.add(binding).cast::<u16>().read_unaligned();
        let binding_scheme = pad.add(binding + 2).read();
        if actions.is_null() || index == 0 || binding_scheme == 0 {
            return None;
        }
        let resolve: unsafe extern "system" fn(*const u8, u8, u16, u8) -> *const u8 = std::mem::transmute(base + RESOLVE_ACTION);
        let a = resolve(actions, scheme, index, binding_scheme);
        (!a.is_null()).then(|| a as usize + 0xD0)
    }
}

/// Once per game tick, on the game's script thread: the wheel's action values published for the readers.
///
/// # Safety
/// On a game thread, the hooks installed by [`prepare`] on the supported build.
pub unsafe fn step() {
    if !INPUT_HOOKED.load(Relaxed) {
        // SAFETY: the caller's promise.
        unsafe { step_now() };
    }
}

unsafe extern "system" fn input_update() {
    let base = BASE.load(Relaxed);
    // SAFETY: the stock function the redirected call was going to.
    let update: unsafe extern "system" fn() = unsafe { std::mem::transmute(base + INPUT_UPDATE) };
    unsafe { update() };
    if INPUT_HOOKED.load(Relaxed) {
        INPUT_STEPS.fetch_add(1, Relaxed);
        // SAFETY: the game's own update thread, right after its input update.
        unsafe { step_now() };
    }
}

unsafe fn step_now() {
    if !ROWS_ON.load(Relaxed) {
        return;
    }
    let base = BASE.load(Relaxed);
    // SAFETY: the game's input clock (a plain u32 in the supported image).
    let clock = unsafe { ((base + INPUT_CLOCK) as *const u32).read_unaligned() };
    let Ok(mut tracks) = TRACKS.lock() else { return };
    let wanted: Vec<u16> = WANT_IDS.lock().map(|g| g.clone()).unwrap_or_default();
    for &id in &wanted {
        if !tracks.iter().any(|t| t.id == id) {
            tracks.push(Track { id, cur: 0.0, changed: clock, history: Vec::new() });
        }
    }
    let mut publish: Vec<(usize, u16, f32, f32, bool, Vec<(f32, u32)>)> = Vec::new();
    let mut edges: Vec<(u16, bool)> = Vec::new();
    for t in tracks.iter_mut() {
        let want = f32::from_bits(WANT[usize::from(t.id)].load(Relaxed));
        let prev = t.cur;
        if (want != 0.0) != (prev != 0.0) {
            edges.push((t.id, want != 0.0));
        }
        // the history keeps presses and releases (an analog value moving keeps one entry per crossing)
        if (want != 0.0) != (prev != 0.0) || (want - prev).abs() > 0.5 {
            t.history.push((want, clock));
            if t.history.len() > RING {
                t.history.remove(0);
            }
            t.changed = clock;
        }
        t.cur = want;
    }
    tracks.retain(|t| t.cur != 0.0 || clock.wrapping_sub(t.changed) < KEEP_MS);
    for t in tracks.iter() {
        // SAFETY: the caller's promise.
        let state = unsafe { action_state(base, usize::from(t.id)) };
        // the car buttons: what the game made of each press, for the log
        if let Some(a) = crate::actions::by_id(t.id) {
            let i = usize::from(t.id);
            let edge = edges.iter().find(|e| e.0 == t.id).map(|e| e.1);
            if edge == Some(true) {
                READS_BY[i].store(0, Relaxed);
                PRESSES_BY[i].store(0, Relaxed);
                if state.is_none() {
                    log::line(format!("car button {}: pressed, but the game's current controls have no {} (another vehicle or control scheme?)", a.label, a.name));
                }
            } else if edge == Some(false) {
                log::line(format!(
                    "car button {}: released; the game read it {} times as a value and {} as pressed while held",
                    a.label,
                    READS_BY[i].swap(0, Relaxed),
                    PRESSES_BY[i].swap(0, Relaxed)
                ));
            }
        }
        if let Some(state) = state {
            publish.push((state, t.id, t.cur, t.cur, true, t.history.clone()));
        }
    }
    // the previous value: what the last publish said for the same action
    let last = LIVE.load(Relaxed);
    let n_last = COUNT[last].load(Relaxed).min(SLOTS);
    for p in publish.iter_mut() {
        p.3 = BANKS[last][..n_last].iter().find(|s| s.id.load(Relaxed) == u32::from(p.1) && s.ours.load(Relaxed)).map_or(0.0, |s| f32::from_bits(s.cur.load(Relaxed)));
    }
    for &id in &WATCH {
        if !publish.iter().any(|p| p.1 == id) {
            // SAFETY: as above.
            if let Some(state) = unsafe { action_state(base, usize::from(id)) } {
                publish.push((state, id, 0.0, 0.0, false, Vec::new()));
            }
        }
    }
    let next = 1 - last;
    let n = publish.len().min(SLOTS);
    for (slot, (state, id, cur, prev, ours, history)) in BANKS[next].iter().zip(publish.into_iter().take(n)) {
        slot.state.store(state, Relaxed);
        slot.id.store(u32::from(id), Relaxed);
        slot.cur.store(cur.to_bits(), Relaxed);
        slot.prev.store(prev.to_bits(), Relaxed);
        slot.ours.store(ours, Relaxed);
        for (r, &(v, at)) in slot.ring.iter().zip(history.iter()) {
            r.store((u64::from(v.to_bits()) << 32) | u64::from(at), Relaxed);
        }
        slot.ring_n.store(history.len().min(RING) as u32, Relaxed);
    }
    COUNT[next].store(n, Relaxed);
    LIVE.store(next, Release);
}

type Row = [u32; 12];
#[repr(C)]
struct RowAndRing {
    row: Row,
    ring: [u32; 3 * (RING + 1)],
}
struct RowCell(UnsafeCell<RowAndRing>);
// SAFETY: each cell is written by one reader at a time (2048 handed out in turn) and read right after by the same
// game code.
unsafe impl Sync for RowCell {}
static CELLS: [RowCell; 2048] = [const { RowCell(UnsafeCell::new(RowAndRing { row: [0; 12], ring: [0; 3 * (RING + 1)] })) }; 2048];
static CELL_AT: AtomicUsize = AtomicUsize::new(0);

fn further(a: f32, b: f32) -> f32 {
    if b.abs() > a.abs() { b } else { a }
}

unsafe extern "system" fn row_read(count: u32, rows: *const Row, index: u32, state: *const u8) -> *const Row {
    let base = BASE.load(Relaxed);
    // SAFETY: the stock function the redirected call was going to.
    let native: unsafe extern "system" fn(u32, *const Row, u32) -> *const Row = unsafe { std::mem::transmute(base + ACTION_ROW_READ) };
    let original = unsafe { native(count, rows, index) };
    if index != 0 || original.is_null() || state.is_null() {
        return original;
    }
    if hidden(state as usize) {
        // SAFETY: the game's row; ours goes back in its place, at rest.
        return unsafe { publish_row(original.read_unaligned(), 0.0, 0.0, &[]) };
    }
    let Some(slot) = find_slot(state as usize) else { return original };
    let id = slot.id.load(Relaxed) as u16;
    // SAFETY: the game's row (48 bytes) the stock function returned.
    let mut copy = unsafe { original.read_unaligned() };
    // the mouse's look values are small per frame: any movement counts
    let far = if matches!(id, crate::actions::LOOK_LR | crate::actions::LOOK_UD) { 0.001 } else { 0.2 };
    if WATCH.contains(&id) && f32::from_bits(copy[1]).abs() > far {
        let now = super::tick::now_ms();
        match id {
            crate::actions::MOVE_LR | crate::actions::MOVE_UD => &REAL_WALK_AT,
            crate::actions::LOOK_LR | crate::actions::LOOK_UD => &REAL_LOOK_AT,
            _ => &REAL_DRIVE_AT,
        }
        .store(now, Relaxed);
    }
    if !slot.ours.load(Relaxed) {
        return original;
    }
    let cur = f32::from_bits(slot.cur.load(Relaxed));
    let prev = f32::from_bits(slot.prev.load(Relaxed));
    READS.fetch_add(1, Relaxed);
    if let Some(c) = READS_BY.get(usize::from(id)) {
        c.fetch_add(1, Relaxed);
    }
    copy[1] = further(f32::from_bits(copy[1]), cur).to_bits();
    copy[3] = further(f32::from_bits(copy[3]), prev).to_bits();
    let n = (slot.ring_n.load(Relaxed) as usize).min(RING);
    let mut history = [0u64; RING];
    for (h, r) in history.iter_mut().zip(&slot.ring) {
        *h = r.load(Relaxed);
    }
    if cur != 0.0 {
        copy[0] = SOURCE;
    }
    if prev != 0.0 {
        copy[2] = SOURCE;
    }
    let (now, before) = (f32::from_bits(copy[1]), f32::from_bits(copy[3]));
    unsafe { publish_row(copy, now, before, &history[..n]) }
}

/// A row for the game to read: `row` with these values and this history (changes, oldest first, after a rest at time 0).
/// The game's layout: row +0x18 capacity, +0x1C count, +0x20 entries, +0x28 newest index; an entry is source, value,
/// time.
unsafe fn publish_row(mut row: Row, cur: f32, prev: f32, history: &[u64]) -> *const Row {
    let cell = &CELLS[CELL_AT.fetch_add(1, Relaxed) % CELLS.len()];
    let out = cell.0.get();
    row[1] = cur.to_bits();
    row[3] = prev.to_bits();
    // SAFETY: our cell (see RowCell).
    unsafe {
        let ring = &mut (*out).ring;
        ring[..3].copy_from_slice(&[SOURCE, 0, 0]);
        for (i, e) in history.iter().take(RING).enumerate() {
            ring[3 * (i + 1)] = SOURCE;
            ring[3 * (i + 1) + 1] = (e >> 32) as u32;
            ring[3 * (i + 1) + 2] = *e as u32;
        }
        let ptr = ring.as_ptr() as u64;
        row[6] = (RING + 1) as u32;
        row[7] = (history.len().min(RING) + 1) as u32;
        row[8] = ptr as u32;
        row[9] = (ptr >> 32) as u32;
        row[10] = history.len().min(RING) as u32;
        row[11] = 0;
        (*out).row = row;
    }
    out.cast::<Row>().cast_const()
}

// ---- the pressed bit

unsafe extern "system" fn digital_press(action: *const u8) -> bool {
    let base = BASE.load(Relaxed);
    // SAFETY: the stock function the redirected call was going to.
    let native: unsafe extern "system" fn(*const u8) -> bool = unsafe { std::mem::transmute(base + DIGITAL_PRESS) };
    if action.is_null() {
        return unsafe { native(action) };
    }
    if hidden(action as usize + 0xD0) {
        return false;
    }
    if unsafe { native(action) } {
        return true;
    }
    // SAFETY: the game's action object (truekeys' layout): enabled bit, then the state's flags.
    unsafe {
        if action.add(0x158).read() & 2 == 0 {
            return false;
        }
        let state = action.add(0xD0);
        if state.add(0x45).read() != 1 || state.add(0x46).read() & 1 != 0 {
            return false;
        }
        match find_slot(state as usize) {
            Some(slot) if slot.ours.load(Relaxed) && f32::from_bits(slot.cur.load(Relaxed)).abs() > 0.5 => {
                PRESSES.fetch_add(1, Relaxed);
                if let Some(c) = PRESSES_BY.get(slot.id.load(Relaxed) as usize) {
                    c.fetch_add(1, Relaxed);
                }
                true
            }
            _ => false,
        }
    }
}

// ---- install

/// The hooks, ready for [`hook::commit`] with the others. Value reads are needed; the pressed-bit reads are added
/// when they all match. Errors (another mod on the sites, a different build) leave everything as it was.
///
/// # Safety
/// `base` is the mapped game image.
pub unsafe fn prepare(base: usize) -> Result<(Vec<Prepared>, bool), String> {
    BASE.store(base, Relaxed);
    let mut rows = Vec::new();
    let sites = [(ROW_READ_CURRENT, &MOV_R9_RDI[..]), (ROW_READ_PREVIOUS, &MOV_R9_RDI[..])]
        .into_iter()
        .chain(ROW_READ_HISTORY.iter().map(|&s| (s, &MOV_R9_RSI[..])));
    for (site, prefix) in sites {
        // SAFETY: the game's image; checked before anything is written.
        let p = unsafe { hook::prepare_redirect(base + site, 0xE8, base + ACTION_ROW_READ, prefix, row_read as *const () as usize) }
            .map_err(|e| format!("action value reads: {e}"))?;
        rows.push(p);
    }
    let mut press = Vec::new();
    let mut press_ok = true;
    for &site in &DIGITAL_CALLS {
        // SAFETY: as above.
        match unsafe { hook::prepare_redirect(base + site, 0xE8, base + DIGITAL_PRESS, &[], digital_press as *const () as usize) } {
            Ok(p) => press.push(p),
            Err(e) => {
                log::line(format!("game actions: pressed-bit reads not hooked ({e}); values only"));
                press_ok = false;
                break;
            }
        }
    }
    if press_ok {
        for &site in &DIGITAL_JUMPS {
            // SAFETY: as above.
            match unsafe { hook::prepare_redirect(base + site, 0xE9, base + DIGITAL_PRESS, &[], digital_press as *const () as usize) } {
                Ok(p) => press.push(p),
                Err(e) => {
                    log::line(format!("game actions: pressed-bit reads not hooked ({e}); values only"));
                    press_ok = false;
                    break;
                }
            }
        }
    }
    if press_ok {
        rows.extend(press);
    }
    // SAFETY: as above.
    match unsafe { hook::prepare_redirect(base + INPUT_UPDATE_CALL, 0xE8, base + INPUT_UPDATE, &[], input_update as *const () as usize) } {
        Ok(p) => {
            rows.push(p);
            INPUT_PREPARED.store(true, Relaxed);
        }
        Err(e) => log::line(format!("game actions: the input update is not hookable ({e}); stepping from the script tick (taps may be missed)")),
    }
    Ok((rows, press_ok))
}

/// After [`hook::commit`] wrote the prepared hooks.
pub fn installed(press: bool) {
    INPUT_HOOKED.store(INPUT_PREPARED.load(Relaxed), Relaxed);
    ROWS_ON.store(true, Relaxed);
    PRESS_ON.store(press, Relaxed);
}

pub fn is_on() -> bool {
    ROWS_ON.load(Relaxed)
}

/// For the log: how often the game read what the wheel pressed since the last call.
pub fn report() -> Option<String> {
    if !is_on() {
        return None;
    }
    let r = READS.swap(0, Relaxed);
    let p = PRESSES.swap(0, Relaxed);
    let steps = INPUT_STEPS.swap(0, Relaxed);
    (r + p > 0 || steps > 0).then(|| format!("game actions: {r} value reads and {p} pressed reads of what the wheel pressed; {steps} steps after the game's input update"))
}
