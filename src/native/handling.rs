//! The car's handling modules, the way the Nova GTA VI menu reaches them (read from its binary: facts, no
//! code): registry slot 23 holds each car's module set, a small hash table from a module's key to the module. The
//! drive handling (key 0xEDF48412, `_0xEDF48412` in the 1.0.2.1 SDK dump) holds the steering lock (+0x08, radians),
//! the front drive bias (+0x64), brake force (+0xB4), handbrake force (+0xCC) and low-speed traction loss (+0x108);
//! the body (key 0xB4E0F8B0) the mass (+0x08, kg). Replaces the search of 0.6 to 0.17, which looked for the drive
//! handling near the transmission and missed it on some cars (the Coquette).
//!
//! The steering lock per car follows Nova's rules: the stock value is read and kept first, a stock value outside
//! 0.10..1.5 rad is left alone, the new one is the stock times the share asked for, held to 0.15..1.35 rad (9 to 77
//! degrees), a module other cars share is left alone, the module is found afresh before every write, a value the game
//! changed meanwhile (it rebuilt the handling) stops the change, and the stock value goes back when you leave the car
//! or set it back. The lock measured on the front wheels then shows whether it took.

use std::time::{Duration, Instant};

use super::{carmap, image, log};

pub const SLOT_MODULES: usize = 23;
pub const KEY_DRIVE: u32 = 0xEDF4_8412;
pub const KEY_BODY: u32 = 0xB4E0_F8B0;
const LOCK: usize = 0x08;
/// Nova's limits: the stock lock it trusts, and the lock it writes (radians).
const STOCK_OK: (f32, f32) = (0.10, 1.5);
const WRITE_LIMITS: (f32, f32) = (0.15, 1.35);

fn u32_in(b: &[u8], at: usize) -> u32 {
    b.get(at..at + 4).map_or(0, |x| u32::from_le_bytes([x[0], x[1], x[2], x[3]]))
}
fn u64_in(b: &[u8], at: usize) -> u64 {
    b.get(at..at + 8).map_or(0, |x| u64::from_le_bytes(x.try_into().unwrap_or([0; 8])))
}
fn f32_at(a: usize) -> Option<f32> {
    image::read(a, 4).map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]])).filter(|x| x.is_finite())
}
fn pointer_ok(p: usize) -> bool {
    (0x1_0000..0x7FFF_FFFE_FFFF).contains(&p) && p & 3 == 0
}

/// In a module set (a slot-23 part), the module filed under `key`: +0x20 module count, +0x28 the modules, +0x30 group
/// count, +0x38 the groups (0x90 bytes each: 16 control bytes, then 16 entries of key and module index; a control
/// byte below zero is an empty entry).
pub fn module_in(set: usize, key: u32) -> Result<usize, String> {
    let h = image::read(set + 0x20, 0x20).ok_or("module set unreadable")?;
    let (count, mods, groups_n, groups) = (u32_in(&h, 0) as usize, u64_in(&h, 8) as usize, u32_in(&h, 0x10) as usize, u64_in(&h, 0x18) as usize);
    if !(1..=256).contains(&count) || !(1..=64).contains(&groups_n) || !pointer_ok(mods) || !pointer_ok(groups) {
        return Err(format!("module set looks wrong: {count} modules, {groups_n} groups"));
    }
    for g in 0..groups_n {
        let b = image::read(groups + g * 0x90, 0x90).ok_or("module table unreadable")?;
        for i in 0..16 {
            if (b[i] as i8) < 0 || u32_in(&b, 0x10 + i * 8) != key {
                continue;
            }
            let idx = u32_in(&b, 0x14 + i * 8) as usize;
            if idx >= count {
                return Err(format!("module index {idx} of {count}"));
            }
            let m = image::read(mods + idx * 8, 8).map_or(0, |b| u64_in(&b, 0) as usize);
            return if pointer_ok(m) { Ok(m) } else { Err(format!("module pointer {m:#x}")) };
        }
    }
    Err(format!("no module {key:#010x} in this car"))
}

/// The car's module set, its owner checked.
fn set_of(ent: usize) -> Result<usize, String> {
    let handle = image::read(ent + 0x9c, 4).map(|b| u32_in(&b, 0)).ok_or("handle unreadable")?;
    let (set, _) = carmap::component(handle, SLOT_MODULES)?;
    let owner = image::read(set + 8, 8).map_or(0, |b| u64_in(&b, 0) as usize) & !15;
    if owner != ent {
        return Err("the module set belongs to another object".into());
    }
    Ok(set)
}

/// The car's module set (its slot-23 part), owner checked.
pub fn set_of_pub(ent: usize) -> Option<usize> {
    set_of(ent).ok()
}

pub fn drive_of(ent: usize) -> Result<usize, String> {
    module_in(set_of(ent)?, KEY_DRIVE)
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Drive {
    /// Radians.
    pub lock: f32,
    pub front_bias: f32,
    pub brake: f32,
    pub handbrake: f32,
    pub traction_loss: f32,
}

pub fn read_drive(module: usize) -> Option<Drive> {
    let b = image::read(module, 0x10c)?;
    let f = |at: usize| f32::from_le_bytes([b[at], b[at + 1], b[at + 2], b[at + 3]]);
    let d = Drive { lock: f(LOCK), front_bias: f(0x64), brake: f(0xb4), handbrake: f(0xcc), traction_loss: f(0x108) };
    [d.lock, d.front_bias, d.brake, d.handbrake, d.traction_loss].iter().all(|x| x.is_finite()).then_some(d)
}

/// The car's mass, kg.
pub fn mass_of(ent: usize) -> Option<f32> {
    let body = module_in(set_of(ent).ok()?, KEY_BODY).ok()?;
    f32_at(body + 8).filter(|m| (10.0..=200_000.0).contains(m))
}

/// The car's stock steering lock from its drive handling, radians (for 1:1 steering before the wheels measure it).
pub fn lock_of(ent: usize) -> Option<f32> {
    let d = read_drive(drive_of(ent).ok()?)?;
    (STOCK_OK.0..=STOCK_OK.1).contains(&d.lock).then_some(d.lock)
}

/// How many other cars' module sets hold this drive handling (Nova leaves a shared one alone).
fn sharers(ent: usize, module: usize) -> Result<usize, String> {
    let own = set_of(ent)?;
    let parts = carmap::slot_parts(SLOT_MODULES)?;
    Ok(parts.into_iter().filter(|&p| p != own && module_in(p, KEY_DRIVE).is_ok_and(|m| m == module)).count())
}

/// The new lock for a share of the stock one (Nova's rule), radians; None when the stock value is not trusted.
pub fn tuned_lock(stock: f32, percent: u32) -> Option<f32> {
    (STOCK_OK.0..=STOCK_OK.1).contains(&stock).then(|| (stock * percent as f32 / 100.0).clamp(WRITE_LIMITS.0, WRITE_LIMITS.1))
}

#[derive(Clone, Copy, Debug)]
struct Applied {
    ent: usize,
    module: usize,
    stock: f32,
    written: f32,
    percent: u32,
}

/// The steering lock per car, run from the device thread.
#[derive(Debug, Default)]
pub struct LockTuner {
    applied: Option<Applied>,
    /// Left alone for this car at this setting (shared, untrusted stock, rebuilt): not tried again until either
    /// changes.
    refused: Option<(usize, u32)>,
    last: Option<Instant>,
    /// The setting asked for and since when: written once it has held still (scrolling through the menu
    /// wrote every step).
    asked: Option<(usize, u32, Instant)>,
    /// Times the game rebuilt this car's handling and the lock was written again, and since when it counts.
    rebuilds: (usize, u32, Option<Instant>),
}

/// The setting must hold this long before it is written.
const SETTLE: Duration = Duration::from_millis(600);
/// Written again after the game rebuilds the handling at most this often in a minute (then left to the game).
const REBUILDS_PER_MINUTE: u32 = 3;

/// What a tick did, for the wheels to measure the lock again.
#[derive(Debug, PartialEq)]
pub enum Change {
    None,
    Written,
}

impl LockTuner {
    /// `ent` the car you are in (0 none), `percent` its lock setting (0 or 100 = stock). Twice a second.
    pub fn tick(&mut self, ent: usize, percent: u32) -> Change {
        if self.last.is_some_and(|t| t.elapsed() < Duration::from_millis(500)) {
            return Change::None;
        }
        self.last = Some(Instant::now());
        let percent = if percent == 100 { 0 } else { percent };
        // the setting must hold still before anything is written (getting in or out acts at once)
        let settled = match self.asked {
            Some((e, p, since)) if e == ent && p == percent => since.elapsed() >= SETTLE,
            Some((e, _, _)) if e == ent => {
                self.asked = Some((ent, percent, Instant::now()));
                false
            }
            _ => {
                self.asked = Some((ent, percent, Instant::now()));
                true
            }
        };
        if !settled {
            return Change::None;
        }
        if let Some(a) = self.applied {
            if a.ent != ent || percent == 0 {
                self.restore(if a.ent != ent { "you left the car" } else { "set back to stock" });
                return Change::Written;
            }
        }
        if ent == 0 || percent == 0 || self.refused == Some((ent, percent)) {
            return Change::None;
        }
        let module = match drive_of(ent) {
            Ok(m) => m,
            Err(e) => return self.refuse(ent, percent, &format!("its drive handling was not found ({e})")),
        };
        let Some(now) = f32_at(module + LOCK) else { return self.refuse(ent, percent, "its steering lock could not be read") };
        if let Some(a) = self.applied {
            if a.module != module || (now - a.written).abs() > 1e-4 {
                // The game rebuilt the handling: what is there now is its own value, the stock one again. Written again
                // from it, a few times a minute at most (something else writing the lock is left alone).
                self.applied = None;
                if self.rebuilds.0 != ent || self.rebuilds.2.map_or(true, |t| t.elapsed() > Duration::from_secs(60)) {
                    self.rebuilds = (ent, 0, Some(Instant::now()));
                }
                self.rebuilds.1 += 1;
                if self.rebuilds.1 > REBUILDS_PER_MINUTE {
                    return self.refuse(ent, percent, "the game keeps rebuilding the car's handling (or something else writes the lock); left to it (get out and back in to try again)");
                }
                log::line(format!("steering lock: the game rebuilt the car's handling (stock {:.1} deg there now); writing it again", now.to_degrees()));
            }
            if a.percent == percent {
                return Change::None;
            }
        }
        let stock = self.applied.map_or(now, |a| a.stock);
        let Some(target) = tuned_lock(stock, percent) else {
            return self.refuse(ent, percent, &format!("its stock lock {:.1} deg is outside what is trusted", stock.to_degrees()));
        };
        if self.applied.is_none() {
            match sharers(ent, module) {
                Ok(0) => {}
                Ok(n) => return self.refuse(ent, percent, &format!("its handling is shared with {n} other car(s), so it is left alone")),
                Err(e) => return self.refuse(ent, percent, &format!("could not check whether its handling is shared ({e})")),
            }
        }
        if !image::safe_write(module + LOCK, &target.to_le_bytes()) {
            return self.refuse(ent, percent, "the write was refused");
        }
        log::line(format!(
            "steering lock: {:.1} deg in the handling (stock {:.1} x {percent}%{}); the front wheels will measure it again",
            target.to_degrees(),
            stock.to_degrees(),
            if (stock * percent as f32 / 100.0 - target).abs() > 1e-4 { ", held to 9..77 deg" } else { "" }
        ));
        self.applied = Some(Applied { ent, module, stock, written: target, percent });
        self.refused = None;
        Change::Written
    }

    fn refuse(&mut self, ent: usize, percent: u32, why: &str) -> Change {
        log::line(format!("steering lock: not changed: {why}"));
        self.refused = Some((ent, percent));
        Change::None
    }

    /// The stock value back, if what is there is still ours (else the game has replaced it with its own already).
    pub fn restore(&mut self, why: &str) {
        let Some(a) = self.applied.take() else { return };
        self.refused = None;
        match f32_at(a.module + LOCK) {
            Some(v) if (v - a.written).abs() <= 1e-4 => {
                let ok = image::safe_write(a.module + LOCK, &a.stock.to_le_bytes());
                log::line(format!("steering lock: back to stock {:.1} deg ({why}){}", a.stock.to_degrees(), if ok { "" } else { "; the write was refused" }));
            }
            _ => log::line(format!("steering lock: not restored ({why}): the game had already replaced it")),
        }
    }
}

const TRACTION: usize = 0x108;

/// Low-speed traction loss per car: written as a value into the drive handling (+0x108). Nova's slider is a
/// multiplier of the stock value with its limits (a stock value 0.01..20 trusted, 0..12 written); the Sultan's stock
/// is 0, so a multiplier cannot move it and this writes the value itself, held to 0..12. Same rules as the lock:
/// shared handling left alone, the stock value back when you leave or set it back, written again a few times a
/// minute at most if the game rebuilds the handling.
#[derive(Debug, Default)]
pub struct TractionTuner {
    /// car, module, stock, written, tenths asked
    applied: Option<(usize, usize, f32, f32, u32)>,
    refused: Option<(usize, u32)>,
    last: Option<Instant>,
    asked: Option<(usize, Option<u32>, Instant)>,
    rebuilds: (usize, u32, Option<Instant>),
}

impl TractionTuner {
    /// `ent` the car you are in (0 none), `tenths` its setting (None = stock). Twice a second.
    pub fn tick(&mut self, ent: usize, tenths: Option<u32>) {
        if self.last.is_some_and(|t| t.elapsed() < Duration::from_millis(500)) {
            return;
        }
        self.last = Some(Instant::now());
        let settled = match self.asked {
            Some((e, t, since)) if e == ent && t == tenths => since.elapsed() >= SETTLE,
            Some((e, _, _)) if e == ent => {
                self.asked = Some((ent, tenths, Instant::now()));
                false
            }
            _ => {
                self.asked = Some((ent, tenths, Instant::now()));
                true
            }
        };
        if !settled {
            return;
        }
        if let Some(a) = self.applied {
            if a.0 != ent || tenths.is_none() {
                self.restore(if a.0 != ent { "you left the car" } else { "set back to stock" });
            }
        }
        let Some(t) = tenths else { return };
        if ent == 0 || self.refused == Some((ent, t)) {
            return;
        }
        let module = match drive_of(ent) {
            Ok(m) => m,
            Err(e) => return self.refuse(ent, t, &format!("its drive handling was not found ({e})")),
        };
        let Some(now) = f32_at(module + TRACTION) else { return self.refuse(ent, t, "its traction loss could not be read") };
        if let Some(a) = self.applied {
            if a.1 == module && (now - a.3).abs() > 1e-4 {
                // the same handling, another value: something else writes this field (a trainer's handling
                // menu: Nova's traction slider turned this mod's 3.0 into 3.45, x1.15, and the mod then took 3.45 for
                // the stock and put it back on reset). It is left to that writer: not written again, not restored.
                self.applied = None;
                return self.refuse(
                    ent,
                    t,
                    &format!("something else changed it ({:.2} -> {now:.2}: another mod's handling menu?); left to it, and the stock {:.2} is not put back", a.3, a.2),
                );
            }
            if a.1 != module {
                self.applied = None;
                if self.rebuilds.0 != ent || self.rebuilds.2.map_or(true, |t| t.elapsed() > Duration::from_secs(60)) {
                    self.rebuilds = (ent, 0, Some(Instant::now()));
                }
                self.rebuilds.1 += 1;
                if self.rebuilds.1 > REBUILDS_PER_MINUTE {
                    return self.refuse(ent, t, "the game keeps rebuilding the car's handling (or something else writes it); left to it (get out and back in to try again)");
                }
                log::line(format!("traction loss: the game rebuilt the car's handling (stock {now:.2} there now); writing it again"));
            } else if a.4 == t {
                return;
            }
        }
        let stock = self.applied.map_or(now, |a| a.2);
        if !(0.0..=20.0).contains(&stock) {
            return self.refuse(ent, t, &format!("its stock value {stock:.2} is outside what is trusted"));
        }
        let target = (t as f32 / 10.0).clamp(0.0, 12.0);
        if self.applied.is_none() {
            match sharers(ent, module) {
                Ok(0) => {}
                Ok(n) => return self.refuse(ent, t, &format!("its handling is shared with {n} other car(s), so it is left alone")),
                Err(e) => return self.refuse(ent, t, &format!("could not check whether its handling is shared ({e})")),
            }
        }
        if !image::safe_write(module + TRACTION, &target.to_le_bytes()) {
            return self.refuse(ent, t, "the write was refused");
        }
        log::line(format!("traction loss: {target:.1} in the handling (stock {stock:.2})"));
        self.applied = Some((ent, module, stock, target, t));
        self.refused = None;
    }

    fn refuse(&mut self, ent: usize, t: u32, why: &str) {
        log::line(format!("traction loss: not changed: {why}"));
        self.refused = Some((ent, t));
    }

    pub fn restore(&mut self, why: &str) {
        let Some((_, module, stock, written, _)) = self.applied.take() else { return };
        self.refused = None;
        match f32_at(module + TRACTION) {
            Some(v) if (v - written).abs() <= 1e-4 => {
                let ok = image::safe_write(module + TRACTION, &stock.to_le_bytes());
                log::line(format!("traction loss: back to stock {stock:.2} ({why}){}", if ok { "" } else { "; the write was refused" }));
            }
            _ => log::line(format!("traction loss: not restored ({why}): the game had already replaced it")),
        }
    }
}

const HANDBRAKE: usize = 0xCC;
/// The force stays low this long after the lever is let go, so the game sees it released before the full force is back.
const LET_GO: Duration = Duration::from_millis(250);

/// The handbrake by how far it is pulled. Whether the game brakes by a part-pulled handbrake is not known, so the game is
/// told it is on and the handling's own handbrake force follows the lever. Stock again after every pull.
#[derive(Debug, Default)]
pub struct HandbrakeTuner {
    /// car, module, stock, written
    applied: Option<(usize, usize, f32, f32)>,
    refused: usize,
    checked: usize,
    pulled: Option<Instant>,
    told: bool,
}

impl HandbrakeTuner {
    /// `ent` the car you are in (0 none), `strength` percent of the car's own force at a full pull (0 off), `pull` 0..1.
    /// Each device step, before the pull reaches the game. What to tell the game the handbrake is at.
    pub fn tick(&mut self, ent: usize, strength: u32, pull: f32) -> f32 {
        if ent != self.refused {
            self.refused = 0;
        }
        if self.applied.is_some_and(|a| a.0 != ent) || strength == 0 {
            self.restore();
        }
        if ent == 0 || strength == 0 || self.refused == ent {
            return pull;
        }
        if pull <= 0.02 {
            if self.pulled.is_some_and(|t| t.elapsed() >= LET_GO) {
                self.restore();
                self.pulled = None;
            }
            return 0.0;
        }
        self.pulled = Some(Instant::now());
        if self.applied.is_none() {
            match self.take(ent) {
                Ok(a) => self.applied = Some(a),
                Err(why) => {
                    log::line(format!("handbrake: left as the game has it: {why}"));
                    self.refused = ent;
                    return pull;
                }
            }
        }
        let Some((_, module, stock, written)) = self.applied else { return pull };
        let want = crate::drift::handbrake_force(stock, strength, pull);
        // steps of 3% of the full force, and the very top: no write for a lever held still
        let step = 0.03 * stock * strength as f32 / 100.0;
        if (want - written).abs() < step && !(pull >= 0.99 && want != written) {
            return 1.0;
        }
        if f32_at(module + HANDBRAKE).is_none_or(|v| (v - written).abs() > 1e-4) {
            log::line("handbrake: something else changed the handbrake force (the game or another mod); left to it");
            (self.applied, self.refused) = (None, ent);
            return pull;
        }
        if !image::safe_write(module + HANDBRAKE, &want.to_le_bytes()) {
            self.refused = ent;
            self.restore();
            log::line("handbrake: the write was refused; left as the game has it");
            return pull;
        }
        self.applied = Some((ent, module, stock, want));
        if !self.told {
            self.told = true;
            log::line(format!("handbrake: follows the lever: {want:.2} at {:.0}% pulled (the car's own {stock:.2})", pull * 100.0));
        }
        1.0
    }

    fn take(&mut self, ent: usize) -> Result<(usize, usize, f32, f32), String> {
        let module = drive_of(ent)?;
        let stock = f32_at(module + HANDBRAKE).filter(|v| (0.01..=20.0).contains(v)).ok_or("its handbrake force is not one to trust")?;
        if self.checked != ent {
            match sharers(ent, module)? {
                0 => self.checked = ent,
                n => return Err(format!("its handling is shared with {n} other car(s)")),
            }
            self.told = false;
        }
        Ok((ent, module, stock, stock))
    }

    pub fn restore(&mut self) {
        let Some((_, module, stock, written)) = self.applied.take() else { return };
        if f32_at(module + HANDBRAKE).is_some_and(|v| (v - written).abs() <= 1e-4) && !image::safe_write(module + HANDBRAKE, &stock.to_le_bytes()) {
            log::line("handbrake: the car's own force could not be put back");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_lock_follows_novas_rule() {
        let stock = 40f32.to_radians();
        assert!((tuned_lock(stock, 150).unwrap() - 60f32.to_radians()).abs() < 1e-5);
        assert!((tuned_lock(stock, 250).unwrap() - 1.35).abs() < 1e-6, "held to 77 degrees");
        assert!((tuned_lock(stock, 10).unwrap() - 0.15).abs() < 1e-6, "and to 9 at least");
        assert_eq!(tuned_lock(0.05, 150), None, "a stock value out of range is not trusted");
        assert_eq!(tuned_lock(2.0, 150), None);
    }
}
