//! The player's car's steering lock, from the game's handling data, for 1:1 steering.
//!
//! GTA VI splits a car's handling into components (the SDK dump of 1.0.2.1: a handling item `_0x90779A14` holds up to
//! seven component pointers at +0x10; the steering-and-brakes component `_0xEDF48412` has `fSteeringLock` at +0x08,
//! `fDriveBiasFront` at +0x64, `fBrakeForce` at +0xB4 and `fHandBrakeForce` at +0xCC). The gearbox of the player's
//! car points at its handling (+0x08, from Manual 6's notes). Which of those the pointer is has not been seen in a
//! run yet, so this looks at the pointer itself, the pointers it holds, and accepts a component only when all four
//! fields are plausible at once. What it found, or the raw words when nothing fits, goes to the log.
//!
//! Seen in 0.6.0's first run: the gearbox's pointer is the transmission component (a vtable in the game's image,
//! then 1, 0.9, a final-drive-like 3.85 ...), which holds no pointers to the others. The components of one car are
//! read by the same parser pass, so they sit near each other: [`probe`] then searches 64 KB around the transmission
//! for a block that starts with a vtable and has the steering component's shape, and for the handling item that
//! points at the transmission (its component array holds the steering component too).

use super::lease::Lease;
use super::image::{in_game, read};

fn f32_at(b: &[u8], off: usize) -> Option<f32> {
    Some(f32::from_le_bytes(b.get(off..off + 4)?.try_into().ok()?))
}

fn u64_at(b: &[u8], off: usize) -> Option<u64> {
    Some(u64::from_le_bytes(b.get(off..off + 8)?.try_into().ok()?))
}

/// A steering lock in radians when `bytes` (from a component's start) look like the steering-and-brakes component.
pub fn steering_lock(bytes: &[u8]) -> Option<f32> {
    let lock = f32_at(bytes, 0x08)?;
    let bias = f32_at(bytes, 0x64)?;
    let brake = f32_at(bytes, 0xB4)?;
    let handbrake = f32_at(bytes, 0xCC)?;
    let fine = |v: f32, lo: f32, hi: f32| v.is_finite() && v >= lo && v <= hi;
    if !(fine(bias, 0.0, 1.0) && fine(brake, 0.01, 10.0) && fine(handbrake, 0.01, 10.0)) {
        return None;
    }
    if fine(lock, 0.2, 1.58) {
        Some(lock)
    } else if fine(lock, 12.0, 90.0) {
        Some(lock.to_radians())
    } else {
        None
    }
}

fn plausible_pointer(p: u64) -> bool {
    p > 0x1_0000 && p < 0x7FFF_FFFF_0000 && p % 8 == 0
}

/// Where a car's steering lock is stored: the address, whether the game keeps it in radians (else degrees), and the
/// route that led here (see [`super::lease`]).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LockAt {
    pub addr: usize,
    pub radians: bool,
    pub lease: Lease,
}

/// The lock in the component at `base` (whose first bytes are `bytes`), leased by `route` plus the component's own
/// first word (its type: a different object moved in there would have another).
fn lock_at(base: usize, bytes: &[u8], route: Lease) -> LockAt {
    let v = f32_at(bytes, 0x08).unwrap_or(0.0);
    let first = u64_at(bytes, 0).unwrap_or(0);
    LockAt { addr: base + 0x08, radians: v < 2.0, lease: route.with(base, first) }
}

/// Looks for the steering lock from the gearbox's handling pointer. Returns it (radians), a line for the log, and
/// where it is stored.
/// `gearbox` is the player's gearbox, whose handling pointer (at +8) is `handling`: the lease's owner and first link.
/// `vehicle` is the player's vehicle object (0 if not known yet), for the route from the car itself.
pub fn probe(gearbox: u64, handling: u64, vehicle: u64) -> (Option<f32>, String, Option<LockAt>) {
    let route = Lease::new(gearbox).with(gearbox as usize + 8, handling);
    let first = probe_inner(route, handling);
    if first.0.is_some() {
        return first;
    }
    // 0.13.1: two more routes, both tied to this car (never "the nearest block shaped like a steering component",
    // which further out could be another car's): the component list that points back at this transmission, looked for
    // much further away; and the car object's own pointers, two steps deep.
    if let Some(found) = far_list(route, handling) {
        return found;
    }
    if vehicle != 0 {
        if let Some(found) = from_vehicle(Lease::new(gearbox), vehicle) {
            return found;
        }
    }
    (None, format!("{}; {}", first.1, near_miss(handling)), None)
}

/// The steering component in a component list that also lists this transmission (`handling`), up to 256 KB away.
fn far_list(route: Lease, handling: u64) -> Option<(Option<f32>, String, Option<LockAt>)> {
    const FAR: u64 = 0x40000;
    let from = handling.saturating_sub(FAR) & !0xFFF;
    for page in 0..(2 * FAR / 0x1000) {
        let base = from + page * 0x1000;
        let Some(bytes) = read(base as usize, 0x1000) else { continue };
        for o in (0..0x1000).step_by(8) {
            if u64_at(&bytes, o) != Some(handling) {
                continue;
            }
            let slot_at = base as usize + o;
            for k in -7i64..=7 {
                let at = (slot_at as i64 + k * 8) as usize;
                let Some(p) = read(at, 8).and_then(|b| u64_at(&b, 0)) else { continue };
                if p == handling || !plausible_pointer(p) {
                    continue;
                }
                if let Some(c) = read(p as usize, 0xD0) {
                    if u64_at(&c, 0).is_some_and(in_game) {
                        if let Some(lock) = steering_lock(&c) {
                            return Some((
                                Some(lock),
                                format!("steering lock {:.1} deg (component listed with the transmission, {:+#x} away, at {p:#x})", lock.to_degrees(), slot_at as i64 - handling as i64),
                                Some(lock_at(p as usize, &c, route.with(slot_at, handling).with(at, p))),
                            ));
                        }
                    }
                }
            }
        }
    }
    None
}

/// The steering component behind the vehicle object's pointers, one or two steps away.
fn from_vehicle(owner: Lease, vehicle: u64) -> Option<(Option<f32>, String, Option<LockAt>)> {
    let ent = read(vehicle as usize, 0x200)?;
    let ptrs = |bytes: &[u8], max: usize| -> Vec<(usize, u64)> {
        (0..bytes.len() / 8)
            .filter_map(|i| u64_at(bytes, i * 8).filter(|p| plausible_pointer(*p) && !in_game(*p)).map(|p| (i * 8, p)))
            .take(max)
            .collect()
    };
    let check = |p: u64| -> Option<(f32, Vec<u8>)> {
        let c = read(p as usize, 0xD0)?;
        if !u64_at(&c, 0).is_some_and(in_game) {
            return None;
        }
        steering_lock(&c).map(|l| (l, c))
    };
    for (o1, p1) in ptrs(&ent, 64) {
        let link1 = (vehicle as usize + o1, p1);
        if let Some((lock, c)) = check(p1) {
            return Some((
                Some(lock),
                format!("steering lock {:.1} deg (the car's own pointer at +{o1:#x})", lock.to_degrees()),
                Some(lock_at(p1 as usize, &c, owner.with(link1.0, link1.1))),
            ));
        }
        let Some(level1) = read(p1 as usize, 0x200) else { continue };
        for (o2, p2) in ptrs(&level1, 64) {
            if let Some((lock, c)) = check(p2) {
                return Some((
                    Some(lock),
                    format!("steering lock {:.1} deg (from the car: +{o1:#x} -> +{o2:#x})", lock.to_degrees()),
                    Some(lock_at(p2 as usize, &c, owner.with(link1.0, link1.1).with(p1 as usize + o2, p2))),
                ));
            }
        }
    }
    None
}

/// For the log when nothing was found: the nearest block near the transmission that has a type and a lock-like
/// value, and which check it failed (so the next log says why this car's lock was not recognised).
fn near_miss(handling: u64) -> String {
    const SPAN: u64 = 0x8000;
    let from = handling.saturating_sub(SPAN) & !0xFFF;
    let mut best: Option<(i64, String)> = None;
    for page in 0..(2 * SPAN / 0x1000) {
        let base = from + page * 0x1000;
        let Some(bytes) = read(base as usize, 0x1000 + 0xD0).or_else(|| read(base as usize, 0x1000)) else { continue };
        for o in (0..bytes.len().saturating_sub(0xD0)).step_by(8) {
            if !u64_at(&bytes, o).is_some_and(in_game) {
                continue;
            }
            let w = &bytes[o..o + 0xD0];
            let (Some(lock), Some(bias), Some(brake), Some(hb)) = (f32_at(w, 0x08), f32_at(w, 0x64), f32_at(w, 0xB4), f32_at(w, 0xCC)) else {
                continue;
            };
            let lockish = lock.is_finite() && ((0.1..=1.6).contains(&lock) || (5.0..=95.0).contains(&lock));
            if !lockish {
                continue;
            }
            let d = ((base + o as u64) as i64 - handling as i64).abs();
            if best.as_ref().is_none_or(|b| d < b.0) {
                best = Some((d, format!("nearest typed block {:+#x} away: lock {lock:.3}, bias {bias:.3}, brake {brake:.3}, handbrake {hb:.3}", (base + o as u64) as i64 - handling as i64)));
            }
        }
    }
    best.map_or("no typed block with a lock-like value within 32 KB".to_string(), |b| b.1)
}

fn probe_inner(route: Lease, handling: u64) -> (Option<f32>, String, Option<LockAt>) {
    if !plausible_pointer(handling) {
        return (None, format!("handling pointer {handling:#x} is not a pointer"), None);
    }
    let Some(head) = read(handling as usize, 0x100) else {
        return (None, format!("handling at {handling:#x} is not readable"), None);
    };
    if let Some(lock) = steering_lock(&head) {
        return (Some(lock), format!("steering lock {:.1} deg (the handling pointer is the steering component)", lock.to_degrees()), Some(lock_at(handling as usize, &head, route)));
    }
    for slot in 0..(0x100 / 8) {
        let Some(p) = u64_at(&head, slot * 8) else { continue };
        if !plausible_pointer(p) {
            continue;
        }
        if let Some(c) = read(p as usize, 0xD0) {
            if let Some(lock) = steering_lock(&c) {
                return (
                    Some(lock),
                    format!("steering lock {:.1} deg (component at handling+{:#x} -> {p:#x})", lock.to_degrees(), slot * 8),
                    Some(lock_at(p as usize, &c, route.with(handling as usize + slot * 8, p))),
                );
            }
        }
    }
    // Near the transmission: the handling item that points at it, then any block shaped like the steering component.
    const SPAN: u64 = 0x8000;
    let from = (handling.saturating_sub(SPAN)) & !0xFFF;
    let mut window = vec![0u8; (2 * SPAN) as usize];
    for page in 0..(2 * SPAN / 0x1000) {
        if let Some(p) = read((from + page * 0x1000) as usize, 0x1000) {
            window[(page * 0x1000) as usize..((page + 1) * 0x1000) as usize].copy_from_slice(&p);
        }
    }
    let at = |o: usize| u64_at(&window, o);
    // 1) a back-pointer: the item's component array, whose neighbours are the other components
    for o in (0..window.len().saturating_sub(8)).step_by(8) {
        if at(o) != Some(handling) {
            continue;
        }
        for k in -7i64..=7 {
            let slot = o as i64 + k * 8;
            let Some(p) = usize::try_from(slot).ok().and_then(at) else { continue };
            if p == handling || !plausible_pointer(p) {
                continue;
            }
            if let Some(c) = read(p as usize, 0xD0) {
                if u64_at(&c, 0).is_some_and(in_game) {
                    if let Some(lock) = steering_lock(&c) {
                        return (
                            Some(lock),
                            format!("steering lock {:.1} deg (component listed next to the transmission, at {p:#x})", lock.to_degrees()),
                            // the list's entry for the transmission and for this component
                            Some(lock_at(p as usize, &c, route.with((from as usize) + o, handling).with((from as i64 + slot) as usize, p))),
                        );
                    }
                }
            }
        }
    }
    // 2) the nearest block that starts with a vtable and looks like the steering component
    let centre = (handling - from) as i64;
    let mut best: Option<(i64, f32, u64, LockAt)> = None;
    for o in (0..window.len().saturating_sub(0xD0)).step_by(8) {
        if !at(o).is_some_and(in_game) {
            continue;
        }
        if let Some(lock) = steering_lock(&window[o..o + 0xD0]) {
            let d = (o as i64 - centre).abs();
            if best.is_none_or(|b| d < b.0) {
                // no pointer leads here (found by its shape near the transmission): the owner and the block's own type
                best = Some((d, lock, from + o as u64, lock_at((from + o as u64) as usize, &window[o..o + 0xD0], route)));
            }
        }
    }
    if let Some((_, lock, addr, at)) = best {
        return (Some(lock), format!("steering lock {:.1} deg (block at {addr:#x}, near the transmission)", lock.to_degrees()), Some(at));
    }
    let words: Vec<String> = (0..12).filter_map(|i| u64_at(&head, i * 8)).map(|w| format!("{w:x}")).collect();
    (None, format!("no steering component found from handling {handling:#x}; first words: {}", words.join(" ")), None)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn component(lock: f32, bias: f32, brake: f32, hb: f32) -> Vec<u8> {
        let mut b = vec![0u8; 0xD0];
        b[0x08..0x0C].copy_from_slice(&lock.to_le_bytes());
        b[0x64..0x68].copy_from_slice(&bias.to_le_bytes());
        b[0xB4..0xB8].copy_from_slice(&brake.to_le_bytes());
        b[0xCC..0xD0].copy_from_slice(&hb.to_le_bytes());
        b
    }

    #[test]
    fn the_steering_component_is_recognised_in_degrees_or_radians() {
        let r = steering_lock(&component(40.0, 0.5, 0.8, 0.7)).unwrap();
        assert!((r.to_degrees() - 40.0).abs() < 0.01);
        assert!((steering_lock(&component(0.7, 0.2, 1.0, 1.0)).unwrap() - 0.7).abs() < 1e-6);
    }

    #[test]
    fn anything_else_is_not() {
        assert!(steering_lock(&component(40.0, 2.0, 0.8, 0.7)).is_none(), "bias over 1");
        assert!(steering_lock(&component(40.0, 0.5, 0.0, 0.7)).is_none(), "no brakes");
        assert!(steering_lock(&component(500.0, 0.5, 0.8, 0.7)).is_none(), "lock way off");
        assert!(steering_lock(&[0u8; 8]).is_none(), "too short");
    }
}
