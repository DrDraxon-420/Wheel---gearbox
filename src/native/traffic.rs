//! Nearby vehicles with position, heading, velocity and box, from the game's entity tables, read only (0.23.2;
//! DriveLab 0.6.3's `Traffic` and `VehicleReader.descriptor`, MIT). For cruise control's distance keeping.

use std::collections::HashMap;
use std::time::Instant;

use super::image::safe_read;
use super::log;
use crate::lead::Vehicle;

/// `mov eax, 0x511; lea rdx, [rip + descriptors]` (DriveLab's check), and where the lea's address sits.
const DESC_CODE_AT: usize = 0x050B_B780;
const DESC_CODE: [u8; 12] = [0xb8, 0x11, 0x05, 0x00, 0x00, 0x48, 0x8d, 0x15, 0x24, 0x3c, 0xb0, 0x05];
const DESC_LEA: usize = 0x050B_B785;
/// One descriptor per entity type; vehicles are type 2 (handles 0x40000 + index).
const DESC_SIZE: usize = 0x238;
const VEHICLES: usize = 2;
/// The descriptor's field naming the physical component slot.
const PHYSICAL: usize = 0x66;
const RANGE: f32 = 220.0;
const REFRESH_S: f32 = 0.25;

fn bytes(at: usize, len: usize) -> Option<Vec<u8>> {
    let mut out = vec![0u8; len];
    for chunk in (0..len).step_by(65536) {
        let end = (chunk + 65536).min(len);
        if !safe_read(at + chunk, &mut out[chunk..end]) {
            return None;
        }
    }
    Some(out)
}
fn f(b: &[u8], at: usize) -> f32 {
    f32::from_le_bytes(b[at..at + 4].try_into().unwrap_or_default())
}

pub struct Traffic {
    descriptor: usize,
    near: Vec<(u32, usize)>,
    next: Option<Instant>,
    boxes: HashMap<u64, Option<([f32; 3], [f32; 3])>>,
}

impl Traffic {
    pub fn find(base: usize) -> Option<Traffic> {
        let code = bytes(base + DESC_CODE_AT, DESC_CODE.len())?;
        if code != DESC_CODE {
            log::line(format!("cruise: the vehicle table's code is not as expected ({code:02x?}); no distance keeping"));
            return None;
        }
        let lea = bytes(base + DESC_LEA, 7)?;
        let disp = i32::from_le_bytes([lea[3], lea[4], lea[5], lea[6]]);
        let descriptors = (base + DESC_LEA + 7) as i64 + i64::from(disp);
        Some(Traffic { descriptor: descriptors as usize + VEHICLES * DESC_SIZE, near: Vec::new(), next: None, boxes: HashMap::new() })
    }

    /// Every vehicle the table holds: (index, record address).
    fn listing(&self) -> Vec<(u32, usize)> {
        let Some(head) = bytes(self.descriptor, 0x68) else { return Vec::new() };
        let capacity = u32::from_le_bytes(head[0x10..0x14].try_into().unwrap_or_default()) as usize;
        let width = u32::from_le_bytes(head[0x14..0x18].try_into().unwrap_or_default()) as usize;
        let slot = head[PHYSICAL] as usize;
        if !(1..=0x20000).contains(&capacity) || !(1..=256).contains(&width) || slot >= width {
            return Vec::new();
        }
        let mapping = u64::from_le_bytes(head[0x20..0x28].try_into().unwrap_or_default()) as usize;
        let arrays = u64::from_le_bytes(head[0x30..0x38].try_into().unwrap_or_default()) as usize;
        let (Some(raw), Some(arr)) = (bytes(mapping, capacity * width * 2), bytes(arrays + slot * 16, 16)) else { return Vec::new() };
        let array = u64::from_le_bytes(arr[0..8].try_into().unwrap_or_default()) as usize;
        let stride = u64::from_le_bytes(arr[8..16].try_into().unwrap_or_default()) as usize;
        if array == 0 || !(0x90..=0x100000).contains(&stride) {
            return Vec::new();
        }
        (0..capacity)
            .filter_map(|index| {
                let at = (index * width + slot) * 2;
                let place = u16::from_le_bytes([raw[at], raw[at + 1]]);
                (place != 0xFFFF).then(|| (index as u32, array + usize::from(place) * stride))
            })
            .collect()
    }

    fn size_of(&mut self, model: u64) -> Option<([f32; 3], [f32; 3])> {
        *self.boxes.entry(model).or_insert_with(|| {
            let raw = bytes(model as usize + 0x30, 0x1C)?;
            let low = [f(&raw, 0), f(&raw, 4), f(&raw, 8)];
            let high = [f(&raw, 16), f(&raw, 20), f(&raw, 24)];
            (low.iter().chain(high.iter()).all(|v| v.is_finite()) && (0..3).all(|i| (0.2..40.0).contains(&(high[i] - low[i])))).then_some((low, high))
        })
    }

    fn vehicle(&mut self, index: u32, record: usize) -> Option<Vehicle> {
        let head = bytes(record, 0x8C)?;
        let entity = (u64::from_le_bytes(head[8..16].try_into().ok()?) & !15) as usize;
        if entity == 0 {
            return None;
        }
        let raw = bytes(entity, 0xA0)?;
        if raw[0x30] != 2 || u32::from_le_bytes(raw[0x9C..0xA0].try_into().ok()?) & 0x1FFFF != index {
            return None;
        }
        let cell = |at: usize| f32::from(i16::from_le_bytes([raw[at], raw[at + 1]]));
        let pos = (f(&raw, 0x70) + cell(0x7C) * 32.0, f(&raw, 0x74) + cell(0x7E) * 32.0, f(&raw, 0x78));
        let fwd = (f(&raw, 0x50), f(&raw, 0x54));
        let vel = (f(&head, 0x80), f(&head, 0x84), f(&head, 0x88));
        let size = self.size_of(u64::from_le_bytes(raw[0x20..0x28].try_into().ok()?))?;
        let n = fwd.0.hypot(fwd.1);
        ([pos.0, pos.1, pos.2, vel.0, vel.1, vel.2].iter().all(|v| v.is_finite()) && n >= 0.3).then_some(Vehicle { index, pos, heading: (fwd.0 / n, fwd.1 / n), vel, size })
    }

    /// Vehicles within 220 m (the list refreshed four times a second), skipping any that vanish while read.
    pub fn around(&mut self, position: (f32, f32, f32)) -> Vec<Vehicle> {
        if self.next.is_none_or(|t| t.elapsed().as_secs_f32() >= REFRESH_S) {
            self.near = self.listing();
            self.next = Some(Instant::now());
        }
        let near = std::mem::take(&mut self.near);
        let mut kept = Vec::with_capacity(near.len());
        let mut found = Vec::new();
        for (index, record) in near {
            if let Some(v) = self.vehicle(index, record) {
                let d = ((v.pos.0 - position.0).powi(2) + (v.pos.1 - position.1).powi(2) + (v.pos.2 - position.2).powi(2)).sqrt();
                if d < RANGE {
                    found.push(v);
                    kept.push((index, record));
                }
            }
        }
        self.near = kept;
        found
    }
}

/// The player's vehicle index (its handle's low 17 bits).
pub fn index_of(ent: usize) -> Option<u32> {
    bytes(ent + 0x9C, 4).map(|b| u32::from_le_bytes(b[..4].try_into().unwrap_or_default()) & 0x1FFFF)
}
