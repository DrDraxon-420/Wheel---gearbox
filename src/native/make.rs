//! Making people and cars through the game's own calls (the game side of `crate::make`). Everything a call depends on is
//! read and checked first, each time: the script that runs now, its program's list of types, the token in it. When any of
//! it is not as expected nothing is called, and the reason goes to the caller.
//!
//! On the game's script thread only, inside its update, as the natives are.

use std::sync::Mutex;

use super::{image, log};
use super::natives::{self, Native};
use crate::make::{self, Kind, Memory, Scan, Task, Types, HELPER_BYTES, REACH_BYTES, TASK_BYTES};
use crate::tandem::P3;

#[cfg(not(test))]
use game as machine;
#[cfg(test)]
pub use stand_in as machine;

/// Keeps an object of the game's scripts from being cleaned up: (four cells for its handle, the object).
const HOLD: usize = 0x0381_A110;
const HOLD_STARTS: [u8; 16] = [0x41, 0x57, 0x41, 0x56, 0x41, 0x54, 0x56, 0x57, 0x53, 0x48, 0x83, 0xEC, 0x38, 0x48, 0x89, 0xD7];
/// In it, how the game reaches its thread block.
const HOLD_REACH: usize = HOLD + 0xDC;
/// Lets go of it: (the four cells, 0).
const LET_GO: usize = 0x0205_D410;
const LET_GO_STARTS: [u8; 25] = [
    0x41, 0x57, 0x41, 0x56, 0x41, 0x54, 0x56, 0x57, 0x53, 0x48, 0x83, 0xEC, 0x28, 0x83, 0x39, 0x00, 0x48, 0x89, 0xCE, 0x0F, 0x84, 0xC4, 0x00, 0x00, 0x00,
];
/// The number of the game's thread block, in its header.
const OWN_SLOT: usize = 0x06E0_8B2C;

/// What only the running game can do.
#[cfg_attr(test, allow(dead_code))]
mod game {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};

    /// The list of this thread's blocks that hangs at `list` in its record (see [`make::Reach::Own`]).
    fn threads(list: usize) -> usize {
        #[cfg(all(windows, target_arch = "x86_64"))]
        {
            let at: usize;
            // SAFETY: reads this thread's own record, at one of the few places `make::reach` lets through; the game's code
            // reads the same one.
            unsafe { std::arch::asm!("mov {}, gs:[{}]", out(reg) at, in(reg) list, options(nostack, preserves_flags, readonly)) };
            at
        }
        #[cfg(not(all(windows, target_arch = "x86_64")))]
        {
            let _ = list;
            0
        }
    }

    /// 0 not looked yet, 1 not usable, else the slot + 2.
    static SLOT: AtomicUsize = AtomicUsize::new(0);
    /// Where the list hangs. Written before [`SLOT`], on the script thread like everything here.
    static LIST: AtomicUsize = AtomicUsize::new(make::WINDOWS_LIST);

    fn code<const N: usize>(at: usize) -> Option<[u8; N]> {
        let mut b = [0u8; N];
        image::safe_read(at, &mut b).then_some(b)
    }

    /// Which slot holds the game's block, from the game's code; the two functions are checked in passing.
    fn slot() -> Result<usize, String> {
        match SLOT.load(Relaxed) {
            0 => {}
            1 => return Err("the game's code is not as in build 1.0.2.1 there (see the log)".into()),
            s => return Ok(s - 2),
        }
        let base = image::base();
        if base == 0 {
            return Err("the game was not found".into());
        }
        let hold: Option<[u8; 16]> = code(base + HOLD);
        let let_go: Option<[u8; 25]> = code(base + LET_GO);
        let same = hold == Some(HOLD_STARTS) && let_go == Some(LET_GO_STARTS);
        let reach: Option<[u8; REACH_BYTES]> = code(base + HOLD_REACH);
        let found = if !same {
            Err("the functions that hold a task are not where build 1.0.2.1 has them".to_string())
        } else {
            match reach.map(|c| make::reach(&c, base + HOLD_REACH)) {
                Some(make::Reach::Own(list)) => code(base + OWN_SLOT)
                    .map(|b| u32::from_le_bytes(b) as usize)
                    .filter(|s| *s < 128)
                    .map(|s| (s, list, if list == make::WINDOWS_LIST { "its own" } else { "its own, in the list WingVIn keeps for the game" }))
                    .ok_or("the game's thread slot could not be read".to_string()),
                Some(make::Reach::Helper(at)) => code::<HELPER_BYTES>(at)
                    .and_then(|c| make::helper_slot(&c))
                    .map(|s| (s, make::WINDOWS_LIST, "the loader's"))
                    .ok_or(format!("the loader's way to the game's thread block is not known ({:02x?} at +{HOLD_REACH:#x})", reach.unwrap_or_default())),
                _ => Err(format!("the way to the game's thread block is not known ({:02x?} at +{HOLD_REACH:#x})", reach.unwrap_or_default())),
            }
        };
        match found {
            Ok((s, list, whose)) => {
                LIST.store(list, Relaxed);
                SLOT.store(s + 2, Relaxed);
                log::line(format!("making people and cars: the game's thread block is in slot {s} at {list:#x} ({whose})"));
                Ok(s)
            }
            Err(why) => {
                SLOT.store(1, Relaxed);
                log::line(format!("making people and cars: not possible, {why}"));
                Err(why)
            }
        }
    }

    pub fn block() -> Result<usize, String> {
        let slot = slot()?;
        Memory(&image::safe_read).pointer(threads(LIST.load(Relaxed)) + slot * 8).ok_or("no script of the game's runs on this thread".into())
    }
    pub fn in_game(at: u64) -> bool {
        image::in_game(at)
    }
    /// # Safety
    /// A function and a script that [`make::script`] found sound.
    pub unsafe fn program(names_program: usize, script: usize) -> usize {
        // SAFETY: the game's own function for this, called on its own script; it only reads.
        unsafe { std::mem::transmute::<usize, unsafe extern "C" fn(usize) -> usize>(names_program)(script) }
    }
    /// # Safety
    /// After [`block`] said yes; `task` is what a create call just handed back.
    pub unsafe fn hold(cells: &mut [u64; 4], task: usize) {
        // SAFETY: the game's own function, its code checked in `slot`; four cells of ours and the object.
        unsafe { std::mem::transmute::<usize, unsafe extern "C" fn(*mut u64, usize)>(image::base() + HOLD)(cells.as_mut_ptr(), task) }
    }
    /// # Safety
    /// Cells filled by [`hold`], once.
    pub unsafe fn let_go(cells: &mut [u64; 4]) {
        // SAFETY: as above.
        unsafe { std::mem::transmute::<usize, unsafe extern "C" fn(*mut u64, usize)>(image::base() + LET_GO)(cells.as_mut_ptr(), 0) }
    }
}

/// The programs looked through so far.
static SCANS: Mutex<Vec<(Scan, u64)>> = Mutex::new(Vec::new());
/// Types looked at in one update.
const A_TICK: u32 = 4096;

/// A call that did not happen.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum No {
    /// Not in this update: another script runs now, or its list is not read through yet.
    NotYet(String),
    Never(String),
}

/// Something being made. It must be asked after until it is done: what holds it is the game's.
#[derive(Debug)]
pub struct Job {
    pub kind: Kind,
    cells: Box<[u64; 4]>,
    pub since: u64,
}

impl Job {
    /// Still the game's to finish, so still to be asked after.
    pub fn open(&self) -> bool {
        self.cells[0] != 0
    }
}

/// The token for `kind` in the program that runs now.
unsafe fn token(kind: Kind, now: u64) -> Result<(usize, u32), No> {
    let m = Memory(&image::safe_read);
    let block = machine::block().map_err(No::Never)?;
    let (script, names) = make::script(m, block, &machine::in_game).ok_or(No::NotYet("no script of the game's could be read".into()))?;
    // SAFETY: both checked just now.
    let types = Types::of(m, unsafe { machine::program(names, script) }).ok_or(No::NotYet("the script's list of types could not be read".into()))?;
    let mut all = SCANS.lock().unwrap_or_else(|e| e.into_inner());
    // An old list, or one that had not got it a second ago, is read again.
    all.retain(|(s, done)| s.types.program != types.program || (s.types == types && !(s.done() && s.token(m, kind).is_none() && now.saturating_sub(*done) > 1000)));
    let at = all.iter().position(|(s, _)| s.types == types).unwrap_or_else(|| {
        if all.len() >= 32 {
            all.remove(0);
        }
        all.push((Scan::new(types), now));
        all.len() - 1
    });
    let (scan, done) = &mut all[at];
    if !scan.done() {
        scan.step(m, A_TICK);
        *done = now;
    }
    match scan.token(m, kind) {
        Some(t) => Ok((block, t)),
        None if scan.done() => Err(No::NotYet(format!("the script that runs has no such type among its {}", scan.looked))),
        None => Err(No::NotYet("the script's list of types is being read".into())),
    }
}

/// Asks the game to make one. Its model must be loaded.
///
/// # Safety
/// On the game's script thread, inside its update.
pub unsafe fn start(kind: Kind, model: u64, at: P3, heading: f32, now: u64) -> Result<Job, No> {
    if model == 0 || !at.iter().all(|v| v.is_finite() && v.abs() < 30_000.0) || !heading.is_finite() {
        return Err(No::Never("no usable place or model".into()));
    }
    let native = if kind == Kind::Person { Native::CREATE_PED_OUTFIT_VARIANT } else { Native::CREATE_VEHICLE_FROM_SETUP_ASYNC };
    if !natives::has(native) {
        return Err(No::Never(format!("{} is not where build 1.0.2.1 has it", natives::name(native))));
    }
    // SAFETY: the caller's promise.
    let (_, token) = unsafe { token(kind, now) }?;
    // Before the call: should the game go down on it, this is the log's last line.
    log::line(format!("making a {}: model {model:#018x}, token {token}, at {:.0} {:.0} {:.0}", if kind == Kind::Person { "person" } else { "car" }, at[0], at[1], at[2]));
    // SAFETY: the caller's promise; the 14 cells as the game's own scripts fill them, with a token read just now.
    let task = unsafe { natives::call(native, &make::cells(kind, model, at, heading, token)) }.map_or(0, |r| r[0]) as usize;
    if image::read(task, TASK_BYTES).is_none() {
        return Err(No::Never(format!("the game handed back no task ({task:#x})")));
    }
    let mut cells = Box::new([0u64; 4]);
    // SAFETY: what the game handed back just now, in the same update: nothing had a chance to clean it up.
    unsafe { machine::hold(&mut cells, task) };
    if cells[0] as u32 == 0 {
        return Err(No::Never("the game's task could not be held".into()));
    }
    Ok(Job { kind, cells, since: now })
}

/// How it stands. Anything but `Running` ends the job: it is let go of and must not be asked after again.
///
/// # Safety
/// As for [`start`].
pub unsafe fn look(job: &mut Job) -> Task {
    let m = Memory(&image::safe_read);
    let mut raw = [0u8; TASK_BYTES];
    let read = machine::block().ok().and_then(|b| make::held(m, b, job.cells[0] as u32)).is_some_and(|at| image::safe_read(at, &mut raw));
    let task = if read { make::task(&raw) } else { Task::Running };
    if task != Task::Running {
        // SAFETY: held by `start`, let go of once.
        unsafe { machine::let_go(&mut job.cells) };
        *job.cells = [0; 4];
    }
    task
}

/// The parts of the game's side that a test cannot have: a script, its program and its heap, laid out in the test's own
/// memory as VISE's notes describe them.
#[cfg(test)]
pub mod stand_in {
    use crate::make::tests::records;
    use std::sync::Mutex;

    pub struct Heap {
        /// Whether this loader's way to the thread block is known.
        pub known: bool,
        block: usize,
        slots: usize,
        /// The type the program lacks, if any.
        pub held: Vec<usize>,
    }
    static HEAP: Mutex<Option<Heap>> = Mutex::new(None);
    pub fn heap<T>(f: impl FnOnce(&mut Heap) -> T) -> T {
        f(HEAP.lock().unwrap_or_else(|e| e.into_inner()).as_mut().expect("fresh first"))
    }
    /// Memory that stays (a few hundred kB a test).
    fn keep(cells: Vec<u64>) -> usize {
        Box::leak(cells.into_boxed_slice()).as_mut_ptr() as usize
    }
    fn cell(at: usize, v: u64) {
        unsafe { (at as *mut u64).write_unaligned(v) }
    }
    pub const PERSON_TOKEN: u32 = 1 + 777;
    pub const CAR_TOKEN: u32 = 1 + 1500;

    /// A game with one script, whose program knows both types (or not).
    pub fn fresh(types: bool) {
        let list = records(2000, if types { &[(777, 0x50C4_00F3_3D4A_0D55), (1500, 0xB160_382E_3F59_FF92)] } else { &[] });
        let list = keep(list.chunks(8).map(|c| u64::from_le_bytes([0, 1, 2, 3, 4, 5, 6, 7].map(|i| c[i]))).collect());
        let module = keep(vec![0; 8]);
        cell(module + 0x30, list as u64);
        let ranges = keep(vec![module as u64, 0, 1 | 2001 << 32]);
        let program = keep(vec![0; 0x160 / 8]);
        cell(program + 0x144, 1);
        cell(program + 0x148, ranges as u64);
        let (script, table, stack) = (keep(vec![0; 16]), keep(vec![0; 8]), keep(vec![0; 32]));
        cell(script, table as u64);
        cell(script + 8, program as u64);
        cell(table + 0x20, 0x1234_5678);
        cell(script + 0x40, stack as u64);
        cell(script + 0x48, stack as u64 + 0x38);
        let (heap, slots, block) = (keep(vec![0; 0x1700 / 8]), keep(vec![0; 64 * 2]), keep(vec![0; 0x1500 / 8]));
        cell(heap + 0x1610, slots as u64);
        cell(heap + 0x1618, 16 << 32);
        cell(block + 0x1470, heap as u64);
        cell(block + 0x1478, script as u64);
        super::SCANS.lock().unwrap_or_else(|e| e.into_inner()).clear();
        *HEAP.lock().unwrap_or_else(|e| e.into_inner()) = Some(Heap { known: true, block, slots, held: Vec::new() });
    }
    /// A task as a create call hands it back, running.
    pub fn new_task() -> usize {
        keep(vec![0; 8])
    }
    pub fn finish(task: usize, status: u8, error: u64, made: [u64; 2]) {
        cell(task + 0x10, u64::from(status) << 16);
        cell(task + 0x20, error);
        cell(task + 0x28, made[0]);
        cell(task + 0x30, made[1]);
    }

    pub fn block() -> Result<usize, String> {
        heap(|h| if h.known { Ok(h.block) } else { Err("the way to the game's thread block is not known".into()) })
    }
    pub fn in_game(_: u64) -> bool {
        true
    }
    pub unsafe fn program(names_program: usize, script: usize) -> usize {
        assert_eq!(names_program, 0x1234_5678);
        unsafe { ((script + 8) as *const usize).read() }
    }
    pub unsafe fn hold(cells: &mut [u64; 4], task: usize) {
        heap(|h| {
            h.held.push(task);
            let n = h.held.len();
            cell(h.slots + n * 16, task as u64 | 0x0300_0000_0000_0000);
            cells[0] = (n << 4 | 1) as u64;
        })
    }
    pub unsafe fn let_go(cells: &mut [u64; 4]) {
        heap(|h| {
            let n = cells[0] as usize >> 4;
            assert!(n > 0 && h.held[n - 1] != 0, "let go of twice");
            h.held[n - 1] = 0;
            cell(h.slots + n * 16, 0);
        })
    }
}
