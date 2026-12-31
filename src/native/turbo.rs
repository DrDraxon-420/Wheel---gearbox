//! The turbo in the game: reads the engine of the car you drive at every gearbox update, holds its pressure gauge for the
//! anti-lag, and works out the added boost for `tick::power`. The rules are `crate::turbo`.
//!
//! The engine sits inside the car's dynamics part ([`super::carmap::engine_of`], every link checked, four times a
//! second). In the update it is read and written plainly: the car is the one the game is working on right then.

use std::sync::atomic::{AtomicU32, AtomicU64, AtomicUsize, Ordering::Relaxed};
use std::sync::Mutex;

use super::{gearbox, log, tick};
use crate::turbo::{self, Look, Turbo, Want};

const THROTTLE: usize = 0x30;
const OMEGA: usize = 0x34;
const TORQUE: usize = 0x3C;
const GAUGE: usize = 0x44;
const RATED: usize = 0x78;
const PEAK: usize = 0x80;
const EXTRA: usize = 0xBC;

/// Anti-lag on, its bleed-off in seconds, the added boost in psi; and since when they stand, until that has been logged.
static SET: [AtomicU32; 3] = [AtomicU32::new(0), AtomicU32::new(6), AtomicU32::new(0)];
static SET_AT: AtomicU64 = AtomicU64::new(0);

/// The car's gearbox, its dynamics part and its engine as the car map last found them, and when (ms).
static CAR: [AtomicUsize; 4] = [const { AtomicUsize::new(0) }; 4];
static FOUND_AT: AtomicU64 = AtomicU64::new(0);
/// The gauge as last read or held (f32 bits), and when.
static SHOWN: AtomicU32 = AtomicU32::new(0);
static SHOWN_AT: AtomicU64 = AtomicU64::new(0);
/// The gas the engine really gets (its own throttle, f32 bits), and when it was read.
static ENGINE_GAS: AtomicU32 = AtomicU32::new(0);
static ENGINE_GAS_AT: AtomicU64 = AtomicU64::new(0);

/// The gas your car's engine has now, 0..1; `None` without a fresh reading.
pub fn engine_gas() -> Option<f32> {
    (tick::now_ms().saturating_sub(ENGINE_GAS_AT.load(Relaxed)) <= 50).then(|| f32::from_bits(ENGINE_GAS.load(Relaxed)).abs())
}

struct State {
    turbo: Turbo,
    engine: usize,
    lines: u32,
    /// Readings that made no sense.
    odd: u32,
}
static STATE: Mutex<Option<State>> = Mutex::new(None);
/// Only so many lines for each car.
const LINES: u32 = 60;

pub fn set(anti_lag: bool, bleed_secs: u32, psi: u32) {
    let new = [u32::from(anti_lag), bleed_secs.clamp(1, 30), psi.min(45)];
    let mut changed = false;
    for (c, v) in SET.iter().zip(new) {
        changed |= c.swap(v, Relaxed) != v;
    }
    if changed {
        SET_AT.store(tick::now_ms().max(1), Relaxed);
    }
}

/// The settings in the log once they have stood for a second: scrolling to 45 psi is not 45 lines.
fn say_settings(now: u64) {
    let at = SET_AT.load(Relaxed);
    if at == 0 || now.saturating_sub(at) < 1000 || SET_AT.compare_exchange(at, 0, Relaxed, Relaxed).is_err() {
        return;
    }
    let [anti_lag, bleed, psi] = [0, 1, 2].map(|i| SET[i].load(Relaxed));
    log::line(format!(
        "turbo: anti-lag {}, added boost {}",
        if anti_lag != 0 { format!("on, bleeds off in {bleed} s") } else { "off".into() },
        if psi > 0 { format!("{psi} psi (+{:.0}% engine power at full pressure)", turbo::added_power(psi, 1.0, 1.0) * 100.0) } else { "off".into() }
    ));
}

/// From the car map, four times a second: the car, its gearbox, dynamics part and engine; zeros when there is none.
pub fn found(ent: usize, gearbox: usize, dynamics: usize, engine: usize) {
    for (c, v) in CAR.iter().zip([ent, gearbox, dynamics, engine]) {
        c.store(v, Relaxed);
    }
    FOUND_AT.store(tick::now_ms(), Relaxed);
}

/// As the game begins updating the player's gearbox `gb`.
///
/// # Safety
/// Inside the game's update of the player's car.
pub unsafe fn in_update(gb: u64) {
    let now = tick::now_ms();
    say_settings(now);
    let [ent, ours, dynamics, engine] = [0, 1, 2, 3].map(|i| CAR[i].load(Relaxed));
    if engine == 0 || ours as u64 != gb || now.saturating_sub(FOUND_AT.load(Relaxed)) > 1000 {
        return;
    }
    // SAFETY: the parts of the car being updated, found through its registry within the last second, and still linked to it.
    let read = |at: usize| unsafe { ((engine + at) as *const f32).read_unaligned() };
    // SAFETY: as above.
    let linked = unsafe {
        (((dynamics + 8) as *const u64).read_unaligned() & !15) as usize == ent && ((dynamics + 0xF0) as *const u64).read_unaligned() as usize == engine
    };
    if !linked {
        return;
    }
    let Ok(mut state) = STATE.try_lock() else { return };
    if state.as_ref().is_none_or(|s| s.engine != engine) {
        log::line(format!(
            "turbo: reading this car's engine: {:.0} psi on the gauge, rated torque {:.0} Nm at {:.0} rpm, extra power {:.2}",
            read(GAUGE) * turbo::BAR_PSI,
            read(RATED),
            read(PEAK) * 9.549_297,
            read(EXTRA)
        ));
        *state = Some(State { turbo: Turbo::default(), engine, lines: 0, odd: 0 });
    }
    let Some(s) = state.as_mut() else { return };
    let (gauge, rated, peak, torque) = (read(GAUGE), read(RATED), read(PEAK), read(TORQUE));
    let (gas, _) = gearbox::pedals();
    let look = Look {
        gauge,
        throttle: read(THROTTLE),
        torque: torque / rated,
        extra: read(EXTRA),
        revs: read(OMEGA) / peak,
        gas,
        clutch: gearbox::reading().clutch,
    };
    if !sane(&look, rated, peak) {
        s.odd += 1;
        if s.odd == 1 {
            log::line(format!("turbo: the engine's values make no sense here ({look:?}, rated {rated:.1}, peak {peak:.1}); left alone while they do"));
        }
        return;
    }
    ENGINE_GAS.store(look.throttle.to_bits(), Relaxed);
    ENGINE_GAS_AT.store(now, Relaxed);
    let want = Want { anti_lag: SET[0].load(Relaxed) != 0, bleed: SET[1].load(Relaxed) as f32, added: SET[2].load(Relaxed) > 0 };
    let (write, said) = s.turbo.step(now, &look, want);
    if let Some(v) = write {
        // SAFETY: as for the reads; the game writes this value itself in this update.
        unsafe { ((engine + GAUGE) as *mut f32).write_unaligned(v) };
    }
    SHOWN.store(write.unwrap_or(gauge).to_bits(), Relaxed);
    SHOWN_AT.store(now, Relaxed);
    if let Some(line) = said {
        if s.lines < LINES {
            s.lines += 1;
            log::line(line);
        }
    }
}

fn sane(l: &Look, rated: f32, peak: f32) -> bool {
    [l.gauge, l.throttle, l.torque, l.extra, l.revs].iter().all(|v| v.is_finite())
        && (-1.01..=1.01).contains(&l.gauge)
        && (-1.01..=1.01).contains(&l.throttle)
        && (10.0..=10_000.0).contains(&rated)
        && (20.0..=5000.0).contains(&peak)
        && l.torque.abs() < 20.0
        && (-0.01..=10.0).contains(&l.extra)
}

/// The power the added boost gives now, 1.0 = +100%: none without a fresh look at the gauge.
pub fn added(now: u64) -> f32 {
    let psi = SET[2].load(Relaxed);
    if psi == 0 || now.saturating_sub(SHOWN_AT.load(Relaxed)) > 300 {
        return 0.0;
    }
    turbo::added_power(psi, f32::from_bits(SHOWN.load(Relaxed)), gearbox::pedals().0)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A car's dynamics part with its engine in it, as the game lays them out.
    #[test]
    fn the_gauge_is_only_written_on_the_car_it_was_read_from() {
        let mut part = vec![0u64; 0x218 / 8];
        let dynamics = part.as_mut_ptr() as usize;
        let engine = dynamics + 0xF8;
        let ent = 0x1234_5670usize;
        let put = |at: usize, v: f32| unsafe { ((engine + at) as *mut f32).write_unaligned(v) };
        let gauge = || unsafe { ((engine + GAUGE) as *const f32).read_unaligned() };
        unsafe {
            ((dynamics + 8) as *mut u64).write_unaligned(ent as u64 | 3);
            ((dynamics + 0xF0) as *mut u64).write_unaligned(engine as u64);
        }
        for (at, v) in [(THROTTLE, 0.0), (OMEGA, 500.0), (TORQUE, -40.0), (GAUGE, 0.8), (RATED, 400.0), (PEAK, 500.0), (EXTRA, 0.0)] {
            put(at, v);
        }
        SET[0].store(1, Relaxed);
        found(ent, 0x5000, dynamics, engine);
        // the first look remembers the pressure, off the gas it is held
        unsafe { in_update(0x5000) };
        put(GAUGE, 0.7);
        unsafe { in_update(0x6000) };
        assert_eq!(gauge(), 0.7, "another car's gearbox");
        unsafe { in_update(0x5000) };
        assert!(gauge() > 0.79, "held, less what has bled off in the moment since: {}", gauge());
        SET[2].store(30, Relaxed);
        assert_eq!(added(tick::now_ms()), 0.0, "off the gas");
        SET[2].store(0, Relaxed);
        put(GAUGE, 0.7);
        put(RATED, f32::NAN);
        unsafe { in_update(0x5000) };
        assert_eq!(gauge(), 0.7, "nonsense is left alone");
        put(RATED, 400.0);
        unsafe { ((dynamics + 8) as *mut u64).write_unaligned(0x9999_0000) };
        unsafe { in_update(0x5000) };
        assert_eq!(gauge(), 0.7, "the part is another car's now");
        found(0, 0, 0, 0);
        SET[0].store(0, Relaxed);
    }
}
