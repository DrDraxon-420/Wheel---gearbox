//! Small hooks in the title's code (from Manual 6's copy of VIctory's
//! `victory-loader/src/callhook.rs`, GPL-3.0-or-later), with one addition for a
//! mod that loads while the game already runs: [`prepare_entry`] and [`commit`]
//! write the jumps with every other thread of the process suspended, and only
//! once none of them is inside the bytes being replaced.
//!
//! Original description: a `call rel32`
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

/// Whether `code` (5 bytes at address `site`) is `call target`.
pub fn is_call_to(code: &[u8], site: usize, target: usize) -> bool {
    code.len() >= 5
        && code[0] == 0xE8
        && (site as i64 + 5 + i64::from(i32::from_le_bytes([code[1], code[2], code[3], code[4]]))) as usize == target
}

/// The thunk: saves, calls `before`, restores, runs `replaced`, jumps to
/// `resume`. Position independent.
fn before_thunk(before: usize, replaced: &[u8], resume: usize) -> Vec<u8> {
    let mut c = vec![0x9C, 0x50, 0x51, 0x52, 0x41, 0x50, 0x41, 0x51, 0x41, 0x52, 0x41, 0x53];
    c.extend([0x48, 0x81, 0xEC, 0x88, 0, 0, 0]); // sub rsp, 0x88
    for x in 0..6u8 {
        c.extend([0xF3, 0x0F, 0x7F, 0x44 | x << 3, 0x24, 0x20 + 0x10 * x]); // movdqu [rsp+..], xmmN
    }
    c.extend([0x48, 0x8D, 0x8C, 0x24, 0x88, 0, 0, 0]); // lea rcx, [rsp+0x88]: the saved registers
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

/// One writable page within `rel32` reach of `base` (searched 1 GiB each
/// side, 64 KiB steps). Leaked: title code jumps into it for the life of
/// the process.
fn near(base: usize) -> Result<*mut u8> {
    const GRANULE: usize = 0x1_0000;
    let above = base.next_multiple_of(GRANULE);
    for k in 0..(1usize << 14) {
        for hint in [base.checked_sub((k + 1) * GRANULE), Some(above + k * GRANULE)] {
            let Some(hint) = hint else { continue };
            // SAFETY: a fresh allocation at a free address, or null.
            let p = unsafe { VirtualAlloc(hint as *const core::ffi::c_void, 4096, MEM_COMMIT | MEM_RESERVE, PAGE_READWRITE) };
            if !p.is_null() {
                return Ok(p.cast());
            }
        }
    }
    bail!("no free page near the image for hook thunks")
}

/// Our code on a fresh page near `near_to`, made executable.
fn place(near_to: usize, code: &[u8]) -> Result<usize> {
    if code.len() > 4096 {
        bail!("hook thunk too large");
    }
    let page = near(near_to)?;
    // SAFETY: a fresh writable page of ours, 4096 bytes.
    unsafe { std::ptr::copy_nonoverlapping(code.as_ptr(), page, code.len()) };
    let mut old = 0;
    // SAFETY: our page.
    if unsafe { VirtualProtect(page as _, 4096, PAGE_EXECUTE_READ, &mut old) } == 0 {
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

/// Redirects the `call target` at `site` to a thunk that runs `before`,
/// then `target`. Refuses (and changes nothing) unless the 5 bytes there
/// are that call.
///
/// # Safety
/// `site` is mapped title code that no thread runs yet.
pub unsafe fn redirect_call(site: usize, target: usize, before: Before) -> Result<()> {
    // SAFETY: the caller's mapped code.
    let found = unsafe { std::slice::from_raw_parts(site as *const u8, 5) };
    if !is_call_to(found, site, target) {
        bail!("bytes at {site:#x} are {found:02x?}, not a call to {target:#x}");
    }
    let thunk = place(site, &before_thunk(before as usize, &[], target))?;
    let mut call = vec![0xE8];
    call.extend(rel32(site + 5, thunk)?);
    // SAFETY: the caller's promise.
    unsafe { write_code(site, &call) }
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


/// A hook ready to be written: the bytes for `at` (its thunk already placed).
pub struct Prepared {
    pub at: usize,
    pub bytes: Vec<u8>,
}

/// Like [`hook_entry`], but only checks the bytes and places the thunk; [`commit`] writes the jump.
///
/// # Safety
/// `entry` is mapped title code whose first bytes are a whole-instruction `prologue`.
pub unsafe fn prepare_entry(entry: usize, prologue: &[u8], before: Before) -> Result<Prepared> {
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
    Ok(Prepared { at: entry, bytes: jump })
}

/// Like [`prepare_entry`] for a call site, but the call goes to `replacement` itself (not a before-thunk): the 5
/// bytes at `site` must be `opcode rel32` (0xE8 call, 0xE9 tail jump) to `original`. The stub runs `prefix` first
/// (e.g. `mov r9, rdi` to hand on a register the caller holds), then jumps to `replacement` (0.23.0, the actions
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
        bail!("bytes at {site:#x} are {found:02x?}, not a {} to {original:#x} (another mod there?)", if opcode == 0xE8 { "call" } else { "jump" });
    }
    let mut code = prefix.to_vec();
    code.extend([0xFF, 0x25, 0, 0, 0, 0]); // jmp [rip]
    code.extend((replacement as u64).to_le_bytes());
    let stub = place(site, &code)?;
    let mut bytes = vec![opcode];
    bytes.extend(rel32(site + 5, stub)?);
    Ok(Prepared { at: site, bytes })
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
        assert!(unsafe { redirect_call(site, t + 1, record) }.is_err());
        // SAFETY: our page, not running.
        unsafe { redirect_call(site, t, record) }.unwrap();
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

    static FLOATS: Mutex<Vec<[f32; 4]>> = Mutex::new(Vec::new());

    unsafe extern "C" fn floats(regs: *mut Regs) {
        // SAFETY: called by the thunk with its saved registers.
        let got = unsafe { [0, 1, 2, 3].map(|n| saved_xmm_f32(regs, n)) };
        FLOATS.lock().unwrap().push(got);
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
