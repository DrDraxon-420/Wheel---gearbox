//! Manual gearbox, ported from jackonick's Manual 6 (GPL-3.0-or-later, derived from VIctory's call hooks) to
//! run inside this mod instead of inside a layer. The gearbox logic is unchanged; what changed:
//!
//! * it is installed while the game already runs (the hook is written with the game's threads suspended);
//! * shift paddles and the clutch pedal of a wheel reach it directly ([`shift`], [`set_wheel_clutch`]), so they
//!   never become pad buttons the game could also see;
//! * a controller still works as with Manual 6: [`filter_pad`] is called on the pad the game reads (B/X taps shift,
//!   LB holds the clutch, B+X switches), using XInput button bits;
//! * whether the player sits in a vehicle comes from this mod's own frame tick ([`set_in_vehicle`]);
//! * the dump and HUD-file helpers are left out; readings go to the overlay ([`reading`]).
//!
//! Manual 6's own description follows.
//!
//! Manual gearbox for GTA VI (Xbox Series build 1.0.2.1) on VIctory-family
//! layers. Drop this folder into your layer's crate, call [`install`] with the title's
//! mapped image base before title code runs, and pass every gamepad reading through
//! [`filter_pad`]. See README.md / AI-INSTALL.md / SPEC.md beside it.
//! License: GPL-3.0-or-later (derived from VIctory's call hooks).
//!
//! (Build 1.0.2.1; RVAs from the preferred base 0x140000000.)
//!
//! The game's gearbox already has a lowest and a highest allowed gear: its
//! update 0x145199c60 (rcx = the gearbox) ends by clamping the gear it wants
//! (`+0xcc`) into `[+0xdc, +0xd8]`, then shifts there with its own clutch,
//! shift time and torque cut, and its rev limiter (0x14519e150) cuts the
//! throttle at the top of a gear. Manual mode holds both limits on the gear
//! the driver picked for the length of that update (restored on its
//! return), so the car shifts only when told, with the game's own shift.
//!
//! Gearbox fields: `+0x08` handling, `+0x28` ratios (f32 per gear, index
//! `+0xe4` reverse (negative), `+0xe8` first, up to `+0xd4 - 1` top),
//! `+0x74`, `+0x78` the speed-to-revs factors, `+0xc4` engaged gear, `+0xcc`
//! wanted gear, `+0xd8` / `+0xdc` highest / lowest allowed gear. The update's
//! arguments (seen in a drive, 2026-12-04): xmm1 the throttle (0 to 1, the
//! pad's RT a little smoothed), xmm2 / xmm3 the engine's idle and top speed
//! (rad/s: 78.54 = 750 rpm, 628.3 = 6000 rpm; the engine's `+0x74`, `+0x70`),
//! the fifth (stack) the engine's speed now (rad/s; the update multiplies it
//! by 60/2pi).
//!
//! Which gearbox is the player's: the one whose throttle follows the pad's
//! RT (a partly pressed trigger, or a released one while AI cars drive on,
//! tells them apart). Only that one is touched; every other vehicle drives
//! as before.
//!
//! Controls (pad, while the player drives): B and X pressed together switch
//! manual on and off (`VICTORY_MANUAL=1` starts on; not L3 + R3: that is the
//! game's special ability); B shifts up, X down (taps; holding either past
//! [`TAP`] gives the game its own action back, in automatic at once). A
//! downshift that would over-rev is refused. `VICTORY_MANUAL_KEYS=up,down`
//! picks other buttons (names: A B X Y LB RB LS RS UP DOWN LEFT RIGHT VIEW).
//! LB held (manual) is the clutch: the gearbox's drive state (`+0x50`) is 3, no
//! torque to the wheels, from each update's return to the next's entry, where
//! the game's own comes back (`VICTORY_MANUAL_CLUTCH=<button>`, `off` none).
//! Optional layer hook: [`set_in_vehicle`] (the game's word on sitting in a
//! vehicle: nothing on foot).

use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU32, AtomicU64, AtomicUsize, Ordering::{Acquire,Relaxed,Release}};
use std::sync::{LazyLock, Mutex, PoisonError};
use std::time::{Duration, Instant};

use super::hook as callhook;
use super::hook::Regs;
use super::log;

const PREFERRED: usize = 0x1_4000_0000;
const UPDATE: usize = 0x0519_9c60;
/// `push r15; push r14; push r13; push r12`.
const UPDATE_PROLOGUE: [u8; 8] = [0x41, 0x57, 0x41, 0x56, 0x41, 0x55, 0x41, 0x54];

const RATIOS: u64 = 0x28;
const ENGAGED: u64 = 0xc4;
const WANTED: u64 = 0xcc;
const GEARS: u64 = 0xd4;
const HIGHEST: u64 = 0xd8;
const LOWEST: u64 = 0xdc;
const REVERSE: u64 = 0xe4;
const FIRST: u64 = 0xe8;
/// The gearbox's drive state (`0x145199b70`, after the update, gives the wheels the engine's torque by it:
/// 0 all, 1 and 2 all unless the byte at +0x6c is set, 3 none, 4 times the clutch at +0x58, others none).
const DRIVE_STATE: u64 = 0x50;
/// The state the clutch held puts it in: no torque to the wheels.
const DRIVE_NONE: i32 = 3;
/// The state in which the wheels get the engine's torque times the share at [`DRIVE_SHARE`] (f32).
const DRIVE_SLIP: i32 = 4;
const DRIVE_SHARE: u64 = 0x58;
/// In states 1 and 2, no torque while this byte is set.
const DRIVE_HELD: u64 = 0x6c;
/// The game's own clutch is [`DRIVE_SHARE`] (0 open, 1 closed); this is where it is going (f32, 0 or 1).
const CLUTCH_TO: u64 = 0x60;
/// Seconds the game has waited in the shift under way (f32).
const SHIFT_TIMER: u64 = 0x70;

/// A press shorter than this is a shift; longer, the game gets the button.
const TAP: Duration = Duration::from_millis(250);
/// A downshift landing above this share of the gear's top revs is refused
/// (a "money shift"); up to it the car lands at or past the top and the
/// game's own limiter and engine braking take it from there (playtest,
/// 2026-12-04: a downshift should bring the revs up to the top).
const OVER_REV: f32 = 1.15;

/// Pad buttons (XInput's `wButtons` bits: this port filters the pad as XInput reports it).
pub mod pad {
    pub const A: u32 = 0x1000;
    pub const B: u32 = 0x2000;
    pub const X: u32 = 0x4000;
    pub const Y: u32 = 0x8000;
    pub const UP: u32 = 0x0001;
    pub const DOWN: u32 = 0x0002;
    pub const LEFT: u32 = 0x0004;
    pub const RIGHT: u32 = 0x0008;
    pub const LB: u32 = 0x0100;
    pub const RB: u32 = 0x0200;
    pub const LS: u32 = 0x0040;
    pub const RS: u32 = 0x0080;
    pub const VIEW: u32 = 0x0020;

    pub fn named(name: &str) -> Option<u32> {
        Some(match name.trim().to_ascii_uppercase().as_str() {
            "A" => A,
            "B" => B,
            "X" => X,
            "Y" => Y,
            "UP" => UP,
            "DOWN" => DOWN,
            "LEFT" => LEFT,
            "RIGHT" => RIGHT,
            "LB" => LB,
            "RB" => RB,
            "LS" | "L3" => LS,
            "RS" | "R3" => RS,
            "VIEW" => VIEW,
            _ => return None,
        })
    }
}

static BASE: AtomicUsize = AtomicUsize::new(0);
static AFTER: AtomicUsize = AtomicUsize::new(0);
/// Manual mode on (the driver's switch).
static MANUAL: AtomicBool = AtomicBool::new(false);
/// Shifts asked for and not yet applied: + up, - down.
static PENDING: AtomicI32 = AtomicI32::new(0);
/// The pad's triggers as last read (f32 bits): left, right.
static TRIGGERS: [AtomicU32; 2] = [AtomicU32::new(0), AtomicU32::new(0)];
/// The player's gearbox, and when it was last updated (ms since start).
static PLAYER: AtomicU64 = AtomicU64::new(0);
static PLAYER_SEEN: AtomicU64 = AtomicU64::new(0);
/// The gear manual mode holds (gearbox index), -1 for none yet.
static HELD: AtomicI32 = AtomicI32::new(-1);
/// For the display: the signed logical gear (-1 reverse, 0 neutral, 1 first, ...), the revs as a share of the top (f32 bits), rpm,
/// and when a downshift was last refused (ms).
static SHOWN_GEAR: AtomicI32 = AtomicI32::new(i32::MIN);
static SHOWN_VEH: [AtomicU64; 2] = [AtomicU64::new(0), AtomicU64::new(0)];
static SHOWN_AT: AtomicU64 = AtomicU64::new(0);
static SHOWN_REVS: AtomicU32 = AtomicU32::new(0);
static SHOWN_RPM: AtomicU32 = AtomicU32::new(0);
/// Idle as a share of the top revs, and how many forward gears.
static SHOWN_IDLE: AtomicU32 = AtomicU32::new(0);
static SHOWN_GEARS: AtomicI32 = AtomicI32::new(0);
static REFUSED_AT: AtomicU64 = AtomicU64::new(0);

static START: LazyLock<Instant> = LazyLock::new(Instant::now);

fn ms() -> u64 {
    START.elapsed().as_millis() as u64
}

static KEYS: LazyLock<(u32, u32)> = LazyLock::new(|| {
    let default = (pad::B, pad::X);
    let Ok(text) = std::env::var("VICTORY_MANUAL_KEYS") else { return default };
    let mut it = text.split(',').map(pad::named);
    match (it.next().flatten(), it.next().flatten()) {
        (Some(up), Some(down)) if up != down => (up, down),
        _ => {
            log::line(format!("gearbox: VICTORY_MANUAL_KEYS={text}: want two different buttons as up,down; B,X kept"));
            default
        }
    }
});

/// The clutch button: held in manual while driving, the drive is out after every gearbox update (the
/// throttle revs the engine, the wheels are free), and the title does not see the button. `VICTORY_MANUAL_CLUTCH=<button>` (default LB, the game's holster / trunk button in a car;
/// on foot it passes untouched), `off` for none.
static CLUTCH_KEY: LazyLock<u32> = LazyLock::new(|| match std::env::var("VICTORY_MANUAL_CLUTCH") {
    Ok(v) if matches!(v.trim(), "0" | "off" | "none") => 0,
    Ok(v) => pad::named(&v).unwrap_or_else(|| {
        log::line(format!("gearbox: VICTORY_MANUAL_CLUTCH={v}: not a button name; LB kept"));
        pad::LB
    }),
    Err(_) => pad::LB,
});
/// The controller's shift and clutch buttons as the mod's settings set them ([`set_pad_keys`]); 0 = not set yet,
/// then the environment's (Manual 6's variables) or B, X and LB.
static PAD_UP: AtomicU32 = AtomicU32::new(0);
static PAD_DOWN: AtomicU32 = AtomicU32::new(0);
static PAD_CLUTCH: AtomicU32 = AtomicU32::new(u32::MAX);

/// The controller's buttons from the settings: shift up, shift down, clutch (0 = no clutch button).
pub fn set_pad_keys(up: u32, down: u32, clutch: u32) {
    if up != 0 && down != 0 && up != down {
        PAD_UP.store(up, Relaxed);
        PAD_DOWN.store(down, Relaxed);
    }
    PAD_CLUTCH.store(clutch, Relaxed);
}

fn pad_keys() -> (u32, u32) {
    match (PAD_UP.load(Relaxed), PAD_DOWN.load(Relaxed)) {
        (0, _) | (_, 0) => *KEYS,
        keys => keys,
    }
}

fn pad_clutch() -> u32 {
    match PAD_CLUTCH.load(Relaxed) {
        u32::MAX => *CLUTCH_KEY,
        k => k,
    }
}

static IN_VEHICLE: std::sync::OnceLock<fn() -> Option<bool>> = std::sync::OnceLock::new();

/// Optional, from the layer, once: whether the player sits in a vehicle by the game's own word (for example
/// the natives IS_PED_SITTING_IN_ANY_VEHICLE and not IS_PED_ON_FOOT, see SPEC.md); `None` when it cannot
/// tell. With it the mod never acts on foot (the player's car is otherwise found by its throttle alone, and
/// a parked car beside the player can look like it). Without it, as before.
pub fn set_in_vehicle(f: fn() -> Option<bool>) {
    let _ = IN_VEHICLE.set(f);
}

fn in_vehicle() -> Option<bool> {
    IN_VEHICLE.get().and_then(|f| f())
}

/// The clutch is held (manual, driving).
static CLUTCH: AtomicBool = AtomicBool::new(false);
/// The gearbox and its own drive state, while the clutch held replaced it (put back at the next update's entry, so the
/// gearbox's own logic never sees ours): the player's, and the tandem partner's.
static DRIVE_SAVED: [Mutex<Option<Drive>>; 2] = [const { Mutex::new(None) }; 2];
const YOURS: usize = 0;
const PARTNERS: usize = 1;

/// The game's own drive state of gearbox `gb`; with the clutch slipping also the game's share.
#[derive(Clone, Copy)]
struct Drive {
    gb: u64,
    state: i32,
    share: Option<f32>,
}

/// The share of the engine the wheels get with the wheel's clutch pedal in its bite (f32 bits; 1 = holds fully).
static WHEEL_SHARE: AtomicU32 = AtomicU32::new(0x3F80_0000);
/// The clutch pedal's share, 0..1 (1 with the pedal up, or with the gradual clutch off).
pub fn set_wheel_clutch_share(share: f32) {
    WHEEL_SHARE.store(share.clamp(0.0, 1.0).to_bits(), Relaxed);
}

/// The share to give the wheels instead of all: in manual, with the pedal in its bite.
fn slip() -> Option<f32> {
    let share = f32::from_bits(WHEEL_SHARE.load(Relaxed));
    (share < 0.995 && MANUAL.load(Relaxed) && driving()).then_some(share)
}

/// The share to write for the game's own drive state: nothing when the wheels get nothing anyway; a clutch the game slips
/// itself (its own shifts) slips under ours too.
fn slip_over(state: i32, held: bool, game_share: f32, share: f32) -> Option<f32> {
    match state {
        0 => Some(share),
        1 | 2 if !held => Some(share),
        DRIVE_SLIP if game_share.is_finite() => Some(share * game_share.clamp(0.0, 1.0)),
        _ => None,
    }
}

/// Whether the player drives a car with a gearbox right now.
fn driving() -> bool {
    // The layer's word first ([`set_in_vehicle`]): on foot beside a car whose throttle looks like the pad's,
    // nothing.
    in_vehicle() != Some(false)
        && PLAYER.load(Relaxed) != 0
        && ms().saturating_sub(PLAYER_SEEN.load(Relaxed)) < 300
}

/// Pad-side state of the two shift buttons.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Key {
    Up,
    /// Just pressed: held back while it may still become the switch.
    Deciding(Instant),
    /// Manual: held back; a tap shifts, a hold gives the game its button.
    Shift(Instant),
    /// The game has it.
    Passed,
    /// Part of the switch: held back until let go.
    Switch,
}

struct PadSide {
    keys: [Key; 2],
    /// A tap held back in automatic is given to the game until then.
    pulse: [Option<Instant>; 2],
}

static PAD: Mutex<PadSide> = Mutex::new(PadSide { keys: [Key::Up, Key::Up], pulse: [None, None] });

/// Both shift buttons pressed this close together: the switch.
const TOGETHER: Duration = Duration::from_millis(150);
/// How long a held-back tap is given to the game in automatic.
const PULSE: Duration = Duration::from_millis(60);

/// Called with every pad reading before the title sees it: takes the shift
/// taps and the switch out while the player drives, and returns the buttons
/// the title gets. `real` is the part of `buttons` from a real controller: only
/// those are shift buttons (the wheel's own buttons, merged in as a pad, pass
/// untouched: its B is the game's B, for the map and pause menu).
pub fn filter_pad(buttons: u32, real: u32, left_trigger: f32, right_trigger: f32, now: Instant) -> u32 {
    TRIGGERS[0].store(left_trigger.to_bits(), Relaxed);
    TRIGGERS[1].store(right_trigger.to_bits(), Relaxed);
    let mut side = PAD.lock().unwrap_or_else(PoisonError::into_inner);
    let real = real & buttons;
    let (real_out, shift, toggled) = step(&mut side, real, now, driving(), MANUAL.load(Relaxed), pad_keys());
    drop(side);
    // The wheel's buttons, plus what the filter left of the controller's.
    let mut out = (buttons & !real) | real_out;
    // In manual, in a car (by the layer's word when it has one, else the found car): the clutch button is
    // the clutch's alone, held or not, so the game never gets it there (LB, the drive-by weapon, came
    // through whenever the found car was lost for a moment, and in manual the press to put it away did not).
    let in_car = match in_vehicle() {
        Some(inside) => inside,
        None => driving(),
    };
    // A clutch press that started in the car stays ours until it is let go, even if the car is lost for a moment.
    let clutch_key = pad_clutch();
    let ours = clutch_key != 0 && MANUAL.load(Relaxed) && (in_car || (CLUTCH.load(Relaxed) && buttons & clutch_key != 0));
    let clutch = ours && buttons & clutch_key != 0;
    CLUTCH.store(clutch, Relaxed);
    if ours {
        out &= !clutch_key;
    }
    if toggled {
        let on = !MANUAL.load(Relaxed);
        MANUAL.store(on, Relaxed);
        HELD.store(-1, Relaxed);
        PENDING.store(0, Relaxed);
        log::line(format!("gearbox: switched {} (controller B+X)", if on { "to manual" } else { "to automatic" }));
    }
    // (not while the H-shifter picks the gear)
    if shift != 0 && !h_active() {
        PENDING.fetch_add(shift, Relaxed);
        static TOLD: AtomicBool = AtomicBool::new(false);
        if !TOLD.swap(true, Relaxed) {
            log::line(format!("gearbox: first shift from a controller ({})", if shift > 0 { "up" } else { "down" }));
        }
    }
    out
}

/// One pad reading through the filter: the buttons the title gets, the
/// shift asked for (+n, -n, 0), and whether the switch (both shift buttons
/// together) was pressed. On foot everything passes untouched.
fn step(side: &mut PadSide, buttons: u32, now: Instant, driving: bool, manual: bool, keys: (u32, u32)) -> (u32, i32, bool) {
    let masks = [keys.0, keys.1];
    let mut out = buttons;
    let mut shift = 0;
    let mut toggled = false;
    if !driving {
        for i in 0..2 {
            side.keys[i] = if buttons & masks[i] != 0 { Key::Passed } else { Key::Up };
            side.pulse[i] = None;
        }
        return (out, 0, false);
    }
    // Newly pressed: deciding.
    for i in 0..2 {
        if buttons & masks[i] != 0 && side.keys[i] == Key::Up {
            side.keys[i] = Key::Deciding(now);
        }
    }
    // Both deciding: the switch.
    if let (Key::Deciding(a), Key::Deciding(b)) = (side.keys[0], side.keys[1]) {
        if (a.max(b) - a.min(b)) <= TOGETHER {
            side.keys = [Key::Switch, Key::Switch];
            toggled = true;
        }
    }
    for (i, dir) in [(0, 1), (1, -1)] {
        let down = buttons & masks[i] != 0;
        side.keys[i] = match (down, side.keys[i]) {
            (true, Key::Deciding(t)) if now.duration_since(t) >= TOGETHER => {
                if manual { Key::Shift(t) } else { Key::Passed }
            }
            (true, Key::Shift(t)) if now.duration_since(t) >= TAP => Key::Passed,
            (true, k) => k,
            (false, Key::Deciding(_)) => {
                if manual {
                    shift += dir;
                } else {
                    side.pulse[i] = Some(now + PULSE);
                }
                Key::Up
            }
            (false, Key::Shift(t)) => {
                if now.duration_since(t) < TAP {
                    shift += dir;
                }
                Key::Up
            }
            (false, _) => Key::Up,
        };
        if down && side.keys[i] != Key::Passed {
            out &= !masks[i];
        }
        match side.pulse[i] {
            Some(until) if now < until => out |= masks[i],
            Some(_) => side.pulse[i] = None,
            None => {}
        }
    }
    (out, shift, toggled)
}

/// The player's gearbox: the one whose throttle follows the pad's RT. Each
/// update is evidence: a partly pressed trigger the throttle follows is
/// strong (+3), a full or released one it agrees with weak (+1: parked and
/// stopped cars agree with a released trigger, cars on the gas with a full
/// one), any disagreement costs [`NEEDED`]. The player is kept until its own
/// evidence fails, so a moment where every car looks alike (a red light)
/// changes nothing.
///
/// A released pedal alone never picks a car: every parked car next to you agrees with it too, and getting in
/// among them could pick a neighbour's gearbox (then locked to it until you got out). A car is picked only once its
/// throttle has followed a pressed pedal, unless it is the only car about.
struct Finder {
    /// Gearbox, score, last seen (ms), and whether its throttle has followed a pressed pedal.
    candidates: Vec<(u64, u32, u64, bool)>,
    player: u64,
}

const NEEDED: u32 = 20;

static FINDER: Mutex<Finder> = Mutex::new(Finder { candidates: Vec::new(), player: 0 });

impl Finder {
    /// `throttle` the update's, `rt` the pad's right trigger, `cut` whether
    /// the game may be holding the throttle shut itself (a shift under way,
    /// the limiter); whether `gearbox` is the player's.
    fn see(&mut self, gearbox: u64, throttle: f32, rt: f32, cut: bool, now: u64) -> bool {
        self.candidates.retain(|c| now.saturating_sub(c.2) < 2000);
        if !self.candidates.iter().any(|c| c.0 == self.player) {
            self.player = 0;
        }
        let gain = if rt > 0.05 && rt < 0.95 {
            if (throttle - rt).abs() < 0.1 { 3 } else { -1 }
        } else if rt <= 0.05 {
            if throttle < 0.05 { 1 } else if throttle > 0.3 { -1 } else { 0 }
        } else if throttle > 0.9 {
            1
        } else {
            -1
        };
        let at = match self.candidates.iter().position(|c| c.0 == gearbox) {
            Some(at) => at,
            None => {
                self.candidates.push((gearbox, 0, now, false));
                self.candidates.len() - 1
            }
        };
        // A shut throttle under a pressed trigger is the game's doing while it shifts or limits.
        let gain = if gain < 0 && cut && throttle < 0.05 { 0 } else { gain };
        // The player loses its place slowly (a stray update), a stranger at once.
        let cost = if self.player == gearbox { 4 } else { NEEDED };
        let c = &mut self.candidates[at];
        c.2 = now;
        c.1 = match gain {
            g if g > 0 => (c.1 + g as u32).min(NEEDED * 4),
            g if g < 0 => c.1.saturating_sub(cost),
            _ => c.1,
        };
        if gain > 0 && rt > 0.05 {
            c.3 = true;
        }
        let score = c.1;
        let proven = c.3 || self.candidates.len() == 1;
        if self.player == gearbox && score < NEEDED / 2 {
            self.player = 0;
        }
        if self.player == 0 && score >= NEEDED && proven {
            let best = self.candidates.iter().map(|c| c.1).max().unwrap_or(0);
            if score >= best {
                self.player = gearbox;
            }
        }
        self.player == gearbox
    }
}

/// A gearbox as read at the update's entry.
#[derive(Clone, Copy, Debug)]
struct Box_ {
    engaged: i32,
    wanted: i32,
    gears: i32,
    highest: i32,
    lowest: i32,
    reverse: i32,
    first: i32,
}

impl Box_ {
    /// # Safety
    /// `gb` is a live gearbox, inside or at the start of its update.
    unsafe fn read(gb: u64) -> Box_ {
        // SAFETY: the caller's promise.
        unsafe {
            Box_ {
                engaged: rd(gb, ENGAGED),
                wanted: rd(gb, WANTED),
                gears: rd(gb, GEARS),
                highest: rd(gb, HIGHEST),
                lowest: rd(gb, LOWEST),
                reverse: rd(gb, REVERSE),
                first: rd(gb, FIRST),
            }
        }
    }

    /// Whether this looks like a gearbox with a reverse-less forward range to pick in.
    fn sane(&self) -> bool {
        self.gears >= 2
            && self.gears <= 16
            && self.first >= 0
            && self.first < self.gears
            && self.engaged >= 0
            && self.engaged < self.gears
            && self.highest < self.gears
            && self.lowest >= 0
            && self.lowest <= self.highest
    }
    fn top(&self) -> i32 {
        self.gears - 1
    }
}

/// The gear to hold after the pending shifts: `revs(g)` is the share of
/// gear `g`'s top revs at the present speed (None when unknown).
fn decide(b: &Box_, held: i32, mut pending: i32, revs: impl Fn(i32) -> Option<f32>) -> (i32, i32) {
    let mut gear = if held >= b.first && held <= b.top() { held } else { b.engaged.max(b.first) };
    let mut refused = 0;
    // The lever was in R when a paddle was pulled: the first pull goes to first.
    if pending != 0 && b.reverse >= 0 && b.reverse < b.first && held == b.reverse {
        gear = b.first;
        pending -= pending.signum();
    }
    while pending > 0 {
        if gear < b.top() {
            gear += 1;
        }
        pending -= 1;
    }
    while pending < 0 {
        if gear > b.first {
            if revs(gear - 1).is_some_and(|r| r > OVER_REV) {
                refused += 1;
            } else {
                gear -= 1;
            }
        }
        pending += 1;
    }
    (gear, refused)
}

/// The limits to write: the held gear inside what the game itself allows;
/// in first, reverse stays reachable (stopping and backing up as stock).
fn limits(b: &Box_, gear: i32) -> (i32, i32) {
    let gear = gear.clamp(b.lowest.max(b.first), b.highest.max(b.first));
    let lowest = if gear == b.first && b.reverse >= 0 && b.reverse < b.first { b.lowest.min(b.reverse) } else { gear };
    (gear, lowest)
}

thread_local! {
    /// Updates under way on this thread: the return address, the gearbox,
    /// its original limits, and whether the H-clutch must stay open for this update.
    static UNDER_WAY: std::cell::RefCell<Vec<(u64, u64, i32, i32, bool)>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// # Safety
/// `at` is a live gearbox (the update's own argument).
unsafe fn rd<T: Copy>(at: u64, off: u64) -> T {
    // SAFETY: the caller's promise.
    unsafe { ((at + off) as *const T).read_unaligned() }
}

/// # Safety
/// As [`rd`], during the update.
unsafe fn wr<T: Copy>(at: u64, off: u64, v: T) {
    // SAFETY: the caller's promise.
    unsafe { ((at + off) as *mut T).write_unaligned(v) }
}

fn pointer_ok(at: u64) -> bool {
    at >= 0x1_0000 && at >> 47 == 0 && at & 7 == 0
}

/// A panic in the gearbox's hook: the hook stands aside for the rest of the run instead of taking the game
/// down (a panic leaving an `extern "C"` function aborts the process, with nothing in the log).
static HOOK_DEAD: AtomicBool = AtomicBool::new(false);

unsafe extern "C" fn update_entered(regs: *mut Regs) {
    if HOOK_DEAD.load(Relaxed) {
        return;
    }
    let _inside = super::watchdog::Inside::new(super::watchdog::IN_GEARBOX);
    // SAFETY: as for the body; a panic is caught before it can leave this function. The body pushes its return state
    // and redirects the return only in its last, non-panicking lines, so a caught panic leaves the return untouched.
    let caught = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| unsafe { update_entered_body(regs) }));
    if caught.is_err() {
        HOOK_DEAD.store(true, Relaxed);
        log::line("gearbox: its hook panicked (see the line above); the manual gearbox is off for the rest of this run");
    }
}

/// # Safety
/// Called only from [`update_entered`], with the thunk's saved registers.
unsafe fn update_entered_body(regs: *mut Regs) {
    // SAFETY: the thunk's saved registers, during this call.
    let regs = unsafe { &mut *regs };
    let gb = regs.rcx;
    if !pointer_ok(gb) {
        return;
    }
    note_update(gb, ms());
    // The drive state the clutch replaced after the last update: the game's own back first.
    let mut ours = None;
    for saved in &DRIVE_SAVED {
        if let Some(d) = saved.lock().ok().and_then(|mut s| s.take_if(|s| s.gb == gb)) {
            ours = Some(d);
            // SAFETY: the gearbox the title is about to update.
            unsafe { give_back(&d) };
        }
    }
    // The tandem partner's: its gas, gear and clutch, and nothing of what follows, which is about yours.
    if partners(gb) {
        let gas = f32::from_bits(PARTNER_GAS.load(Relaxed));
        // SAFETY: the update's float arguments in the thunk's save area; the thunk loads them again after this.
        unsafe {
            // (backing up, the game works out the engine's gas itself, from the input as in your own car)
            if gas >= 0.0 {
                PARTNER_SEEN[0].fetch_add(1, Relaxed);
                PARTNER_SEEN[1].fetch_add(((callhook::saved_xmm_f32(regs, 1) - gas).abs() * 1000.0) as u64, Relaxed);
                callhook::set_saved_xmm_f32(regs, 1, gas);
            }
            PARTNER_TOP.store(callhook::saved_xmm_f32(regs, 3).to_bits(), Relaxed);
            partner_gear(regs, gb);
        }
        return;
    }
    // SAFETY: the update's float arguments as the thunk saved them; the fifth
    // argument on the caller's stack, above the return address (`ret` is that slot).
    let (throttle, idle, redline, revs_now) = unsafe {
        (
            callhook::saved_xmm_f32(regs, 1),
            callhook::saved_xmm_f32(regs, 2),
            callhook::saved_xmm_f32(regs, 3),
            ((&raw const regs.ret as u64 + 0x28) as *const f32).read_unaligned(),
        )
    };
    // SAFETY: the gearbox the title is about to update.
    let b = unsafe { Box_::read(gb) };
    let now = ms();
    // The pad's right trigger, or the wheel's throttle pedal, whichever is pressed more: the player's car is the one
    // whose throttle follows it.
    let triggers = [
        f32::from_bits(TRIGGERS[0].load(Relaxed)),
        f32::from_bits(TRIGGERS[1].load(Relaxed)).max(f32::from_bits(WHEEL_THROTTLE.load(Relaxed))),
    ];
    let cut = b.engaged != b.wanted || (redline > 0.0 && revs_now >= 0.95 * redline);
    // While the clutch is held the throttle no longer has to follow the trigger (revving against the limiter, a wheel
    // writing its own throttle): the car already found stays the player's, or LB would reach the game (weapon wheel).
    // The lock: once the player's car has been found (and stayed the same for a moment), only that gearbox is the
    // player's until the game says the player left that vehicle, sat in another, or the gearbox's data changed.
    let veh = super::tick::vehicle_handle();
    let locked = LOCK_GB.load(Relaxed);
    if locked != 0 {
        let reason = if veh == [0, 0] {
            Some("you left the car")
        } else if veh != [LOCK_VEH[0].load(Relaxed), LOCK_VEH[1].load(Relaxed)] {
            Some("you are in another car")
        } else if gb == locked && fingerprint(gb, &b) != LOCK_PRINT.load(Relaxed) {
            Some("the gearbox's data changed")
        } else if gb == locked && lock_doubted(&b, throttle, triggers[1], cut) {
            Some("its throttle does not follow your pedal: another car's gearbox")
        } else {
            None
        };
        if let Some(r) = reason {
            LOCK_GB.store(0, Relaxed);
            LOCK_CANDIDATE.store(0, Relaxed);
            LOCK_DOUBT.store(0, Relaxed);
            log::line(format!("gearbox: unlocked ({r})"));
        }
    }
    let locked = LOCK_GB.load(Relaxed);
    let mapped = MAPPED.load(Relaxed);
    let player = if mapped != 0 {
        // the car map says which gearbox is the player's (the transmission part of the car the player sits
        // in, +0x10): nothing to guess
        gb == mapped
    } else if locked != 0 {
        gb == locked
    } else if clutch_in() && PLAYER.load(Relaxed) == gb {
        true
    } else {
        FINDER.lock().unwrap_or_else(PoisonError::into_inner).see(gb, throttle, triggers[1], cut, now)
    };
    if player && locked == 0 && veh != [0, 0] && b.sane() {
        // Lock once the same gearbox has been the player's for 1.5 s while the game says you drive.
        let since = LOCK_CANDIDATE_SINCE.load(Relaxed);
        if LOCK_CANDIDATE.swap(gb, Relaxed) != gb || since == 0 {
            LOCK_CANDIDATE_SINCE.store(now, Relaxed);
        } else if now.saturating_sub(since) >= 1500 {
            LOCK_GB.store(gb, Relaxed);
            LOCK_VEH[0].store(veh[0], Relaxed);
            LOCK_VEH[1].store(veh[1], Relaxed);
            LOCK_PRINT.store(fingerprint(gb, &b), Relaxed);
            log::line(format!("gearbox: locked to your car ({} gears, gearbox {gb:#x})", b.gears - b.first));
        }
    }
    if player {
        if PLAYER.swap(gb, Relaxed) != gb {
            HELD.store(-1, Relaxed);
            PENDING.store(0, Relaxed);
            log::line(format!(
                "gearbox: your car found ({} gears; the game's gear slots: {} in all, reverse at {}, first at {}, engaged {})",
                b.gears - b.first,
                b.gears,
                b.reverse,
                b.first,
                b.engaged
            ));
        }
        PLAYER_SEEN.store(now, Relaxed);
        // SAFETY: inside the game's update of this car.
        unsafe { super::turbo::in_update(gb) };
    }
    // Use one H command snapshot for both the telemetry publication and the actual transmission limits.
    // The device thread commits a gear and the clutch-release latch together; no transient neutral or
    // old physical ratio can leak into the logical gear during the shift.
    let h_manual = h_active();
    let h_word = H_COMMAND.load(Acquire);
    let h = crate::hshifter::command_gear(h_word);
    let h_target = if player && h_manual && b.sane() && h != H_NEUTRAL { h_limits(&b,h) } else { None };
    if player && b.sane() {
        let share = if redline > 0.0 { (revs_now / redline).clamp(0.0, 1.5) } else { 0.0 };
        SHOWN_REVS.store(share.to_bits(), Relaxed);
        SHOWN_IDLE.store(if redline > 0.0 { idle / redline } else { 0.0 }.to_bits(), Relaxed);
        SHOWN_GEARS.store(b.gears - b.first, Relaxed);
        SHOWN_RPM.store((revs_now * 9.549_297).max(0.0) as u32, Relaxed);
        let raw_gear = crate::hshifter::effective_gear(false,b.engaged,b.reverse,b.first);
        if veh != [SHOWN_VEH[0].load(Relaxed),SHOWN_VEH[1].load(Relaxed)] {
            DISPLAY_GEAR.store(i32::MIN, Relaxed);
            DISPLAY_PENDING.store(i32::MIN, Relaxed);
        }
        let shown_gear = if h_manual {
            // H-mode reports the verified, committed logical gear. Unlike automatic/paddles, the
            // engine's raw ratio is not the selected H gear and must not drive the display/SimHub.
            // The game's pre-existing native caps still govern the real physical ratio.
            let gear = crate::hshifter::reported_h_gear(h_word,h_target.is_some());
            DISPLAY_GEAR.store(gear, Relaxed);
            DISPLAY_PENDING.store(gear, Relaxed);
            gear
        } else { steady_gear(raw_gear, now) };
        // kept as is (-1 reverse, 0 neutral); `.max(0)` made reverse 0 and the overlay showed neutral as R
        SHOWN_GEAR.store(shown_gear, Relaxed);
        SHOWN_VEH[0].store(veh[0], Relaxed);
        SHOWN_VEH[1].store(veh[1], Relaxed);
        SHOWN_AT.store(now, Relaxed);
    }
    if !player || PLAYER.load(Relaxed) != gb || !MANUAL.load(Relaxed) || !b.sane() || in_vehicle() == Some(false) {
        return;
    }
    // SAFETY: the ratio table of a sane gearbox has `gears` entries.
    let ratios: Vec<f32> = unsafe {
        let table: u64 = rd(gb, RATIOS);
        if !pointer_ok(table & !7) {
            return;
        }
        (0..b.gears as u64).map(|g| ((table + 4 * g) as *const f32).read_unaligned()).collect()
    };
    // The engine's revs in gear `g` at this road speed, as a share of its top:
    // they scale with the ratio (the wheels turn as fast in either gear).
    let now_ratio = ratios.get(b.engaged as usize).copied().unwrap_or(0.0);
    let revs = |g: i32| {
        let r = ratios.get(g as usize).copied()?;
        let share = revs_now * r / now_ratio / redline;
        (share.is_finite() && r > 0.0).then_some(share)
    };
    // The wheels got nothing until now: the clutch was in, or neutral.
    let was_open = ours.is_some_and(|d| d.share.is_none());
    if h_manual && REV_MATCH.load(Relaxed) && H_MODE.load(Relaxed) == crate::hshifter::WITH_CLUTCH {
        let coupled = ours.is_none() && b.engaged == b.wanted && b.engaged >= b.first && !clutch_in() && slip().is_none();
        let speed = super::tick::forward_speed();
        let seen = crate::shift::Drive { ratio: coupled.then_some(now_ratio), speed, revs: revs_now, top: redline, grip: super::carmap::driven_grip() };
        if let Ok(mut f) = FINAL.lock() {
            f.see((gb, veh), now, seen);
            for (g, need) in NEED.iter().enumerate().skip(1) {
                let ratio = h_limits(&b, g as i32).and_then(|l| ratios.get(l.0 as usize).copied()).unwrap_or(0.0);
                need.store((f.need(ratio, speed) * 9.549_297).to_bits(), Relaxed);
            }
        }
        NEED_TOP.store((redline * 9.549_297).to_bits(), Relaxed);
        NEED_AT.store(now.max(1), Relaxed);
    }
    if h_manual {
        // The committed H gear holds both limits (reverse included). While a clutch cycle is held,
        // the previous committed gear stays selected. N or an unavailable gear keeps the old ratio
        // with no torque to the wheels. Only the release commits the final lever position.
        let limits = h_target;
        let beyond = h != H_NEUTRAL && limits.is_none();
        if H_BEYOND.swap(beyond, Relaxed) != beyond && beyond {
            log::line(format!("gearbox: this car has no {} (neutral)", if h == -1 { "reverse".to_string() } else { format!("gear {h}") }));
        }
        let (highest, lowest) = match limits {
            Some(l) => {
                HELD.store(l.0, Relaxed);
                l
            }
            None => {
                let held = HELD.load(Relaxed);
                let g = if held >= 0 && held <= b.top() { held } else { b.engaged };
                (g, g)
            }
        };
        // A release can arrive while the game's gearbox update is running. Keep this particular
        // update's clutch open if its input snapshot was open; the next update sees the new gear.
        let keep_open = crate::hshifter::command_clutch(h_word) || limits.is_none() || clutch_pressed();
        UNDER_WAY.with(|u| u.borrow_mut().push((regs.ret, gb, b.highest, b.lowest, keep_open)));
        // SAFETY: the player's gearbox during its update; restored on return.
        unsafe {
            quicken(gb, &b, highest, now, keep_open);
            wr(gb, HIGHEST, highest);
            wr(gb, LOWEST, lowest);
        }
        regs.ret = AFTER.load(Relaxed) as u64;
        return;
    }
    // Only when the numbers look like an engine turning in a forward gear.
    let trusted = now_ratio > 0.0 && redline > idle && idle > 0.0 && revs_now >= 0.0 && revs_now <= 1.5 * redline;
    // Stopped with the brake held on: the driver wants to back up. Manual 6 only let reverse in from first, so in a
    // higher gear the brake just held the car; drop to first so the game may take reverse as in automatic. Only once
    // the car has stood still with the brake held for a moment: slowing down, rolling to a stop or a brake tap keep
    // the gear you chose (2nd no longer fell to 1st at walking pace).
    let braking = f32::from_bits(TRIGGERS[0].load(Relaxed)) > 0.3 || f32::from_bits(WHEEL_BRAKE.load(Relaxed)) > 0.3;
    let stopped = super::tick::forward_speed().abs() < 0.5;
    let since = BRAKE_STOPPED_SINCE.load(Relaxed);
    if !(braking && stopped) {
        BRAKE_STOPPED_SINCE.store(0, Relaxed);
    } else if since == 0 {
        BRAKE_STOPPED_SINCE.store(now, Relaxed);
    } else if AUTO_REVERSE.load(Relaxed)
        && now.saturating_sub(since) >= HOLD_TO_REVERSE_MS
        && b.reverse >= 0
        && b.reverse < b.first
        && HELD.load(Relaxed) > b.first
    {
        HELD.store(b.first, Relaxed);
        PENDING.store(0, Relaxed);
        log::line("gearbox: stopped with the brake held: first, so reverse is next");
    }
    let pending = PENDING.swap(0, Relaxed);
    // with wheelspin the revs run ahead of the road: a downshift is judged at the revs the road speed gives
    let grip = super::carmap::driven_grip();
    let before = HELD.load(Relaxed);
    let (gear, refused) = decide(&b, before, pending, |g| if trusted { revs(g).map(|r| r * grip) } else { None });
    if refused > 0 {
        REFUSED_AT.store(now.max(1), Relaxed);
        log::line(format!("gearbox: downshift to {} refused (over-rev)", gear));
    }
    if pending != 0 {
        let from = crate::hshifter::effective_gear(false, if before >= 0 { before } else { b.engaged }, b.reverse, b.first);
        log::line(format!(
            "gearbox: shift {} pulled: {from} to {} of {}",
            if pending > 0 { "up" } else { "down" },
            gear - b.first + 1,
            b.top() - b.first + 1
        ));
    }
    HELD.store(gear, Relaxed);
    let (highest, lowest) = limits(&b, gear);
    // The game's own limits overruling the held gear (say it allows only first at a crawl): logged once per change.
    let capped = if highest != gear { highest } else { -1 };
    if LAST_CAP.swap(capped, Relaxed) != capped && capped >= 0 {
        log::line(format!(
            "gearbox: the game only allows gears {}-{} right now, so gear {} is held as {}",
            b.lowest.max(b.first) - b.first + 1,
            b.highest - b.first + 1,
            gear - b.first + 1,
            capped - b.first + 1
        ));
    }
    // A blip on a downshift you pulled, unless your own clutch is in: then the gas is yours too.
    let pressed = clutch_in();
    let mut blipping = crate::shift::Wants::default();
    if let Ok(mut blip) = BLIP.lock() {
        let was = if before >= 0 { before } else { b.engaged };
        if pressed || pending > 0 || !AUTO_BLIP.load(Relaxed) {
            blip.stop();
        } else if pending < 0 && gear < was && was >= b.first && trusted && highest == gear && (!was_open || blip.going()) {
            let to = ratios.get(gear as usize).copied().unwrap_or(0.0);
            blip.pull(gb, now, crate::shift::Pull { revs: revs_now, idle, top: redline, from: now_ratio, to });
        }
        // the engine's own throttle; where that is not known, the gas that came to this update
        let read = super::turbo::engine_gas();
        let engine = crate::shift::Engine { revs: revs_now, top: redline, gas: read.unwrap_or(throttle.abs()), pedal: pedals().0, gear_in: b.engaged == highest };
        let (wants, done) = blip.step(gb, now, engine);
        blipping = wants;
        if let Some(d) = done {
            let rpm = |v: f32| v * 9.549_297;
            log::line(format!(
                "gearbox: blip on the downshift: {:.0} to {:.0} rpm in {} ms, the gear needs {:.0}; the engine's gas {}{:.0}% at most, {}; your pedal {:.0}%",
                rpm(d.from),
                rpm(d.to),
                d.ms,
                rpm(d.need),
                if read.is_some() { "" } else { "(not read, the gearbox's) " },
                100.0 * d.most_gas,
                d.answered.map_or("never half".into(), |t| format!("half after {t} ms")),
                100.0 * d.pedal
            ));
        }
    }
    BLIP_GAS_AT.store(if blipping.gas { now.max(1) } else { 0 }, Relaxed);
    UNDER_WAY.with(|u| u.borrow_mut().push((regs.ret, gb, b.highest, b.lowest, blipping.open)));
    // SAFETY: the player's gearbox during its update; restored on return.
    unsafe {
        quicken(gb, &b, highest, now, pressed);
        wr(gb, HIGHEST, highest);
        wr(gb, LOWEST, lowest);
    }
    regs.ret = AFTER.load(Relaxed) as u64;
}

/// Quick shifts: before the update of your gearbox, cuts the game's wait out of a shift to `held`, and tells how long the
/// shift took (off, too: that is what it is compared with).
///
/// # Safety
/// `gb` is the gearbox the title is about to update.
unsafe fn quicken(gb: u64, b: &Box_, held: i32, now: u64, pressed: bool) {
    let on = QUICK_SHIFTS.load(Relaxed);
    // SAFETY: the caller's promise.
    let f = unsafe {
        crate::shift::Fields { engaged: b.engaged, wanted: b.wanted, timer: rd(gb, SHIFT_TIMER), clutch: rd(gb, DRIVE_SHARE), clutch_to: rd(gb, CLUTCH_TO) }
    };
    let Ok(mut q) = QUICK.lock() else { return };
    let (write, done) = q.step(on, gb, now, f, held, pressed);
    drop(q);
    // SAFETY: as above.
    unsafe {
        if let Some(t) = write.timer {
            wr(gb, SHIFT_TIMER, t);
        }
        if let Some(c) = write.clutch {
            wr(gb, DRIVE_SHARE, c);
        }
    }
    if let Some(d) = done {
        let how = match (on, d.strange, d.skipped) {
            (false, ..) => "the game's own timing".to_string(),
            (true, true, _) => "quick shifts left it alone: the game's shift timer does not look as expected".into(),
            (true, false, 0) => "quick shifts found no wait to skip".into(),
            (true, false, n) => format!("quick shifts, the wait skipped {n} times"),
        };
        let clutch = d.opened.map_or("open only as it went in".into(), |t| format!("open after {t} ms"));
        log::line(format!("gearbox: the gear was in after {} ms ({how}; the game's clutch {clutch}, its timer after it {:.2})", d.ms, d.timer));
    }
}

/// # Safety
/// `d.gb` is a live gearbox, outside its update.
unsafe fn give_back(d: &Drive) {
    // SAFETY: the caller's promise.
    unsafe {
        if let Some(game) = d.share {
            wr(d.gb, DRIVE_SHARE, game);
        }
        wr(d.gb, DRIVE_STATE, d.state);
    }
}

/// After an update: what the drivetrain gets for the rest of this step. `open`: nothing (the clutch held, neutral); else
/// `slip`, a share of it. The game's own state is kept in [`DRIVE_SAVED`] for [`give_back`] at the next update.
///
/// # Safety
/// `gb` is a live gearbox, just updated.
unsafe fn hold_back(whose: usize, gb: u64, open: bool, slip: Option<f32>) {
    if !open && slip.is_none() {
        return;
    }
    let Ok(mut saved) = DRIVE_SAVED[whose].lock() else { return };
    // Still ours from another update of it (none began in between): the game's own is already kept.
    if saved.is_some_and(|d| d.gb == gb) {
        return;
    }
    // SAFETY: the caller's promise.
    unsafe {
        let state: i32 = rd(gb, DRIVE_STATE);
        if open {
            if (0..=4).contains(&state) {
                *saved = Some(Drive { gb, state, share: None });
                wr(gb, DRIVE_STATE, DRIVE_NONE);
            }
            return;
        }
        let game: f32 = rd(gb, DRIVE_SHARE);
        if let Some(ours) = slip_over(state, rd::<u8>(gb, DRIVE_HELD) != 0, game, slip.unwrap_or(1.0)) {
            *saved = Some(Drive { gb, state, share: Some(game) });
            wr(gb, DRIVE_SHARE, ours);
            wr(gb, DRIVE_STATE, DRIVE_SLIP);
        }
    }
}

unsafe extern "C" fn update_returned(_rax: u64, slot: *mut u64) {
    let Some((ret, gb, highest, lowest, keep_open)) = UNDER_WAY.with(|u| u.borrow_mut().pop()) else {
        // Every taken return was pushed: cannot happen.
        std::process::abort();
    };
    // SAFETY: the stub's slot; the gearbox the update just finished with.
    unsafe {
        *slot = ret;
        wr(gb, HIGHEST, highest);
        wr(gb, LOWEST, lowest);
        // The clutch held: no torque to the wheels for the rest of this step (the drivetrain after the
        // update reads the drive state); the game's own state goes back at the next update's entry.
        if PLAYER.load(Relaxed) == gb {
            hold_back(YOURS, gb, keep_open || clutch_in(), slip());
        } else if partners(gb) {
            let pressed = f32::from_bits(PARTNER_CLUTCH.load(Relaxed));
            hold_back(PARTNERS, gb, pressed > 0.95, (pressed > 0.02).then_some(1.0 - pressed));
        }
    }
}

/// The gearbox the player's car is locked to (0 = none), the vehicle it belongs to, its fingerprint, and the
/// candidate waiting to be locked with when it was first seen (ms).
static LOCK_GB: AtomicU64 = AtomicU64::new(0);
/// The player's gearbox from the car map (0 = not known: the finder decides), for how long the game has updated only others
/// (ms), and when it last updated any.
static MAPPED: AtomicU64 = AtomicU64::new(0);
static MAPPED_QUIET: AtomicU64 = AtomicU64::new(0);
static ANY_SEEN: AtomicU64 = AtomicU64::new(0);

/// The game updates gearbox `gb`. Only time in which it updates others counts against the car map's: in a pause it updates none.
fn note_update(gb: u64, now: u64) {
    let gap = now.saturating_sub(ANY_SEEN.swap(now, Relaxed));
    MAPPED_QUIET.store(quiet_after(MAPPED_QUIET.load(Relaxed), gap, gb == MAPPED.load(Relaxed)), Relaxed);
}

fn quiet_after(quiet: u64, gap: u64, is_mapped: bool) -> u64 {
    if is_mapped { 0 } else { quiet + gap.min(100) }
}

/// From the car map: the player's car's gearbox (0 when not driving or not known).
pub fn set_mapped(gb: u64) {
    if MAPPED.swap(gb, Relaxed) != gb {
        MAPPED_QUIET.store(0, Relaxed);
    }
}

/// How long the game has updated other gearboxes and not the car map's (ms), to tell whether it is the one that runs.
pub fn mapped_quiet_ms() -> u64 {
    MAPPED_QUIET.load(Relaxed)
}
static LOCK_VEH: [AtomicU64; 2] = [AtomicU64::new(0), AtomicU64::new(0)];
static LOCK_PRINT: AtomicU64 = AtomicU64::new(0);
static LOCK_CANDIDATE: AtomicU64 = AtomicU64::new(0);
static LOCK_CANDIDATE_SINCE: AtomicU64 = AtomicU64::new(0);

/// Updates in a row where the locked gearbox's throttle stayed shut under a pressed pedal.
static LOCK_DOUBT: AtomicU32 = AtomicU32::new(0);
/// About a second of updates.
const DOUBT_LIMIT: u32 = 30;

/// The sanity check on the locked car: with the pedal clearly pressed, the player's own throttle opens. If the
/// locked gearbox's stays shut for about a second (the game not shifting or limiting, the clutch up, a forward gear),
/// it is some other car's: the lock goes and the player's car is found again. Only that direction counts: backing up
/// on the brake, the game's throttle opens with the pedal released.
fn lock_doubted(b: &Box_, throttle: f32, pedal: f32, cut: bool) -> bool {
    let n = doubt_step(LOCK_DOUBT.load(Relaxed), b.engaged >= b.first && !clutch_in(), throttle, pedal, cut);
    LOCK_DOUBT.store(n, Relaxed);
    n >= DOUBT_LIMIT
}

fn doubt_step(n: u32, applies: bool, throttle: f32, pedal: f32, cut: bool) -> u32 {
    if !applies || cut {
        return n;
    }
    if (0.2..0.95).contains(&pedal) && throttle < 0.03 {
        n + 1
    } else if pedal > 0.05 && throttle > 0.05 {
        0
    } else {
        n
    }
}

/// What stays the same for one car's gearbox: its handling pointer, gear count, first and reverse, and the ratios.
fn fingerprint(gb: u64, b: &Box_) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    let mut mix = |v: u64| {
        h ^= v;
        h = h.wrapping_mul(0x0100_0000_01b3);
    };
    // SAFETY: the gearbox the title is updating (its fields read the same way as the rest of this hook).
    unsafe {
        mix(rd::<u64>(gb, 0x08));
        for i in 0..(b.gears.clamp(0, 16) as u64) {
            mix(u64::from(rd::<u32>(gb, 0x28 + 4 * i)));
        }
    }
    mix(b.gears as u64);
    mix(b.first as u64);
    mix(b.reverse as u64);
    h
}

/// The wheel's clutch pedal is down (set by the device thread; acts in manual only).
static WHEEL_CLUTCH: AtomicBool = AtomicBool::new(false);
/// Standing still with the brake held drops to first so the game may take reverse (off: reverse only by shifting).
static AUTO_REVERSE: AtomicBool = AtomicBool::new(true);
/// When the car came to a standstill with the brake held (ms), 0 otherwise.
static BRAKE_STOPPED_SINCE: AtomicU64 = AtomicU64::new(0);
const HOLD_TO_REVERSE_MS: u64 = 700;
/// The gear the game's own limits last forced in place of the held one (-1 none), for the log.
static LAST_CAP: AtomicI32 = AtomicI32::new(-1);

pub fn set_auto_reverse(on: bool) {
    AUTO_REVERSE.store(on, Relaxed);
}

/// The wheel's brake pedal, 0..1 (f32 bits), for reversing from a stop in manual.
static WHEEL_BRAKE: AtomicU32 = AtomicU32::new(0);
/// The tandem partner's gearbox while the mod drives that car (0: none), its gas (f32 bits) and until when (ms). The
/// engine gets the gas the mod wants whatever the game's driver in it does.
static PARTNER: AtomicU64 = AtomicU64::new(0);
static PARTNER_GAS: AtomicU32 = AtomicU32::new(0);
static PARTNER_UNTIL: AtomicU64 = AtomicU64::new(0);
/// Its gear (1 = first, 0 = the game's automatic picks) and clutch pedal (f32 bits, 1 = pressed) as the mod wants them.
static PARTNER_GEAR: AtomicI32 = AtomicI32::new(0);
static PARTNER_CLUTCH: AtomicU32 = AtomicU32::new(0);
/// Its engaged gear as last seen (1 = first; -1 reverse, 0 not seen), and its engine, rpm.
static PARTNER_NOW: AtomicI32 = AtomicI32::new(0);
static PARTNER_RPM: AtomicU32 = AtomicU32::new(0);
/// Its engine's top speed, rad/s (f32 bits), as the game gives it to its gearbox.
static PARTNER_TOP: AtomicU32 = AtomicU32::new(0);
/// For the log: updates with a wanted gear, those that found it engaged, and all changes of gear.
static PARTNER_GEARS: [AtomicU64; 3] = [const { AtomicU64::new(0) }; 3];
/// For the log: updates, and how far the gas that came was from the wanted, in thousandths.
static PARTNER_SEEN: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];

fn partners(gb: u64) -> bool {
    gb == PARTNER.load(Relaxed) && ms() <= PARTNER_UNTIL.load(Relaxed)
}

/// The limits that hold the partner's car in `gear` (1 = first), within what the game allows now; `None`: as they are.
fn partner_limit(b: &Box_, gear: i32) -> Option<i32> {
    (gear > 0 && b.sane() && b.highest >= b.first).then(|| (b.first + gear - 1).clamp(b.lowest.max(b.first), b.highest))
}

/// At the start of an update of the partner's gearbox: notes gear and revs, and holds the wanted gear for this update the way
/// manual does in your own car.
///
/// # Safety
/// `regs` as the thunk saved them, `gb` the gearbox the title is about to update.
unsafe fn partner_gear(regs: &mut Regs, gb: u64) {
    // SAFETY: the caller's promise; the fifth argument is on the caller's stack, above the return address.
    let (b, revs) = unsafe { (Box_::read(gb), ((&raw const regs.ret as u64 + 0x28) as *const f32).read_unaligned()) };
    if !b.sane() {
        return;
    }
    let engaged = if b.engaged >= b.first { b.engaged - b.first + 1 } else { -1 };
    if ![0, engaged].contains(&PARTNER_NOW.swap(engaged, Relaxed)) {
        PARTNER_GEARS[2].fetch_add(1, Relaxed);
    }
    PARTNER_RPM.store((revs * 9.549_297).clamp(0.0, 30_000.0) as u32, Relaxed);
    let held = partner_limit(&b, PARTNER_GEAR.load(Relaxed));
    if let Some(g) = held {
        PARTNER_GEARS[0].fetch_add(1, Relaxed);
        PARTNER_GEARS[1].fetch_add(u64::from(b.engaged == g), Relaxed);
    }
    if held.is_none() && f32::from_bits(PARTNER_CLUTCH.load(Relaxed)) <= 0.02 {
        return;
    }
    UNDER_WAY.with(|u| u.borrow_mut().push((regs.ret, gb, b.highest, b.lowest, false)));
    if let Some(g) = held {
        // SAFETY: the partner's gearbox during its update; restored on return.
        unsafe {
            wr(gb, HIGHEST, g);
            wr(gb, LOWEST, g);
        }
    }
    regs.ret = AFTER.load(Relaxed) as u64;
}

/// The partner's gear (1 = first, -1 reverse, 0 not seen) and its engine's rpm.
pub fn partner_now() -> (i32, u32) {
    (PARTNER_NOW.load(Relaxed), PARTNER_RPM.load(Relaxed))
}

/// Its engine's revs as a share of the top ones, once both are known.
pub fn partner_revs() -> Option<f32> {
    let (rpm, top) = (PARTNER_RPM.load(Relaxed), f32::from_bits(PARTNER_TOP.load(Relaxed)) * 9.549_297);
    (rpm > 0 && (2000.0..30_000.0).contains(&top)).then(|| (rpm as f32 / top).min(1.2))
}

/// What it is told to hold: gear and clutch.
#[cfg(test)]
pub fn partner_wants() -> (i32, f32) {
    (PARTNER_GEAR.load(Relaxed), f32::from_bits(PARTNER_CLUTCH.load(Relaxed)))
}

/// How far your clutch is pressed, 0..1, the bite counted as the share it holds back.
pub fn clutch_pressed_share() -> f32 {
    if clutch_in() { 1.0 } else { 1.0 - slip().unwrap_or(1.0) }
}

/// The partner's gears since the last call, for the log.
pub fn partner_gears() -> String {
    let [held, there, shifts] = [0, 1, 2].map(|i: usize| PARTNER_GEARS[i].swap(0, Relaxed));
    let (now, rpm) = partner_now();
    if held == 0 {
        return format!("not told a gear, the game's automatic picked; {shifts} shifts, in {now} now at {rpm} rpm");
    }
    format!("in the gear it was told in {:.0}% of {held} updates, {shifts} shifts, in {now} now at {rpm} rpm", 100.0 * there as f64 / held as f64)
}

/// `gas` under 0 backs up: the game's own gearbox finds reverse, `gear` must be 0.
pub fn set_partner(gearbox: u64, gas: f32, gear: i8, clutch: f32) {
    if PARTNER.load(Relaxed) != gearbox {
        // another car: nothing kept from the last one goes into it
        PARTNER_NOW.store(0, Relaxed);
        PARTNER_RPM.store(0, Relaxed);
        if let Ok(mut s) = DRIVE_SAVED[PARTNERS].lock() {
            *s = None;
        }
    }
    PARTNER_GEAR.store(i32::from(gear), Relaxed);
    PARTNER_CLUTCH.store(clutch.clamp(0.0, 1.0).to_bits(), Relaxed);
    PARTNER_GAS.store(gas.clamp(-1.0, 1.0).to_bits(), Relaxed);
    PARTNER_UNTIL.store(ms() + 250, Relaxed);
    PARTNER.store(gearbox, Relaxed);
}
pub fn let_partner_go() {
    PARTNER.store(0, Relaxed);
}
pub fn partner_report() -> String {
    let [n, off] = [PARTNER_SEEN[0].swap(0, Relaxed), PARTNER_SEEN[1].swap(0, Relaxed)];
    if n == 0 { "its gearbox was not seen".into() } else { format!("the gas that came to its engine was {:.2} from the wanted on average over {n} updates (put right there)", off as f64 / 1000.0 / n as f64) }
}

/// The wheel's throttle pedal, 0..1 (f32 bits), for finding the player's car.
static WHEEL_THROTTLE: AtomicU32 = AtomicU32::new(0);
/// Whether the hook is in.
static INSTALLED: AtomicBool = AtomicBool::new(false);

/// The clutch is in: the controller's clutch button, or the wheel's pedal in manual; and the H-shifter in neutral
/// (or in a gear the car does not have): no drive to the wheels, the engine free to rev.
fn clutch_in() -> bool {
    let h_word=H_COMMAND.load(Acquire);
    CLUTCH.load(Relaxed)
        || (WHEEL_CLUTCH.load(Relaxed) && MANUAL.load(Relaxed) && driving())
        || (h_active() && driving() && (crate::hshifter::command_clutch(h_word) ||
            crate::hshifter::command_gear(h_word)==H_NEUTRAL || H_BEYOND.load(Relaxed)))
}

/// The clutch pedal or button, as pressed (for the H-shifter's clutch rule).
pub fn clutch_pressed() -> bool {
    CLUTCH.load(Relaxed) || WHEEL_CLUTCH.load(Relaxed)
}

/// The H-shifter: 0 off, 1 no clutch needed, 2 clutch needed (set only with gears set up).
static H_MODE: AtomicU32 = AtomicU32::new(0);
/// Single atomic input command: signed committed H gear (-1 R, 0 N, 1..7), and clutch cycle latch.
static H_COMMAND: AtomicU32 = AtomicU32::new(0);
const H_NEUTRAL: i32 = 0;
/// The shifter is in a gear this car does not have (7th in a 6-speed, R without one): neutral.
static H_BEYOND: AtomicBool = AtomicBool::new(false);

/// Quick shifts and rev-matched shifts, as set in the menu.
static QUICK_SHIFTS: AtomicBool = AtomicBool::new(false);
static REV_MATCH: AtomicBool = AtomicBool::new(false);
static AUTO_BLIP: AtomicBool = AtomicBool::new(false);
static BLIP: LazyLock<Mutex<crate::shift::Blip>> = LazyLock::new(Mutex::default);
static QUICK: LazyLock<Mutex<crate::shift::Quick>> = LazyLock::new(Mutex::default);
static FINAL: LazyLock<Mutex<crate::shift::Final>> = LazyLock::new(Mutex::default);
/// The rpm each forward gear needs at this road speed (f32 bits, by gear 1..=7, 0 not known), the top rpm, and when (ms).
static NEED: [AtomicU32; 8] = [const { AtomicU32::new(0) }; 8];
static NEED_TOP: AtomicU32 = AtomicU32::new(0);
static NEED_AT: AtomicU64 = AtomicU64::new(0);

pub fn set_quick_shifts(on: bool) {
    if QUICK_SHIFTS.swap(on, Relaxed) != on {
        log::line(format!("gearbox: quick shifts {}", if on { "on" } else { "off" }));
    }
}

pub fn set_rev_match(on: bool) {
    if REV_MATCH.swap(on, Relaxed) != on {
        log::line(format!("gearbox: rev-matched shifts {}", if on { "on" } else { "off" }));
    }
}

/// When the blip last wanted gas (ms), 0 while it wants none.
static BLIP_GAS_AT: AtomicU64 = AtomicU64::new(0);

/// Whether the engine is to get the blip's gas now. It goes in where the pedal's does ([`super::tick`]): gas put in at the
/// gearbox's own update did not reach the engine (0.70.0). Falls away by itself when the gearbox is no longer updated.
pub fn blip_gas() -> bool {
    let at = BLIP_GAS_AT.load(Relaxed);
    at != 0 && ms().saturating_sub(at) <= 60 && MANUAL.load(Relaxed) && driving()
}

pub fn set_auto_blip(on: bool) {
    if AUTO_BLIP.swap(on, Relaxed) != on {
        log::line(format!("gearbox: blip on downshifts {}", if on { "on" } else { "off" }));
    }
}

/// The engine's rpm now, what a gear needs, and the top.
#[derive(Clone, Copy, Debug)]
pub struct RevsFor {
    pub now: f32,
    pub need: f32,
    pub top: f32,
}

/// For an H-shifter gear (1..) without the clutch; `None` with rev-matched shifts off or nothing fresh known.
pub fn revs_for(gear: i8) -> Option<RevsFor> {
    let at = NEED_AT.load(Relaxed);
    if !REV_MATCH.load(Relaxed) || at == 0 || ms().saturating_sub(at) > 200 {
        return None;
    }
    let need = f32::from_bits(NEED.get(usize::try_from(gear).ok()?)?.load(Relaxed));
    (need > 0.0).then(|| RevsFor { now: SHOWN_RPM.load(Relaxed) as f32, need, top: f32::from_bits(NEED_TOP.load(Relaxed)) })
}

pub fn set_h_mode(mode: u32) {
    if H_MODE.swap(mode, Relaxed) != mode {
        HELD.store(-1, Relaxed);
        PENDING.store(0, Relaxed);
    }
}

pub fn h_mode() -> u32 {
    H_MODE.load(Relaxed)
}

/// Input thread publishes the new logical gear together with the clutch-cycle latch.
pub fn set_h_command(word: u32) {
    H_COMMAND.store(word, Release);
}

/// With the H-shifter picking the gear: whether it is in R (forward gears and neutral: false); `None` otherwise.
pub fn h_reverse() -> Option<bool> {
    (h_active() && driving()).then(|| crate::hshifter::command_gear(H_COMMAND.load(Acquire)) == -1)
}

/// In an H mode, the paddles were used last: they pick the gear until the lever moves ([`crate::hshifter::Lead`]).
static PADDLES_LEAD: AtomicBool = AtomicBool::new(false);

pub fn set_paddles_lead(on: bool) {
    if PADDLES_LEAD.swap(on, Relaxed) != on {
        PENDING.store(0, Relaxed);
    }
}

/// Manual with the H-shifter picking the gear.
fn h_active() -> bool {
    h_leads(MANUAL.load(Relaxed), H_MODE.load(Relaxed), PADDLES_LEAD.load(Relaxed))
}

fn h_leads(manual: bool, h_mode: u32, paddles_lead: bool) -> bool {
    manual && h_mode > 0 && !paddles_lead
}

/// The limits that hold the shifter's gear (highest, lowest), or None for neutral (the car has no such gear). `h` is
/// 1.. forward or -1 reverse. Forward gears stay inside what the game allows (it may allow only first at a crawl).
fn h_limits(b: &Box_, h: i32) -> Option<(i32, i32)> {
    if h == -1 {
        return (b.reverse >= 0 && b.reverse < b.first).then_some((b.reverse, b.reverse));
    }
    let g = b.first + h - 1;
    if h < 1 || g > b.top() {
        return None;
    }
    let g = g.clamp(b.lowest.max(b.first), b.highest.max(b.first));
    Some((g, g))
}

/// The gear the display shows: a change only once it has held for 150 ms (at a standstill the game flips between
/// first and reverse while it decides, and the gauge flickered with it).
fn steady_gear(raw: i32, now: u64) -> i32 {
    let shown = DISPLAY_GEAR.load(Relaxed);
    if shown == i32::MIN {
        DISPLAY_GEAR.store(raw, Relaxed);
        DISPLAY_PENDING.store(raw, Relaxed);
        DISPLAY_SINCE.store(now, Relaxed);
        return raw;
    }
    if raw == shown {
        DISPLAY_PENDING.store(raw, Relaxed);
        return shown;
    }
    if DISPLAY_PENDING.swap(raw, Relaxed) != raw {
        DISPLAY_SINCE.store(now, Relaxed);
    } else if now.saturating_sub(DISPLAY_SINCE.load(Relaxed)) >= 150 || shown == i32::MIN {
        DISPLAY_GEAR.store(raw, Relaxed);
        return raw;
    }
    shown
}

static DISPLAY_GEAR: AtomicI32 = AtomicI32::new(i32::MIN);
static DISPLAY_PENDING: AtomicI32 = AtomicI32::new(i32::MIN);
static DISPLAY_SINCE: AtomicU64 = AtomicU64::new(0);

/// A shift from the wheel's paddles: +1 up, -1 down. Only in manual while driving, and not while the H-shifter
/// picks the gear (in an H mode the caller gives the paddles the lead first: [`set_paddles_lead`]).
pub fn shift(dir: i32) {
    if MANUAL.load(Relaxed) && driving() && !h_active() {
        PENDING.fetch_add(dir.signum(), Relaxed);
    }
}

/// Whether a paddle pull would shift now: manual, driving, the car's gearbox found.
pub fn can_shift() -> bool {
    MANUAL.load(Relaxed) && driving()
}

pub fn set_wheel_clutch(down: bool) {
    if WHEEL_CLUTCH.swap(down, Relaxed) != down && MANUAL.load(Relaxed) {
        log::line(format!("gearbox: wheel clutch {}", if down { "in" } else { "out" }));
    }
}

/// The gas and the brake, 0..1: the wheel's pedals or the pad's triggers, whichever is pressed more.
pub fn pedals() -> (f32, f32) {
    let f = |a: &AtomicU32| f32::from_bits(a.load(Relaxed));
    (f(&TRIGGERS[1]).max(f(&WHEEL_THROTTLE)), f(&TRIGGERS[0]).max(f(&WHEEL_BRAKE)))
}

pub fn set_wheel_throttle(v: f32) {
    WHEEL_THROTTLE.store(v.clamp(0.0, 1.0).to_bits(), Relaxed);
}

pub fn set_wheel_brake(v: f32) {
    WHEEL_BRAKE.store(v.clamp(0.0, 1.0).to_bits(), Relaxed);
}

pub fn is_manual() -> bool {
    MANUAL.load(Relaxed)
}

pub fn is_installed() -> bool {
    INSTALLED.load(Relaxed)
}

/// Manual on or off (the wheel's switch, a hotkey).
pub fn set_manual(on: bool) {
    if MANUAL.swap(on, Relaxed) != on {
        HELD.store(-1, Relaxed);
        PENDING.store(0, Relaxed);
        log::line(format!("gearbox: switched {}", if on { "to manual" } else { "to automatic" }));
    }
}

/// What the overlay shows: the gear (-1 reverse, 0 neutral, 1..), engine rpm, the rev share of the limiter, manual,
/// and whether the player's car is known (else the numbers are stale).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Shown {
    pub gear: i32,
    pub rpm: u32,
    pub revs: f32,
    pub manual: bool,
    pub driving: bool,
    pub refused: bool,
    pub clutch: bool,
}

/// Effective logical gear for Motion/SimHub integration. This is intentionally a read-only DLL export:
/// -1 = reverse, 0 = neutral, 1..16 = forward, i32::MIN = no verified/fresh player gear.
/// Consumers must not convert 0 to reverse or replace it with a previous raw gear.
pub fn effective_gear() -> i32 {
    let veh = super::tick::vehicle_handle();
    let at = SHOWN_AT.load(Relaxed);
    if veh == [0,0] || veh != [SHOWN_VEH[0].load(Relaxed),SHOWN_VEH[1].load(Relaxed)]
        || at == 0 || ms().saturating_sub(at) >= 300 || !driving() {
        return i32::MIN;
    }
    // H, auto and paddles all use the same verified frame value as the overlay; do not mix
    // a newer input snapshot with older physical gear data between updates.
    SHOWN_GEAR.load(Relaxed)
}
#[no_mangle]
pub extern "system" fn wg_effective_gear_v1() -> i32 {
    effective_gear()
}

/// Idle as a share of the top revs, and how many forward gears; good while [`effective_gear`] is.
pub fn idle_and_gears() -> (f32, i32) {
    (f32::from_bits(SHOWN_IDLE.load(Relaxed)), SHOWN_GEARS.load(Relaxed))
}

pub fn reading() -> Shown {
    let refused_at = REFUSED_AT.load(Relaxed);
    let gear = effective_gear();
    Shown {
        gear,
        rpm: SHOWN_RPM.load(Relaxed),
        revs: f32::from_bits(SHOWN_REVS.load(Relaxed)),
        manual: MANUAL.load(Relaxed),
        driving: driving(),
        refused: refused_at != 0 && ms().saturating_sub(refused_at) < 600,
        clutch: clutch_in(),
    }
}

const PREFERRED_AT: usize = PREFERRED + UPDATE;

/// Prepares the gearbox hook (checks the game's bytes, places the thunk and the return stub); the caller writes it
/// with [`callhook::commit`] together with any other hook. `start_manual` is the profile's choice; the environment
/// variable `VICTORY_MANUAL` (1 or 0) still wins, as with Manual 6.
///
/// # Safety
/// `base` is the game's mapped image.
pub unsafe fn prepare(base: usize, start_manual: bool, in_car: fn() -> Option<bool>) -> anyhow::Result<callhook::Prepared> {
    BASE.store(base, Relaxed);
    let manual = match std::env::var("VICTORY_MANUAL").as_deref() {
        Ok("1") => true,
        Ok("0") => false,
        _ => start_manual,
    };
    MANUAL.store(manual, Relaxed);
    set_in_vehicle(in_car);
    let stub = callhook::after_stub(update_returned)?;
    AFTER.store(stub, Relaxed);
    // SAFETY: the caller's promise; the prologue is checked before anything is placed.
    let prepared = unsafe { callhook::prepare_entry(base + UPDATE, &UPDATE_PROLOGUE, update_entered) }
        .map_err(|e| anyhow::anyhow!("gearbox update {PREFERRED_AT:#x} not hookable (another build?): {e}"))?;
    Ok(prepared)
}

/// Marks the hook as written (after [`callhook::commit`] succeeded).
pub fn installed() {
    INSTALLED.store(true, Relaxed);
}

#[cfg(test)]
mod tests {
    use super::*;

    /// He held one gear, the partner's automatic picked its own (2026-12-27).
    #[test]
    fn the_partner_is_held_in_your_gear_inside_the_games_limits() {
        // reverse at 0, first at 1, six forward gears
        let b = Box_ { engaged: 3, wanted: 3, gears: 7, highest: 6, lowest: 0, reverse: 0, first: 1 };
        assert_eq!((partner_limit(&b, 2), partner_limit(&b, 1), partner_limit(&b, 9)), (Some(2), Some(1), Some(6)), "never reverse");
        assert_eq!(partner_limit(&b, 0), None, "the automatic picks");
        assert_eq!(partner_limit(&Box_ { highest: 1, ..b }, 3), Some(1), "the game allows first only");
        assert_eq!(partner_limit(&Box_ { highest: 0, ..b }, 3), None, "backing up");
        assert_eq!(partner_limit(&Box_ { gears: 0, ..b }, 3), None);
    }

    /// The partner's clutch and yours at once: each gearbox gets its own state back.
    #[test]
    fn the_partners_clutch_leaves_yours_alone() {
        let mut mem = [[0u64; 32]; 2];
        let [you, them] = mem.each_mut().map(|m| m.as_mut_ptr() as u64);
        let state = |gb: u64| unsafe { rd::<i32>(gb, DRIVE_STATE) };
        unsafe {
            wr(you, DRIVE_STATE, 1i32);
            wr(them, DRIVE_STATE, 2i32);
            hold_back(PARTNERS, them, true, None);
            assert_eq!((state(you), state(them)), (1, DRIVE_NONE));
            let d = DRIVE_SAVED[PARTNERS].lock().unwrap().take().unwrap();
            assert_eq!(d.gb, them);
            give_back(&d);
        }
        assert_eq!((state(you), state(them)), (1, 2));
    }

    #[test]
    fn the_games_own_drive_state_is_back_before_its_next_update() {
        // a gearbox in memory: state at +0x50, share at +0x58, the no-torque byte at +0x6c
        let mut mem = [0u64; 32];
        let gb = mem.as_mut_ptr() as u64;
        let set = |state: i32, share: f32, held: u8| unsafe {
            wr(gb, DRIVE_STATE, state);
            wr(gb, DRIVE_SHARE, share);
            wr(gb, DRIVE_HELD, held);
        };
        let is = || unsafe { (rd::<i32>(gb, DRIVE_STATE), rd::<f32>(gb, DRIVE_SHARE)) };
        let next_update = || {
            if let Some(d) = DRIVE_SAVED[YOURS].lock().unwrap().take_if(|d| d.gb == gb) {
                unsafe { give_back(&d) };
            }
        };
        // the pedal in its bite
        set(1, 0.9, 0);
        unsafe { hold_back(YOURS, gb, false, Some(0.4)) };
        assert_eq!(is(), (DRIVE_SLIP, 0.4));
        // the same update seen twice: ours is not taken for the game's
        unsafe { hold_back(YOURS, gb, false, Some(0.5)) };
        assert_eq!(is(), (DRIVE_SLIP, 0.4));
        next_update();
        assert_eq!(is(), (1, 0.9));
        // the game slips its own clutch: both count
        set(4, 0.5, 0);
        unsafe { hold_back(YOURS, gb, false, Some(0.5)) };
        assert_eq!(is(), (DRIVE_SLIP, 0.25));
        // and puts another share in meanwhile: its own is back all the same
        unsafe { wr(gb, DRIVE_SHARE, 0.7f32) };
        next_update();
        assert_eq!(is(), (4, 0.5));
        // nothing to share out: left alone
        for (state, held) in [(3, 0), (2, 1), (7, 0)] {
            set(state, 0.9, held);
            unsafe { hold_back(YOURS, gb, false, Some(0.4)) };
            assert_eq!(is(), (state, 0.9));
            assert!(DRIVE_SAVED[YOURS].lock().unwrap().is_none());
        }
        // the pedal pressed through, and the pedal up
        set(2, 0.9, 0);
        unsafe { hold_back(YOURS, gb, true, Some(0.0)) };
        assert_eq!(is(), (DRIVE_NONE, 0.9));
        next_update();
        unsafe { hold_back(YOURS, gb, false, None) };
        assert_eq!(is(), (2, 0.9));
    }

    fn gearbox() -> Box_ {
        // Reverse at 0, first at 1, six forward gears (0..=6).
        Box_ { engaged: 2, wanted: 2, gears: 7, highest: 6, lowest: 0, reverse: 0, first: 1 }
    }

    /// WingVIn, 2026-12-30: paused at 161 s, at 164 s the right gearbox was given up for the rest of the drive.
    #[test]
    fn a_pause_does_not_make_the_mod_give_up_your_gearbox() {
        // driving: yours and a neighbour's in turn
        let mut quiet = 0;
        for _ in 0..100 {
            quiet = quiet_after(quiet_after(quiet, 8, false), 8, true);
        }
        assert_eq!(quiet, 0);
        // ten seconds of pause, then the neighbour's comes first
        assert!(quiet_after(quiet, 10_000, false) <= 100);
        // really the wrong one: only others are updated
        assert!((0..400).fold(0, |q, _| quiet_after(q, 8, false)) > 3000);
    }

    #[test]
    fn a_quick_shift_writes_the_timer_and_the_games_clutch_and_nothing_else() {
        let mut mem = [0u64; 32];
        let gb = mem.as_mut_ptr() as u64;
        let still = gearbox();
        let shifting = Box_ { wanted: 3, ..still };
        unsafe {
            wr(gb, DRIVE_SHARE, 0.5f32);
            wr(gb, SHIFT_TIMER, 0.02f32);
        }
        let before = mem;
        unsafe { quicken(gb, &still, 2, 1, false) };
        assert_eq!(mem, before, "no shift, no write");
        unsafe { quicken(gb, &shifting, 3, 2, false) };
        assert_eq!(mem, before, "off: only looked at");
        QUICK_SHIFTS.store(true, Relaxed);
        unsafe { quicken(gb, &shifting, 3, 3, false) };
        QUICK_SHIFTS.store(false, Relaxed);
        unsafe {
            assert_eq!(rd::<f32>(gb, SHIFT_TIMER), crate::shift::WAITED);
            assert_eq!(rd::<f32>(gb, DRIVE_SHARE), 0.0);
            wr(gb, SHIFT_TIMER, 0.02f32);
            wr(gb, DRIVE_SHARE, 0.5f32);
        }
        assert_eq!(mem, before);
    }

    #[test]
    fn the_h_shifter_holds_its_gear_and_reverse() {
        let b = gearbox();
        assert_eq!(h_limits(&b, 1), Some((1, 1)));
        assert_eq!(h_limits(&b, 4), Some((4, 4)));
        assert_eq!(h_limits(&b, 6), Some((6, 6)));
        // a 6-speed has no 7th: neutral
        assert_eq!(h_limits(&b, 7), None);
        assert_eq!(h_limits(&b, -1), Some((0, 0)));
        // the game allowing only first at a crawl: 3rd is held as first
        let crawl = Box_ { highest: 1, lowest: 0, ..b };
        assert_eq!(h_limits(&crawl, 3), Some((1, 1)));
        // no reverse in the box: neutral
        let no_r = Box_ { reverse: -1, ..b };
        assert_eq!(h_limits(&no_r, -1), None);
    }

    #[test]
    fn h_report_does_not_follow_the_internal_ratio_during_one_to_two() {
        let mut state=crate::hshifter::State::default();
        state.step(Some(1),true,true);
        state.step(Some(1),true,false);
        // The game can keep first, or visit other internal slots, as its shift completes.
        // Verify the exact availability/report functions used by the game hook.
        let mut trace=Vec::new();
        for (pos,clutch,physical) in [(Some(1),true,1),(None,true,0),(Some(2),true,1),(Some(2),false,1),(Some(2),false,2)] {
            state.step(pos,true,clutch);
            let b=Box_ { engaged:physical,..gearbox() };
            let word=state.command_word();
            let selected=crate::hshifter::command_gear(word);
            let target=h_limits(&b,selected);
            trace.push(crate::hshifter::reported_h_gear(word,target.is_some()));
            assert_eq!(target,Some((selected,selected)));
        }
        assert_eq!(trace,[1,1,1,2,2]);
    }

    #[test]
    fn h_report_is_neutral_for_unavailable_gear_but_keeps_existing_physical_caps() {
        let b=gearbox();
        assert_eq!(crate::hshifter::reported_h_gear(7,h_limits(&b,7).is_some()),0);
        let capped=Box_ { highest:1,..b };
        assert_eq!(h_limits(&capped,2),Some((1,1)));
        assert_eq!(crate::hshifter::reported_h_gear(2,h_limits(&capped,2).is_some()),2);
    }

    fn fresh() -> PadSide {
        PadSide { keys: [Key::Up, Key::Up], pulse: [None, None] }
    }

    #[test]
    fn taps_shift_and_holds_pass_through() {
        let t0 = Instant::now();
        let ms = |n| t0 + Duration::from_millis(n);
        let mut s = fresh();
        let keys = (pad::B, pad::X);
        // A tap of B while driving in manual: hidden from the title, one shift up.
        assert_eq!(step(&mut s, pad::B | pad::A, ms(0), true, true, keys), (pad::A, 0, false));
        assert_eq!(step(&mut s, pad::A, ms(100), true, true, keys), (pad::A, 1, false));
        // A slower tap (past the switch window, inside the tap time): still a shift, down.
        assert_eq!(step(&mut s, pad::X, ms(200), true, true, keys), (0, 0, false));
        assert_eq!(step(&mut s, pad::X, ms(380), true, true, keys), (0, 0, false));
        assert_eq!(step(&mut s, 0, ms(420), true, true, keys), (0, -1, false));
        // Held past the tap time: the title gets X, no shift.
        assert_eq!(step(&mut s, pad::X, ms(500), true, true, keys), (0, 0, false));
        assert_eq!(step(&mut s, pad::X, ms(700), true, true, keys), (0, 0, false));
        assert_eq!(step(&mut s, pad::X, ms(800), true, true, keys), (pad::X, 0, false));
        assert_eq!(step(&mut s, 0, ms(900), true, true, keys), (0, 0, false));
        // On foot: untouched, at once.
        assert_eq!(step(&mut s, pad::B, ms(1000), false, true, keys), (pad::B, 0, false));
        assert_eq!(step(&mut s, 0, ms(1050), false, true, keys), (0, 0, false));
    }

    #[test]
    fn automatic_gives_the_buttons_back() {
        let t0 = Instant::now();
        let ms = |n| t0 + Duration::from_millis(n);
        let mut s = fresh();
        let keys = (pad::B, pad::X);
        // Held: the title gets it after the switch window.
        assert_eq!(step(&mut s, pad::B, ms(0), true, false, keys), (0, 0, false));
        assert_eq!(step(&mut s, pad::B, ms(200), true, false, keys), (pad::B, 0, false));
        assert_eq!(step(&mut s, 0, ms(300), true, false, keys), (0, 0, false));
        // A quick tap: given to the title right after, briefly.
        assert_eq!(step(&mut s, pad::X, ms(400), true, false, keys), (0, 0, false));
        assert_eq!(step(&mut s, 0, ms(450), true, false, keys), (pad::X, 0, false));
        assert_eq!(step(&mut s, 0, ms(480), true, false, keys), (pad::X, 0, false));
        assert_eq!(step(&mut s, 0, ms(520), true, false, keys), (0, 0, false));
    }

    #[test]
    fn both_shift_buttons_together_switch_once_and_are_hidden() {
        let t0 = Instant::now();
        let ms = |n| t0 + Duration::from_millis(n);
        let mut s = fresh();
        let keys = (pad::B, pad::X);
        let both = pad::B | pad::X;
        assert_eq!(step(&mut s, pad::B, ms(0), true, false, keys), (0, 0, false));
        assert_eq!(step(&mut s, both, ms(60), true, false, keys), (0, 0, true));
        assert_eq!(step(&mut s, both, ms(400), true, false, keys), (0, 0, false));
        assert_eq!(step(&mut s, pad::X, ms(450), true, true, keys), (0, 0, false));
        assert_eq!(step(&mut s, 0, ms(500), true, true, keys), (0, 0, false));
        // Too far apart: not the switch (B passes in automatic, X is decided on its own).
        assert_eq!(step(&mut s, pad::B, ms(600), true, false, keys), (0, 0, false));
        assert_eq!(step(&mut s, pad::B, ms(800), true, false, keys), (pad::B, 0, false));
        assert_eq!(step(&mut s, both, ms(900), true, false, keys), (pad::B, 0, false));
        // L3 + R3 are the game's (its special ability): never touched.
        let sticks = pad::LS | pad::RS;
        assert_eq!(step(&mut fresh(), sticks, ms(0), true, false, keys), (sticks, 0, false));
    }

    #[test]
    fn shifts_stay_in_the_forward_range_and_refuse_over_rev() {
        let b = gearbox();
        let free = |_| Some(0.5);
        assert_eq!(decide(&b, -1, 1, free), (3, 0));
        assert_eq!(decide(&b, 6, 2, free), (6, 0));
        assert_eq!(decide(&b, 1, -3, free), (1, 0));
        // Down from 4 to 3 would land at 1.2 of 3rd's top revs: refused.
        assert_eq!(decide(&b, 4, -1, |g| Some(if g == 3 { 1.2 } else { 0.6 })), (4, 1));
        // Unknown revs: allowed.
        assert_eq!(decide(&b, 4, -1, |_| None), (3, 0));
        // In reverse (engaged 0), held unknown: starts from first.
        let mut r = b;
        r.engaged = 0;
        assert_eq!(decide(&r, -1, 0, free), (1, 0));
    }

    #[test]
    fn paddles_reach_all_eight_gears_with_the_h_shifter_mode_on() {
        // The bug: in both H modes the pulls were thrown away, so a shifter with five gears could not get past 5th.
        for h_mode in [crate::hshifter::NO_CLUTCH, crate::hshifter::WITH_CLUTCH] {
            assert!(h_leads(true, h_mode, false), "the lever leads until a paddle is pulled");
            assert!(!h_leads(true, h_mode, true), "then the pulls count, clutch or not");
        }
        // The Coquette of the log: 8 gears, reverse at 0, first at 1; the lever in 5th.
        let b = Box_ { engaged: 5, wanted: 5, gears: 9, highest: 8, lowest: 0, reverse: 0, first: 1 };
        let free = |_| Some(0.5);
        let mut held = 5;
        for want in [6, 7, 8, 8] {
            held = decide(&b, held, 1, free).0;
            assert_eq!(held, want);
            assert_eq!(limits(&b, held), (want, want));
        }
        for want in [7, 6, 5, 4, 3, 2, 1, 1] {
            held = decide(&b, held, -1, free).0;
            assert_eq!(held, want);
        }
        // Switched to manual with both paddles in 6th: the next pull is 7th.
        assert_eq!(decide(&Box_ { engaged: 6, ..b }, -1, 1, free).0, 7);
    }

    #[test]
    fn a_pull_with_the_lever_in_reverse_goes_to_first() {
        let b = Box_ { engaged: 0, ..gearbox() };
        let free = |_| Some(0.5);
        assert_eq!(decide(&b, 0, 1, free), (1, 0));
        assert_eq!(decide(&b, 0, 2, free), (2, 0));
        assert_eq!(decide(&b, 0, -1, free), (1, 0));
    }

    #[test]
    fn limits_keep_reverse_in_first_and_respect_the_games_own() {
        let b = gearbox();
        assert_eq!(limits(&b, 3), (3, 3));
        assert_eq!(limits(&b, 1), (1, 0));
        let mut capped = b;
        capped.highest = 2; // a mission caps the car at second
        assert_eq!(limits(&capped, 5), (2, 2));
        let mut no_reverse = b;
        no_reverse.reverse = -1;
        assert_eq!(limits(&no_reverse, 1), (1, 1));
    }

    #[test]
    fn getting_in_among_parked_cars_with_the_pedal_up_picks_nobody() {
        let mut f = finder();
        let (me, a, b) = (0x1000, 0x2000, 0x3000);
        for t in 0..100 {
            assert!(!f.see(a, 0.0, 0.0, false, t), "a parked neighbour");
            assert!(!f.see(b, 0.0, 0.0, false, t), "another");
            assert!(!f.see(me, 0.0, 0.0, false, t), "not even mine, yet");
        }
        // A touch of gas: only mine follows.
        let mut mine = false;
        for t in 100..120 {
            assert!(!f.see(a, 0.0, 0.4, false, t));
            assert!(!f.see(b, 0.0, 0.4, false, t));
            mine = f.see(me, 0.38, 0.4, false, t);
        }
        assert!(mine);
    }

    #[test]
    fn alone_a_released_pedal_still_finds_the_car() {
        let mut f = finder();
        let mut mine = false;
        for t in 0..NEEDED as u64 {
            mine = f.see(0x1000, 0.0, 0.0, false, t);
        }
        assert!(mine);
    }

    #[test]
    fn a_locked_gearbox_that_ignores_the_pedal_is_doubted() {
        let mut n = 0;
        for _ in 0..DOUBT_LIMIT {
            n = doubt_step(n, true, 0.0, 0.5, false);
        }
        assert!(n >= DOUBT_LIMIT, "a parked car's shut throttle under a half-pressed pedal");
        assert_eq!(doubt_step(n, true, 0.45, 0.5, false), 0, "following again clears it");
        assert_eq!(doubt_step(5, true, 0.0, 0.5, true), 5, "the game shifting or limiting is no evidence");
        assert_eq!(doubt_step(5, false, 0.0, 0.5, false), 5, "nor reverse or the clutch held");
        assert_eq!(doubt_step(5, true, 0.6, 0.0, false), 5, "backing up on the brake (throttle open, pedal up) is none");
    }

    fn finder() -> Finder {
        Finder { candidates: Vec::new(), player: 0 }
    }

    #[test]
    fn the_player_is_the_car_following_a_partly_pressed_trigger() {
        let mut f = finder();
        let mut player = false;
        for i in 0..NEEDED {
            let t = 0.3 + i as f32 * 0.01;
            // Smoothed: a little behind the trigger (seen 0.953 for 0.941, 0.773 for 0.796).
            player = f.see(0x1000, t - 0.03, t, false, u64::from(i));
            assert!(!f.see(0x2000, 1.0, t, false, u64::from(i)), "an AI car at full throttle");
        }
        assert!(player);
        // The throttle stops following: no longer.
        for i in 0..20 {
            player = f.see(0x1000, 0.9, 0.4, false, 200 + i);
        }
        assert!(!player);
    }

    #[test]
    fn floored_and_released_find_the_player_and_a_red_light_keeps_it() {
        let mut f = finder();
        let (me, parked, ai) = (0x1000, 0x2000, 0x3000);
        let mut t = 0;
        let mut tick = |f: &mut Finder, rt: f32, mine: f32, theirs: f32| {
            t += 1;
            let r = (f.see(me, mine, rt, false, t), f.see(parked, 0.0, rt, false, t), f.see(ai, theirs, rt, false, t));
            r
        };
        // Floored, AI also on the gas: the parked car drops out; nobody is sure yet.
        for _ in 0..10 {
            tick(&mut f, 1.0, 1.0, 1.0);
        }
        // Released, AI keeps going: it drops out too.
        for _ in 0..30 {
            tick(&mut f, 0.0, 0.0, 1.0);
        }
        assert_eq!(tick(&mut f, 0.0, 0.0, 1.0), (true, false, false));
        // A red light: everyone at rest, for a long time. Still the player.
        for _ in 0..200 {
            tick(&mut f, 0.0, 0.0, 0.0);
        }
        assert_eq!(tick(&mut f, 1.0, 1.0, 0.0), (true, false, false));
    }

    #[test]
    fn a_shift_or_the_limiter_shutting_the_throttle_keeps_the_player() {
        let mut f = finder();
        for i in 0..NEEDED {
            f.see(0x1000, 0.5, 0.5, false, u64::from(i));
        }
        // Floored, but the game holds the throttle shut while it shifts: no loss.
        for i in 0..50 {
            assert!(f.see(0x1000, 0.0, 1.0, true, 100 + i));
        }
        // An AI car at full throttle all along never takes over.
        for i in 0..200 {
            assert!(!f.see(0x2000, 1.0, 1.0, false, 200 + i));
            assert!(f.see(0x1000, 1.0, 1.0, false, 200 + i));
        }
    }
}
