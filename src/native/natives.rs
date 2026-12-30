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
    // vehicle, tyre (0, 1, 4, 5, 6/7 a bike), down to the rim, damage (others give 1000)
    SET_VEHICLE_TYRE_BURST = 0x7EBE_F0D1_E7E8_8C8D, 0x04A9_4C70;
    // vehicle, tyre
    SET_VEHICLE_TYRE_FIXED = 0xE96D_F8FD_94B9_3678, 0x04A9_4CE0;
    // vehicle; no: bulletproof
    GET_VEHICLE_TYRES_CAN_BURST = 0x04A1_1805_2839_F2CC, 0x04A8_72B0;
    // vehicle, slot; the part in it, 0 none
    GET_CURRENT_MOD_ITEM_IN_SLOT_ON_VEHICLE = 0x5F92_5840_40AF_FA8B, 0x04A8_2780;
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
    // --- the tandem partner (ids and arguments from VISE's docs, MIT)
    // entity, alive (1); vector
    GET_ENTITY_COORDS = 0x6C66_0BB2_5792_A0F9, 0x03C0_9D00;
    // entity, vector, 0, 0, 0, 0.0: puts it there
    SET_ENTITY_COORDS_NO_OFFSET = 0x53E2_5C7A_DC65_CCAE, 0x03C1_36D0;
    // entity, radians (0 is +y, growing to the left)
    SET_ENTITY_HEADING = 0xBA3B_9AE4_30D4_63F9, 0x03C1_3B80;
    // entity, 1, 1 (taken from another script too): the game leaves it standing
    SET_ENTITY_AS_MISSION_ENTITY = 0xF7D1_A791_23E6_3D77, 0x03C1_2F00;
    // a pointer to the 16-byte handle, which it zeroes: the game may have it back
    SET_ENTITY_AS_NO_LONGER_NEEDED = 0xE9D4_698B_B68E_2D07, 0x03C1_3010;
    // entity
    IS_ENTITY_A_MISSION_ENTITY = 0xB24B_442E_EC7E_6F09, 0x03C0_D820;
    // entity
    IS_ENTITY_DEAD = 0x18AF_B445_82A4_E077, 0x03C0_DDB0;
    // ped, a pointer to where the script array's address goes, -1
    GET_PED_NEARBY_PEDS = 0x8173_B594_DC07_0A03, 0x04BC_B640;
    // ped, a pointer as above
    GET_PED_NEARBY_VEHICLES = 0x05DE_F27D_3007_9634, 0x04BC_B6A0;
    // ped
    IS_PED_HUMAN = 0x566D_8862_467F_F9E2, 0x04BD_0A10;
    // ped
    IS_PED_ON_FOOT = 0x4C80_A64D_FE01_1982, 0x04BD_1280;
    // ped
    IS_PED_A_PLAYER = 0x7393_4974_EDAC_B3CB, 0x04BC_FB50;
    // ped: aims or shoots from a vehicle
    IS_PED_DOING_DRIVEBY = 0xE407_0D40_4D3F_7933, 0x04BD_0110;
    // ped, 0 (shop staff are such people: they stay)
    IS_PED_USING_ANY_SCENARIO = 0x7F07_AEBC_A854_B5CF, 0x0445_FC30;
    // ped, on: does not run from what happens around it
    SET_BLOCKING_OF_NON_TEMPORARY_EVENTS = 0x9268_240B_6075_56B2, 0x04BD_5CB0;
    // ped, vehicle, seat (-1 driver): at once
    SET_PED_INTO_VEHICLE = 0x61E3_F9C2_08A4_F29D, 0x04BF_8EA0;
    // ped, vehicle, vector, m/s, 2.0, 0, 0: drives straight at it
    TASK_VEHICLE_DRIVE_STRAIGHT_TO_POINT = 0x69A0_F5D6_F760_0D04, 0x044C_9390;
    // ped, vehicle, 27 (brake to a stop), ms
    TASK_VEHICLE_TEMP_ACTION = 0x4CC6_1ED6_3BD6_2311, 0x044C_A420;
    // vehicle, input key, float pointer; whether it has it
    TRY_GET_VEHICLE_CONTROL_INPUT_VALUE = 0x2FB1_02F5_2A8C_C950, 0x0382_6A10;
    // --- its own driver and the copy of your car (`make`)
    // entity; the model's 64-bit key
    GET_ENTITY_MODEL = 0x6DEF_2C9A_2589_560C, 0x03C0_A460;
    // entity; radians
    GET_ENTITY_HEADING = 0x91D0_AAF8_3DCF_226A, 0x03C0_9ED0;
    // model
    IS_MODEL_VALID = 0xF848_F103_C6D3_7271, 0x0445_F9B0;
    // model
    REQUEST_MODEL = 0x9DB9_03CF_05D7_01C5, 0x0446_1060;
    // model
    HAS_MODEL_LOADED = 0x622A_2E49_ED7C_4747, 0x0446_95E0;
    // model
    SET_MODEL_AS_NO_LONGER_NEEDED = 0xD742_B065_B526_9106, 0x0446_0770;
    // 14 cells (`crate::make::cells`); a task
    CREATE_PED_OUTFIT_VARIANT = 0x84FA_C91E_D5FE_7B56, 0x04BC_8CF0;
    // 14 cells; a task
    CREATE_VEHICLE_FROM_SETUP_ASYNC = 0xE964_9529_58DE_F7B3, 0x04A8_0260;
    // entity
    IS_ENTITY_VISIBLE = 0x805B_FB35_0036_9134, 0x03C0_E7D0;
    // entity, on (a person arrives hidden)
    SET_ENTITY_VISIBLE = 0x37B2_7ED0_E86B_4B03, 0x03C1_4F80;
    // entity, 0..255, 0
    SET_ENTITY_ALPHA = 0xE261_8458_F208_96D4, 0x03C1_2E30;
    // a pointer to the 16-byte handle, which it zeroes; only what a script holds
    DELETE_PED = 0x066C_9A3A_33F1_0EBF, 0x04BC_9280;
    // as above, once nobody sits in it: on the game's own cars it crashes
    DELETE_VEHICLE = 0x73B5_8F07_1DF5_6F62, 0x04A8_0530;
    // vehicle, a pointer to where the script array's address goes
    GET_MOD_ITEMS_ON_VEHICLE = 0xA94B_764B_C661_FD57, 0x04A8_44F0;
    // vehicle, part, 0; takes the place of what is in its slot
    ADD_MOD_ITEM_TO_VEHICLE = 0xF8D9_720A_B963_3C40, 0x04A7_E390;
    // vehicle, part
    REMOVE_MOD_ITEM_FROM_VEHICLE = 0xBAF4_5734_DD93_7C4E, 0x04A8_CF40;
    // vehicle; float
    GET_VEHICLE_DIRT_LEVEL = 0x08DE_C777_10F8_6AAA, 0x04A8_63A0;
    // vehicle, float
    SET_VEHICLE_DIRT_LEVEL = 0x116E_A2F5_8A73_CB9F, 0x04A9_2AA0;
    // effects: the asset's name (none back)
    USE_PARTICLE_FX_ASSET = 0x3DCB_22ED_5EF2_4F80, 0x03C1_8490;
    // effect, entity, offset, turn, size, four switches, 0; a number back, above 0 when it started
    _START_PTFX_LOOPED_ON_ENTITY = 0x5841_BD56_08DD_AE5F, 0x03C1_6FD0;
    // number, size
    SET_PARTICLE_FX_LOOPED_SCALE = 0x672F_6C48_E561_E3F2, 0x03C1_82B0;
    // number, 0
    STOP_PARTICLE_FX_LOOPED = 0xF774_ECC4_DD68_F0C5, 0x03C1_7540;
    DOES_PARTICLE_FX_LOOPED_EXIST = 0x9E17_70D5_622A_500A, 0x03C0_7810;
    // effect, the one to use in its place; and back
    SET_PARTICLE_FX_OVERRIDE = 0x6163_816A_418E_E5E9, 0x03C1_5A00;
    RESET_PARTICLE_FX_OVERRIDE = 0x0818_D210_D8B4_C254, 0x03C1_1E80;
    // from, to, what to hit (1: the map), an entity to leave out, 4; a number back
    START_EXPENSIVE_SYNCHRONOUS_SHAPE_TEST_LOS_PROBE = 0x5CE1_AA79_C886_F927, 0x0446_2E00;
    // that number, then five places to write to: hit or not, where, the slope, the ground's name (hash), the entity; 2 when done
    GET_SHAPE_TEST_RESULT_INCLUDING_MATERIAL = 0xCB8B_C037_6085_ADD5, 0x0445_F320;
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

/// A vector as an argument: x and y share a cell, z has the next (as the game hands them out: [`vec3`]).
pub fn cells(v: [f32; 3]) -> [u64; 2] {
    [u64::from(v[0].to_bits()) | u64::from(v[1].to_bits()) << 32, u64::from(v[2].to_bits())]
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
