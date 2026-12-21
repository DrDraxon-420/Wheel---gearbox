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
    SET_VEHICLE_CHEAT_POWER_INCREASE,
    ROLL_DOWN_WINDOW,
    ROLL_UP_WINDOW,
    SET_VEHICLE_FULLBEAM,
    GET_ENTITY_SPEED,
    GET_IS_VEHICLE_ENGINE_RUNNING,
    SET_VEHICLE_ENGINE_ON,
    RADIO_HAS,
    RADIO_COUNT,
    RADIO_HASH_AT,
    RADIO_PLAYER_HASH,
    RADIO_TUNED,
    RADIO_CURRENT,
    RADIO_IS_ON,
    RADIO_CHANGE,
    RADIO_OFF,
    RADIO_ON,
    SET_VEHICLE_KEEP_ENGINE_ON_WHEN_ABANDONED,
}

/// (native, id, rva).
pub const TABLE: [(Native, u64, usize); 27] = [
    (Native::PLAYER_PED_ID, 0x6471_F11F_F69D_8A77, 0x0450_4480),
    (Native::GET_VEHICLE_PED_IS_USING, 0xE5D1_5782_9F6B_52FE, 0x04BF_5050),
    (Native::GET_PED_IN_VEHICLE_SEAT, 0x8F49_AC99_44BF_22DD, 0x04A8_5110),
    (Native::DOES_ENTITY_EXIST, 0xD1F0_E988_2BD4_2914, 0x03C0_7510),
    (Native::SET_VEHICLE_CONTROL_INPUT_FLOAT, 0x67EC_BD98_2B3D_09A5, 0x0382_68E0),
    (Native::GET_ENTITY_SPEED_VECTOR, 0x95BE_623A_0D24_F67E, 0x03C0_A880),
    (Native::GET_ENTITY_ROTATION_VELOCITY, 0x9749_C5EA_51F1_FB46, 0x03C0_A740),
    (Native::IS_ENTITY_IN_AIR, 0xB68D_FF49_7791_C813, 0x03C0_DED0),
    (Native::GET_VEHICLE_STEERING_ANGLE, 0x44C7_D18B_3358_FD04, 0x04A8_7160),
    // VISE's 1.0.2.1 native table (0.25.6): vehicle (2 cells), extra power (float; 0 = stock, 0.5 = 1.5x).
    (Native::SET_VEHICLE_CHEAT_POWER_INCREASE, 0xAD41_E5E7_3182_066B, 0x04A9_2630),
    // VISE's 1.0.2.1 table and deep-RE notes (0.27.9, the car buttons). Vehicle = 2 cells, then:
    // window index 0..11 (0 front left, 1 front right), as in GTA V
    (Native::ROLL_DOWN_WINDOW, 0x295C_2A6C_00FD_3840, 0x04A8_DA70),
    (Native::ROLL_UP_WINDOW, 0xDA11_EA31_D6B9_4BA3, 0x04A8_DB30),
    // bool
    (Native::SET_VEHICLE_FULLBEAM, 0x9408_EC23_8C9C_66B2, 0x04A9_3480),
    // Identity-checked bindings ported from the earlier Enhanced Driving / Motion source.
    (Native::GET_ENTITY_SPEED, 0x5ACC_207E_0494_5AEF, 0x03C0_A900),
    (Native::GET_IS_VEHICLE_ENGINE_RUNNING, 0xD336_13CF_E552_CF8A, 0x04A8_39C0),
    (Native::SET_VEHICLE_ENGINE_ON, 0x3465_D187_49B3_05EB, 0x04A9_3160),
    (Native::RADIO_HAS, 0x0045_375E_EF69_681D, 0x04BF_3610),
    (Native::RADIO_COUNT, 0xAF1F_E218_0E9D_F134, 0x04BF_4630),
    (Native::RADIO_HASH_AT, 0xFB93_5746_4D71_35EA, 0x04BF_4A40),
    (Native::RADIO_PLAYER_HASH, 0x0329_D4DB_2FC4_C2D5, 0x04BF_48C0),
    (Native::RADIO_TUNED, 0x54A9_D57A_BE78_4094, 0x04BF_4140),
    (Native::RADIO_CURRENT, 0x3834_62BD_52AD_0E50, 0x04BF_40D0),
    (Native::RADIO_IS_ON, 0x2D6C_7D8A_7350_6B74, 0x04BF_3FF0),
    (Native::RADIO_CHANGE, 0xBB47_85FF_35F1_69D8, 0x04BF_27C0),
    (Native::RADIO_OFF, 0xE762_788D_9217_7600, 0x04BF_A550),
    (Native::RADIO_ON, 0x31B0_1D2D_A84E_FE7B, 0x04BF_A5C0),
    // GTA VI 1.0.2.1: vehicle (two cells), bool. Still verify the native ID at runtime.
    // https://gta6.gg/natives/0x17C5DC7CEAB64580/
    (Native::SET_VEHICLE_KEEP_ENGINE_ON_WHEN_ABANDONED, 0x17C5_DC7C_EAB6_4580, 0x04A9_3B50),
];

static ADDR: [AtomicUsize; 27] = [const { AtomicUsize::new(0) }; 27];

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
        Native::SET_VEHICLE_CHEAT_POWER_INCREASE => "SET_VEHICLE_CHEAT_POWER_INCREASE",
        Native::ROLL_DOWN_WINDOW => "ROLL_DOWN_WINDOW",
        Native::ROLL_UP_WINDOW => "ROLL_UP_WINDOW",
        Native::SET_VEHICLE_FULLBEAM => "SET_VEHICLE_FULLBEAM",
        Native::GET_ENTITY_SPEED => "GET_ENTITY_SPEED",
        Native::GET_IS_VEHICLE_ENGINE_RUNNING => "GET_IS_VEHICLE_ENGINE_RUNNING",
        Native::SET_VEHICLE_ENGINE_ON => "SET_VEHICLE_ENGINE_ON",
        Native::RADIO_HAS => "RADIO_HAS",
        Native::RADIO_COUNT => "RADIO_COUNT",
        Native::RADIO_HASH_AT => "RADIO_HASH_AT",
        Native::RADIO_PLAYER_HASH => "RADIO_PLAYER_HASH",
        Native::RADIO_TUNED => "RADIO_TUNED",
        Native::RADIO_CURRENT => "RADIO_CURRENT",
        Native::RADIO_IS_ON => "RADIO_IS_ON",
        Native::RADIO_CHANGE => "RADIO_CHANGE",
        Native::RADIO_OFF => "RADIO_OFF",
        Native::RADIO_ON => "RADIO_ON",
        Native::SET_VEHICLE_KEEP_ENGINE_ON_WHEN_ABANDONED => "SET_VEHICLE_KEEP_ENGINE_ON_WHEN_ABANDONED",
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
    unsafe { call_filled(n, args, 0) }
}

/// Same ABI, but an untouched return cell cannot be mistaken for a false value.
pub unsafe fn call_checked(n: Native, args: &[u64]) -> Option<[u64; 4]> {
    unsafe { call_filled(n, args, u64::MAX) }
}
unsafe fn call_filled(n: Native, args: &[u64], initial: u64) -> Option<[u64; 4]> {
    let addr = address(n);
    if addr == 0 || args.len() > 16 {
        return None;
    }
    let mut cells = [0u64; 16];
    cells[..args.len()].copy_from_slice(args);
    let mut ret = [initial; 4];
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
