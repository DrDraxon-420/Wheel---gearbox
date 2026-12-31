//! H-pattern shifter: each mapped gear position is a held button. With the clutch released,
//! no held gear button means neutral (including with clutch-required mode enabled).
//! While a physical clutch press is held, retain the last committed gear and keep torque disconnected;
//! on release commit the final shifter position in one step. With no clutch required, shifts without
//! a pedal press still commit immediately. With clutch required, an unlicensed gear stays in N.

/// What a shifter button stands for: a gear (1..=7), reverse (-1), or the mode button (0).
pub const MODE_BUTTON: i8 = 0;
pub const REVERSE: i8 = -1;

/// The gear positions the setup asks for, in order (R last, as on most shifters' plates).
pub const TEACH_ORDER: [i8; 8] = [1, 2, 3, 4, 5, 6, 7, REVERSE];

/// The H-shifter setting: 0 off, 1 no clutch needed, 2 clutch needed.
pub const PADDLES: u32 = 0;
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

/// The last committed gear, separate from the shifter's instantaneous position.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct State {
    pub engaged: Option<i8>,
    /// A gear selected without the required clutch: wait in logical neutral.
    pub blocked: bool,
    /// A physical clutch press is in progress. No intermediate position is committed.
    pub clutch_cycle: bool,
}

impl State {
    /// Manual comes back by itself with the lever where it stands: its gear is in, no clutch asked for.
    pub fn in_gear(pos: Option<i8>) -> State {
        State { engaged: pos, ..State::default() }
    }

    /// Each input sample: while the clutch is held, keep the old gear, even if the lever
    /// crosses the neutral gate. On release only the final position is accepted.
    /// Returns true only for a change of committed gear or blocked state, not a pedal edge.
    pub fn step(&mut self, pos: Option<i8>, needs_clutch: bool, clutch_in: bool) -> bool {
        let before = (self.engaged,self.blocked);
        if clutch_in {
            self.clutch_cycle = true;
            return false;
        }
        let released = std::mem::take(&mut self.clutch_cycle);
        match pos {
            None => {
                // Actual N, with the pedal up, is always allowed without a clutch cycle.
                self.engaged = None;
                self.blocked = false;
            }
            Some(g) if released || !needs_clutch || self.engaged == Some(g) => {
                self.engaged = Some(g);
                self.blocked = false;
            }
            Some(_) => {
                self.engaged = None;
                self.blocked = true;
            }
        }
        (self.engaged,self.blocked) != before
    }

    /// Atomically publish both committed gear and open-clutch latch to the physics thread.
    /// Gear is a signed byte (-1 R, 0 N); the next bit retains the open clutch until the
    /// input thread publishes the new gear on release.
    pub fn command_word(&self) -> u32 {
        u32::from(self.engaged.unwrap_or(0) as u8) | if self.clutch_cycle { 0x100 } else { 0 }
    }
}

pub fn command_gear(word: u32) -> i32 {
    i32::from(word as u8 as i8)
}

pub fn command_clutch(word: u32) -> bool {
    word & 0x100 != 0
}

/// The reported H gear is the committed selection, not the game's transient physical ratio.
/// If the selected gear does not exist in this verified gearbox, report N instead.
pub fn reported_h_gear(word: u32, available: bool) -> i32 {
    if available { command_gear(word) } else { 0 }
}

/// Who picks the gear while an H mode is on: whichever was moved last. A paddle pull (or switching to manual with both
/// paddles) gives the gear to the paddles, wherever the lever stands; moving the lever gives it back.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Lead {
    pub paddles: bool,
    /// Where the lever stood when the paddles took over.
    lever: Option<i8>,
}

impl Lead {
    /// A paddle was pulled with the lever at `pos`. Whether the paddles took over just now.
    pub fn pulled(&mut self, pos: Option<i8>) -> bool {
        if self.paddles {
            return false;
        }
        *self = Lead { paddles: true, lever: pos };
        true
    }

    /// Each input sample: whether the lever took the gear back just now.
    pub fn lever_moved(&mut self, pos: Option<i8>) -> bool {
        if !self.paddles || pos == self.lever {
            return false;
        }
        *self = Lead::default();
        true
    }
}

/// The mode button: automatic, H with no clutch, H with the clutch, manual with the paddles, back to automatic. Takes
/// (manual, h mode) and gives the next.
pub fn next_mode(manual: bool, h: u32) -> (bool, u32) {
    match (manual, h) {
        (false, _) => (true, NO_CLUTCH),
        (true, NO_CLUTCH) => (true, WITH_CLUTCH),
        (true, WITH_CLUTCH) => (true, PADDLES),
        // the lever is back in for the next time manual comes on by another way (both paddles, the menu)
        (true, _) => (false, WITH_CLUTCH),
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

/// Effective displayed/exported gear. Logical H neutral must not inherit the last physical ratio.
pub fn effective_gear(neutral: bool, engaged: i32, reverse: i32, first: i32) -> i32 {
    if neutral { 0 }
    else if reverse >= 0 && engaged == reverse { -1 }
    else if engaged < first { 0 }
    else { engaged - first + 1 }
}

#[cfg(test)]
mod effective_tests {
    use super::*;
    #[test] fn signed_gear_convention_and_logical_neutral() {
        assert_eq!(effective_gear(true, 3, 0, 1),0);
        assert_eq!(effective_gear(true, 0, 0, 1),0);
        assert_eq!(effective_gear(false, 0, 0, 1),-1);
        assert_eq!(effective_gear(false, 3, 0, 1),3);
        assert_eq!(effective_gear(false, 1, 0, 2),0);
        assert_eq!(effective_gear(false, 2, 0, 2),1);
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
    fn manual_coming_back_by_itself_does_not_leave_the_levers_gear_out() {
        // with "clutch needed" the wheel came back in neutral until a clutch press
        let mut s = State::in_gear(Some(3));
        assert!(!s.step(Some(3), true, false));
        assert_eq!((s.engaged, s.blocked), (Some(3), false));
        s.step(Some(4), true, false);
        assert!(s.blocked, "the next gear needs the clutch as ever");
    }

    #[test]
    fn neutral_never_requires_clutch_in_either_h_mode() {
        for clutch_required in [false,true] {
            for gear in TEACH_ORDER {
                let mut s = State::default();
                s.step(Some(gear),clutch_required,true);
                s.step(Some(gear),clutch_required,false);
                assert_eq!(s.engaged,Some(gear));
                assert!(s.step(None,clutch_required,false));
                assert_eq!(s,State::default());
                assert_eq!(reported_h_gear(s.command_word(),false),0);
            }
        }
    }

    #[test]
    fn one_to_two_is_exactly_one_reported_change_on_clutch_release() {
        for needs_clutch in [false,true] {
            let mut s=State::default();
            // Establish first, then traverse neutral and second while the clutch is held.
            s.step(Some(1),needs_clutch,true);
            s.step(Some(1),needs_clutch,false);
            let mut reported=vec![reported_h_gear(s.command_word(),true)];
            for (pos,clutch) in [(Some(1),true),(None,true),(Some(2),true),(Some(2),true),(Some(2),false),(Some(2),false)] {
                s.step(pos,needs_clutch,clutch);
                assert_eq!(command_clutch(s.command_word()),clutch);
                reported.push(reported_h_gear(s.command_word(),true));
            }
            assert_eq!(reported,[1,1,1,1,1,2,2]);
        }
    }

    #[test]
    fn neutral_held_during_clutch_is_committed_on_release_including_reverse() {
        for gear in TEACH_ORDER {
            let mut s=State::default();
            s.step(Some(gear),true,true);
            s.step(Some(gear),true,false);
            assert!(!s.step(None,true,true));
            assert_eq!(command_gear(s.command_word()),i32::from(gear));
            assert!(s.step(None,true,false));
            assert_eq!(command_gear(s.command_word()),0);
            assert!(!command_clutch(s.command_word()));
        }
    }

    #[test]
    fn with_clutch_unlicensed_gear_waits_in_neutral_until_release() {
        let mut s = State::default();
        assert!(s.step(Some(1),true,false));
        assert!(s.blocked);
        assert!(!s.step(Some(1),true,true));
        assert!(s.blocked);
        assert_eq!(s.engaged,None);
        assert!(s.step(Some(1),true,false));
        assert_eq!(s.engaged,Some(1));
        assert!(!s.blocked);
        assert!(!s.step(Some(1),true,true));
        assert_eq!(s.engaged,Some(1));
        assert!(!s.step(Some(1),true,false));
        assert!(s.step(Some(2),true,false));
        assert!(s.blocked);
        assert_eq!(s.engaged,None);
    }

    #[test]
    fn a_gear_left_out_goes_in_once_its_revs_fit() {
        let mut s = State::default();
        s.step(Some(2), true, true);
        s.step(Some(2), true, false);
        s.step(None, true, false);
        // the lever in third, the revs still too high: out, grinding
        assert!(s.step(Some(3), true, false) && s.blocked);
        // they have fallen: the caller asks for no clutch
        assert!(s.step(Some(3), false, false));
        assert_eq!((s.engaged, s.blocked), (Some(3), false));
        assert!(!s.step(Some(3), true, false), "and it stays in when they no longer fit");
    }

    #[test]
    fn clutch_held_allows_multiple_positions_but_only_final_selection_commits() {
        let mut s=State::default();
        s.step(Some(1),false,false);
        for pos in [None,Some(2),None,Some(3),None,Some(REVERSE)] {
            assert!(!s.step(pos,false,true));
            assert_eq!(command_gear(s.command_word()),1);
        }
        assert!(s.step(Some(REVERSE),false,false));
        assert_eq!(command_gear(s.command_word()),-1);
        assert_eq!(reported_h_gear(s.command_word(),false),0);
        // Unavailable slot remains logical N; never reports the physical ratio.
        assert_eq!(reported_h_gear(7,false),0);
    }

    #[test]
    fn paddles_take_the_gear_in_h_mode_until_the_lever_moves() {
        for lever in [None, Some(5), Some(REVERSE)] {
            let mut l = Lead::default();
            assert!(!l.lever_moved(lever), "the lever leads: nothing to take back");
            assert!(l.pulled(lever), "the first pull takes over");
            assert!(!l.pulled(lever));
            assert!(!l.lever_moved(lever), "a lever left standing keeps the paddles in charge");
            assert!(l.paddles);
            let moved = if lever.is_some() { None } else { Some(4) };
            assert!(l.lever_moved(moved));
            assert!(!l.paddles);
            assert!(!l.lever_moved(Some(3)), "told once");
        }
    }

    #[test]
    fn the_mode_button_cycles_through_manual_with_paddles_and_back_round() {
        let mut m = (false, NO_CLUTCH);
        let mut seen = Vec::new();
        for _ in 0..5 {
            m = next_mode(m.0, m.1);
            seen.push(mode_name(m.0, m.1));
        }
        assert_eq!(seen, ["H-shifter", "H-shifter with clutch", "Manual (paddles)", "Automatic", "H-shifter"]);
        // switched to manual with both paddles or in the menu after a round, the lever still works
        assert_eq!(next_mode(true, PADDLES), (false, WITH_CLUTCH));
    }
}
