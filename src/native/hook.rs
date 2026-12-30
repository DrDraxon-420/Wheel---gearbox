//! Small hooks in the title's code (from Manual 6's copy of VIctory's
//! `victory-loader/src/callhook.rs`, GPL-3.0-or-later), with one addition for a
//! mod that loads while the game already runs: [`prepare_entry`] and [`commit`]
//! write the jumps with every other thread of the process suspended, and only
//! once none of them is inside the bytes being replaced.
//!
//! A `call rel32`
//! redirected to a thunk (call-site redirect), or a function entry turned into a
//! jump to one (entry hook). Generated code on a page within `rel32` reach of the
//! image, the title's bytes rewritten while no title code runs, after checking them.
//!
//! The thunk saves every volatile register, the flags and xmm0-5, calls a
//! routine of ours with a pointer to the saved general registers
//! ([`Regs`]), restores everything, runs the bytes it replaced (an entry
//! hook's prologue; nothing for a call site) and jumps on to the original
//! code: the title sees the same registers, flags and stack as without it.
//! The routine runs on a 16-byte aligned stack with its shadow space.
//!
//! A routine may replace [`Regs::ret`] (the return address of the call
//! being made) with an [`after_stub`]: the function then returns there,
//! the stub calls a second routine with the function's `rax` and a slot to
//! put the real return address in, and returns there with `rax` and xmm0
//! as the function left them.

use std::sync::atomic::{AtomicUsize, Ordering};

use anyhow::{Result, bail};
use windows_sys::Win32::System::Diagnostics::Debug::FlushInstructionCache;
use windows_sys::Win32::System::Memory::{MEM_COMMIT, MEM_RESERVE, PAGE_EXECUTE_READ, PAGE_EXECUTE_READWRITE, PAGE_READWRITE, VirtualAlloc, VirtualProtect};
use windows_sys::Win32::Foundation::{CloseHandle, HANDLE, INVALID_HANDLE_VALUE};
use windows_sys::Win32::System::Diagnostics::Debug::{CONTEXT, GetThreadContext};
use windows_sys::Win32::System::Diagnostics::ToolHelp::{CreateToolhelp32Snapshot, TH32CS_SNAPTHREAD, THREADENTRY32, Thread32First, Thread32Next};
use windows_sys::Win32::System::LibraryLoader::{GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS, GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT, GetModuleFileNameW, GetModuleHandleExW};
use windows_sys::Win32::System::Threading::{GetCurrentProcess, GetCurrentProcessId, GetCurrentThreadId, OpenThread, ResumeThread, SuspendThread, THREAD_GET_CONTEXT, THREAD_SUSPEND_RESUME};

/// The general registers as the thunk saved them, lowest address first;
/// `ret` is the return address on the stack (writable: see the module).
#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct Regs {
    pub r11: u64,
    pub r10: u64,
    pub r9: u64,
    pub r8: u64,
    pub rdx: u64,
    pub rcx: u64,
    pub rax: u64,
    pub flags: u64,
    pub ret: u64,
}

/// Called before the hooked code, with the saved registers.
pub type Before = unsafe extern "C" fn(*mut Regs);
/// Called when a function whose return an [`after_stub`] took returns:
/// its `rax`, and the slot to write the real return address into.
pub type After = unsafe extern "C" fn(u64, *mut u64);

/// The low 32-bit float of xmm`n` (0 to 5) as the [`before_thunk`] saved
/// it for the hooked code: the thunk stores xmm0-5 at `rsp+0x20+0x10*n`
/// and hands the routine `rsp+0x88`, so xmm`n` sits at `regs-0x68+0x10*n`.
/// A float argument of the hooked function (the Windows x64 convention puts
/// the first four in xmm0-3).
///
/// # Safety
/// `regs` is the pointer a [`Before`] routine was given, during that call.
pub unsafe fn saved_xmm_f32(regs: *const Regs, n: usize) -> f32 {
    assert!(n < 6, "the thunk saves xmm0-5 only");
    // SAFETY: the caller's promise: the thunk's save area below `regs`.
    unsafe { ((regs as *const u8).sub(0x68).add(0x10 * n) as *const f32).read_unaligned() }
}

/// Puts `value` in the low 32 bits of xmm`n` (0 to 5) for the hooked code: the thunk loads the registers from the
/// save area [`saved_xmm_f32`] reads when the routine returns. The rest of the register stays as it was.
///
/// # Safety
/// `regs` is the pointer a [`Before`] routine was given, during that call.
pub unsafe fn set_saved_xmm_f32(regs: *mut Regs, n: usize, value: f32) {
    assert!(n < 6, "the thunk saves xmm0-5 only");
    // SAFETY: the caller's promise: the thunk's save area below `regs`.
    unsafe { ((regs as *mut u8).sub(0x68).add(0x10 * n) as *mut f32).write_unaligned(value) }
}

/// Argument `n` (5 and up) of the hooked function, a u32 the caller left on the stack: at entry the return address is
/// at rsp, the 32 bytes of shadow space above it, then the fifth argument at rsp+0x28.
///
/// # Safety
/// `regs` is the pointer a [`Before`] routine was given at a function's entry, during that call, and the function has
/// that many arguments.
pub unsafe fn stack_arg_u32(regs: *const Regs, n: usize) -> u32 {
    assert!(n >= 5, "the first four arguments are in registers");
    // SAFETY: the caller's promise; `ret` is the slot at the function's entry rsp.
    unsafe { ((&raw const (*regs).ret as *const u8).add(8 * n) as *const u32).read_unaligned() }
}

/// Whether `code` (5 bytes at address `site`) is `call target`.
pub fn is_call_to(code: &[u8], site: usize, target: usize) -> bool {
    code.len() >= 5
        && code[0] == 0xE8
        && (site as i64 + 5 + i64::from(i32::from_le_bytes([code[1], code[2], code[3], code[4]]))) as usize == target
}

/// Like [`Before`], for a call whose object the caller keeps in rsi: that is the second argument.
pub type BeforeWithRsi = unsafe extern "C" fn(*mut Regs, u64);

/// The thunk: saves, calls `before`, restores, runs `replaced`, jumps to
/// `resume`. Position independent.
fn before_thunk(before: usize, replaced: &[u8], resume: usize) -> Vec<u8> {
    before_thunk_with(before, &[], replaced, resume)
}

/// [`before_thunk`] with `more` run right before the call (it sets up further arguments).
fn before_thunk_with(before: usize, more: &[u8], replaced: &[u8], resume: usize) -> Vec<u8> {
    let mut c = vec![0x9C, 0x50, 0x51, 0x52, 0x41, 0x50, 0x41, 0x51, 0x41, 0x52, 0x41, 0x53];
    c.extend([0x48, 0x81, 0xEC, 0x88, 0, 0, 0]); // sub rsp, 0x88
    for x in 0..6u8 {
        c.extend([0xF3, 0x0F, 0x7F, 0x44 | x << 3, 0x24, 0x20 + 0x10 * x]); // movdqu [rsp+..], xmmN
    }
    c.extend([0x48, 0x8D, 0x8C, 0x24, 0x88, 0, 0, 0]); // lea rcx, [rsp+0x88]: the saved registers
    c.extend(more);
    c.extend([0x48, 0xB8]);
    c.extend((before as u64).to_le_bytes()); // mov rax, before
    c.extend([0xFF, 0xD0]); // call rax
    for x in 0..6u8 {
        c.extend([0xF3, 0x0F, 0x6F, 0x44 | x << 3, 0x24, 0x20 + 0x10 * x]); // movdqu xmmN, [rsp+..]
    }
    c.extend([0x48, 0x81, 0xC4, 0x88, 0, 0, 0]); // add rsp, 0x88
    c.extend([0x41, 0x5B, 0x41, 0x5A, 0x41, 0x59, 0x41, 0x58, 0x5A, 0x59, 0x58, 0x9D]);
    c.extend(replaced);
    c.extend([0xFF, 0x25, 0, 0, 0, 0]); // jmp [rip]
    c.extend((resume as u64).to_le_bytes());
    c
}

/// The stub a function returns to when a [`Before`] routine took its
/// return ([`after_stub`]).
fn after_code(after: usize) -> Vec<u8> {
    let mut c = vec![0x48, 0x83, 0xEC, 0x08, 0x50, 0x48, 0x83, 0xEC, 0x30]; // sub rsp,8; push rax; sub rsp,0x30
    c.extend([0xF3, 0x0F, 0x7F, 0x44, 0x24, 0x20]); // movdqu [rsp+0x20], xmm0
    c.extend([0x48, 0x89, 0xC1, 0x48, 0x8D, 0x54, 0x24, 0x38]); // mov rcx, rax; lea rdx, [rsp+0x38]
    c.extend([0x48, 0xB8]);
    c.extend((after as u64).to_le_bytes());
    c.extend([0xFF, 0xD0]); // call rax
    c.extend([0xF3, 0x0F, 0x6F, 0x44, 0x24, 0x20]); // movdqu xmm0, [rsp+0x20]
    c.extend([0x48, 0x83, 0xC4, 0x30, 0x58, 0xC3]); // add rsp,0x30; pop rax; ret
    c
}

const PAGE: usize = 4096;
/// How far a page may lie from the code that jumps into it: `rel32`'s 2 GiB, less room for both ends.
const REACH: usize = (1 << 31) - 0x2_0000;

/// Pages kept for thunks before the game had a chance to take everything around itself (see [`super::wingvin`]).
struct Kept {
    next: usize,
    end: usize,
    used: usize,
}

static KEPT: std::sync::Mutex<Kept> = std::sync::Mutex::new(Kept { next: 0, end: 0, used: 0 });

impl Kept {
    /// The next page, if there is one and code at `base` can jump into it.
    fn take(&mut self, base: usize) -> Option<usize> {
        let page = self.next;
        if page + PAGE > self.end || page.abs_diff(base) > REACH {
            return None;
        }
        self.next += PAGE;
        self.used += 1;
        Some(page)
    }
}

/// Thunks go into the writable pages of `at..at + len` first from now on. They are the mod's for good.
pub fn keep(at: usize, len: usize) {
    *KEPT.lock().unwrap_or_else(|e| e.into_inner()) = Kept { next: at, end: at + len, used: 0 };
}

/// How many of the kept pages are used, and how many are left.
pub fn kept() -> (usize, usize) {
    let k = KEPT.lock().unwrap_or_else(|e| e.into_inner());
    (k.used, (k.end - k.next) / PAGE)
}

/// `len` writable bytes in one piece within reach of all of `image`, from Windows itself. Leaked.
pub fn block_beside(image: std::ops::Range<usize>, len: usize) -> Option<usize> {
    const GRANULE: usize = 0x1_0000;
    let below = (1..=REACH / GRANULE).filter_map(|k| (image.start & !(GRANULE - 1)).checked_sub(len.next_multiple_of(GRANULE) + (k - 1) * GRANULE));
    let above = (0..REACH / GRANULE).map(|k| image.end.next_multiple_of(GRANULE) + k * GRANULE);
    below.take_while(|p| image.end - p <= REACH).chain(above.take_while(|p| p + len - image.start <= REACH)).find_map(|hint| {
        // SAFETY: a fresh allocation at a free address, or null.
        let p = unsafe { VirtualAlloc(hint as *const core::ffi::c_void, len, MEM_COMMIT | MEM_RESERVE, PAGE_READWRITE) };
        (!p.is_null()).then_some(p as usize)
    })
}

/// One writable page within `rel32` reach of `base`: a kept one, or else one from Windows (64 KiB steps, nearest
/// first). Leaked: title code jumps into it for the life of the process.
fn near(base: usize) -> Result<*mut u8> {
    if let Some(page) = KEPT.lock().unwrap_or_else(|e| e.into_inner()).take(base) {
        return Ok(page as *mut u8);
    }
    const GRANULE: usize = 0x1_0000;
    let above = base.next_multiple_of(GRANULE);
    for k in 0..REACH / GRANULE {
        for hint in [base.checked_sub((k + 1) * GRANULE), Some(above + k * GRANULE)] {
            let Some(hint) = hint else { continue };
            // SAFETY: a fresh allocation at a free address, or null.
            let p = unsafe { VirtualAlloc(hint as *const core::ffi::c_void, PAGE, MEM_COMMIT | MEM_RESERVE, PAGE_READWRITE) };
            if !p.is_null() {
                return Ok(p.cast());
            }
        }
    }
    bail!("no free page near the image for hook thunks")
}

/// Our code on a fresh page near `near_to`, made executable.
fn place(near_to: usize, code: &[u8]) -> Result<usize> {
    if code.len() > PAGE {
        bail!("hook thunk too large");
    }
    let page = near(near_to)?;
    // SAFETY: a fresh writable page of ours, 4096 bytes.
    unsafe { std::ptr::copy_nonoverlapping(code.as_ptr(), page, code.len()) };
    // A page from WingVIn is on its books, so it is told; any other page it does not know, and says no.
    if super::wingvin::seal(page as usize, PAGE) {
        return Ok(page as usize);
    }
    let mut old = 0;
    // SAFETY: our page.
    if unsafe { VirtualProtect(page as _, PAGE, PAGE_EXECUTE_READ, &mut old) } == 0 {
        bail!("VirtualProtect(hook thunk) failed: {}", std::io::Error::last_os_error());
    }
    Ok(page as usize)
}

/// Writes `bytes` over the code at `at`.
///
/// # Safety
/// `at..at + bytes.len()` is mapped code no thread is running.
unsafe fn write_code(at: usize, bytes: &[u8]) -> Result<()> {
    let mut old = 0;
    // SAFETY: the caller's range.
    if unsafe { VirtualProtect(at as _, bytes.len(), PAGE_EXECUTE_READWRITE, &mut old) } == 0 {
        bail!("VirtualProtect(code) failed: {}", std::io::Error::last_os_error());
    }
    // SAFETY: writable now; see the caller's promise.
    unsafe {
        std::ptr::copy_nonoverlapping(bytes.as_ptr(), at as *mut u8, bytes.len());
        VirtualProtect(at as _, bytes.len(), old, &mut old);
        FlushInstructionCache(GetCurrentProcess(), at as _, bytes.len());
    }
    Ok(())
}

fn rel32(from_end: usize, to: usize) -> Result<[u8; 4]> {
    let rel = to as i64 - from_end as i64;
    match i32::try_from(rel) {
        Ok(r) => Ok(r.to_le_bytes()),
        Err(_) => bail!("hook thunk out of rel32 reach"),
    }
}

/// Turns the function entry at `entry`, whose first bytes must be
/// `prologue` (whole instructions, position independent, at least 5
/// bytes), into a jump to a thunk that runs `before`, then the prologue,
/// then the function from `entry + prologue.len()`. Refuses (and changes
/// nothing) if the bytes differ.
///
/// # Safety
/// `entry` is mapped title code that no thread runs yet, and no code jumps
/// into the middle of the prologue.
#[cfg(test)]
pub unsafe fn hook_entry(entry: usize, prologue: &[u8], before: Before) -> Result<()> {
    if prologue.len() < 5 {
        bail!("a prologue of {} bytes has no room for a jump", prologue.len());
    }
    // SAFETY: the caller's mapped code.
    let found = unsafe { std::slice::from_raw_parts(entry as *const u8, prologue.len()) };
    if found != prologue {
        bail!("bytes at {entry:#x} are {found:02x?}, expected {prologue:02x?}");
    }
    let thunk = place(entry, &before_thunk(before as usize, prologue, entry + prologue.len()))?;
    let mut jump = vec![0xE9];
    jump.extend(rel32(entry + 5, thunk)?);
    jump.resize(prologue.len(), 0x90);
    // SAFETY: the caller's promise.
    unsafe { write_code(entry, &jump) }
}

/// Where a jump at `at` goes, if `code` (its first bytes) is one: `jmp rel32`, or `jmp [rip]` with the address after
/// it. The two forms hook libraries put at a function's start.
pub fn jump_target(code: &[u8], at: usize) -> Option<usize> {
    match code {
        [0xE9, a, b, c, d, ..] => Some((at as i64 + 5 + i64::from(i32::from_le_bytes([*a, *b, *c, *d]))) as usize),
        [0xFF, 0x25, 0, 0, 0, 0, rest @ ..] if rest.len() >= 8 => Some(u64::from_le_bytes(rest[..8].try_into().ok()?) as usize),
        _ => None,
    }
}

/// The file name of the module `addr` lies in, for the log: whose hook it is. `None` for code outside every module
/// (a page another mod allocated for its hook).
pub fn owner(addr: usize) -> Option<String> {
    let mut module = std::ptr::null_mut();
    // SAFETY: a lookup by address; the reference count is left alone.
    let found = unsafe {
        GetModuleHandleExW(GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS | GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT, addr as *const u16, &mut module)
    };
    if found == 0 {
        return None;
    }
    let mut buf = [0u16; 512];
    // SAFETY: a module handle from the lookup above; our buffer.
    let n = unsafe { GetModuleFileNameW(module, buf.as_mut_ptr(), buf.len() as u32) } as usize;
    let path = String::from_utf16_lossy(&buf[..n.min(buf.len())]);
    Some(path.rsplit(['\\', '/']).next().unwrap_or(&path).to_string())
}

/// Who changed the code at `at`, in words for the log: the module a jump or call there leads into, or that it is
/// unclear.
pub fn culprit(found: &[u8], at: usize) -> String {
    let target = jump_target(found, at).or_else(|| (found.len() >= 5 && found[0] == 0xE8).then(|| (at as i64 + 5 + i64::from(i32::from_le_bytes([found[1], found[2], found[3], found[4]]))) as usize));
    match target {
        Some(t) => match owner(t) {
            Some(m) => format!("another mod hooks it ({m}, at {t:#x})"),
            None => format!("another mod hooks it (to {t:#x}, a page outside any module; not sure which mod)"),
        },
        None => "not sure why: another mod, or a different game build".to_string(),
    }
}

/// A hook ready to be written: the bytes for `at` (its thunk already placed).
pub struct Prepared {
    pub at: usize,
    pub bytes: Vec<u8>,
}

/// Checks that the function entry at `entry` has `prologue` as its first bytes (whole instructions, position independent,
/// at least 5 bytes) and places a thunk that runs `before`, then the prologue, then the rest; [`commit`] writes the jump.
///
/// # Safety
/// `entry` is mapped title code whose first bytes are a whole-instruction `prologue`.
pub unsafe fn prepare_entry(entry: usize, prologue: &[u8], before: Before) -> Result<Prepared> {
    if prologue.len() < 5 {
        bail!("a prologue of {} bytes has no room for a jump", prologue.len());
    }
    // SAFETY: the caller's mapped code.
    let found = unsafe { std::slice::from_raw_parts(entry as *const u8, prologue.len().max(14)) };
    if &found[..prologue.len()] != prologue {
        bail!("{}; bytes at {entry:#x} are {:02x?}, expected {prologue:02x?}", culprit(found, entry), &found[..prologue.len()]);
    }
    let thunk = place(entry, &before_thunk(before as usize, prologue, entry + prologue.len()))?;
    let mut jump = vec![0xE9];
    jump.extend(rel32(entry + 5, thunk)?);
    jump.resize(prologue.len(), 0x90);
    Ok(Prepared { at: entry, bytes: jump })
}

/// [`prepare_entry`] for a hook that only reads: when another mod already jumps away at `entry`, ours goes in front
/// and hands every call on to that mod's code, so both run and nothing of the game's changes. The second value is
/// that mod's code, when there is one.
///
/// # Safety
/// As [`prepare_entry`]; `before` changes nothing the function or the other mod sees.
pub unsafe fn prepare_entry_chained(entry: usize, prologue: &[u8], before: Before) -> Result<(Prepared, Option<usize>)> {
    // SAFETY: the caller's mapped code.
    let found = unsafe { std::slice::from_raw_parts(entry as *const u8, prologue.len().max(14)) };
    if &found[..prologue.len()] == prologue {
        // SAFETY: the caller's promise.
        return unsafe { prepare_entry(entry, prologue, before) }.map(|p| (p, None));
    }
    let Some(theirs) = jump_target(found, entry) else {
        bail!("{}; bytes at {entry:#x} are {:02x?}, expected {prologue:02x?}", culprit(found, entry), &found[..prologue.len()]);
    };
    let thunk = place(entry, &before_thunk(before as usize, &[], theirs))?;
    let mut jump = vec![0xE9];
    jump.extend(rel32(entry + 5, thunk)?);
    Ok((Prepared { at: entry, bytes: jump }, Some(theirs)))
}

/// Like [`prepare_entry`] for a call site, but the call goes to `replacement` itself (not a before-thunk): the 5
/// bytes at `site` must be `opcode rel32` (0xE8 call, 0xE9 tail jump) to `original`. The stub runs `prefix` first
/// (e.g. `mov r9, rdi` to hand on a register the caller holds), then jumps to `replacement` (the actions
/// build; truekeys redirects the same sites this way). [`commit`] writes it. Refuses if the bytes differ, e.g. when
/// another mod already redirected the site.
///
/// # Safety
/// `site` is mapped title code; `replacement` has the hooked function's calling convention (plus what `prefix`
/// adds) and never unwinds.
pub unsafe fn prepare_redirect(site: usize, opcode: u8, original: usize, prefix: &[u8], replacement: usize) -> Result<Prepared> {
    // SAFETY: the caller's mapped code.
    let found = unsafe { std::slice::from_raw_parts(site as *const u8, 5) };
    let rel = i32::from_le_bytes([found[1], found[2], found[3], found[4]]);
    let target = (site as i64 + 5 + i64::from(rel)) as usize;
    if found[0] != opcode || target != original {
        bail!("{}; bytes at {site:#x} are {found:02x?}, not a {} to {original:#x}", culprit(found, site), if opcode == 0xE8 { "call" } else { "jump" });
    }
    let mut code = prefix.to_vec();
    code.extend([0xFF, 0x25, 0, 0, 0, 0]); // jmp [rip]
    code.extend((replacement as u64).to_le_bytes());
    let stub = place(site, &code)?;
    let mut bytes = vec![opcode];
    bytes.extend(rel32(site + 5, stub)?);
    Ok(Prepared { at: site, bytes })
}

/// Places a thunk that runs `before`, then `target`, for the `call target` at `site`; [`commit`] writes the call. Refuses if
/// the call at `site` does not go to `target`, e.g. when another mod already redirected it.
///
/// # Safety
/// `site` is mapped title code.
pub unsafe fn prepare_call(site: usize, target: usize, before: Before) -> Result<Prepared> {
    // SAFETY: the caller's promise.
    unsafe { prepare_call_to(site, target, &before_thunk(before as usize, &[], target)) }
}

/// [`prepare_call`] for a routine that also needs the caller's rsi.
///
/// # Safety
/// As [`prepare_call`].
pub unsafe fn prepare_call_with_rsi(site: usize, target: usize, before: BeforeWithRsi) -> Result<Prepared> {
    const MOV_RDX_RSI: [u8; 3] = [0x48, 0x89, 0xF2];
    // SAFETY: the caller's promise.
    unsafe { prepare_call_to(site, target, &before_thunk_with(before as usize, &MOV_RDX_RSI, &[], target)) }
}

unsafe fn prepare_call_to(site: usize, target: usize, thunk: &[u8]) -> Result<Prepared> {
    // SAFETY: the caller's mapped code.
    let found = unsafe { std::slice::from_raw_parts(site as *const u8, 5) };
    if !is_call_to(found, site, target) {
        bail!("{}; bytes at {site:#x} are {found:02x?}, not a call to {target:#x}", culprit(found, site));
    }
    let thunk = place(site, thunk)?;
    let mut call = vec![0xE8];
    call.extend(rel32(site + 5, thunk)?);
    Ok(Prepared { at: site, bytes: call })
}

/// Where the `call rel32` at `site` goes now, if it is one (another mod may have pointed it at its own code).
///
/// # Safety
/// `site` is mapped title code.
pub unsafe fn call_target(site: usize) -> Option<usize> {
    // SAFETY: the caller's mapped code.
    let found = unsafe { std::slice::from_raw_parts(site as *const u8, 5) };
    let rel = i32::from_le_bytes([found[1], found[2], found[3], found[4]]);
    (found[0] == 0xE8).then(|| (site as i64 + 5 + i64::from(rel)) as usize)
}

/// `mov r9, rdi` and `mov r9, rsi`: [`prepare_redirect`] prefixes.
pub const MOV_R9_RDI: [u8; 3] = [0x49, 0x89, 0xF9];
pub const MOV_R9_RSI: [u8; 3] = [0x49, 0x89, 0xF1];

/// The CONTEXT flag for the instruction pointer and stack (CONTEXT_AMD64 | CONTEXT_CONTROL).
const CONTEXT_CONTROL_AMD64: u32 = 0x0010_0001;

/// Writes every prepared hook while all other threads of the process are suspended, retrying until none of them
/// stands inside bytes being replaced. Nothing here allocates while threads are suspended (one of them may hold the
/// heap's lock).
///
/// # Safety
/// Every `Prepared` came from [`prepare_entry`] on code that is still as it was then.
pub unsafe fn commit(hooks: &[Prepared]) -> Result<()> {
    // SAFETY: the caller's promise.
    if unsafe { super::wingvin::write(hooks) } {
        return Ok(());
    }
    let me = unsafe { GetCurrentThreadId() };
    let pid = unsafe { GetCurrentProcessId() };
    for _attempt in 0..100 {
        // The threads, collected before any is suspended.
        let mut handles: Vec<HANDLE> = Vec::with_capacity(256);
        // SAFETY: plain snapshot calls with our own struct.
        unsafe {
            let snap = CreateToolhelp32Snapshot(TH32CS_SNAPTHREAD, 0);
            if snap == INVALID_HANDLE_VALUE {
                bail!("could not list the process' threads: {}", std::io::Error::last_os_error());
            }
            let mut te: THREADENTRY32 = std::mem::zeroed();
            te.dwSize = std::mem::size_of::<THREADENTRY32>() as u32;
            let mut ok = Thread32First(snap, &mut te) != 0;
            while ok {
                if te.th32OwnerProcessID == pid && te.th32ThreadID != me {
                    let h = OpenThread(THREAD_SUSPEND_RESUME | THREAD_GET_CONTEXT, 0, te.th32ThreadID);
                    if !h.is_null() {
                        handles.push(h);
                    }
                }
                ok = Thread32Next(snap, &mut te) != 0;
            }
            CloseHandle(snap);
        }
        let mut suspended = [false; 1024];
        let n = handles.len().min(suspended.len());
        let mut inside = false;
        // SAFETY: handles we opened; every suspend is matched by a resume below.
        unsafe {
            for i in 0..n {
                suspended[i] = SuspendThread(handles[i]) != u32::MAX;
            }
            for i in 0..n {
                if !suspended[i] {
                    continue;
                }
                let mut ctx: CONTEXT = std::mem::zeroed();
                ctx.ContextFlags = CONTEXT_CONTROL_AMD64;
                if GetThreadContext(handles[i], &mut ctx) != 0 {
                    let rip = ctx.Rip as usize;
                    if hooks.iter().any(|h| rip > h.at && rip < h.at + h.bytes.len()) {
                        inside = true;
                    }
                }
            }
            if !inside {
                for h in hooks {
                    // no allocation in write_code
                    let _ = write_code(h.at, &h.bytes);
                }
            }
            for i in 0..n {
                if suspended[i] {
                    ResumeThread(handles[i]);
                }
            }
            for h in &handles {
                CloseHandle(*h);
            }
        }
        if !inside {
            return Ok(());
        }
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
    bail!("a game thread kept running inside the code to hook; nothing changed")
}

/// The address of a stub that calls `after` (see the module); one per
/// routine, made once.
pub fn after_stub(after: After) -> Result<usize> {
    static MADE: std::sync::Mutex<Vec<(usize, usize)>> = std::sync::Mutex::new(Vec::new());
    static NEAR: AtomicUsize = AtomicUsize::new(0);
    let mut made = MADE.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(&(_, stub)) = made.iter().find(|m| m.0 == after as usize) {
        return Ok(stub);
    }
    // Anywhere does: the stub is reached by a return, not a rel32.
    let near_to = match NEAR.load(Ordering::Relaxed) {
        0 => after as usize,
        n => n,
    };
    let stub = place(near_to, &after_code(after as usize))?;
    NEAR.store(stub, Ordering::Relaxed);
    made.push((after as usize, stub));
    Ok(stub)
}

#[cfg(test)]
mod portable_tests {
    use super::{jump_target, Kept, PAGE, REACH};

    /// 0.64.0 in WingVIn: "no free page near the image for hook thunks", as the game had taken everything around itself
    /// by its first frame. The pages are kept before that now, and handed out one by one.
    #[test]
    fn kept_pages_serve_the_hooks_when_nothing_near_the_game_is_free() {
        let game = 0x1_4000_0000usize;
        let at = 0xD000_0000usize;
        let mut kept = Kept { next: at, end: at + 2 * PAGE, used: 0 };
        assert_eq!(kept.take(at + REACH + 2 * PAGE), None, "too far for the jump: left for others");
        assert_eq!([kept.take(game), kept.take(game + 0xB00_0000), kept.take(game)], [Some(at), Some(at + PAGE), None]);
        assert_eq!(kept.used, 2);
        assert_eq!(Kept { next: 0, end: 0, used: 0 }.take(game), None, "every other loader: nothing kept");
    }

    #[test]
    fn hook_jumps_are_read_in_both_forms() {
        let at = 0x1_4000_1000usize;
        let mut rel = vec![0xE9];
        rel.extend(0x40i32.to_le_bytes());
        assert_eq!(jump_target(&rel, at), Some(at + 5 + 0x40));
        let mut abs = vec![0xFF, 0x25, 0, 0, 0, 0];
        abs.extend(0x7FF0_1234_5678u64.to_le_bytes());
        assert_eq!(jump_target(&abs, at), Some(0x7FF0_1234_5678));
        assert_eq!(jump_target(&[0x56, 0x57, 0x53, 0x48, 0x83, 0xEC, 0x30], at), None, "a plain prologue");
        assert_eq!(jump_target(&abs[..10], at), None, "cut short");
    }
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;
    use std::sync::Mutex;

    static SEEN: Mutex<Vec<Regs>> = Mutex::new(Vec::new());
    static RETURNED: Mutex<Vec<(u64, u64)>> = Mutex::new(Vec::new());
    static STUB: AtomicUsize = AtomicUsize::new(0);

    extern "C" fn target(a: u64, b: u64, c: u64, d: u64) -> u64 {
        a * 1000 + b * 100 + c * 10 + d
    }

    unsafe extern "C" fn record(regs: *mut Regs) {
        // SAFETY: the thunk's saved registers.
        let r = unsafe { *regs };
        SEEN.lock().unwrap().push(r);
    }

    thread_local! {
        static RETURNS: std::cell::RefCell<Vec<u64>> = const { std::cell::RefCell::new(Vec::new()) };
    }

    unsafe extern "C" fn take_return(regs: *mut Regs) {
        // SAFETY: the thunk's saved registers.
        let r = unsafe { &mut *regs };
        SEEN.lock().unwrap().push(*r);
        RETURNS.with(|s| s.borrow_mut().push(r.ret));
        r.ret = STUB.load(Ordering::Relaxed) as u64;
    }

    unsafe extern "C" fn returned(rax: u64, slot: *mut u64) {
        let ret = RETURNS.with(|s| s.borrow_mut().pop()).expect("a taken return");
        RETURNED.lock().unwrap().push((rax, ret));
        // SAFETY: the stub's slot.
        unsafe { *slot = ret };
    }

    /// Writable code of ours near `to`: `bytes` at its start.
    fn code_page(to: usize, bytes: &[u8]) -> usize {
        let page = near(to).unwrap();
        // SAFETY: our fresh page.
        unsafe { std::ptr::copy_nonoverlapping(bytes.as_ptr(), page, bytes.len()) };
        let mut old = 0;
        // SAFETY: our page.
        unsafe { VirtualProtect(page as _, 4096, PAGE_EXECUTE_READ, &mut old) };
        page as usize
    }

    #[test]
    fn a_call_is_recognised_by_its_bytes() {
        let site = 0x1_4000_1000usize;
        let target = 0x1_4000_1040usize;
        let mut code = vec![0xE8];
        code.extend(((target - site - 5) as i32).to_le_bytes());
        assert!(is_call_to(&code, site, target));
        assert!(!is_call_to(&code, site, target + 1));
        code[0] = 0xE9;
        assert!(!is_call_to(&code, site, target));
        assert!(!is_call_to(&code[..4], site, target));
    }

    #[test]
    fn a_redirected_call_runs_the_routine_then_the_target_with_the_same_registers() {
        let t = target as *const () as usize;
        // sub rsp,0x28; call target; add rsp,0x28; ret
        let mut code = vec![0x48, 0x83, 0xEC, 0x28, 0xE8, 0, 0, 0, 0, 0x48, 0x83, 0xC4, 0x28, 0xC3];
        let probe = near(t).unwrap() as usize;
        code[5..9].copy_from_slice(&rel32(probe + 9, t).unwrap());
        // SAFETY: our fresh page.
        unsafe { std::ptr::copy_nonoverlapping(code.as_ptr(), probe as *mut u8, code.len()) };
        let mut old = 0;
        // SAFETY: our page.
        unsafe { VirtualProtect(probe as _, 4096, PAGE_EXECUTE_READ, &mut old) };
        let site = probe + 4;
        let f: extern "C" fn(u64, u64, u64, u64) -> u64 = unsafe { std::mem::transmute(probe) };
        // Wrong target: refused, nothing changed.
        // SAFETY: our page, not running.
        assert!(unsafe { prepare_call(site, t + 1, record) }.is_err());
        // SAFETY: our page, not running.
        unsafe { commit(&[prepare_call(site, t, record).unwrap()]) }.unwrap();
        SEEN.lock().unwrap().clear();
        assert_eq!(f(1, 2, 3, 4), 1234);
        assert_eq!(f(5, 6, 7, 8), 5678);
        let seen = SEEN.lock().unwrap().clone();
        assert_eq!(seen.len(), 2);
        assert_eq!((seen[0].rcx, seen[0].rdx, seen[0].r8, seen[0].r9), (1, 2, 3, 4));
        assert_eq!(seen[0].ret as usize, site + 5);
        assert_eq!((seen[1].rcx, seen[1].r9), (5, 8));
    }

    #[test]
    fn an_entry_hook_sees_the_arguments_and_the_return() {
        // push rsi; push rdi; push rbx; sub rsp,0x20 | lea rax,[rcx+rdx] |
        // add rsp,0x20; pop rbx; pop rdi; pop rsi; ret
        let prologue = [0x56, 0x57, 0x53, 0x48, 0x83, 0xEC, 0x20];
        let mut code = prologue.to_vec();
        code.extend([0x48, 0x8D, 0x04, 0x11, 0x48, 0x83, 0xC4, 0x20, 0x5B, 0x5F, 0x5E, 0xC3]);
        let entry = code_page(record as *const () as usize, &code);
        STUB.store(after_stub(returned).unwrap(), Ordering::Relaxed);
        // SAFETY: our page, not running.
        assert!(unsafe { hook_entry(entry, &[0x55, 0x57, 0x53, 0x48, 0x83, 0xEC, 0x20], take_return) }.is_err());
        // SAFETY: as above: refused, so the bytes are as they were.
        assert_eq!(unsafe { std::slice::from_raw_parts(entry as *const u8, 7) }, &prologue);
        // SAFETY: our page, not running.
        unsafe { hook_entry(entry, &prologue, take_return) }.unwrap();
        let f: extern "C" fn(u64, u64) -> u64 = unsafe { std::mem::transmute(entry) };
        SEEN.lock().unwrap().clear();
        RETURNED.lock().unwrap().clear();
        assert_eq!(f(40, 2), 42);
        assert_eq!(f(7, 8), 15);
        let seen = SEEN.lock().unwrap().clone();
        assert_eq!((seen[0].rcx, seen[0].rdx), (40, 2));
        let back = RETURNED.lock().unwrap().clone();
        assert_eq!(back.iter().map(|b| b.0).collect::<Vec<_>>(), [42, 15]);
        assert_eq!(back[0].1, seen[0].ret);
    }

    static CHAINED: Mutex<Vec<(u64, u64)>> = Mutex::new(Vec::new());

    unsafe extern "C" fn record_chained(regs: *mut Regs) {
        // SAFETY: the thunk's saved registers.
        let r = unsafe { *regs };
        CHAINED.lock().unwrap().push((r.rcx, r.r9));
    }

    #[test]
    fn a_reading_hook_goes_in_front_of_another_mods_and_hands_the_call_on() {
        let theirs = target as *const () as usize;
        let entry = near(theirs).unwrap() as usize;
        let mut code = vec![0xE9];
        code.extend(rel32(entry + 5, theirs).unwrap());
        code.extend([0x90, 0x90]);
        // SAFETY: our fresh page.
        unsafe { std::ptr::copy_nonoverlapping(code.as_ptr(), entry as *mut u8, code.len()) };
        let mut old = 0;
        // SAFETY: our page.
        unsafe { VirtualProtect(entry as _, 4096, PAGE_EXECUTE_READ, &mut old) };
        let prologue = [0x56, 0x57, 0x53, 0x48, 0x83, 0xEC, 0x20];
        // SAFETY: our page, not running.
        assert!(unsafe { prepare_entry(entry, &prologue, record_chained) }.is_err(), "the plain hook stands down");
        // SAFETY: our page, not running.
        let (p, found) = unsafe { prepare_entry_chained(entry, &prologue, record_chained) }.unwrap();
        assert_eq!(found, Some(theirs));
        // SAFETY: our page, not running.
        unsafe { write_code(p.at, &p.bytes) }.unwrap();
        let f: extern "C" fn(u64, u64, u64, u64) -> u64 = unsafe { std::mem::transmute(entry) };
        assert_eq!(f(1, 2, 3, 4), 1234, "the other mod's code still runs with the same arguments");
        assert_eq!(*CHAINED.lock().unwrap(), [(1, 4)]);
    }

    static FLOATS: Mutex<Vec<[f32; 4]>> = Mutex::new(Vec::new());

    unsafe extern "C" fn floats(regs: *mut Regs) {
        // SAFETY: called by the thunk with its saved registers.
        let got = unsafe { [0, 1, 2, 3].map(|n| saved_xmm_f32(regs, n)) };
        FLOATS.lock().unwrap().push(got);
    }

    unsafe extern "C" fn steer_like(regs: *mut Regs) {
        // SAFETY: called by the thunk with its saved registers, at the entry of a function with five arguments.
        unsafe {
            if stack_arg_u32(regs, 5) == 1 {
                set_saved_xmm_f32(regs, 1, 0.5);
                set_saved_xmm_f32(regs, 3, 0.0);
            }
        }
    }

    #[test]
    fn an_entry_hook_replaces_float_arguments_by_the_fifth_argument() {
        // The last steering step's own first bytes (push r15; r14; r13; r12), then
        // vaddss xmm0,xmm1,xmm3 | pop r12; r13; r14; r15; ret
        let prologue = [0x41, 0x57, 0x41, 0x56, 0x41, 0x55, 0x41, 0x54];
        let mut code = prologue.to_vec();
        code.extend([0xC5, 0xF2, 0x58, 0xC3, 0x41, 0x5C, 0x41, 0x5D, 0x41, 0x5E, 0x41, 0x5F, 0xC3]);
        let entry = code_page(steer_like as *const () as usize, &code);
        // SAFETY: our page, not running.
        let p = unsafe { prepare_entry(entry, &prologue, steer_like) }.unwrap();
        // SAFETY: our page, not running.
        unsafe { write_code(p.at, &p.bytes) }.unwrap();
        let f: extern "C" fn(u64, f32, f32, f32, u32) -> f32 = unsafe { std::mem::transmute(entry) };
        assert_eq!(f(9, -0.25, 7.0, 0.125, 1), 0.5, "mode 1: our steering, no offset");
        assert_eq!(f(9, -0.25, 7.0, 0.125, 3), -0.125, "mode 3: the game's own arguments");
    }

    unsafe extern "C" fn third_float(regs: *mut Regs) {
        // SAFETY: called by the thunk with its saved registers.
        unsafe { set_saved_xmm_f32(regs, 3, saved_xmm_f32(regs, 3) * 2.0) };
    }

    #[test]
    fn a_prepared_call_replaces_a_float_and_stands_down_when_another_mod_was_first() {
        // the target: vmovaps xmm0,xmm3; ret
        let target = code_page(third_float as *const () as usize, &[0xC5, 0xF8, 0x28, 0xC3, 0xC3]);
        // sub rsp,0x28; call target; add rsp,0x28; ret
        let probe = near(target).unwrap() as usize;
        let mut code = vec![0x48, 0x83, 0xEC, 0x28, 0xE8, 0, 0, 0, 0, 0x48, 0x83, 0xC4, 0x28, 0xC3];
        code[5..9].copy_from_slice(&rel32(probe + 9, target).unwrap());
        // SAFETY: our fresh page.
        unsafe { std::ptr::copy_nonoverlapping(code.as_ptr(), probe as *mut u8, code.len()) };
        let mut old = 0;
        // SAFETY: our page.
        unsafe { VirtualProtect(probe as _, 4096, PAGE_EXECUTE_READ, &mut old) };
        let f: extern "C" fn(u64, u64, u64, f32) -> f32 = unsafe { std::mem::transmute(probe) };
        assert_eq!(f(1, 2, 3, 1.25), 1.25);
        // SAFETY: our page, not running.
        let p = unsafe { prepare_call(probe + 4, target, third_float) }.unwrap();
        // SAFETY: our page, not running.
        unsafe { write_code(p.at, &p.bytes) }.unwrap();
        assert_eq!(f(1, 2, 3, 1.25), 2.5);
        // SAFETY: our page, not running.
        assert!(unsafe { prepare_call(probe + 4, target, third_float) }.is_err(), "already redirected: hands off");
    }

    #[test]
    fn an_entry_hook_reads_float_arguments() {
        // push rsi; push rdi; push rbx; sub rsp,0x20 | vaddss xmm0,xmm1,xmm2 |
        // add rsp,0x20; pop rbx; pop rdi; pop rsi; ret
        let prologue = [0x56, 0x57, 0x53, 0x48, 0x83, 0xEC, 0x20];
        let mut code = prologue.to_vec();
        code.extend([0xC5, 0xF2, 0x58, 0xC2, 0x48, 0x83, 0xC4, 0x20, 0x5B, 0x5F, 0x5E, 0xC3]);
        let entry = code_page(floats as *const () as usize, &code);
        // SAFETY: our page, not running.
        unsafe { hook_entry(entry, &prologue, floats) }.unwrap();
        let f: extern "C" fn(u64, f32, f32, f32) -> f32 = unsafe { std::mem::transmute(entry) };
        FLOATS.lock().unwrap().clear();
        assert_eq!(f(9, 1.5, 2.25, -4.0), 3.75);
        let got = FLOATS.lock().unwrap().clone();
        assert_eq!(&got[0][1..], &[1.5, 2.25, -4.0]);
    }
}
