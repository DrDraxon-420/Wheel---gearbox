//! The player's vehicle object, found the way the game's own `GET_VEHICLE_STEERING_ANGLE` native finds it (build
//! 1.0.2.1): the vehicle's handle to its object (game+0xd35050), the object's id at +0x9c to its keyed-value component
//! (game+0x4ec2d10). Both functions are checked by their first bytes before the first call. The object gives the
//! body's attitude (pitch, roll) and is where the car map (DriveLab's) starts; the component is the one raw steering
//! writes through.

use std::sync::atomic::{AtomicU8, Ordering::Relaxed};

use super::image;

const ENTITY_FROM_HANDLE: usize = 0xd3_5050;
const ENTITY_FROM_HANDLE_BYTES: [u8; 6] = [0x56, 0x48, 0x83, 0xEC, 0x20, 0xE8];
const COMPONENT_BY_ID: usize = 0x4ec_2d10;
const COMPONENT_BY_ID_BYTES: [u8; 7] = [0x89, 0xC8, 0x25, 0x00, 0x00, 0x3E, 0x00];

/// 0 not checked, 1 the code is where build 1.0.2.1 has it, 2 it is not.
static CHECKED: AtomicU8 = AtomicU8::new(0);

fn code_is(at: usize, want: &[u8]) -> bool {
    image::read(image::base() + at, want.len()).is_some_and(|b| b == want)
}

/// The player's vehicle object, its keyed-value component and that component's table. None if the code differs or
/// a step finds none.
///
/// # Safety
/// On a game script thread, inside the game's update (as natives run).
pub unsafe fn locate(veh: [u64; 2]) -> Option<(usize, usize, usize)> {
    match CHECKED.load(Relaxed) {
        0 => {
            let ok = code_is(ENTITY_FROM_HANDLE, &ENTITY_FROM_HANDLE_BYTES) && code_is(COMPONENT_BY_ID, &COMPONENT_BY_ID_BYTES);
            CHECKED.store(if ok { 1 } else { 2 }, Relaxed);
            if !ok {
                return None;
            }
        }
        2 => return None,
        _ => {}
    }
    if veh == [0, 0] {
        return None;
    }
    let base = image::base();
    // SAFETY: the game's own functions, checked above, called as the steering native calls them: the first takes a
    // pointer to the 16-byte handle and returns the object (or null), the second takes the object's id.
    unsafe {
        let from_handle: unsafe extern "C" fn(*const [u64; 2]) -> usize = std::mem::transmute(base + ENTITY_FROM_HANDLE);
        let by_id: unsafe extern "C" fn(u32) -> usize = std::mem::transmute(base + COMPONENT_BY_ID);
        let handle = veh;
        let ent = from_handle(&handle);
        if ent == 0 {
            return None;
        }
        let id = image::read(ent + 0x9c, 4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]))?;
        let comp = by_id(id);
        if comp == 0 {
            return None;
        }
        let table = image::read(comp + 0x20, 8).map_or(0, |b| u64::from_le_bytes(b.try_into().unwrap_or([0; 8])) as usize);
        Some((ent, comp, table))
    }
}
