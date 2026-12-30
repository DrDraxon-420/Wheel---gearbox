//! Controllers as WingVIn hands them over: one after another, each at its seat, every few milliseconds, with the button
//! numbers of Windows' GameInput. The gearbox and the menu know one controller with XInput's numbers, all of them joined.
//! This is the way from one to the other and back.

use crate::pad::{stick, trigger, Pad};

/// WingVIn's `Pad` (its crates/pengvin-mod/src/input.rs): sticks -1..1 with up positive, triggers 0..1.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct SeatPad {
    pub buttons: u32,
    pub left_trigger: f32,
    pub right_trigger: f32,
    pub left_x: f32,
    pub left_y: f32,
    pub right_x: f32,
    pub right_y: f32,
}
const _: () = assert!(std::mem::size_of::<SeatPad>() == 28);

/// GameInput's number and XInput's for each button.
const BITS: [(u32, u16); 14] = [
    (1 << 0, 0x0010),  // Menu (Start)
    (1 << 1, 0x0020),  // View (Back)
    (1 << 2, 0x1000),  // A
    (1 << 3, 0x2000),  // B
    (1 << 4, 0x4000),  // X
    (1 << 5, 0x8000),  // Y
    (1 << 6, 0x0001),  // up
    (1 << 7, 0x0002),  // down
    (1 << 8, 0x0004),  // left
    (1 << 9, 0x0008),  // right
    (1 << 10, 0x0100), // LB
    (1 << 11, 0x0200), // RB
    (1 << 12, 0x0040), // left stick
    (1 << 13, 0x0080), // right stick
];
const KNOWN: u32 = (1 << 14) - 1;

fn to_xinput(buttons: u32) -> u16 {
    BITS.iter().filter(|(g, _)| buttons & g != 0).fold(0, |all, (_, x)| all | x)
}

fn from_xinput(buttons: u16) -> u32 {
    BITS.iter().filter(|(_, x)| buttons & x != 0).fold(0, |all, (g, _)| all | g)
}

fn to_pad(p: &SeatPad) -> Pad {
    Pad {
        buttons: to_xinput(p.buttons),
        left_trigger: trigger(p.left_trigger),
        right_trigger: trigger(p.right_trigger),
        lx: stick(p.left_x),
        ly: stick(p.left_y),
        rx: stick(p.right_x),
        ry: stick(p.right_y),
    }
}

/// What the mod's rules made of the joined controllers.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Ruled {
    /// The buttons the game gets.
    pub buttons: u16,
    /// The camera stick rests (the menu is open).
    pub no_look: bool,
    /// Nothing reaches the game.
    pub nothing: bool,
}

const SEATS: usize = 8;

/// All seats. The rules run once a round, on all controllers joined, as they keep one state (which button is held since
/// when); every seat of that round then gets its share of the answer.
#[derive(Debug, Default)]
pub struct Seats {
    held: [Option<Pad>; SEATS],
    last: Option<usize>,
    /// The seat whose buttons were pressed last: a tap the rules hand over late goes there.
    hand: usize,
    joined: u16,
    ruled: Ruled,
}

impl Seats {
    /// One seat of a round. `rules` gets the joined controllers, or `None` once after the last one is gone. `pad` is
    /// changed to what the game should get.
    pub fn seat(&mut self, slot: usize, connected: bool, pad: &mut SeatPad, rules: impl FnOnce(Option<Pad>) -> Ruled) {
        if slot >= SEATS {
            return;
        }
        let there = self.held.iter().any(Option::is_some);
        self.held[slot] = connected.then(|| to_pad(pad));
        if self.held[slot].is_some_and(|p| p.buttons != 0) {
            self.hand = slot;
        }
        if self.last.is_none_or(|last| slot <= last) {
            let all = self.held.iter().flatten().copied().reduce(Pad::merge);
            self.joined = all.map_or(0, |p| p.buttons);
            self.ruled = if all.is_some() || there { rules(all) } else { Ruled::default() };
        }
        self.last = Some(slot);
        if !connected {
            return;
        }
        if self.ruled.nothing {
            *pad = SeatPad::default();
            return;
        }
        // Taken away for all, or added (a tap that was held back until it was clear what it is) for the one in use.
        let added = if slot == self.hand { self.ruled.buttons & !self.joined } else { 0 };
        pad.buttons = (pad.buttons & !KNOWN) | from_xinput((to_xinput(pad.buttons) & self.ruled.buttons) | added);
        if self.ruled.no_look {
            (pad.right_x, pad.right_y) = (0.0, 0.0);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const A: u32 = 1 << 2;
    const B: u32 = 1 << 3;
    const LB: u32 = 1 << 10;

    fn pad(buttons: u32) -> SeatPad {
        SeatPad { buttons, left_x: -0.5, right_trigger: 0.7, right_x: 0.9, ..SeatPad::default() }
    }
    fn as_it_is(p: Option<Pad>) -> Ruled {
        Ruled { buttons: p.map_or(0, |p| p.buttons), ..Ruled::default() }
    }

    #[test]
    fn every_button_has_its_own_number_both_ways() {
        for (g, x) in BITS {
            assert_eq!((to_xinput(g), from_xinput(x)), (x, g));
        }
        assert_eq!(from_xinput(to_xinput(KNOWN)), KNOWN);
        // LB is the clutch and B shifts up: these two must not be mixed up
        assert_eq!((to_xinput(LB), to_xinput(B)), (0x0100, 0x2000));
    }

    #[test]
    fn a_controller_the_rules_leave_alone_arrives_unchanged() {
        let mut s = Seats::default();
        let mut p = pad(A | 1 << 20);
        s.seat(0, true, &mut p, as_it_is);
        assert_eq!(p, pad(A | 1 << 20));
    }

    #[test]
    fn a_taken_button_is_gone_and_a_late_tap_goes_to_the_seat_in_use() {
        let mut s = Seats::default();
        // seat 0 lies on the table, seat 1 taps B
        let (mut idle, mut used) = (pad(0), pad(B | LB));
        s.seat(0, true, &mut idle, as_it_is);
        s.seat(1, true, &mut used, as_it_is);
        let (mut idle, mut used) = (pad(0), pad(B | LB));
        s.seat(0, true, &mut idle, |p| {
            assert_eq!(p.unwrap().buttons, 0x2100);
            Ruled { buttons: 0x2000, ..Ruled::default() }
        });
        s.seat(1, true, &mut used, |_| panic!("once a round"));
        assert_eq!((idle.buttons, used.buttons), (0, B), "LB is the clutch's");
        // let go: the rules hand the tap over now
        let (mut idle, mut used) = (pad(0), pad(0));
        s.seat(0, true, &mut idle, |_| Ruled { buttons: 0x2000, ..Ruled::default() });
        s.seat(1, true, &mut used, |_| panic!("once a round"));
        // (the first of the round still counts what seat 1 held a moment ago)
        assert_eq!(idle.buttons, 0);
        let (mut idle, mut used) = (pad(0), pad(0));
        s.seat(0, true, &mut idle, |_| Ruled { buttons: 0x2000, ..Ruled::default() });
        s.seat(1, true, &mut used, |_| panic!("once a round"));
        assert_eq!((idle.buttons, used.buttons), (0, B));
    }

    #[test]
    fn the_menu_keeps_the_buttons_and_the_camera_but_you_still_drive() {
        let mut s = Seats::default();
        let mut p = pad(A);
        s.seat(0, true, &mut p, |_| Ruled { no_look: true, ..Ruled::default() });
        assert_eq!(p, SeatPad { buttons: 0, right_x: 0.0, ..pad(0) });
        s.seat(0, true, &mut p, |_| Ruled { nothing: true, ..Ruled::default() });
        assert_eq!(p, SeatPad::default());
    }

    /// Without this the clutch stayed in for good when the controller went away with LB held.
    #[test]
    fn a_controller_that_goes_away_lets_go_of_everything_once() {
        let mut s = Seats::default();
        let mut asked = Vec::new();
        for connected in [false, true, false, false] {
            s.seat(0, connected, &mut pad(LB), |p| {
                asked.push(p.map(|p| p.buttons));
                Ruled::default()
            });
        }
        assert_eq!(asked, [Some(0x0100), None]);
    }
}
