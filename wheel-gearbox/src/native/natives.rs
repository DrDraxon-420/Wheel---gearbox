//! The game's script natives this mod calls, bound by address and checked by id.
//!
//! Addresses and ids for build 1.0.2.1, the same as jaxe-coop's `addresses.tsv`. A native
//! is only called when the handler at its address holds its id; otherwise it counts as missing and whatever needs it
//! stays off. The calling convention (a context of argument and return cells) is jaxe-coop's `natives.rs`.

use std::sync::atomic::{AtomicUsize, Ordering};

use super::image::native_id_at;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[allow(non_camel_case_types, clippy::upper_case_acronyms)]
pub enum Native {
    PLAYER_PED_ID,
    GET_VEHICLE_PED_IS_USING,
    GET_PED_IN_VEHICLE_SEAT,
    DOES_ENTITY_EXIST,
    SET_VEHICLE_CONTROL_INPUT_FLOAT,
    GET_ENTITY_SPEED_VECTOR,
    GET_ENTITY_ROTATION_VELOCITY,
    IS_ENTITY_IN_AIR,
    GET_VEHICLE_STEERING_ANGLE,
}

/// (native, id, rva).
pub const TABLE: [(Native, u64, usize); 9] = [
    (Native::PLAYER_PED_ID, 0x6471_F11F_F69D_8A77, 0x0450_4480),
    (Native::GET_VEHICLE_PED_IS_USING, 0xE5D1_5782_9F6B_52FE, 0x04BF_5050),
    (Native::GET_PED_IN_VEHICLE_SEAT, 0x8F49_AC99_44BF_22DD, 0x04A8_5110),
    (Native::DOES_ENTITY_EXIST, 0xD1F0_E988_2BD4_2914, 0x03C0_7510),
    (Native::SET_VEHICLE_CONTROL_INPUT_FLOAT, 0x67EC_BD98_2B3D_09A5, 0x0382_68E0),
    (Native::GET_ENTITY_SPEED_VECTOR, 0x95BE_623A_0D24_F67E, 0x03C0_A880),
    (Native::GET_ENTITY_ROTATION_VELOCITY, 0x9749_C5EA_51F1_FB46, 0x03C0_A740),
    (Native::IS_ENTITY_IN_AIR, 0xB68D_FF49_7791_C813, 0x03C0_DED0),
    (Native::GET_VEHICLE_STEERING_ANGLE, 0x44C7_D18B_3358_FD04, 0x04A8_7160),
];

static ADDR: [AtomicUsize; 9] = [const { AtomicUsize::new(0) }; 9];

/// Binds every native whose handler holds its id. Returns the names of those that did not check out.
pub fn bind(base: usize) -> Vec<&'static str> {
    let mut missing = Vec::new();
    for (i, (native, id, rva)) in TABLE.iter().enumerate() {
        let addr = base + rva;
        if native_id_at(addr) == Some(*id) {
            ADDR[i].store(addr, Ordering::Relaxed);
        } else {
            missing.push(name(*native));
        }
    }
    missing
}

pub fn name(n: Native) -> &'static str {
    match n {
        Native::PLAYER_PED_ID => "PLAYER_PED_ID",
        Native::GET_VEHICLE_PED_IS_USING => "GET_VEHICLE_PED_IS_USING",
        Native::GET_PED_IN_VEHICLE_SEAT => "GET_PED_IN_VEHICLE_SEAT",
        Native::DOES_ENTITY_EXIST => "DOES_ENTITY_EXIST",
        Native::SET_VEHICLE_CONTROL_INPUT_FLOAT => "SET_VEHICLE_CONTROL_INPUT_FLOAT",
        Native::GET_ENTITY_SPEED_VECTOR => "GET_ENTITY_SPEED_VECTOR",
        Native::GET_ENTITY_ROTATION_VELOCITY => "GET_ENTITY_ROTATION_VELOCITY",
        Native::IS_ENTITY_IN_AIR => "IS_ENTITY_IN_AIR",
        Native::GET_VEHICLE_STEERING_ANGLE => "GET_VEHICLE_STEERING_ANGLE",
    }
}

pub fn address(n: Native) -> usize {
    TABLE.iter().position(|t| t.0 == n).map_or(0, |i| ADDR[i].load(Ordering::Relaxed))
}

pub fn has(n: Native) -> bool {
    address(n) != 0
}

#[repr(C)]
struct NativeContext {
    args: *mut u64,
    ret: *mut u64,
    argc: i32,
    retc: i32,
}

/// Calls `n` with argument cells (an entity is two cells, a vector two, a float its bits, a bool 0 or 1). `None`
/// when the native is not bound.
///
/// # Safety
/// On a game script thread, inside the game's own update (the frame hook), with the native's own argument layout.
pub unsafe fn call(n: Native, args: &[u64]) -> Option<[u64; 4]> {
    let addr = address(n);
    if addr == 0 || args.len() > 16 {
        return None;
    }
    let mut cells = [0u64; 16];
    cells[..args.len()].copy_from_slice(args);
    let mut ret = [0u64; 4];
    let mut ctx = NativeContext { args: cells.as_mut_ptr(), ret: ret.as_mut_ptr(), argc: args.len() as i32, retc: 4 };
    // SAFETY: a native handler of the game (its id was read from its code), called as the game's script VM calls it.
    unsafe {
        let handler: unsafe extern "C" fn(*mut NativeContext) = std::mem::transmute(addr);
        handler(&mut ctx);
    }
    Some(ret)
}

/// x, y and z of a vector answer (x and y packed in the first cell, z in the second).
pub fn vec3(r: [u64; 4]) -> [f32; 3] {
    [f32::from_bits(r[0] as u32), f32::from_bits((r[0] >> 32) as u32), f32::from_bits(r[1] as u32)]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vectors_unpack_from_two_cells() {
        let r = [u64::from(1.5f32.to_bits()) | u64::from((-2.0f32).to_bits()) << 32, u64::from(3.25f32.to_bits()), 0, 0];
        assert_eq!(vec3(r), [1.5, -2.0, 3.25]);
    }

    #[test]
    fn the_table_has_every_native_once() {
        for (i, (n, _, _)) in TABLE.iter().enumerate() {
            assert!(TABLE.iter().skip(i + 1).all(|t| t.0 != *n));
        }
    }
}
