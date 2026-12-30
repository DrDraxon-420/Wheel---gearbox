//! The menu's Controls page: every control in one grid, in groups, each set up on its own, and lit while it is pressed.

use crate::actions;
use crate::hshifter;
use crate::mapper::{self, DeviceSnapshot};
use crate::pad::PadButton;
use crate::profile::{hotkey, AxisRole, DeviceKey, Profile};
use crate::tune::{Action, Nav};
use crate::wizard::Slot;

pub const COLUMNS: usize = 5;

/// One place in the grid.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Place {
    /// A guided setup of several controls.
    Guided(&'static str, Action),
    Control(&'static str, Slot),
}

pub const GROUPS: &[(&str, &[Place])] = {
    use Place::{Control as C, Guided as G};
    &[
        ("Guided setup", &[
            G("Everything", Action::SetupAll),
            G("Steering", Action::SetupSteering),
            G("All pedals", Action::SetupPedals),
            G("All rim buttons", Action::SetupButtons),
            G("H-shifter gears", Action::SetupShifter),
        ]),
        ("Driving", &[
            C("Steering", Slot::Axis(AxisRole::Steering)),
            C("Throttle", Slot::Axis(AxisRole::Throttle)),
            C("Brake", Slot::Axis(AxisRole::Brake)),
            C("Clutch", Slot::Axis(AxisRole::Clutch)),
            C("Handbrake", Slot::Axis(AxisRole::Handbrake)),
        ]),
        ("Shifting", &[
            C("Paddle up", Slot::Paddle(true)),
            C("Paddle down", Slot::Paddle(false)),
            C("Reverse", Slot::Gear(hshifter::REVERSE)),
            C("1st", Slot::Gear(1)),
            C("2nd", Slot::Gear(2)),
            C("3rd", Slot::Gear(3)),
            C("4th", Slot::Gear(4)),
            C("5th", Slot::Gear(5)),
            C("6th", Slot::Gear(6)),
            C("7th", Slot::Gear(7)),
        ]),
        ("Controller buttons", &[
            C("A", Slot::Pad(PadButton::A)),
            C("B", Slot::Pad(PadButton::B)),
            C("X", Slot::Pad(PadButton::X)),
            C("Y", Slot::Pad(PadButton::Y)),
            C("Start", Slot::Pad(PadButton::Start)),
            C("LB", Slot::Pad(PadButton::LeftShoulder)),
            C("RB", Slot::Pad(PadButton::RightShoulder)),
            C("L3", Slot::Pad(PadButton::LeftThumb)),
            C("R3", Slot::Pad(PadButton::RightThumb)),
            C("Back", Slot::Pad(PadButton::Back)),
            C("D-pad up", Slot::Pad(PadButton::DpadUp)),
            C("D-pad down", Slot::Pad(PadButton::DpadDown)),
            C("D-pad left", Slot::Pad(PadButton::DpadLeft)),
            C("D-pad right", Slot::Pad(PadButton::DpadRight)),
        ]),
        ("Car", &[
            C("Horn", Slot::Car(0x0b1)),
            C("Nitrous", Slot::Car(actions::NITROUS_ID)),
            C("Headlights", Slot::Car(0x1001)),
            C("High beam", Slot::Car(0x2002)),
            C("Cabin light", Slot::Car(0x2022)),
            C("Blinker left", Slot::Car(0x1002)),
            C("Blinker right", Slot::Car(0x1003)),
            C("Hazards", Slot::Car(0x2020)),
            C("Roof", Slot::Car(0x2021)),
            C("Windows", Slot::Car(0x2005)),
        ]),
        ("Radio, engine and tyres", &[
            C("Radio on / off", Slot::Car(actions::RADIO_TOGGLE_ID)),
            C("Station back", Slot::Car(actions::RADIO_PREV_ID)),
            C("Station next", Slot::Car(actions::RADIO_NEXT_ID)),
            C("Volume down", Slot::Car(actions::RADIO_VOLUME_DOWN_ID)),
            C("Volume up", Slot::Car(actions::RADIO_VOLUME_UP_ID)),
            C("Radio menu", Slot::Car(0x1004)),
            C("Ignition", Slot::Car(actions::IGNITION_ID)),
            C("Repair tyres", Slot::Car(actions::REPAIR_ID)),
        ]),
        ("Mod", &[
            C("Wheel on / off", Slot::Hotkey(hotkey::WHEEL)),
            C("Cruise mode", Slot::Hotkey(hotkey::SPEED_MODE)),
            C("Limit +5", Slot::Hotkey(hotkey::LIMIT_UP)),
            C("Limit -5", Slot::Hotkey(hotkey::LIMIT_DOWN)),
            C("Gauge style", Slot::Hotkey(hotkey::DASH)),
            C("Rain", Slot::Hotkey(hotkey::RAIN)),
            C("Drift tyres", Slot::Hotkey(hotkey::DRIFT)),
            C("Shift mode", Slot::Gear(hshifter::MODE_BUTTON)),
            C("Slow motion", Slot::Car(actions::SLOW_ID)),
            C("Change camera", Slot::Car(actions::CAMERA_ID)),
        ]),
    ]
};

/// Every place in order, with its row and column (rows run on through the groups).
fn places() -> Vec<(Place, usize, usize)> {
    let mut out = Vec::new();
    let mut row = 0;
    for (_, list) in GROUPS {
        for (i, p) in list.iter().enumerate() {
            out.push((*p, row + i / COLUMNS, i % COLUMNS));
        }
        row += list.len().div_ceil(COLUMNS);
    }
    out
}

pub fn place(i: usize) -> Option<Place> {
    places().get(i).map(|p| p.0)
}

/// Where a press moves the selection: `None` is out of the grid, to the sidebar.
pub fn step(at: usize, n: Nav) -> Option<usize> {
    let all = places();
    let &(_, row, col) = all.get(at)?;
    let last = all.last().map_or(0, |p| p.1);
    // the nearest column in the row above or below
    let near = |r: usize| all.iter().enumerate().filter(|(_, p)| p.1 == r).min_by_key(|(_, p)| p.2.abs_diff(col)).map(|(i, _)| i);
    match n {
        Nav::Up if row == 0 => None,
        Nav::Up => near(row - 1),
        Nav::Down if row == last => Some(at),
        Nav::Down => near(row + 1),
        Nav::Left if col == 0 => None,
        Nav::Left => Some(at - 1),
        Nav::Right => Some(if all.get(at + 1).is_some_and(|p| p.1 == row) { at + 1 } else { at }),
        Nav::Select | Nav::Clear => Some(at),
    }
}

/// The button a control is on.
fn button(p: &Profile, slot: Slot) -> Option<(&DeviceKey, u8)> {
    match slot {
        Slot::Axis(_) => None,
        Slot::Pad(b) => p.buttons.iter().find(|x| x.to == b).map(|x| (&x.device, x.button)),
        Slot::Paddle(up) => p.paddles.iter().find(|x| x.up == up).map(|x| (&x.device, x.button)),
        Slot::Gear(g) => p.shifter.iter().find(|x| x.gear == g).map(|x| (&x.device, x.button)),
        Slot::Hotkey(w) => p.hotkeys.iter().find(|x| x.what == w).map(|x| (&x.device, x.button)),
        Slot::Car(id) => p.action_buttons.iter().find(|x| x.action == id).map(|x| (&x.device, x.button)),
    }
}

/// Takes a control's button (or axis) away. Whether there was one.
pub fn clear(p: &mut Profile, slot: Slot) -> bool {
    match slot {
        Slot::Axis(r) => return p.axes.remove(&r).is_some(),
        _ if button(p, slot).is_none() => return false,
        Slot::Pad(b) => p.buttons.retain(|x| x.to != b),
        Slot::Paddle(up) => p.paddles.retain(|x| x.up != up),
        Slot::Gear(g) => p.shifter.retain(|x| x.gear != g),
        Slot::Hotkey(w) => p.hotkeys.retain(|x| x.what != w),
        Slot::Car(id) => actions::unbind(p, id),
    }
    true
}

#[derive(Clone, Debug, PartialEq)]
pub struct Cell {
    pub label: &'static str,
    /// What it is on: "12", "hat left", "axis 2"; empty when not set.
    pub on: String,
    pub guided: bool,
    pub selected: bool,
    /// How far it is pressed now, 0..1.
    pub live: f32,
}

/// The page as it is drawn.
#[derive(Clone, Debug, PartialEq)]
pub struct Board {
    /// The groups' names and cells, in the order of [`GROUPS`].
    pub groups: Vec<(&'static str, Vec<Cell>)>,
    /// Everything held on any device now, by name.
    pub pressed: Vec<String>,
    /// While something is being set up: what to do, and the seconds left.
    pub asking: Option<(String, Option<u32>)>,
}

fn short(n: u8) -> String {
    if n >= mapper::HAT_BUTTONS { mapper::button_name(n).replace("D-pad", "hat") } else { n.to_string() }
}

fn live(p: &Profile, devices: &[DeviceSnapshot], slot: Slot) -> f32 {
    if let Slot::Axis(r) = slot {
        return mapper::read_axis(p, devices, r).unwrap_or(0.0).abs();
    }
    // a hat works as the D-pad without being set up
    if let (Slot::Pad(b), None) = (slot, button(p, slot)) {
        let hat = p.settings.hat_to_dpad && devices.iter().any(|d| d.hats.first().is_some_and(|h| [PadButton::DpadUp, PadButton::DpadRight, PadButton::DpadDown, PadButton::DpadLeft].iter().position(|x| *x == b).is_some_and(|i| h & (1 << i) != 0)));
        return f32::from(u8::from(hat));
    }
    button(p, slot).is_some_and(|(k, n)| devices.iter().find(|d| d.key == *k).is_some_and(|d| mapper::button_down(d, n))).into()
}

pub fn view(p: &Profile, devices: &[DeviceSnapshot], sel: Option<usize>, asking: Option<(String, Option<u32>)>) -> Board {
    let mut i = 0;
    let groups = GROUPS
        .iter()
        .map(|(name, list)| {
            let cells = list
                .iter()
                .map(|pl| {
                    let selected = sel == Some(i);
                    i += 1;
                    match *pl {
                        Place::Guided(label, _) => Cell { label, on: String::new(), guided: true, selected, live: 0.0 },
                        Place::Control(label, slot) => {
                            let on = match slot {
                                Slot::Axis(r) => p.axes.get(&r).map(|b| format!("axis {}", b.axis)),
                                _ => button(p, slot).map(|b| short(b.1)),
                            };
                            Cell { label, on: on.unwrap_or_default(), guided: false, selected, live: live(p, devices, slot) }
                        }
                    }
                })
                .collect();
            (*name, cells)
        })
        .collect();
    let pressed = devices
        .iter()
        .filter_map(|d| {
            let down: Vec<String> = mapper::buttons_of(d).into_iter().filter(|b| b.1).map(|b| mapper::button_name(b.0)).collect();
            (!down.is_empty()).then(|| format!("{}: {}", d.name, down.join(", ")))
        })
        .collect();
    Board { groups, pressed, asking }
}

/// What the selected control is and is on now.
pub fn help(p: &Profile, devices: &[DeviceSnapshot], at: usize) -> String {
    let name_of = |k: &DeviceKey| devices.iter().find(|d| d.key == *k).map_or("a device that is not connected".to_string(), |d| d.name.clone());
    match place(at) {
        Some(Place::Guided(_, a)) => match a {
            Action::SetupAll => "One after another: steering, the pedals, the paddles and the main buttons. Space or Skip goes past one you do not have.",
            Action::SetupSteering => "Turn the wheel fully left and hold it still, then fully right.",
            Action::SetupPedals => "Throttle, brake, clutch, handbrake: press each fully and let go.",
            Action::SetupButtons => "The rim buttons one after another: A, Y, B, X, the shoulders, Start, Back and the D-pad.",
            _ => "Put the shifter in each gear when asked, 1st to 7th, then R.",
        }
        .to_string(),
        Some(Place::Control(label, slot)) => {
            let what = match slot {
                Slot::Car(id) => actions::by_id(id).map_or(String::new(), |a| format!("{} ", a.help)),
                Slot::Gear(hshifter::MODE_BUTTON) => "Goes round: automatic, H-shifter, H-shifter with clutch, manual with paddles. ".into(),
                Slot::Hotkey(w) => format!("{}. ", hotkey::name(w)),
                Slot::Axis(_) | Slot::Gear(_) | Slot::Paddle(_) => String::new(),
                Slot::Pad(_) => format!("The rim button that is the controller's {label}. "),
            };
            let now = match slot {
                Slot::Axis(r) => p.axes.get(&r).map(|b| format!("On axis {} of {}.", b.axis, name_of(&b.device))),
                _ => button(p, slot).map(|(k, n)| format!("On {} of {}.", mapper::button_name(n), name_of(k))),
            };
            format!("{what}{}", now.unwrap_or_else(|| "Not set.".into()))
        }
        None => String::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_control_is_there_once() {
        let all: Vec<Slot> = places().iter().filter_map(|p| if let Place::Control(_, s) = p.0 { Some(s) } else { None }).collect();
        for (i, s) in all.iter().enumerate() {
            assert!(!all[i + 1..].contains(s), "{s:?} twice");
        }
        for a in actions::LIST {
            assert!(all.contains(&Slot::Car(a.id)), "{} is not on the page", a.label);
        }
        for h in hotkey::ALL {
            assert!(all.contains(&Slot::Hotkey(h)), "{} is not on the page", hotkey::name(h));
        }
        for g in hshifter::TEACH_ORDER {
            assert!(all.contains(&Slot::Gear(g)));
        }
        for b in PadButton::ALL_FOR_DISPLAY {
            assert!(all.contains(&Slot::Pad(b)));
        }
    }

    #[test]
    fn every_place_can_be_reached() {
        let n = places().len();
        let mut seen = vec![false; n];
        let mut todo = vec![0];
        while let Some(i) = todo.pop() {
            if std::mem::replace(&mut seen[i], true) {
                continue;
            }
            for d in [Nav::Up, Nav::Down, Nav::Left, Nav::Right] {
                todo.extend(step(i, d));
            }
        }
        assert!(seen.iter().all(|s| *s));
        assert_eq!(step(0, Nav::Up), None, "up from the top is the sidebar");
        assert_eq!(step(n - 1, Nav::Down), Some(n - 1));
    }

    #[test]
    fn the_grid_fits_the_card() {
        // the overlay's sizes: a heading 20, a cell 28 with 4 between, the card 16 more than the menu's rows of 38
        let rows: i32 = GROUPS.iter().map(|g| g.1.len().div_ceil(COLUMNS) as i32).sum();
        assert!(5 + GROUPS.len() as i32 * 20 + rows * 32 <= 16 + 38 * crate::tune::VISIBLE as i32);
    }

    #[test]
    fn a_control_shows_its_button_lights_up_and_clears() {
        let key = DeviceKey { guid: "w".into(), index: 0 };
        let mut p = Profile::default();
        actions::bind(&mut p, crate::profile::ActionButton { device: key.clone(), button: 12, action: 0x0b1 });
        let mut b = vec![false; 20];
        b[12] = true;
        let dev = DeviceSnapshot { key, name: "Moza".into(), buttons: b, hats: vec![1], ..Default::default() };
        let devs = [dev];
        let v = view(&p, &devs, None, None);
        let cell = |v: &Board, l: &str| v.groups.iter().flat_map(|g| &g.1).find(|c| c.label == l).cloned().unwrap();
        assert_eq!((cell(&v, "Horn").on.as_str(), cell(&v, "Horn").live), ("12", 1.0));
        assert_eq!(cell(&v, "D-pad up").live, 1.0, "the hat shows on the D-pad");
        assert_eq!(cell(&v, "Roof").live, 0.0);
        assert_eq!(v.pressed, ["Moza: button 12, D-pad up"]);
        assert!(clear(&mut p, Slot::Car(0x0b1)) && !clear(&mut p, Slot::Car(0x0b1)));
        assert_eq!(cell(&view(&p, &devs, None, None), "Horn").on, "");
    }
}
