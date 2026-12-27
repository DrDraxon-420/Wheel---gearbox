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
    pub const ALL: [u8; 7] = [WHEEL, SPEED_MODE, LIMIT_UP, LIMIT_DOWN, RAIN, DRIFT, DASH];
    pub fn name(what: u8) -> &'static str {
        match what {
            WHEEL => "Wheel on / off",
            SPEED_MODE => "Speed limit: off / limiter / cruise",
            LIMIT_UP => "Limit +5 mph",
            LIMIT_DOWN => "Limit -5 mph",
            RAIN => "Rain on / off",
            DRIFT => "Drift tyres on / off",
            DASH => "Next dashboard",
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
    /// Multiplies steering before it is clamped; above 1.0 reaches full lock sooner.
    pub steering_gain: f32,
    /// Clutch pedal presses LB (manual 6's clutch) past this travel.
    pub clutch_to_left_shoulder: bool,
    pub clutch_threshold: f32,
    /// The gradual clutch: how much of the pedal's travel the bite takes, percent (0 = off: the clutch is a switch).
    pub clutch_bite: u32,
    /// Which pad button the handbrake pedal presses past its threshold.
    pub handbrake_button: PadButton,
    pub handbrake_threshold: f32,
    /// Ask the game whether the player is in a vehicle (falls back to the car/foot hotkey when it cannot).
    pub auto_vehicle_detect: bool,
    /// Manual ignition, only active with an assigned ignition button.
    pub manual_ignition: bool,
    /// Write steering, throttle, brake and handbrake straight into the vehicle (the game's natives) instead of through
    /// the gamepad, which skips the game's stick smoothing. F7 toggles it in game.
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
    /// Only press LB for the clutch while Manual 6 is on (the plugin follows the B+X switch), so the clutch pedal
    /// cannot open the weapon wheel in an automatic car.
    pub clutch_only_in_manual: bool,
    /// Hotkeys: "F1".."F12", or "none". The game's own F6 (co-op menu), F9 (fps), F10 (settings) and F11 are
    /// deliberately not used.
    pub key_direct: String,
    pub key_mode: String,
    /// Flips the plugin's idea of whether Manual 6 is on, if it ever disagrees with the game.
    pub key_manual: String,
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
    /// Controller buttons for the manual gearbox (names: A B X Y LB RB LS RS UP DOWN LEFT RIGHT VIEW): taps shift,
    /// held past a moment the game gets the button back. Both shift buttons together switch manual on and off.
    pub pad_shift_up: String,
    pub pad_shift_down: String,
    /// Held in manual while driving: the clutch ("off" for none).
    pub pad_clutch: String,
    /// Standalone mod: the speed / rpm / gear readout over the game, and its unit.
    pub overlay: bool,
    pub speed_kmh: bool,
    pub key_overlay: String,
    /// Standalone mod: restarts force feedback (closes and reopens the wheel's effects).
    pub key_ffb: String,
    /// Show every message in the game's hint box. Off: only mapping prompts and problems are shown (the box is large
    /// and holds the game's input while it is up); everything still goes to the log.
    pub show_messages: bool,
    /// Force feedback on the wheel (needs SDL3.dll next to the plugin and the wheel's driver software running).
    pub ffb: bool,
    /// Reverses the direction of the constant forces for a wheel that pushes the wrong way.
    pub ffb_flip: bool,
    /// Overall strength and the strength of each part, in percent (100 = the built-in tuning).
    pub ffb_strength: u32,
    pub ffb_centering: u32,
    pub ffb_cornering: u32,
    pub ffb_slide: u32,
    /// Damping at a standstill and at speed (it blends from max to min by about 70 km/h).
    pub ffb_damper: u32,
    pub ffb_damper_min: u32,
    pub ffb_road: u32,
    /// Bumps and knocks, separate from the road texture.
    pub ffb_bumps: u32,
    /// Response curve: 0 linear, 1 gamma, 2 boosted (a steep start that tapers off); `ffb_curve_amount` in percent.
    pub ffb_curve: u32,
    pub ffb_curve_amount: u32,
    /// The smallest force a wheel is given once there is any, in percent (for wheels with a dead zone; 0 = off).
    pub ffb_antideadzone: u32,
    /// Averages the tyre force over this many game readings (0 = raw).
    pub ffb_smoothing: u32,
    /// How gradually the tyre force builds, percent.
    pub ffb_buildup: u32,
    /// Fastest change of the tyre force, in percent of full scale per tenth of a second (0 = no limit).
    pub ffb_rate_limit: u32,
    /// Prediction: how far ahead of the game's last reading the tyre force is projected, in percent of one reading
    /// (the game reports about 30 times a second, so 100 = about 33 ms ahead; 0 = none).
    pub ffb_lead: u32,
    /// Load transfer from the body's movement: front load from dive, weight from roll, suspension kicks (percent).
    pub ffb_load: u32,
    pub ffb_roll: u32,
    pub ffb_suspension: u32,
    /// The front tyres' own slip and ground contact from the game (the car map) for the rack force.
    pub ffb_game_tyres: bool,
    /// The front tyres locking or spinning as a judder in the rim, percent.
    pub ffb_slip_feel: u32,
    /// The force feedback model: 0 = the IKT model (built the way ikt's Manual Transmission 5.9 works),
    /// 1 = the previous model.
    pub ffb_model: u32,
    /// The IKT model's settings (his defaults, from his telemetry). Torques in hundredths of a newton-metre unless
    /// said; the wheelbase's rated torque in tenths.
    pub v3_wheelbase_nm10: u32,
    /// The front's sideways acceleration for full force, tenths of m/s².
    pub v3_full_lat10: u32,
    pub v3_rack: u32,
    pub v3_fade_end: u32,
    pub v3_fade_min: u32,
    pub v3_load_low: u32,
    pub v3_load_mid: u32,
    pub v3_load_high: u32,
    /// Thousandths of a newton-metre per degree a second.
    pub v3_viscous: u32,
    pub v3_viscous_max: u32,
    pub v3_resist: u32,
    pub v3_scrub: u32,
    pub v3_collision: u32,
    /// His remaining V3 settings. Crossovers: lower in tenths of Hz, upper in Hz.
    pub v3_load_low_hz10: u32,
    pub v3_load_high_hz: u32,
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
    /// Suspension (his legacy effect, 0 by default) and its smoothing time (hundredths s).
    pub v3_suspension: u32,
    pub v3_suspension_time: u32,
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
    /// The keyboard key that switches the wheel off for a controller and back.
    pub key_wheel: String,
    /// Heavier cars, heavier wheel: how much the car's real mass sets the force, percent.
    pub ffb_mass: u32,
    /// Degrees of rotation set in the wheel's software (Pit House): lock to lock.
    pub wheel_rotation: u32,
    /// 1:1 steering: the rim turns the front wheels by the car's own steering ratio instead of full rim = full lock.
    pub steer_one_to_one: bool,
    /// With 1:1: rim degrees per road-wheel degree (9 puts a 40 degree car's lock at 720 degrees lock to lock).
    pub steer_ratio: u32,
    /// With 1:1: a wall of force where the car's steering lock ends.
    pub soft_lock: bool,
    /// Outside 1:1 (as IKT's Manual Transmission): how much of the rim turns the front wheels to full lock,
    /// per vehicle type, degrees lock to lock; past it, the soft lock. Off: the whole rim is the lock, as before.
    pub steer_ranges: bool,
    pub steer_range_car: u32,
    pub steer_range_bike: u32,
    pub steer_range_boat: u32,
    /// In manual: holding the brake at a standstill backs up (off: only with the gearbox shifted into R).
    pub manual_reverse_on_brake: bool,
    /// In manual: the mod works the clutch at walking pace (stop in any gear, pull away in the gear held); it never
    /// changes gear.
    pub manual_auto_clutch: bool,
    /// Experiment: the brake pedal is a negative throttle at any speed (left-foot braking throws the car into reverse).
    pub insane_reverse: bool,
    /// The car's real steering lock in degrees while you drive it (0 = the car's own).
    pub steer_lock_override: u32,
    /// Gauge position (0 bottom right, 1 bottom centre, 2 bottom left, 3 top right, 4 top left) and size (percent).
    pub gauge_pos: u32,
    pub gauge_size: u32,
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
    /// Cheats: the game's reduced grip, and nitrous in cars without it.
    pub drift_tyres: bool,
    pub nitrous_any: bool,
    /// A blinker goes off by itself after the turn.
    pub blinker_cancel: bool,
    /// How strongly flat tyres and bare rims feel, percent.
    pub ffb_flat: u32,
    /// Gear shifts and missed gears, and the rear sliding, felt in the wheel, percent.
    pub ffb_shift: u32,
    pub ffb_rear: u32,
    /// The handbrake by how far it is pulled: its force at a full pull, percent of the car's own (0 = the game's way).
    pub handbrake_pull: u32,
    /// Whether the slow motion button works (one press on, the next off), and its share of normal speed, percent.
    pub slow_motion: bool,
    pub slow_percent: u32,
    /// The drift score of the car you drive.
    pub drift_score: bool,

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
    /// Experiment: look for the car's suspension and tyre data for force feedback (logs what it finds).

    /// Opens the tuning menu over the game.
    pub key_menu: String,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            merge_with_pad: true,
            pedals_on_foot: false,
            hat_to_dpad: true,
            steering_gain: 1.0,
            clutch_to_left_shoulder: true,
            clutch_threshold: 0.5,
            clutch_bite: 0,
            handbrake_button: PadButton::A,
            handbrake_threshold: 0.5,
            auto_vehicle_detect: true,
            manual_ignition: false,
            direct_inputs: false,
            direct_steer_flip: false,
            direct_pad_triggers: false,
            direct_brake_pad_only: false,
            direct_brake_key: false,
            clutch_only_in_manual: true,
            key_direct: "F7".into(),
            key_mode: "none".into(),
            key_manual: "F3".into(),
            start_in_car_mode: true,
            poll_hz: 125,
            show_messages: false,
            foot_pedals_walk: true,
            foot_wheel_turns: true,
            paddles_direct: true,
            start_manual: false,
            pad_shift_up: "B".into(),
            pad_shift_down: "X".into(),
            pad_clutch: "LB".into(),
            overlay: true,
            speed_kmh: false,
            key_overlay: "F2".into(),
            key_ffb: "F4".into(),
            ffb: true,
            ffb_flip: false,
            ffb_strength: 50,
            ffb_centering: 0,
            ffb_cornering: 100,
            ffb_slide: 100,
            ffb_damper: 25,
            ffb_damper_min: 20,
            ffb_road: 50,
            ffb_bumps: 100,
            ffb_curve: 0,
            ffb_curve_amount: 100,
            ffb_antideadzone: 0,
            ffb_smoothing: 0,
            ffb_buildup: 50,
            ffb_rate_limit: 0,
            ffb_lead: 0,
            ffb_load: 100,
            ffb_roll: 50,
            ffb_suspension: 50,
            ffb_game_tyres: true,
            ffb_slip_feel: 100,
            ffb_model: 0,
            v3_wheelbase_nm10: 40,
            v3_full_lat10: 150,
            v3_rack: 100,
            v3_fade_end: 150,
            v3_fade_min: 25,
            v3_load_low: 50,
            v3_load_mid: 100,
            v3_load_high: 0,
            v3_viscous: 5,
            v3_viscous_max: 10,
            v3_resist: 20,
            v3_scrub: 100,
            v3_collision: 50,
            v3_load_low_hz10: 10,
            v3_load_high_hz: 10,
            v3_resist_from: 5,
            v3_resist_full: 60,
            v3_resist_deadband: 5,
            v3_scrub_stiff: 50,
            v3_scrub_break: 100,
            v3_scrub_relax: 25,
            v3_scrub_full10: 1,
            v3_scrub_zero10: 20,
            v3_suspension: 0,
            v3_suspension_time: 10,
            v3_smooth_ms: 20,
            h_shifter: 1,
            speed_limit: 0,
            limit_offset: 6,
            cruise_accel: 150,
            cruise_decel: 200,
            key_wheel: "F8".into(),
            ffb_mass: 50,
            theme: 5,
            gauge_style: 0,
            dash_colours: 0,
            rain: false,
            rain_level: 1,
            wet_road: 0,
            smoke: 0,
            smoke_bright: 100,
            drift_tyres: false,
            nitrous_any: false,
            blinker_cancel: true,
            ffb_flat: 100,
            ffb_shift: 50,
            ffb_rear: 50,
            handbrake_pull: 0,
            slow_motion: false,
            slow_percent: 40,
            drift_score: true,
            wheel_rotation: 900,
            steer_one_to_one: false,
            steer_ratio: 9,
            soft_lock: true,
            steer_ranges: true,
            steer_range_car: 630,
            steer_range_bike: 180,
            steer_range_boat: 360,
            key_menu: "F5".into(),
            manual_reverse_on_brake: true,
            manual_auto_clutch: true,
            insane_reverse: false,
            steer_lock_override: 0,
            gauge_pos: 0,
            gauge_size: 100,

            ffb_safety: false,
            raw_steering: true,
            cabin_wheel: false,
            hands_slide: false,
            drift_camera: false,
            drift_camera_share: 70,
        }
    }
}

/// Written into saved profiles; older numbers get `migrate`d on load.
pub const PROFILE_VERSION: u32 = 18;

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

impl Profile {
    /// This car's settings (the defaults for a car never changed, or no car: hash 0).
    pub fn car(&self, hash: u32) -> CarTune {
        self.cars.get(&hash).cloned().filter(|_| hash != 0).unwrap_or_default()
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
        // car buttons bound in an older version to entries that are gone are dropped
        profile.action_buttons.retain(|b| crate::actions::by_id(b.action).is_some());
        Ok(profile)
    }

    /// Brings settings written by an older version up to date.
    fn migrate(&mut self) {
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
        // suspension force left the menu in 0.21.1, so a profile that had it on could not turn it off: back
        // to ikt's default (0). Smoothing comes in at its default (20 ms) through the missing field.
        if self.version < 15 {
            self.settings.v3_suspension = 0;
        }
        // the car range 630 (540-720 tested best; 720 was the default), and the menu has only the V3 model.
        if self.version < 14 {
            if self.settings.steer_range_car == 720 {
                self.settings.steer_range_car = 630;
            }
            self.settings.ffb_model = 0;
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
        // a calmer wheel. At 8% at speed the rim swung around centre 2-5 times a second and raced into a
        // drift on its own (0.18.8's log); 20% at speed, 25% standing, as a floor for older profiles.
        if self.version < 11 {
            self.settings.ffb_damper_min = self.settings.ffb_damper_min.max(20);
            self.settings.ffb_damper = self.settings.ffb_damper.max(25);
        }
        // a light damper at speed against the force swinging around centre (still off if set so by hand later).
        if self.version < 9 && self.settings.ffb_damper_min == 0 {
            self.settings.ffb_damper_min = 5;
        }
        // 8% (the centre still swung 1.5-3 times a second at 5%); only a profile still on the old default.
        if self.version < 10 && self.settings.ffb_damper_min == 5 {
            self.settings.ffb_damper_min = 8;
        }
        if self.version < 8 {
            self.settings.ffb_load = 100;
            self.settings.ffb_roll = 50;
            self.settings.ffb_suspension = 50;
        }
        // the damper no longer grows with the strength, and a lighter default; prediction is new.
        if self.version < 7 {
            if self.settings.ffb_damper == 30 && self.settings.ffb_damper_min == 10 {
                self.settings.ffb_damper = 15;
                self.settings.ffb_damper_min = 0;
            }
            self.settings.ffb_lead = 100;
        }
        // the force model is raw now; the old centring spring (100) and damper (100) meant something else.
        if self.version < 6 {
            self.settings.ffb_centering = 0;
            self.settings.ffb_damper = 15;
            self.settings.ffb_damper_min = 0;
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
        assert!(old.cars.is_empty() && old.settings.ffb_slip_feel == 100);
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
    fn a_0_22_0_profile_loses_the_delay_fill_and_hidden_suspension() {
        // a v14 profile as saved by 0.22.0: the delay fill (gone) and suspension on (no longer in the menu)
        let text = r#"{"version": 14, "settings": {"v3_delay_fill": 100, "v3_suspension": 100, "v3_viscous": 10}}"#;
        let path = std::env::temp_dir().join(format!("wg-profile-test-{}.json", std::process::id()));
        std::fs::write(&path, text).unwrap();
        let p = Profile::load(&path).unwrap();
        let _ = std::fs::remove_file(&path);
        assert_eq!(p.settings.v3_suspension, 0);
        assert_eq!(p.settings.v3_smooth_ms, 20);
        assert_eq!(p.settings.v3_viscous, 10, "the user's own damping stays");
    }
}
