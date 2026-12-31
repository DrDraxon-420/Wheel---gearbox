//! The saved profile: which physical axis or button on which device drives which control.
//!
//! Devices are found by SDL's GUID (vendor/product, stable across USB ports) plus an index for the rare case
//! of two identical devices. Axes are calibrated with two raw values, so an inverted pedal is simply `min > max`.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::Path;

use crate::pad::PadButton;

#[derive(Clone, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct DeviceKey {
    pub guid: String,
    #[serde(default)]
    pub index: u8,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AxisRole {
    Steering,
    Throttle,
    Brake,
    Clutch,
    Handbrake,
    WalkX,
    WalkY,
    LookX,
    LookY,
}

impl AxisRole {
    /// Centered controls (-1..1) versus pedals (0..1).
    pub const fn is_bipolar(self) -> bool {
        matches!(self, Self::Steering | Self::WalkX | Self::WalkY | Self::LookX | Self::LookY)
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::Steering => "steering",
            Self::Throttle => "throttle",
            Self::Brake => "brake",
            Self::Clutch => "clutch",
            Self::Handbrake => "handbrake",
            Self::WalkX => "rim stick left/right",
            Self::WalkY => "rim stick up/down",
            Self::LookX => "second stick left/right",
            Self::LookY => "second stick up/down",
        }
    }
}

fn one() -> f32 {
    1.0
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct AxisBinding {
    pub device: DeviceKey,
    pub axis: u8,
    /// Raw value at the neutral end: pedal at rest, wheel/stick at its negative end (left or down).
    pub min: i16,
    /// Raw value at the active end: pedal to the floor, wheel/stick at its positive end (right or up).
    pub max: i16,
    #[serde(default)]
    pub deadzone: f32,
    #[serde(default = "one")]
    pub gamma: f32,
    #[serde(default)]
    pub invert: bool,
    /// Raw reading with the wheel/stick dead straight. Omitted: the middle of `min`..`max`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub center: Option<i16>,
}

fn shape(x: f32, deadzone: f32, gamma: f32) -> f32 {
    let dz = deadzone.clamp(0.0, 0.9);
    let x = if x <= dz { 0.0 } else { (x - dz) / (1.0 - dz) };
    x.clamp(0.0, 1.0).powf(gamma.max(0.05))
}

impl AxisBinding {
    /// Position along the calibrated travel, 0..1 (invert applied).
    pub fn travel(&self, raw: i16) -> f32 {
        let span = f32::from(self.max) - f32::from(self.min);
        if span.abs() < 1.0 {
            return 0.0;
        }
        let t = ((f32::from(raw) - f32::from(self.min)) / span).clamp(0.0, 1.0);
        if self.invert {
            1.0 - t
        } else {
            t
        }
    }

    /// Pedal value 0..1 with deadzone and curve.
    pub fn pedal(&self, raw: i16) -> f32 {
        shape(self.travel(raw), self.deadzone, self.gamma)
    }

    /// Centered value -1..1 with deadzone and curve. Each side is scaled from the center to its own end, so an
    /// off-center straight-ahead position still reads exactly 0 and both locks still reach +-1.
    pub fn bipolar(&self, raw: i16) -> f32 {
        let t = self.travel(raw);
        let tc = self.center.map_or(0.5, |c| self.travel(c)).clamp(0.02, 0.98);
        let s = if t >= tc { (t - tc) / (1.0 - tc) } else { (t - tc) / tc };
        s.signum() * shape(s.abs(), self.deadzone, self.gamma)
    }

    pub fn value(&self, role: AxisRole, raw: i16) -> f32 {
        if role.is_bipolar() {
            self.bipolar(raw)
        } else {
            self.pedal(raw)
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ButtonBinding {
    pub device: DeviceKey,
    pub button: u8,
    pub to: PadButton,
}

/// A wheel button for one of the mod's own functions: `what` is a [`Hotkey`] number.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct HotkeyButton {
    pub device: DeviceKey,
    pub button: u8,
    pub what: u8,
}

/// The wheel hotkeys.
pub mod hotkey {
    pub const WHEEL: u8 = 1;
    pub const SPEED_MODE: u8 = 2;
    pub const LIMIT_UP: u8 = 3;
    pub const LIMIT_DOWN: u8 = 4;
    pub const RAIN: u8 = 5;
    pub const DRIFT: u8 = 6;
    pub const DASH: u8 = 7;
    #[cfg(test)]
    pub const ALL: [u8; 7] = [WHEEL, SPEED_MODE, LIMIT_UP, LIMIT_DOWN, RAIN, DRIFT, DASH];
    pub fn name(what: u8) -> &'static str {
        match what {
            WHEEL => "Wheel on / off",
            SPEED_MODE => "Speed limit: off / limiter / cruise",
            LIMIT_UP => "Limit +5 mph",
            LIMIT_DOWN => "Limit -5 mph",
            RAIN => "Rain on / off",
            DRIFT => "Drift tyres on / off",
            DASH => "The next gauge style",
            _ => "?",
        }
    }
}

/// A wheel button that presses one of the game's own actions (the Car buttons page): `action` is the game's
/// action id (see `actions::LIST`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ActionButton {
    pub device: DeviceKey,
    pub button: u8,
    pub action: u16,
}

/// A shift paddle: `up` the shift-up paddle. Before, the paddles were bound as the pad's B and X, so the
/// rim's own B and X had no place; now the paddles shift and the rim's B and X are B and X.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PaddleButton {
    pub device: DeviceKey,
    pub button: u8,
    pub up: bool,
}

/// One H-shifter button: `gear` 1..=7, -1 reverse, 0 the shift-mode button.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct GearButton {
    pub device: DeviceKey,
    pub button: u8,
    pub gear: i8,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// Add the wheel to a real gamepad instead of replacing it (the merge rule).
    pub merge_with_pad: bool,
    /// Let the pedals press the triggers while on foot (off: no accidental shooting).
    pub pedals_on_foot: bool,
    /// The wheel's first hat becomes the D-pad.
    pub hat_to_dpad: bool,
    pub clutch_threshold: f32,
    /// The gradual clutch: how much of the pedal's travel the bite takes, percent (0 = off: the clutch is a switch).
    pub clutch_bite: u32,
    /// The game's own wait is cut out of a shift in manual.
    pub quick_shifts: bool,
    /// With the H-shifter on "clutch needed": a gear also goes in without it when the revs fit.
    pub rev_match: bool,
    /// A paddle downshift blips the throttle by itself.
    pub auto_blip: bool,
    /// Which pad button the handbrake pedal presses past its threshold.
    pub handbrake_button: PadButton,
    pub handbrake_threshold: f32,
    /// Manual ignition, only active with an assigned ignition button.
    pub manual_ignition: bool,
    /// Without the manual ignition: the engine starts when you get in (off: with the gas).
    pub auto_start: bool,
    /// Write steering, throttle, brake and handbrake straight into the vehicle (the game's natives) instead of through
    /// the gamepad, which skips the game's stick smoothing.
    pub direct_inputs: bool,
    /// Reverses direct steering on top of the game's own convention (positive steers left), for a car that turns
    /// the wrong way.
    pub direct_steer_flip: bool,
    /// While direct inputs run, still put the throttle and brake on the game's controller triggers. Off since 0.27.17
    /// (the gearbox finds the car by the wheel's own throttle now; with it on, the game flipped between controller and
    /// mouse every frame while the mouse moved).
    pub direct_pad_triggers: bool,
    /// Direct braking leaves the brake and reverse to the pad's left trigger and writes no negative throttle.
    pub direct_brake_pad_only: bool,
    /// Also write the brake input itself next to a negative throttle. Locks the front wheels when reversing in
    /// the tests so far: leave it off.
    pub direct_brake_key: bool,
    /// Car or on-foot controls by hand, a key "F1".."F12" or "none" (the mod sees it by itself).
    pub key_mode: String,
    pub start_in_car_mode: bool,
    pub poll_hz: u32,
    /// On foot: the throttle pedal walks forward, the brake (or clutch) pedal walks back (when no walk axis is mapped).
    pub foot_pedals_walk: bool,
    /// On foot: turning the wheel moves left and right (when no walk axis is mapped).
    pub foot_wheel_turns: bool,
    /// Standalone mod: the shift paddles (their own bindings; before, the buttons bound to B and X) shift the gearbox directly in manual instead of
    /// pressing pad buttons, and both together switch manual on and off.
    pub paddles_direct: bool,
    /// Standalone mod: start with the manual gearbox on.
    pub start_manual: bool,
    /// Automatic while a controller or the keyboard drives instead of the wheel (`crate::away`).
    pub auto_away: bool,
    /// Controller buttons for the manual gearbox (names: A B X Y LB RB LS RS UP DOWN LEFT RIGHT VIEW): taps shift,
    /// held past a moment the game gets the button back. Both shift buttons together switch manual on and off.
    pub pad_shift_up: String,
    pub pad_shift_down: String,
    /// Held in manual while driving: the clutch ("off" for none).
    pub pad_clutch: String,
    /// Standalone mod: the speed / rpm / gear readout over the game, and its unit.
    pub overlay: bool,
    pub speed_kmh: bool,
    /// Force feedback on the wheel (needs SDL3.dll next to the plugin and the wheel's driver software running).
    pub ffb: bool,
    /// Reverses the direction of the constant forces for a wheel that pushes the wrong way.
    pub ffb_flip: bool,
    /// Overall strength, percent.
    pub ffb_strength: u32,
    /// The road and loose ground under the front wheels (`crate::surface`), percent.
    pub ffb_road: u32,
    /// The IKT model's settings (his defaults, from his telemetry). Torques in hundredths of a newton-metre unless
    /// said; the wheelbase's rated torque in tenths.
    pub v3_wheelbase_nm10: u32,
    /// The front's sideways acceleration for full force, tenths of m/s².
    pub v3_full_lat10: u32,
    pub v3_rack: u32,
    pub v3_fade_end: u32,
    pub v3_fade_min: u32,
    /// How much heavier the steering gets with the nose loaded and lighter with it lifted, percent.
    pub v3_nose: u32,
    /// Sim steering: the tyres' force on the caster's and the tyre's own lever (`crate::trail`), and the caster, tenths of a
    /// degree. On, `v3_fade_end`, `v3_fade_min` and `v3_nose` do nothing.
    pub sim_steering: bool,
    pub caster10: u32,
    /// Thousandths of a newton-metre per degree a second.
    pub v3_viscous: u32,
    pub v3_viscous_max: u32,
    pub v3_resist: u32,
    pub v3_scrub: u32,
    pub v3_collision: u32,
    /// Rack friction: motion threshold and full-resistance speed (degrees a second), main-force dead zone (hundredths Nm).
    pub v3_resist_from: u32,
    pub v3_resist_full: u32,
    pub v3_resist_deadband: u32,
    /// Tyre scrub: stiffness and breakaway (hundredths Nm), relaxation length (hundredths m), full and zero strength
    /// speeds (tenths m/s).
    pub v3_scrub_stiff: u32,
    pub v3_scrub_break: u32,
    pub v3_scrub_relax: u32,
    pub v3_scrub_full10: u32,
    pub v3_scrub_zero10: u32,
    /// Smoothing of the game-driven forces, milliseconds; 0 = none.
    pub v3_smooth_ms: u32,
    /// The H-shifter: 0 off (paddles), 1 no clutch needed, 2 clutch needed. Only with gears set up.
    pub h_shifter: u32,
    /// The road's speed limit (DriveLab's): 0 off, 1 limiter (the throttle stops pulling at the limit),
    /// 2 cruise (also holds the limit after the gas; brake or handbrake cancels).
    pub speed_limit: u32,
    /// Over or under the road's limit: index into -30..+30 mph in 5s (6 = the limit itself).
    pub limit_offset: u32,
    /// Cruise: how quickly a held speed climbs and falls, hundredths of m/s² (DriveLab: 1.50 and 2.00).
    pub cruise_accel: u32,
    pub cruise_decel: u32,
    /// Degrees of rotation set in the wheel's software (Pit House): lock to lock.
    pub wheel_rotation: u32,
    /// 1:1 steering: the rim turns the front wheels by the car's own steering ratio instead of the ranges.
    pub steer_one_to_one: bool,
    /// With 1:1: rim degrees per road-wheel degree (9 puts a 40 degree car's lock at 720 degrees lock to lock).
    pub steer_ratio: u32,
    /// With 1:1: a wall of force where the car's steering lock ends.
    pub soft_lock: bool,
    /// How much of the rim turns the front wheels to full lock, per vehicle type, degrees lock to lock (as IKT's Manual
    /// Transmission); past it, the soft lock. At the wheel's own rotation the whole rim is the lock. Not with 1:1.
    pub steer_range_car: u32,
    pub steer_range_bike: u32,
    pub steer_range_boat: u32,
    /// Experiment: the brake pedal is a negative throttle at any speed (left-foot braking throws the car into reverse).
    pub insane_reverse: bool,
    /// Gauge position (an index into `gauge_place::PLACES`: 0 bottom right, 1 bottom centre, 2 bottom left, 3 top right, 4 top
    /// left, 5 anywhere) and size (percent).
    pub gauge_pos: u32,
    pub gauge_size: u32,
    /// Anywhere: how far across and down, tenths of a percent of the room beside it; the grid (`gauge_place::GRIDS`).
    pub gauge_x: u32,
    pub gauge_y: u32,
    pub gauge_grid: u32,
    /// The menu and gauge colours, an index into `tune::THEMES`.
    pub theme: u32,
    /// The gauge's style, an index into `tune::GAUGE_STYLES`.
    pub gauge_style: u32,
    /// The new dashboards' colours: 0 the menu theme's, else `theme::DASH_COLOURS`.
    pub dash_colours: u32,
    /// Rain held on, its strength (`extras::RAIN_LEVELS`), and the road held this wet (percent; 0 the game's own).
    pub rain: bool,
    pub rain_level: u32,
    pub wet_road: u32,
    /// Tyre smoke: how much (`smoke::AMOUNTS`, 0 off) and how bright (percent).
    pub smoke: u32,
    pub smoke_bright: u32,
    /// Which smoke (`smoke::KINDS`), and the 3D one in place of the game's own instead of on top.
    pub smoke_kind: u32,
    pub smoke_only: bool,
    /// Dust, dirt, grass and spray with the 3D smoke.
    pub smoke_ground: bool,
    /// Cheats: the game's reduced grip, and nitrous in cars without it.
    pub drift_tyres: bool,
    pub nitrous_any: bool,
    /// Sliding heats the tyres until they burst; how many seconds of drifting they last; what a burst does (`tyre_heat::BURSTS`).
    pub tyre_heat: bool,
    pub tyre_secs: u32,
    pub tyre_burst: u32,
    /// A blinker goes off by itself after the turn.
    pub blinker_cancel: bool,
    /// How strongly flat tyres and bare rims feel, percent.
    pub ffb_flat: u32,
    /// Gear shifts and missed gears, and the rear sliding, felt in the wheel, percent.
    pub ffb_shift: u32,
    pub ffb_rear: u32,
    /// Both fronts landing after a jump, and the nitrous firing, felt in the wheel, percent (0 = off).
    pub ffb_landing: u32,
    pub ffb_nitrous: u32,
    /// The engine felt in the wheel, percent (0 = off).
    pub ffb_engine: u32,
    /// Everything on the Effects page (engine, shifts, landings, collisions, flat tyres, nitrous), on or off together.
    pub ffb_effects: bool,
    /// The force meter under the gauge (`crate::meter`).
    pub force_meter: bool,
    /// The tug when one front tyre pushes or brakes harder than the other (`crate::tug`), percent (0 = off).
    pub ffb_tug: u32,
    /// The steering force goes from one game reading to the next instead of jumping (`crate::surface::Glide`).
    pub v3_glide: bool,
    /// Anti-lag: the turbo pressure builds faster and bleeds off slowly, over this many seconds from full.
    pub hold_boost: bool,
    pub bleed_secs: u32,
    /// Extra engine power that follows that pressure, psi at the most (0 = off).
    pub added_psi: u32,
    /// The handbrake by how far it is pulled: its force at a full pull, percent of the car's own (0 = the game's way).
    pub handbrake_pull: u32,
    /// Whether the slow motion button works (one press on, the next off), and its share of normal speed, percent.
    pub slow_motion: bool,
    pub slow_percent: u32,
    /// The drift score of the car you drive.
    pub drift_score: bool,
    /// The tandem partner: in a copy of your car (or one that stands there), and its share of the speed the route was recorded at, percent.
    pub partner_copy: bool,
    pub partner_speed: u32,

    /// The forces ease in after a pause, and are cut for a moment when they drive the wheel away.
    pub ffb_safety: bool,
    /// The game's own steering never overrides the wheel (direct inputs). In a car the wheel goes in at the game's last
    /// step before the front wheels.
    pub raw_steering: bool,
    /// The steering wheel inside the car turns with the real one, degree for degree.
    pub cabin_wheel: bool,
    /// The driver's hands go along with that wheel for a quarter turn, then the rim slides through them.
    pub hands_slide: bool,
    /// The outside camera looks where the car goes, by this share of the slide, percent.
    pub drift_camera: bool,
    pub drift_camera_share: u32,
    /// The head in first person turns and leans with the drive, percent (0 = off).
    pub moving_first_person: u32,
    /// Experiment: look for the car's suspension and tyre data for force feedback (logs what it finds).

    /// Opens the tuning menu over the game. The mod's only fixed key: everything else is in the menu (0.59.1).
    pub key_menu: String,
}

impl Settings {
    /// What a page of the menu goes back to: the values a new player starts with. The wheel drives the car directly, as
    /// `Profile::load` has set it for every saved profile since version 5.
    pub fn standard() -> Settings {
        Settings { direct_inputs: true, ..Settings::default() }
    }
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            merge_with_pad: true,
            pedals_on_foot: false,
            hat_to_dpad: true,
            clutch_threshold: 0.5,
            clutch_bite: 0,
            quick_shifts: false,
            rev_match: false,
            auto_blip: false,
            handbrake_button: PadButton::A,
            handbrake_threshold: 0.5,
            manual_ignition: false,
            auto_start: true,
            direct_inputs: false,
            direct_steer_flip: false,
            direct_pad_triggers: false,
            direct_brake_pad_only: false,
            direct_brake_key: false,
            key_mode: "none".into(),
            start_in_car_mode: true,
            poll_hz: 125,
            foot_pedals_walk: true,
            foot_wheel_turns: true,
            paddles_direct: true,
            start_manual: false,
            auto_away: false,
            pad_shift_up: "B".into(),
            pad_shift_down: "X".into(),
            pad_clutch: "LB".into(),
            overlay: true,
            speed_kmh: false,
            ffb: true,
            ffb_flip: false,
            ffb_strength: 50,
            ffb_road: 50,
            v3_wheelbase_nm10: 40,
            v3_full_lat10: 150,
            v3_rack: 100,
            v3_fade_end: 150,
            v3_fade_min: 25,
            v3_nose: 0,
            sim_steering: false,
            caster10: (crate::trail::CASTER_DEG * 10.0) as u32,
            v3_viscous: 5,
            v3_viscous_max: 10,
            v3_resist: 20,
            v3_scrub: 100,
            v3_collision: 50,
            v3_resist_from: 5,
            v3_resist_full: 60,
            v3_resist_deadband: 5,
            v3_scrub_stiff: 50,
            v3_scrub_break: 100,
            v3_scrub_relax: 25,
            v3_scrub_full10: 1,
            v3_scrub_zero10: 20,
            v3_smooth_ms: 20,
            h_shifter: 1,
            speed_limit: 0,
            limit_offset: 6,
            cruise_accel: 150,
            cruise_decel: 200,
            theme: 5,
            gauge_style: 0,
            dash_colours: 0,
            rain: false,
            rain_level: 1,
            wet_road: 0,
            smoke: 0,
            smoke_bright: 100,
            smoke_kind: 0,
            smoke_only: true,
            smoke_ground: true,
            drift_tyres: false,
            nitrous_any: false,
            blinker_cancel: true,
            ffb_flat: 100,
            ffb_shift: 50,
            ffb_rear: 50,
            ffb_landing: 0,
            ffb_nitrous: 0,
            ffb_engine: 0,
            ffb_effects: true,
            force_meter: true,
            ffb_tug: 0,
            v3_glide: false,
            hold_boost: false,
            bleed_secs: 6,
            added_psi: 0,
            handbrake_pull: 0,
            slow_motion: false,
            slow_percent: 40,
            drift_score: true,
            partner_copy: true,
            partner_speed: 100,
            wheel_rotation: 900,
            steer_one_to_one: false,
            steer_ratio: 9,
            soft_lock: true,
            steer_range_car: 630,
            steer_range_bike: 180,
            steer_range_boat: 360,
            key_menu: "F5".into(),
            insane_reverse: false,
            gauge_pos: 0,
            gauge_size: 100,
            gauge_x: 980,
            gauge_y: 970,
            gauge_grid: 0,
            tyre_heat: false,
            tyre_secs: 180,
            tyre_burst: 0,

            ffb_safety: false,
            raw_steering: true,
            cabin_wheel: false,
            hands_slide: false,
            drift_camera: false,
            drift_camera_share: 70,
            moving_first_person: 0,
        }
    }
}

/// Written into saved profiles; older numbers get `migrate`d on load.
pub const PROFILE_VERSION: u32 = 21;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Profile {
    pub version: u32,
    pub axes: BTreeMap<AxisRole, AxisBinding>,
    pub buttons: Vec<ButtonBinding>,
    /// Buttons on foot, when they should differ from the car's (empty: the same as `buttons`).
    pub buttons_foot: Vec<ButtonBinding>,
    /// The H-shifter's gear buttons and the shift-mode button.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub shifter: Vec<GearButton>,
    /// Wheel buttons for the mod's own functions.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub hotkeys: Vec<HotkeyButton>,
    /// The shift paddles.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub paddles: Vec<PaddleButton>,
    /// Wheel buttons on the game's own actions.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub action_buttons: Vec<ActionButton>,
    pub settings: Settings,
    /// Settings for one car, by the model's name hash. Only cars changed from the defaults are kept.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub cars: BTreeMap<u32, CarTune>,
}

/// One car's own settings: its force (a share of the overall strength) and its steering ratio with 1:1 steering.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct CarTune {
    /// The car's name when it was saved (for reading the file; the hash is the key).
    pub name: String,
    /// Percent of the overall strength.
    pub force: u32,
    /// Rim degrees per road-wheel degree; 0 = the overall setting.
    pub steer_ratio: u32,
    /// The car's steering lock as a share of its stock lock, percent (0 = stock; 0.18.0).
    pub lock_pct: u32,
    /// Rim rotation for full steering in this car, lock to lock, degrees (0 = the Steering page's; 0.21.1).
    #[serde(default)]
    pub range: u32,
    /// Extra engine power, percent over stock (0 = stock), through the game's own power native.
    #[serde(default)]
    pub power: u32,
    /// Low-speed traction loss written into the car's drive handling, tenths (None = stock; 0.25.6).
    #[serde(default)]
    pub traction: Option<u32>,
}

impl Default for CarTune {
    fn default() -> Self {
        CarTune { name: String::new(), force: 100, steer_ratio: 0, lock_pct: 0, range: 0, power: 0, traction: None }
    }
}

impl CarTune {
    pub fn is_default(&self) -> bool {
        self.force == 100 && self.steer_ratio == 0 && matches!(self.lock_pct, 0 | 100) && self.range == 0 && self.power == 0 && self.traction.is_none()
    }
}

/// What [`Profile::without_full_rim`] (before version 19) and [`Profile::one_road`] (before 21) need of an old file.
#[derive(Default, Deserialize)]
#[serde(default)]
struct Old {
    settings: OldSettings,
}

#[derive(Deserialize)]
#[serde(default)]
struct OldSettings {
    steer_ranges: bool,
    steering_gain: f32,
    ffb_kerbs: u32,
}

impl Default for OldSettings {
    fn default() -> Self {
        OldSettings { steer_ranges: true, steering_gain: 1.0, ffb_kerbs: 0 }
    }
}

impl Profile {
    /// This car's settings (the defaults for a car never changed, or no car: hash 0).
    pub fn car(&self, hash: u32) -> CarTune {
        self.cars.get(&hash).cloned().filter(|_| hash != 0).unwrap_or_default()
    }

    /// Degrees of rim from lock to lock in this vehicle: its own range, else its type's (kind 2 bike, 3 boat), at most the
    /// whole rim.
    pub fn range(&self, kind: u8, hash: u32) -> u32 {
        let s = &self.settings;
        let range = match (kind, self.car(hash).range) {
            (2, _) => s.steer_range_bike,
            (3, _) => s.steer_range_boat,
            (_, 0) => s.steer_range_car,
            (_, own) => own,
        };
        range.min(s.wheel_rotation).max(30)
    }

    /// Changes a car's settings; a car back on the defaults is forgotten.
    pub fn set_car(&mut self, hash: u32, name: &str, f: impl FnOnce(&mut CarTune)) {
        if hash == 0 {
            return;
        }
        let mut c = self.car(hash);
        name.clone_into(&mut c.name);
        f(&mut c);
        if c.is_default() {
            self.cars.remove(&hash);
        } else {
            self.cars.insert(hash, c);
        }
    }

    /// The force strength (0..1 share) and steering ratio to use in this car.
    pub fn strength_and_ratio(&self, hash: u32) -> (f32, u32) {
        let c = self.car(hash);
        let ratio = if c.steer_ratio > 0 { c.steer_ratio } else { self.settings.steer_ratio };
        (c.force as f32 / 100.0, ratio)
    }

    pub fn load(path: &Path) -> Result<Profile, String> {
        let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
        let mut profile: Profile = serde_json::from_str(&text).map_err(|e| format!("{}: {e}", path.display()))?;
        profile.migrate();
        if profile.version < 19 {
            profile.without_full_rim(&serde_json::from_str(&text).unwrap_or_default());
        }
        if profile.version < 21 {
            profile.one_road(&serde_json::from_str(&text).unwrap_or_default());
        }
        // car buttons bound in an older version to entries that are gone are dropped
        profile.action_buttons.retain(|b| crate::actions::by_id(b.action).is_some());
        Ok(profile)
    }

    /// Kerbs and bumps went into Road and ground (Road feel since 0.72.0): the stronger of the two stays, so that nobody
    /// who only had the kerbs on loses them.
    fn one_road(&mut self, old: &Old) {
        self.settings.ffb_road = self.settings.ffb_road.max(old.settings.ffb_kerbs.min(200));
    }

    /// The steering mode Full rim (the whole rim is the car's lock) and Sensitivity are gone: the ranges do both. A profile
    /// on Full rim gets ranges that steer the same; it used no car's own range.
    fn without_full_rim(&mut self, old: &Old) {
        let s = &mut self.settings;
        if old.settings.steer_ranges || s.steer_one_to_one {
            return;
        }
        // Sensitivity above 100% reached the lock that much sooner; below it the lock was never reached: not kept
        let rim = (s.wheel_rotation as f32 / old.settings.steering_gain.clamp(1.0, 4.0)).round() as u32;
        (s.steer_range_car, s.steer_range_bike, s.steer_range_boat) = (rim, rim, rim);
        self.cars.retain(|_, c| {
            c.range = 0;
            !c.is_default()
        });
    }

    /// Brings settings written by an older version up to date.
    fn migrate(&mut self) {
        // Auto start is on by default since 0.59.1; 0.59.0 saved it as off without anyone asking for that.
        if self.version < 20 {
            self.settings.auto_start = true;
        }
        // the pedals no longer go to the game's controller in direct mode. They were there for Manual 6 to
        // find the car (the gearbox reads the car itself now); with them the game saw a controller in use while the
        // mouse moved and switched between controller and keyboard every frame (prompts reloaded, the frame rate fell).
        if self.version < 18 {
            self.settings.direct_pad_triggers = false;
        }
        // the paddles were the pad's B and X (the paddle setup bound them so; the rim's own B and X were
        // never asked for): they become the paddles, and B and X are free for the rim's B and X.
        if self.version < 17 && self.paddles.is_empty() {
            for b in self.buttons.iter().filter(|b| matches!(b.to, PadButton::B | PadButton::X)) {
                self.paddles.push(PaddleButton { device: b.device.clone(), button: b.button, up: b.to == PadButton::B });
            }
            self.buttons.retain(|b| !matches!(b.to, PadButton::B | PadButton::X));
        }
        // the new menu look (Blade) once for everyone; the old themes stay in Display.
        if self.version < 16 {
            self.settings.theme = 5;
        }
        // the car range 630 (540-720 tested best; 720 was the default).
        if self.version < 14 && self.settings.steer_range_car == 720 {
            self.settings.steer_range_car = 630;
        }
        // surface and collision were too strong at 100% (testing); 50% where still unchanged.
        if self.version < 13 {
            for v in [&mut self.settings.ffb_road, &mut self.settings.v3_collision] {
                if *v == 100 {
                    *v = 50;
                }
            }
        }
        // IKT's own V3 defaults (his settings_wheel.ini) replace 0.20.1's estimates, where still unchanged.
        if self.version < 12 {
            let s = &mut self.settings;
            for (v, old, his) in [
                (&mut s.v3_resist_from, 8, 5),
                (&mut s.v3_scrub_stiff, 25, 50),
                (&mut s.v3_scrub_relax, 40, 25),
                (&mut s.v3_scrub_full10, 5, 1),
                (&mut s.v3_scrub_zero10, 35, 20),
            ] {
                if *v == old {
                    *v = his;
                }
            }
        }
        // The standalone mod drives through direct inputs; without them the wheel is a thumbstick again.
        if self.version < 5 {
            self.settings.direct_inputs = true;
        }
        // Before 0.4.2 the wheel was read 250 times a second; 125 is plenty (8 ms) and costs half the CPU.
        if self.version < 3 && self.settings.poll_hz == 250 {
            self.settings.poll_hz = 125;
        }
        // 0.4.0 saved a force-feedback strength of 70; 0.4.1's front-tyre model is tuned around 50.
        if self.version < 2 && self.settings.ffb_strength == 70 {
            self.settings.ffb_strength = 50;
        }
        // F8 was the car/foot hotkey before 0.4.0, but jaxe itself uses F8 (vehicle camera auto-centre).
        // F5 (0.4.x) opened another mod menu too; car/foot is detected anyway.
        if self.version < 4 && self.settings.key_mode.trim().eq_ignore_ascii_case("F5") {
            self.settings.key_mode = "none".into();
        }
        if self.settings.key_mode.trim().eq_ignore_ascii_case("F8") {
            self.settings.key_mode = Settings::default().key_mode;
        }
    }

    /// Writes the profile, first keeping the previous file as `<name>.bak` so a re-run of setup cannot lose it.
    pub fn save(&self, path: &Path) -> Result<(), String> {
        if path.is_file() {
            let mut backup = path.as_os_str().to_owned();
            backup.push(".bak");
            let _ = std::fs::copy(path, backup);
        }
        let mut copy = self.clone();
        copy.version = PROFILE_VERSION;
        let text = serde_json::to_string_pretty(&copy).map_err(|e| e.to_string())?;
        std::fs::write(path, text).map_err(|e| format!("{}: {e}", path.display()))
    }

    /// True while nothing is bound yet (first run).
    pub fn is_empty(&self) -> bool {
        self.axes.is_empty() && self.buttons.is_empty() && self.shifter.is_empty() && self.hotkeys.is_empty() && self.action_buttons.is_empty() && self.paddles.is_empty()
    }

    /// Moves every binding on device `from` (its guid) to `to` (the same device under a new driver name).
    /// Returns how many bindings moved.
    pub fn rekey(&mut self, from: &str, to: &str) -> usize {
        let mut n = 0;
        let mut fix = |d: &mut DeviceKey| {
            if d.guid == from {
                d.guid = to.to_string();
                n += 1;
            }
        };
        for b in self.axes.values_mut() {
            fix(&mut b.device);
        }
        for b in self.buttons.iter_mut().chain(self.buttons_foot.iter_mut()) {
            fix(&mut b.device);
        }
        for b in self.shifter.iter_mut() {
            fix(&mut b.device);
        }
        for b in self.hotkeys.iter_mut() {
            fix(&mut b.device);
        }
        for b in self.paddles.iter_mut() {
            fix(&mut b.device);
        }
        for b in self.action_buttons.iter_mut() {
            fix(&mut b.device);
        }
        n
    }

    /// Every device the profile reads (the H-shifter's and the hotkeys' devices too; before, a shifter
    /// box with nothing else set up on it was closed after setup and the H-shifter sat in neutral).
    pub fn device_guids(&self) -> std::collections::HashSet<String> {
        self.axes
            .values()
            .map(|b| &b.device)
            .chain(self.buttons.iter().chain(&self.buttons_foot).map(|b| &b.device))
            .chain(self.shifter.iter().map(|b| &b.device))
            .chain(self.paddles.iter().map(|b| &b.device))
            .chain(self.hotkeys.iter().map(|b| &b.device))
            .chain(self.action_buttons.iter().map(|b| &b.device))
            .map(|d| d.guid.clone())
            .collect()
    }
}

/// "F1".."F12", or one of a few other keys (Home, End, PageUp, PageDown, Insert, Delete, Pause, ScrollLock), to a
/// Windows virtual-key code; "none", empty or anything else disables the hotkey.
pub fn parse_key(name: &str) -> Option<u16> {
    let n = name.trim().to_ascii_uppercase();
    match n.as_str() {
        "PAGEUP" | "PGUP" => return Some(0x21),
        "PAGEDOWN" | "PGDN" => return Some(0x22),
        "END" => return Some(0x23),
        "HOME" => return Some(0x24),
        "INSERT" | "INS" => return Some(0x2D),
        "DELETE" | "DEL" => return Some(0x2E),
        "PAUSE" => return Some(0x13),
        "SCROLLLOCK" | "SCROLL" => return Some(0x91),
        _ => {}
    }
    let digits = n.strip_prefix('F')?;
    let k: u16 = digits.parse().ok()?;
    (1..=12).contains(&k).then(|| 0x70 + k - 1)
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_profile_with_only_the_kerbs_on_keeps_them_in_road_feel() {
        let dir = std::env::temp_dir().join(format!("wg-one-road-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let at = dir.join("p.json");
        for (road, kerbs, after) in [(0, 100, 100), (100, 100, 100), (50, 0, 50)] {
            std::fs::write(&at, format!(r#"{{"version":20,"settings":{{"ffb_road":{road},"ffb_kerbs":{kerbs},"ffb_water":100,"ffb_rear":0}}}}"#)).unwrap();
            let p = Profile::load(&at).unwrap();
            assert_eq!((p.settings.ffb_road, p.settings.ffb_rear), (after, 0));
            assert!(p.settings.ffb_effects && p.settings.force_meter);
            // turned off afterwards, it stays off
            let mut p = p;
            p.settings.ffb_road = 0;
            p.save(&at).unwrap();
            assert_eq!(Profile::load(&at).unwrap().settings.ffb_road, 0);
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn old_profiles_move_their_b_and_x_to_the_paddles() {
        let mut p = Profile { version: 16, ..Profile::default() };
        let k = DeviceKey { guid: "w".into(), index: 0 };
        p.buttons.push(ButtonBinding { device: k.clone(), button: 13, to: PadButton::B });
        p.buttons.push(ButtonBinding { device: k.clone(), button: 12, to: PadButton::X });
        p.buttons.push(ButtonBinding { device: k.clone(), button: 0, to: PadButton::A });
        p.migrate();
        assert_eq!(p.paddles.iter().map(|b| (b.button, b.up)).collect::<Vec<_>>(), vec![(13, true), (12, false)]);
        assert_eq!(p.buttons.len(), 1, "A stays a pad button");
        // run again (a newer profile): nothing moves
        p.version = PROFILE_VERSION;
        p.buttons.push(ButtonBinding { device: k, button: 2, to: PadButton::B });
        p.migrate();
        assert_eq!(p.buttons.len(), 2, "the rim's own B, set up after, stays B");
    }

    #[test]
    fn auto_start_comes_on_once_and_stays_off_when_switched_off() {
        assert!(Settings::default().auto_start);
        // as 0.59.0 saved it, with the keys that are gone
        let mut p = loaded("auto-start", r#"{"version": 19, "settings": {"auto_start": false, "ffb_strength": 70, "key_wheel": "F8", "key_ffb": "F4", "key_direct": "F7", "key_manual": "F3", "key_overlay": "F2"}}"#);
        assert!(p.settings.auto_start);
        assert_eq!(p.settings.ffb_strength, 70, "the rest stays");
        p.settings.auto_start = false;
        let path = std::env::temp_dir().join(format!("wg-auto-start-saved-{}.json", std::process::id()));
        p.save(&path).unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        std::fs::remove_file(&path).unwrap();
        assert!(!text.contains("key_wheel") && text.contains("key_menu"), "{text}");
        assert!(!loaded("auto-start-2", &text).settings.auto_start);
    }

    #[test]
    fn the_shifter_box_is_read_too() {
        let mut p = Profile::default();
        let key = |g: &str| DeviceKey { guid: g.to_string(), index: 0 };
        p.shifter.push(GearButton { device: key("shifter"), button: 0, gear: 1 });
        p.hotkeys.push(HotkeyButton { device: key("rim"), button: 3, what: 1 });
        assert!(!p.is_empty(), "a shifter alone is a set-up profile");
        let g = p.device_guids();
        assert!(g.contains("shifter") && g.contains("rim"));
    }

    #[test]
    fn key_names_parse() {
        assert_eq!(super::parse_key("F5"), Some(0x74));
        assert_eq!(super::parse_key("f12"), Some(0x7B));
        assert_eq!(super::parse_key("pgup"), Some(0x21));
        assert_eq!(super::parse_key("none"), None);
        assert_eq!(super::parse_key("F13"), None);
    }

    use super::*;

    fn key(g: &str) -> DeviceKey {
        DeviceKey { guid: g.into(), index: 0 }
    }

    #[test]
    fn a_cars_own_settings_survive_a_save() {
        let mut p = Profile::default();
        p.set_car(0xc1e908d2, "Bravado Banshee", |c| c.force = 80);
        let text = serde_json::to_string(&p).expect("writes");
        let back: Profile = serde_json::from_str(&text).expect("reads");
        assert_eq!(back.car(0xc1e908d2).force, 80);
        assert_eq!(back.strength_and_ratio(0xc1e908d2), (0.8, 9));
        assert_eq!(back.strength_and_ratio(0), (1.0, 9), "no car: the overall settings");
        let old: Profile = serde_json::from_str("{\"version\": 10}").expect("an older profile reads");
        assert!(old.cars.is_empty() && old.settings.ffb_strength == Settings::default().ffb_strength);
    }

    fn pedal(min: i16, max: i16) -> AxisBinding {
        AxisBinding { device: key("p"), axis: 0, min, max, deadzone: 0.0, gamma: 1.0, invert: false, center: None }
    }

    #[test]
    fn normal_and_backwards_pedals_both_read_zero_at_rest() {
        let normal = pedal(-32768, 32767);
        assert!(normal.pedal(-32768) < 0.001);
        assert!(normal.pedal(32767) > 0.999);
        // a pedal that rests high and reads lower as you press it: calibrated min > max
        let backwards = pedal(32767, -32768);
        assert!(backwards.pedal(32767) < 0.001);
        assert!(backwards.pedal(-32768) > 0.999);
        assert!((backwards.pedal(0) - 0.5).abs() < 0.01);
    }

    #[test]
    fn manual_invert_flips_a_pedal() {
        let mut b = pedal(0, 1000);
        b.invert = true;
        assert!(b.pedal(0) > 0.999);
        assert!(b.pedal(1000) < 0.001);
    }

    #[test]
    fn steering_is_centered_and_symmetric() {
        let s = AxisBinding { min: -20000, max: 20000, ..pedal(0, 0) };
        assert!((s.bipolar(-20000) + 1.0).abs() < 0.001);
        assert!((s.bipolar(20000) - 1.0).abs() < 0.001);
        assert!(s.bipolar(0).abs() < 0.001);
        assert!((s.bipolar(10000) - 0.5).abs() < 0.001);
    }

    #[test]
    fn an_off_center_straight_ahead_reads_zero_and_both_locks_still_reach_one() {
        // wheel rests straight at +2433, full locks at the ends of the range
        let s = AxisBinding { min: -32768, max: 32767, center: Some(2433), ..pedal(0, 0) };
        assert!(s.bipolar(2433).abs() < 0.001);
        assert!((s.bipolar(32767) - 1.0).abs() < 0.001);
        assert!((s.bipolar(-32768) + 1.0).abs() < 0.001);
        assert!((s.bipolar(2433 + (32767 - 2433) / 2) - 0.5).abs() < 0.01);
        // without a center the same reading is 7% right
        let plain = AxisBinding { center: None, ..s };
        assert!(plain.bipolar(2433) > 0.07);
    }

    #[test]
    fn deadzone_and_gamma_shape_the_curve() {
        let mut s = pedal(0, 1000);
        s.deadzone = 0.1;
        assert_eq!(s.pedal(50), 0.0);
        assert!((s.pedal(1000) - 1.0).abs() < 0.001);
        s.deadzone = 0.0;
        s.gamma = 2.0;
        assert!((s.pedal(500) - 0.25).abs() < 0.01);
    }

    #[test]
    fn degenerate_calibration_reads_zero() {
        assert_eq!(pedal(100, 100).pedal(100), 0.0);
    }

    #[test]
    fn profile_round_trips_through_json() {
        let mut p = Profile::default();
        p.axes.insert(AxisRole::Steering, AxisBinding { min: -9000, max: 9000, ..pedal(0, 0) });
        p.axes.insert(AxisRole::Brake, pedal(32767, -32768));
        p.buttons.push(ButtonBinding { device: key("w"), button: 3, to: PadButton::B });
        let dir = std::env::temp_dir().join("wheel-gearbox-test-profile.json");
        p.save(&dir).unwrap();
        let back = Profile::load(&dir).unwrap();
        std::fs::remove_file(&dir).ok();
        assert_eq!(back.axes, p.axes);
        assert_eq!(back.buttons, p.buttons);
        assert_eq!(back.settings, p.settings);
        assert!(!back.is_empty());
    }

    #[test]
    fn saving_over_a_profile_keeps_a_backup() {
        let path = std::env::temp_dir().join("wheel-gearbox-test-backup.json");
        let bak = std::env::temp_dir().join("wheel-gearbox-test-backup.json.bak");
        std::fs::remove_file(&bak).ok();
        let mut first = Profile::default();
        first.axes.insert(AxisRole::Steering, pedal(-100, 100));
        first.save(&path).unwrap();
        assert!(!bak.exists(), "no backup when there was nothing to keep");
        let second = Profile::default();
        second.save(&path).unwrap();
        let kept = Profile::load(&bak).unwrap();
        std::fs::remove_file(&path).ok();
        std::fs::remove_file(&bak).ok();
        assert_eq!(kept.axes, first.axes);
    }

    #[test]
    fn missing_fields_fall_back_to_defaults() {
        let p: Profile = serde_json::from_str("{}").unwrap();
        assert!(p.is_empty());
        assert!(p.settings.merge_with_pad);
        assert_eq!(p.settings.poll_hz, 125);
    }

    #[test]
    fn a_0_22_0_profile_with_settings_that_are_gone_still_loads() {
        // a v14 profile as saved by 0.22.0, with the delay fill and the suspension kick
        let text = r#"{"version": 14, "settings": {"v3_delay_fill": 100, "v3_suspension": 100, "v3_viscous": 10}}"#;
        let path = std::env::temp_dir().join(format!("wg-profile-test-{}.json", std::process::id()));
        std::fs::write(&path, text).unwrap();
        let p = Profile::load(&path).unwrap();
        let _ = std::fs::remove_file(&path);
        assert_eq!(p.settings.v3_smooth_ms, 20);
        assert_eq!(p.settings.v3_viscous, 10, "the user's own damping stays");
    }

    fn loaded(name: &str, text: &str) -> Profile {
        let path = std::env::temp_dir().join(format!("wg-{name}-{}.json", std::process::id()));
        std::fs::write(&path, text).unwrap();
        let p = Profile::load(&path).unwrap();
        std::fs::remove_file(&path).unwrap();
        p
    }

    #[test]
    fn a_0_47_0_profile_keeps_everything_but_the_settings_that_are_gone() {
        let mut p = Profile::default();
        p.axes.insert(AxisRole::Steering, pedal(-100, 100));
        p.buttons.push(ButtonBinding { device: key("w"), button: 4, to: PadButton::A });
        p.settings.ffb_strength = 83;
        p.settings.steer_range_car = 640;
        p.settings.drift_tyres = true;
        p.set_car(0xc1e908d2, "Bravado Banshee", |c| c.range = 500);
        let mut old = serde_json::to_value(&p).unwrap();
        old["version"] = 18.into();
        for (k, v) in [("ffb_model", 0), ("ffb_mass", 40), ("v3_suspension", 0), ("partner_drift_tyres", 1)] {
            old["settings"][k] = v.into();
        }
        old["settings"]["steer_ranges"] = true.into();
        old["settings"]["steering_gain"] = 1.0.into();
        let mut back = loaded("0-47", &old.to_string());
        back.version = p.version;
        assert_eq!(serde_json::to_value(&back).unwrap(), serde_json::to_value(&p).unwrap());
    }

    #[test]
    fn a_full_rim_profile_steers_the_same_without_the_mode() {
        let old = |gain: f32| format!(r#"{{"version": 18, "settings": {{"steer_ranges": false, "steer_one_to_one": false, "wheel_rotation": 900, "steering_gain": {gain}, "steer_range_car": 540}}, "cars": {{"7": {{"name": "x", "range": 400}}, "8": {{"name": "y", "force": 80}}}}}}"#);
        let p = loaded("full-rim", &old(1.0));
        assert_eq!([p.range(0, 0), p.range(2, 0), p.range(3, 0), p.range(0, 7)], [900; 4]);
        assert!(p.car(8).force == 80 && !p.cars.contains_key(&7));
        assert_eq!(loaded("full-rim-gain", &old(1.5)).range(0, 0), 600, "sensitivity 150% reached the lock at 600 degrees");
        // a profile saved by this version is left alone
        let again = loaded("full-rim-again", &serde_json::to_string(&p).unwrap());
        assert_eq!(serde_json::to_value(&again).unwrap(), serde_json::to_value(&p).unwrap());
    }

    #[test]
    fn a_range_wider_than_the_wheel_is_the_whole_rim() {
        let mut p = Profile::default();
        (p.settings.wheel_rotation, p.settings.steer_range_car) = (540, 900);
        assert_eq!(p.range(0, 0), 540);
        p.set_car(7, "x", |c| c.range = 400);
        assert_eq!([p.range(0, 7), p.range(0, 8)], [400, 540]);
    }
}
