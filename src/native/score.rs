//! The drift score of the car you drive, on the game's side: reads the car, keeps the score (`crate::score`) and shows it.
//! Only reads; nothing is written into the game.

use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::Mutex;

use super::{log, overlay, tick};
use crate::score::{self, Event, Keeper, Now, Why, MPH};

type Ent = [u64; 2];
const NONE: Ent = [0, 0];

#[cfg(not(test))]
use parts as sight;
#[cfg(test)]
use tests::your_car as sight;

/// From the device thread: the menu's switch.
pub static SCORE_ON: AtomicBool = AtomicBool::new(true);

/// How fast a rear tyre must slide sideways to count as sliding, m/s.
const SLIDES: f32 = 1.2;

/// Your own car's score.
struct Mine {
    car: Ent,
    name: String,
    /// The front drive share, once read; when it was last looked for, and how often.
    share: Option<f32>,
    asked: u64,
    asks: u32,
    keeper: Keeper,
}

static STATE: Mutex<(Mine, u64)> = Mutex::new((Mine { car: NONE, name: String::new(), share: None, asked: 0, asks: 0, keeper: Keeper::NEW }, 0));

/// Every tick; `car` is the vehicle the player drives, [0, 0] when none.
pub fn update(car: Ent, now: u64) {
    let Ok(mut st) = STATE.try_lock() else { return };
    let (m, last) = &mut *st;
    let real = now.saturating_sub(*last) as f32 / 1000.0;
    *last = now;
    mine(m, car, now, real * super::drift::time_scale());
}

/// What is read of your car. The tests put a car of their own in its place.
#[cfg_attr(test, allow(dead_code))]
mod parts {
    use super::super::{carmap, handling, tick};
    use super::SLIDES;

    /// Your car: its name, its wheels' front share and its handling's number.
    pub fn own_car() -> Option<(String, Option<f32>, Option<f32>)> {
        let ent = tick::vehicle_object() as usize;
        if ent == 0 || carmap::vehicle_kind() != 1 {
            return None;
        }
        let number = handling::drive_of(ent).ok().and_then(handling::read_drive).map(|d| d.front_bias);
        Some((crate::cars::label(carmap::current_model()), carmap::front_share(ent), number))
    }

    pub fn own_rear_slides() -> bool {
        carmap::smoke_tyres()[2..].iter().any(|t| t.on_ground && t.side.abs() >= SLIDES)
    }
}

fn mine(m: &mut Mine, car: Ent, now: u64, dt: f32) {
    if car != m.car {
        if let Some(e) = m.keeper.leave() {
            tell(e, &m.name, m.share.unwrap_or(0.0), &m.keeper, false);
        }
        (m.car, m.share, m.asked, m.asks) = (car, None, now, 0);
    }
    if car == NONE || !SCORE_ON.load(Relaxed) {
        m.keeper.leave();
        return;
    }
    if m.share.is_none() {
        // once a car: the wheels' shares move in rain and with the handbrake
        if now.saturating_sub(m.asked) < 500 {
            return;
        }
        m.asked = now;
        m.asks += 1;
        // The wheels' shares do not add up while the handbrake is on: five seconds for that, then without them.
        if let Some((name, wheels, number)) = sight::own_car().filter(|c| c.1.is_some() || m.asks >= 10) {
            m.share = Some(share_of(wheels, number));
            m.name = name;
        }
        return;
    }
    let share = m.share.unwrap_or(0.0);
    let telemetry = |i: usize| f32::from_bits(tick::TELEM[i].load(Relaxed));
    let rear_slides = telemetry(4) < 0.5 && sight::own_rear_slides();
    let (forward, side) = (telemetry(0), telemetry(1));
    if let Some(e) = m.keeper.step(Now { dt, forward, side, rear_slides }, share) {
        tell(e, &m.name, share, &m.keeper, true);
    } else if let Some(c) = m.keeper.live().filter(|c| c.seconds >= 0.4) {
        overlay::live(format!("drift {:.0}   {:.0} deg   {:.0} mph", c.points, score::slide_deg(forward, side).abs(), forward.hypot(side) * MPH), 0.6);
    }
}

/// The front drive share for the score, from what the wheels and the handling say.
fn share_of(wheels: Option<f32>, number: Option<f32>) -> f32 {
    let share = score::front_drive(wheels, number);
    log::line(format!(
        "drift score: front drive {:.0}% (its wheels say {}, its handling {}): full angle points at {:.0} deg",
        share * 100.0,
        wheels.map_or("nothing".into(), |w| format!("{:.0}%", w * 100.0)),
        number.map_or("nothing".into(), |n| format!("{n:.2}")),
        score::target_deg(share)
    ));
    share
}

/// A chain's end: on screen where it has a line, and in the log when it was more than a twitch.
fn tell(e: Event, car: &str, share: f32, k: &Keeper, screen: bool) {
    let (c, lost) = match e {
        Event::Banked(c) => (c, None),
        Event::Lost(c, why) => (c, Some(if why == Why::Spin { "spun" } else { "crashed" })),
    };
    if c.seconds < 0.8 {
        return;
    }
    if screen {
        overlay::live(
            match lost {
                Some(why) => format!("drift: {why}, {:.0} points lost", c.points),
                None if c.points >= k.best => format!("drift: {:.0} points, the best yet", c.points),
                None => format!("drift: {:.0} points (best {:.0})", c.points, k.best),
            },
            3.0,
        );
    }
    log::line(format!(
        "drift score: {car}, front drive {:.0}%: {:.0} points{} ({:.0} without the balance), {:.1} s at {:.0} deg (most {:.0}) and {:.0} mph",
        share * 100.0,
        c.points,
        lost.map_or(String::new(), |w| format!(" LOST, {w}")),
        c.plain,
        c.seconds,
        c.mean_deg(),
        c.best_deg,
        c.mean_mph()
    ));
}

#[cfg(test)]
mod tests {
    use super::*;

    pub mod your_car {
        use super::super::tick;
        use std::sync::atomic::Ordering::Relaxed;

        /// A Sultan in the rain: its wheels show less front drive than its handling.
        pub fn own_car() -> Option<(String, Option<f32>, Option<f32>)> {
            Some(("Karin Sultan".into(), Some(0.10), Some(0.48)))
        }
        pub fn own_rear_slides() -> bool {
            f32::from_bits(tick::TELEM[1].load(Relaxed)).abs() > 1.2
        }
    }

    #[test]
    fn your_drift_is_scored_against_your_cars_own_target_and_logged() {
        let path = std::env::temp_dir().join(format!("wheel-gearbox-score-test-{}.log", std::process::id()));
        log::open(&path);
        let mut now = 1_000;
        let mut drive = |forward: f32, side: f32, seconds: u64| {
            for (i, v) in [(0, forward), (1, side), (4, 0.0)] {
                tick::TELEM[i].store(v.to_bits(), Relaxed);
            }
            for _ in 0..seconds * 25 {
                now += 40;
                update([1, 100], now);
            }
        };
        drive(0.0, 0.0, 1);
        // 34 degrees at 40 mph: a Sultan's full rate
        let v = 40.0 / MPH;
        drive(v * 34f32.to_radians().cos(), v * 34f32.to_radians().sin(), 3);
        drive(v, 0.0, 2);
        let log = std::fs::read_to_string(&path).unwrap();
        let _ = std::fs::remove_file(&path);
        assert!(log.contains("front drive 24% (its wheels say 10%, its handling 0.48): full angle points at 34 deg"), "{log}");
        let line = log.lines().find(|l| l.contains("drift score: Karin Sultan")).unwrap_or_else(|| panic!("{log}"));
        assert!(line.contains(": 267 points (227 without the balance), 3.0 s at 34 deg (most 34) and 40 mph"), "{line}");
    }
}
