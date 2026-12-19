//! H-pattern shifter (0.22.0): each gear position is a button the shifter holds down. Taught once in the wheel setup
//! (put the shifter in 1st: the first button that comes on is 1st, then 2nd... R), the way MirachWhale's own mod does
//! it. No mapped button held is neutral: the clutch stays open, so the engine revs freely and the car rolls.
//!
//! Modes: off (the paddles shift as before), H with no clutch needed, H with the clutch needed (a gear only goes in
//! while the clutch is down; moved in without it, the car stays in neutral until the clutch is pressed). A mode button
//! can cycle automatic, H with no clutch, H with the clutch.

/// What a shifter button stands for: a gear (1..=7), reverse (-1), or the mode button (0).
pub const MODE_BUTTON: i8 = 0;
pub const REVERSE: i8 = -1;

/// The gear positions the setup asks for, in order (R last, as on most shifters' plates).
pub const TEACH_ORDER: [i8; 8] = [1, 2, 3, 4, 5, 6, 7, REVERSE];

/// The H-shifter setting: 0 off, 1 no clutch needed, 2 clutch needed.
pub const OFF: u32 = 0;
pub const NO_CLUTCH: u32 = 1;
pub const WITH_CLUTCH: u32 = 2;

pub fn gear_name(g: i8) -> String {
    match g {
        REVERSE => "R".into(),
        MODE_BUTTON => "the mode button".into(),
        1 => "1st".into(),
        2 => "2nd".into(),
        3 => "3rd".into(),
        n => format!("{n}th"),
    }
}

/// Where the shifter sits: the gear of the first held gear button, `None` for neutral.
pub fn position(held: impl IntoIterator<Item = i8>) -> Option<i8> {
    held.into_iter().find(|&g| g != MODE_BUTTON)
}

/// The gear that is in, from where the shifter sits. Kept between steps for the clutch rule.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct State {
    pub engaged: Option<i8>,
    /// Moved into a gear without the clutch (clutch needed): waiting in neutral.
    pub blocked: bool,
}

impl State {
    /// One step: `pos` where the shifter sits, `needs_clutch` the mode, `clutch_in` the pedal (or button).
    /// Returns whether what is engaged changed.
    pub fn step(&mut self, pos: Option<i8>, needs_clutch: bool, clutch_in: bool) -> bool {
        let before = *self;
        match pos {
            None => {
                self.engaged = None;
                self.blocked = false;
            }
            Some(g) if self.engaged == Some(g) => {}
            Some(g) => {
                if !needs_clutch || clutch_in {
                    self.engaged = Some(g);
                    self.blocked = false;
                } else {
                    // a real gearbox grinds and stays out; here it stays in neutral until the clutch goes down
                    self.engaged = None;
                    self.blocked = true;
                }
            }
        }
        *self != before
    }
}

/// The mode button: automatic, H with no clutch, H with the clutch, back to automatic. Takes (manual, h mode) and
/// gives the next.
pub fn next_mode(manual: bool, h: u32) -> (bool, u32) {
    match (manual, h) {
        (false, _) => (true, NO_CLUTCH),
        (true, NO_CLUTCH) => (true, WITH_CLUTCH),
        (true, WITH_CLUTCH) => (false, WITH_CLUTCH),
        // manual with the paddles (H off): to H
        (true, _) => (true, NO_CLUTCH),
    }
}

pub fn mode_name(manual: bool, h: u32) -> &'static str {
    match (manual, h) {
        (false, _) => "Automatic",
        (true, NO_CLUTCH) => "H-shifter",
        (true, WITH_CLUTCH) => "H-shifter with clutch",
        (true, _) => "Manual (paddles)",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_button_is_neutral_and_a_button_is_its_gear() {
        assert_eq!(position([]), None);
        assert_eq!(position([3]), Some(3));
        assert_eq!(position([MODE_BUTTON, REVERSE]), Some(REVERSE));
        let mut s = State::default();
        assert!(s.step(Some(1), false, false));
        assert_eq!(s.engaged, Some(1));
        assert!(s.step(None, false, false));
        assert_eq!(s.engaged, None);
        assert!(s.step(Some(2), false, false));
        assert!(!s.step(Some(2), false, false));
    }

    #[test]
    fn with_the_clutch_a_gear_waits_in_neutral_for_it() {
        let mut s = State::default();
        // into 1st without the clutch: neutral, blocked
        s.step(Some(1), true, false);
        assert_eq!(s, State { engaged: None, blocked: true });
        // clutch down: 1st goes in, and stays in once the clutch comes up
        s.step(Some(1), true, true);
        assert_eq!(s.engaged, Some(1));
        s.step(Some(1), true, false);
        assert_eq!(s.engaged, Some(1));
        // out to neutral and into 2nd without the clutch: stays in neutral
        s.step(None, true, false);
        s.step(Some(2), true, false);
        assert_eq!(s.engaged, None);
        // with the clutch held through the whole shift: straight in
        s.step(None, true, true);
        s.step(Some(3), true, true);
        assert_eq!(s.engaged, Some(3));
    }

    #[test]
    fn the_mode_button_cycles_automatic_h_and_h_with_clutch() {
        let mut m = (false, NO_CLUTCH);
        let mut seen = Vec::new();
        for _ in 0..4 {
            m = next_mode(m.0, m.1);
            seen.push(mode_name(m.0, m.1));
        }
        assert_eq!(seen, ["H-shifter", "H-shifter with clutch", "Automatic", "H-shifter"]);
        assert_eq!(next_mode(true, OFF), (true, NO_CLUTCH));
    }
}
