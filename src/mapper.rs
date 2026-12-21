//! Turns the current device readings plus a profile into one gamepad state.

use crate::pad::{stick, trigger, Pad, PadButton};
use crate::profile::{AxisRole, DeviceKey, Profile};

/// One device's readings at one instant.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DeviceSnapshot {
    pub key: DeviceKey,
    pub name: String,
    pub axes: Vec<i16>,
    pub buttons: Vec<bool>,
    pub hats: Vec<u8>,
    /// Per axis: false until the axis has moved since the device was opened. A device that has just been plugged in
    /// (or came back after a USB dropout) can report made-up values until its first real reading; such an axis
    /// counts as absent. Empty means all settled.
    pub settled: Vec<bool>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Car,
    Foot,
}

/// The driving controls as plain numbers, for writing straight into the vehicle.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Controls {
    /// -1 (left) .. 1 (right), steering gain applied.
    pub steer: f32,
    pub throttle: f32,
    pub brake: f32,
    pub handbrake: f32,
}

/// What to write into the vehicle for the wheel's controls this frame. A field is `None` when the wheel is idle on
/// that control, so the real gamepad keeps working (writing zeros every frame would silence it).
///
/// The game's conventions, as jaxe-coop's code documents them: steering -1..1 with **positive turning left**;
/// throttle -1..1 where the pad's brake trigger reads as a **negative throttle** (and reverses a stopped car);
/// brake and handbrake 0..1.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct DirectWrite {
    pub steer: Option<f32>,
    pub throttle: Option<f32>,
    pub brake: Option<f32>,
    pub handbrake: Option<f32>,
}

/// How braking is written in direct mode.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct DirectBrake {
    /// Leave braking and reversing to the pad's left trigger: no negative throttle, no brake input.
    pub pad_only: bool,
    /// Also write the brake input next to a negative throttle at a standstill (locked the front wheels when
    /// reversing). Rolling, the brake pedal is always the brake input.
    pub brake_key: bool,
    /// The car's forward speed, m/s (negative rolling backward).
    pub speed: f32,
    pub reverse: Reverse,
    /// The H-shifter has the gear (0.27.8): `Some(true)` in R, `Some(false)` in a forward gear or neutral. Then the
    /// shifter, not the pedals, says which way the car goes: in R the throttle drives backward (a negative throttle,
    /// the game's reverse) and the brake brakes; forward the brake never reverses. Before, the throttle in R asked the
    /// game for forward and it flipped between 1st and R.
    pub h: Option<bool>,
}

/// How the car gets into reverse.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Reverse {
    /// Holding the brake at a standstill backs up (the game's own way, but only once the car has stopped).
    #[default]
    OnBrake,
    /// The brake pedal is a negative throttle at any speed, the harder pedal winning: left-foot braking at speed throws
    /// the car into reverse. An experiment, on purpose.
    Insane,
}

/// Rolling faster than this (m/s, about 5 km/h) the brake pedal only brakes.
pub const ROLLING: f32 = 1.5;

pub const IDLE_STEER: f32 = 0.02;
/// On foot the wheel only moves you once it is turned this far (a resting wheel stands still).
const FOOT_DEADZONE: f32 = 0.08;
pub const IDLE_PEDAL: f32 = 0.01;

/// `flip` reverses direct steering on top of the game's convention, for a car that turns the wrong way.
pub fn direct_write(c: &Controls, flip: bool, brake: DirectBrake) -> DirectWrite {
    let steer = (c.steer.abs() > IDLE_STEER).then(|| if flip { c.steer } else { -c.steer });
    let handbrake = (c.handbrake > IDLE_PEDAL).then_some(c.handbrake);
    let gas = (c.throttle > IDLE_PEDAL).then_some(c.throttle);
    let brk = (c.brake > IDLE_PEDAL).then_some(c.brake);
    if brake.pad_only {
        return DirectWrite { steer, throttle: gas.filter(|_| c.throttle >= c.brake), brake: None, handbrake };
    }
    match brake.h {
        Some(true) => return DirectWrite { steer, throttle: gas.map(|g| -g), brake: brk, handbrake },
        Some(false) => return DirectWrite { steer, throttle: gas, brake: brk, handbrake },
        None => {}
    }
    let v = brake.speed;
    match brake.reverse {
        Reverse::Insane => {}
        // Rolling forward: the pedals are what they say, both at once if you like (left-foot braking).
        _ if v > ROLLING => return DirectWrite { steer, throttle: gas, brake: brk, handbrake },
        Reverse::OnBrake if v < -ROLLING => {
            // Rolling backward: holding the brake keeps backing up, the throttle brakes then goes forward (the
            // game's own convention for a reversing car).
            let throttle = if c.brake > c.throttle { brk.map(|b| -b) } else { gas };
            return DirectWrite { steer, throttle, brake: None, handbrake };
        }
        Reverse::OnBrake => {}
    }
    // Standing (or Insane at any speed): the harder pedal wins, the brake as a negative throttle (backs up).
    let braking = c.brake > IDLE_PEDAL && c.brake > c.throttle;
    // The pedal that is pressed harder wins: throttle forward; brake as a negative throttle, which brakes a moving
    // car and reverses a stopped one, exactly like the pad's left trigger. The brake input itself stays untouched
    // unless asked for: written together with a negative throttle it brakes while reversing.
    let throttle = if braking {
        (!brake.pad_only).then_some(-c.brake)
    } else {
        (c.throttle > IDLE_PEDAL).then_some(c.throttle)
    };
    let brake_key = (c.brake > IDLE_PEDAL && brake.brake_key && !brake.pad_only).then_some(c.brake);
    DirectWrite { steer, throttle, brake: brake_key, handbrake }
}

pub(crate) fn read_axis(profile: &Profile, devices: &[DeviceSnapshot], role: AxisRole) -> Option<f32> {
    let b = profile.axes.get(&role)?;
    let d = find(devices, &b.device)?;
    let raw = *d.axes.get(usize::from(b.axis))?;
    if !d.settled.get(usize::from(b.axis)).copied().unwrap_or(true) {
        return None;
    }
    Some(b.value(role, raw))
}

/// Steering, throttle, brake and handbrake from the profile, or `None` when none of their devices are present.
pub fn read_controls(profile: &Profile, devices: &[DeviceSnapshot]) -> Option<Controls> {
    let steer = read_axis(profile, devices, AxisRole::Steering);
    let throttle = read_axis(profile, devices, AxisRole::Throttle);
    let brake = read_axis(profile, devices, AxisRole::Brake);
    let handbrake = read_axis(profile, devices, AxisRole::Handbrake);
    if steer.is_none() && throttle.is_none() && brake.is_none() && handbrake.is_none() {
        return None;
    }
    Some(Controls {
        steer: (steer.unwrap_or(0.0) * profile.settings.steering_gain).clamp(-1.0, 1.0),
        throttle: throttle.unwrap_or(0.0).clamp(0.0, 1.0),
        brake: brake.unwrap_or(0.0).clamp(0.0, 1.0),
        handbrake: handbrake.unwrap_or(0.0).clamp(0.0, 1.0),
    })
}

fn find<'a>(devices: &'a [DeviceSnapshot], key: &DeviceKey) -> Option<&'a DeviceSnapshot> {
    devices.iter().find(|d| &d.key == key)
}

/// SDL hat bits: up 1, right 2, down 4, left 8.
/// Hat directions as buttons (0.27.3): button `HAT_BUTTONS + 4 * hat + dir`, dir 0 up, 1 right, 2 down, 3 left, so a
/// D-pad direction on the rim can be a car button or a hotkey like any button.
pub const HAT_BUTTONS: u8 = 240;

/// A device's buttons and its hats' directions, as (button, down).
pub fn buttons_of(d: &DeviceSnapshot) -> Vec<(u8, bool)> {
    let mut v: Vec<(u8, bool)> = d.buttons.iter().take(usize::from(HAT_BUTTONS)).enumerate().map(|(i, &b)| (i as u8, b)).collect();
    for (h, &hat) in d.hats.iter().take(4).enumerate() {
        for dir in 0..4u8 {
            v.push((HAT_BUTTONS + 4 * h as u8 + dir, hat & (1 << dir) != 0));
        }
    }
    v
}

/// Whether button `n` (a hat direction from [`HAT_BUTTONS`] up) is down.
pub fn button_down(d: &DeviceSnapshot, n: u8) -> bool {
    if n >= HAT_BUTTONS {
        let k = n - HAT_BUTTONS;
        d.hats.get(usize::from(k / 4)).is_some_and(|&h| h & (1 << (k % 4)) != 0)
    } else {
        d.buttons.get(usize::from(n)).copied().unwrap_or(false)
    }
}

/// "button 12", or "D-pad left" for a hat direction (a second hat: "hat 2 left").
pub fn button_name(n: u8) -> String {
    if n >= HAT_BUTTONS {
        let k = n - HAT_BUTTONS;
        let dir = ["up", "right", "down", "left"][usize::from(k % 4)];
        if k / 4 == 0 { format!("D-pad {dir}") } else { format!("hat {} {dir}", k / 4 + 1) }
    } else {
        format!("button {n}")
    }
}

/// The D-pad bit a hat direction button gives (through `hat_to_dpad`), if it is one.
pub fn hat_dpad_bit(n: u8) -> Option<u16> {
    (n >= HAT_BUTTONS).then(|| [PadButton::DpadUp, PadButton::DpadRight, PadButton::DpadDown, PadButton::DpadLeft][usize::from((n - HAT_BUTTONS) % 4)].bit())
}

fn hat_to_dpad(hat: u8, pad: &mut Pad) {
    if hat & 1 != 0 {
        pad.set(PadButton::DpadUp);
    }
    if hat & 2 != 0 {
        pad.set(PadButton::DpadRight);
    }
    if hat & 4 != 0 {
        pad.set(PadButton::DpadDown);
    }
    if hat & 8 != 0 {
        pad.set(PadButton::DpadLeft);
    }
}

/// Builds the pad the game should see, or `None` when none of the profile's devices are connected
/// (the caller then lets go of the virtual pad so a real controller is untouched).
///
/// With `direct` true (the plugin is writing steering, throttle, brake and handbrake into the vehicle itself) those
/// four are left out of the pad in a car, so they are not applied twice.
/// `direct`: steering, throttle and handbrake are written straight into the car, so they stay off the pad (the pedal
/// triggers are the exception, see `Settings::direct_pad_triggers`). `manual_on`: the gearbox mod is on, so the clutch
/// pedal may press LB (see `Settings::clutch_only_in_manual`).
pub fn build_pad(profile: &Profile, devices: &[DeviceSnapshot], mode: Mode, direct: bool, manual_on: bool) -> Option<Pad> {
    let s = &profile.settings;

    let any_present = profile.axes.values().any(|b| find(devices, &b.device).is_some())
        || profile.buttons.iter().any(|b| find(devices, &b.device).is_some());
    if !any_present {
        return None;
    }

    let read = |role: AxisRole| read_axis(profile, devices, role);
    let skip_driving = direct && mode == Mode::Car;
    // Pedal triggers stay on the pad in direct mode when asked to: Manual 6 matches its car by them.
    let skip_triggers = skip_driving && !s.direct_pad_triggers;

    let mut pad = Pad::default();

    // Second stick works in both modes.
    if let Some(v) = read(AxisRole::LookX) {
        pad.rx = stick(v);
    }
    if let Some(v) = read(AxisRole::LookY) {
        pad.ry = stick(v);
    }

    let pedals = mode == Mode::Car || s.pedals_on_foot;
    if pedals {
        if let Some(v) = read(AxisRole::Throttle).filter(|_| !skip_triggers) {
            pad.right_trigger = trigger(v);
        }
        if let Some(v) = read(AxisRole::Brake).filter(|_| !skip_triggers) {
            pad.left_trigger = trigger(v);
        }
        if s.clutch_to_left_shoulder && (manual_on || !s.clutch_only_in_manual) {
            if let Some(v) = read(AxisRole::Clutch) {
                if v > s.clutch_threshold {
                    pad.set(PadButton::LeftShoulder);
                }
            }
        }
        if let Some(v) = read(AxisRole::Handbrake).filter(|_| !skip_driving) {
            if v > s.handbrake_threshold {
                pad.set(s.handbrake_button);
            }
        }
    }

    match mode {
        Mode::Car => {
            if let Some(v) = read(AxisRole::Steering).filter(|_| !skip_driving) {
                pad.lx = stick(v * s.steering_gain);
            }
        }
        Mode::Foot => {
            if let Some(v) = read(AxisRole::WalkX) {
                pad.lx = stick(v);
            } else if s.foot_wheel_turns {
                // the wheel turns left and right, with a little dead zone so a wheel at rest stands still
                if let Some(v) = read(AxisRole::Steering) {
                    let v = (v * s.steering_gain).clamp(-1.0, 1.0);
                    let d = FOOT_DEADZONE;
                    pad.lx = stick(if v.abs() < d { 0.0 } else { (v - d * v.signum()) / (1.0 - d) });
                }
            }
            if let Some(v) = read(AxisRole::WalkY) {
                pad.ly = stick(v);
            } else if s.foot_pedals_walk {
                let forward = read(AxisRole::Throttle).unwrap_or(0.0);
                let back = read(AxisRole::Brake).unwrap_or(0.0).max(read(AxisRole::Clutch).unwrap_or(0.0));
                pad.ly = stick((forward - back).clamp(-1.0, 1.0));
            }
        }
    }

    let buttons = if mode == Mode::Foot && !profile.buttons_foot.is_empty() { &profile.buttons_foot } else { &profile.buttons };
    for b in buttons {
        if let Some(d) = find(devices, &b.device) {
            if button_down(d, b.button) {
                pad.set(b.to);
            }
        }
    }

    if s.hat_to_dpad {
        let rim = profile
            .axes
            .get(&AxisRole::Steering)
            .map(|b| &b.device)
            .or_else(|| profile.buttons.first().map(|b| &b.device));
        if let Some(d) = rim.and_then(|k| find(devices, k)) {
            if let Some(&hat) = d.hats.first() {
                hat_to_dpad(hat, &mut pad);
            }
        }
    }

    Some(pad)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::profile::{AxisBinding, ButtonBinding};

    fn key(g: &str) -> DeviceKey {
        DeviceKey { guid: g.into(), index: 0 }
    }

    fn axis(dev: &str, axis: u8, min: i16, max: i16) -> AxisBinding {
        AxisBinding { device: key(dev), axis, min, max, deadzone: 0.0, gamma: 1.0, invert: false, center: None }
    }

    fn rig() -> Profile {
        let mut p = Profile::default();
        p.axes.insert(AxisRole::Steering, axis("wheel", 0, -10000, 10000));
        // the "frankenstein" pedals: throttle on one device and inverted, brake on another, handbrake on a third
        p.axes.insert(AxisRole::Throttle, axis("moza", 1, 32767, -32768));
        p.axes.insert(AxisRole::Brake, axis("loadcell", 0, 0, 32767));
        p.axes.insert(AxisRole::Handbrake, axis("desk", 0, -32768, 32767));
        p.axes.insert(AxisRole::Clutch, axis("moza", 2, 32767, -32768));
        p.axes.insert(AxisRole::WalkX, axis("wheel", 3, -32768, 32767));
        p.axes.insert(AxisRole::WalkY, axis("wheel", 4, -32768, 32767));
        p.buttons.push(ButtonBinding { device: key("wheel"), button: 2, to: PadButton::B });
        p
    }

    fn snap(guid: &str, axes: Vec<i16>, buttons: Vec<bool>, hats: Vec<u8>) -> DeviceSnapshot {
        DeviceSnapshot { key: key(guid), name: guid.into(), axes, buttons, hats, settled: vec![] }
    }

    fn devices(steer: i16, thr: i16, brk: i16, hb: i16) -> Vec<DeviceSnapshot> {
        vec![
            snap("wheel", vec![steer, 0, 0, 0, 0], vec![false, false, true], vec![1]),
            snap("moza", vec![0, thr, 32767], vec![], vec![]),
            snap("loadcell", vec![brk], vec![], vec![]),
            snap("desk", vec![hb], vec![], vec![]),
        ]
    }

    #[test]
    fn car_mode_combines_three_pedal_devices_and_the_wheel() {
        let p = rig();
        // full right lock, throttle fully pressed (inverted pedal reads low), brake half, handbrake up
        let pad = build_pad(&p, &devices(10000, -32768, 16384, 32767), Mode::Car, false, true).unwrap();
        assert_eq!(pad.lx, 32767);
        assert_eq!(pad.right_trigger, 255);
        assert!((i32::from(pad.left_trigger) - 128).abs() <= 1);
        assert!(pad.buttons & PadButton::A.bit() != 0, "handbrake pedal presses A");
        assert!(pad.buttons & PadButton::B.bit() != 0, "wheel button 2 is B");
        assert!(pad.buttons & PadButton::DpadUp.bit() != 0, "hat up is D-pad up");
        assert!(pad.buttons & PadButton::LeftShoulder.bit() == 0, "clutch pedal at rest");
    }

    #[test]
    fn pedals_at_rest_read_zero() {
        let p = rig();
        let pad = build_pad(&p, &devices(0, 32767, 0, -32768), Mode::Car, false, true).unwrap();
        assert_eq!(pad.right_trigger, 0);
        assert_eq!(pad.left_trigger, 0);
        assert_eq!(pad.lx, 0);
        assert_eq!(pad.buttons & PadButton::A.bit(), 0);
    }

    #[test]
    fn foot_mode_walks_with_the_rim_stick_and_ignores_rim_rotation_and_pedals() {
        let p = rig();
        let mut d = devices(10000, -32768, 32767, 32767);
        d[0].axes[3] = 32767; // rim stick right
        d[0].axes[4] = -32768; // rim stick down
        let pad = build_pad(&p, &d, Mode::Foot, false, true).unwrap();
        assert_eq!(pad.lx, 32767);
        assert_eq!(pad.ly, -32767);
        assert_eq!(pad.right_trigger, 0);
        assert_eq!(pad.left_trigger, 0);
        assert_eq!(pad.buttons & PadButton::A.bit(), 0);
        assert!(pad.buttons & PadButton::B.bit() != 0, "buttons still work on foot");
    }

    #[test]
    fn pedals_on_foot_can_be_switched_on() {
        let mut p = rig();
        p.settings.pedals_on_foot = true;
        let pad = build_pad(&p, &devices(0, -32768, 0, -32768), Mode::Foot, false, true).unwrap();
        assert_eq!(pad.right_trigger, 255);
    }

    #[test]
    fn clutch_pedal_presses_lb() {
        let p = rig();
        let mut d = devices(0, 32767, 0, -32768);
        d[1].axes[2] = -32768; // clutch to the floor (inverted pedal)
        let pad = build_pad(&p, &d, Mode::Car, false, true).unwrap();
        assert!(pad.buttons & PadButton::LeftShoulder.bit() != 0);
    }

    #[test]
    fn a_missing_device_only_loses_its_own_controls() {
        let p = rig();
        let mut d = devices(10000, -32768, 32767, 32767);
        d.remove(2); // load cell unplugged
        let pad = build_pad(&p, &d, Mode::Car, false, true).unwrap();
        assert_eq!(pad.left_trigger, 0);
        assert_eq!(pad.right_trigger, 255);
    }

    #[test]
    fn nothing_connected_means_let_go() {
        let p = rig();
        assert!(build_pad(&p, &[], Mode::Car, false, true).is_none());
        let other = vec![snap("some-gamepad", vec![0, 0], vec![true], vec![])];
        assert!(build_pad(&p, &other, Mode::Car, false, true).is_none());
    }

    #[test]
    fn direct_steering_follows_the_games_convention_positive_is_left() {
        let right = Controls { steer: 0.5, ..Controls::default() };
        assert_eq!(direct_write(&right, false, DirectBrake::default()).steer, Some(-0.5), "wheel right sends a negative value");
        let left = Controls { steer: -0.8, ..Controls::default() };
        assert_eq!(direct_write(&left, false, DirectBrake::default()).steer, Some(0.8));
        assert_eq!(direct_write(&right, true, DirectBrake::default()).steer, Some(0.5), "flip reverses it");
    }

    #[test]
    fn braking_sends_only_a_negative_throttle_never_the_brake_input() {
        let none = DirectBrake::default();
        let c = Controls { brake: 0.7, ..Controls::default() };
        let w = direct_write(&c, false, none);
        assert_eq!(w.throttle, Some(-0.7), "brake as negative throttle: brakes a moving car, reverses a stopped one");
        assert_eq!(w.brake, None, "the brake input next to a negative throttle locked the front wheels");
        let gas = Controls { throttle: 0.9, ..Controls::default() };
        assert_eq!(direct_write(&gas, false, none).throttle, Some(0.9));
        assert_eq!(direct_write(&gas, false, none).brake, None);
        // the harder pedal wins
        let both = Controls { throttle: 0.6, brake: 0.3, ..Controls::default() };
        assert_eq!(direct_write(&both, false, none).throttle, Some(0.6));
        let more_brake = Controls { throttle: 0.2, brake: 0.9, ..Controls::default() };
        assert_eq!(direct_write(&more_brake, false, none).throttle, Some(-0.9));
    }

    #[test]
    fn the_brake_input_is_only_written_when_asked_for() {
        let c = Controls { brake: 0.7, ..Controls::default() };
        let old = DirectBrake { pad_only: false, brake_key: true, ..DirectBrake::default() };
        assert_eq!(direct_write(&c, false, old).brake, Some(0.7));
        assert_eq!(direct_write(&c, false, old).throttle, Some(-0.7));
        let pad = DirectBrake { pad_only: true, brake_key: true, ..DirectBrake::default() };
        let w = direct_write(&c, false, pad);
        assert_eq!((w.throttle, w.brake), (None, None), "pad only: the pad's left trigger does all of it");
        let gas = Controls { throttle: 0.5, ..Controls::default() };
        assert_eq!(direct_write(&gas, false, pad).throttle, Some(0.5), "the throttle is still direct");
    }

    #[test]
    fn an_idle_wheel_writes_nothing_so_a_real_controller_still_works() {
        let idle = Controls { steer: 0.01, throttle: 0.0, brake: 0.005, handbrake: 0.0 };
        assert_eq!(direct_write(&idle, false, DirectBrake::default()), DirectWrite::default());
    }

    #[test]
    fn direct_mode_keeps_steering_handbrake_and_pedals_off_the_pad() {
        let mut p = rig();
        let d = devices(10000, -32768, 16384, 32767);
        let pad = build_pad(&p, &d, Mode::Car, true, true).unwrap();
        assert_eq!(pad.lx, 0, "steering goes direct only");
        assert_eq!(pad.buttons & PadButton::A.bit(), 0, "handbrake goes direct too");
        // 0.27.17: the pedals too (with them the game saw a controller and flipped to the mouse and back each frame)
        assert_eq!((pad.right_trigger, pad.left_trigger), (0, 0), "the pedals go direct only");
        p.settings.direct_pad_triggers = true;
        let pad = build_pad(&p, &d, Mode::Car, true, true).unwrap();
        assert_eq!(pad.right_trigger, 255, "still there for whoever turns it on");
        assert!(pad.buttons & PadButton::B.bit() != 0, "buttons still reach the pad");
        // on foot the pad path is used regardless
        let foot = build_pad(&p, &d, Mode::Foot, true, true).unwrap();
        assert_eq!(foot.right_trigger, 0);
    }

    #[test]
    fn the_pedal_triggers_can_be_kept_off_the_pad_in_direct_mode() {
        let mut p = rig();
        p.settings.direct_pad_triggers = false;
        let pad = build_pad(&p, &devices(10000, -32768, 16384, 32767), Mode::Car, true, true).unwrap();
        assert_eq!((pad.left_trigger, pad.right_trigger), (0, 0));
    }

    #[test]
    fn the_clutch_only_presses_lb_while_the_gearbox_is_manual() {
        let p = rig();
        let mut d = devices(0, 32767, 0, -32768);
        d[1].axes[2] = -32768; // clutch to the floor
        let auto = build_pad(&p, &d, Mode::Car, false, false).unwrap();
        assert_eq!(auto.buttons & PadButton::LeftShoulder.bit(), 0, "an automatic car must not get LB (weapon wheel)");
        let manual = build_pad(&p, &d, Mode::Car, false, true).unwrap();
        assert!(manual.buttons & PadButton::LeftShoulder.bit() != 0);
        let mut always = p.clone();
        always.settings.clutch_only_in_manual = false;
        assert!(build_pad(&always, &d, Mode::Car, false, false).unwrap().buttons & PadButton::LeftShoulder.bit() != 0);
    }

    #[test]
    fn read_controls_gives_plain_numbers() {
        let mut p = rig();
        p.settings.steering_gain = 1.0;
        let c = read_controls(&p, &devices(5000, -32768, 16384, 32767)).unwrap();
        assert!((c.steer - 0.5).abs() < 0.01);
        assert!((c.throttle - 1.0).abs() < 0.001);
        assert!((c.brake - 0.5).abs() < 0.01);
        assert!((c.handbrake - 1.0).abs() < 0.001);
        assert!(read_controls(&p, &[]).is_none());
    }

    #[test]
    fn steering_gain_reaches_lock_sooner() {
        let mut p = rig();
        p.settings.steering_gain = 2.0;
        let pad = build_pad(&p, &devices(5000, 32767, 0, -32768), Mode::Car, false, true).unwrap();
        assert_eq!(pad.lx, 32767);
    }

    #[test]
    fn on_foot_the_pedals_walk_and_the_wheel_turns() {
        let mut p = rig();
        p.axes.remove(&AxisRole::WalkX);
        p.axes.remove(&AxisRole::WalkY);
        // throttle down, wheel half right
        let pad = build_pad(&p, &devices(5000, -32768, 0, -32768), Mode::Foot, false, false).unwrap();
        assert!(pad.ly > 32000, "throttle walks forward ({})", pad.ly);
        assert!(pad.lx > 12000 && pad.lx < 20000, "half a turn is a bit less than half a stick past the dead zone ({})", pad.lx);
        assert_eq!(pad.right_trigger, 0, "no shooting with the throttle on foot");
        // brake walks back; a wheel at rest stands still
        let pad = build_pad(&p, &devices(300, 32767, 32767, -32768), Mode::Foot, false, false).unwrap();
        assert!(pad.ly < -32000);
        assert_eq!(pad.lx, 0);
        // off when asked
        p.settings.foot_pedals_walk = false;
        p.settings.foot_wheel_turns = false;
        let pad = build_pad(&p, &devices(5000, -32768, 0, -32768), Mode::Foot, false, false).unwrap();
        assert_eq!((pad.lx, pad.ly), (0, 0));
    }

    #[test]
    fn on_foot_buttons_can_differ_from_the_car() {
        let mut p = rig();
        p.buttons_foot.push(ButtonBinding { device: key("wheel"), button: 2, to: PadButton::LeftShoulder });
        let d = devices(0, 32767, 0, -32768);
        let car = build_pad(&p, &d, Mode::Car, false, false).unwrap();
        assert!(car.buttons & PadButton::B.bit() != 0);
        let foot = build_pad(&p, &d, Mode::Foot, false, false).unwrap();
        assert!(foot.buttons & PadButton::LeftShoulder.bit() != 0);
        assert_eq!(foot.buttons & PadButton::B.bit(), 0);
    }

    #[test]
    fn an_axis_that_has_not_moved_since_the_device_appeared_counts_as_absent() {
        let p = rig();
        // the load cell just came back from a USB dropout: it reads half travel until it really moves
        let mut d = devices(0, -32768, 16000, -32768);
        assert!(read_controls(&p, &d).unwrap().brake > 0.3);
        d[2].settled = vec![false];
        let c = read_controls(&p, &d).unwrap();
        assert_eq!(c.brake, 0.0, "an unsettled brake is no brake");
        d[2].settled = vec![true];
        assert!(read_controls(&p, &d).unwrap().brake > 0.3);
    }

    #[test]
    fn rolling_forward_the_brake_brakes_and_never_reverses() {
        let rolling = DirectBrake { speed: 20.0, ..DirectBrake::default() };
        // left-foot braking at speed with the throttle down
        let c = Controls { throttle: 1.0, brake: 0.8, ..Controls::default() };
        let w = direct_write(&c, false, rolling);
        assert_eq!((w.throttle, w.brake), (Some(1.0), Some(0.8)), "both pedals as they are, no reverse");
        let only_brake = Controls { brake: 0.9, ..Controls::default() };
        let w = direct_write(&only_brake, false, rolling);
        assert_eq!((w.throttle, w.brake), (None, Some(0.9)));
        // stopped: the brake backs up
        let w = direct_write(&only_brake, false, DirectBrake::default());
        assert_eq!((w.throttle, w.brake), (Some(-0.9), None));
        // rolling backward with the brake held: keeps backing up
        let w = direct_write(&only_brake, false, DirectBrake { speed: -3.0, ..DirectBrake::default() });
        assert_eq!(w.throttle, Some(-0.9));
    }

    #[test]
    fn the_h_shifter_says_which_way() {
        let c = Controls { steer: 0.0, throttle: 0.6, brake: 0.0, handbrake: 0.0 };
        let r = DirectBrake { h: Some(true), ..DirectBrake::default() };
        assert_eq!(direct_write(&c, false, r).throttle, Some(-0.6), "in R the throttle backs up");
        let b = Controls { brake: 0.8, throttle: 0.0, ..c };
        let f = DirectBrake { h: Some(false), ..DirectBrake::default() };
        let w = direct_write(&b, false, f);
        assert_eq!((w.throttle, w.brake), (None, Some(0.8)), "in a forward gear at a standstill the brake only brakes");
        assert_eq!(direct_write(&b, false, r).brake, Some(0.8), "in R the brake brakes");
    }

    #[test]
    fn insane_reverse_throws_it_into_reverse_at_speed() {
        let insane = DirectBrake { speed: 25.0, reverse: Reverse::Insane, ..DirectBrake::default() };
        let c = Controls { throttle: 0.3, brake: 0.8, ..Controls::default() };
        assert_eq!(direct_write(&c, false, insane).throttle, Some(-0.8));
    }
}
