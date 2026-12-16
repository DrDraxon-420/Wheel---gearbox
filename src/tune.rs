//! The in-game tuning menu's model: pages of settings, a selection, and what each navigation does. Drawing and input
//! belong to the overlay and the device thread; this part is plain and tested.

use crate::profile::{AxisRole, Profile, Settings};

/// A button press in the menu.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Nav {
    Up,
    Down,
    Left,
    Right,
    /// Toggle a switch, or step a value up.
    Select,
}

enum Kind {
    /// A section title inside a page (not selectable).
    Header,
    /// A number with a unit, stepped by `step` within `min..=max`.
    Number { get: fn(&Settings) -> u32, set: fn(&mut Settings, u32), min: u32, max: u32, step: u32, unit: &'static str, zero: Option<&'static str> },
    Switch { get: fn(&Settings) -> bool, set: fn(&mut Settings, bool) },
    Choice { get: fn(&Settings) -> u32, set: fn(&mut Settings, u32), options: &'static [&'static str] },
    /// A control's direction (in the profile's bindings, not the settings).
    Invert(AxisRole),
    /// Starts something the device thread runs (setup steps).
    Action(Action),
    /// The car you are in (0.17.1): its name as a section title, and its own settings (kept in the profile per car).
    CarHeader,
    CarForce,
    CarRatio,
}

/// What a menu row asks the device thread to do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    SetupAll,
    SetupSteering,
    SetupPedals,
    SetupPaddles,
    SetupButtons,
}

struct Item {
    label: &'static str,
    help: &'static str,
    kind: Kind,
}

macro_rules! num {
    ($label:expr, $help:expr, $f:ident, $min:expr, $max:expr, $step:expr, $unit:expr) => {
        Item { label: $label, help: $help, kind: Kind::Number { get: |s| s.$f, set: |s, v| s.$f = v, min: $min, max: $max, step: $step, unit: $unit, zero: None } }
    };
    ($label:expr, $help:expr, $f:ident, $min:expr, $max:expr, $step:expr, $unit:expr, $zero:expr) => {
        Item { label: $label, help: $help, kind: Kind::Number { get: |s| s.$f, set: |s, v| s.$f = v, min: $min, max: $max, step: $step, unit: $unit, zero: Some($zero) } }
    };
}
macro_rules! switch {
    ($label:expr, $help:expr, $f:ident) => {
        Item { label: $label, help: $help, kind: Kind::Switch { get: |s| s.$f, set: |s, v| s.$f = v } }
    };
}
fn header(label: &'static str) -> Item {
    Item { label, help: "", kind: Kind::Header }
}
fn action(label: &'static str, help: &'static str, a: Action) -> Item {
    Item { label, help, kind: Kind::Action(a) }
}
fn invert(label: &'static str, role: AxisRole) -> Item {
    Item { label, help: "Flips this control's direction (for a wheel or pedal that reads backwards). Not set up yet: run its setup above.", kind: Kind::Invert(role) }
}

/// The controller buttons the gearbox can use (Manual 6's names).
pub const PAD_BUTTONS: &[&str] = &["A", "B", "X", "Y", "LB", "RB", "LS", "RS", "UP", "DOWN", "LEFT", "RIGHT", "VIEW"];
const CLUTCH_BUTTONS: &[&str] = &["off", "A", "B", "X", "Y", "LB", "RB", "LS", "RS", "UP", "DOWN", "LEFT", "RIGHT", "VIEW"];

fn button_index(name: &str) -> u32 {
    PAD_BUTTONS.iter().position(|b| b.eq_ignore_ascii_case(name.trim())).unwrap_or(0) as u32
}

fn clutch_index(name: &str) -> u32 {
    CLUTCH_BUTTONS.iter().position(|b| b.eq_ignore_ascii_case(name.trim())).unwrap_or(0) as u32
}

/// The menu and gauge colour themes, all 80s synth (the overlay draws them in this order).
pub const THEMES: &[&str] = &["Vice dusk", "Outrun", "Miami nights", "Laser grid", "Sunset strip"];

/// The page the connected devices are listed on (below its items).
const DEVICES_PAGE: usize = 2;

fn pages() -> [(&'static str, Vec<Item>); 5] {
    [
        (
            "Force feedback",
            vec![
                header("Overall"),
                switch!("Force feedback", "All forces on the wheel on or off.", ffb),
                num!("Strength", "Overall force. Watch the bar below: red means it is clipping.", ffb_strength, 0, 100, 5, "%"),
                switch!("Reverse force direction", "Flips which way the force feedback pushes (not the steering): for a wheel that pushes away from centre. Same switch as on the Controls page.", ffb_flip),
                Item { label: "This car", help: "", kind: Kind::CarHeader },
                Item {
                    label: "Force in this car",
                    help: "This car's force, as a share of Strength: kept for this car only (a heavy truck up, a light drift car down). 100% = the same as every car.",
                    kind: Kind::CarForce,
                },
                Item {
                    label: "Steering ratio in this car",
                    help: "With 1:1 steering: this car's own ratio, kept for this car only. Left to the end: the Steering page's ratio.",
                    kind: Kind::CarRatio,
                },
                header("Tyres"),
                switch!("Tyres from the game", "On: the steering force follows the front tyres' own slip and ground contact, read from the game (after checking it agrees with the car's movement). Off: worked out from the car's movement only.", ffb_game_tyres),
                num!("Front tyre force", "The weight of the front tyres: pushes back in corners, pulls into the counter-steer.", ffb_cornering, 0, 200, 10, "%"),
                num!("Grip loss", "How light the wheel goes when the front tyres slide (understeer).", ffb_slide, 0, 200, 10, "%"),
                num!("Prediction", "Runs the force ahead of the game's readings (one a frame). Lower it if the wheel gets nervous.", ffb_lead, 0, 200, 10, "%", "off"),
                header("Body"),
                num!("Load from dive", "Braking dives the nose and loads the front tyres: heavier. Accelerating lifts it: lighter.", ffb_load, 0, 200, 10, "%", "off"),
                num!("Weight from roll", "Body roll adds weight as a corner loads up.", ffb_roll, 0, 200, 10, "%", "off"),
                num!("Suspension kicks", "The body's quick movements (bumps, kerbs, landings) as kicks through the wheel.", ffb_suspension, 0, 200, 10, "%", "off"),
                header("Response"),
                Item {
                    label: "Response curve",
                    help: "Linear is raw. Gamma and boosted give more force early on.",
                    kind: Kind::Choice { get: |s| s.ffb_curve, set: |s, v| s.ffb_curve = v, options: &["linear", "gamma", "boosted"] },
                },
                num!("Curve amount", "How strong the curve is.", ffb_curve_amount, 10, 300, 10, "%"),
                num!("Anti-deadzone", "The smallest force the wheel is given, for wheels that ignore weak forces.", ffb_antideadzone, 0, 30, 1, "%", "off"),
                num!("Smoothing", "Averages the tyre force over this many readings. Raw is quickest.", ffb_smoothing, 0, 10, 1, " readings", "raw"),
                num!("Rate limit", "Caps how fast the force may change. Off is quickest.", ffb_rate_limit, 0, 100, 5, "%/0.1s", "off"),
                header("Wheel feel"),
                num!("Damper standing", "Resistance to turning when parked. It slows the wheel down: keep it low.", ffb_damper, 0, 100, 5, "%", "off"),
                num!("Damper at speed", "Resistance to turning while driving. 0 is the quickest wheel.", ffb_damper_min, 0, 100, 5, "%", "off"),
                num!("Centre spring", "A plain spring to the centre, on top of the tyre force.", ffb_centering, 0, 200, 5, "%", "off"),
                header("Effects"),
                num!("Road and engine", "Road texture and engine vibration.", ffb_road, 0, 200, 10, "%", "off"),
                num!("Bumps and knocks", "Kerbs, landings and hits.", ffb_bumps, 0, 200, 10, "%", "off"),
                num!("Lock-up and wheelspin", "A judder when a front tyre locks under braking, a lighter one when a driven front tyre spins. Read from the game's wheels; the rear tyres are not felt.", ffb_slip_feel, 0, 200, 10, "%", "off"),
            ],
        ),
        (
            "Steering",
            vec![
                header("Input"),
                switch!("Direct inputs", "The wheel and pedals drive the car directly (F7). Off: through the pad.", direct_inputs),
                switch!("Raw steering", "The game's own steering (its countersteer) is taken out: the car steers exactly as the wheel. Needs direct inputs.", raw_steering),
                switch!("Brake via pad only", "The brake pedal goes through the pad's trigger instead of directly.", direct_brake_pad_only),
                header("Lock and rotation"),
                num!("Wheel rotation", "Set this to the rotation in your wheel's software (Pit House, G HUB, Fanalab, Thrustmaster panel), lock to lock.", wheel_rotation, 180, 1440, 30, " deg"),
                switch!("1:1 steering", "The rim turns the front wheels by the car's own ratio instead of full rim = full lock.", steer_one_to_one),
                num!("Steering ratio", "With 1:1: how many degrees you turn the rim per degree the front wheels turn.", steer_ratio, 4, 20, 1, ":1"),
                switch!("Soft lock", "With 1:1: a wall of force where the car's steering lock ends.", soft_lock),
                Item {
                    label: "Sensitivity",
                    help: "Without 1:1: scales the steering.",
                    kind: Kind::Number {
                        get: |s| (s.steering_gain * 100.0).round() as u32,
                        set: |s, v| s.steering_gain = v as f32 / 100.0,
                        min: 50,
                        max: 200,
                        step: 5,
                        unit: "%",
                        zero: None,
                    },
                },
            ],
        ),
        (
            "Controls",
            vec![
                header("Set up (follow the banner at the top)"),
                action("Set up everything", "Steering, the pedals, the paddles: one after another. Space skips a step, F5 stops.", Action::SetupAll),
                action("Set up steering", "Turn the wheel fully left, then fully right.", Action::SetupSteering),
                action("Set up pedals", "Throttle, brake, clutch, handbrake: press each fully and let go (Space skips one you do not have).", Action::SetupPedals),
                action("Set up paddles", "Pull the shift-up paddle, then the shift-down paddle.", Action::SetupPaddles),
                action("Set up rim buttons", "Press the rim buttons for A, B, X, Y, the shoulders, Start and View, the D-pad (Space skips).", Action::SetupButtons),
                header("Directions"),
                invert("Invert steering", AxisRole::Steering),
                invert("Invert throttle", AxisRole::Throttle),
                invert("Invert brake", AxisRole::Brake),
                invert("Invert clutch", AxisRole::Clutch),
                invert("Invert handbrake", AxisRole::Handbrake),
                switch!("Reverse force direction", "Flips which way the force feedback pushes, not the steering: for a wheel that pushes away from centre. Same switch as on the Force feedback page.", ffb_flip),
                header("Connected devices"),
            ],
        ),
        (
            "Gearbox & display",
            vec![
                header("Gearbox"),
                switch!("Paddles shift directly", "Paddles shift the gearbox themselves (else they act as pad buttons).", paddles_direct),
                switch!("Start in manual", "The gearbox starts in manual (F3, or both shift buttons together, switch).", start_manual),
                Item {
                    label: "Clutch bite point",
                    help: "How far the clutch pedal goes down before the clutch opens.",
                    kind: Kind::Number {
                        get: |s| (s.clutch_threshold * 100.0).round() as u32,
                        set: |s, v| s.clutch_threshold = v as f32 / 100.0,
                        min: 10,
                        max: 90,
                        step: 5,
                        unit: "%",
                        zero: None,
                    },
                },
                header("Controller"),
                Item {
                    label: "Pad: shift up",
                    help: "Controller button that shifts up (a tap; held, the game gets the button). Both shift buttons together switch manual.",
                    kind: Kind::Choice { get: |s| button_index(&s.pad_shift_up), set: |s, v| s.pad_shift_up = PAD_BUTTONS[v as usize].into(), options: PAD_BUTTONS },
                },
                Item {
                    label: "Pad: shift down",
                    help: "Controller button that shifts down (a tap; held, the game gets the button).",
                    kind: Kind::Choice { get: |s| button_index(&s.pad_shift_down), set: |s, v| s.pad_shift_down = PAD_BUTTONS[v as usize].into(), options: PAD_BUTTONS },
                },
                Item {
                    label: "Pad: clutch",
                    help: "Controller button held for the clutch in manual (off: none).",
                    kind: Kind::Choice { get: |s| clutch_index(&s.pad_clutch), set: |s, v| s.pad_clutch = CLUTCH_BUTTONS[v as usize].into(), options: CLUTCH_BUTTONS },
                },
                header("Display"),
                Item {
                    label: "Menu theme",
                    help: "Colours for this menu and the gauge. Vice dusk: purple and hot pink. Outrun: midnight blue and cyan. Miami nights: teal and flamingo. Laser grid: black, violet and acid green. Sunset strip: plum and gold.",
                    kind: Kind::Choice { get: |s| s.theme.min(THEMES.len() as u32 - 1), set: |s, v| s.theme = v, options: THEMES },
                },
                switch!("Gauge overlay", "Gear, rpm and speed (F2).", overlay),
                Item {
                    label: "Gauge position",
                    help: "Where the gauge sits on the screen.",
                    kind: Kind::Choice { get: |s| s.gauge_pos, set: |s, v| s.gauge_pos = v, options: &["bottom right", "bottom centre", "bottom left", "top right", "top left"] },
                },
                num!("Gauge size", "How big the gauge is.", gauge_size, 50, 200, 10, "%"),
                switch!("Speed in km/h", "Else mph.", speed_kmh),
                header("On foot"),
                switch!("Walk with pedals", "On foot: gas walks forward, brake or clutch walks back.", foot_pedals_walk),
                switch!("Turn with wheel", "On foot: the wheel turns you.", foot_wheel_turns),
            ],
        ),
        (
            "Experiments",
            vec![
                header("Insane"),
                switch!("Insane reverse", "The brake pedal throws the car into reverse at any speed. On purpose.", insane_reverse),
                header("Research (writes to the log only)"),
                switch!("Map the wheel objects", "40 s of driving (corners both ways, kerbs left and right, a launch, a hard stop): logs what each field of the wheels follows, to find the suspension. Reads only; send the log.", map_wheels),
            ],
        ),
    ]
}

/// One row of the menu, ready to draw.
#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    pub label: String,
    pub value: String,
    /// For numbers: where the value sits between its limits, 0..1 (a slider).
    pub fill: Option<f32>,
    /// For switches: on or off.
    pub switch: Option<bool>,
    pub selected: bool,
    /// A section title.
    pub header: bool,
    /// Information only (a connected device).
    pub info: bool,
    /// An action (drawn as a button).
    pub action: bool,
}

/// What the overlay draws for the open menu.
#[derive(Clone, Debug, PartialEq)]
pub struct View {
    pub pages: Vec<&'static str>,
    pub page: usize,
    /// The page tabs are selected (left/right turn pages).
    pub on_tabs: bool,
    /// The rows that fit, from the first shown.
    pub rows: Vec<Row>,
    pub more_above: bool,
    pub more_below: bool,
    /// What the selected row does.
    pub help: String,
}

/// Rows shown at once (the rest scroll).
pub const VISIBLE: usize = 15;

/// What a press did: a setting changed (save it), and/or an action to start.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Outcome {
    pub changed: bool,
    pub action: Option<Action>,
}

/// Where the menu is: a page, and either its tabs or one of its items (headers are skipped).
#[derive(Clone, Debug, Default)]
pub struct Menu {
    pub open: bool,
    page: usize,
    /// None: the tabs.
    sel: Option<usize>,
    /// The first row shown (scrolling).
    top: usize,
    /// Connected devices, listed on the Controls page.
    devices: Vec<String>,
    /// The car's steering lock now (degrees), for the steering ratio's explanation.
    lock_deg: f32,
    /// The car you are in: its model hash (0 none) and name.
    car: u32,
}

fn selectable(k: &Kind) -> bool {
    !matches!(k, Kind::Header | Kind::CarHeader)
}

/// "This car" rows' limits.
const CAR_FORCE: (u32, u32, u32) = (25, 200, 5);
const CAR_RATIO: (u32, u32) = (4, 20);

impl Menu {
    pub fn toggle(&mut self) {
        self.open = !self.open;
    }

    pub fn set_devices(&mut self, names: Vec<String>) {
        self.devices = names;
    }

    pub fn set_lock(&mut self, deg: f32) {
        self.lock_deg = deg;
    }

    /// The car you are in, by its model hash (0 when on foot or not known).
    pub fn set_car(&mut self, hash: u32) {
        self.car = hash;
    }

    /// Applies a press. Returns what changed.
    pub fn nav(&mut self, p: &mut Profile, n: Nav) -> Outcome {
        let pages = pages();
        let items = &pages[self.page].1;
        let order: Vec<usize> = (0..items.len()).filter(|&i| selectable(&items[i].kind)).collect();
        let pos = self.sel.and_then(|s| order.iter().position(|&i| i == s));
        match n {
            Nav::Up => {
                self.sel = match pos {
                    None => order.last().copied(),
                    Some(0) => None,
                    Some(k) => Some(order[k - 1]),
                };
                Outcome::default()
            }
            Nav::Down => {
                self.sel = match pos {
                    None => order.first().copied(),
                    Some(k) if k + 1 >= order.len() => None,
                    Some(k) => Some(order[k + 1]),
                };
                Outcome::default()
            }
            Nav::Left | Nav::Right | Nav::Select if self.sel.is_none() => {
                let k = pages.len();
                self.page = if n == Nav::Left { (self.page + k - 1) % k } else { (self.page + 1) % k };
                self.top = 0;
                Outcome::default()
            }
            _ => {
                let Some(i) = self.sel else { return Outcome::default() };
                let dir: i64 = if n == Nav::Left { -1 } else { 1 };
                if matches!(items[i].kind, Kind::CarForce | Kind::CarRatio) {
                    let (car, name) = (self.car, crate::cars::label(self.car));
                    if car == 0 {
                        return Outcome::default();
                    }
                    let before = p.car(car);
                    let global = p.settings.steer_ratio;
                    let force = matches!(items[i].kind, Kind::CarForce);
                    p.set_car(car, &name, |c| {
                        if force {
                            let (lo, hi, step) = CAR_FORCE;
                            c.force = (i64::from(c.force) + dir * i64::from(step)).clamp(i64::from(lo), i64::from(hi)) as u32;
                        } else {
                            let (lo, hi) = CAR_RATIO;
                            let from = if c.steer_ratio == 0 { global } else { c.steer_ratio };
                            let v = i64::from(from) + dir;
                            // left from "as all cars" stays there; below the lowest ratio goes back to it
                            c.steer_ratio = if (c.steer_ratio == 0 && dir < 0) || v < i64::from(lo) { 0 } else { v.min(i64::from(hi)) as u32 };
                        }
                    });
                    return Outcome { changed: p.car(car) != before, action: None };
                }
                let s = &mut p.settings;
                match &items[i].kind {
                    Kind::Header | Kind::CarHeader | Kind::CarForce | Kind::CarRatio => Outcome::default(),
                    Kind::Number { get, set, min, max, step, .. } => {
                        let v = i64::from(get(s)) + dir * i64::from(*step);
                        let v = v.clamp(i64::from(*min), i64::from(*max)) as u32;
                        let changed = v != get(s);
                        set(s, v);
                        Outcome { changed, action: None }
                    }
                    Kind::Switch { get, set } => {
                        let v = !get(s);
                        set(s, v);
                        Outcome { changed: true, action: None }
                    }
                    Kind::Choice { get, set, options } => {
                        let k = options.len() as i64;
                        set(s, ((i64::from(get(s)) + dir).rem_euclid(k)) as u32);
                        Outcome { changed: true, action: None }
                    }
                    Kind::Invert(role) => match p.axes.get_mut(role) {
                        Some(b) => {
                            b.invert = !b.invert;
                            Outcome { changed: true, action: None }
                        }
                        None => Outcome::default(),
                    },
                    Kind::Action(a) => Outcome { changed: false, action: (n == Nav::Select).then_some(*a) },
                }
            }
        }
    }

    /// The menu as it should be drawn now.
    pub fn view(&mut self, p: &Profile) -> View {
        let pages = pages();
        let items = &pages[self.page].1;
        let s = &p.settings;
        let mut rows: Vec<Row> = items
            .iter()
            .enumerate()
            .map(|(i, item)| {
                let mut row = Row { label: item.label.to_string(), value: String::new(), fill: None, switch: None, selected: self.sel == Some(i), header: false, info: false, action: false };
                match &item.kind {
                    Kind::Header => row.header = true,
                    Kind::Number { get, unit, zero, min, max, .. } => {
                        let v = get(s);
                        row.value = match zero {
                            Some(z) if v == 0 => (*z).to_string(),
                            _ => format!("{v}{unit}"),
                        };
                        row.fill = Some(((v.saturating_sub(*min)) as f32 / (max - min).max(1) as f32).clamp(0.0, 1.0));
                    }
                    Kind::Switch { get, .. } => {
                        row.value = if get(s) { "on" } else { "off" }.to_string();
                        row.switch = Some(get(s));
                    }
                    Kind::Choice { get, options, .. } => row.value = options.get(get(s) as usize).copied().unwrap_or("?").to_string(),
                    Kind::Invert(role) => match p.axes.get(role) {
                        Some(b) => {
                            row.value = if b.invert { "inverted" } else { "normal" }.to_string();
                            row.switch = Some(b.invert);
                        }
                        None => {
                            row.value = "not set up".to_string();
                            row.info = true;
                        }
                    },
                    Kind::Action(_) => {
                        row.value = "start".to_string();
                        row.action = true;
                    }
                    Kind::CarHeader => {
                        row.header = true;
                        row.label = if self.car == 0 { "This car (not in one)".to_string() } else { format!("This car: {}", crate::cars::label(self.car)) };
                    }
                    Kind::CarForce | Kind::CarRatio if self.car == 0 => {
                        row.value = "in a car".to_string();
                        row.info = true;
                    }
                    Kind::CarForce => {
                        let (lo, hi, _) = CAR_FORCE;
                        let v = p.car(self.car).force;
                        row.value = format!("{v}%");
                        row.fill = Some(((v - lo) as f32 / (hi - lo) as f32).clamp(0.0, 1.0));
                    }
                    Kind::CarRatio => {
                        let v = p.car(self.car).steer_ratio;
                        let (lo, hi) = CAR_RATIO;
                        row.value = if v == 0 { format!("as all cars ({}:1)", s.steer_ratio) } else { format!("{v}:1") };
                        row.fill = Some(((if v == 0 { s.steer_ratio } else { v }).saturating_sub(lo) as f32 / (hi - lo) as f32).clamp(0.0, 1.0));
                    }
                }
                row
            })
            .collect();
        if self.page == DEVICES_PAGE {
            if self.devices.is_empty() {
                rows.push(Row { label: "none".into(), value: String::new(), fill: None, switch: None, selected: false, header: false, info: true, action: false });
            }
            for d in &self.devices {
                rows.push(Row { label: d.clone(), value: "connected".into(), fill: None, switch: None, selected: false, header: false, info: true, action: false });
            }
        }
        // Scroll so the selection shows, with a header kept above it when there is room.
        let sel = self.sel.unwrap_or(0);
        if self.sel.is_none() {
            self.top = 0;
        } else if sel < self.top + 1 {
            self.top = sel.saturating_sub(1);
        } else if sel >= self.top + VISIBLE - 1 {
            self.top = (sel + 2).saturating_sub(VISIBLE).min(rows.len().saturating_sub(VISIBLE));
        }
        self.top = self.top.min(rows.len().saturating_sub(VISIBLE));
        let more_above = self.top > 0;
        let more_below = self.top + VISIBLE < rows.len();
        let shown = rows.into_iter().skip(self.top).take(VISIBLE).collect();
        let help = match self.sel {
            None => "Left / right: change page.   Down: into the page.".to_string(),
            Some(i) if items[i].label == "Steering ratio" && self.lock_deg > 0.0 => {
                let each = self.lock_deg * s.steer_ratio as f32;
                format!(
                    "{} This car: {:.0} deg lock x {} = the soft lock at {:.0} deg each way ({:.0} lock to lock{}). Lower is quicker steering.",
                    items[i].help,
                    self.lock_deg,
                    s.steer_ratio,
                    each,
                    each * 2.0,
                    if each * 2.0 > s.wheel_rotation as f32 { "; more than your wheel turns, so lower the ratio or raise Wheel rotation" } else { "" }
                )
            }
            Some(i) => items[i].help.to_string(),
        };
        View { pages: pages.iter().map(|p| p.0).collect(), page: self.page, on_tabs: self.sel.is_none(), rows: shown, more_above, more_below, help }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::profile::{AxisBinding, DeviceKey};

    fn value(m: &mut Menu, p: &Profile, label: &str) -> String {
        m.view(p).rows.iter().find(|r| r.label == label).map(|r| r.value.clone()).unwrap_or_default()
    }

    fn go_to(m: &mut Menu, p: &mut Profile, page: usize, label: &str) {
        while m.view(p).page != page {
            m.nav(p, Nav::Right);
        }
        for _ in 0..60 {
            if m.view(p).rows.iter().any(|r| r.selected && r.label == label) {
                return;
            }
            m.nav(p, Nav::Down);
        }
        panic!("{label} not reached");
    }

    #[test]
    fn navigating_changes_settings_within_their_limits() {
        let mut p = Profile::default();
        let mut m = Menu::default();
        m.nav(&mut p, Nav::Down); // skips the header to the first switch
        assert!(m.nav(&mut p, Nav::Select).changed);
        assert!(!p.settings.ffb);
        go_to(&mut m, &mut p, 0, "Strength");
        assert!(m.nav(&mut p, Nav::Right).changed);
        assert_eq!(p.settings.ffb_strength, 55);
        for _ in 0..20 {
            m.nav(&mut p, Nav::Right);
        }
        assert_eq!(p.settings.ffb_strength, 100);
        assert!(!m.nav(&mut p, Nav::Right).changed, "at the limit nothing changes");
    }

    #[test]
    fn headers_are_never_selected_and_up_from_tabs_wraps() {
        let mut p = Profile::default();
        let mut m = Menu::default();
        for _ in 0..40 {
            m.nav(&mut p, Nav::Down);
            assert!(!m.view(&p).rows.iter().any(|r| r.header && r.selected));
        }
        let mut m = Menu::default();
        m.nav(&mut p, Nav::Up);
        let v = m.view(&p);
        assert!(v.rows.last().is_some_and(|r| r.selected), "up from the tabs goes to the last row");
        assert!(v.more_above, "a long page scrolls");
    }

    #[test]
    fn the_selection_always_shows() {
        let mut p = Profile::default();
        let mut m = Menu::default();
        for _ in 0..30 {
            m.nav(&mut p, Nav::Down);
            let v = m.view(&p);
            assert!(v.on_tabs || v.rows.iter().any(|r| r.selected));
            assert!(v.rows.len() <= VISIBLE);
        }
    }

    #[test]
    fn choices_cycle_and_values_read_well() {
        let mut p = Profile::default();
        let mut m = Menu::default();
        go_to(&mut m, &mut p, 0, "Response curve");
        assert_eq!(value(&mut m, &p, "Response curve"), "linear");
        m.nav(&mut p, Nav::Left);
        assert_eq!(value(&mut m, &p, "Response curve"), "boosted");
        go_to(&mut m, &mut p, 0, "Smoothing");
        assert_eq!(value(&mut m, &p, "Smoothing"), "raw");
        assert!(!m.view(&p).help.is_empty());
    }

    #[test]
    fn inverting_needs_a_binding_and_flips_it() {
        let mut p = Profile::default();
        let mut m = Menu::default();
        go_to(&mut m, &mut p, DEVICES_PAGE, "Invert brake");
        assert_eq!(value(&mut m, &p, "Invert brake"), "not set up");
        assert!(!m.nav(&mut p, Nav::Select).changed);
        p.axes.insert(
            AxisRole::Brake,
            AxisBinding { device: DeviceKey { guid: "d".into(), index: 0 }, axis: 2, min: 0, max: 100, deadzone: 0.0, gamma: 1.0, invert: false, center: None },
        );
        assert!(m.nav(&mut p, Nav::Select).changed);
        assert!(p.axes[&AxisRole::Brake].invert);
        assert_eq!(value(&mut m, &p, "Invert brake"), "inverted");
    }

    #[test]
    fn setup_rows_start_actions_and_devices_are_listed() {
        let mut p = Profile::default();
        let mut m = Menu::default();
        m.set_devices(vec!["Gudsen R3".into()]);
        go_to(&mut m, &mut p, DEVICES_PAGE, "Set up pedals");
        assert_eq!(m.nav(&mut p, Nav::Select).action, Some(Action::SetupPedals));
        assert_eq!(m.nav(&mut p, Nav::Right).action, None, "only A starts an action");
        for _ in 0..20 {
            m.nav(&mut p, Nav::Down);
        }
        let mut all = Vec::new();
        m.sel = Some(0);
        m.top = 0;
        for _ in 0..30 {
            all.extend(m.view(&p).rows.into_iter().map(|r| r.label));
            m.nav(&mut p, Nav::Down);
        }
        assert!(all.iter().any(|l| l == "Gudsen R3"));
    }

    #[test]
    fn pad_buttons_cycle_by_name() {
        let mut p = Profile::default();
        let mut m = Menu::default();
        go_to(&mut m, &mut p, 3, "Pad: shift up");
        assert_eq!(value(&mut m, &p, "Pad: shift up"), "B");
        m.nav(&mut p, Nav::Right);
        assert_eq!(p.settings.pad_shift_up, "X");
        assert_eq!(clutch_index("lb"), 5);
        assert_eq!(clutch_index("off"), 0);
    }

    #[test]
    fn the_ratio_explains_itself_for_the_car() {
        let mut p = Profile::default();
        let mut m = Menu::default();
        m.set_lock(40.0);
        go_to(&mut m, &mut p, 1, "Steering ratio");
        let help = m.view(&p).help;
        assert!(help.contains("360 deg each way") && help.contains("720 lock to lock"), "{help}");
    }


    #[test]
    fn this_car_keeps_its_own_settings() {
        let mut p = Profile::default();
        let mut m = Menu::default();
        go_to(&mut m, &mut p, 0, "Force in this car");
        assert_eq!(value(&mut m, &p, "Force in this car"), "in a car");
        assert!(!m.nav(&mut p, Nav::Right).changed, "not in a car: nothing to change");
        let banshee = crate::cars::joaat("banshee");
        m.set_car(banshee);
        assert!(m.view(&p).rows.iter().any(|r| r.header && r.label == "This car: Bravado Banshee"));
        assert!(m.nav(&mut p, Nav::Right).changed);
        assert_eq!(p.car(banshee).force, 105);
        assert_eq!(p.cars[&banshee].name, "Bravado Banshee");
        assert_eq!(p.strength_and_ratio(banshee), (1.05, 9));
        m.nav(&mut p, Nav::Left);
        assert!(p.cars.is_empty(), "back on the defaults: forgotten");
        m.nav(&mut p, Nav::Down);
        assert_eq!(value(&mut m, &p, "Steering ratio in this car"), "as all cars (9:1)");
        m.nav(&mut p, Nav::Right);
        assert_eq!(p.car(banshee).steer_ratio, 10, "from the overall ratio, one up");
        m.nav(&mut p, Nav::Left);
        m.nav(&mut p, Nav::Left);
        assert_eq!(p.car(banshee).steer_ratio, 8);
        for _ in 0..10 {
            m.nav(&mut p, Nav::Left);
        }
        assert_eq!(p.car(banshee).steer_ratio, 0, "below 4:1 is back to the overall ratio");
        assert!(p.cars.is_empty());
        m.set_car(7);
        assert!(m.view(&p).rows.iter().any(|r| r.header && r.label == "This car: car 00000007"));
    }

    #[test]
    fn the_theme_cycles_through_the_five() {
        let mut p = Profile::default();
        let mut m = Menu::default();
        go_to(&mut m, &mut p, 3, "Menu theme");
        assert_eq!(value(&mut m, &p, "Menu theme"), "Vice dusk");
        m.nav(&mut p, Nav::Left);
        assert_eq!(value(&mut m, &p, "Menu theme"), "Sunset strip");
        m.nav(&mut p, Nav::Right);
        m.nav(&mut p, Nav::Right);
        assert_eq!((p.settings.theme, value(&mut m, &p, "Menu theme").as_str()), (1, "Outrun"));
    }

    #[test]
    fn every_item_has_help() {
        for (_, items) in pages() {
            for item in items {
                if !matches!(item.kind, Kind::Header | Kind::CarHeader) {
                    assert!(!item.help.is_empty(), "{}", item.label);
                }
            }
        }
    }
}
