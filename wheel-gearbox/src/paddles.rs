//! The wheel's shift paddles: taps become shifts, both together switch manual on or off.

/// Both paddles pressed this close together: the switch.
const TOGETHER_MS: u64 = 150;

/// What the shift paddles did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Paddle {
    Up,
    Down,
    /// Both together: switch manual on or off.
    Switch,
}

/// Turns two paddle buttons into shifts and the both-together switch, as Manual 6 reads B and X: a press waits up to
/// 150 ms (or until it is let go) to see whether the other paddle joins it; alone it is a shift, together the switch.
#[derive(Clone, Debug, Default)]
pub struct Paddles {
    /// When each went down and is still undecided (0 up, 1 down).
    deciding: [Option<u64>; 2],
    /// Held after being decided: nothing more until it is let go.
    spent: [bool; 2],
}

impl Paddles {
    pub fn update(&mut self, up: bool, down: bool, now_ms: u64) -> Option<Paddle> {
        let held = [up, down];
        for i in 0..2 {
            if held[i] && !self.spent[i] && self.deciding[i].is_none() {
                self.deciding[i] = Some(now_ms);
            }
        }
        if let [Some(a), Some(b)] = self.deciding {
            if a.abs_diff(b) <= TOGETHER_MS {
                self.deciding = [None, None];
                self.spent = held;
                return Some(Paddle::Switch);
            }
        }
        let mut event = None;
        for i in 0..2 {
            if let Some(t) = self.deciding[i] {
                if !held[i] || now_ms.saturating_sub(t) > TOGETHER_MS {
                    self.deciding[i] = None;
                    self.spent[i] = held[i];
                    event = event.or(Some(if i == 0 { Paddle::Up } else { Paddle::Down }));
                }
            }
            if !held[i] {
                self.spent[i] = false;
            }
        }
        event
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_paddle_alone_shifts_once_both_together_switch() {
        let mut p = Paddles::default();
        assert_eq!(p.update(true, false, 1000), None, "waits to see if the other joins");
        assert_eq!(p.update(true, false, 1100), None);
        assert_eq!(p.update(true, false, 1160), Some(Paddle::Up), "alone after 150 ms: shift");
        assert_eq!(p.update(true, false, 1500), None, "held: nothing more");
        assert_eq!(p.update(false, false, 1600), None);
        // a quick tap is decided when let go
        assert_eq!(p.update(false, true, 2000), None);
        assert_eq!(p.update(false, false, 2050), Some(Paddle::Down));
        // both together
        assert_eq!(p.update(true, false, 3000), None);
        assert_eq!(p.update(true, true, 3060), Some(Paddle::Switch));
        assert_eq!(p.update(true, true, 3400), None, "no shifts while both are held after the switch");
        assert_eq!(p.update(false, false, 3500), None);
        assert_eq!(p.update(false, true, 4000), None);
        assert_eq!(p.update(false, true, 4200), Some(Paddle::Down));
    }
}
