//! Finding the game in memory and its script natives, without any layer's help.
//!
//! A compatibility layer maps the game itself (it is not a module Windows loaded), so the image is found by walking
//! the address space for a PE header whose build stamp and size are the game's. The natives are found where the
//! table below says, and only used when the code there holds the native's own id (the reading of that id is from
//! jaxe-coop's `table.rs`, GPL-3.0-or-later).

use windows_sys::Win32::System::Memory::{
    VirtualQuery, MEMORY_BASIC_INFORMATION, MEM_COMMIT, PAGE_GUARD, PAGE_NOACCESS,
};

/// GTA VI, Xbox Series build 1.0.2.1 (`game_scarlett_master.exe`).
pub const BUILD: &str = "1.0.2.1";
pub const TIMESTAMP: u32 = 0x6AF7_83D4;
pub const IMAGE_SIZE: u32 = 184_995_840;

/// Whether `len` bytes from `at` are committed and readable.
/// Copies `buf.len()` bytes from `at` into `buf`, or says it could not: memory the game freed or moved meanwhile is
/// an error here, never a crash (Windows' own copy between address spaces, pointed at this one). For reading game
/// memory over and over, where a block may go away between two reads.
pub fn safe_read(at: usize, buf: &mut [u8]) -> bool {
    use windows_sys::Win32::System::Diagnostics::Debug::ReadProcessMemory;
    use windows_sys::Win32::System::Threading::GetCurrentProcess;
    let mut got = 0usize;
    // SAFETY: our own buffer; the source is checked by the call itself, which fails rather than faults.
    let ok = unsafe { ReadProcessMemory(GetCurrentProcess(), at as *const _, buf.as_mut_ptr().cast(), buf.len(), &mut got) };
    ok != 0 && got == buf.len()
}

/// Writes `bytes` at `at`, or says it could not (the drive handling's steering lock): Windows' own copy, so
/// memory freed or made read-only meanwhile is an error, never a crash.
pub fn safe_write(at: usize, bytes: &[u8]) -> bool {
    use windows_sys::Win32::System::Diagnostics::Debug::WriteProcessMemory;
    use windows_sys::Win32::System::Threading::GetCurrentProcess;
    let mut put = 0usize;
    // SAFETY: our own bytes; the destination is checked by the call itself, which fails rather than faults.
    let ok = unsafe { WriteProcessMemory(GetCurrentProcess(), at as *const _, bytes.as_ptr().cast(), bytes.len(), &mut put) };
    ok != 0 && put == bytes.len()
}

pub fn readable(at: usize, len: usize) -> bool {
    let mut left = len;
    let mut p = at;
    while left > 0 {
        // SAFETY: a query of our own address space into a struct of ours.
        let mut info: MEMORY_BASIC_INFORMATION = unsafe { std::mem::zeroed() };
        let n = unsafe { VirtualQuery(p as *const _, &mut info, std::mem::size_of::<MEMORY_BASIC_INFORMATION>()) };
        // readable: READONLY, READWRITE, WRITECOPY and the EXECUTE_ variants of those (not NOACCESS, not EXECUTE alone)
        let readable = info.Protect & 0xEE != 0;
        if n == 0 || info.State != MEM_COMMIT || info.Protect & (PAGE_NOACCESS | PAGE_GUARD) != 0 || !readable {
            return false;
        }
        let end = info.BaseAddress as usize + info.RegionSize;
        if end <= p {
            return false;
        }
        let here = (end - p).min(left);
        left -= here;
        p += here;
    }
    true
}

/// Reads `len` bytes at `at` if they are readable (through [`safe_read`]: memory freed between a check and the copy
/// cannot crash the game).
pub fn read(at: usize, len: usize) -> Option<Vec<u8>> {
    let mut v = vec![0u8; len];
    safe_read(at, &mut v).then_some(v)
}

fn u16_at(b: &[u8], off: usize) -> Option<u16> {
    Some(u16::from_le_bytes(b.get(off..off + 2)?.try_into().ok()?))
}
fn u32_at(b: &[u8], off: usize) -> Option<u32> {
    Some(u32::from_le_bytes(b.get(off..off + 4)?.try_into().ok()?))
}

/// The build stamp and image size of a PE header (the first 4 KiB of an image), if it is one.
pub fn pe_identity(head: &[u8]) -> Option<(u32, u32)> {
    if head.get(0..2)? != b"MZ" {
        return None;
    }
    let pe = u32_at(head, 0x3C)? as usize;
    if head.get(pe..pe + 4)? != b"PE\0\0" {
        return None;
    }
    let stamp = u32_at(head, pe + 8)?;
    let optional = pe + 24;
    if u16_at(head, optional)? != 0x20B {
        return None; // not PE32+
    }
    let size = u32_at(head, optional + 56)?;
    Some((stamp, size))
}

static BASE: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

/// The game's base address once found (0 before).
pub fn base() -> usize {
    BASE.load(std::sync::atomic::Ordering::Relaxed)
}

/// The loader's own word on where the game is (`wingvin`).
pub fn set_base(base: usize) {
    BASE.store(base, std::sync::atomic::Ordering::Relaxed);
}

/// Whether `p` points into the game's image (a vtable, say).
pub fn in_game(p: u64) -> bool {
    let base = BASE.load(std::sync::atomic::Ordering::Relaxed) as u64;
    base != 0 && p >= base && p < base + u64::from(IMAGE_SIZE)
}

/// The game's base address, by walking the address space for its header.
pub fn find_game() -> Option<usize> {
    let mut p: usize = 0x1_0000;
    let limit: usize = 0x7FFF_FFFF_0000;
    while p < limit {
        // SAFETY: as in `readable`.
        let mut info: MEMORY_BASIC_INFORMATION = unsafe { std::mem::zeroed() };
        let n = unsafe { VirtualQuery(p as *const _, &mut info, std::mem::size_of::<MEMORY_BASIC_INFORMATION>()) };
        if n == 0 {
            break;
        }
        let base = info.BaseAddress as usize;
        let next = base.saturating_add(info.RegionSize);
        if base == info.AllocationBase as usize && info.State == MEM_COMMIT && info.RegionSize >= 0x1000 {
            if let Some(head) = read(base, 0x1000) {
                if pe_identity(&head) == Some((TIMESTAMP, IMAGE_SIZE)) {
                    BASE.store(base, std::sync::atomic::Ordering::Relaxed);
                    return Some(base);
                }
            }
        }
        if next <= p {
            break;
        }
        p = next;
    }
    None
}

/// The id a native handler holds: its first instructions compare the context's argument count and branch to a cold
/// path that loads the id with `mov r64, imm64` (from jaxe-coop's `native_id_at`).
pub fn native_id_at(addr: usize) -> Option<u64> {
    let head = read(addr, 0x50)?;
    let cmp = head.windows(4).position(|w| w == [0x83, 0x79, 0x10, 0x00])?;
    let mut target = None;
    for k in cmp + 4..(cmp + 16).min(head.len().saturating_sub(6)) {
        if head[k] == 0x78 {
            target = Some(addr as i64 + k as i64 + 2 + i64::from(head[k + 1] as i8));
            break;
        }
        if head[k] == 0x0F && head[k + 1] == 0x88 {
            let rel = i32::from_le_bytes([head[k + 2], head[k + 3], head[k + 4], head[k + 5]]);
            target = Some(addr as i64 + k as i64 + 6 + i64::from(rel));
            break;
        }
    }
    let cold = read(usize::try_from(target?).ok()?, 24)?;
    (0..14).find_map(|k| {
        let mov = matches!(cold[k], 0x48 | 0x49) && (0xB8..=0xBF).contains(&cold[k + 1]);
        mov.then(|| u64::from_le_bytes(cold[k + 2..k + 10].try_into().unwrap_or([0; 8])))
    })
}

/// For the mod's own heavy threads (the car map's searches and the wheel map): Windows' background mode, which lowers the thread's CPU, memory
/// and disk priority, so the game always comes first, even on a CPU with few cores.
pub fn background_thread() {
    use windows_sys::Win32::System::Threading::{GetCurrentThread, SetThreadPriority, THREAD_MODE_BACKGROUND_BEGIN};
    // SAFETY: the current thread's own pseudo-handle, a documented priority value.
    unsafe {
        SetThreadPriority(GetCurrentThread(), THREAD_MODE_BACKGROUND_BEGIN);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Windows' two calls behind `safe_read`, for running the tests that read memory on another system: a plain copy.
    #[cfg(not(windows))]
    mod elsewhere {
        #[no_mangle]
        unsafe extern "system" fn ReadProcessMemory(_: *mut core::ffi::c_void, from: *const u8, to: *mut u8, len: usize, got: *mut usize) -> i32 {
            // SAFETY: a test's own memory on both sides.
            unsafe {
                std::ptr::copy_nonoverlapping(from, to, len);
                *got = len;
            }
            1
        }
        #[no_mangle]
        extern "system" fn GetCurrentProcess() -> *mut core::ffi::c_void {
            std::ptr::null_mut()
        }
    }

    #[test]
    fn a_pe32_plus_header_gives_its_stamp_and_size() {
        let mut h = vec![0u8; 0x400];
        h[0..2].copy_from_slice(b"MZ");
        h[0x3C..0x40].copy_from_slice(&0x80u32.to_le_bytes());
        h[0x80..0x84].copy_from_slice(b"PE\0\0");
        h[0x88..0x8C].copy_from_slice(&TIMESTAMP.to_le_bytes());
        h[0x98..0x9A].copy_from_slice(&0x20Bu16.to_le_bytes());
        h[0x98 + 56..0x98 + 60].copy_from_slice(&IMAGE_SIZE.to_le_bytes());
        assert_eq!(pe_identity(&h), Some((TIMESTAMP, IMAGE_SIZE)));
        h[0x98] = 0x0B;
        h[0x99] = 0x01; // PE32
        assert_eq!(pe_identity(&h), None);
        assert_eq!(pe_identity(b"not a header"), None);
    }
}
