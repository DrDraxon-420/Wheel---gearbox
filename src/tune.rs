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
    CarLock,
    /// This car's rim range (0.21.1).
    CarRange,
    /// Extra engine power for this car (0.25.6).
    CarPower,
    /// Low-speed traction loss for this car (0.25.6).
    CarTraction,
    /// A tuning guide entry: its help says what to change (0.21.1).
    Guide,
    /// A car button (0.27.1): A binds the next wheel button pressed to this game action, Left clears it.
    GameAction(u16),
}

/// What a menu row asks the device thread to do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    SetupAll,
    SetupSteering,
    SetupPedals,
    SetupPaddles,
    SetupButtons,
    SetupShifter,
    SetupHotkeys,
    /// Bind one car button to this game action (0.27.1).
    BindAction(u16),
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
fn guide(label: &'static str, help: &'static str) -> Item {
    Item { label, help, kind: Kind::Guide }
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
pub const THEMES: &[&str] = &["Vice dusk", "Outrun", "Miami nights", "Laser grid", "Sunset strip", "Blade"];

/// The gauge's styles (the overlay draws them in this order).
pub const GAUGE_STYLES: &[&str] = &["full", "compact", "speed only", "rev strip"];

/// The page the connected devices are listed on (below its items).
const DEVICES_PAGE: usize = 6;

fn pages() -> [(&'static str, Vec<Item>); 12] {
    [
        (
            "Force feedback",
            vec![
                switch!("Force feedback", "All forces on the wheel on or off.", ffb),
                header("Strength"),
                num!("Wheelbase maximum torque", "Your wheelbase's rated torque (Moza R3 3.9, R5 5.5, R9 9, CSL DD 8). Every force is in Nm against this, so it feels the same on any base. Set this first.", v3_wheelbase_nm10, 10, 250, 1, "~1 Nm"),
                num!("Strength", "Overall force. The bar at the bottom shows the force; red means it is clipping.", ffb_strength, 0, 100, 5, "%"),
                num!("Tyre force", "(Was Steering weight.) Scales only what the tyres send: the steering force and the load feel. Damping and friction stay as set, so raising this makes those calm the wheel more against the tyres; lowering it lets the tyres lead. It is the cornering (m/s²) that gives full force: higher = lighter. 15 default, 18-20 calmer at speed; 9.8 = full force at 1 g.", v3_full_lat10, 30, 400, 5, "~1 m/s²"),
                Item { label: "This car", help: "", kind: Kind::CarHeader },
                Item {
                    label: "Force in this car",
                    help: "This car's force, as a share of Strength, kept for this car only (a heavy truck up, a twitchy street car down). 100% = the same as every car.",
                    kind: Kind::CarForce,
                },
                header("Feel"),
                num!("Road feel", "Quick load changes at the front tyres (about 1-10 Hz): bumps, kerbs, the car settling and weight moving front to back. At 100% it is about a tenth of the steering force, so off barely shows; 150-200% brings the weight shifts through. The one extra that adds real information (ikt: wheel load, middle).", v3_load_mid, 0, 300, 10, "%", "off"),
                num!("Weight transfer", "Slow load change (under about 1 Hz) as the body rolls in a long corner or goes light over a crest. Small: about a tenth of the steering force or less, so 0 and 30% feel close. 20-30% suggested (ikt: wheel load, lower).", v3_load_low, 0, 300, 10, "%", "off"),
                num!("Damping", "Weight against how fast the rim turns, Nm per degree a second: calms a lively wheel. The cap is on FFB tuning.", v3_viscous, 0, 100, 1, "~3 Nm", "off"),
                num!("Steering friction", "A small steady resistance when the rim moves, let go when the tyres are turning the wheel (ikt: rack resistance).", v3_resist, 0, 150, 5, "~2 Nm", "off"),
                num!("Surface", "The ground under the front tyres, from the game: nothing on smooth road; uneven jolts through the steering on dirt, grass and gravel, as big as the game makes that ground's bumps (gravel and sand most), coming quicker with speed. 100% is firm.", ffb_road, 0, 200, 10, "%", "off"),
                num!("Collisions", "A knock through the rim when the car hits something. Nothing while driving clean.", v3_collision, 0, 200, 10, "%", "off"),
                num!("Tyre scrub", "Only below about 4 mph: the tyres resist the rim when parked or crawling and let go at the breakaway torque (Parked feel page). Nothing at driving speed.", v3_scrub, 0, 200, 10, "%", "off"),
            ],
        ),
        (
            "FFB tuning",
            vec![
                header("Understeer (past the grip peak)"),
                num!("Fade end", "Where the force reaches its minimum, as a multiple of the grip peak (read from the game per car). 150% = 50% past the peak. Higher spreads the loss over more slip.", v3_fade_end, 105, 400, 5, "%"),
                num!("Minimum strength", "Force kept once the front tyres are past the fade end. Higher = less light in slides.", v3_fade_min, 0, 100, 5, "%"),
                num!("Frame smoothing", "The game sends a new tyre force every 25-40 ms (once a frame); a direct-drive wheel plays those steps as a notchy, gear-like feel. This rounds them over the time set (about one frame). Only the steering and load forces: damping, friction and the soft lock stay instant. 0 = off.", v3_smooth_ms, 0, 60, 5, " ms", "off"),
                header("Wheel load bands"),
                num!("Lower crossover", "Below this, load changes count as Weight transfer; above it, as Road feel. Hz.", v3_load_low_hz10, 1, 100, 1, "~1 Hz"),
                num!("Upper crossover", "Above this, the quickest detail. Hz.", v3_load_high_hz, 2, 50, 1, " Hz"),
                num!("Quick detail", "The quickest spikes (buzzy). 0 removes them.", v3_load_high, 0, 300, 10, "%", "off"),
                header("Damping and friction"),
                num!("Damping cap", "The most Damping adds.", v3_viscous_max, 0, 300, 5, "~2 Nm", "off"),
                num!("Friction starts at", "Rim speed where Steering friction begins, degrees a second.", v3_resist_from, 0, 200, 1, " deg/s"),
                num!("Friction full at", "Rim speed where Steering friction is full.", v3_resist_full, 5, 400, 5, " deg/s"),
                num!("Friction release", "Below this main force the friction is never let go (ikt: main-force dead zone).", v3_resist_deadband, 0, 100, 1, "~2 Nm"),
            ],
        ),
        (
            "Parked feel",
            vec![
                header("Tyre scrub (parked and crawling)"),
                num!("Stiffness", "How quickly the parked tyres resist, Nm per degree of road-wheel angle.", v3_scrub_stiff, 1, 300, 1, "~2 Nm"),
                num!("Breakaway torque", "The most they resist before they slide.", v3_scrub_break, 5, 400, 5, "~2 Nm"),
                num!("Relaxation length", "How far the car rolls before the stored resistance lets go, metres.", v3_scrub_relax, 5, 300, 5, "~2 m"),
                num!("Full-strength speed", "Full scrub below this speed.", v3_scrub_full10, 0, 50, 1, "~1 m/s"),
                num!("Zero-strength speed", "No scrub above this speed.", v3_scrub_zero10, 1, 100, 1, "~1 m/s"),
            ],
        ),
        (
            "Steering",
            vec![
                header("Input"),
                switch!("Direct inputs", "The wheel and pedals drive the car directly (F7). Off: through the pad.", direct_inputs),
                switch!("Raw steering", "The game's own steering (its countersteer) is taken out: the car steers exactly as the wheel. Needs direct inputs.", raw_steering),
                switch!("Brake via pad only", "The brake pedal goes through the pad's trigger instead of directly.", direct_brake_pad_only),
                header("Rotation and mode"),
                num!("Wheel rotation", "Set this to the rotation in your wheel's software (Pit House, G HUB, Fanalab, Thrustmaster panel), lock to lock. 900 works well.", wheel_rotation, 180, 1440, 30, " deg"),
                Item {
                    label: "Steering mode",
                    help: "Range per vehicle: every car's full lock lands at the same rim range (Car below), so each car's ratio is worked out from its own lock; nothing to set per car (ikt's approach). Fixed ratio: one steering ratio for every car (Ratio & this car page), so a car with more lock needs more rim, like real cars. Full rim: the whole rim is full lock. Settings that do not apply are dimmed.",
                    kind: Kind::Choice {
                        get: |s| if s.steer_one_to_one { 1 } else if s.steer_ranges { 0 } else { 2 },
                        set: |s, v| {
                            s.steer_one_to_one = v == 1;
                            s.steer_ranges = v != 2;
                        },
                        options: &["Range per vehicle", "Fixed ratio", "Full rim"],
                    },
                },
                switch!("Soft lock", "A wall of force where the steering ends: at the range, or with a fixed ratio at the car's lock.", soft_lock),
                header("Range per vehicle"),
                num!("Car", "Rim rotation for full steering in a car, lock to lock. Shorter is quicker: 540 to 720 works well (ikt: 720).", steer_range_car, 90, 1440, 30, " deg"),
                num!("Bike", "The same on a bike (ikt: 180).", steer_range_bike, 90, 1440, 30, " deg"),
                num!("Boat", "The same in a boat or anything without wheels (ikt: 360).", steer_range_boat, 90, 1440, 30, " deg"),
            ],
        ),
        (
            "Ratio & this car",
            vec![
                header("Fixed ratio"),
                num!("Steering ratio", "With Steering mode Fixed ratio: how many degrees you turn the rim per degree the front wheels turn, for every car.", steer_ratio, 4, 20, 1, ":1"),
                Item {
                    label: "Sensitivity",
                    help: "Scales the steering input (100% = as the wheel).",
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
                Item { label: "This car", help: "", kind: Kind::CarHeader },
                Item {
                    label: "Range in this car",
                    help: "With Steering mode Range per vehicle: rim rotation for full steering in this car only, lock to lock. Shorter is quicker. Left to the end: the Car range.",
                    kind: Kind::CarRange,
                },
                Item {
                    label: "Steering lock in this car",
                    help: "How far this car's front wheels turn, as a share of its stock lock (drift cars want more). Held to 9..77 degrees; a car whose handling other cars share is left alone. Set back to stock when you get out, and again when you get in.",
                    kind: Kind::CarLock,
                },
                Item {
                    label: "Engine power in this car",
                    help: "More engine power for this car only, through the game's own power native (the one Nova's top speed setting uses: its 1.5x is +50% here). On when you get in, stock again when you get out.",
                    kind: Kind::CarPower,
                },
                Item {
                    label: "Traction loss in this car",
                    help: "The car's low-speed traction loss in its handling (how easily the rear breaks loose and spins up under power at low speed): 0 = none, 1 is a typical car, 3 to 5 power slides. Written as a value, not a multiplier (the Sultan's stock is 0, so Nova's multiplier did nothing there). A car whose handling other cars share is left alone. Stock again when you get out.",
                    kind: Kind::CarTraction,
                },
                Item {
                    label: "Steering ratio in this car",
                    help: "With Steering mode Fixed ratio: how many degrees you turn the rim per degree this car's front wheels turn, for this car only. Left to the end: the Steering ratio above.",
                    kind: Kind::CarRatio,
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
                action("Set up rim buttons", "Press the rim buttons for A, Y, B, X (not the paddles), the shoulders, Start and View, then the D-pad's four directions if they are buttons (Space skips).", Action::SetupButtons),
                action("Set up wheel hotkeys", "Wheel buttons for: the wheel on / off (hand over to a controller), the speed limit (off / limiter / cruise), limit +5 and -5 mph. Space skips one.", Action::SetupHotkeys),
                action("Set up H-shifter", "Put the shifter in each gear when asked: 1st to 7th, then R (Space skips a gear you do not have). Then press a button to switch automatic / H-shifter / H with clutch, or skip.", Action::SetupShifter),
                header("Directions"),
                invert("Invert steering", AxisRole::Steering),
                invert("Invert throttle", AxisRole::Throttle),
                invert("Invert brake", AxisRole::Brake),
                invert("Invert clutch", AxisRole::Clutch),
                invert("Invert handbrake", AxisRole::Handbrake),
                switch!("Reverse force direction", "Flips which way the force feedback pushes, not the steering. Set by itself after Set up steering (a gentle push each way with hands off); flip it here only if the wheel software changes the direction later and the wheel pushes away from centre.", ffb_flip),
            ],
        ),
        (
            "Devices",
            vec![header("Connected devices")],
        ),
        (
            "Car buttons",
            {
                let mut v = vec![header("In a car. A: then the wheel button. Left: clear"),
                    Item { label: "Ignition", help: "Yes: manual ignition with the assigned button; a running engine stays on when you exit. No: normal game ignition. Works in automatic and manual.",
                        kind: Kind::Choice { get: |s| u32::from(s.manual_ignition), set: |s,v| s.manual_ignition = v != 0, options: &["No", "Yes"] } }];
                v.extend(crate::actions::LIST.iter().map(|a| Item { label: a.label, help: a.help, kind: Kind::GameAction(a.id) }));
                v
            },
        ),
        (
            "Gearbox & cruise",
            vec![
                header("Gearbox"),
                switch!("Paddles shift directly", "Paddles shift the gearbox themselves (else they act as pad buttons).", paddles_direct),
                switch!("Start in manual", "The gearbox starts in manual (F3, or both shift buttons together, switch).", start_manual),
                Item {
                    label: "H-shifter",
                    help: "With manual H: a clutch press holds the old gear; release commits the final lever position. Neutral with the pedal up is immediate. Clutch needed: new gears require a completed clutch cycle; no clutch needed: pedal-free shifts still work. Off: paddles.",
                    kind: Kind::Choice { get: |s| s.h_shifter.min(2), set: |s, v| s.h_shifter = v, options: &["Off (paddles)", "No clutch needed", "Clutch needed"] },
                },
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
                header("Speed limit and cruise"),
                Item {
                    label: "Speed limit",
                    help: "The speed limit of the road you are on, the one traffic follows (DriveLab's). Limiter: the throttle stops pulling at the limit; it never presses gas for you. Cruise: use the gas, let go, and the car holds the limit; brake or handbrake cancels, gas again resumes. Cruise also slows behind slower traffic (about two seconds back), stops behind stopped cars and pulls away with them. It does not see red lights or people: be ready to brake.",
                    kind: Kind::Choice { get: |s| s.speed_limit.min(2), set: |s, v| s.speed_limit = v, options: &["Off", "Limiter", "Cruise"] },
                },
                Item {
                    label: "Limit offset",
                    help: "Over or under the road's limit for the limiter and cruise (e.g. -10 mph: 60 in a 70). Wheel hotkeys move it by 5.",
                    kind: Kind::Choice { get: |s| s.limit_offset.min(12), set: |s, v| s.limit_offset = v, options: &crate::cruise::OFFSETS },
                },
                num!("Cruise speeds up", "How quickly cruise climbs to the limit (DriveLab: 1.50 m/s²).", cruise_accel, 50, 400, 25, "~2 m/s²"),
                num!("Cruise slows", "How quickly cruise comes down to a lower limit without the brake (DriveLab: 2.00 m/s²).", cruise_decel, 50, 400, 25, "~2 m/s²"),
            ],
        ),
        (
            "Display",
            vec![
                header("Display"),
                Item {
                    label: "Menu theme",
                    help: "Colours for this menu and the gauge. Vice dusk: purple and hot pink. Outrun: midnight blue and cyan. Miami nights: teal and flamingo. Laser grid: black, violet and acid green. Sunset strip: plum and gold. Blade: graphite with a colour accent for each page.",
                    kind: Kind::Choice { get: |s| s.theme.min(THEMES.len() as u32 - 1), set: |s, v| s.theme = v, options: THEMES },
                },
                switch!("Gauge overlay", "The gauge on or off (F2 too).", overlay),
                Item {
                    label: "Gauge style",
                    help: "Full: gear, speed, rpm and rev lights. Compact: gear and speed with a thin rev bar. Speed only: one big number. Rev strip: a long rev bar with the gear and speed at its ends.",
                    kind: Kind::Choice { get: |s| s.gauge_style.min(GAUGE_STYLES.len() as u32 - 1), set: |s, v| s.gauge_style = v, options: GAUGE_STYLES },
                },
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
            "Tuning guide",
            vec![
                guide("Start here", "1) Force feedback: set Wheelbase maximum torque to your base's rating (Moza R3 3.9, R5 5.5, R9 9, CSL DD 8). 2) Strength 100%. 3) Steering: Wheel rotation the same as your wheel's software (e.g. 900); Car range 540 to 720. 4) Drive, then change one thing at a time."),
                guide("Pushes away from centre", "Turn on Reverse force direction (Controls page). Some wheels report force the other way round."),
                guide("Too heavy", "Raise Tyre force (15 to 18 or 20): more cornering is needed for full force. Or lower Strength. Check Wheelbase maximum torque is your base's real rating."),
                guide("Too light", "Lower Tyre force (15 to 12; 9.8 is full force at 1 g). Or raise Strength."),
                guide("Notchy or gear-like", "FFB tuning: raise Frame smoothing (20 to 30-40 ms). The game sends its tyre force once a frame; low frame rates make bigger steps. Keep Quick detail at 0."),
                guide("Lively or twitchy at speed", "FFB tuning: raise Frame smoothing (20 to 30-40 ms) first. Then Damping a little (0.005 to 0.007). Damping that sits at its cap feels stiff, not calmer. One car only: lower Force in this car."),
                guide("Numb, no detail", "Raise Road feel (100 to 130%) and Weight transfer (50 to 70%). Lower Damping a little."),
                guide("Buzzy on rough roads", "Lower Road feel or Surface. On FFB tuning keep Quick detail at 0."),
                guide("Kerbs and hits too harsh", "Lower Collisions (50 to 25%) and Road feel."),
                guide("Goes light too early in a slide", "FFB tuning: raise Minimum strength (25 to 40%) or Fade end (150 to 200%)."),
                guide("No warning before understeer", "FFB tuning: lower Fade end (150 to 125%) so the wheel goes light sooner past the grip peak."),
                guide("Heavy or sticky when parked", "Lower Tyre scrub, or on Parked feel lower Breakaway torque (1.00 to 0.60 Nm)."),
                guide("Steering too slow or too quick", "Steering page: Car range (shorter is quicker; 540 to 720 works well). One car only: its range on the Ratio & this car page."),
                guide("One car feels different", "Get in it. Force feedback page: Force in this car. Ratio & this car page: this car's range, lock and ratio. Kept for that car."),
                guide("Sending a log", "bin\\mods\\wheel_gearbox\\wheel-gearbox.log: send it with the car, what happened and your wheel. Its settings line shows what you had set."),
            ],
        ),
        (
            "Experiments",
            vec![
                header("Insane"),
                switch!("Insane reverse", "The brake pedal throws the car into reverse at any speed. On purpose.", insane_reverse),
                header("Research (writes to the log only)"),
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
    /// The item this row shows on its page (for a click; `usize::MAX` for the device list).
    pub item: usize,
    /// Does nothing with the current settings (0.25.1): drawn dimmed, skipped.
    pub inactive: bool,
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

/// Whether a setting does anything with the current steering mode (0.25.1): the others are dimmed and skipped.
fn applies(label: &str, s: &Settings) -> bool {
    let mode = if s.steer_one_to_one { 1 } else if s.steer_ranges { 0 } else { 2 };
    match label {
        "Car" | "Bike" | "Boat" | "Range in this car" => mode == 0,
        "Steering ratio" | "Steering ratio in this car" => mode == 1,
        "Soft lock" => mode != 2,
        _ => true,
    }
}

/// "This car" rows' limits.
const CAR_FORCE: (u32, u32, u32) = (25, 200, 5);
const CAR_RATIO: (u32, u32) = (4, 20);
/// Steering lock in this car: 50..250% of stock in 10% steps (0 = stock), as in the Nova menu.
const CAR_LOCK: (u32, u32, u32) = (50, 250, 10);
const CAR_RANGE: (u32, u32, u32) = (180, 1440, 30);
/// Extra power, percent: none to +400% (Nova's 1x to 5x).
const CAR_POWER: (u32, u32, u32) = (0, 400, 10);
/// Traction loss, tenths: 0.0 to 5.0.
const CAR_TRACTION: (u32, u32, u32) = (0, 50, 1);

impl Menu {
    /// Back (0.27.13, Backspace or a controller's B): out of a page to the page list; from the page list, the menu
    /// closes. Returns whether it closed.
    pub fn back(&mut self) -> bool {
        if self.sel.is_some() {
            self.sel = None;
            false
        } else {
            self.open = false;
            true
        }
    }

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

    /// A page clicked in the sidebar (0.24.1).
    pub fn go_page(&mut self, page: usize) {
        if page < pages().len() && page != self.page {
            self.page = page;
            self.top = 0;
        }
        self.sel = None;
    }

    /// A row clicked (0.24.1): selects it; a switch flips, a choice moves on, a button starts. `frac`, where on a
    /// slider's bar (0..1), sets a number there.
    pub fn click(&mut self, p: &mut Profile, item: usize, frac: Option<f32>) -> Outcome {
        let pages = pages();
        let Some(it) = pages[self.page].1.get(item) else { return Outcome::default() };
        if !selectable(&it.kind) || !applies(it.label, &p.settings) {
            return Outcome::default();
        }
        let was = self.sel == Some(item);
        self.sel = Some(item);
        match (&it.kind, frac) {
            (Kind::Number { get, set, min, max, step, .. }, Some(f)) => {
                let s = &mut p.settings;
                let raw = *min as f32 + (*max - *min) as f32 * f.clamp(0.0, 1.0);
                let v = (min + (((raw - *min as f32) / *step as f32).round() as u32) * step).clamp(*min, *max);
                let changed = v != get(s);
                set(s, v);
                Outcome { changed, action: None }
            }
            (Kind::CarPower | Kind::CarTraction, Some(f)) if self.car != 0 => {
                let (car, name) = (self.car, crate::cars::label(self.car));
                let before = p.car(car);
                let power = matches!(it.kind, Kind::CarPower);
                let (lo, hi, step) = if power { CAR_POWER } else { CAR_TRACTION };
                let raw = lo as f32 + (hi - lo) as f32 * f.clamp(0.0, 1.0);
                let v = (lo + ((raw - lo as f32) / step as f32).round() as u32 * step).clamp(lo, hi);
                p.set_car(car, &name, |c| if power { c.power = v } else { c.traction = Some(v) });
                Outcome { changed: p.car(car) != before, action: None }
            }
            (Kind::Switch { .. } | Kind::Invert(_), _) => self.nav(p, Nav::Select),
            (Kind::Choice { .. }, _) => self.nav(p, Nav::Right),
            (Kind::Action(_) | Kind::GameAction(_), _) if was => self.nav(p, Nav::Select),
            _ => Outcome::default(),
        }
    }

    /// Applies a press. Returns what changed.
    pub fn nav(&mut self, p: &mut Profile, n: Nav) -> Outcome {
        let pages = pages();
        let items = &pages[self.page].1;
        let order: Vec<usize> = (0..items.len()).filter(|&i| selectable(&items[i].kind) && applies(items[i].label, &p.settings)).collect();
        let pos = self.sel.and_then(|s| order.iter().position(|&i| i == s));
        match n {
            // On the sidebar (0.24.1): up and down turn the pages, right or A goes into the page.
            Nav::Up | Nav::Down if self.sel.is_none() => {
                let k = pages.len();
                self.page = if n == Nav::Up { (self.page + k - 1) % k } else { (self.page + 1) % k };
                self.top = 0;
                Outcome::default()
            }
            Nav::Right | Nav::Select if self.sel.is_none() => {
                self.sel = order.first().copied();
                Outcome::default()
            }
            Nav::Left if self.sel.is_none() => Outcome::default(),
            // In a page: up from the first row goes back to the sidebar; down stops at the last row.
            Nav::Up => {
                self.sel = match pos {
                    None | Some(0) => None,
                    Some(k) => Some(order[k - 1]),
                };
                Outcome::default()
            }
            Nav::Down => {
                self.sel = match pos {
                    None => order.first().copied(),
                    Some(k) => Some(order[(k + 1).min(order.len() - 1)]),
                };
                Outcome::default()
            }
            _ => {
                let Some(i) = self.sel else { return Outcome::default() };
                let dir: i64 = if n == Nav::Left { -1 } else { 1 };
                if let Kind::GameAction(id) = items[i].kind {
                    return match n {
                        Nav::Select => Outcome { changed: false, action: Some(Action::BindAction(id)) },
                        Nav::Left if crate::actions::button_of(p, id).is_some() => {
                            crate::actions::unbind(p, id);
                            Outcome { changed: true, action: None }
                        }
                        _ => Outcome::default(),
                    };
                }
                if matches!(items[i].kind, Kind::CarPower | Kind::CarTraction) {
                    let (car, name) = (self.car, crate::cars::label(self.car));
                    if car == 0 {
                        return Outcome::default();
                    }
                    let before = p.car(car);
                    let power = matches!(items[i].kind, Kind::CarPower);
                    p.set_car(car, &name, |c| {
                        if power {
                            let (lo, hi, step) = CAR_POWER;
                            c.power = (i64::from(c.power) + dir * i64::from(step)).clamp(i64::from(lo), i64::from(hi)) as u32;
                        } else {
                            let (lo, hi, step) = CAR_TRACTION;
                            // left from stock stays there; left from the lowest goes back to stock
                            c.traction = match c.traction {
                                None if dir < 0 => None,
                                None => Some(lo),
                                Some(v) if dir < 0 && v <= lo => None,
                                Some(v) => Some((i64::from(v) + dir * i64::from(step)).clamp(i64::from(lo), i64::from(hi)) as u32),
                            };
                        }
                    });
                    return Outcome { changed: p.car(car) != before, action: None };
                }
                if matches!(items[i].kind, Kind::CarForce | Kind::CarRatio | Kind::CarLock | Kind::CarRange) {
                    let (car, name) = (self.car, crate::cars::label(self.car));
                    if car == 0 {
                        return Outcome::default();
                    }
                    let before = p.car(car);
                    let global = p.settings.steer_ratio;
                    let force = matches!(items[i].kind, Kind::CarForce);
                    let lock = matches!(items[i].kind, Kind::CarLock);
                    let range = matches!(items[i].kind, Kind::CarRange);
                    let global_range = p.settings.steer_range_car;
                    p.set_car(car, &name, |c| {
                        if range {
                            let (lo, hi, step) = CAR_RANGE;
                            let from = if c.range == 0 { global_range } else { c.range };
                            let v = i64::from(from) + dir * i64::from(step);
                            // left from "as all cars" stays there; below the shortest goes back to it
                            c.range = if (c.range == 0 && dir < 0) || v < i64::from(lo) { 0 } else { v.min(i64::from(hi)) as u32 };
                        } else if lock {
                            let (lo, hi, step) = CAR_LOCK;
                            let from = if c.lock_pct == 0 { 100 } else { c.lock_pct };
                            let v = (i64::from(from) + dir * i64::from(step)).clamp(i64::from(lo), i64::from(hi)) as u32;
                            c.lock_pct = if v == 100 { 0 } else { v };
                        } else if force {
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
                    Kind::Header | Kind::CarHeader | Kind::CarForce | Kind::CarRatio | Kind::CarLock | Kind::CarRange | Kind::CarPower | Kind::CarTraction | Kind::Guide | Kind::GameAction(_) => Outcome::default(),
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
                let mut row = Row { label: item.label.to_string(), value: String::new(), fill: None, switch: None, selected: self.sel == Some(i), header: false, info: false, action: false, item: i, inactive: !applies(item.label, s) };
                match &item.kind {
                    Kind::Header => row.header = true,
                    Kind::Number { get, unit, zero, min, max, .. } => {
                        let v = get(s);
                        row.value = match zero {
                            Some(z) if v == 0 => (*z).to_string(),
                            _ => match unit.strip_prefix('~').and_then(|u| u.split_at_checked(1)) {
                                // "~2 Nm": the value is kept in hundredths, shown with two decimals
                                Some((n, rest)) if n.parse::<u32>().is_ok() => {
                                    let n = n.parse::<u32>().unwrap_or(0);
                                    format!("{:.*}{rest}", n as usize, v as f32 / 10f32.powi(n as i32))
                                }
                                _ => format!("{v}{unit}"),
                            },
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
                    Kind::Guide => row.value = "?".to_string(),
                    Kind::GameAction(id) => match crate::actions::button_of(p, *id) {
                        Some(b) => row.value = crate::mapper::button_name(b),
                        None => {
                            row.value = "not set".to_string();
                            row.info = true;
                        }
                    },
                    Kind::CarRange => {
                        let (lo, hi, _) = CAR_RANGE;
                        let v = if self.car == 0 { 0 } else { p.car(self.car).range };
                        row.value = if v == 0 { format!("as all cars ({} deg)", s.steer_range_car) } else { format!("{v} deg") };
                        row.fill = Some(((if v == 0 { s.steer_range_car } else { v }).saturating_sub(lo) as f32 / (hi - lo) as f32).clamp(0.0, 1.0));
                        if self.car == 0 {
                            row.value = "in a car".to_string();
                            row.info = true;
                        }
                    }
                    Kind::CarForce | Kind::CarRatio | Kind::CarLock | Kind::CarPower | Kind::CarTraction if self.car == 0 => {
                        row.value = "in a car".to_string();
                        row.info = true;
                    }
                    Kind::CarForce => {
                        let (lo, hi, _) = CAR_FORCE;
                        let v = p.car(self.car).force;
                        row.value = format!("{v}%");
                        row.fill = Some(((v - lo) as f32 / (hi - lo) as f32).clamp(0.0, 1.0));
                    }
                    Kind::CarLock => {
                        let (lo, hi, _) = CAR_LOCK;
                        let v = p.car(self.car).lock_pct;
                        row.value = if v == 0 { "stock".to_string() } else { format!("{v}%") };
                        row.fill = Some(((if v == 0 { 100 } else { v }) - lo) as f32 / (hi - lo) as f32);
                    }
                    Kind::CarPower => {
                        let (lo, hi, _) = CAR_POWER;
                        let v = p.car(self.car).power;
                        row.value = if v == 0 { "stock".to_string() } else { format!("+{v}% (x{:.1})", 1.0 + v as f32 / 100.0) };
                        row.fill = Some((v - lo) as f32 / (hi - lo) as f32);
                    }
                    Kind::CarTraction => {
                        let (lo, hi, _) = CAR_TRACTION;
                        let v = p.car(self.car).traction;
                        row.value = v.map_or("stock".to_string(), |v| format!("{:.1}", v as f32 / 10.0));
                        row.fill = v.map(|v| (v - lo) as f32 / (hi - lo) as f32);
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
                rows.push(Row { label: "none".into(), value: String::new(), fill: None, switch: None, selected: false, header: false, info: true, action: false, item: usize::MAX, inactive: false });
            }
            for d in &self.devices {
                rows.push(Row { label: d.clone(), value: "connected".into(), fill: None, switch: None, selected: false, header: false, info: true, action: false, item: usize::MAX, inactive: false });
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
        // On the last row you can select: show everything below it too (the connected devices under Controls)
        let last_selectable = items.iter().rposition(|i| !matches!(i.kind, Kind::Header | Kind::CarHeader));
        if self.sel.is_some() && self.sel == last_selectable && sel + VISIBLE >= rows.len() {
            self.top = rows.len().saturating_sub(VISIBLE);
        }
        self.top = self.top.min(rows.len().saturating_sub(VISIBLE));
        let more_above = self.top > 0;
        let more_below = self.top + VISIBLE < rows.len();
        let shown = rows.into_iter().skip(self.top).take(VISIBLE).collect();
        let help = match self.sel {
            None => "Up / down: change page.   Right or A: into the page.".to_string(),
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
            Some(i) if matches!(items[i].kind, Kind::CarRatio) && self.lock_deg > 0.0 && self.car != 0 => {
                let ratio = p.strength_and_ratio(self.car).1;
                let each = self.lock_deg * ratio as f32;
                format!(
                    "{} This car: {:.0} deg lock x {} = the soft lock at {:.0} deg each way ({:.0} lock to lock{}). Lower is quicker steering.",
                    items[i].help,
                    self.lock_deg,
                    ratio,
                    each,
                    each * 2.0,
                    if each * 2.0 > s.wheel_rotation as f32 { "; more than your wheel turns, so lower the ratio or raise Wheel rotation" } else { "" }
                )
            }
            Some(i) if items[i].label == "Car" && self.lock_deg > 0.0 => {
                let r = { let c = p.car(self.car).range; if c == 0 || self.car == 0 { s.steer_range_car } else { c } };
                format!("{} This car ({:.0} deg of lock): {} deg works out to {:.1}:1.", items[i].help, self.lock_deg, r, r as f32 / 2.0 / self.lock_deg)
            }
            Some(i) if matches!(items[i].kind, Kind::CarRange) && self.car != 0 => {
                let r = { let c = p.car(self.car).range; if c == 0 { s.steer_range_car } else { c } };
                format!(
                    "{} Now: full lock at {} deg each way ({} lock to lock{}){}.",
                    items[i].help,
                    r / 2,
                    r,
                    if self.lock_deg > 0.0 { format!(", {:.1}:1", r as f32 / 2.0 / self.lock_deg) } else { String::new() },
                    if r > s.wheel_rotation { "; more than your wheel turns, so lower it or raise Wheel rotation" } else { "" }
                )
            }
            Some(i) if matches!(items[i].kind, Kind::CarLock) && self.lock_deg > 0.0 => {
                format!("{} The front wheels turn {:.0} deg now.", items[i].help, self.lock_deg)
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

    fn go_to(m: &mut Menu, p: &mut Profile, _page: usize, label: &str) {
        // the page that has the label (0.24.4: pages split so none scrolls)
        let page = pages().iter().position(|(_, items)| items.iter().any(|i| i.label == label && selectable(&i.kind))).expect(label);
        // up to the page tabs first: with a row selected, right changes it
        for _ in 0..80 {
            if m.view(p).on_tabs {
                break;
            }
            m.nav(p, Nav::Up);
        }
        while m.view(p).page != page {
            m.nav(p, Nav::Down);
        }
        m.nav(p, Nav::Right);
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
        go_to(&mut m, &mut p, 0, "Force feedback");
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
    fn headers_are_never_selected_and_the_sidebar_turns_pages() {
        let mut p = Profile::default();
        let mut m = Menu::default();
        m.nav(&mut p, Nav::Right);
        for _ in 0..40 {
            m.nav(&mut p, Nav::Down);
            assert!(!m.view(&p).rows.iter().any(|r| r.header && r.selected));
        }
        let v = m.view(&p);
        assert!(v.rows.iter().any(|r| r.selected), "down stops at the last row");
        let mut m = Menu::default();
        m.nav(&mut p, Nav::Down);
        assert_eq!((m.view(&p).page, m.view(&p).on_tabs), (1, true), "down on the sidebar is the next page");
        m.nav(&mut p, Nav::Up);
        m.nav(&mut p, Nav::Up);
        assert_eq!(m.view(&p).page, pages().len() - 1, "up from the first page wraps to the last");
        m.nav(&mut p, Nav::Right);
        assert!(!m.view(&p).on_tabs, "right goes into the page");
        m.nav(&mut p, Nav::Up);
        assert!(m.view(&p).on_tabs, "up from the first row is the sidebar again");
    }

    #[test]
    fn the_steering_mode_dims_what_does_not_apply() {
        let mut p = Profile::default();
        let mut m = Menu::default();
        let row = |m: &mut Menu, p: &Profile, label: &str| m.view(p).rows.into_iter().find(|r| r.label == label).unwrap();
        go_to(&mut m, &mut p, 0, "Steering mode");
        assert_eq!(value(&mut m, &p, "Steering mode"), "Range per vehicle");
        assert!(!row(&mut m, &p, "Car").inactive);
        m.nav(&mut p, Nav::Right);
        assert!(p.settings.steer_one_to_one);
        assert!(row(&mut m, &p, "Car").inactive, "fixed ratio: the ranges do nothing");
        // navigation skips the dimmed rows
        m.nav(&mut p, Nav::Down);
        m.nav(&mut p, Nav::Down);
        assert!(m.view(&p).rows.iter().all(|r| !(r.selected && r.inactive)));
        assert!(!m.click(&mut p, pages()[3].1.iter().position(|i| i.label == "Car").unwrap(), Some(1.0)).changed, "a dimmed row ignores clicks");
        m.go_page(4);
        assert!(!row(&mut m, &p, "Steering ratio").inactive);
        assert!(row(&mut m, &p, "Range in this car").inactive);
        m.nav(&mut p, Nav::Right);
        p.settings.steer_one_to_one = false;
        p.settings.steer_ranges = false;
        m.go_page(3);
        assert!(row(&mut m, &p, "Soft lock").inactive, "full rim: no soft lock");
    }

    #[test]
    fn back_leaves_the_page_then_closes() {
        let mut p = Profile::default();
        let mut m = Menu::default();
        m.open = true;
        m.nav(&mut p, Nav::Right);
        assert!(m.view(&p).rows.iter().any(|r| r.selected), "in a page");
        assert!(!m.back(), "first back: out of the page");
        assert!(m.open);
        assert!(m.back(), "second back: closed");
        assert!(!m.open);
    }

    #[test]
    fn no_page_ever_scrolls() {
        let mut p = Profile::default();
        let mut m = Menu::default();
        m.set_devices(vec!["wheel".into(), "pedals".into(), "shifter".into(), "pad".into()]);
        for (i, (name, items)) in pages().iter().enumerate() {
            let extra = if i == DEVICES_PAGE { 4 } else { 0 };
            assert!(items.len() + extra <= VISIBLE, "{name}: {} rows", items.len() + extra);
        }
        // and walking every row of every page never scrolls
        for page in 0..pages().len() {
            m.go_page(page);
            m.nav(&mut p, Nav::Right);
            for _ in 0..20 {
                let v = m.view(&p);
                assert!(!v.more_above && !v.more_below, "page {page} scrolled");
                m.nav(&mut p, Nav::Down);
            }
        }
    }

    #[test]
    fn clicks_select_flip_and_set() {
        let mut p = Profile::default();
        let mut m = Menu::default();
        let items = &pages()[0].1;
        let ffb = items.iter().position(|i| i.label == "Force feedback").unwrap();
        assert!(m.click(&mut p, ffb, None).changed);
        assert!(!p.settings.ffb, "a click flips a switch");
        let strength = items.iter().rposition(|i| i.label == "Strength").unwrap();
        assert!(m.click(&mut p, strength, Some(0.8)).changed);
        assert_eq!(p.settings.ffb_strength, 80, "a click on the bar sets the value there");
        assert!(m.view(&p).rows.iter().any(|r| r.selected && r.label == "Strength"));
        m.go_page(2);
        assert_eq!((m.view(&p).page, m.view(&p).on_tabs), (2, true));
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
    fn the_force_page_is_short_and_values_read_well() {
        let mut p = Profile::default();
        let mut m = Menu::default();
        go_to(&mut m, &mut p, 0, "Wheelbase maximum torque");
        assert_eq!(value(&mut m, &p, "Wheelbase maximum torque"), "4.0 Nm");
        m.nav(&mut p, Nav::Left);
        assert_eq!(p.settings.v3_wheelbase_nm10, 39);
        assert!(!m.view(&p).help.is_empty());
        let rows = pages()[0].1.iter().filter(|i| selectable(&i.kind)).count();
        assert!(rows <= 14, "{rows} rows on the force feedback page");
        let all: Vec<&str> = pages().iter().flat_map(|(_, items)| items.iter().map(|i| i.label)).collect();
        for gone in ["Force feedback model", "SAT strength", "Damper at speed", "Tyre build-up", "Prediction", "Smoothing"] {
            assert!(!all.contains(&gone), "{gone} is still in the menu");
        }
    }

    #[test]
    fn the_tuning_guide_answers_what_is_happening() {
        let mut p = Profile::default();
        let mut m = Menu::default();
        go_to(&mut m, &mut p, 5, "Lively or twitchy at speed");
        assert!(m.view(&p).help.contains("Damping"), "{}", m.view(&p).help);
        assert!(!m.nav(&mut p, Nav::Right).changed, "a guide entry changes nothing");
    }

    #[test]
    fn this_car_has_its_own_range() {
        let mut p = Profile::default();
        let mut m = Menu::default();
        m.set_car(0x0bba_2261);
        go_to(&mut m, &mut p, 2, "Range in this car");
        assert_eq!(value(&mut m, &p, "Range in this car"), "as all cars (630 deg)");
        assert!(m.view(&p).help.contains("315 deg each way"), "{}", m.view(&p).help);
        m.nav(&mut p, Nav::Right);
        assert_eq!(p.car(0x0bba_2261).range, 660);
        m.nav(&mut p, Nav::Left);
        m.nav(&mut p, Nav::Left);
        assert_eq!(p.car(0x0bba_2261).range, 600);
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
        // the devices have a page of their own (0.24.4)
        m.go_page(DEVICES_PAGE);
        let all: Vec<String> = m.view(&p).rows.into_iter().map(|r| r.label).collect();
        assert!(all.iter().any(|l| l == "Gudsen R3"), "{all:?}");
    }

    #[test]
    fn pad_buttons_cycle_by_name() {
        let mut p = Profile::default();
        let mut m = Menu::default();
        go_to(&mut m, &mut p, 4, "Pad: shift up");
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
        p.settings.steer_one_to_one = true;
        go_to(&mut m, &mut p, 2, "Steering ratio");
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
        go_to(&mut m, &mut p, 2, "Traction loss in this car");
        m.nav(&mut p, Nav::Left);
        assert!(p.cars.is_empty(), "left from stock stays stock");
        m.nav(&mut p, Nav::Right);
        m.nav(&mut p, Nav::Right);
        assert_eq!(p.car(banshee).traction, Some(1));
        assert_eq!(value(&mut m, &p, "Traction loss in this car"), "0.1");
        m.nav(&mut p, Nav::Left);
        m.nav(&mut p, Nav::Left);
        assert!(p.cars.is_empty(), "left past 0.0 is stock again");
        go_to(&mut m, &mut p, 2, "Engine power in this car");
        m.nav(&mut p, Nav::Right);
        assert_eq!(value(&mut m, &p, "Engine power in this car"), "+10% (x1.1)");
        m.nav(&mut p, Nav::Left);
        assert!(p.cars.is_empty());
        p.settings.steer_one_to_one = true; // the ratio rows apply with a fixed ratio
        go_to(&mut m, &mut p, 2, "Steering ratio in this car");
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
        go_to(&mut m, &mut p, 2, "Steering lock in this car");
        assert_eq!(value(&mut m, &p, "Steering lock in this car"), "stock");
        m.nav(&mut p, Nav::Right);
        assert_eq!(p.car(banshee).lock_pct, 110);
        for _ in 0..30 {
            m.nav(&mut p, Nav::Right);
        }
        assert_eq!(value(&mut m, &p, "Steering lock in this car"), "250%");
        for _ in 0..15 {
            m.nav(&mut p, Nav::Left);
        }
        assert_eq!(p.car(banshee).lock_pct, 0, "100% is stock");
        assert!(p.cars.is_empty());
        m.set_car(7);
        assert!(m.view(&p).rows.iter().any(|r| r.header && r.label == "This car: car 00000007"));
    }

    #[test]
    fn the_theme_cycles_through_the_six() {
        let mut p = Profile::default();
        let mut m = Menu::default();
        go_to(&mut m, &mut p, 4, "Menu theme");
        assert_eq!(value(&mut m, &p, "Menu theme"), "Blade");
        m.nav(&mut p, Nav::Left);
        assert_eq!(value(&mut m, &p, "Menu theme"), "Sunset strip");
        m.nav(&mut p, Nav::Right);
        m.nav(&mut p, Nav::Right);
        assert_eq!((p.settings.theme, value(&mut m, &p, "Menu theme").as_str()), (0, "Vice dusk"));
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
