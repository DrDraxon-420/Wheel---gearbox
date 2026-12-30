//! The watchdog: if the game freezes, says whether it was inside one of the mod's hooks at the time, and
//! whether the mod's own device thread was still running. Reads atomics only, never the game, and writes to the log
//! without waiting on it (a side file if the log is busy).

use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering::Relaxed};
use std::time::Duration;

use super::{carmap, log, steer, tick};

/// The device thread's last loop (ms) and where in its loop it is.
pub static DEVICE_BEAT: AtomicU64 = AtomicU64::new(0);
pub static DEVICE_STAGE: AtomicU32 = AtomicU32::new(0);

/// In a car (the device thread's view): the game's frames are timed by its steering writes, which only come then.
pub static DRIVING: AtomicBool = AtomicBool::new(false);

/// Which of the mod's hooks a game thread is inside right now (one bit each).
static INSIDE: AtomicU32 = AtomicU32::new(0);
pub const IN_TICK: u32 = 1;
pub const IN_GEARBOX: u32 = 2;
pub const IN_STEER: u32 = 4;
pub const IN_XINPUT: u32 = 8;
pub const IN_SMOKE: u32 = 16;
pub const IN_LAST_STEP: u32 = 32;
pub const IN_HANDS: u32 = 64;
pub const IN_CAMERA: u32 = 128;
pub const IN_TYRES: u32 = 256;

/// Marks a hook as entered until dropped.
pub struct Inside(u32);

impl Inside {
    pub fn new(bit: u32) -> Inside {
        INSIDE.fetch_or(bit, Relaxed);
        Inside(bit)
    }
}

impl Drop for Inside {
    fn drop(&mut self) {
        INSIDE.fetch_and(!self.0, Relaxed);
    }
}

pub const STAGES: [&str; 7] = ["starting", "reading devices", "the car map", "force feedback", "the wheel's driver", "saving the profile", "waiting"];

/// The device thread is at this point of its loop.
pub fn stage(s: u32) {
    DEVICE_STAGE.store(s, Relaxed);
    DEVICE_BEAT.store(tick::now_ms(), Relaxed);
}

fn hooks(bits: u32) -> String {
    let names: Vec<&str> =
        [(IN_TICK, "the frame tick"), (IN_GEARBOX, "the gearbox"), (IN_STEER, "raw steering"), (IN_XINPUT, "the pad (XInput)"), (IN_SMOKE, "the tyre smoke"), (IN_LAST_STEP, "the last steering step"), (IN_HANDS, "the hands on the wheel"), (IN_CAMERA, "the camera"), (IN_TYRES, "the tyre heat")].iter().filter(|(b, _)| bits & b != 0).map(|(_, n)| *n).collect();
    if names.is_empty() {
        "none of the mod's hooks (the freeze is in the game's own code)".to_string()
    } else {
        format!("the mod's {} hook", names.join(" and "))
    }
}

pub fn run() {
    let mut frozen_since: Option<u64> = None;
    let mut last_report = 0u64;
    let mut device_reported = false;
    loop {
        std::thread::sleep(Duration::from_millis(500));
        let now = tick::now_ms();
        let frame_at = steer::FRAME_AT_MS.load(Relaxed);
        let device = now.saturating_sub(DEVICE_BEAT.load(Relaxed));
        let stage = STAGES.get(DEVICE_STAGE.load(Relaxed) as usize).copied().unwrap_or("?");
        let frames_age = if frame_at == 0 { 0 } else { now.saturating_sub(frame_at) };
        if frames_age > 2000 && DRIVING.load(Relaxed) && !carmap::paused() {
            if frozen_since.is_none() || now.saturating_sub(last_report) >= 5000 {
                frozen_since.get_or_insert(frame_at);
                last_report = now;
                log::line_now(format!(
                    "watchdog: the game's frames stopped {:.1} s ago; the game is inside {}; the mod's device thread last ran {device} ms ago ({stage})",
                    frames_age as f64 / 1000.0,
                    hooks(INSIDE.load(Relaxed))
                ));
            }
        } else if let Some(since) = frozen_since.take() {
            log::line_now(format!("watchdog: the game's frames came back after {:.1} s", now.saturating_sub(since) as f64 / 1000.0));
        }
        if device > 3000 && DEVICE_BEAT.load(Relaxed) != 0 {
            if !device_reported {
                device_reported = true;
                log::line_now(format!("watchdog: the mod's device thread has not run for {:.1} s (stuck at: {stage}{})", device as f64 / 1000.0, crate::haptic::asked_now()));
            }
        } else if device_reported {
            device_reported = false;
            log::line_now("watchdog: the mod's device thread runs again");
        }
    }
}
