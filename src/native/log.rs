//! `wheel-gearbox.log` in the mod's own folder, rewritten at every start. Lines are written as they come (a crash still
//! leaves what led to it); nothing in a hot path logs more than about once a second.

use std::io::Write;
use std::path::Path;
use std::sync::{Mutex, OnceLock};
use std::time::Instant;

static FILE: Mutex<Option<std::fs::File>> = Mutex::new(None);
static PATH: OnceLock<std::path::PathBuf> = OnceLock::new();
static START: OnceLock<Instant> = OnceLock::new();

pub fn open(path: &Path) {
    START.get_or_init(Instant::now);
    let _ = PATH.set(path.to_path_buf());
    if let Ok(f) = std::fs::File::create(path) {
        if let Ok(mut g) = FILE.lock() {
            *g = Some(f);
        }
    }
}

pub fn line(msg: impl AsRef<str>) {
    let t = START.get_or_init(Instant::now).elapsed().as_secs_f64();
    if let Ok(mut g) = FILE.lock() {
        if let Some(f) = g.as_mut() {
            let _ = writeln!(f, "[{t:9.3}] {}", msg.as_ref());
        }
    }
}

/// A line that never waits for the log (the watchdog): if the log is busy for half a second, it goes to
/// `wheel-gearbox-watchdog.log` beside it instead.
pub fn line_now(msg: impl AsRef<str>) {
    let t = START.get_or_init(Instant::now).elapsed().as_secs_f64();
    for _ in 0..50 {
        if let Ok(mut g) = FILE.try_lock() {
            if let Some(f) = g.as_mut() {
                let _ = writeln!(f, "[{t:9.3}] {}", msg.as_ref());
            }
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    if let Some(p) = PATH.get() {
        if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(p.with_file_name("wheel-gearbox-watchdog.log")) {
            let _ = writeln!(f, "[{t:9.3}] (the log was busy) {}", msg.as_ref());
        }
    }
}
