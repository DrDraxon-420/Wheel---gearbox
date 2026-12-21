//! The car camera follows the car again while the wheel drives (0.27.16). With the wheel no longer a pretend
//! controller (0.27.0) the game counts the player as on keyboard and mouse, and in that mode its follow camera does
//! not swing back behind the car. The camera calls its auto-center update at one place with a flag; with the flag 0
//! the update springs the camera back behind the vehicle (FiveNine's truekeys, `crates/controls/src/camera.rs`: the
//! call site, the function and its first bytes, for the same build). While the wheel drives and the mouse has not
//! looked around for 1.5 s, the flag goes in as 0; otherwise the call is the game's own.

use std::sync::atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering::Relaxed};

use super::hook::{self, Prepared};

const AUTO_CENTER_CALL: usize = 0x007C_5EE1;
const AUTO_CENTER: usize = 0x00B6_9900;
/// push rsi/rdi/rbx; sub rsp,0x20; mov rax,[rcx+0xD8]
const AUTO_CENTER_HEAD: [u8; 14] = [0x56, 0x57, 0x53, 0x48, 0x83, 0xEC, 0x20, 0x48, 0x8B, 0x81, 0xD8, 0x00, 0x00, 0x00];
/// After the mouse last looked around, the camera stays where it was left this long.
const MOUSE_IDLE_MS: u64 = 1500;

static BASE: AtomicUsize = AtomicUsize::new(0);
/// Where the call went before ours: the game's function, or another mod's hook on it (0.27.18: jaxe has one), which
/// still gets every call the mod does not make follow.
static CHAIN: AtomicUsize = AtomicUsize::new(0);
/// The device thread: the wheel drives a car now.
pub static WHEEL_DRIVING: AtomicBool = AtomicBool::new(false);
/// Updates that followed because of this (for the log).
pub static FOLLOWED: AtomicU32 = AtomicU32::new(0);
/// Every call while the wheel drove, and those with the hold flag set (for the log: does the game call it at all).
pub static CALLS: AtomicU32 = AtomicU32::new(0);
pub static HELD: AtomicU32 = AtomicU32::new(0);

unsafe extern "system" fn auto_center(ac: usize, flag: u32) -> u64 {
    // SAFETY: the stock function the redirected call was going to.
    let orig: unsafe extern "system" fn(usize, u32) -> u64 = unsafe { std::mem::transmute(BASE.load(Relaxed) + AUTO_CENTER) };
    let look_ago = super::tick::now_ms().saturating_sub(super::actions::real_look_at());
    let driving = WHEEL_DRIVING.load(Relaxed);
    if driving {
        CALLS.fetch_add(1, Relaxed);
        if flag & 0xFF != 0 {
            HELD.fetch_add(1, Relaxed);
        }
    }
    // 0.27.19: the game asks to follow (flag 0) on its own; it was jaxe's hook after it that kept the camera where the
    // mouse left it. While the wheel drives and the mouse rests, the call goes to the game's function, past jaxe's.
    let follow = driving && look_ago > MOUSE_IDLE_MS;
    if follow {
        FOLLOWED.fetch_add(1, Relaxed);
    }
    if follow {
        // SAFETY: the game's own function with its flag cleared (the follow), past any other mod's hook.
        return unsafe { orig(ac, flag & !0xFF) };
    }
    // SAFETY: the call as it was before ours (the game's, or the other mod's hook, same convention).
    let chain: unsafe extern "system" fn(usize, u32) -> u64 = unsafe { std::mem::transmute(CHAIN.load(Relaxed)) };
    unsafe { chain(ac, flag) }
}

/// The hook, ready for [`hook::commit`], if the function is the supported build's.
///
/// # Safety
/// `base` is the mapped game image.
pub unsafe fn prepare(base: usize) -> Result<Prepared, String> {
    BASE.store(base, Relaxed);
    // SAFETY: inside the mapped game image's code.
    let have = unsafe { std::slice::from_raw_parts((base + AUTO_CENTER) as *const u8, AUTO_CENTER_HEAD.len()) };
    if have != AUTO_CENTER_HEAD {
        return Err("the auto-center update is not the supported build's".into());
    }
    // another mod's hook on the call (0.27.18: jaxe's): it is kept for every call the mod does not make follow
    // SAFETY: the game's code; a call rel32 is checked for first.
    let Some(target) = (unsafe { hook::call_target(base + AUTO_CENTER_CALL) }) else {
        return Err("the auto-center call is not a call".into());
    };
    CHAIN.store(target, Relaxed);
    if target != base + AUTO_CENTER {
        super::log::line(format!("car camera: another mod hooks the auto-center call (to {target:#x}); it keeps it except while the wheel drives with the mouse resting"));
    }
    // SAFETY: the call site, checked as a call to `target` just now.
    unsafe { hook::prepare_redirect(base + AUTO_CENTER_CALL, 0xE8, target, &[], auto_center as *const () as usize) }.map_err(|e| e.to_string())
}
