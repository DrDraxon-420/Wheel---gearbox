//! The wheel's controller, as the game's own actions. The wheel still makes a controller state (`mapper::
//! build_pad`: its buttons, hat, pedals and sticks as set up), but it no longer reaches the game as an XInput pad:
//! each controller input presses the game actions a real pad's input drives, straight in the game's action values.
//! That works on every loader (vodka, larp and jaxe alike: none of them has to ask XInput for a pad), next to a real
//! controller and next to keyboard-and-mouse mods.
//!
//! The method, the hooked addresses and the table of which actions each pad input drives are FiveNine's truekeys
//! (GPL-3.0, github.com/FiveNine/truekeys: `crates/controls/src/hooks.rs`, `config/truekeys.ini` [groups],
//! `data/actions.tsv`), for the same game build. The hooks are in `native::actions`.

use crate::mapper::{DeviceSnapshot, Mode};
use crate::pad::Pad;
use crate::profile::{ActionButton, Profile};

/// How a car button acts: a game action's value (the horn: the game reads it there), or a press in the game's own
/// controller, held at least `hold_ms`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Press {
    Action,
    Pad { bit: u16, hold_ms: u32 },
    /// Run by the game side on each press (`native::carfx::button` bits, or the radio and ignition's).
    Native(u32),
    /// Watched by the device loop itself (slow motion: one press on, the next off).
    Switch,
}

/// A car button the page offers: its id (the game's action id, or 0x1000 up for a controller press), what the log
/// calls it, and what the menu says.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GameAction {
    pub id: u16,
    pub name: &'static str,
    pub label: &'static str,
    pub help: &'static str,
    pub press: Press,
}

const fn act(id: u16, name: &'static str, label: &'static str, help: &'static str) -> GameAction {
    GameAction { id, name, label, help, press: Press::Action }
}
const fn native(id: u16, name: &'static str, label: &'static str, help: &'static str, what: u32) -> GameAction {
    GameAction { id, name, label, help, press: Press::Native(what) }
}
const fn pad(id: u16, name: &'static str, label: &'static str, help: &'static str, bit: u16, hold_ms: u32) -> GameAction {
    GameAction { id, name, label, help, press: Press::Pad { bit, hold_ms } }
}

const fn switch(id: u16, name: &'static str, label: &'static str, help: &'static str) -> GameAction {
    GameAction { id, name, label, help, press: Press::Switch }
}

pub const SLOW_ID: u16 = 0x2032;

/// The game's nitrous action (truekeys' table: INPUT_VEH_CAR_BOOST).
pub const NITROUS_ID: u16 = 0x129;
// bits 8 to 13; 0 to 7 are `native::carfx::button`'s
pub const IGNITION_ID: u16 = 0x2010;
pub const RADIO_TOGGLE_ID: u16 = 0x2011;
pub const RADIO_PREV_ID: u16 = 0x2012;
pub const RADIO_NEXT_ID: u16 = 0x2013;
pub const RADIO_VOLUME_DOWN_ID: u16 = 0x2014;
pub const RADIO_VOLUME_UP_ID: u16 = 0x2015;
pub const IGNITION: u32 = 1 << 8;
pub const RADIO_TOGGLE: u32 = 1 << 9;
pub const RADIO_PREV: u32 = 1 << 10;
pub const RADIO_NEXT: u32 = 1 << 11;
pub const RADIO_VOLUME_DOWN: u32 = 1 << 12;
pub const RADIO_VOLUME_UP: u32 = 1 << 13;
/// The change camera button: `native::input` takes it out before the car's functions get the rest.
pub const CAMERA_ID: u16 = 0x2033;
pub const CAMERA: u32 = 1 << 14;
/// New tyres (`native::tyre_heat`), taken out there too.
pub const REPAIR_ID: u16 = 0x2034;
pub const REPAIR: u32 = 1 << 15;
pub const VOLUME_MASK: u32 = RADIO_VOLUME_DOWN | RADIO_VOLUME_UP;
pub const CABIN_MASK: u32 = IGNITION | RADIO_TOGGLE | RADIO_PREV | RADIO_NEXT | VOLUME_MASK;

/// The car buttons. The bits of the natives are `native::carfx::button`'s, and the ones above.
pub const LIST: &[GameAction] = &[
    act(0x0b1, "VEH_HORN", "Horn", "The horn, as long as the button is held."),
    act(NITROUS_ID, "VEH_CAR_BOOST", "Nitrous", "Fires the nitrous while held, in a car that has it. The left stick click still does horn and nitrous together, as in the game."),
    native(0x1001, "SET_VEHICLE_LIGHTS", "Headlights", "The headlights on or off.", 1),
    native(0x2002, "SET_VEHICLE_FULLBEAM", "High beam", "The high beam on, then off.", 16),
    native(0x1002, "INDICATOR_LEFT", "Blinker left", "The left blinker. Goes off by itself after the turn (Blinkers cancel, Everyday driving page), or on another press.", 2),
    native(0x1003, "INDICATOR_RIGHT", "Blinker right", "The right blinker. Goes off by itself after the turn (Blinkers cancel, Everyday driving page), or on another press.", 8),
    native(0x2020, "HAZARDS", "Hazards", "Both blinkers together.", 32),
    native(0x2021, "CONVERTIBLE_ROOF", "Roof", "Folds the roof down or up, on a car that has one that folds.", 64),
    native(0x2005, "ROLL_DOWN_WINDOW", "Windows", "The two front windows down, then up.", 4),
    native(0x2022, "SET_VEHICLE_INTERIORLIGHT", "Cabin light", "The light inside the car.", 128),
    native(IGNITION_ID, "IGNITION", "Ignition", "Starts or stops the engine. Switch on Ignition button first (Everyday driving page). Standing still, hold the brake to start, or the clutch in manual.", IGNITION),
    native(RADIO_TOGGLE_ID, "RADIO_TOGGLE", "Radio on / off", "The car's radio on or off, back on its last station.", RADIO_TOGGLE),
    native(RADIO_PREV_ID, "RADIO_PREVIOUS", "Station back", "The previous radio station, round to the last after the first.", RADIO_PREV),
    native(RADIO_NEXT_ID, "RADIO_NEXT", "Station next", "The next radio station, round to the first after the last.", RADIO_NEXT),
    native(RADIO_VOLUME_DOWN_ID, "RADIO_VOLUME_DOWN", "Volume down", "The game's radio volume down a step (10%).", RADIO_VOLUME_DOWN),
    native(RADIO_VOLUME_UP_ID, "RADIO_VOLUME_UP", "Volume up", "The game's radio volume up a step (10%).", RADIO_VOLUME_UP),
    native(CAMERA_ID, "CHANGE_CAMERA", "Change camera", "The next camera, in a car: normal, drift camera, first person, and round again.", CAMERA),
    native(REPAIR_ID, "SET_VEHICLE_TYRE_FIXED", "Repair tyres", "Four good, cold tyres again, on the spot. The same as the button on the Drifting page.", REPAIR),
    switch(SLOW_ID, "SLOW_MOTION", "Slow motion", "Slow motion, in a car: one press on, the next press off. Switch on Slow motion button first (Camera & slow-mo page)."),
    pad(0x1004, "pad D-pad left hold", "Radio menu", "Opens the game's radio and car menu, as holding D-pad left on a controller.", 0x0004, 700),
];

pub fn by_id(id: u16) -> Option<&'static GameAction> {
    LIST.iter().find(|x| x.id == id)
}

/// The controller presses the held car buttons make now (at least their time).
#[derive(Debug, Default)]
pub struct Presets {
    down_at: Vec<(u16, std::time::Instant)>,
    prev: Vec<u16>,
}

impl Presets {
    pub fn bits(&mut self, held: &[u16], now: std::time::Instant) -> u16 {
        for &id in held {
            if !self.prev.contains(&id) {
                self.down_at.retain(|d| d.0 != id);
                self.down_at.push((id, now));
            }
        }
        self.prev = held.to_vec();
        let mut bits = 0u16;
        self.down_at.retain(|&(id, at)| {
            let Some(GameAction { press: Press::Pad { bit, hold_ms }, .. }) = by_id(id) else { return false };
            let ms = now.saturating_duration_since(at).as_millis() as u64;
            let still = held.contains(&id);
            let on = ms < u64::from(*hold_ms) || still;
            if on {
                bits |= bit;
            }
            on || still
        });
        bits
    }
}

/// The actions the held wheel buttons press now, each once, value 1.
pub fn held(profile: &Profile, devices: &[DeviceSnapshot]) -> Vec<u16> {
    let mut out: Vec<u16> = Vec::new();
    for b in &profile.action_buttons {
        let down = devices.iter().find(|d| d.key == b.device).is_some_and(|d| crate::mapper::button_down(d, b.button));
        if down && !out.contains(&b.action) && by_id(b.action).is_some() {
            out.push(b.action);
        }
    }
    out
}

/// Of the held car buttons, the ones that are game actions (the rest are controller presses, see [`Presets`]).
pub fn rows_of(held: &[u16]) -> Vec<u16> {
    held.iter().copied().filter(|&id| by_id(id).is_some_and(|a| a.press == Press::Action)).collect()
}

/// Of the held car buttons, the vehicle natives that came on since the last call (each press toggles once).
pub fn native_presses(held: &[u16], prev: &mut Vec<u16>) -> u32 {
    let mut bits = 0;
    for &id in held {
        if let Some(GameAction { press: Press::Native(what), .. }) = by_id(id) {
            if !prev.contains(&id) {
                bits |= what;
            }
        }
    }
    *prev = held.to_vec();
    bits
}

/// The button an action is on, for the menu ("button 12"), if any.
pub fn button_of(profile: &Profile, id: u16) -> Option<u8> {
    profile.action_buttons.iter().find(|b| b.action == id).map(|b| b.button)
}

/// A button for `id`. In a car it does this action instead of its pad button (on foot it is the pad button again);
/// it leaves any other car action and any hotkey (those work everywhere). An action keeps one button.
pub fn bind(profile: &mut Profile, b: ActionButton) {
    let same = |d: &crate::profile::DeviceKey, n: u8| *d == b.device && n == b.button;
    profile.action_buttons.retain(|x| x.action != b.action && !same(&x.device, x.button));
    profile.hotkeys.retain(|x| !same(&x.device, x.button));
    profile.action_buttons.push(b);
}

/// In a car: the pad bits of rim buttons that are car buttons, unless another held rim button gives the same bit.
pub fn car_mask(profile: &Profile, devices: &[DeviceSnapshot]) -> u16 {
    // only car buttons that still exist (one bound in an older version to a removed entry leaves the button alone)
    let is_car = |d: &crate::profile::DeviceKey, n: u8| profile.action_buttons.iter().any(|a| a.device == *d && a.button == n && by_id(a.action).is_some());
    let down = |d: &crate::profile::DeviceKey, n: u8| devices.iter().find(|x| x.key == *d).is_some_and(|x| crate::mapper::button_down(x, n));
    let mut mask = 0u16;
    let mut keep = 0u16;
    // a hat direction that is a car button: its D-pad direction is the car control's in a car
    for a in profile.action_buttons.iter().filter(|a| by_id(a.action).is_some()) {
        if let Some(bit) = crate::mapper::hat_dpad_bit(a.button) {
            mask |= bit;
        }
    }
    for b in &profile.buttons {
        if is_car(&b.device, b.button) {
            mask |= b.to.bit();
        } else if down(&b.device, b.button) {
            keep |= b.to.bit();
        }
    }
    mask & !keep
}

pub fn unbind(profile: &mut Profile, id: u16) {
    profile.action_buttons.retain(|x| x.action != id);
}

/// The pad's action values with the held car buttons added (a held button presses its action fully).
pub fn with_held(mut values: Vec<(u16, f32)>, held: &[u16]) -> Vec<(u16, f32)> {
    for &id in held {
        match values.iter_mut().find(|v| v.0 == id) {
            Some(v) => v.1 = 1.0,
            None => values.push((id, 1.0)),
        }
    }
    values
}

/// The highest action id the game has (truekeys' ACTIONS).
pub const ACTION_COUNT: usize = 0x35a;

#[rustfmt::skip]
mod groups {
    // Generated from truekeys (FiveNine, GPL-3.0) config/truekeys.ini [groups] and data/actions.tsv: what each pad input
    // drives in this game build, as (action id, factor). START, BACK_BTN and the RS_* lines are ours.
    pub const A: &[(u16, f32)] = &[(0x031, 1.0), (0x13b, 1.0), (0x18c, 1.0), (0x180, 1.0), (0x14f, 1.0), (0x1a9, 1.0), (0x027, 1.0), (0x24c, 1.0), (0x13c, 1.0), (0x2d4, 1.0), (0x093, 1.0), (0x058, 1.0), (0x0c3, 1.0), (0x215, 1.0), (0x21e, 1.0), (0x24d, 1.0), (0x24e, 1.0), (0x252, 1.0), (0x259, 1.0), (0x288, 1.0), (0x289, 1.0), (0x31d, 1.0), (0x340, 1.0)];
    pub const B: &[(u16, f32)] = &[(0x094, 1.0), (0x099, 1.0), (0x047, 1.0), (0x18d, 1.0), (0x1aa, 1.0), (0x183, 1.0), (0x07b, 1.0), (0x040, 1.0), (0x06b, 1.0), (0x076, 1.0), (0x079, 1.0), (0x21a, 1.0), (0x221, 1.0), (0x256, 1.0), (0x28a, 1.0), (0x341, 1.0), (0x34e, 1.0), (0x0d1, 1.0), (0x0d4, 1.0), (0x0d8, 1.0)];
    pub const X: &[(u16, f32)] = &[(0x059, 1.0), (0x135, 1.0), (0x134, 1.0), (0x137, 1.0), (0x138, 1.0), (0x095, 1.0), (0x001, 1.0), (0x06f, 1.0), (0x344, 1.0), (0x18e, 1.0), (0x182, 1.0), (0x199, 1.0), (0x1ab, 1.0), (0x214, 1.0), (0x21d, 1.0), (0x25f, 1.0), (0x02c, 1.0), (0x0c4, 1.0), (0x0d3, 1.0), (0x12b, 1.0), (0x167, 1.0), (0x168, 1.0), (0x2d9, 1.0)];
    pub const Y: &[(u16, f32)] = &[(0x032, 1.0), (0x0a9, 1.0), (0x096, 1.0), (0x257, 1.0), (0x258, 1.0), (0x25d, 1.0), (0x219, 1.0), (0x218, 1.0), (0x20e, 1.0), (0x1ac, 1.0), (0x18f, 1.0), (0x181, 1.0), (0x003, 1.0), (0x04c, 1.0), (0x04e, 1.0), (0x07a, 1.0), (0x34d, 1.0), (0x33f, 1.0)];
    pub const LB: &[(u16, f32)] = &[(0x04a, 1.0), (0x04d, 1.0), (0x002, 1.0), (0x04b, 1.0), (0x08b, 1.0), (0x190, 1.0), (0x1b1, 1.0), (0x34a, 1.0), (0x357, 1.0)];
    pub const RB: &[(u16, f32)] = &[(0x056, 1.0), (0x191, 1.0), (0x1b2, 1.0), (0x029, 1.0), (0x036, 1.0), (0x03c, 1.0), (0x06e, 1.0), (0x088, 1.0), (0x222, 1.0), (0x223, 1.0), (0x225, 1.0), (0x356, 1.0)];
    pub const LS: &[(u16, f32)] = &[(0x030, 1.0), (0x194, 1.0)];
    pub const RS: &[(u16, f32)] = &[(0x037, 1.0), (0x03e, 1.0), (0x03f, 1.0), (0x08c, 1.0), (0x08d, 1.0), (0x071, 1.0), (0x266, 1.0), (0x169, 1.0)];
    pub const UP: &[(u16, f32)] = &[(0x17d, 1.0), (0x054, 1.0), (0x03a, 1.0), (0x052, 1.0), (0x067, 1.0), (0x21f, 1.0), (0x281, 1.0), (0x1ad, 1.0), (0x19e, 1.0), (0x1a2, 1.0)];
    pub const DOWN: &[(u16, f32)] = &[(0x17c, 1.0), (0x082, 1.0), (0x083, 1.0), (0x053, 1.0), (0x06a, 1.0), (0x08b, 1.0), (0x220, 1.0), (0x1ae, 1.0), (0x19f, 1.0), (0x1a3, 1.0)];
    pub const LEFT: &[(u16, f32)] = &[(0x17e, 1.0), (0x060, 1.0), (0x066, 1.0), (0x07c, 1.0), (0x196, 1.0), (0x264, 1.0), (0x342, 1.0), (0x345, 1.0), (0x287, 1.0), (0x1af, 1.0), (0x1a0, 1.0), (0x1a4, 1.0), (0x0c2, 1.0), (0x12a, 1.0), (0x343, 1.0)];
    pub const RIGHT: &[(u16, f32)] = &[(0x17f, 1.0), (0x05a, 1.0), (0x065, 1.0), (0x05b, 1.0), (0x2d0, 1.0), (0x263, 1.0), (0x005, 1.0), (0x064, 1.0), (0x25e, 1.0), (0x331, 1.0), (0x068, 1.0), (0x02a, 1.0), (0x286, 1.0), (0x1b0, 1.0), (0x1a1, 1.0), (0x1a5, 1.0), (0x0a8, 1.0), (0x352, 1.0), (0x0bf, 1.0)];
    pub const LT: &[(u16, f32)] = &[(0x034, 1.0), (0x210, 1.0), (0x133, 1.0), (0x097, 1.0), (0x192, 1.0), (0x1b3, 1.0), (0x332, 1.0), (0x226, 1.0), (0x0a6, 1.0), (0x126, 1.0), (0x118, 1.0), (0x103, 1.0), (0x0b3, 1.0), (0x0b5, 1.0), (0x0ba, 1.0), (0x11e, 1.0), (0x2ce, 1.0)];
    pub const RT: &[(u16, f32)] = &[(0x033, 1.0), (0x035, 1.0), (0x139, 1.0), (0x13a, 1.0), (0x13d, 1.0), (0x140, 1.0), (0x13f, 1.0), (0x087, 1.0), (0x098, 1.0), (0x072, 1.0), (0x193, 1.0), (0x1b4, 1.0), (0x333, 1.0), (0x0a5, 1.0), (0x125, 1.0), (0x115, 1.0), (0x116, 1.0), (0x100, 1.0), (0x0b2, 1.0), (0x0b4, 1.0), (0x0bb, 1.0), (0x11d, 1.0), (0x2cf, 1.0)];
    pub const START: &[(u16, f32)] = &[(0x18a, 1.0)];
    pub const BACK_BTN: &[(u16, f32)] = &[(0x16a, 1.0), (0x19c, 1.0)];
    pub const LS_UP: &[(u16, f32)] = &[(0x154, -1.0), (0x155, 1.0), (0x160, -1.0), (0x042, -1.0), (0x043, 1.0), (0x2ba, -1.0), (0x185, -1.0), (0x283, -1.0), (0x19e, 1.0), (0x1b7, 1.0), (0x2cc, -1.0), (0x2f7, -1.0), (0x32d, -1.0), (0x075, -1.0), (0x09b, -1.0), (0x1c4, -1.0), (0x291, -1.0)];
    pub const LS_DOWN: &[(u16, f32)] = &[(0x154, 1.0), (0x156, 1.0), (0x160, 1.0), (0x042, 1.0), (0x044, 1.0), (0x2ba, 1.0), (0x185, 1.0), (0x283, 1.0), (0x19f, 1.0), (0x1b8, 1.0), (0x2cc, 1.0), (0x2f7, 1.0), (0x32d, 1.0), (0x075, 1.0), (0x09b, 1.0), (0x1c4, 1.0), (0x291, 1.0)];
    pub const LS_LEFT: &[(u16, f32)] = &[(0x151, -1.0), (0x152, 1.0), (0x15f, -1.0), (0x041, -1.0), (0x045, 1.0), (0x2b9, -1.0), (0x184, -1.0), (0x282, -1.0), (0x1a0, 1.0), (0x1b9, 1.0), (0x2cd, -1.0), (0x2f6, -1.0), (0x32c, -1.0), (0x074, -1.0), (0x290, -1.0)];
    pub const LS_RIGHT: &[(u16, f32)] = &[(0x151, 1.0), (0x153, 1.0), (0x15f, 1.0), (0x041, 1.0), (0x046, 1.0), (0x2b9, 1.0), (0x184, 1.0), (0x282, 1.0), (0x1a1, 1.0), (0x1ba, 1.0), (0x2cd, 1.0), (0x2f6, 1.0), (0x32c, 1.0), (0x074, 1.0), (0x290, 1.0)];
    pub const STEER_LEFT: &[(u16, f32)] = &[(0x15f, -1.0), (0x09a, -1.0), (0x09e, 1.0), (0x122, -1.0), (0x123, 1.0), (0x112, -1.0), (0x041, -1.0), (0x045, 1.0)];
    pub const STEER_RIGHT: &[(u16, f32)] = &[(0x15f, 1.0), (0x09a, 1.0), (0x09f, 1.0), (0x122, 1.0), (0x124, 1.0), (0x112, 1.0), (0x041, 1.0), (0x046, 1.0)];
    pub const LEAN_FORWARD: &[(u16, f32)] = &[(0x09b, -1.0), (0x09c, 1.0), (0x042, -1.0), (0x043, 1.0)];
    pub const LEAN_BACK: &[(u16, f32)] = &[(0x09b, 1.0), (0x09d, 1.0), (0x042, 1.0), (0x044, 1.0)];
    pub const RS_LEFT: &[(u16, f32)] = &[(0x006, -1.0), (0x00a, 1.0)];
    pub const RS_RIGHT: &[(u16, f32)] = &[(0x006, 1.0), (0x00b, 1.0)];
    pub const RS_UP: &[(u16, f32)] = &[(0x007, -1.0), (0x008, 1.0)];
    pub const RS_DOWN: &[(u16, f32)] = &[(0x007, 1.0), (0x009, 1.0)];
}

pub const VEH_ACCELERATE: u16 = 0x0a5;
pub const VEH_BRAKE: u16 = 0x0a6;
pub const VEH_MOVE_LR: u16 = 0x09a;
pub const VEH_HANDBRAKE: u16 = 0x0aa;
pub const MOVE_LR: u16 = 0x041;
pub const MOVE_UD: u16 = 0x042;
pub const LOOK_LR: u16 = 0x006;
pub const LOOK_UD: u16 = 0x007;
/// What a real controller, the keyboard or the mouse drives, walks or looks with: watched for the handover and the
/// camera (their real values, not ours).
pub const WATCH: [u16; 8] = [VEH_ACCELERATE, VEH_BRAKE, VEH_MOVE_LR, VEH_HANDBRAKE, MOVE_LR, MOVE_UD, LOOK_LR, LOOK_UD];

/// Of those, the ones that still work with the menu open.
pub const DRIVE_AND_WALK: [u16; 6] = [VEH_ACCELERATE, VEH_BRAKE, VEH_MOVE_LR, VEH_HANDBRAKE, MOVE_LR, MOVE_UD];

/// XInput button bits and the actions each presses.
const BUTTONS: [(u16, &[(u16, f32)]); 14] = [
    (0x0001, groups::UP),
    (0x0002, groups::DOWN),
    (0x0004, groups::LEFT),
    (0x0008, groups::RIGHT),
    (0x0010, groups::START),
    (0x0020, groups::BACK_BTN),
    (0x0040, groups::LS),
    (0x0080, groups::RS),
    (0x0100, groups::LB),
    (0x0200, groups::RB),
    (0x1000, groups::A),
    (0x2000, groups::B),
    (0x4000, groups::X),
    (0x8000, groups::Y),
];

fn axis(v: i16) -> f32 {
    (f32::from(v) / 32767.0).clamp(-1.0, 1.0)
}

/// The action values the wheel's controller state presses now: each action once, values from several inputs added
/// (as a pad's would be) and kept in -1..1. In a car the left stick steers (the vehicle's actions), on foot it walks.
pub fn from_pad(pad: &Pad, mode: Mode) -> Vec<(u16, f32)> {
    let mut v = [0f32; ACTION_COUNT];
    let mut used = Vec::new();
    let mut add = |list: &[(u16, f32)], amount: f32| {
        if amount == 0.0 {
            return;
        }
        for &(id, f) in list {
            let i = usize::from(id);
            if i < ACTION_COUNT {
                if v[i] == 0.0 {
                    used.push(id);
                }
                v[i] += f * amount;
            }
        }
    };
    for (bit, list) in BUTTONS {
        if pad.buttons & bit != 0 {
            add(list, 1.0);
        }
    }
    add(groups::LT, f32::from(pad.left_trigger) / 255.0);
    add(groups::RT, f32::from(pad.right_trigger) / 255.0);
    // in a car the game's pad A is the handbrake and RB shoots (not in truekeys' table, which drives cars with keys)
    if mode == Mode::Car {
        if pad.buttons & 0x1000 != 0 {
            add(&[(VEH_HANDBRAKE, 1.0)], 1.0);
        }
        if pad.buttons & 0x0200 != 0 {
            add(&[(0x0a3, 1.0)], 1.0);
        }
        // the left stick's click: the horn, and nitrous where the car has it
        if pad.buttons & 0x0040 != 0 {
            add(&[(0x0b1, 1.0), (NITROUS_ID, 1.0)], 1.0);
        }
        // B: the headlights (VEH_HEADLIGHT_NEXT, "the pad's B tap" in truekeys' notes)
        if pad.buttons & 0x2000 != 0 {
            add(&[(0x353, 1.0)], 1.0);
        }
    }
    let (lx, ly) = (axis(pad.lx), axis(pad.ly));
    let (left, right, up, down) = match mode {
        Mode::Car => (groups::STEER_LEFT, groups::STEER_RIGHT, groups::LEAN_FORWARD, groups::LEAN_BACK),
        Mode::Foot => (groups::LS_LEFT, groups::LS_RIGHT, groups::LS_UP, groups::LS_DOWN),
    };
    add(left, (-lx).max(0.0));
    add(right, lx.max(0.0));
    // XInput's stick up is positive; the game's up is -1 (the groups carry that)
    add(up, ly.max(0.0));
    add(down, (-ly).max(0.0));
    let (rx, ry) = (axis(pad.rx), axis(pad.ry));
    add(groups::RS_LEFT, (-rx).max(0.0));
    add(groups::RS_RIGHT, rx.max(0.0));
    add(groups::RS_UP, ry.max(0.0));
    add(groups::RS_DOWN, (-ry).max(0.0));
    used.into_iter().map(|id| (id, v[usize::from(id)].clamp(-1.0, 1.0))).filter(|x| x.1 != 0.0).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn val(list: &[(u16, f32)], id: u16) -> f32 {
        list.iter().find(|x| x.0 == id).map_or(0.0, |x| x.1)
    }

    fn key() -> crate::profile::DeviceKey {
        crate::profile::DeviceKey { guid: "w".into(), index: 0 }
    }

    fn dev(buttons: &[usize]) -> DeviceSnapshot {
        let mut b = vec![false; 40];
        for &i in buttons {
            b[i] = true;
        }
        DeviceSnapshot { key: key(), name: "wheel".into(), axes: vec![0; 6], buttons: b, hats: vec![], settled: vec![] }
    }

    #[test]
    fn car_button_ids_match_the_games_table() {
        assert_eq!(LIST.iter().find(|x| x.name == "VEH_HORN").unwrap().id, 0x0b1);
        assert!(LIST.iter().all(|x| x.press != Press::Action || usize::from(x.id) < ACTION_COUNT));
        assert!(LIST.iter().all(|x| x.press == Press::Action || x.id >= 0x1000), "controller presses and natives keep clear of game ids");
        let mut ids: Vec<u16> = LIST.iter().map(|x| x.id).collect();
        ids.sort();
        ids.dedup();
        assert_eq!(ids.len(), LIST.len(), "listed twice");
        let used = LIST.iter().filter_map(|x| if let Press::Native(b) = x.press { Some(b) } else { None });
        assert!(used.clone().all(|b| b.count_ones() == 1) && used.clone().fold(0, |a, b| a | b).count_ones() == used.count() as u32, "a bit each");
    }

    #[test]
    fn a_car_button_is_the_horn_in_a_car_and_a_in_the_street() {
        let mut p = Profile::default();
        p.buttons.push(crate::profile::ButtonBinding { device: key(), button: 4, to: crate::pad::PadButton::A });
        p.hotkeys.push(crate::profile::HotkeyButton { device: key(), button: 5, what: crate::profile::hotkey::WHEEL });
        bind(&mut p, ActionButton { device: key(), button: 4, action: 0x0b1 });
        assert_eq!(p.buttons.len(), 1, "on foot it is still the pad's A");
        assert_eq!(car_mask(&p, &[dev(&[4])]), crate::pad::PadButton::A.bit(), "in a car it is only the horn");
        bind(&mut p, ActionButton { device: key(), button: 5, action: 0x0b1 });
        assert!(p.hotkeys.is_empty(), "nor the hotkey");
        assert_eq!(button_of(&p, 0x0b1), Some(5), "the horn moved");
        bind(&mut p, ActionButton { device: key(), button: 5, action: 0x2005 });
        assert_eq!(button_of(&p, 0x0b1), None);
        assert_eq!(held(&p, &[dev(&[5])]), vec![0x2005]);
        assert_eq!(rows_of(&[0x2005, 0x0b1]), vec![0x0b1], "the horn is a game action");
        assert_eq!(with_held(vec![(0x0ad, 0.3), (0x041, 0.5)], &[0x0ad, 0x0b1]), vec![(0x0ad, 1.0), (0x041, 0.5), (0x0b1, 1.0)]);
        unbind(&mut p, 0x2005);
        assert!(p.action_buttons.is_empty());
    }

    #[test]
    fn the_radio_hold_lasts_long_enough() {
        use std::time::{Duration, Instant};
        let t = Instant::now();
        let ms = |n: u64| t + Duration::from_millis(n);
        let mut p = Presets::default();
        assert_eq!(p.bits(&[0x2005], ms(0)), 0, "a native is no controller press");
        assert_eq!(p.bits(&[0x1001], ms(0)), 0, "nor are the lights any more");
        // the radio: held at least 0.7 s even for a quick press, longer while held
        let mut p = Presets::default();
        assert_eq!(p.bits(&[0x1004], ms(0)), 0x0004);
        assert_eq!(p.bits(&[], ms(300)), 0x0004);
        assert_eq!(p.bits(&[], ms(800)), 0);
        assert_eq!(p.bits(&[0x1004], ms(900)), 0x0004);
        assert_eq!(p.bits(&[0x1004], ms(2500)), 0x0004);
        assert_eq!(p.bits(&[], ms(2600)), 0);
    }

    #[test]
    fn a_native_toggles_once_per_press() {
        let mut prev = Vec::new();
        assert_eq!(native_presses(&[0x2005], &mut prev), 4, "the windows");
        assert_eq!(native_presses(&[0x2005], &mut prev), 0, "held: once");
        assert_eq!(native_presses(&[], &mut prev), 0);
        assert_eq!(native_presses(&[0x2002, 0x2005], &mut prev), 16 | 4);
        assert_eq!(native_presses(&[0x0b1], &mut prev), 0, "the horn is no native");
    }

    #[test]
    fn cockpit_buttons_are_distinct_edges_not_controller_presses() {
        let mut prev=Vec::new();
        let held=[IGNITION_ID,RADIO_TOGGLE_ID,RADIO_PREV_ID,RADIO_NEXT_ID,RADIO_VOLUME_DOWN_ID,RADIO_VOLUME_UP_ID];
        assert_eq!(native_presses(&held,&mut prev),CABIN_MASK);
        assert_eq!(native_presses(&held,&mut prev),0);
        assert_eq!(native_presses(&[],&mut prev),0);
        assert_eq!(native_presses(&[RADIO_NEXT_ID],&mut prev),RADIO_NEXT);
        assert!(rows_of(&held).is_empty());
        assert_eq!(Presets::default().bits(&held,std::time::Instant::now()),0);
    }

    #[test]
    fn a_hat_direction_is_a_button() {
        let mut d = dev(&[]);
        d.hats = vec![8];
        let left = crate::mapper::HAT_BUTTONS + 3;
        assert!(crate::mapper::button_down(&d, left));
        assert!(!crate::mapper::button_down(&d, left - 1));
        assert_eq!(crate::mapper::button_name(left), "D-pad left");
        let mut p = Profile::default();
        bind(&mut p, ActionButton { device: key(), button: left, action: 0x1002 });
        assert_eq!(held(&p, &[d.clone()]), vec![0x1002]);
        assert_eq!(car_mask(&p, &[d]), crate::pad::PadButton::DpadLeft.bit(), "in a car the D-pad left is the indicator");
    }

    #[test]
    fn walking_forward_is_up_on_the_stick() {
        let p = Pad { ly: 32767, lx: -16384, ..Pad::default() };
        let a = from_pad(&p, Mode::Foot);
        assert!((val(&a, MOVE_UD) + 1.0).abs() < 1e-3, "up is -1 on MOVE_UD");
        assert!((val(&a, MOVE_LR) + 0.5).abs() < 1e-3);
        assert!((val(&a, 0x043) - 1.0).abs() < 1e-3, "MOVE_UP_ONLY");
        assert_eq!(val(&a, VEH_MOVE_LR), 0.0, "no vehicle steering on foot");
    }

    #[test]
    fn in_a_car_the_stick_steers_and_triggers_drive() {
        let p = Pad { lx: 32767, right_trigger: 255, left_trigger: 128, ..Pad::default() };
        let a = from_pad(&p, Mode::Car);
        assert!((val(&a, VEH_MOVE_LR) - 1.0).abs() < 1e-3);
        assert!((val(&a, VEH_ACCELERATE) - 1.0).abs() < 1e-3);
        assert!((val(&a, VEH_BRAKE) - 128.0 / 255.0).abs() < 1e-3);
    }

    #[test]
    fn buttons_press_what_the_pad_would() {
        let y = from_pad(&Pad { buttons: 0x8000, ..Pad::default() }, Mode::Foot);
        assert_eq!(val(&y, 0x032), 1.0, "Y gets in (ENTER)");
        assert_eq!(val(&y, 0x0a9), 1.0, "and out (VEH_EXIT)");
        assert_eq!(val(&y, 0x04e), 1.0, "and IGNITE");
        let horn = from_pad(&Pad { buttons: 0x0080, ..Pad::default() }, Mode::Car);
        assert_eq!(val(&horn, 0x037), 1.0, "right stick click: LOOK_BEHIND");
        assert!(from_pad(&Pad::default(), Mode::Car).is_empty());
        let all = from_pad(&Pad { buttons: 0xF3FF, lx: 1, ly: -32767, rx: 32767, ry: 100, left_trigger: 255, right_trigger: 255 }, Mode::Foot);
        assert!(all.iter().all(|x| usize::from(x.0) < ACTION_COUNT && x.1.abs() <= 1.0));
    }
}
