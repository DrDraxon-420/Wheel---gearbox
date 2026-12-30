//! `wheel-gearbox.log` in the mod's own folder, new at every start; the ones before it are kept
//! as `wheel-gearbox-1.log` (the last) to `wheel-gearbox-5.log`. Lines are written as they come (a crash still
//! leaves what led to it); nothing in a hot path logs more than about once a second.

use std::io::Write;
use std::path::Path;
use std::sync::{Mutex, OnceLock};
use std::time::Instant;

static FILE: Mutex<Option<std::fs::File>> = Mutex::new(None);
static PATH: OnceLock<std::path::PathBuf> = OnceLock::new();
static START: OnceLock<Instant> = OnceLock::new();

/// How many logs of earlier starts are kept.
const KEPT: usize = 5;

/// Moves the last start's log out of the way before `open` begins a new one; the oldest goes. Says what did not work.
pub fn keep_last(path: &Path) -> Result<(), String> {
    if !std::fs::metadata(path).is_ok_and(|m| m.len() > 0) {
        return Ok(());
    }
    let stem = path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    let old = |n: usize| path.with_file_name(format!("{stem}-{n}.log"));
    for n in (1..KEPT).rev() {
        if old(n).is_file() {
            let _ = std::fs::rename(old(n), old(n + 1));
        }
    }
    // a program that has it open can keep it from being moved, not from being copied
    std::fs::rename(path, old(1)).or_else(|_| std::fs::copy(path, old(1)).map(|_| ())).map_err(|e| format!("log: the last start's log could not be kept: {e}"))
}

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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_new_start_does_not_lose_the_log_of_the_last_drive() {
        let dir = std::env::temp_dir().join(format!("wheel-gearbox-kept-logs-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let log = dir.join("wheel-gearbox.log");
        keep_last(&log).unwrap();
        for n in 1..=8 {
            keep_last(&log).unwrap();
            std::fs::write(&log, format!("start {n}")).unwrap();
        }
        let read = |n: usize| std::fs::read_to_string(dir.join(format!("wheel-gearbox-{n}.log"))).ok();
        assert_eq!((read(1).as_deref(), read(5).as_deref(), read(6)), (Some("start 7"), Some("start 3"), None));
        assert_eq!(std::fs::read_to_string(&log).unwrap(), "start 8");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
