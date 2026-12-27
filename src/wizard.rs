//! Guided setup: "turn the wheel left", "press the brake"... It works out which device and axis moved and
//! in which direction, so backwards pedals and pedals spread over several devices need no manual editing.
//!
//! The wizard is a pure state machine driven by `feed(now, devices)`; the console tool and the in-game hotkey
//! flow both use it.

use std::collections::HashMap;

use crate::mapper::DeviceSnapshot;
use crate::pad::PadButton;
use crate::hshifter;
use crate::profile::{hotkey, AxisBinding, AxisRole, ButtonBinding, DeviceKey, GearButton, HotkeyButton, Profile};

/// Seconds to let the user get ready (and let go of the last control) before a step is measured.
const DEFAULT_SETTLE: f64 = 0.6;
/// A button still held from before (the A that started this) is waited out this long; one held longer is a switch that
/// rests on.
const LET_GO: f64 = 2.5;
/// How long a control may take. A pedal is done when it is back up, an end of the steering when it is held still.
const AXIS_WINDOW: f64 = 20.0;
const PEDAL_UP: f64 = 0.4;
const HELD_STILL: f64 = 1.5;
/// How long a button may take, and one set up on its own.
const BUTTON_WINDOW: f64 = 20.0;
const SINGLE_WINDOW: f64 = 30.0;
/// An axis must move at least this far (raw units, full range is 65535, so about an eighth of it) to count.
const MIN_SPAN: i32 = 8_000;

/// A control that can be set up on its own.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Slot {
    Axis(AxisRole),
    Pad(PadButton),
    Paddle(bool),
    /// 1 to 7, -1 reverse, 0 the shift-mode button.
    Gear(i8),
    /// A `profile::hotkey` number.
    Hotkey(u8),
    /// An `actions::LIST` id.
    Car(u16),
}

type AxisId = (DeviceKey, u8);
type ButtonId = (DeviceKey, u8);

#[derive(Clone, Debug)]
enum Kind {
    Pedal(AxisRole),
    /// A centered control swept to both ends: (role, label of the negative end, label of the positive end).
    Sweep(AxisRole, &'static str, &'static str),
    Button(PadButton, &'static str),
    /// An H-shifter position (or the mode button, 0): the first button that comes on.
    Gear(i8),
    /// A wheel hotkey: the first button that comes on.
    Hotkey(u8),
    /// A car button: the first button that comes on presses this game action.
    Bind(u16),
    /// A shift paddle: true the shift-up paddle.
    Paddle(bool),
}

struct Run {
    prompt_at: f64,
    started: Option<f64>,
    base_axes: HashMap<AxisId, i16>,
    base_buttons: HashMap<ButtonId, bool>,
    seen: HashMap<AxisId, (i16, i16)>,
    phase: u8,
    first: Option<(AxisId, i16)>,
    /// The axis being moved as last seen, and since when it has been still (a sweep) or back at rest (a pedal).
    still: Option<(AxisId, i16, f64)>,
}

impl Run {
    fn new(now: f64) -> Self {
        Run {
            prompt_at: now,
            started: None,
            base_axes: HashMap::new(),
            base_buttons: HashMap::new(),
            seen: HashMap::new(),
            phase: 0,
            first: None,
            still: None,
        }
    }

    fn begin(&mut self, now: f64, devices: &[DeviceSnapshot]) {
        self.started = Some(now);
        self.base_axes.clear();
        self.base_buttons.clear();
        self.seen.clear();
        self.still = None;
        for d in devices {
            for (i, &v) in d.axes.iter().enumerate() {
                let id = (d.key.clone(), i as u8);
                self.base_axes.insert(id.clone(), v);
                self.seen.insert(id, (v, v));
            }
            for (i, b) in crate::mapper::buttons_of(d) {
                self.base_buttons.insert((d.key.clone(), i), b);
            }
        }
    }

    fn observe(&mut self, devices: &[DeviceSnapshot]) {
        for d in devices {
            for (i, &v) in d.axes.iter().enumerate() {
                let id = (d.key.clone(), i as u8);
                self.base_axes.entry(id.clone()).or_insert(v);
                let e = self.seen.entry(id).or_insert((v, v));
                e.0 = e.0.min(v);
                e.1 = e.1.max(v);
            }
        }
    }

    /// The axis that moved the most from where it started, skipping axes already used by another control.
    fn best_axis(&self, taken: &dyn Fn(&AxisId) -> bool) -> Option<(AxisId, i16)> {
        let mut best: Option<(i32, AxisId, i16)> = None;
        for (id, &(lo, hi)) in &self.seen {
            if taken(id) {
                continue;
            }
            let base = *self.base_axes.get(id)?;
            let up = i32::from(hi) - i32::from(base);
            let down = i32::from(base) - i32::from(lo);
            let (span, far) = if up >= down { (up, hi) } else { (down, lo) };
            if span >= MIN_SPAN && best.as_ref().map_or(true, |b| span > b.0) {
                best = Some((span, id.clone(), far));
            }
        }
        best.map(|(_, id, far)| (id, far))
    }

    /// A button held when the step began counts again once it has been let go.
    fn let_go(&mut self, devices: &[DeviceSnapshot]) {
        for d in devices {
            for (i, down) in crate::mapper::buttons_of(d) {
                if !down {
                    self.base_buttons.insert((d.key.clone(), i), false);
                }
            }
        }
    }

    /// Whether the axis moved most has settled for `secs`: back near where it started (`at_rest`), or held still away
    /// from there.
    fn settled_axis(&mut self, now: f64, devices: &[DeviceSnapshot], taken: &dyn Fn(&AxisId) -> bool, at_rest: bool, secs: f64) -> bool {
        let Some((id, far)) = self.best_axis(taken) else { return false };
        let Some(v) = devices.iter().find(|d| d.key == id.0).and_then(|d| d.axes.get(usize::from(id.1))).copied() else { return false };
        let base = i32::from(self.base_axes[&id]);
        let travel = (i32::from(far) - base).abs();
        let from_base = (i32::from(v) - base).abs();
        let there = if at_rest { from_base * 6 < travel } else { from_base * 10 > travel * 9 };
        match &self.still {
            Some((i, at, since)) if there && *i == id && (at_rest || (i32::from(v) - i32::from(*at)).abs() < 700) => now - since >= secs,
            _ => {
                self.still = there.then_some((id, v, now));
                false
            }
        }
    }

    fn pressed_button(&self, devices: &[DeviceSnapshot]) -> Option<ButtonId> {
        self.pressed_button_except(devices, &[])
    }

    fn pressed_button_except(&self, devices: &[DeviceSnapshot], taken: &[ButtonId]) -> Option<ButtonId> {
        for d in devices {
            for (i, b) in crate::mapper::buttons_of(d) {
                let id = (d.key.clone(), i);
                if b && !self.base_buttons.get(&id).copied().unwrap_or(false) && !taken.contains(&id) {
                    return Some(id);
                }
            }
        }
        None
    }

    /// A button (or hat direction) whose state changed either way since the step began: a rim switch that
    /// rests "on" (a latching radio or pit limiter switch) only shows up when it goes off.
    fn changed_button(&self, devices: &[DeviceSnapshot]) -> Option<ButtonId> {
        for d in devices {
            for (i, b) in crate::mapper::buttons_of(d) {
                let id = (d.key.clone(), i);
                if self.base_buttons.get(&id).is_some_and(|&was| was != b) {
                    return Some(id);
                }
            }
        }
        None
    }
}

pub struct Wizard {
    /// Buttons already down when the first H-shifter step began: a later gear may be a button that is
    /// already held (the shifter moved on during the pause after the prompt), but never one of these.
    rest: Vec<ButtonId>,
    steps: Vec<Kind>,
    idx: usize,
    run: Option<Run>,
    profile: Profile,
    settle: f64,
    changed: bool,
}

fn device_name(devices: &[DeviceSnapshot], key: &DeviceKey) -> String {
    devices.iter().find(|d| &d.key == key).map_or_else(|| key.guid.clone(), |d| d.name.clone())
}

impl Wizard {
    /// `extended` adds the rim-stick steps (walking on foot); `existing` keeps its other settings.
    pub fn new(extended: bool, existing: Option<Profile>) -> Self {
        let mut steps = vec![
            Kind::Sweep(AxisRole::Steering, "LEFT", "RIGHT"),
            Kind::Pedal(AxisRole::Throttle),
            Kind::Pedal(AxisRole::Brake),
            Kind::Pedal(AxisRole::Clutch),
            Kind::Pedal(AxisRole::Handbrake),
        ];
        if extended {
            steps.push(Kind::Sweep(AxisRole::WalkX, "LEFT", "RIGHT"));
            steps.push(Kind::Sweep(AxisRole::WalkY, "DOWN", "UP"));
        }
        steps.extend([
            Kind::Paddle(true),
            Kind::Paddle(false),
            Kind::Button(PadButton::A, "button you want as A"),
            Kind::Button(PadButton::Y, "button you want as Y"),
            Kind::Button(PadButton::LeftShoulder, "button you want as LB"),
            Kind::Button(PadButton::RightShoulder, "button you want as RB"),
            Kind::Button(PadButton::Start, "Start / menu button"),
            Kind::Button(PadButton::Back, "Back / view button"),
        ]);
        Wizard { steps, idx: 0, run: None, profile: existing.unwrap_or_default(), settle: DEFAULT_SETTLE, rest: Vec::new(), changed: false }
    }

    /// Maps just these controls (axes). The rim-stick and look roles use sweeps, pedals use presses.
    pub fn axes(roles: &[AxisRole], existing: Option<Profile>) -> Self {
        let steps = roles
            .iter()
            .map(|&r| match r {
                AxisRole::Steering | AxisRole::WalkX | AxisRole::LookX => Kind::Sweep(r, "LEFT", "RIGHT"),
                AxisRole::WalkY | AxisRole::LookY => Kind::Sweep(r, "DOWN", "UP"),
                _ => Kind::Pedal(r),
            })
            .collect();
        Wizard { steps, idx: 0, run: None, profile: existing.unwrap_or_default(), settle: DEFAULT_SETTLE, rest: Vec::new(), changed: false }
    }

    /// The two shift paddles (paddles of their own, no longer the pad's B and X).
    pub fn paddles(existing: Option<Profile>) -> Self {
        let steps = vec![
            Kind::Paddle(true),
            Kind::Paddle(false),
        ];
        Wizard { steps, idx: 0, run: None, profile: existing.unwrap_or_default(), settle: DEFAULT_SETTLE, rest: Vec::new(), changed: false }
    }

    /// The other rim buttons.
    pub fn buttons(existing: Option<Profile>) -> Self {
        let steps = vec![
            Kind::Button(PadButton::A, "button you want as A"),
            Kind::Button(PadButton::Y, "button you want as Y"),
            // the rim's own B and X (the paddles are paddles now)
            Kind::Button(PadButton::B, "button you want as B (not a paddle)"),
            Kind::Button(PadButton::X, "button you want as X (not a paddle)"),
            Kind::Button(PadButton::LeftShoulder, "button you want as LB"),
            Kind::Button(PadButton::RightShoulder, "button you want as RB"),
            Kind::Button(PadButton::Start, "Start / menu button"),
            Kind::Button(PadButton::Back, "Back / view button"),
            // rims whose D-pad is four buttons (Moza ES: 5 to 8); a hat works without these (Space skips)
            Kind::Button(PadButton::DpadUp, "D-pad UP (Space skips if your D-pad already moves the menu)"),
            Kind::Button(PadButton::DpadRight, "D-pad RIGHT"),
            Kind::Button(PadButton::DpadDown, "D-pad DOWN"),
            Kind::Button(PadButton::DpadLeft, "D-pad LEFT"),
        ];
        Wizard { steps, idx: 0, run: None, profile: existing.unwrap_or_default(), settle: DEFAULT_SETTLE, rest: Vec::new(), changed: false }
    }

    /// The H-shifter: 1st to 7th and R, then the shift-mode button. Space skips a gear you do not have.
    /// Starts from scratch, so a skipped gear has no old button left.
    pub fn shifter(existing: Option<Profile>) -> Self {
        let mut profile = existing.unwrap_or_default();
        profile.shifter.clear();
        let mut steps: Vec<Kind> = hshifter::TEACH_ORDER.iter().map(|&g| Kind::Gear(g)).collect();
        steps.push(Kind::Gear(hshifter::MODE_BUTTON));
        Wizard { steps, idx: 0, run: None, profile, settle: DEFAULT_SETTLE, rest: Vec::new(), changed: false }
    }

    /// One control on its own.
    pub fn one(existing: Option<Profile>, slot: Slot) -> Self {
        let kind = match slot {
            Slot::Axis(r) if r.is_bipolar() => Kind::Sweep(r, "LEFT", "RIGHT"),
            Slot::Axis(r) => Kind::Pedal(r),
            Slot::Pad(p) => Kind::Button(p, "button for it"),
            Slot::Paddle(up) => Kind::Paddle(up),
            Slot::Gear(g) => Kind::Gear(g),
            Slot::Hotkey(w) => Kind::Hotkey(w),
            Slot::Car(id) => Kind::Bind(id),
        };
        Wizard { steps: vec![kind], idx: 0, run: None, profile: existing.unwrap_or_default(), settle: DEFAULT_SETTLE, rest: Vec::new(), changed: false }
    }

    /// Whether anything was set (else the profile is as it was).
    pub fn changed(&self) -> bool {
        self.changed
    }

    /// Seconds left for this step, once it is being measured.
    pub fn seconds_left(&self, now: f64) -> Option<f64> {
        let started = self.run.as_ref()?.started?;
        let window = match self.steps.get(self.idx)? {
            Kind::Pedal(_) | Kind::Sweep(..) => AXIS_WINDOW,
            _ => self.button_window(),
        };
        Some((window - (now - started)).max(0.0))
    }

    fn button_window(&self) -> f64 {
        if self.steps.len() == 1 { SINGLE_WINDOW } else { BUTTON_WINDOW }
    }

    /// What to do now.
    pub fn asking(&self) -> Option<String> {
        self.steps.get(self.idx).map(|k| Self::prompt(k, self.run.as_ref().map_or(0, |r| r.phase)))
    }

    /// Seconds between a prompt and the start of measuring (more when the user has to close a menu first).
    pub fn with_settle(mut self, seconds: f64) -> Self {
        self.settle = seconds.max(0.0);
        self
    }

    #[cfg(test)]
    fn with_steps(steps: Vec<Kind>) -> Self {
        Wizard { steps, idx: 0, run: None, profile: Profile::default(), settle: DEFAULT_SETTLE, rest: Vec::new(), changed: false }
    }

    pub fn finished(&self) -> bool {
        self.idx >= self.steps.len()
    }

    /// (current step, total steps)
    pub fn progress(&self) -> (usize, usize) {
        (self.idx.min(self.steps.len()), self.steps.len())
    }

    pub fn into_profile(self) -> Profile {
        self.profile
    }

    pub fn profile(&self) -> &Profile {
        &self.profile
    }

    fn label(kind: &Kind) -> String {
        match kind {
            Kind::Pedal(r) | Kind::Sweep(r, _, _) => r.label().to_uppercase(),
            Kind::Button(p, _) => format!("PAD {}", p.label()),
            Kind::Gear(g) => format!("SHIFTER {}", hshifter::gear_name(*g).to_uppercase()),
            Kind::Hotkey(w) => hotkey::name(*w).to_uppercase(),
            Kind::Bind(id) => crate::actions::by_id(*id).map_or("ACTION".to_string(), |a| a.label.to_uppercase()),
            Kind::Paddle(up) => if *up { "SHIFT-UP PADDLE".into() } else { "SHIFT-DOWN PADDLE".into() },
        }
    }

    fn prompt(kind: &Kind, phase: u8) -> String {
        match kind {
            Kind::Pedal(r) => format!(
                "{}: keep your foot off it, then press it all the way down and let go (or skip)",
                r.label().to_uppercase()
            ),
            Kind::Sweep(r, a, b) => {
                if phase == 0 {
                    format!("{}: move it fully {a} and hold it there (or skip)", r.label().to_uppercase())
                } else {
                    format!("{}: now move it fully {b} and hold it there", r.label().to_uppercase())
                }
            }
            Kind::Button(p, what) => format!("PAD {}: press the {what} (or skip)", p.label()),
            Kind::Gear(hshifter::MODE_BUTTON) => {
                "SHIFT MODE: press the button you want to switch automatic / H-shifter / H with clutch (or skip)".into()
            }
            Kind::Gear(g) => format!("SHIFTER: put it in {} (or skip a gear you do not have)", hshifter::gear_name(*g)),
            Kind::Hotkey(w) => format!("{}: press the wheel button for it (or skip)", hotkey::name(*w).to_uppercase()),
            Kind::Bind(_) => format!("{}: press the wheel button for it (or skip)", Self::label(kind)),
            Kind::Paddle(up) => format!("{}: pull the {} paddle (or skip)", Self::label(kind), if *up { "RIGHT" } else { "LEFT" }),
        }
    }

    fn finish_step(&mut self) {
        self.idx += 1;
        self.run = None;
    }

    pub fn skip(&mut self) -> Vec<String> {
        let Some(kind) = self.steps.get(self.idx) else { return Vec::new() };
        let msg = format!("  skipped {}", Self::label(kind));
        self.finish_step();
        vec![msg]
    }

    /// Advance the wizard with the latest device readings. Returns lines to show the user.
    pub fn feed(&mut self, now: f64, devices: &[DeviceSnapshot]) -> Vec<String> {
        let mut out = Vec::new();
        let Some(kind) = self.steps.get(self.idx).cloned() else { return out };

        let mut run = match self.run.take() {
            Some(r) => r,
            None => {
                out.push(Self::prompt(&kind, 0));
                Run::new(now)
            }
        };

        if run.started.is_none() {
            if now - run.prompt_at < self.settle {
                self.run = Some(run);
                return out;
            }
            // the button that started this, still down: not until it is let go
            let held = devices.iter().any(|d| crate::mapper::buttons_of(d).iter().any(|b| b.1));
            if held && !matches!(kind, Kind::Gear(_)) && now - run.prompt_at < self.settle + LET_GO {
                self.run = Some(run);
                return out;
            }
            run.begin(now, devices);
            if matches!(kind, Kind::Gear(_)) && self.profile.shifter.is_empty() && self.rest.is_empty() {
                self.rest = run.base_buttons.iter().filter(|(_, &down)| down).map(|(id, _)| id.clone()).collect();
            }
        }
        run.observe(devices);
        let started = run.started.unwrap_or(now);

        match kind {
            Kind::Button(pad, _) => {
                run.let_go(devices);
                if let Some((key, button)) = run.pressed_button(devices) {
                    out.push(format!("  ok: {} {} -> {}", device_name(devices, &key), crate::mapper::button_name(button), pad.label()));
                    self.profile.buttons.retain(|b| b.to != pad);
                    self.profile.paddles.retain(|p| !(p.device == key && p.button == button));
                    self.changed = true;
                    self.profile.buttons.push(ButtonBinding { device: key, button, to: pad });
                    self.finish_step();
                    return out;
                }
                if now - started >= self.button_window() {
                    out.push(format!("  nothing pressed, skipped {}", Self::label(&kind)));
                    self.finish_step();
                    return out;
                }
            }
            Kind::Hotkey(what) => {
                if let Some((key, button)) = run.changed_button(devices) {
                    out.push(format!("  ok: {} {} -> {}", device_name(devices, &key), crate::mapper::button_name(button), hotkey::name(what)));
                    // one button, one function: it leaves any other hotkey and the pad buttons
                    self.profile.hotkeys.retain(|h| h.what != what && !(h.device == key && h.button == button));
                    self.profile.buttons.retain(|b| !(b.device == key && b.button == button));
                    self.profile.action_buttons.retain(|b| !(b.device == key && b.button == button));
                    self.changed = true;
                    self.profile.hotkeys.push(HotkeyButton { device: key, button, what });
                    self.finish_step();
                    return out;
                }
                if now - started >= self.button_window() {
                    out.push(format!("  nothing came on, skipped {}", Self::label(&kind)));
                    self.finish_step();
                    return out;
                }
            }
            Kind::Paddle(up) => {
                run.let_go(devices);
                if let Some((key, button)) = run.pressed_button(devices) {
                    out.push(format!("  ok: {} {} -> {}", device_name(devices, &key), crate::mapper::button_name(button), Self::label(&kind)));
                    // a paddle is only a paddle: off any pad button, the other paddle and the car buttons
                    self.profile.paddles.retain(|p| p.up != up && !(p.device == key && p.button == button));
                    self.profile.buttons.retain(|b| !(b.device == key && b.button == button));
                    self.profile.action_buttons.retain(|b| !(b.device == key && b.button == button));
                    self.changed = true;
                    self.profile.paddles.push(crate::profile::PaddleButton { device: key, button, up });
                    self.finish_step();
                    return out;
                }
                if now - started >= self.button_window() {
                    out.push(format!("  nothing pressed, skipped {}", Self::label(&kind)));
                    self.finish_step();
                    return out;
                }
            }
            Kind::Bind(id) => {
                if let Some((key, button)) = run.changed_button(devices) {
                    out.push(format!("  ok: {} {} -> {}", device_name(devices, &key), crate::mapper::button_name(button), Self::label(&kind)));
                    self.changed = true;
                    crate::actions::bind(&mut self.profile, crate::profile::ActionButton { device: key, button, action: id });
                    self.finish_step();
                    return out;
                }
                if now - started >= self.button_window() {
                    out.push(format!("  nothing came on, skipped {}", Self::label(&kind)));
                    self.finish_step();
                    return out;
                }
            }
            Kind::Gear(gear) => {
                // the first button that comes on and is not another gear's (the shifter still sits in the last one)
                let taken: Vec<(DeviceKey, u8)> = self.profile.shifter.iter().filter(|b| b.gear != gear).map(|b| (b.device.clone(), b.button)).collect();
                // after the first gear, a gear button already held counts too (shifting on quickly during the
                // pause after the prompt left it held from the start, and the step never saw it come on)
                let held = (gear != hshifter::MODE_BUTTON && !taken.is_empty())
                    .then(|| {
                        devices.iter().find_map(|d| {
                            crate::mapper::buttons_of(d).into_iter().find_map(|(i, down)| {
                                let id = (d.key.clone(), i);
                                (down && i < crate::mapper::HAT_BUTTONS && !taken.contains(&id) && !self.rest.contains(&id)).then_some(id)
                            })
                        })
                    })
                    .flatten();
                if let Some((key, button)) = run.pressed_button_except(devices, &taken).or(held) {
                    out.push(format!("  ok: {} button {} -> {}", device_name(devices, &key), button, hshifter::gear_name(gear)));
                    self.profile.shifter.retain(|b| b.gear != gear);
                    self.changed = true;
                    self.profile.shifter.push(GearButton { device: key, button, gear });
                    self.finish_step();
                    return out;
                }
                if now - started >= self.button_window() {
                    out.push(format!("  nothing came on, skipped {}", Self::label(&kind)));
                    self.finish_step();
                    return out;
                }
            }
            Kind::Pedal(role) => {
                let taken = self.taken_by_others(role);
                if run.settled_axis(now, devices, &|id| taken.contains_key(id), true, PEDAL_UP) || now - started >= AXIS_WINDOW {
                    match run.best_axis(&|id| taken.contains_key(id)) {
                        Some((id, far)) => {
                            let base = run.base_axes[&id];
                            out.push(format!(
                                "  ok: {} axis {} (rest {base}, pressed {far}{})",
                                device_name(devices, &id.0),
                                id.1,
                                if far < base { ", reads backwards, handled" } else { "" }
                            ));
                            self.changed = true;
                            self.profile.axes.insert(
                                role,
                                AxisBinding { device: id.0, axis: id.1, min: base, max: far, deadzone: 0.02, gamma: 1.0, invert: false, center: None },
                            );
                        }
                        None => out.push(format!("  no movement seen, skipped {}", role.label())),
                    }
                    self.finish_step();
                    return out;
                }
            }
            Kind::Sweep(role, a_label, b_label) => {
                let taken = self.taken_by_others(role);
                if run.settled_axis(now, devices, &|id| taken.contains_key(id), false, HELD_STILL) || now - started >= AXIS_WINDOW {
                    if run.phase == 0 {
                        match run.best_axis(&|id| taken.contains_key(id)) {
                            Some((id, far)) => {
                                out.push(format!("  saw {} axis {} at {a_label} ({far})", device_name(devices, &id.0), id.1));
                                run.first = Some((id, far));
                                run.phase = 1;
                                run.started = None;
                                run.prompt_at = now;
                                out.push(Self::prompt(&kind, 1));
                                self.run = Some(run);
                                return out;
                            }
                            None => {
                                out.push(format!("  no movement seen, skipped {}", role.label()));
                                self.finish_step();
                                return out;
                            }
                        }
                    }
                    // second end
                    if let Some((id, a)) = run.first.clone() {
                        let (lo, hi) = run.seen.get(&id).copied().unwrap_or((a, a));
                        let b = if (i32::from(hi) - i32::from(a)).abs() >= (i32::from(lo) - i32::from(a)).abs() { hi } else { lo };
                        if (i32::from(b) - i32::from(a)).abs() >= MIN_SPAN {
                            out.push(format!("  ok: {} axis {} from {a} ({a_label}) to {b} ({b_label})", device_name(devices, &id.0), id.1));
                            let deadzone = if role == AxisRole::Steering { 0.0 } else { 0.08 };
                            self.changed = true;
                            self.profile.axes.insert(
                                role,
                                AxisBinding { device: id.0, axis: id.1, min: a, max: b, deadzone, gamma: 1.0, invert: false, center: None },
                            );
                        } else {
                            out.push(format!("  did not see the {b_label} end, skipped {}", role.label()));
                        }
                    }
                    self.finish_step();
                    return out;
                }
            }
        }

        self.run = Some(run);
        out
    }

    /// Axes already bound to a different control, so a resting hand on the wrong thing is not picked.
    fn taken_by_others(&self, role: AxisRole) -> HashMap<AxisId, AxisRole> {
        self.profile
            .axes
            .iter()
            .filter(|(r, _)| **r != role)
            .map(|(r, b)| ((b.device.clone(), b.axis), *r))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(g: &str) -> DeviceKey {
        DeviceKey { guid: g.into(), index: 0 }
    }

    fn snap(g: &str, axes: Vec<i16>, buttons: Vec<bool>) -> DeviceSnapshot {
        DeviceSnapshot { key: key(g), name: g.into(), axes, buttons, hats: vec![], settled: vec![] }
    }

    /// Time since a step started, in seconds, used to script what a person would do.
    fn drive(
        wizard: &mut Wizard,
        mut user: impl FnMut(usize, f64) -> Vec<DeviceSnapshot>,
    ) -> Vec<String> {
        let mut log = Vec::new();
        let mut t = 0.0;
        let mut step = usize::MAX;
        let mut step_t0 = 0.0;
        while !wizard.finished() && t < 400.0 {
            let (idx, _) = wizard.progress();
            if idx != step {
                step = idx;
                step_t0 = t;
            }
            log.extend(wizard.feed(t, &user(idx, t - step_t0)));
            t += 0.02;
        }
        log
    }

    /// A person starting at center, turning to the left end, then (after the second prompt) to the right end.
    fn sweep(dt: f64) -> i16 {
        if dt < 1.5 {
            0
        } else if dt < 5.5 {
            -9000
        } else {
            9000
        }
    }

    /// The frankenstein rig: wheel base, Moza pedals reading backwards, a load-cell brake, a desk handbrake.
    fn rig(steer: i16, throttle: i16, clutch: i16, brake: i16, handbrake: i16, pressed_button: Option<usize>) -> Vec<DeviceSnapshot> {
        let mut buttons = vec![false; 20];
        if let Some(b) = pressed_button {
            buttons[b] = true;
        }
        vec![
            snap("wheel", vec![steer, 0, 0], buttons),
            snap("moza", vec![throttle, clutch, 5], vec![]),
            snap("loadcell", vec![brake], vec![]),
            snap("desk", vec![handbrake], vec![]),
        ]
    }

    #[test]
    fn a_full_run_maps_the_frankenstein_rig() {
        let mut w = Wizard::new(false, None);
        let log = drive(&mut w, |idx, dt| match idx {
            // steering: center, left end, then right end
            0 => rig(sweep(dt), 32767, 32767, 0, -32768, None),
            // throttle on the Moza pedals, backwards (rests high, reads low when pressed)
            1 => rig(0, if (1.5..3.5).contains(&dt) { -32768 } else { 32767 }, 32767, 0, -32768, None),
            // brake on the load cell
            2 => rig(0, 32767, 32767, if (1.5..3.5).contains(&dt) { 30000 } else { 0 }, -32768, None),
            // clutch on the Moza pedals, also backwards
            3 => rig(0, 32767, if (1.5..3.5).contains(&dt) { -32768 } else { 32767 }, 0, -32768, None),
            // handbrake on the desk pedal
            4 => rig(0, 32767, 32767, 0, if (1.5..3.5).contains(&dt) { 32767 } else { -32768 }, None),
            // paddles on wheel buttons 6 and 7, skip A, press button 2 for Y, the rest time out
            5 => rig(0, 32767, 32767, 0, -32768, (dt > 1.5).then_some(6)),
            6 => rig(0, 32767, 32767, 0, -32768, (dt > 1.5).then_some(7)),
            8 => rig(0, 32767, 32767, 0, -32768, (dt > 1.5).then_some(2)),
            _ => rig(0, 32767, 32767, 0, -32768, None),
        });
        assert!(w.finished(), "wizard should finish; log:\n{}", log.join("\n"));
        let p = w.into_profile();

        let steer = &p.axes[&AxisRole::Steering];
        assert_eq!((steer.device.guid.as_str(), steer.axis, steer.min, steer.max), ("wheel", 0, -9000, 9000));

        let thr = &p.axes[&AxisRole::Throttle];
        assert_eq!((thr.device.guid.as_str(), thr.axis, thr.min, thr.max), ("moza", 0, 32767, -32768));
        let clu = &p.axes[&AxisRole::Clutch];
        assert_eq!((clu.device.guid.as_str(), clu.axis), ("moza", 1));
        let brk = &p.axes[&AxisRole::Brake];
        assert_eq!((brk.device.guid.as_str(), brk.axis, brk.min, brk.max), ("loadcell", 0, 0, 30000));
        let hb = &p.axes[&AxisRole::Handbrake];
        assert_eq!((hb.device.guid.as_str(), hb.axis, hb.min, hb.max), ("desk", 0, -32768, 32767));

        let button = |to: PadButton| p.buttons.iter().find(|b| b.to == to).map(|b| (b.device.guid.as_str(), b.button));
        let paddle = |up: bool| p.paddles.iter().find(|b| b.up == up).map(|b| (b.device.guid.as_str(), b.button));
        assert_eq!(paddle(true), Some(("wheel", 6)));
        assert_eq!(paddle(false), Some(("wheel", 7)));
        assert_eq!(button(PadButton::B), None, "the paddles are no longer B and X");
        assert_eq!(button(PadButton::A), None, "timed out");
        assert_eq!(button(PadButton::Y), Some(("wheel", 2)));
    }

    #[test]
    fn nothing_moving_skips_instead_of_guessing() {
        let mut w = Wizard::with_steps(vec![Kind::Pedal(AxisRole::Throttle)]);
        let log = drive(&mut w, |_, _| rig(0, 32767, 32767, 0, -32768, None));
        assert!(w.finished());
        assert!(w.profile().axes.is_empty());
        assert!(log.iter().any(|l| l.contains("no movement")));
    }

    #[test]
    fn small_jitter_is_not_mistaken_for_a_press() {
        let mut w = Wizard::with_steps(vec![Kind::Pedal(AxisRole::Brake)]);
        drive(&mut w, |_, dt| rig(((dt * 50.0).sin() * 300.0) as i16, 32767, 32767, ((dt * 31.0).sin() * 200.0) as i16, -32768, None));
        assert!(w.profile().axes.is_empty());
    }

    #[test]
    fn an_axis_already_used_is_not_picked_again() {
        // steering is bound to wheel axis 0 first; then the throttle step sees the wheel axis wiggling and the pedal moving
        let mut w = Wizard::with_steps(vec![Kind::Sweep(AxisRole::Steering, "LEFT", "RIGHT"), Kind::Pedal(AxisRole::Throttle)]);
        drive(&mut w, |idx, dt| match idx {
            0 => rig(sweep(dt), 32767, 32767, 0, -32768, None),
            // the wheel swings the whole time (hand on the wheel) and the pedal is pressed a bit less than the swing
            _ => rig(if (dt * 3.0).sin() > 0.0 { 20000 } else { -20000 }, if (1.5..3.5).contains(&dt) { 12000 } else { 32767 }, 32767, 0, -32768, None),
        });
        let p = w.into_profile();
        assert_eq!(p.axes[&AxisRole::Steering].device.guid, "wheel");
        let thr = &p.axes[&AxisRole::Throttle];
        assert_eq!((thr.device.guid.as_str(), thr.axis), ("moza", 0));
    }

    #[test]
    fn a_single_control_can_be_remapped_without_touching_the_rest() {
        let mut existing = Profile::default();
        existing.axes.insert(
            AxisRole::Steering,
            AxisBinding { device: key("wheel"), axis: 0, min: -9000, max: 9000, deadzone: 0.0, gamma: 1.0, invert: false, center: Some(10) },
        );
        existing.axes.insert(
            AxisRole::Throttle,
            AxisBinding { device: key("moza"), axis: 0, min: 0, max: 100, deadzone: 0.0, gamma: 1.0, invert: false, center: None },
        );
        let mut w = Wizard::axes(&[AxisRole::Throttle], Some(existing)).with_settle(3.0);
        // the pedal only moves after the longer settle time
        drive(&mut w, |_, dt| rig(0, if (3.5..5.5).contains(&dt) { -32768 } else { 32767 }, 32767, 0, -32768, None));
        let p = w.into_profile();
        assert_eq!(p.axes[&AxisRole::Steering].center, Some(10), "other controls are kept");
        let thr = &p.axes[&AxisRole::Throttle];
        assert_eq!((thr.device.guid.as_str(), thr.axis, thr.min, thr.max), ("moza", 0, 32767, -32768));
    }

    #[test]
    fn paddles_are_paddles() {
        let mut existing = Profile::default();
        // a rim button on 13 as B from before: the paddle taught on 13 takes it
        existing.buttons.push(ButtonBinding { device: key("wheel"), button: 13, to: PadButton::B });
        let mut w = Wizard::paddles(Some(existing));
        drive(&mut w, |idx, dt| rig(0, 32767, 32767, 0, -32768, (dt > 1.5).then_some(if idx == 0 { 13 } else { 12 })));
        let p = w.into_profile();
        let find = |up: bool| p.paddles.iter().find(|b| b.up == up).map(|b| b.button);
        assert_eq!((find(true), find(false)), (Some(13), Some(12)));
        assert!(p.buttons.is_empty(), "a paddle is no pad button");
    }

    #[test]
    fn a_quick_hand_is_not_lost() {
        // onepunchdoge's report: shifting to the next gear during the pause after the prompt left that gear's button
        // down from the start of its step, and it never registered
        let mut w = Wizard::shifter(None);
        let mut t = 0.0;
        while w.progress().0 < 3 && t < 60.0 {
            let idx = w.progress().0;
            let mut buttons = vec![false; 32];
            // the hand is always already in the gear asked for, the moment it is asked (1st only after a moment)
            if idx > 0 || w.run.as_ref().and_then(|r| r.started).is_some_and(|st| t - st > 0.3) {
                buttons[12 + idx] = true;
            }
            w.feed(t, &[snap("w", vec![0; 6], buttons)]);
            t += 0.02;
        }
        let p = w.profile();
        let find = |g: i8| p.shifter.iter().find(|b| b.gear == g).map(|b| b.button);
        assert_eq!((find(1), find(2), find(3)), (Some(12), Some(13), Some(14)));
    }

    #[test]
    fn the_shifter_is_taught_gear_by_gear() {
        // a 6-speed H on buttons 20..=25, R on 26, the mode button 8: the shifter stays in each gear until the
        // next prompt, so the last gear's button is still down when the next is measured
        let mut w = Wizard::shifter(None);
        let mut skipped_seventh = false;
        let mut t = 0.0;
        while !w.finished() && t < 200.0 {
            let (idx, _) = w.progress();
            let mut buttons = vec![false; 32];
            let held = match hshifter::TEACH_ORDER.get(idx) {
                Some(1..=6) => Some(20 + idx),
                Some(7) => {
                    if !skipped_seventh {
                        skipped_seventh = true;
                        w.skip();
                    }
                    None
                }
                Some(_) => Some(26),
                None => Some(8),
            };
            // the previous gear stays down until the prompt has settled (as a hand would be slow)
            if (1..=5).contains(&idx) {
                buttons[20 + idx - 1] = true;
            }
            if let (Some(b), Some(st)) = (held, w.run.as_ref().and_then(|r| r.started)) {
                if t - st > 0.5 {
                    if (1..=5).contains(&idx) {
                        buttons[20 + idx - 1] = false;
                    }
                    buttons[b] = true;
                }
            }
            w.feed(t, &[snap("w", vec![0; 6], buttons)]);
            t += 0.02;
        }
        let p = w.into_profile();
        let find = |g: i8| p.shifter.iter().find(|b| b.gear == g).map(|b| b.button);
        assert_eq!((1..=6).map(find).collect::<Vec<_>>(), (20..=25).map(Some).collect::<Vec<_>>());
        assert_eq!(find(7), None);
        assert_eq!(find(hshifter::REVERSE), Some(26));
        assert_eq!(find(hshifter::MODE_BUTTON), Some(8));
    }

    #[test]
    fn wheel_hotkeys_take_one_button_each() {
        let mut w = Wizard::with_steps([hotkey::WHEEL, hotkey::SPEED_MODE, hotkey::LIMIT_UP, hotkey::LIMIT_DOWN].map(Kind::Hotkey).to_vec());
        let mut t = 0.0;
        let mut skipped = false;
        while !w.finished() && t < 60.0 {
            let (idx, _) = w.progress();
            let mut buttons = vec![false; 40];
            if idx == 2 && !skipped {
                skipped = true;
                w.skip();
                continue;
            }
            if w.run.as_ref().and_then(|r| r.started).is_some_and(|st| t - st > 0.3) {
                buttons[30 + idx] = true;
            }
            w.feed(t, &[snap("w", vec![0; 6], buttons)]);
            t += 0.02;
        }
        let p = w.into_profile();
        let of = |what: u8| p.hotkeys.iter().find(|h| h.what == what).map(|h| h.button);
        assert_eq!(of(hotkey::WHEEL), Some(30));
        assert_eq!(of(hotkey::SPEED_MODE), Some(31));
        assert_eq!(of(hotkey::LIMIT_UP), None);
        assert_eq!(of(hotkey::LIMIT_DOWN), Some(33));
    }

    #[test]
    fn skip_moves_on() {
        let mut w = Wizard::with_steps(vec![Kind::Pedal(AxisRole::Throttle), Kind::Pedal(AxisRole::Brake)]);
        w.skip();
        assert_eq!(w.progress(), (1, 2));
        w.skip();
        assert!(w.finished());
    }

    #[test]
    fn the_button_that_started_it_works_once_let_go() {
        // A (button 0) still held from choosing the row, let go, then pressed on purpose
        let mut w = Wizard::one(None, Slot::Pad(PadButton::A));
        let mut t = 0.0;
        while t < 6.0 && !w.finished() {
            let down = t < 1.2 || (3.0..3.2).contains(&t);
            w.feed(t, &[snap("rim", vec![], vec![down, false])]);
            assert!(t > 2.9 || !w.finished(), "letting go is not a press");
            t += 0.02;
        }
        assert!(w.finished() && w.changed());
        assert_eq!(w.into_profile().buttons[0].button, 0);
        // even when it is held long past the wait
        let mut w = Wizard::one(None, Slot::Pad(PadButton::A));
        let mut t = 0.0;
        while t < 9.0 && !w.finished() {
            w.feed(t, &[snap("rim", vec![], vec![t < 5.0 || t > 7.0])]);
            t += 0.02;
        }
        assert!(w.changed() && t > 6.9);
    }

    #[test]
    fn a_skipped_control_keeps_its_old_button() {
        let mut p = Profile::default();
        p.shifter.push(GearButton { device: key("s"), button: 3, gear: 3 });
        p.shifter.push(GearButton { device: key("s"), button: 4, gear: 4 });
        let mut w = Wizard::one(Some(p.clone()), Slot::Gear(3));
        w.feed(0.0, &[snap("s", vec![], vec![false; 8])]);
        w.skip();
        assert!(!w.changed());
        assert_eq!(w.into_profile(), p);
        let mut w = Wizard::one(Some(p), Slot::Gear(3));
        for i in 0..100 {
            let mut b = vec![false; 8];
            b[6] = i > 60;
            w.feed(f64::from(i) * 0.02, &[snap("s", vec![], b)]);
        }
        let p = w.into_profile();
        assert_eq!(p.shifter.iter().filter(|b| b.gear == 3).map(|b| b.button).collect::<Vec<_>>(), [6]);
        assert_eq!(p.shifter.len(), 2, "the other gears stay");
    }
}
