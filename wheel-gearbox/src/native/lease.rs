//! Routes to game memory the mod found by searching (the car's steering lock).
//!
//! The game moves its data around while it runs (a car's handling is rebuilt mid-drive). A place found once keeps
//! the route that led to it: the owner it belongs to (the player's gearbox) and links "the pointer at A still points
//! at B". 0.12.4 to 0.13.3 walked the route again before writing the steering lock (the lock changer); 0.13.4 dropped
//! the changer, so nothing found this way is written any more and the routes are only kept with what was found.

use super::image;

const MAX_LINKS: usize = 4;

/// The route to a place we write: the owner it belongs to and up to four links.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Lease {
    /// The player's gearbox when the place was found (0: no owner check).
    owner: u64,
    links: [(usize, u64); MAX_LINKS],
    n: u8,
}

impl Lease {
    pub const fn new(owner: u64) -> Self {
        Self { owner, links: [(0, 0); MAX_LINKS], n: 0 }
    }

    /// Adds a link: the 8 bytes at `at` must still be `expect`. Links past the fourth are ignored.
    #[must_use]
    pub fn with(mut self, at: usize, expect: u64) -> Self {
        if (self.n as usize) < MAX_LINKS {
            self.links[self.n as usize] = (at, expect);
            self.n += 1;
        }
        self
    }

    /// Whether the route still leads here: the owner is still the player's, and every link still points where it did.
    /// The error says which part changed.
    pub fn check(&self) -> Result<(), String> {
        if self.owner != 0 {
            // No car right now (just got out, putting the stock lock back): the links below still have to hold.
            let now = super::gearbox::player_gearbox();
            if now != self.owner && now != 0 {
                return Err(format!("the car's gearbox changed ({:#x} -> {now:#x})", self.owner));
            }
        }
        for &(at, expect) in &self.links[..self.n as usize] {
            let mut b = [0u8; 8];
            if !image::safe_read(at, &mut b) {
                return Err(format!("{at:#x} is gone"));
            }
            let v = u64::from_le_bytes(b);
            if v != expect {
                return Err(format!("{at:#x} now holds {v:#x}, not {expect:#x}"));
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn links_past_four_are_ignored() {
        let l = Lease::new(0).with(1, 1).with(2, 2).with(3, 3).with(4, 4).with(5, 5);
        assert_eq!(l.n, 4);
    }
}
