//! The in-game tuning menu's model: pages of settings, a selection, and what each navigation does. Drawing and input
//! belong to the overlay and the device thread; this part is plain and tested.

use crate::gauge_place;
use crate::profile::{AxisRole, Profile, Settings};
use crate::tandem::Ask;

/// A button press in the menu.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Nav {
    Up,
    Down,
    Left,
    Right,
    /// Toggle a switch, or step a value up.
    Select,
    /// Take a control's button away (the Controls page).
    Clear,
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
    /// The car you are in: its name as a section title, and its own settings (kept in the profile per car).
    CarHeader,
    CarForce,
    CarRatio,
    CarLock,
    /// This car's rim range.
    CarRange,
    /// Extra engine power for this car.
    CarPower,
    /// Low-speed traction loss for this car.
    CarTraction,
    /// A tuning guide entry: its help says what to change.
    Guide,
    /// Does something at once; its value says what it stands at (`Menu::set_tandem`, `Menu::set_now`).
    Button(Action),
}

/// What a menu row asks the device thread to do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    SetupAll,
    SetupSteering,
    SetupPedals,
    SetupButtons,
    SetupShifter,
    /// Set up this control on its own.
    One(crate::wizard::Slot),
    /// The route and the tandem partner.
    Tandem(Ask),
    /// Four good, cold tyres on the car you are in.
    RepairTyres,
    /// Manual or automatic.
    Gearbox,
    /// The wheel off (a controller drives) or on again.
    WheelOnOff,
    /// Closes the wheel's force and opens it again.
    RestartForce,
    /// 20 seconds of the force into a file.
    RecordForce,
    /// This page was put back to default; how many settings that changed (to be said and logged).
    PageReset(&'static str, usize),
}

/// What the mod's own buttons stand at.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Now {
    pub wheel_on: bool,
    pub manual: bool,
}

impl Default for Now {
    fn default() -> Now {
        Now { wheel_on: true, manual: false }
    }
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
fn button(label: &'static str, help: &'static str, does: Action) -> Item {
    Item { label, help, kind: Kind::Button(does) }
}
fn guide(label: &'static str, help: &'static str) -> Item {
    Item { label, help, kind: Kind::Guide }
}
fn header(label: &'static str) -> Item {
    Item { label, help: "", kind: Kind::Header }
}
fn invert(label: &'static str, role: AxisRole) -> Item {
    Item { label, help: "Switch this if the control works backwards: left steers right, or a pedal is pressed when you let it go. Not set up yet? Do that on the Controls page first.", kind: Kind::Invert(role) }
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

/// The menu and gauge colour themes (the overlay draws them in this order; the settings file keeps the number, so new ones go last).
pub const THEMES: &[&str] = &["Vice dusk", "Outrun", "Miami nights", "Laser grid", "Sunset strip", "Blade", "Christmas", "Candy cane", "North Pole"];

/// The gauge's styles (the overlay draws them in this order).
pub const GAUGE_STYLES: &[&str] = &["full", "compact", "speed only", "rev strip", "Sunrise", "Cockpit", "Orbit", "Circuit", "Pulse", "Blades"];

/// The Controls page is a grid of its own (`crate::board`); the connected devices are listed below the items of Wheel &
/// pedals; Display shows the gauge while you choose one.
pub const CONTROLS_PAGE: usize = 0;
const DEVICES_PAGE: usize = 1;

/// The Reset this page button: under the rows, not one of them (some pages are full). As a selection and as a clicked item.
pub const RESET: usize = usize::MAX - 1;
/// What a reset leaves alone: what fits the player's own hardware, and which button does what. Wheel & pedals has no reset
/// for the same reason (inverted controls, the force's direction).
const KEPT: [&str; 6] = ["Wheel rotation", "Wheelbase maximum torque", "H-shifter", "Shift up button", "Shift down button", "Clutch button"];

fn resettable(item: &Item) -> bool {
    !matches!(item.kind, Kind::Header | Kind::CarHeader | Kind::Guide | Kind::Button(_) | Kind::Invert(_)) && !KEPT.contains(&item.label)
}
pub const DISPLAY_PAGE: usize = 14;

/// The pages, in the sidebar's order: setting up, how it feels, how it drives, the extras, help. A label is used once in the
/// whole menu, and says what the setting is without its page. A help says what you notice, which way to turn it, and
/// where to start; how it is worked out belongs in NOTES.md.
fn pages() -> [(&'static str, Vec<Item>); 16] {
    [
        ("Controls", Vec::new()),
        (
            "Wheel & pedals",
            vec![
                button("Wheel on or off", "Off: the wheel goes limp and does nothing, and a controller or the keyboard drives. You rarely need it: the wheel already rests by itself while you use one of those. There is a wheel button for it on the Controls page.", Action::WheelOnOff),
                header("Something works backwards?"),
                invert("Invert steering", AxisRole::Steering),
                invert("Invert throttle", AxisRole::Throttle),
                invert("Invert brake", AxisRole::Brake),
                invert("Invert clutch", AxisRole::Clutch),
                invert("Invert handbrake", AxisRole::Handbrake),
                switch!("Reverse force direction", "For a wheel that pushes away from the middle instead of back to it. The mod sets this by itself after you set up the steering, so you should rarely need it.", ffb_flip),
                header("Safety"),
                switch!("Force safety", "After a pause the forces come back over a second instead of all at once. If they ever spin the wheel to its end by themselves, they are cut for a moment. Drifting does not set it off.", ffb_safety),
                header("Connected now"),
            ],
        ),
        (
            "Steering",
            vec![
                header("How far you turn"),
                num!("Wheel rotation", "How far your wheel turns from end to end. Set this to the same number as in your wheel's own software (Pit House, G HUB, Fanalab, Thrustmaster panel). 900 works well.", wheel_rotation, 180, 1440, 30, "°"),
                Item {
                    label: "Steering mode",
                    help: "Same range: every car reaches full steering after the same turn of your wheel. Same ratio: like real cars, where one that can steer further needs more turning. The settings of the other mode are dimmed.",
                    kind: Kind::Choice {
                        get: |s| u32::from(s.steer_one_to_one),
                        set: |s, v| s.steer_one_to_one = v == 1,
                        options: &["Same range", "Same ratio"],
                    },
                },
                num!("Range: cars", "How far you turn, from full left to full right, in a car. Lower is quicker steering. 540 to 720 works well. One car on its own: This car page.", steer_range_car, 90, 1440, 30, "°"),
                num!("Range: bikes", "The same on a bike. 180 is a good start.", steer_range_bike, 90, 1440, 30, "°"),
                num!("Range: boats", "The same in a boat, or anything else without wheels. 360 is a good start.", steer_range_boat, 90, 1440, 30, "°"),
                num!("Ratio: all cars", "How many degrees you turn for each degree the front wheels turn. Lower is quicker steering. One car on its own: This car page.", steer_ratio, 4, 20, 1, ":1"),
                switch!("Soft lock", "You feel a firm stop where the car's steering ends, instead of turning on with no effect.", soft_lock),
                header("The steering wheel you see in the car"),
                switch!("Wheel in the car", "The steering wheel in the car turns exactly as far as yours. Wheel rotation above has to be right. Off: it moves the way the game does it.", cabin_wheel),
                switch!("Hands slide on the wheel", "On big turns the driver's hands let the rim slide through instead of crossing the arms. Needs Wheel in the car.", hands_slide),
                header("How your wheel reaches the game"),
                switch!("Direct inputs", "Your wheel and pedals drive the car directly. Off: the game thinks you use a controller, which is less exact.", direct_inputs),
                switch!("Raw steering", "Takes out the game's own steering help, so the car steers exactly as you do. Needs Direct inputs.", raw_steering),
                switch!("Brake via pad only", "Sends the brake pedal as a controller's trigger instead of directly. Leave this off unless the brake does not work with Direct inputs.", direct_brake_pad_only),
            ],
        ),
        (
            "Force feedback",
            vec![
                switch!("Force feedback", "Everything you feel in the wheel, on or off.", ffb),
                button("Restart force feedback", "Press this when the wheel went limp, for example after you switched to another window. The force is back about a second later.", Action::RestartForce),
                num!("Wheelbase maximum torque", "Set this first: the most your wheelbase can push, from its box or manual. Moza R3 3.9, R5 5.5, R9 9, CSL DD 8. Every force is measured against it.", v3_wheelbase_nm10, 10, 250, 1, "~1 Nm"),
                num!("Overall strength", "How strong everything is. The bar at the bottom shows the force now. If it often turns red, the wheel is at its limit and loses detail: lower this.", ffb_strength, 0, 100, 5, "%"),
                num!("Cornering for full force", "How hard you have to corner before the wheel pushes back fully. Higher = lighter steering, lower = heavier. 15 is a good start; 9.8 is a corner at 1 g.", v3_full_lat10, 30, 400, 5, "~1 m/s²"),
                header("How the steering feels"),
                num!("Weight transfer", "The steering gets heavier when you brake and the nose goes down, and lighter when you accelerate. In a slide it only ever makes it lighter. 100% is a good start.", v3_nose, 0, 200, 10, "%", "off"),
                num!("Damping", "Slows down quick movements of the wheel. Raise it a little if the wheel shakes or feels nervous at speed; too much feels like thick oil.", v3_viscous, 0, 100, 1, "~3 Nm", "off"),
                num!("Steering friction", "A small steady resistance while you turn, like a real steering column. It lets go when the tyres turn the wheel by themselves.", v3_resist, 0, 150, 5, "~2 Nm", "off"),
                header("When the front tyres slide"),
                num!("Weight left in a slide", "How much of the steering force stays once the front tyres have lost their grip. Lower = lighter countersteering. Higher = more weight in your hands.", v3_fade_min, 0, 100, 5, "%"),
                num!("Goes light after", "How far past their best grip the front tyres slide before the wheel is fully light. Lower = it warns you sooner. Higher = it fades more slowly.", v3_fade_end, 105, 400, 5, "%"),
            ],
        ),
        (
            "Sim feel",
            vec![
                header("The steering"),
                switch!("Sim steering", "The wheel pulls the way it does in Assetto Corsa and other sims: steady into the countersteer, and easing off just before the front slides. Weight transfer and the two slide settings on the Force feedback page do nothing while it is on.", sim_steering),
                num!("Caster", "Only with Sim steering. How far the front suspension leans back. Higher = heavier, and it pulls harder into the countersteer. Lower = lighter, with a clearer warning before the front slides. 5 is a good start.", caster10, 0, 120, 5, "~1°"),
                header("The road"),
                num!("Road feel", "What the front wheels roll over: small on an uneven road, more on grass and dirt, a knock from a kerb. A flat road stays quiet. On a wet road the wheel goes light sooner and gets its weight back when it grips. 100% is a good start.", ffb_road, 0, 200, 10, "%", "off"),
                num!("Left/right tug", "The wheel pulls to one side when one front tyre grips or brakes harder than the other, for example with one wheel on the grass. Only a little in a slide. 100% is a good start.", ffb_tug, 0, 200, 10, "%", "off"),
                header("The car"),
                num!("Rear slide", "A light pull toward the countersteer that builds while the rear steps out and lets go as you catch it. Almost nothing in a steady drift. 100% is a good start.", ffb_rear, 0, 200, 10, "%", "off"),
                num!("Parked weight", "How heavy the wheel is when the car stands still or crawls. Gone once you drive. Its details are on the Force details page.", v3_scrub, 0, 200, 10, "%", "off"),
            ],
        ),
        (
            "Force details",
            vec![
                header("Smoothness"),
                switch!("Fill in the force", "The game gives a new force 25 to 60 times a second. On: the wheel glides from one to the next. Off: it jumps, which can feel notchy at a low frame rate. The force comes a few hundredths of a second later.", v3_glide),
                num!("Force smoothing", "Rounds off the small steps in the force, which some wheels turn into a notchy, gear-like feel. 20 to 40 ms helps; higher feels softer and a little later.", v3_smooth_ms, 0, 60, 5, " ms", "off"),
                button("Record the force", "Records 20 seconds of the wheel, the game's tyre force and what the wheel was sent, into force-data.csv beside the log. It starts 5 seconds after you press it, so close the menu and drive. The force itself does not change.", Action::RecordForce),
                header("Damping and Steering friction"),
                num!("Damping at most", "The most that Damping may push against you, however fast you turn.", v3_viscous_max, 0, 300, 5, "~2 Nm", "off"),
                num!("Friction starts at", "How fast the wheel has to turn before Steering friction begins.", v3_resist_from, 0, 200, 1, "°/s"),
                num!("Friction full at", "How fast the wheel turns when Steering friction is at its full strength.", v3_resist_full, 5, 400, 5, "°/s"),
                num!("Friction lets go above", "Steering friction lets go when the tyres turn the wheel. Below this small force it never does.", v3_resist_deadband, 0, 100, 1, "~2 Nm"),
                header("Parked weight"),
                num!("Parked: builds up", "How quickly the parked wheel gets heavy as you start to turn it.", v3_scrub_stiff, 1, 300, 1, "~2 Nm/°"),
                num!("Parked: at most", "How heavy it gets before the tyres give way and slide on the spot. Lower it if turning while parked is tiring.", v3_scrub_break, 5, 400, 5, "~2 Nm"),
                num!("Parked: lets go after", "How far the car has to roll before that weight is gone.", v3_scrub_relax, 5, 300, 5, "~2 m"),
                num!("Parked: full below", "The parked weight is at its strongest below this speed. 1 m/s is about 2 mph.", v3_scrub_full10, 0, 50, 1, "~1 m/s"),
                num!("Parked: gone above", "There is no parked weight above this speed. 1 m/s is about 2 mph.", v3_scrub_zero10, 1, 100, 1, "~1 m/s"),
            ],
        ),
        (
            "Effects",
            vec![
                switch!("All effects", "All the effects below, on or off together. Your values stay. Sim feel is not touched by it.", ffb_effects),
                header("Feel the car"),
                num!("Engine", "A soft beat in the wheel while the engine idles, and a finer one when you give gas at high revs. Almost nothing at a steady speed, nothing in electric cars. 100% is meant to be light.", ffb_engine, 0, 200, 10, "%", "off"),
                num!("Gear shifts", "A thump with every gear, harder at high revs. A gear that does not go in grinds.", ffb_shift, 0, 200, 10, "%", "off"),
                num!("Landings", "A thump when the car comes down after a jump, harder the higher it was.", ffb_landing, 0, 200, 10, "%", "off"),
                num!("Collisions", "A knock when the car hits something.", v3_collision, 0, 200, 10, "%", "off"),
                num!("Flat tyres", "A flat front tyre pulls the wheel to its side and thumps as it rolls. On the bare rim it pulls harder and grinds. A flat rear tyre is only faint.", ffb_flat, 0, 200, 10, "%", "off"),
                num!("Nitrous kick", "A short shudder when the nitrous fires.", ffb_nitrous, 0, 200, 10, "%", "off"),
            ],
        ),
        (
            "This car",
            vec![
                Item { label: "This car", help: "", kind: Kind::CarHeader },
                Item {
                    label: "Force in this car",
                    help: "Makes the wheel heavier or lighter in this car only. 100% is the same as in every other car.",
                    kind: Kind::CarForce,
                },
                Item {
                    label: "Range in this car",
                    help: "How far you turn from full left to full right, in this car only. Lower is quicker steering. Usual: the same as in every other car (all the way left).",
                    kind: Kind::CarRange,
                },
                Item {
                    label: "Ratio in this car",
                    help: "How many degrees you turn for each degree the front wheels turn, in this car only. Lower is quicker steering. Usual: the same as in every other car (all the way left).",
                    kind: Kind::CarRatio,
                },
                Item {
                    label: "Steering angle",
                    help: "How far the front wheels can turn, against the car as it came. Drift cars want more. Some cars share their setup with others; those are left alone.",
                    kind: Kind::CarLock,
                },
                Item {
                    label: "Engine power",
                    help: "Extra engine power for this car. It goes back to normal when you get out.",
                    kind: Kind::CarPower,
                },
                Item {
                    label: "Wheelspin",
                    help: "How easily the tyres spin when you put the power down at low speed. 0 is none, 1 is a typical car, 3 to 5 is for power slides. Stock: the car as it came (all the way left). Some cars share their setup with others; those are left alone.",
                    kind: Kind::CarTraction,
                },
            ],
        ),
        (
            "Gearbox",
            vec![
                button("Manual or automatic", "Switches the gearbox now. Both paddles together do the same while you drive, and so does the Shift mode button from the Controls page.", Action::Gearbox),
                switch!("Start in manual", "The gearbox starts in manual every time you start the game.", start_manual),
                switch!("Automatic off the wheel", "Drive in manual, grab the keyboard or a controller, and the gearbox goes to automatic by itself. Steer or press a pedal on the wheel again and you are back in manual. Off: it stays in manual.", auto_away),
                switch!("Paddles shift directly", "The paddles change gear. Off: they act as controller buttons.", paddles_direct),
                Item {
                    label: "H-shifter",
                    help: "Whether you need the clutch to change gear with an H-shifter. With the clutch pressed, the gear changes when you let the pedal up. Clutch needed: a gear without it leaves you in neutral. The paddles work too, until you move the lever again.",
                    kind: Kind::Choice { get: |s| s.h_shifter.min(2), set: |s, v| s.h_shifter = v, options: &["Off (paddles)", "No clutch needed", "Clutch needed"] },
                },
                switch!("Quick shifts", "Cuts out the time the game waits inside every gear change, up to a third of a second in slow cars. For paddles, the H-shifter and a controller, in manual only.", quick_shifts),
                switch!("Blip on downshifts", "The engine gets a short burst of gas by itself when you shift down, so its revs fit the lower gear. The wheels are let go for that moment. For paddles and a controller, in manual only.", auto_blip),
                switch!("Rev-matched shifts", "Only with the H-shifter on Clutch needed. A gear also goes in without the clutch when the revs fit it. Going up: lift, pull into neutral, let the revs fall. Going down: give some gas in neutral. Paddles never need this.", rev_match),
                header("Clutch pedal"),
                Item {
                    label: "Clutch bite point",
                    help: "How far down the pedal goes before the engine lets go of the wheels.",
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
                num!("Gradual clutch", "The clutch takes hold bit by bit over this much of the pedal, so you can let it slip. Off: it takes hold all at once. 30% is a good start. Only in manual, and the engine never stalls.", clutch_bite, 0, 80, 10, "%", "off"),
                header("On a controller"),
                Item {
                    label: "Shift up button",
                    help: "A short tap shifts up. Held longer, the button does what it does in the game.",
                    kind: Kind::Choice { get: |s| button_index(&s.pad_shift_up), set: |s, v| s.pad_shift_up = PAD_BUTTONS[v as usize].into(), options: PAD_BUTTONS },
                },
                Item {
                    label: "Shift down button",
                    help: "A short tap shifts down. Held longer, the button does what it does in the game.",
                    kind: Kind::Choice { get: |s| button_index(&s.pad_shift_down), set: |s, v| s.pad_shift_down = PAD_BUTTONS[v as usize].into(), options: PAD_BUTTONS },
                },
                Item {
                    label: "Clutch button",
                    help: "Hold it for the clutch, in manual.",
                    kind: Kind::Choice { get: |s| clutch_index(&s.pad_clutch), set: |s, v| s.pad_clutch = CLUTCH_BUTTONS[v as usize].into(), options: CLUTCH_BUTTONS },
                },
            ],
        ),
        (
            "Everyday driving",
            vec![
                header("Speed limit and cruise"),
                Item {
                    label: "Speed limit",
                    help: "Limiter: the car will not go faster than the road's speed limit. Cruise: let go of the gas and the car holds that speed, and slows, stops and pulls away with the traffic ahead. The brake ends it, the gas starts it again. It does not see red lights or people.",
                    kind: Kind::Choice { get: |s| s.speed_limit.min(2), set: |s, v| s.speed_limit = v, options: &["Off", "Limiter", "Cruise"] },
                },
                Item {
                    label: "Over or under the limit",
                    help: "How much faster or slower than the road's limit you want to go. The Limit +5 and Limit -5 buttons change it as you drive (Controls page).",
                    kind: Kind::Choice { get: |s| s.limit_offset.min(12), set: |s, v| s.limit_offset = v, options: &crate::cruise::OFFSETS },
                },
                num!("Cruise speeds up", "How briskly cruise gets up to speed. 1.50 is relaxed.", cruise_accel, 50, 400, 25, "~2 m/s²"),
                num!("Cruise slows down", "How briskly cruise comes down to a lower limit.", cruise_decel, 50, 400, 25, "~2 m/s²"),
                header("In the car"),
                switch!("Blinkers cancel", "A blinker goes off by itself once you have straightened up after the turn.", blinker_cancel),
                switch!("Auto start", "The engine starts by itself when you get in. Off: press the gas to start it. Does nothing while Ignition button is on.", auto_start),
                switch!("Ignition button", "Your wheel starts and stops the engine only with the Ignition button (set one on the Controls page), standing still with the brake pressed, or the clutch in manual. The engine keeps running when you get out. Off: Auto start or the gas starts it.", manual_ignition),
                header("On foot"),
                switch!("Walk with pedals", "The gas pedal walks forward, the brake or clutch walks back.", foot_pedals_walk),
                switch!("Turn with wheel", "Your wheel turns you around.", foot_wheel_turns),
            ],
        ),
        (
            "Drifting",
            vec![
                switch!("Drift tyres", "Less grip, so the car slides easily. The grip is back when you switch it off or get out. Also a wheel button (Controls page), or on a controller: left, right, left, right, LB, RB, LB, RB.", drift_tyres),
                num!("Gradual handbrake", "A handbrake lever brakes by how far you pull it, instead of all or nothing: a little to set the angle, all the way to lock the rear wheels. The number is the force at a full pull, against the car's own. 100% is a good start. The gauge says REARS LOCKED while they stand still. Needs Direct inputs.", handbrake_pull, 0, 300, 10, "%", "off"),
                switch!("Drift score", "Points for angle and speed while the rear slides. Changing direction keeps the run going; a spin or a crash loses it. Front, rear and all-wheel drive are scored fairly against each other.", drift_score),
                header("Tyre heat"),
                switch!("Tyre heat", "Sliding and wheelspin heat each tyre, rolling cools it. A hot tyre loses grip, and if you keep pushing, the pressure inside builds until it bursts. The gauge shows it. Drift tyres last longest; road, track, muscle, off-road and vintage tyres go sooner. Bulletproof tyres never burst.", tyre_heat),
                num!("Tyre life", "How many seconds of drifting a set of tyres lasts. Only sliding counts; a rest gives a third of its time back. 180 is 3 minutes. Drift tyres, and tyres the game does not name, last that long. Road and track tyres last about two thirds of it, vintage ones half.", tyre_secs, 10, 1800, 10, " s"),
                Item {
                    label: "A burst tyre",
                    help: "To the rim: the tyre comes off and you drive on the bare rim. Goes flat: the tyre stays on, without air.",
                    kind: Kind::Choice { get: |s| s.tyre_burst.min(1), set: |s, v| s.tyre_burst = v, options: crate::tyre_heat::BURSTS },
                },
                button("Repair tyres", "Four good, cold tyres again, on the spot, also after a shooting. There is a wheel button for it on the Controls page. Works with Tyre heat off too.", Action::RepairTyres),
                header("Drift partner"),
                button("1. Record a route", "Press, close the menu and drive the route the way the partner should. For a lap, drive on past your start until it says recorded. Standing still for 5 seconds, or pressing this again, ends it. A new route replaces the old one.", Action::Tandem(Ask::Record)),
                switch!("Copy of your car", "The partner drives a copy of your car: same paint, parts and engine power. Off: it takes a car that stands nearby.", partner_copy),
                button("2. Partner's car", "Puts the partner's car and its driver 10 metres in front of you: leave room there. With Copy of your car off it takes the car you got out of last, or else the nearest one.", Action::Tandem(Ask::Car)),
                button("3. Partner drives", "Be near the start of the route. It counts to four, then the partner drifts it after your recording. It steers by itself and keeps to your line, a little different each lap. Leave it a metre of room on both sides: it does not see walls. Press again to stop it.", Action::Tandem(Ask::Go)),
                num!("Partner speed", "How fast it drives, against your recording. Stay close to 100%: a slide only works near the speed it was driven at, so it keeps between 85 and 110% while it copies you.", partner_speed, 50, 130, 5, "%"),
                button("Let the partner go", "Takes the partner's car and driver away. If they came from the street, the game gets them back.", Action::Tandem(Ask::LetGo)),
            ],
        ),
        (
            "Turbo & cheats",
            vec![
                header("Turbo"),
                switch!("Anti-lag", "The turbo builds pressure about twice as fast and keeps it when you lift, so the power is there when you are back on the gas. Clutch kicks build some too. Never more than the car's own full pressure. For cars with a turbo, or with Added boost.", hold_boost),
                num!("Bleed-off time", "With Anti-lag: how long a full turbo takes to empty when you are off the gas. Longer keeps more for later.", bleed_secs, 1, 30, 1, " s"),
                num!("Added boost", "Extra power that comes and goes with the turbo, about 7% for each psi: 15 psi doubles the engine, 30 is three times, 45 is wild. Works in cars without a turbo too. It adds to Engine power on the This car page.", added_psi, 0, 45, 1, " psi", "off"),
                header("Cheats"),
                switch!("Nitrous in any car", "Every car you drive has nitrous, and it fills up again every 10 seconds. Fire it with the Nitrous button (Controls page) or the left stick click. On a controller: up, up, right, right, LB, LB, RB, RB.", nitrous_any),
                switch!("Insane reverse", "The brake throws the car into reverse at any speed. Not for sensible people.", insane_reverse),
            ],
        ),
        (
            "Weather & smoke",
            vec![
                header("Weather"),
                switch!("Rain", "Makes it rain and keeps it raining until you switch it off; then the weather carries on by itself. Also a wheel button (Controls page), or on a controller: up, down, up, down, LB, RB, LB, RB.", rain),
                Item {
                    label: "Rain strength",
                    help: "How hard it rains.",
                    kind: Kind::Choice { get: |s| s.rain_level.min(2), set: |s, v| s.rain_level = v, options: crate::extras::RAIN_LEVELS },
                },
                num!("Ground wetness", "How wet the roads are, with puddles, even without rain. The tyres have less grip on it. Automatic: the game decides. You feel it in the wheel through Road feel on the Sim feel page.", wet_road, 0, 100, 10, "%", "automatic"),
                header("Tyre smoke"),
                Item {
                    label: "Tyre smoke",
                    help: "More smoke from your tyres when they spin or slide, and how much of it. Which smoke it is: the next line.",
                    kind: Kind::Choice { get: |s| s.smoke.min(3), set: |s, v| s.smoke = v, options: crate::smoke::AMOUNTS },
                },
                Item {
                    label: "Kind of smoke",
                    help: "3D smoke: real clouds that swirl around the car. It needs FSR chosen as the upscaler in jaxe's launcher, or FSR or DLSS in WingVIn, and costs some frame rate while there is smoke. The game's own, fuller: the game's tyre smoke, more of it the harder a tyre slides. It needs no FSR.",
                    kind: Kind::Choice { get: |s| s.smoke_kind.min(1), set: |s, v| s.smoke_kind = v, options: crate::smoke::KINDS },
                },
                switch!("Dirt, grass and spray", "With the 3D smoke: dust and clods from dirt, sand, blades of grass, gravel, and spray from a wet road. How much goes by Tyre smoke. While driving off the road or in the wet it costs the frame rate of the 3D smoke all the time.", smoke_ground),
                switch!("3D smoke replaces the game's", "Only the 3D smoke is seen while it is drawn, not the game's own on top of it. While it is on, other cars' tyres do not smoke either.", smoke_only),
                num!("Smoke brightness", "For the 3D smoke. Lower it if the smoke seems to glow, raise it if it looks dirty.", smoke_bright, 40, 200, 10, "%"),
            ],
        ),
        (
            "Camera & slow-mo",
            vec![
                header("Camera"),
                switch!("Drift camera", "Behind the car, the camera looks where you are really going instead of where the nose points. Move the mouse or the right stick and the view is yours; it eases back after a short rest.", drift_camera),
                num!("Drift camera angle", "How far the camera turns into the slide. 100% looks straight along your path, lower stays closer to behind the car.", drift_camera_share, 20, 100, 10, "%"),
                num!("Head movement", "In first person the driver's head turns into corners and slides, and moves with the braking and the gas. 100% is a good start; lower it if it makes you queasy.", moving_first_person, 0, 150, 10, "%", "off"),
                header("Slow motion"),
                switch!("Slow motion button", "Lets the Slow motion button work (set it on the Controls page): one press slows the game down, the next ends it. Only in a car.", slow_motion),
                num!("Slow motion speed", "How fast the game runs in slow motion. 50% is half speed.", slow_percent, 20, 90, 10, "%"),
            ],
        ),
        (
            "Display",
            vec![
                header("Gauge"),
                switch!("Show the gauge", "The gauge on your screen.", overlay),
                Item {
                    label: "Gauge style",
                    help: "The first four are plain. Sunrise: a sun that climbs with the revs. Cockpit: a rev arc with pedals, tyres and cornering. Orbit: rings. Circuit: glowing traces. Pulse: the last seconds of your driving. Blades: rising rev blades.",
                    kind: Kind::Choice { get: |s| s.gauge_style.min(GAUGE_STYLES.len() as u32 - 1), set: |s, v| s.gauge_style = v, options: GAUGE_STYLES },
                },
                Item {
                    label: "Gauge colours",
                    help: "For the six styles from Sunrise to Blades. As menu: the same colours as this menu. Heat: cool at idle, glowing at the redline. Christmas: green, gold, then red. Candy cane: mint, white, then red. North Pole: green, ice, then red.",
                    kind: Kind::Choice { get: |s| s.dash_colours.min(crate::theme::DASH_COLOURS.len() as u32 - 1), set: |s, v| s.dash_colours = v, options: crate::theme::DASH_COLOURS },
                },
                Item {
                    label: "Gauge position",
                    help: "Where it sits on the screen. Or pull the gauge itself with the mouse while you are here in the menu: that makes it Anywhere.",
                    kind: Kind::Choice { get: |s| s.gauge_pos, set: |s, v| s.gauge_pos = v, options: &gauge_place::PLACES },
                },
                num!("Gauge across", "With Gauge position on Anywhere: 0% is the left edge of the screen, 100% the right edge.", gauge_x, 0, 1000, 5, "~1%"),
                num!("Gauge down", "With Gauge position on Anywhere: 0% is the top of the screen, 100% the bottom.", gauge_y, 0, 1000, 5, "~1%"),
                Item {
                    label: "Gauge grid",
                    help: "Off: the gauge goes exactly where you pull it. With a grid it jumps to the nearest line, which makes it easy to line up. The two settings above step along the same lines.",
                    kind: Kind::Choice { get: |s| s.gauge_grid.min(gauge_place::GRIDS.len() as u32 - 1), set: |s, v| s.gauge_grid = v, options: &gauge_place::GRIDS },
                },
                num!("Gauge size", "How big it is.", gauge_size, 50, 200, 10, "%"),
                switch!("Speed in km/h", "Off: mph.", speed_kmh),
                switch!("Force meter", "A slim bar under the gauge: how hard the wheel pushes now, left and right. The two marks are the hardest push of the last seconds. Red for a second: the force was at its limit and lost detail. Then raise Cornering for full force, or lower Overall strength.", force_meter),
                header("Menu"),
                Item {
                    label: "Menu theme",
                    help: "The colours of this menu and the gauge. Blade has a colour of its own for each part of the menu. Three are for Christmas: Christmas is green and gold, Candy cane red and white, North Pole a blue night.",
                    kind: Kind::Choice { get: |s| s.theme.min(THEMES.len() as u32 - 1), set: |s, v| s.theme = v, options: THEMES },
                },
            ],
        ),
        (
            "Help",
            vec![
                guide("Start here", "1) Controls page: Everything. 2) Force feedback page: Wheelbase maximum torque, as on your wheelbase's box. 3) Steering page: Wheel rotation, the same as in your wheel's software. 4) Drive, then change one thing at a time."),
                guide("Pushes away from the middle", "Wheel & pedals page: switch Reverse force direction."),
                guide("Too heavy", "Force feedback page: raise Cornering for full force (15 to 18 or 20), or lower Overall strength. Check that Wheelbase maximum torque is right for your wheelbase."),
                guide("Too light", "Force feedback page: lower Cornering for full force (15 to 12), or raise Overall strength."),
                guide("Notchy, like turning a gear", "Force details page: switch on Fill in the force. Still there: Force smoothing 10 ms, 20 at most; more makes the force late."),
                guide("Nervous or shaking at speed", "Force details page: raise Force smoothing (20 to 30 or 40 ms) first. Then Force feedback page: a little more Damping (0.005 to 0.007). Only one car: lower Force in this car on the This car page."),
                guide("Numb, no feeling for the road", "Sim feel page: raise Road feel. Force feedback page: a little less Damping."),
                guide("Too much buzzing on rough roads", "Sim feel page: lower Road feel. Effects page: lower Engine."),
                guide("Kerbs and crashes too hard", "Sim feel page: lower Road feel. Effects page: lower Collisions (50 to 25%)."),
                guide("Too light or too heavy in a slide", "Force feedback page: Weight left in a slide. Lower (70 to 50%) makes countersteering lighter, higher keeps more weight. Weight transfer also makes a slide lighter. With Sim steering on: Caster on the Sim feel page instead."),
                guide("No warning before the front slides", "Force feedback page: lower Goes light after (150 to 125%). With Sim steering on: lower Caster on the Sim feel page."),
                guide("Too heavy when parked", "Sim feel page: lower Parked weight. Or Force details page: lower Parked: at most (1.00 to 0.60 Nm)."),
                guide("Steering too slow or too quick", "Steering page: Range: cars. Lower is quicker; 540 to 720 works well. Only one car: Range in this car on the This car page."),
                guide("Only one car feels wrong", "Get in it and open the This car page. What you set there is kept for that car alone."),
                guide("Something does not work", "Send the file bin\\mods\\wheel_gearbox\\wheel-gearbox.log, with the car, what happened and which wheel you have. Your settings are in it. Played again since? The drive before is wheel-gearbox-1.log."),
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
    /// The item this row shows on its page (for a click; `usize::MAX` for the device list).
    pub item: usize,
    /// Does nothing with the current settings: drawn dimmed, skipped.
    pub inactive: bool,
    /// A button or a help entry: nothing to change with left and right.
    pub button: bool,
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
    /// The Reset this page button, on pages that have one.
    pub reset: Option<Reset>,
    /// The Controls page, in place of rows.
    pub board: Option<crate::board::Board>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Reset {
    pub selected: bool,
    /// Pressed once: the next press does it.
    pub sure: bool,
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
    devices: Vec<crate::mapper::DeviceSnapshot>,
    /// What a running setup asks for now.
    asking: Option<(String, Option<u32>)>,
    /// The car's steering lock now (degrees), for the steering ratio's explanation.
    lock_deg: f32,
    /// The car you are in: its model hash (0 none) and name.
    car: u32,
    /// What the route's and the partner's buttons stand at.
    tandem: crate::tandem::Rows,
    /// What the mod's own buttons stand at.
    now: Now,
    /// Reset this page was pressed once and asks if you are sure.
    sure: bool,
}

fn selectable(k: &Kind) -> bool {
    !matches!(k, Kind::Header | Kind::CarHeader)
}

/// Whether a setting does anything with the others as they are: those that do not are dimmed and skipped.
fn applies(label: &str, s: &Settings) -> bool {
    match label {
        "Range: cars" | "Range: bikes" | "Range: boats" | "Range in this car" => !s.steer_one_to_one,
        "Ratio: all cars" | "Ratio in this car" => s.steer_one_to_one,
        "Hands slide on the wheel" => s.cabin_wheel,
        "Bleed-off time" => s.hold_boost,
        "Caster" => s.sim_steering,
        "Engine" | "Gear shifts" | "Landings" | "Collisions" | "Flat tyres" | "Nitrous kick" => s.ffb_effects,
        "Force meter" => s.overlay,
        "Auto start" => !s.manual_ignition,
        "Rev-matched shifts" => s.h_shifter == crate::hshifter::WITH_CLUTCH,
        "Tyre life" | "A burst tyre" => s.tyre_heat,
        "Gauge across" | "Gauge down" => s.gauge_pos == gauge_place::ANYWHERE,
        "Weight transfer" | "Weight left in a slide" | "Goes light after" => !s.sim_steering,
        _ => true,
    }
}

/// The two that move the gauge: they step along its grid.
fn on_the_grid(label: &str) -> bool {
    matches!(label, "Gauge across" | "Gauge down")
}

/// The gauge pulled with the mouse: there it stays.
pub fn move_gauge(s: &mut Settings, at: [u32; 2]) -> Outcome {
    let was = (s.gauge_pos, s.gauge_x, s.gauge_y);
    (s.gauge_pos, s.gauge_x, s.gauge_y) = (gauge_place::ANYWHERE, at[0], at[1]);
    Outcome { changed: was != (s.gauge_pos, s.gauge_x, s.gauge_y), action: None }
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
    /// Back (Backspace or a controller's B): out of a page to the page list; from the page list, the menu
    /// closes. Returns whether it closed.
    pub fn back(&mut self) -> bool {
        self.sure = false;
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
        self.sure = false;
    }

    pub fn set_devices(&mut self, devices: Vec<crate::mapper::DeviceSnapshot>) {
        self.devices = devices;
    }

    pub fn set_asking(&mut self, asking: Option<(String, Option<u32>)>) {
        self.asking = asking;
    }

    pub fn set_lock(&mut self, deg: f32) {
        self.lock_deg = deg;
    }

    /// The car you are in, by its model hash (0 when on foot or not known).
    pub fn set_car(&mut self, hash: u32) {
        self.car = hash;
    }

    pub fn set_tandem(&mut self, rows: crate::tandem::Rows) {
        self.tandem = rows;
    }

    pub fn set_now(&mut self, now: Now) {
        self.now = now;
    }

    fn has_reset(&self) -> bool {
        match self.page {
            CONTROLS_PAGE | DEVICES_PAGE => false,
            page => {
                let items = &pages()[page].1;
                items.iter().any(resettable) && (self.car != 0 || !items.iter().any(|i| matches!(i.kind, Kind::CarHeader)))
            }
        }
    }

    /// Reset this page: the first press asks, the second does it.
    fn press_reset(&mut self, p: &mut Profile) -> Outcome {
        self.sel = Some(RESET);
        self.sure = !self.sure;
        if self.sure {
            return Outcome::default();
        }
        let (name, items) = &pages()[self.page];
        let standard = Settings::standard();
        let mut n = 0;
        for item in items.iter().filter(|i| resettable(i)) {
            let s = &mut p.settings;
            match &item.kind {
                Kind::Number { get, set, .. } | Kind::Choice { get, set, .. } => {
                    n += usize::from(get(s) != get(&standard));
                    set(s, get(&standard));
                }
                Kind::Switch { get, set } => {
                    n += usize::from(get(s) != get(&standard));
                    set(s, get(&standard));
                }
                _ => {
                    let (before, new) = (p.car(self.car), crate::profile::CarTune::default());
                    p.set_car(self.car, &crate::cars::label(self.car), |c| match item.kind {
                        Kind::CarForce => c.force = new.force,
                        Kind::CarRatio => c.steer_ratio = new.steer_ratio,
                        Kind::CarLock => c.lock_pct = new.lock_pct,
                        Kind::CarRange => c.range = new.range,
                        Kind::CarPower => c.power = new.power,
                        Kind::CarTraction => c.traction = new.traction,
                        _ => {}
                    });
                    n += usize::from(p.car(self.car) != before);
                }
            }
        }
        Outcome { changed: n > 0, action: Some(Action::PageReset(name, n)) }
    }

    /// A page clicked in the sidebar.
    pub fn go_page(&mut self, page: usize) {
        self.sure = false;
        if page < pages().len() && page != self.page {
            self.page = page;
            self.top = 0;
        }
        self.sel = None;
    }

    /// A row clicked: selects it; a switch flips, a choice moves on, a button starts. `frac`, where on a
    /// slider's bar (0..1), sets a number there.
    pub fn click(&mut self, p: &mut Profile, item: usize, frac: Option<f32>) -> Outcome {
        if item == RESET {
            return if self.has_reset() { self.press_reset(p) } else { Outcome::default() };
        }
        self.sure = false;
        if self.page == CONTROLS_PAGE {
            self.sel = Some(item).filter(|i| crate::board::place(*i).is_some());
            return self.nav(p, Nav::Select);
        }
        let pages = pages();
        let Some(it) = pages[self.page].1.get(item) else { return Outcome::default() };
        if !selectable(&it.kind) || !applies(it.label, &p.settings) {
            return Outcome::default();
        }
        self.sel = Some(item);
        match (&it.kind, frac) {
            (Kind::Number { get, set, min, max, step, .. }, Some(f)) => {
                let s = &mut p.settings;
                let raw = *min as f32 + (*max - *min) as f32 * f.clamp(0.0, 1.0);
                let v = (min + (((raw - *min as f32) / *step as f32).round() as u32) * step).clamp(*min, *max);
                let v = if on_the_grid(it.label) { gauge_place::snap(v, s.gauge_grid) } else { v };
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
            (Kind::Button(_), _) => self.nav(p, Nav::Select),
            _ => Outcome::default(),
        }
    }

    fn nav_board(&mut self, p: &mut Profile, at: usize, n: Nav) -> Outcome {
        use crate::board::{self, Place};
        self.sel = board::step(at, n);
        match (n, board::place(at)) {
            (Nav::Select, Some(Place::Guided(_, a))) => Outcome { changed: false, action: Some(a) },
            (Nav::Select, Some(Place::Control(_, slot))) => Outcome { changed: false, action: Some(Action::One(slot)) },
            (Nav::Clear, Some(Place::Control(_, slot))) => Outcome { changed: board::clear(p, slot), action: None },
            _ => Outcome::default(),
        }
    }

    /// Takes the button of a clicked control away.
    pub fn click_clear(&mut self, p: &mut Profile, item: usize) -> Outcome {
        if self.page != CONTROLS_PAGE || crate::board::place(item).is_none() {
            return Outcome::default();
        }
        self.nav_board(p, item, Nav::Clear)
    }

    /// Applies a press. Returns what changed.
    pub fn nav(&mut self, p: &mut Profile, n: Nav) -> Outcome {
        let pages = pages();
        let items = &pages[self.page].1;
        if let (CONTROLS_PAGE, Some(at)) = (self.page, self.sel) {
            return self.nav_board(p, at, n);
        }
        if self.sel == Some(RESET) && n == Nav::Select && self.has_reset() {
            return self.press_reset(p);
        }
        self.sure = false;
        let order: Vec<usize> = (0..items.len()).filter(|&i| selectable(&items[i].kind) && applies(items[i].label, &p.settings)).collect();
        let pos = self.sel.and_then(|s| order.iter().position(|&i| i == s));
        match n {
            // On the sidebar: up and down turn the pages, right or A goes into the page.
            Nav::Up | Nav::Down if self.sel.is_none() => {
                let k = pages.len();
                self.page = if n == Nav::Up { (self.page + k - 1) % k } else { (self.page + 1) % k };
                self.top = 0;
                Outcome::default()
            }
            Nav::Right | Nav::Select if self.sel.is_none() => {
                self.sel = if self.page == CONTROLS_PAGE { Some(0) } else { order.first().copied() };
                Outcome::default()
            }
            Nav::Clear => Outcome::default(),
            Nav::Left if self.sel.is_none() => Outcome::default(),
            // In a page: up from the first row goes back to the sidebar; down stops at the last row.
            Nav::Up => {
                self.sel = match pos {
                    None if self.sel == Some(RESET) => order.last().copied(),
                    None | Some(0) => None,
                    Some(k) => Some(order[k - 1]),
                };
                Outcome::default()
            }
            Nav::Down => {
                self.sel = match pos {
                    None if self.sel == Some(RESET) => self.sel,
                    None => order.first().copied(),
                    Some(k) if k + 1 == order.len() && self.has_reset() => Some(RESET),
                    Some(k) => Some(order[(k + 1).min(order.len() - 1)]),
                };
                Outcome::default()
            }
            _ => {
                let Some(i) = self.sel.filter(|&i| i < items.len()) else { return Outcome::default() };
                let dir: i64 = if n == Nav::Left { -1 } else { 1 };
                if let Kind::Button(a) = items[i].kind {
                    // only a press: left and right change values, and there is none here
                    return Outcome { changed: false, action: (n == Nav::Select).then_some(a) };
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
                    Kind::Header | Kind::CarHeader | Kind::CarForce | Kind::CarRatio | Kind::CarLock | Kind::CarRange | Kind::CarPower | Kind::CarTraction | Kind::Guide | Kind::Button(_) => Outcome::default(),
                    Kind::Number { get, set, min, max, step, .. } => {
                        let v = i64::from(get(s)) + dir * i64::from(*step);
                        let v = v.clamp(i64::from(*min), i64::from(*max)) as u32;
                        let v = if on_the_grid(items[i].label) { gauge_place::next(get(s), s.gauge_grid, dir > 0) } else { v };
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
                let mut row = Row { label: item.label.to_string(), value: String::new(), fill: None, switch: None, selected: self.sel == Some(i), header: false, info: false, item: i, inactive: !applies(item.label, s), button: matches!(item.kind, Kind::Button(_) | Kind::Guide) };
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
                    Kind::CarHeader => {
                        row.header = true;
                        row.label = if self.car == 0 { "This car (not in one)".to_string() } else { format!("This car: {}", crate::cars::label(self.car)) };
                    }
                    Kind::Guide => row.value = "?".to_string(),
                    Kind::Button(a) => {
                        row.value = match a {
                            Action::Tandem(Ask::Record) => self.tandem.record.clone(),
                            Action::Tandem(Ask::Car) => self.tandem.car.clone(),
                            Action::Tandem(Ask::Go) => self.tandem.go.clone(),
                            Action::Tandem(Ask::LetGo) => "let go".to_string(),
                            Action::RepairTyres => "repair".to_string(),
                            Action::Gearbox => if self.now.manual { "manual" } else { "automatic" }.to_string(),
                            Action::WheelOnOff => if self.now.wheel_on { "on" } else { "off" }.to_string(),
                            Action::RestartForce => "restart".to_string(),
                            Action::RecordForce => "record".to_string(),
                            _ => String::new(),
                        }
                    }
                    Kind::CarRange => {
                        let (lo, hi, _) = CAR_RANGE;
                        let v = if self.car == 0 { 0 } else { p.car(self.car).range };
                        row.value = if v == 0 { format!("usual {}°", s.steer_range_car) } else { format!("{v}°") };
                        row.fill = Some(((if v == 0 { s.steer_range_car } else { v }).saturating_sub(lo) as f32 / (hi - lo) as f32).clamp(0.0, 1.0));
                        if self.car == 0 {
                            row.value = "get in a car".to_string();
                            row.info = true;
                        }
                    }
                    Kind::CarForce | Kind::CarRatio | Kind::CarLock | Kind::CarPower | Kind::CarTraction if self.car == 0 => {
                        row.value = "get in a car".to_string();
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
                        row.value = if v == 0 { format!("usual {}:1", s.steer_ratio) } else { format!("{v}:1") };
                        row.fill = Some(((if v == 0 { s.steer_ratio } else { v }).saturating_sub(lo) as f32 / (hi - lo) as f32).clamp(0.0, 1.0));
                    }
                }
                row
            })
            .collect();
        if self.page == DEVICES_PAGE {
            if self.devices.is_empty() {
                rows.push(Row { label: "none".into(), value: String::new(), fill: None, switch: None, selected: false, header: false, info: true, item: usize::MAX, inactive: false, button: false });
            }
            for d in &self.devices {
                rows.push(Row { label: d.name.clone(), value: "connected".into(), fill: None, switch: None, selected: false, header: false, info: true, item: usize::MAX, inactive: false, button: false });
            }
        }
        // Scroll so the selection shows, with a header kept above it when there is room.
        // (Reset this page is below the rows: the last of them show with it)
        let sel = self.sel.unwrap_or(0).min(rows.len().saturating_sub(1));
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
            None => "Up / down: change page.   Right or A: open it.   New here? Start with the Help page, at the bottom.".to_string(),
            Some(RESET) if self.sure => "Sure? Press it again and this page goes back to default. Anything else leaves it as it is.".to_string(),
            Some(RESET) => format!("Puts the settings on this page back to what they were when the mod was new.{}", match pages[self.page].0 {
                "This car" => " Only for the car you are in.",
                "Steering" => " Wheel rotation stays: it belongs to your wheel.",
                "Force feedback" => " Wheelbase maximum torque stays: it belongs to your wheel.",
                "Gearbox" => " The H-shifter setting and the controller buttons stay.",
                _ => "",
            }),
            // what a ratio or a range comes to in the car you are in
            Some(i) if self.page != CONTROLS_PAGE && self.lock_deg > 0.0 && (items[i].label == "Ratio: all cars" || (matches!(items[i].kind, Kind::CarRatio) && self.car != 0)) => {
                let ratio = if matches!(items[i].kind, Kind::CarRatio) { p.strength_and_ratio(self.car).1 } else { s.steer_ratio };
                let turn = self.lock_deg * ratio as f32 * 2.0;
                format!(
                    "{} In this car now: {turn:.0}° from full left to full right{}.",
                    items[i].help,
                    if turn > s.wheel_rotation as f32 { "; more than your wheel turns, so lower it" } else { "" }
                )
            }
            Some(i) if self.page != CONTROLS_PAGE && matches!(items[i].kind, Kind::CarRange) && self.car != 0 => {
                let r = { let c = p.car(self.car).range; if c == 0 { s.steer_range_car } else { c } };
                format!(
                    "{} In this car now: {}° to each side{}.",
                    items[i].help,
                    r / 2,
                    if r > s.wheel_rotation { "; more than your wheel turns, so lower it" } else { "" }
                )
            }
            Some(i) if self.page != CONTROLS_PAGE && matches!(items[i].kind, Kind::CarLock) && self.lock_deg > 0.0 => {
                format!("{} They turn {:.0}° now.", items[i].help, self.lock_deg)
            }
            Some(i) if self.page == CONTROLS_PAGE => crate::board::help(p, &self.devices, i),
            Some(i) => items[i].help.to_string(),
        };
        let reset = self.has_reset().then_some(Reset { selected: self.sel == Some(RESET), sure: self.sure });
        let board = (self.page == CONTROLS_PAGE).then(|| crate::board::view(p, &self.devices, self.sel, self.asking.clone()));
        View { pages: pages.iter().map(|p| p.0).collect(), page: self.page, on_tabs: self.sel.is_none(), rows: shown, more_above, more_below, help, reset, board }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::profile::{AxisBinding, DeviceKey};

    fn device(name: &str) -> crate::mapper::DeviceSnapshot {
        crate::mapper::DeviceSnapshot { name: name.into(), ..Default::default() }
    }

    #[test]
    fn the_named_pages_are_where_they_are_said_to_be() {
        let p = pages();
        assert_eq!((p[CONTROLS_PAGE].0, p[DEVICES_PAGE].0, p[DISPLAY_PAGE].0), ("Controls", "Wheel & pedals", "Display"));
    }

    fn value(m: &mut Menu, p: &Profile, label: &str) -> String {
        m.view(p).rows.iter().find(|r| r.label == label).map(|r| r.value.clone()).unwrap_or_default()
    }

    fn go_to(m: &mut Menu, p: &mut Profile, _page: usize, label: &str) {
        // the page that has the label (pages split so none scrolls)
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
        go_to(&mut m, &mut p, 0, "Overall strength");
        assert!(m.nav(&mut p, Nav::Right).changed);
        assert_eq!(p.settings.ffb_strength, 55);
        for _ in 0..20 {
            m.nav(&mut p, Nav::Right);
        }
        assert_eq!(p.settings.ffb_strength, 100);
        assert!(!m.nav(&mut p, Nav::Right).changed, "at the limit nothing changes");
    }

    #[test]
    fn a_partner_button_starts_on_a_press_only_and_changes_no_setting() {
        let mut p = Profile::default();
        let mut m = Menu::default();
        m.set_tandem(crate::tandem::Rows { record: "start".into(), car: "Karin Futo".into(), go: "stop".into() });
        go_to(&mut m, &mut p, 0, "3. Partner drives");
        assert_eq!(value(&mut m, &p, "3. Partner drives"), "stop");
        assert_eq!(value(&mut m, &p, "2. Partner's car"), "Karin Futo");
        let before = p.clone();
        for n in [Nav::Left, Nav::Right] {
            assert_eq!(m.nav(&mut p, n), Outcome::default());
        }
        assert_eq!(m.nav(&mut p, Nav::Select), Outcome { changed: false, action: Some(Action::Tandem(Ask::Go)) });
        let at = pages()[m.page].1.iter().position(|i| i.label == "1. Record a route").unwrap();
        assert_eq!(m.click(&mut p, at, None).action, Some(Action::Tandem(Ask::Record)));
        assert_eq!(p, before);
    }

    /// 0.59.1, his words: "take out f7, f3, f2, f8 it lives in the menu, f4 can live in the menu as a button".
    #[test]
    fn what_the_function_keys_did_is_in_the_menu_and_only_f5_is_left() {
        let mut p = Profile::default();
        let mut m = Menu::default();
        for (label, action, first, then) in [
            ("Manual or automatic", Action::Gearbox, "automatic", "manual"),
            ("Wheel on or off", Action::WheelOnOff, "on", "off"),
            ("Restart force feedback", Action::RestartForce, "restart", "restart"),
        ] {
            m.set_now(Now::default());
            go_to(&mut m, &mut p, 0, label);
            assert_eq!(value(&mut m, &p, label), first);
            assert_eq!(m.nav(&mut p, Nav::Select), Outcome { changed: false, action: Some(action) });
            m.set_now(Now { wheel_on: false, manual: true });
            assert_eq!(value(&mut m, &p, label), then);
        }
        for (label, get) in [("Show the gauge", (|s| s.overlay) as fn(&Settings) -> bool), ("Direct inputs", |s| s.direct_inputs)] {
            go_to(&mut m, &mut p, 0, label);
            let was = get(&p.settings);
            assert!(m.nav(&mut p, Nav::Select).changed && get(&p.settings) != was, "{label}");
        }
        let keys = serde_json::to_value(Settings::default()).unwrap();
        let keys: Vec<&String> = keys.as_object().unwrap().keys().filter(|k| k.starts_with("key_")).collect();
        assert_eq!(keys, ["key_menu", "key_mode"]);
        for text in texts() {
            for key in ["F2", "F3", "F4", "F7", "F8"] {
                assert!(!text.split(|c: char| !c.is_alphanumeric()).any(|w| w == key), "{key} in: {text}");
            }
        }
    }

    #[test]
    fn the_repair_button_asks_for_new_tyres_with_tyre_heat_off_too() {
        let mut p = Profile::default();
        let mut m = Menu::default();
        go_to(&mut m, &mut p, 0, "Repair tyres");
        assert_eq!(value(&mut m, &p, "Repair tyres"), "repair");
        assert_eq!(m.nav(&mut p, Nav::Select), Outcome { changed: false, action: Some(Action::RepairTyres) });
        assert!(m.view(&p).rows.iter().any(|r| r.label == "Tyre life" && r.inactive));
        go_to(&mut m, &mut p, 0, "Tyre heat");
        m.nav(&mut p, Nav::Right);
        assert!(p.settings.tyre_heat && m.view(&p).rows.iter().any(|r| r.label == "Tyre life" && !r.inactive));
    }

    #[test]
    fn the_gauge_moves_anywhere_or_along_its_grid() {
        let mut p = Profile::default();
        let mut m = Menu::default();
        go_to(&mut m, &mut p, 0, "Gauge position");
        assert!(m.view(&p).rows.iter().any(|r| r.label == "Gauge across" && r.inactive), "a fixed place: nothing to set");
        m.nav(&mut p, Nav::Left);
        assert_eq!(value(&mut m, &p, "Gauge position"), "anywhere");
        go_to(&mut m, &mut p, 0, "Gauge across");
        assert_eq!(value(&mut m, &p, "Gauge across"), "98.0%");
        m.nav(&mut p, Nav::Left);
        assert_eq!(value(&mut m, &p, "Gauge across"), "97.5%");
        p.settings.gauge_grid = 3;
        m.nav(&mut p, Nav::Left);
        m.nav(&mut p, Nav::Left);
        assert_eq!(p.settings.gauge_x, 800, "along the grid");
        let at = pages()[DISPLAY_PAGE].1.iter().position(|i| i.label == "Gauge down").unwrap();
        m.click(&mut p, at, Some(0.33));
        assert_eq!(p.settings.gauge_y, 300);
        // pulled with the mouse from a fixed place
        p.settings.gauge_pos = 0;
        assert!(move_gauge(&mut p.settings, [250, 40]).changed);
        assert_eq!((p.settings.gauge_pos, p.settings.gauge_x, p.settings.gauge_y), (5, 250, 40));
        assert!(!move_gauge(&mut p.settings, [250, 40]).changed);
    }

    #[test]
    fn headers_are_never_selected_and_the_sidebar_turns_pages() {
        let mut p = Profile::default();
        let mut m = Menu::default();
        m.go_page(1);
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
    fn sim_steering_dims_what_it_replaces_and_keeps_their_values() {
        let mut p = Profile::default();
        (p.settings.v3_nose, p.settings.v3_fade_min) = (100, 70);
        let mut m = Menu::default();
        let row = |m: &mut Menu, p: &Profile, label: &str| m.view(p).rows.into_iter().find(|r| r.label == label).unwrap();
        go_to(&mut m, &mut p, 0, "Sim steering");
        assert!(row(&mut m, &p, "Caster").inactive);
        m.nav(&mut p, Nav::Right);
        assert!(p.settings.sim_steering && !row(&mut m, &p, "Caster").inactive);
        assert_eq!(row(&mut m, &p, "Caster").value, "5.0°");
        go_to(&mut m, &mut p, 0, "Overall strength");
        for label in ["Weight transfer", "Weight left in a slide", "Goes light after"] {
            assert!(row(&mut m, &p, label).inactive, "{label}");
        }
        assert_eq!((p.settings.v3_nose, p.settings.v3_fade_min), (100, 70), "there again when it is switched off");
    }

    #[test]
    fn the_steering_mode_dims_what_does_not_apply() {
        let mut p = Profile::default();
        let mut m = Menu::default();
        let row = |m: &mut Menu, p: &Profile, label: &str| m.view(p).rows.into_iter().find(|r| r.label == label).unwrap();
        go_to(&mut m, &mut p, 0, "Steering mode");
        assert_eq!(value(&mut m, &p, "Steering mode"), "Same range");
        assert!(!row(&mut m, &p, "Range: cars").inactive);
        m.nav(&mut p, Nav::Right);
        assert!(p.settings.steer_one_to_one);
        assert!(row(&mut m, &p, "Range: cars").inactive, "fixed ratio: the ranges do nothing");
        // navigation skips the dimmed rows
        m.nav(&mut p, Nav::Down);
        m.nav(&mut p, Nav::Down);
        assert!(m.view(&p).rows.iter().all(|r| !(r.selected && r.inactive)));
        assert!(!m.click(&mut p, pages()[2].1.iter().position(|i| i.label == "Range: cars").unwrap(), Some(1.0)).changed, "a dimmed row ignores clicks");
        assert!(!row(&mut m, &p, "Ratio: all cars").inactive);
        m.go_page(7);
        assert!(row(&mut m, &p, "Range in this car").inactive);
        assert!(!row(&mut m, &p, "Ratio in this car").inactive);
    }

    #[test]
    fn back_leaves_the_page_then_closes() {
        let mut p = Profile::default();
        let mut m = Menu::default();
        m.open = true;
        m.go_page(1);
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
        m.set_devices(["wheel", "pedals", "shifter", "pad"].map(device).to_vec());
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
        let items = &pages()[3].1;
        m.go_page(3);
        let ffb = items.iter().position(|i| i.label == "Force feedback").unwrap();
        assert!(m.click(&mut p, ffb, None).changed);
        assert!(!p.settings.ffb, "a click flips a switch");
        let strength = items.iter().rposition(|i| i.label == "Overall strength").unwrap();
        assert!(m.click(&mut p, strength, Some(0.8)).changed);
        assert_eq!(p.settings.ffb_strength, 80, "a click on the bar sets the value there");
        assert!(m.view(&p).rows.iter().any(|r| r.selected && r.label == "Overall strength"));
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
        let rows = pages()[3].1.iter().filter(|i| selectable(&i.kind)).count();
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
        go_to(&mut m, &mut p, 5, "Nervous or shaking at speed");
        assert!(m.view(&p).help.contains("Damping"), "{}", m.view(&p).help);
        assert!(!m.nav(&mut p, Nav::Right).changed, "a guide entry changes nothing");
    }

    #[test]
    fn this_car_has_its_own_range() {
        let mut p = Profile::default();
        let mut m = Menu::default();
        m.set_car(0x0bba_2261);
        go_to(&mut m, &mut p, 2, "Range in this car");
        assert_eq!(value(&mut m, &p, "Range in this car"), "usual 630°");
        assert!(m.view(&p).help.contains("315° to each side"), "{}", m.view(&p).help);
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
        m.set_devices(vec![device("Gudsen R3")]);
        m.go_page(CONTROLS_PAGE);
        m.nav(&mut p, Nav::Right);
        assert_eq!(m.nav(&mut p, Nav::Select).action, Some(Action::SetupAll));
        m.nav(&mut p, Nav::Down);
        let out = m.nav(&mut p, Nav::Select);
        assert_eq!(out.action, Some(Action::One(crate::wizard::Slot::Axis(AxisRole::Steering))));
        assert!(m.view(&p).board.is_some() && m.view(&p).help.contains("Not set"));
        assert!(!m.nav(&mut p, Nav::Clear).changed, "nothing there to clear");
        // the devices have a page of their own
        m.go_page(DEVICES_PAGE);
        let all: Vec<String> = m.view(&p).rows.into_iter().map(|r| r.label).collect();
        assert!(all.iter().any(|l| l == "Gudsen R3"), "{all:?}");
    }

    #[test]
    fn pad_buttons_cycle_by_name() {
        let mut p = Profile::default();
        let mut m = Menu::default();
        go_to(&mut m, &mut p, 4, "Shift up button");
        assert_eq!(value(&mut m, &p, "Shift up button"), "B");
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
        go_to(&mut m, &mut p, 2, "Ratio: all cars");
        let help = m.view(&p).help;
        assert!(help.contains("720° from full left to full right"), "{help}");
    }

    #[test]
    fn this_car_keeps_its_own_settings() {
        let mut p = Profile::default();
        let mut m = Menu::default();
        go_to(&mut m, &mut p, 0, "Force in this car");
        assert_eq!(value(&mut m, &p, "Force in this car"), "get in a car");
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
        go_to(&mut m, &mut p, 2, "Wheelspin");
        m.nav(&mut p, Nav::Left);
        assert!(p.cars.is_empty(), "left from stock stays stock");
        m.nav(&mut p, Nav::Right);
        m.nav(&mut p, Nav::Right);
        assert_eq!(p.car(banshee).traction, Some(1));
        assert_eq!(value(&mut m, &p, "Wheelspin"), "0.1");
        m.nav(&mut p, Nav::Left);
        m.nav(&mut p, Nav::Left);
        assert!(p.cars.is_empty(), "left past 0.0 is stock again");
        go_to(&mut m, &mut p, 2, "Engine power");
        m.nav(&mut p, Nav::Right);
        assert_eq!(value(&mut m, &p, "Engine power"), "+10% (x1.1)");
        m.nav(&mut p, Nav::Left);
        assert!(p.cars.is_empty());
        p.settings.steer_one_to_one = true; // the ratio rows apply with a fixed ratio
        go_to(&mut m, &mut p, 2, "Ratio in this car");
        assert_eq!(value(&mut m, &p, "Ratio in this car"), "usual 9:1");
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
        go_to(&mut m, &mut p, 2, "Steering angle");
        assert_eq!(value(&mut m, &p, "Steering angle"), "stock");
        m.nav(&mut p, Nav::Right);
        assert_eq!(p.car(banshee).lock_pct, 110);
        for _ in 0..30 {
            m.nav(&mut p, Nav::Right);
        }
        assert_eq!(value(&mut m, &p, "Steering angle"), "250%");
        for _ in 0..15 {
            m.nav(&mut p, Nav::Left);
        }
        assert_eq!(p.car(banshee).lock_pct, 0, "100% is stock");
        assert!(p.cars.is_empty());
        m.set_car(7);
        assert!(m.view(&p).rows.iter().any(|r| r.header && r.label == "This car: car 00000007"));
    }

    #[test]
    fn what_changes_the_driving_is_off_until_switched_on() {
        let s = Settings::default();
        assert!(!s.slow_motion && s.handbrake_pull == 0);
        assert!(!s.ffb_safety && !s.cabin_wheel && s.clutch_bite == 0 && !s.quick_shifts && !s.rev_match && !s.auto_blip && !s.auto_away);
        assert!(!s.drift_camera && s.moving_first_person == 0);
        assert_eq!((s.v3_nose, s.ffb_tug), (0, 0));
        assert!(!s.sim_steering && !s.tyre_heat);
        assert_eq!((s.gauge_pos, s.gauge_size), (0, 100), "the gauge stays where it was");
        let old: Profile = serde_json::from_str("{\"settings\":{\"ffb\":true}}").unwrap();
        assert_eq!(old.settings, s, "and in a profile from before");
    }

    #[test]
    fn a_profile_that_had_the_last_step_switch_loads_without_it() {
        // 0.38.0 to 0.41.0 had it as a switch; he liked it, so it is how raw steering works now
        for was in ["true", "false"] {
            let p: Profile = serde_json::from_str(&format!(r#"{{"settings":{{"steer_last_step":{was},"cabin_wheel":true}}}}"#)).unwrap();
            assert!(p.settings.raw_steering && p.settings.cabin_wheel);
        }
        let mut m = Menu::default();
        m.toggle();
        assert!(m.view(&Profile::default()).rows.iter().all(|r| r.label != "Steering at the last step"));
    }

    #[test]
    fn a_profile_with_the_splitter_line_lock_and_two_step_set_loads_without_them() {
        // 0.31.0 and 0.32.0 had them; the split did nothing but slow the game
        let old = r#"{"settings":{"line_lock":true,"two_step":true,"two_step_revs":70,"handbrake_pull":100},
            "cars":{"970598228":{"name":"Karin Sultan","front_drive":0,"traction":30}}}"#;
        let p: Profile = serde_json::from_str(old).unwrap();
        assert_eq!(p.settings.handbrake_pull, 100, "what stays is kept");
        let saved = serde_json::to_string(&p).unwrap();
        for gone in ["front_drive", "line_lock", "two_step"] {
            assert!(!saved.contains(gone), "{gone}");
        }
        assert!(saved.contains("\"traction\":30"));
        assert!(crate::actions::by_id(0x2030).is_none() && crate::actions::by_id(0x2031).is_none(), "their buttons are free again");
        assert!(pages().iter().all(|(_, items)| items.iter().all(|i| !["Front drive in this car", "Line lock", "Two-step"].contains(&i.label))));
    }

    #[test]
    fn the_theme_cycles_through_all() {
        let mut p = Profile::default();
        let mut m = Menu::default();
        go_to(&mut m, &mut p, 4, "Menu theme");
        assert_eq!(value(&mut m, &p, "Menu theme"), "Blade");
        m.nav(&mut p, Nav::Left);
        assert_eq!(value(&mut m, &p, "Menu theme"), "Sunset strip");
        m.nav(&mut p, Nav::Right);
        m.nav(&mut p, Nav::Right);
        assert_eq!((p.settings.theme, value(&mut m, &p, "Menu theme").as_str()), (6, "Christmas"));
        m.nav(&mut p, Nav::Right);
        m.nav(&mut p, Nav::Right);
        assert_eq!((p.settings.theme, value(&mut m, &p, "Menu theme").as_str()), (8, "North Pole"));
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

    #[test]
    fn every_setting_the_menu_had_is_still_in_it() {
        // 0.50.0's, before the pages were regrouped and renamed: a setting goes out only on purpose
        const HAD: &str = "added_psi auto_away auto_blip auto_start bleed_secs blinker_cancel cabin_wheel caster10 clutch_bite clutch_threshold cruise_accel cruise_decel dash_colours direct_brake_pad_only direct_inputs drift_camera drift_camera_share drift_score drift_tyres ffb ffb_effects ffb_engine ffb_flat ffb_flip ffb_landing ffb_nitrous ffb_rear ffb_road ffb_safety ffb_shift ffb_strength ffb_tug foot_pedals_walk foot_wheel_turns force_meter gauge_grid gauge_pos gauge_size gauge_style gauge_x gauge_y h_shifter handbrake_pull hands_slide hold_boost insane_reverse limit_offset manual_ignition moving_first_person nitrous_any overlay pad_clutch pad_shift_down pad_shift_up paddles_direct partner_copy partner_speed quick_shifts rain rain_level raw_steering rev_match sim_steering slow_motion slow_percent smoke smoke_bright smoke_ground smoke_kind smoke_only soft_lock speed_kmh speed_limit start_manual steer_one_to_one steer_range_bike steer_range_boat steer_range_car steer_ratio theme tyre_burst tyre_heat tyre_secs v3_collision v3_fade_end v3_fade_min v3_full_lat10 v3_glide v3_nose v3_resist v3_resist_deadband v3_resist_from v3_resist_full v3_scrub v3_scrub_break v3_scrub_full10 v3_scrub_relax v3_scrub_stiff v3_scrub_zero10 v3_smooth_ms v3_viscous v3_viscous_max v3_wheelbase_nm10 wet_road wheel_rotation";
        let mut has: Vec<String> = Vec::new();
        for (_, items) in pages() {
            for item in items {
                let (mut a, mut b) = (Settings::default(), Settings::default());
                match &item.kind {
                    Kind::Number { set, min, max, .. } => (set(&mut a, *min), set(&mut b, *max)),
                    Kind::Switch { set, .. } => (set(&mut a, false), set(&mut b, true)),
                    Kind::Choice { set, .. } => (set(&mut a, 0), set(&mut b, 1)),
                    _ => continue,
                };
                let (a, b) = (serde_json::to_value(&a).unwrap(), serde_json::to_value(&b).unwrap());
                let changed: Vec<&String> = a.as_object().unwrap().iter().filter(|(k, v)| b[k.as_str()] != **v).map(|(k, _)| k).collect();
                assert_eq!(changed.len(), 1, "{} changes {changed:?}", item.label);
                has.push(changed[0].clone());
            }
        }
        has.sort();
        assert_eq!(has.join(" "), HAD);
    }

    /// Everything a player can read in the menu.
    fn texts() -> Vec<String> {
        let mut out: Vec<String> = pages().iter().flat_map(|(_, items)| items.iter().flat_map(|i| [i.label.to_string(), i.help.to_string()])).collect();
        out.extend(crate::actions::LIST.iter().flat_map(|a| [a.label.to_string(), a.help.to_string()]));
        out
    }

    #[test]
    fn a_label_is_used_once() {
        let all: Vec<&str> = pages().iter().flat_map(|(_, items)| items.iter().filter(|i| selectable(&i.kind)).map(|i| i.label)).collect();
        for (n, label) in all.iter().enumerate() {
            assert!(!all[n + 1..].contains(label), "{label} is there twice");
        }
    }

    #[test]
    fn a_page_named_in_a_text_is_in_the_menu() {
        let names: Vec<&str> = pages().iter().map(|p| p.0).collect();
        let mut all = texts();
        // and in what the mod says over the game
        for src in [include_str!("native/input.rs"), include_str!("native/cabin.rs"), include_str!("guard.rs")] {
            all.extend(src.lines().filter(|l| l.contains("overlay::message(") || l.contains("(Wheel & pedals page)")).map(String::from));
        }
        let mut found = 0;
        for text in all {
            for (at, _) in text.match_indices(" page") {
                assert!(names.iter().any(|n| text[..at].ends_with(n)), "no such page: {text}");
                found += 1;
            }
        }
        assert!(found > 20);
    }

    #[test]
    fn the_message_for_a_switched_off_ignition_button_names_the_page_it_is_on() {
        // it said "enable in Car buttons", a page that is gone since 0.51.0
        let page = pages().iter().find(|(_, items)| items.iter().any(|i| i.label == "Ignition button")).unwrap().0;
        let src = include_str!("native/cabin.rs");
        assert!(src.contains(&format!("\"the Ignition button is off: switch it on in the menu, {page} page\"")));
        assert!(!src.contains("Car buttons"));
    }

    fn walk_to_reset(m: &mut Menu, p: &mut Profile, page: &str) {
        m.go_page(pages().iter().position(|(n, _)| *n == page).expect(page));
        for _ in 0..30 {
            m.nav(p, if m.sel.is_none() { Nav::Right } else { Nav::Down });
        }
        assert!(m.view(p).reset.expect(page).selected, "{page}: down goes on to the reset");
    }

    #[test]
    fn a_page_is_reset_on_the_second_press_and_no_other_page_with_it() {
        let mut p = Profile::default();
        let mut m = Menu::default();
        (p.settings.ffb_road, p.settings.sim_steering, p.settings.ffb_strength) = (180, true, 90);
        walk_to_reset(&mut m, &mut p, "Sim feel");
        assert_eq!(m.nav(&mut p, Nav::Select), Outcome::default());
        assert!(m.view(&p).reset.unwrap().sure && p.settings.ffb_road == 180, "the first press only asks");
        m.nav(&mut p, Nav::Up);
        m.nav(&mut p, Nav::Down);
        assert!(!m.view(&p).reset.unwrap().sure, "moving away is a no");
        m.nav(&mut p, Nav::Select);
        assert_eq!(m.nav(&mut p, Nav::Select), Outcome { changed: true, action: Some(Action::PageReset("Sim feel", 2)) });
        assert_eq!((p.settings.ffb_road, p.settings.sim_steering, p.settings.ffb_strength), (50, false, 90));
        // the mouse, and closing the menu in between
        p.settings.ffb_road = 180;
        m.click(&mut p, RESET, None);
        m.toggle();
        m.click(&mut p, RESET, None);
        assert_eq!(p.settings.ffb_road, 180);
        m.click(&mut p, RESET, None);
        assert_eq!(p.settings.ffb_road, 50);
    }

    #[test]
    fn a_reset_leaves_the_wheel_setup_and_the_buttons_alone() {
        let mut p = Profile::default();
        let mut m = Menu::default();
        m.set_car(7);
        p.set_car(7, "", |c| (c.force, c.power, c.traction) = (60, 100, Some(3)));
        p.set_car(8, "", |c| c.force = 60);
        let mine = |s: &mut Settings| {
            (s.wheel_rotation, s.v3_wheelbase_nm10, s.h_shifter, s.ffb_flip, s.ffb_safety) = (540, 90, 2, true, true);
            (s.pad_shift_up, s.pad_shift_down, s.pad_clutch) = ("A".into(), "Y".into(), "RB".into());
        };
        mine(&mut p.settings);
        p.axes.insert(AxisRole::Brake, AxisBinding { device: DeviceKey::default(), axis: 1, min: 0, max: 100, deadzone: 0.0, gamma: 1.0, invert: true, center: None });
        let before = p.clone();
        // every other setting somewhere else than its default
        for (_, items) in pages() {
            for i in items.iter().filter(|i| resettable(i) && i.label != "Force safety") {
                match &i.kind {
                    Kind::Number { get, set, min, max, .. } => set(&mut p.settings, if get(&before.settings) == *min { *max } else { *min }),
                    Kind::Switch { get, set } => set(&mut p.settings, !get(&Settings::standard())),
                    Kind::Choice { get, set, .. } => set(&mut p.settings, u32::from(get(&before.settings) == 0)),
                    _ => {}
                }
            }
        }
        for page in 0..pages().len() {
            m.go_page(page);
            m.click(&mut p, RESET, None);
            m.click(&mut p, RESET, None);
        }
        let mut want = Settings::standard();
        mine(&mut want);
        assert_eq!(p.settings, want);
        assert_eq!(p.axes, before.axes);
        assert_eq!((p.cars.contains_key(&7), p.car(8).force), (false, 60), "this car only");
    }

    #[test]
    fn a_reset_never_turns_the_wheel_into_a_thumbstick() {
        // the plain defaults have Direct inputs off; every saved profile has had it on since 0.4
        let mut p = Profile::default();
        p.settings.direct_inputs = true;
        let mut m = Menu::default();
        walk_to_reset(&mut m, &mut p, "Steering");
        m.nav(&mut p, Nav::Select);
        m.nav(&mut p, Nav::Select);
        assert!(p.settings.direct_inputs && p.settings.raw_steering);
    }

    #[test]
    fn the_setup_pages_the_help_and_no_car_have_no_reset() {
        let p = Profile::default();
        let mut m = Menu::default();
        let without: Vec<&str> = (0..pages().len()).filter(|&i| { m.go_page(i); m.view(&p).reset.is_none() }).map(|i| pages()[i].0).collect();
        assert_eq!(without, ["Controls", "Wheel & pedals", "This car", "Help"]);
    }

    #[test]
    fn auto_start_is_dimmed_while_the_ignition_button_is_on() {
        let mut s = Settings::default();
        assert!(s.auto_start && applies("Auto start", &s));
        s.manual_ignition = true;
        assert!(!applies("Auto start", &s));
    }

    #[test]
    fn rev_matched_shifts_are_dimmed_unless_the_h_shifter_needs_the_clutch() {
        let mut s = Settings { h_shifter: crate::hshifter::PADDLES, ..Settings::default() };
        assert!(!applies("Rev-matched shifts", &s) && applies("Quick shifts", &s));
        s.h_shifter = crate::hshifter::WITH_CLUTCH;
        assert!(applies("Rev-matched shifts", &s));
    }

    #[test]
    fn a_wet_road_felt_in_the_wheel_and_wet_ground_cannot_be_mixed_up() {
        // one is what the wheel does, the other is how wet the ground is
        let at = |label: &str| pages().iter().find_map(|(page, items)| items.iter().find(|i| i.label == label).map(|i| (*page, i.help))).expect(label);
        let (feel, weather) = (at("Road feel"), at("Ground wetness"));
        assert_eq!((feel.0, weather.0), ("Sim feel", "Weather & smoke"));
        assert!(feel.1.contains("wet road") && weather.1.contains("Road feel"));
    }

    #[test]
    fn the_sim_feel_and_the_effects_each_have_their_own_page() {
        let labels = |page: &str| pages().iter().find(|p| p.0 == page).unwrap().1.iter().filter(|i| selectable(&i.kind)).map(|i| i.label).collect::<Vec<_>>();
        assert_eq!(labels("Sim feel"), ["Sim steering", "Caster", "Road feel", "Left/right tug", "Rear slide", "Parked weight"]);
        let effects = labels("Effects");
        assert_eq!(effects, ["All effects", "Engine", "Gear shifts", "Landings", "Collisions", "Flat tyres", "Nitrous kick"]);
        let off = Settings { ffb_effects: false, ..Settings::default() };
        assert!(effects[1..].iter().all(|l| applies(l, &Settings::default()) && !applies(l, &off)), "one switch for all of them");
        assert!(["Road feel", "Left/right tug", "Rear slide", "Parked weight"].iter().all(|l| applies(l, &off)), "and only them");
    }

    #[test]
    fn the_texts_are_short_and_for_a_player() {
        for text in texts() {
            assert!(text.chars().count() <= 340, "{} characters: {text}", text.chars().count());
            for no in ["ikt", "DriveLab", "Nova", "native", "(Was ", "0.42", "hashed", "lock to lock", "Relaxation", "Breakaway"] {
                assert!(!text.contains(no), "\"{no}\" in: {text}");
            }
            // names from before 0.51.0
            for old in ["Tyre force", "Minimum strength", "Fade end", "Frame smoothing", "Wet road", "Tyre scrub", "Tuning guide", "Experiments", "Handling page", "FFB"] {
                assert!(!text.contains(old), "\"{old}\" in: {text}");
            }
        }
    }
}
