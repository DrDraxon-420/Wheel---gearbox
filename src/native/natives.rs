//! The game's script natives this mod calls, bound by address and checked by id.
//!
//! Addresses, ids and arguments for build 1.0.2.1, from jaxe-coop's `addresses.tsv`, VISE's native notes (what each
//! really does in this build) and, checked against both, the ScriptHook VI database and gta6-hash-database. A native
//! is only called when the handler at its address holds its id; otherwise it counts as missing and whatever needs it
//! stays off. The calling convention (a context of argument and return cells) is jaxe-coop's `natives.rs`.

use std::sync::atomic::{AtomicUsize, Ordering};

use super::image::native_id_at;

macro_rules! natives {
    ($($(#[$m:meta])* $name:ident = $id:expr, $rva:expr;)*) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        #[allow(non_camel_case_types, clippy::upper_case_acronyms)]
        pub enum Native { $($name),* }

        /// (native, id, rva).
        pub const TABLE: &[(Native, u64, usize)] = &[$((Native::$name, $id, $rva)),*];

        pub fn name(n: Native) -> &'static str {
            match n { $(Native::$name => stringify!($name)),* }
        }
    };
}

// The arguments are in the comments (a vehicle or a ped is two cells); a plain "vehicle" answers a bool or a number.
natives! {
    PLAYER_PED_ID = 0x6471_F11F_F69D_8A77, 0x0450_4480;
    GET_VEHICLE_PED_IS_USING = 0xE5D1_5782_9F6B_52FE, 0x04BF_5050;
    GET_PED_IN_VEHICLE_SEAT = 0x8F49_AC99_44BF_22DD, 0x04A8_5110;
    DOES_ENTITY_EXIST = 0xD1F0_E988_2BD4_2914, 0x03C0_7510;
    SET_VEHICLE_CONTROL_INPUT_FLOAT = 0x67EC_BD98_2B3D_09A5, 0x0382_68E0;
    GET_ENTITY_SPEED_VECTOR = 0x95BE_623A_0D24_F67E, 0x03C0_A880;
    GET_ENTITY_ROTATION_VELOCITY = 0x9749_C5EA_51F1_FB46, 0x03C0_A740;
    IS_ENTITY_IN_AIR = 0xB68D_FF49_7791_C813, 0x03C0_DED0;
    GET_VEHICLE_STEERING_ANGLE = 0x44C7_D18B_3358_FD04, 0x04A8_7160;
    // vehicle, extra power (0 = stock, 0.5 = 1.5x)
    SET_VEHICLE_CHEAT_POWER_INCREASE = 0xAD41_E5E7_3182_066B, 0x04A9_2630;
    // vehicle, window 0..11 (0 front left, 1 front right)
    ROLL_DOWN_WINDOW = 0x295C_2A6C_00FD_3840, 0x04A8_DA70;
    ROLL_UP_WINDOW = 0xDA11_EA31_D6B9_4BA3, 0x04A8_DB30;
    // vehicle, on
    SET_VEHICLE_FULLBEAM = 0x9408_EC23_8C9C_66B2, 0x04A9_3480;
    GET_ENTITY_SPEED = 0x5ACC_207E_0494_5AEF, 0x03C0_A900;
    GET_IS_VEHICLE_ENGINE_RUNNING = 0xD336_13CF_E552_CF8A, 0x04A8_39C0;
    SET_VEHICLE_ENGINE_ON = 0x3465_D187_49B3_05EB, 0x04A9_3160;
    RADIO_HAS = 0x0045_375E_EF69_681D, 0x04BF_3610;
    RADIO_COUNT = 0xAF1F_E218_0E9D_F134, 0x04BF_4630;
    RADIO_HASH_AT = 0xFB93_5746_4D71_35EA, 0x04BF_4A40;
    RADIO_PLAYER_HASH = 0x0329_D4DB_2FC4_C2D5, 0x04BF_48C0;
    RADIO_TUNED = 0x54A9_D57A_BE78_4094, 0x04BF_4140;
    RADIO_CURRENT = 0x3834_62BD_52AD_0E50, 0x04BF_40D0;
    RADIO_IS_ON = 0x2D6C_7D8A_7350_6B74, 0x04BF_3FF0;
    RADIO_CHANGE = 0xBB47_85FF_35F1_69D8, 0x04BF_27C0;
    RADIO_OFF = 0xE762_788D_9217_7600, 0x04BF_A550;
    RADIO_ON = 0x31B0_1D2D_A84E_FE7B, 0x04BF_A5C0;
    // vehicle, on
    SET_VEHICLE_KEEP_ENGINE_ON_WHEN_ABANDONED = 0x17C5_DC7C_EAB6_4580, 0x04A9_3B50;
    // vehicle, 1 off / 2 on (0 and 3 up do nothing)
    SET_VEHICLE_LIGHTS = 0x6AD3_5182_9D60_F5F1, 0x04A9_3C10;
    // vehicle; 0..7
    GET_HEADLIGHT_STATE = 0x869C_1F48_18C6_90F1, 0x04A8_3380;
    // vehicle, 0 right / 1 left, on
    SET_VEHICLE_INDICATOR_LIGHTS = 0x1561_A233_A564_614A, 0x04A9_38A0;
    // vehicle, on
    SET_VEHICLE_INTERIORLIGHT = 0x0A0E_B658_A091_99B2, 0x04A9_39D0;
    // vehicle, bool
    IS_VEHICLE_A_CONVERTIBLE = 0x4393_C2F1_8484_220C, 0x04A8_9C00;
    // vehicle; 0 up, 1 lowering, 2 down, 3 raising
    GET_CONVERTIBLE_ROOF_STATE = 0xB0FD_0B99_6326_BA85, 0x04A8_2590;
    // vehicle, at once
    LOWER_CONVERTIBLE_ROOF = 0x2B04_D92D_74EB_602D, 0x04A8_BAF0;
    // vehicle, at once
    RAISE_CONVERTIBLE_ROOF = 0x7B97_9FB6_14C5_499E, 0x04A8_C8C0;
    // vehicle, on
    SET_VEHICLE_REDUCE_GRIP = 0x1196_3553_6CC8_6D8E, 0x04A9_4350;
    // share of normal speed; never 0, that locks it
    SET_TIME_SCALE = 0xAF7A_B7A9_697D_509F, 0x03E9_1720;
    // ; what a script last set
    GET_SCRIPT_TIME_SCALE = 0xAC6F_A543_38A2_1472, 0x03E8_7A10;
    // vehicle
    HAS_NITROUS = 0xCAC4_3A3D_F623_52DD, 0x04A8_8170;
    // vehicle
    IS_NITROUS_ACTIVE = 0x6A3A_984C_13B3_B0E7, 0x04A8_9130;
    // vehicle, capacity
    OVERRIDE_NITROUS_CAPACITY = 0x2004_0CD6_E831_8D64, 0x04A8_C300;
    // vehicle, 0..1 of the capacity
    SET_NITROUS_LEVEL = 0xF860_8BD9_6BB7_A1E7, 0x04A9_07B0;
    // vehicle
    IS_VEHICLE_ANY_TYRE_BURST = 0xF6EE_A69D_3C3F_C26A, 0x04A8_9CD0;
    // vehicle, tyre (0 LF, 1 RF, 4 LR, 5 RR, 6/7 a bike), completely
    IS_VEHICLE_TYRE_BURST = 0x0522_993D_5719_2214, 0x04A8_AAF0;
    // vehicle; 0..1 in this game, not 0..1000
    GET_VEHICLE_ENGINE_HEALTH = 0xBC4D_DF7E_6F24_0053, 0x04A8_65D0;
    // vehicle
    IS_VEHICLE_HANDBRAKE_ON = 0x2BDA_CD95_9D42_23F0, 0x04A8_A160;
    // vehicle
    IS_VEHICLE_ROLLED_OVER = 0xE8C4_A6C5_DC98_06C9, 0x04A8_A600;
    // vehicle; taken as m/s (the log has it beside the road table's, to check)
    GET_VEHICLE_ROAD_SPEED_LIMIT = 0x46E8_2A59_54F3_ADAE, 0x04A8_4AB0;
    // vehicle, two float pointers
    GET_VEHICLE_PETROL_CAPACITY_AND_LEVEL = 0x9D38_25FF_88C2_ACF0, 0x04A8_6FC0;
    // see `extras::weather_args`
    SET_WEATHER_TYPE = 0x01F6_A4A5_A6E8_B0E5, 0x03E9_20D0;
    CLEAR_WEATHER_TYPE_PERSIST = 0xECE1_B516_27A2_01A3, 0x03E8_3470;
    // two u32 pointers: the weather kept until cleared, and the one being blended to (0: none)
    GET_WEATHER_OVERRIDE = 0x0A2C_87B3_22A9_F541, 0x03E8_8890;
    // ; hash
    GET_NEXT_WEATHER_TYPE_HASH_NAME = 0x09D5_557C_AEFD_E2C9, 0x03E8_6810;
    // ; float
    GET_RAIN_LEVEL = 0x3ECF_DDB4_6CE4_A0B3, 0x03E8_7050;
    // 0..1
    SET_PUDDLE_LEVEL_OVERRIDE = 0x6A9F_030D_8D98_4D25, 0x03E9_13A0;
    CLEAR_PUDDLE_LEVEL_OVERRIDE = 0x3A56_D3FE_817F_F82F, 0x03E8_31B0;
    // 0..1 (listed elsewhere as SET_WIND_DIRECTION; it sets the ground wetness)
    SET_WETNESS_OVERRIDE = 0xA0A8_2DD5_D52B_BF6E, 0x03E9_2150;
    // (listed elsewhere as _CLEAR_WIND_DIRECTION)
    CLEAR_WETNESS_OVERRIDE = 0xA117_AF47_CF2C_2E11, 0x03E8_34B0;
    // ; vector: where the camera of the last picture stood
    GET_FINAL_RENDERED_CAM_COORD = 0x13D4_BE90_ACAD_1FDA, 0x03CD_2F10;
    // entity, hash of the bone's name; -1: none
    GET_ENTITY_BONE_INDEX_BY_NAME = 0x3893_EDB1_4535_7016, 0x03C0_9B00;
    // entity, bone index; vector
    GET_WORLD_POSITION_OF_ENTITY_BONE = 0xCB97_E35A_7D30_5AF1, 0x03C0_CCF0;
    // ped
    IS_PED_ON_FOOT = 0x4C80_A64D_FE01_1982, 0x04BD_1280;
    // ped: aims or shoots from a vehicle
    IS_PED_DOING_DRIVEBY = 0xE407_0D40_4D3F_7933, 0x04BD_0110;
}

static ADDR: [AtomicUsize; TABLE.len()] = [const { AtomicUsize::new(0) }; TABLE.len()];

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

pub fn address(n: Native) -> usize {
    ADDR[n as usize].load(Ordering::Relaxed)
}

/// For tests: a stand-in for the game's handler.
#[cfg(test)]
pub fn bind_to(n: Native, handler: usize) {
    ADDR[n as usize].store(handler, Ordering::Relaxed);
}

pub fn has(n: Native) -> bool {
    address(n) != 0
}

#[repr(C)]
pub struct NativeContext {
    pub args: *mut u64,
    pub ret: *mut u64,
    pub argc: i32,
    pub retc: i32,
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
    /// On a 32-byte boundary, as a handler may load several cells at once.
    #[repr(align(32))]
    struct Aligned<const N: usize>([u64; N]);
    let mut cells = Aligned([0u64; 16]);
    cells.0[..args.len()].copy_from_slice(args);
    let mut out = Aligned([initial; 4]);
    let ret = &mut out.0;
    let mut ctx = NativeContext { args: cells.0.as_mut_ptr(), ret: ret.as_mut_ptr(), argc: args.len() as i32, retc: 4 };
    // SAFETY: a native handler of the game (its id was read from its code), called as the game's script VM calls it.
    unsafe {
        let handler: unsafe extern "C" fn(*mut NativeContext) = std::mem::transmute(addr);
        handler(&mut ctx);
    }
    Some(out.0)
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
        for (i, (n, id, rva)) in TABLE.iter().enumerate() {
            assert_eq!(*n as usize, i);
            assert!(TABLE.iter().skip(i + 1).all(|t| t.1 != *id && t.2 != *rva), "{}", name(*n));
        }
    }
}
