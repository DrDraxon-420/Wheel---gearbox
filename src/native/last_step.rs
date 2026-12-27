//! Steering at the game's last step: the wheel's value goes in where the game turns it into front wheel angles.
//!
//! Raw steering (`steer`) puts the wheel into the car's table of inputs, one step earlier. After that the game still
//! adds the change of its own steering help on top (0.022 of full lock on average in slides, 0.047 in the worst block
//! of an 0.33.0 log), and the value waits for the mod's next game tick. The function hooked here (game+0x5135ca0, found
//! by kipavy for gta6-wheel; their finding, our code) is the last one before the wheels: rcx the car's wheel part
//! (slot 50 in the car map), xmm1 the steering (-1..1 of the car's lock, left positive), xmm3 the help added to it, and
//! the fifth argument says who steers: 0 nobody (the wheels run free), 1 and 2 a driver, 3 the game setting the angle
//! itself. For the car the wheel drives, in 1 and 2 only and only with a fresh value, the steering becomes the wheel's
//! and the help 0. The game's own limit on how fast road wheels turn, and each wheel's own angle, still come after it.
//!
//! It runs for every car in the game, several times a frame: atomics only, no lock, no log. The device thread writes
//! the wheel's value itself, so nothing waits for a frame. Raw steering keeps running underneath, and steers where this
//! cannot (another mod has the place, a bike, no fresh value).

use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering::Acquire, Ordering::Relaxed, Ordering::Release};

use super::hook::{self, Regs};
use super::{carmap, log, tick};

pub const SET_STEER: usize = 0x513_5ca0;
/// push r15; push r14; push r13; push r12: whole instructions, nothing position-dependent.
pub const SET_STEER_PROLOGUE: [u8; 8] = [0x41, 0x57, 0x41, 0x56, 0x41, 0x55, 0x41, 0x54];

/// Whether the hook is in.
pub static INSTALLED: AtomicBool = AtomicBool::new(false);

/// A value older than this (ms) is not used: the device thread stopped, or the wheel let go.
const FRESH_MS: u64 = 100;

/// One car steered here: its wheel part (0 = none), the steering (f32 bits, left positive) and when it was set (ms).
struct Car {
    part: AtomicU64,
    steer: AtomicU32,
    at: AtomicU64,
}

/// The car the wheel drives, and the tandem partner's while the mod drives that.
static CARS: [Car; 2] = [const { Car { part: AtomicU64::new(0), steer: AtomicU32::new(0), at: AtomicU64::new(0) } }; 2];
/// The player's car in [`CARS`], and the partner's.
pub const MINE: usize = 0;
pub const PARTNER: usize = 1;
/// The partner's calls: steered here, and by who the game says steers (0, 1, 2, 3, anything else).
static PARTNERS: [AtomicU64; 6] = [const { AtomicU64::new(0) }; 6];

/// What the game's own steering help wanted to add, before it was taken out: the partner's car, and yours. Calls while the
/// car slides, the sum of its sizes and the largest, in thousandths of full steering.
static HELP: [[AtomicU64; 3]; 2] = [const { [const { AtomicU64::new(0) }; 3] }; 2];
/// Whether each of the two cars slides now, told by who steers it.
static SLIDES: [AtomicBool; 2] = [const { AtomicBool::new(false) }; 2];

pub fn slides(who: usize, on: bool) {
    SLIDES[who].store(on, Relaxed);
}

fn helps(who: usize, help: f32) {
    if SLIDES[who].load(Relaxed) && help.is_finite() {
        let size = (help.abs() * 1000.0).min(1e6) as u64;
        let [n, sum, most] = &HELP[who];
        n.fetch_add(1, Relaxed);
        sum.fetch_add(size, Relaxed);
        most.fetch_max(size, Relaxed);
    }
}

/// What the game's help offered in slides since the last call: average and most, shares of full steering.
fn help(who: usize) -> String {
    let [n, sum, most] = [0, 1, 2].map(|i: usize| HELP[who][i].swap(0, Relaxed));
    if n == 0 { "not seen in a slide".into() } else { format!("{:.3} on average, {:.3} at most", sum as f64 / 1000.0 / n as f64, most as f64 / 1000.0) }
}

/// Whether the game's own steering help runs for a car with a driver of the game's, beside yours, for the log.
pub fn help_report() -> String {
    format!("the game's own help wanted to add, in slides, of full steering: {}; in your car: {}", help(PARTNER), help(MINE))
}

/// The partner's counts since the last call, for the log.
pub fn partner_report() -> String {
    let n: [u64; 6] = std::array::from_fn(|i| PARTNERS[i].swap(0, Relaxed));
    format!("the last steering step ran for it {} times, {} of them with the mod's steering (the game said: nobody steers {}, a driver {} and {}, the game itself {}, other {})", n[1..].iter().sum::<u64>(), n[0], n[1], n[2], n[3], n[4], n[5])
}

/// Steers the car with the wheel part `part`: `left` is -1..1 of its lock, left positive.
pub fn set(who: usize, part: u64, left: f32, now: u64) {
    let car = &CARS[who];
    car.steer.store(left.to_bits(), Relaxed);
    car.at.store(now, Release);
    car.part.store(part, Release);
}

/// The game steers that car again.
pub fn let_go(who: usize) {
    CARS[who].part.store(0, Release);
}

/// What that car is steered with, for the tests' stand-in of the game.
#[cfg(test)]
pub fn told(who: usize) -> (u64, f32, u64) {
    let c = &CARS[who];
    (c.part.load(Relaxed), f32::from_bits(c.steer.load(Relaxed)), c.at.load(Relaxed))
}

/// The steering to put in, or `None` to leave the game's: only where a driver steers (1, 2), only while fresh.
fn decide(mode: u32, now: u64, at: u64, left: f32) -> Option<f32> {
    (matches!(mode, 1 | 2) && now.saturating_sub(at) < FRESH_MS && left.is_finite()).then(|| left.clamp(-1.0, 1.0))
}

// For the log, the player's car only.
static USED: AtomicU64 = AtomicU64::new(0);
/// Calls left alone, by who steers (0, 1, 2, 3, anything else); 1 and 2 are left alone only without a fresh value.
static LEFT: [AtomicU64; 5] = [const { AtomicU64::new(0) }; 5];
static AGE_SUM: AtomicU64 = AtomicU64::new(0);
static AGE_MAX: AtomicU64 = AtomicU64::new(0);
/// The wheel part last steered here.
static USED_FOR: AtomicU64 = AtomicU64::new(0);

/// Before the game's last steering step, for every car.
///
/// # Safety
/// Called only by the hook's thunk, at the entry of game+0x5135ca0, with its saved registers.
pub unsafe extern "C" fn before(regs: *mut Regs) {
    // SAFETY: the thunk's saved registers.
    let part = unsafe { (*regs).rcx };
    let Some(who) = CARS.iter().position(|c| part != 0 && c.part.load(Acquire) == part) else { return };
    let _inside = super::watchdog::Inside::new(super::watchdog::IN_LAST_STEP);
    let car = &CARS[who];
    // SAFETY: the function's fifth argument, at its entry.
    let mode = unsafe { hook::stack_arg_u32(regs, 5) };
    let (now, at) = (tick::now_ms(), car.at.load(Acquire));
    let left = decide(mode, now, at, f32::from_bits(car.steer.load(Relaxed)));
    if who == MINE {
        note(mode, now.saturating_sub(at), left.is_some());
    }
    if who == PARTNER {
        PARTNERS[1 + (mode as usize).min(4)].fetch_add(1, Relaxed);
        PARTNERS[0].fetch_add(u64::from(left.is_some()), Relaxed);
    }
    // SAFETY: the function's fourth argument, as the thunk saved it.
    helps(who, unsafe { hook::saved_xmm_f32(regs, 3) });
    if let Some(v) = left {
        // SAFETY: the thunk loads the registers from these slots when this returns.
        unsafe {
            hook::set_saved_xmm_f32(regs, 1, v);
            hook::set_saved_xmm_f32(regs, 3, 0.0);
        }
        if who == MINE {
            USED_FOR.store(part, Relaxed);
        }
    }
}

fn note(mode: u32, age: u64, ours: bool) {
    if !ours {
        LEFT[(mode as usize).min(4)].fetch_add(1, Relaxed);
        return;
    }
    USED.fetch_add(1, Relaxed);
    AGE_SUM.fetch_add(age, Relaxed);
    AGE_MAX.fetch_max(age, Relaxed);
}

/// The device thread's side: finds the wheel part of the car the wheel drives and hands the steering over.
#[derive(Default)]
pub struct Driver {
    ent: usize,
    part: u64,
    /// When the part was last looked up (ms).
    looked: u64,
    /// The car the first use, or the reason for none, was logged for.
    told: usize,
}

impl Driver {
    /// One pass of the device thread: `steer` (left positive) while the wheel steers the car `ent` here, else `None`.
    pub fn step(&mut self, ent: usize, steer: Option<f32>, now: u64) {
        let Some(left) = steer.filter(|_| ent != 0) else {
            let_go(MINE);
            return;
        };
        if ent != self.ent {
            *self = Driver { ent, ..Driver::default() };
            let_go(MINE);
        }
        // Looked up again ten times a second: the game may move a car's parts, and the owner is checked every time.
        if self.looked == 0 || now.saturating_sub(self.looked) >= 100 {
            self.looked = now;
            match carmap::wheel_part(ent) {
                Ok((part, _)) => self.part = part as u64,
                Err(e) => {
                    self.part = 0;
                    if self.told != ent && carmap::ready() {
                        self.told = ent;
                        log::line(format!("steering at the last step: not in this car ({e}); it steers as before"));
                    }
                }
            }
        }
        if self.part == 0 {
            let_go(MINE);
            return;
        }
        set(MINE, self.part, left, now);
        if self.told != ent && USED_FOR.load(Relaxed) == self.part {
            self.told = ent;
            log::line("steering at the last step: works in this car (the wheel's value goes in right where the game turns the front wheels)");
        }
    }
}

/// The counts since the last call, for the log; `None` when the function never ran for the player's car.
pub fn report(secs: f64) -> Option<String> {
    let used = USED.swap(0, Relaxed);
    let left: [u64; 5] = std::array::from_fn(|i| LEFT[i].swap(0, Relaxed));
    let (age, age_max) = (AGE_SUM.swap(0, Relaxed), AGE_MAX.swap(0, Relaxed));
    if used == 0 && left.iter().all(|&n| n == 0) {
        return None;
    }
    let n = used.max(1) as f64;
    Some(format!(
        "steering at the last step: used {used} times ({:.0} a second), the wheel's value {:.1} ms old on average, {age_max} ms at most; left to the game: {} with nobody steering, {} set by the game itself, {} without a fresh value, {} other",
        used as f64 / secs.max(0.001),
        age as f64 / n,
        left[0],
        left[3],
        left[1] + left[2],
        left[4],
    ))
}

/// Whether the game drives the car by itself (the cinematic camera's auto-drive, on by holding Square or X), so the
/// wheel's steering stands aside.
///
/// Two words in the car's input part (+0x9c and +0xa8, found by kipavy for gta6-wheel) are not 0 while the player
/// drives and 0 while the game does. In a car just taken they can be 0 all the time, so only a change counts: driven by
/// the player for a while, then by the game.
#[derive(Default)]
pub struct GameDrives {
    part: u64,
    /// The player has driven since (ms), and the words have been 0 since.
    player_since: Option<u64>,
    zero_since: Option<u64>,
    on: bool,
}

impl GameDrives {
    /// The player must have driven this long before a change counts, and the change must hold this long (ms).
    const DRIVEN_MS: u64 = 1500;
    const HOLDS_MS: u64 = 150;

    pub fn on(&self) -> bool {
        self.on
    }

    /// Reads the words of the car's input part `part` (0: not driving) and says when the answer changes.
    pub fn look(&mut self, part: u64, now: u64) {
        let word = |off: usize| super::image::read(part as usize + off, 4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]));
        let words = if part == 0 { None } else { word(0x9c).zip(word(0xa8)) };
        if self.step(part, words, now) {
            log::line(if self.on {
                "the game drives the car itself (auto-drive): the wheel's steering at the last step and the wheel in the car stand aside"
            } else {
                "you drive the car again"
            });
        }
    }

    /// Whether the answer changed. An unreadable or half-set pair changes nothing.
    fn step(&mut self, part: u64, words: Option<(u32, u32)>, now: u64) -> bool {
        if part != self.part {
            let was = self.on;
            *self = GameDrives { part, ..GameDrives::default() };
            return was;
        }
        let was = self.on;
        match words {
            Some((0, 0)) => {
                let since = *self.zero_since.get_or_insert(now);
                let driven = self.player_since.is_some_and(|p| since.saturating_sub(p) >= Self::DRIVEN_MS);
                self.on |= driven && now.saturating_sub(since) >= Self::HOLDS_MS;
            }
            Some((a, b)) if a != 0 && b != 0 => {
                if self.on || self.zero_since.is_some() || self.player_since.is_none() {
                    self.player_since = Some(now);
                }
                self.zero_since = None;
                self.on = false;
            }
            _ => {}
        }
        was != self.on
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_last_step_is_only_taken_where_a_driver_steers() {
        assert_eq!(decide(1, 1050, 1000, 0.4), Some(0.4));
        assert_eq!(decide(2, 1050, 1000, -0.4), Some(-0.4));
        assert_eq!(decide(0, 1050, 1000, 0.4), None, "nobody steers: the wheels run free");
        assert_eq!(decide(3, 1050, 1000, 0.4), None, "the game sets the angle itself");
        assert_eq!(decide(7, 1050, 1000, 0.4), None);
    }

    #[test]
    fn an_old_or_broken_wheel_value_leaves_the_games_steering() {
        assert_eq!(decide(1, 1099, 1000, 0.4), Some(0.4));
        assert_eq!(decide(1, 1100, 1000, 0.4), None, "the device thread stopped");
        assert_eq!(decide(1, 1050, 1000, f32::NAN), None);
        assert_eq!(decide(1, 1050, 1000, 1.7), Some(1.0));
    }

    #[test]
    fn the_game_drives_only_after_the_player_did() {
        let (on, off) = (Some((1, 1)), Some((0, 0)));
        // a car just taken reads 0 while the player drives it: never the game's
        let mut g = GameDrives::default();
        for t in (0..45_000).step_by(50) {
            g.step(5, off, t);
            assert!(!g.on());
        }
        // driven for a while, then handed to the game, then taken back
        let mut g = GameDrives::default();
        for t in (0..3_000).step_by(50) {
            assert!(!g.step(5, on, t));
        }
        for t in (3_000..3_150).step_by(50) {
            assert!(!g.step(5, off, t), "a moment at 0 is not enough");
        }
        assert!(g.step(5, off, 3_150) && g.on());
        assert!(!g.step(5, None, 3_200) && g.on(), "one failed read changes nothing");
        assert!(g.step(5, on, 3_250) && !g.on());
        // and not again straight away
        for t in (3_300..4_000).step_by(50) {
            assert!(!g.step(5, off, t));
        }
    }

    #[test]
    fn leaving_the_car_ends_the_games_drive() {
        let mut g = GameDrives::default();
        g.step(5, Some((1, 1)), 0);
        g.step(5, Some((1, 1)), 50);
        g.step(5, Some((0, 0)), 2_000);
        assert!(g.step(5, Some((0, 0)), 2_200) && g.on());
        assert!(g.step(0, None, 2_250) && !g.on());
        assert!(!g.step(9, Some((0, 0)), 2_300), "another car starts over");
    }
}

/// The routine as the game runs it: a stand-in with the real function's first bytes and arguments, on Windows (or
/// under Wine).
#[cfg(all(test, windows))]
mod hooked {
    use super::*;
    use windows_sys::Win32::System::Memory::{VirtualAlloc, MEM_COMMIT, MEM_RESERVE, PAGE_EXECUTE_READWRITE};

    #[test]
    fn the_wheel_steers_its_own_car_and_no_other() {
        // push r15; r14; r13; r12 | vaddss xmm0,xmm1,xmm3 | pop r12; r13; r14; r15; ret
        let mut code = SET_STEER_PROLOGUE.to_vec();
        code.extend([0xC5, 0xF2, 0x58, 0xC3, 0x41, 0x5C, 0x41, 0x5D, 0x41, 0x5E, 0x41, 0x5F, 0xC3]);
        // SAFETY: a fresh page of ours.
        let entry = unsafe {
            let p = VirtualAlloc(std::ptr::null(), 4096, MEM_COMMIT | MEM_RESERVE, PAGE_EXECUTE_READWRITE) as *mut u8;
            std::ptr::copy_nonoverlapping(code.as_ptr(), p, code.len());
            hook::hook_entry(p as usize, &SET_STEER_PROLOGUE, before).unwrap();
            p
        };
        // SAFETY: the code above.
        let game: extern "C" fn(u64, f32, f32, f32, u32) -> f32 = unsafe { std::mem::transmute(entry) };
        let (mine, theirs) = (0x7000_1000u64, 0x7000_2000u64);
        assert_eq!(game(mine, 0.25, 0.0, 0.125, 1), 0.375, "nobody steers here yet");
        set(MINE, mine, -0.5, tick::now_ms());
        assert_eq!(game(mine, 0.25, 0.0, 0.125, 1), -0.5, "the wheel's value, without the game's help");
        assert_eq!(game(mine, 0.25, 0.0, 0.125, 3), 0.375, "set by the game itself");
        assert_eq!(game(theirs, 0.25, 0.0, 0.125, 1), 0.375, "another car");
        set(1, theirs, 0.75, tick::now_ms());
        slides(PARTNER, true);
        assert_eq!(game(theirs, 0.25, 0.0, 0.125, 2), 0.75);
        slides(PARTNER, false);
        assert_eq!(game(theirs, 0.25, 0.0, 0.5, 2), 0.75);
        assert!(help_report().contains("0.125 on average, 0.125 at most; in your car: not seen"), "{}", help_report());
        assert_eq!(game(mine, 0.25, 0.0, 0.125, 2), -0.5);
        let_go(MINE);
        assert_eq!(game(mine, 0.25, 0.0, 0.125, 1), 0.375, "let go");
        let_go(1);
        let told = report(1.0).unwrap();
        assert!(told.contains("used 2 times"), "{told}");
    }
}
