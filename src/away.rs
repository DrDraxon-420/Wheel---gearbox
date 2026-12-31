//! Automatic while something else drives: a player in manual on the wheel grabs the keyboard or a controller (to shoot,
//! say), where shifting and a clutch are in the way. The gearbox goes to automatic then, and back to manual when the
//! wheel is used again. Off by default.

/// One round of the device thread.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Seen {
    /// The setting.
    pub on: bool,
    /// A wheel or pedals of the profile are connected: without them nobody hands over anything.
    pub wheel_here: bool,
    pub in_car: bool,
    /// A controller or the keyboard drives, or the wheel is switched off.
    pub away: bool,
    /// The wheel was steered or its gas or brake pressed.
    pub wheel_used: bool,
    pub manual: bool,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Away {
    was_away: bool,
    /// Automatic is on because of us: manual comes back with the wheel.
    ours: bool,
}

impl Away {
    /// The gearbox to switch to now: `Some(true)` manual, `Some(false)` automatic.
    pub fn step(&mut self, s: Seen) -> Option<bool> {
        let away = s.in_car && s.away;
        let took_over = away && !self.was_away;
        self.was_away = away;
        // manual again by the player's own hand: nothing to give back
        if s.manual {
            self.ours = false;
        }
        if !s.on {
            // switched off while automatic was ours: as if it had never been on
            return std::mem::take(&mut self.ours).then_some(true);
        }
        if took_over && s.manual && s.wheel_here {
            self.ours = true;
            return Some(false);
        }
        if self.ours && s.in_car && !s.away && s.wheel_used {
            self.ours = false;
            return Some(true);
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const WHEEL: Seen = Seen { on: true, wheel_here: true, in_car: true, away: false, wheel_used: true, manual: true };
    const KEYS: Seen = Seen { away: true, wheel_used: false, ..WHEEL };

    /// Plays rounds with the gearbox following; gives manual or not after each.
    fn drive(a: &mut Away, manual: &mut bool, rounds: &[Seen]) -> Vec<bool> {
        rounds
            .iter()
            .map(|r| {
                if let Some(m) = a.step(Seen { manual: *manual, ..*r }) {
                    *manual = m;
                }
                *manual
            })
            .collect()
    }

    /// Biqjunior, 2026-12-31: "when changed to another input would changed it back to automatic".
    #[test]
    fn grabbing_the_keyboard_in_manual_goes_to_automatic_and_the_wheel_brings_manual_back() {
        let (mut a, mut manual) = (Away::default(), true);
        assert_eq!(drive(&mut a, &mut manual, &[WHEEL, KEYS, KEYS, WHEEL, KEYS, WHEEL]), [true, false, false, true, false, true]);
    }

    #[test]
    fn off_or_without_a_wheel_the_gearbox_is_left_alone() {
        for s in [Seen { on: false, ..KEYS }, Seen { wheel_here: false, ..KEYS }] {
            let (mut a, mut manual) = (Away::default(), true);
            assert_eq!(drive(&mut a, &mut manual, &[s, s]), [true, true]);
        }
    }

    #[test]
    fn who_drove_automatic_on_the_wheel_stays_in_automatic() {
        let (mut a, mut manual) = (Away::default(), false);
        assert_eq!(drive(&mut a, &mut manual, &[WHEEL, KEYS, WHEEL]), [false; 3]);
    }

    #[test]
    fn manual_picked_on_the_keyboard_stays() {
        let (mut a, mut manual) = (Away::default(), true);
        drive(&mut a, &mut manual, &[WHEEL, KEYS]);
        manual = true;
        assert_eq!(drive(&mut a, &mut manual, &[KEYS, KEYS]), [true, true], "not taken away again");
        manual = false;
        assert_eq!(drive(&mut a, &mut manual, &[KEYS, WHEEL]), [false, false], "nor is automatic, picked after that");
    }

    #[test]
    fn getting_out_and_back_in_waits_for_the_wheel_to_be_used() {
        let (mut a, mut manual) = (Away::default(), true);
        let foot = Seen { in_car: false, away: false, wheel_used: false, ..WHEEL };
        let sitting = Seen { wheel_used: false, ..WHEEL };
        assert_eq!(drive(&mut a, &mut manual, &[KEYS, foot, sitting, KEYS, foot, sitting, WHEEL]), [false, false, false, false, false, false, true]);
    }

    #[test]
    fn switching_it_off_on_the_keyboard_gives_manual_back() {
        let (mut a, mut manual) = (Away::default(), true);
        assert_eq!(drive(&mut a, &mut manual, &[KEYS, Seen { on: false, ..KEYS }, Seen { on: false, ..KEYS }]), [false, true, true]);
    }
}
