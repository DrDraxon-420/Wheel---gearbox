//! An XINPUT_GAMEPAD-shaped pad state and how two of them merge.

use serde::{Deserialize, Serialize};

/// Same layout as XINPUT_GAMEPAD (12 bytes), which is what XInput hands the game.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Pad {
    pub buttons: u16,
    pub left_trigger: u8,
    pub right_trigger: u8,
    pub lx: i16,
    pub ly: i16,
    pub rx: i16,
    pub ry: i16,
}
const _: () = assert!(std::mem::size_of::<Pad>() == 12);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PadButton {
    DpadUp,
    DpadDown,
    DpadLeft,
    DpadRight,
    Start,
    Back,
    LeftThumb,
    RightThumb,
    LeftShoulder,
    RightShoulder,
    A,
    B,
    X,
    Y,
}

impl PadButton {
    /// Every button, for listing which are pressed.
    pub const ALL_FOR_DISPLAY: [PadButton; 14] = [
        Self::DpadUp,
        Self::DpadDown,
        Self::DpadLeft,
        Self::DpadRight,
        Self::Start,
        Self::Back,
        Self::LeftThumb,
        Self::RightThumb,
        Self::LeftShoulder,
        Self::RightShoulder,
        Self::A,
        Self::B,
        Self::X,
        Self::Y,
    ];

    pub const fn bit(self) -> u16 {
        match self {
            Self::DpadUp => 0x0001,
            Self::DpadDown => 0x0002,
            Self::DpadLeft => 0x0004,
            Self::DpadRight => 0x0008,
            Self::Start => 0x0010,
            Self::Back => 0x0020,
            Self::LeftThumb => 0x0040,
            Self::RightThumb => 0x0080,
            Self::LeftShoulder => 0x0100,
            Self::RightShoulder => 0x0200,
            Self::A => 0x1000,
            Self::B => 0x2000,
            Self::X => 0x4000,
            Self::Y => 0x8000,
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::DpadUp => "D-pad up",
            Self::DpadDown => "D-pad down",
            Self::DpadLeft => "D-pad left",
            Self::DpadRight => "D-pad right",
            Self::Start => "Start",
            Self::Back => "Back",
            Self::LeftThumb => "L3",
            Self::RightThumb => "R3",
            Self::LeftShoulder => "LB",
            Self::RightShoulder => "RB",
            Self::A => "A",
            Self::B => "B",
            Self::X => "X",
            Self::Y => "Y",
        }
    }
}

/// -1..1 to a thumbstick value.
pub fn stick(v: f32) -> i16 {
    (v.clamp(-1.0, 1.0) * 32767.0).round() as i16
}

/// 0..1 to a trigger value.
pub fn trigger(v: f32) -> u8 {
    (v.clamp(0.0, 1.0) * 255.0).round() as u8
}

impl Pad {
    /// Buttons ORed, the stronger trigger, sticks added and clamped (a real pad and the wheel together).
    pub fn merge(self, other: Pad) -> Pad {
        let add = |a: i16, b: i16| (i32::from(a) + i32::from(b)).clamp(-32767, 32767) as i16;
        Pad {
            buttons: self.buttons | other.buttons,
            left_trigger: self.left_trigger.max(other.left_trigger),
            right_trigger: self.right_trigger.max(other.right_trigger),
            lx: add(self.lx, other.lx),
            ly: add(self.ly, other.ly),
            rx: add(self.rx, other.rx),
            ry: add(self.ry, other.ry),
        }
    }

    pub fn set(&mut self, button: PadButton) {
        self.buttons |= button.bit();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn merge_joins_pad_and_wheel() {
        let a = Pad { buttons: 0x1000, left_trigger: 10, lx: 30000, ..Pad::default() };
        let b = Pad { buttons: 0x2000, left_trigger: 200, lx: 30000, rx: -5, ..Pad::default() };
        let m = a.merge(b);
        assert_eq!(m.buttons, 0x3000);
        assert_eq!(m.left_trigger, 200);
        assert_eq!(m.lx, 32767);
        assert_eq!(m.rx, -5);
    }

    #[test]
    fn conversions_clamp() {
        assert_eq!(stick(2.0), 32767);
        assert_eq!(stick(-2.0), -32767);
        assert_eq!(trigger(-1.0), 0);
        assert_eq!(trigger(1.0), 255);
        assert_eq!(trigger(0.5), 128);
    }
}
