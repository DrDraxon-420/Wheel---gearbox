//! `wheel-gearbox.log` in the mod's own folder, rewritten at every start. Lines are written as they come (a crash still
//! leaves what led to it); nothing in a hot path logs more than about once a second.

use std::io::Write;
use std::path::Path;
use std::sync::{Mutex, OnceLock};
use std::time::Instant;

static FILE: Mutex<Option<std::fs::File>> = Mutex::new(None);
static START: OnceLock<Instant> = OnceLock::new();

pub fn open(path: &Path) {
    START.get_or_init(Instant::now);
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
