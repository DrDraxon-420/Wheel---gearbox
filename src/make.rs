//! Making a driver and a copy of a car: the plain part. The game makes both in the background: a call hands back a task,
//! and the person or car is in it once it is done. What those calls want, how a task reads, and how one car's parts are
//! put on another. The game side is `native::make`.
//!
//! The layouts are from VISE's notes and code (MIT), which made people and cars this way in this build: `entity-lifecycle`,
//! `script_task_tokens.hpp`, `title_tls_decode.hpp`.

use crate::tandem::P3;

/// What is made. The game knows the kind of a task's result by the hash of its type.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Person,
    Car,
}
const TYPES: [u64; 2] = [0x50C4_00F3_3D4A_0D55, 0xB160_382E_3F59_FF92];

/// People the game's own files call racers (names and keys from ACDevkit/Kerosene's list, MIT).
pub const RACERS: [(&str, u64); 6] = [
    ("cs_lc_racer_01", 0xBA94_58B2_C1AD_3E81),
    ("cs_lc_racer_02", 0x6811_406F_FB4E_D77E),
    ("cs_lc_racer_03", 0x7E80_B1CC_6FDC_679F),
    ("cs_lc_racer_04", 0xE156_8E30_3CD2_6FE5),
    ("cs_lc_racer_05", 0x21CE_21B0_DD91_29C8),
    ("cs_lc_racer_06", 0x6C19_89B9_B588_3E1B),
];

// ------------------------------------------------------------------------------------------------ the two calls

fn bits(v: f32) -> u64 {
    u64::from(v.to_bits())
}
fn place(p: P3) -> [u64; 2] {
    [bits(p[0]) | bits(p[1]) << 32, bits(p[2])]
}

/// The 14 cells of the call that makes `kind`, standing at `at` and facing `heading` (radians). `token` says what kind of
/// result the task has: a wrong one crashes the game, so it only ever comes from [`Scan::token`].
pub fn cells(kind: Kind, model: u64, at: P3, heading: f32, token: u32) -> [u64; 14] {
    let ([a, b], h, t) = (place(at), bits(heading), u64::from(token));
    match kind {
        Kind::Person => [model, a, b, h, 1, 0, 1, 0, 0, u64::from(-15_793_149i32 as u32), 1, 0, 0, t],
        Kind::Car => [model, 0, 0, 0xFFFF_FFFF_0000_0000, a, b, h, 0x1_0100, 0, 0, 0xBF80_0000_0000_0000, 0, 0, t],
    }
}

/// How a task stands, from its first bytes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Task {
    Running,
    Made([u64; 2]),
    Refused { status: u8, error: u64 },
}
pub const TASK_BYTES: usize = 0x40;

pub fn task(raw: &[u8; TASK_BYTES]) -> Task {
    let cell = |at: usize| u64::from_le_bytes([0, 1, 2, 3, 4, 5, 6, 7].map(|i| raw[at + i]));
    let (status, error, made) = (raw[0x12], cell(0x20), [cell(0x28), cell(0x30)]);
    match status {
        0..=4 => Task::Running,
        5 if error == 0 && made != [0, 0] => Task::Made(made),
        _ => Task::Refused { status, error },
    }
}

// ------------------------------------------------------------------------------------------------ the game's memory, read

/// Reads the game's memory: fills the buffer, or says it could not.
#[derive(Clone, Copy)]
pub struct Memory<'a>(pub &'a dyn Fn(usize, &mut [u8]) -> bool);

/// Below this nothing of the game's lies.
const LOWEST: usize = 0x1_0000;

impl Memory<'_> {
    pub fn u32(&self, at: usize) -> Option<u32> {
        let mut b = [0u8; 4];
        (at >= LOWEST && (self.0)(at, &mut b)).then(|| u32::from_le_bytes(b))
    }
    pub fn u64(&self, at: usize) -> Option<u64> {
        let mut b = [0u8; 8];
        (at >= LOWEST && (self.0)(at, &mut b)).then(|| u64::from_le_bytes(b))
    }
    /// A pointer that points somewhere.
    pub fn pointer(&self, at: usize) -> Option<usize> {
        self.u64(at).map(|p| p as usize).filter(|p| (LOWEST..0x8000_0000_0000).contains(p))
    }
}

/// How the game's code reaches the block it keeps for each thread. A loader may have changed that to a call of its own.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reach {
    /// The way the game was built: by the number its header names, in the list of thread blocks at this place of the
    /// thread's own record. Windows keeps that list at 0x58; WingVIn gives the game a list of its own.
    Own(usize),
    /// Through a loader's helper at this address, which names the number ([`helper_slot`]).
    Helper(usize),
    Unknown,
}
pub const REACH_BYTES: usize = 9;
pub const HELPER_BYTES: usize = 17;
const THREAD_ARRAY: [u8; 9] = [0x65, 0x48, 0x8B, 0x04, 0x25, 0x58, 0, 0, 0];
/// Where Windows keeps the list of a thread's blocks, in the thread's own record.
pub const WINDOWS_LIST: usize = 0x58;
/// The 64 cells programs may ask Windows for there, 8 bytes each. WingVIn's list hangs in one of them, and it changes only
/// this number in the game's instruction (its crates/pengvin-loader/src/windows_tls.rs).
const SPARE_CELLS: std::ops::Range<usize> = 0x1480..0x1680;

pub fn reach(code: &[u8; REACH_BYTES], at: usize) -> Reach {
    if code[..5] == THREAD_ARRAY[..5] {
        let list = u32::from_le_bytes([code[5], code[6], code[7], code[8]]) as usize;
        return if list == WINDOWS_LIST || (SPARE_CELLS.contains(&list) && list % 8 == 0) { Reach::Own(list) } else { Reach::Unknown };
    }
    match *code {
        [0xE8, a, b, c, d, 0x0F, 0x1F, 0x40, 0x00] => Reach::Helper((at + 5).wrapping_add_signed(i32::from_le_bytes([a, b, c, d]) as isize)),
        _ => Reach::Unknown,
    }
}

pub fn helper_slot(code: &[u8; HELPER_BYTES]) -> Option<usize> {
    let offset = u32::from_le_bytes([code[12], code[13], code[14], code[15]]) as usize;
    (code[..9] == THREAD_ARRAY && code[9..12] == [0x48, 0x8D, 0x80] && code[16] == 0xC3 && offset % 8 == 0 && offset / 8 < 128).then_some(offset / 8)
}

/// The script that runs now: its own object, and the function of the game that names its program. Checked first, as that
/// function walks the script's stack without looking.
pub fn script(m: Memory, block: usize, in_game: &dyn Fn(u64) -> bool) -> Option<(usize, usize)> {
    let script = m.pointer(block + 0x1478)?;
    let table = m.u64(script).filter(|t| in_game(*t))? as usize;
    let names_program = m.u64(table + 0x20).filter(|f| in_game(*f))? as usize;
    const FRAME: usize = 0x38;
    let (first, now) = (m.pointer(script + 0x40)?, m.pointer(script + 0x48)?);
    let deep = now.checked_sub(first)?;
    let sound = first % 8 == 0 && deep % FRAME == 0 && deep <= 64 * 4096 && m.u64(first).is_some() && m.u64(now + FRAME - 8).is_some();
    sound.then_some((script, names_program))
}

/// Where a held task is now. The game moves what its scripts hold, so it is looked up each time by its handle.
pub fn held(m: Memory, block: usize, handle: u32) -> Option<usize> {
    let heap = m.pointer(block + 0x1470)?;
    let slots = m.pointer(heap + 0x1610)?;
    let size = m.u32(heap + 0x161C).filter(|s| (8..=0x1000).contains(s))? as usize;
    let to = m.u64(slots + (handle as usize >> 4 & 0xFF_FFFF) * size)? as usize & 0xFF_FFFF_FFFF_FFFF;
    (handle != 0 && to >= LOWEST).then_some(to)
}

// ------------------------------------------------------------------------------------------------ the token

/// The types one script program knows, in ranges, each from one of the game's modules.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Types {
    pub program: usize,
    at: usize,
    ranges: u32,
}

impl Types {
    pub fn of(m: Memory, program: usize) -> Option<Types> {
        if program < LOWEST {
            return None;
        }
        Some(Types { program, ranges: m.u32(program + 0x144).filter(|n| (1..=64).contains(n))?, at: m.pointer(program + 0x148)? })
    }
    fn range(&self, m: Memory, i: u32) -> Option<Range> {
        let at = self.at + i as usize * 24;
        let (module, first, end) = (m.pointer(at)?, m.u32(at + 16)?, m.u32(at + 20)?);
        if end <= first || end - first > 200_000 {
            return None;
        }
        Some(Range { records: m.pointer(module + 0x30)?, first, end })
    }
}

#[derive(Clone, Copy)]
struct Range {
    records: usize,
    first: u32,
    end: u32,
}
const RECORD: usize = 0x88;
const HASH: usize = 0x10;
/// Records read at once.
const BATCH: u32 = 256;

/// The search through one program's types for the two we need, some at a time: a program has about 46,000.
#[derive(Clone, Debug)]
pub struct Scan {
    pub types: Types,
    range: u32,
    next: u32,
    /// Token and range of each kind.
    found: [Option<(u32, u32)>; 2],
    pub looked: u32,
}

impl Scan {
    pub fn new(types: Types) -> Scan {
        Scan { types, range: 0, next: 0, found: [None; 2], looked: 0 }
    }
    pub fn done(&self) -> bool {
        self.range >= self.types.ranges || self.found.iter().all(Option::is_some)
    }

    /// Looks at up to `most` more.
    pub fn step(&mut self, m: Memory, most: u32) {
        let mut left = most;
        let mut raw = vec![0u8; BATCH as usize * RECORD];
        while left > 0 && !self.done() {
            let Some(r) = self.types.range(m, self.range).filter(|r| r.first + self.next < r.end) else {
                (self.range, self.next) = (self.range + 1, 0);
                left -= 1;
                continue;
            };
            let n = BATCH.min(r.end - r.first - self.next).min(left);
            let from = r.records + self.next as usize * RECORD;
            let whole = (m.0)(from, &mut raw[..n as usize * RECORD]);
            for k in 0..n {
                let hash = if whole {
                    let at = k as usize * RECORD + HASH;
                    Some(u64::from_le_bytes([0, 1, 2, 3, 4, 5, 6, 7].map(|i| raw[at + i])))
                } else {
                    m.u64(from + k as usize * RECORD + HASH)
                };
                let token = r.first + self.next + k;
                if let Some(kind) = TYPES.iter().position(|t| Some(*t) == hash) {
                    if token != 0 && self.found[kind].is_none() {
                        self.found[kind] = Some((token, self.range));
                    }
                }
            }
            self.next += n;
            self.looked += n;
            left -= n;
        }
    }

    /// The token for `kind`, looked up once more where it was found: the program's list may have changed since.
    pub fn token(&self, m: Memory, kind: Kind) -> Option<u32> {
        let (token, range) = self.found[kind as usize]?;
        if Types::of(m, self.types.program) != Some(self.types) {
            return None;
        }
        let r = self.types.range(m, range).filter(|r| (r.first..r.end).contains(&token))?;
        (m.u64(r.records + (token - r.first) as usize * RECORD + HASH) == Some(TYPES[kind as usize])).then_some(token)
    }
}

// ------------------------------------------------------------------------------------------------ a car's parts

/// A car's parts from the game's script array: how many (at +8), how long an entry is (+0x10), each entry's id in its
/// first four bytes (from +0x28). A car has about 140, its paint among them.
pub fn parts_layout(head: &[u8]) -> Option<(usize, usize)> {
    let u32_at = |at: usize| head.get(at..at + 4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]) as usize);
    let (count, size) = (u32_at(8)?, u32_at(0x10)?);
    ((1..=512).contains(&count) && (4..=64).contains(&size)).then_some((count, size))
}
pub fn parts(raw: &[u8], size: usize) -> Vec<u32> {
    let mut all: Vec<u32> = raw.chunks_exact(size).map(|c| u32::from_le_bytes([c[0], c[1], c[2], c[3]])).filter(|p| *p != 0).collect();
    all.sort_unstable();
    all.dedup();
    all
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fit {
    Off(u32),
    On(u32),
}

/// Puts one car's parts on another: takes off what the first has not, puts on what it has, looks again after a moment.
#[derive(Clone, Debug)]
pub struct Dress {
    want: Vec<u32>,
    todo: std::collections::VecDeque<Fit>,
    rounds: u32,
    at: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Dressed {
    pub parts: usize,
    pub missing: usize,
    pub extra: usize,
}

impl Dress {
    /// A new car gets its own parts in its first few updates, so the first look is a little later.
    pub fn new(want: Vec<u32>, now: u64) -> Dress {
        Dress { want, todo: Default::default(), rounds: 0, at: now + 400 }
    }
    /// Whether the car's parts should be read now, for [`Dress::look`].
    pub fn due(&self, now: u64) -> bool {
        self.todo.is_empty() && now >= self.at
    }
    pub fn look(&mut self, has: &[u32], now: u64) -> Option<Dressed> {
        let off: Vec<u32> = has.iter().copied().filter(|p| !self.want.contains(p)).collect();
        let on: Vec<u32> = self.want.iter().copied().filter(|p| !has.contains(p)).collect();
        if (off.is_empty() && on.is_empty()) || self.rounds >= 3 {
            return Some(Dressed { parts: self.want.len(), missing: on.len(), extra: off.len() });
        }
        self.rounds += 1;
        self.todo = off.into_iter().map(Fit::Off).chain(on.into_iter().map(Fit::On)).collect();
        self.at = now;
        None
    }
    /// The next few to do.
    pub fn next(&mut self, most: usize, now: u64) -> Vec<Fit> {
        let some: Vec<Fit> = self.todo.drain(..most.min(self.todo.len())).collect();
        if !some.is_empty() {
            self.at = now + 1500;
        }
        some
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use std::collections::BTreeMap;

    /// Memory made of pieces, at the addresses the test gives them.
    #[derive(Default)]
    pub struct Pieces(BTreeMap<usize, Vec<u8>>);
    impl Pieces {
        pub fn put(&mut self, at: usize, bytes: &[u8]) {
            self.0.insert(at, bytes.to_vec());
        }
        pub fn u64(&mut self, at: usize, v: u64) {
            self.put(at, &v.to_le_bytes());
        }
        fn read(&self, at: usize, to: &mut [u8]) -> bool {
            let Some((from, b)) = self.0.range(..=at).next_back() else { return false };
            let skip = at - from;
            b.get(skip..skip + to.len()).map(|b| to.copy_from_slice(b)).is_some()
        }
        fn with<T>(&self, f: impl FnOnce(Memory) -> T) -> T {
            f(Memory(&|at, to| self.read(at, to)))
        }
    }

    /// The type records of a module: `n` of them, with ours at the places given.
    pub fn records(n: usize, ours: &[(usize, u64)]) -> Vec<u8> {
        let mut raw = vec![0x11u8; n * RECORD];
        for (i, hash) in ours {
            raw[i * RECORD + HASH..i * RECORD + HASH + 8].copy_from_slice(&hash.to_le_bytes());
        }
        raw
    }
    /// A program with ranges of (module, first token, end).
    fn program(p: &mut Pieces, at: usize, ranges: &[(usize, u32, u32)]) {
        let mut head = vec![0u8; 0x150];
        head[0x144..0x148].copy_from_slice(&(ranges.len() as u32).to_le_bytes());
        head[0x148..0x150].copy_from_slice(&(at as u64 + 0x1000).to_le_bytes());
        p.put(at, &head);
        let list: Vec<u8> = ranges.iter().flat_map(|r| [&(r.0 as u64).to_le_bytes()[..], &[0; 8], &r.1.to_le_bytes(), &r.2.to_le_bytes()].concat()).collect();
        p.put(at + 0x1000, &list);
    }

    #[test]
    fn the_calls_are_laid_out_as_the_game_fills_them() {
        let c = cells(Kind::Person, 7, [1.0, 2.0, 3.0], 0.5, 43802);
        assert_eq!(c, [7, 0x4000_0000_3F80_0000, 0x4040_0000, 0x3F00_0000, 1, 0, 1, 0, 0, 0xFF0F_0403, 1, 0, 0, 43802]);
        let c = cells(Kind::Car, 7, [1.0, 2.0, 3.0], 0.5, 9);
        assert_eq!(c, [7, 0, 0, 0xFFFF_FFFF_0000_0000, 0x4000_0000_3F80_0000, 0x4040_0000, 0x3F00_0000, 0x10100, 0, 0, 0xBF80_0000_0000_0000, 0, 0, 9]);
    }

    #[test]
    fn a_task_is_only_done_with_status_5_and_no_error() {
        let mut raw = [0u8; TASK_BYTES];
        raw[0x28] = 9;
        raw[0x12] = 4;
        assert_eq!(task(&raw), Task::Running);
        raw[0x12] = 5;
        assert_eq!(task(&raw), Task::Made([9, 0]));
        raw[0x20] = 3;
        assert_eq!(task(&raw), Task::Refused { status: 5, error: 3 });
        raw[0x20] = 0;
        raw[0x28] = 0;
        assert_eq!(task(&raw), Task::Refused { status: 5, error: 0 }, "done, but nothing in it");
        raw[0x28] = 9;
        raw[0x12] = 6;
        assert_eq!(task(&raw), Task::Refused { status: 6, error: 0 });
    }

    #[test]
    fn the_token_is_the_place_in_the_programs_own_list_and_never_guessed() {
        let mut p = Pieces::default();
        // two modules: 300 types from token 1, 5000 from 301; the car is type 299 of the first, the person 4000 of the second
        program(&mut p, 0x10_0000, &[(0x20_0000, 1, 301), (0x30_0000, 301, 5301)]);
        p.u64(0x20_0030, 0x40_0000);
        p.u64(0x30_0030, 0x50_0000);
        p.put(0x40_0000, &records(300, &[(299, TYPES[1])]));
        p.put(0x50_0000, &records(5000, &[(4000, TYPES[0])]));
        let types = p.with(|m| Types::of(m, 0x10_0000)).unwrap();
        let mut s = Scan::new(types);
        let mut steps = 0;
        while !s.done() {
            p.with(|m| s.step(m, 1024));
            steps += 1;
        }
        assert!((4..=6).contains(&steps), "{steps}: a little at a time");
        assert_eq!(p.with(|m| (s.token(m, Kind::Car), s.token(m, Kind::Person))), (Some(300), Some(4301)));

        // the list changed since: no token, rather than the old one
        let mut q = Pieces::default();
        q.0 = p.0.clone();
        q.put(0x50_0000, &records(5000, &[(4001, TYPES[0])]));
        assert_eq!(q.with(|m| (s.token(m, Kind::Car), s.token(m, Kind::Person))), (Some(300), None));
        program(&mut q, 0x10_0000, &[(0x20_0000, 1, 301)]);
        assert_eq!(q.with(|m| s.token(m, Kind::Car)), None);

        // a program without them, one with a list that is not there, and nothing at all
        let mut q = Pieces::default();
        program(&mut q, 0x10_0000, &[(0x20_0000, 1, 301), (0x90_0000, 301, 5301)]);
        q.u64(0x20_0030, 0x40_0000);
        q.put(0x40_0000, &records(300, &[]));
        let mut s = Scan::new(q.with(|m| Types::of(m, 0x10_0000)).unwrap());
        q.with(|m| s.step(m, 100_000));
        assert!(s.done() && s.looked == 300);
        assert_eq!(q.with(|m| (s.token(m, Kind::Car), s.token(m, Kind::Person))), (None, None));
        assert_eq!(q.with(|m| Types::of(m, 0x70_0000)), None);
        assert_eq!(q.with(|m| Types::of(m, 0)), None);
    }

    #[test]
    fn the_games_thread_block_is_found_on_both_kinds_of_loader() {
        assert_eq!(reach(&THREAD_ARRAY, 0x1000), Reach::Own(0x58));
        assert_eq!(reach(&[0xE8, 0x10, 0, 0, 0, 0x0F, 0x1F, 0x40, 0], 0x1000), Reach::Helper(0x1015));
        assert_eq!(reach(&[0xE8, 0xF0, 0xFF, 0xFF, 0xFF, 0x0F, 0x1F, 0x40, 0], 0x1000), Reach::Helper(0xFF5));
        assert_eq!(reach(&[0x90; 9], 0x1000), Reach::Unknown);
        let mut helper = [0u8; HELPER_BYTES];
        helper[..9].copy_from_slice(&THREAD_ARRAY);
        helper[9..12].copy_from_slice(&[0x48, 0x8D, 0x80]);
        helper[12] = 0x58;
        helper[16] = 0xC3;
        assert_eq!(helper_slot(&helper), Some(11));
        helper[12] = 0x59;
        assert_eq!(helper_slot(&helper), None);
        helper[12] = 0x58;
        helper[16] = 0x90;
        assert_eq!(helper_slot(&helper), None);
    }

    /// 0.64.1 did not know this form, so there was no partner in WingVIn.
    #[test]
    fn wingvins_own_list_of_thread_blocks_is_followed() {
        let at = |list: u32| {
            let mut code = THREAD_ARRAY;
            code[5..].copy_from_slice(&list.to_le_bytes());
            reach(&code, 0x1000)
        };
        assert_eq!([at(0x1480), at(0x14A8), at(0x1678)], [Reach::Own(0x1480), Reach::Own(0x14A8), Reach::Own(0x1678)]);
        // the record's other fields are none
        assert_eq!([at(0x30), at(0x60), at(0x1478), at(0x1484), at(0x1680), at(0xFFFF_FFF8)], [Reach::Unknown; 6]);
    }

    #[test]
    fn a_script_without_a_sound_stack_is_not_asked() {
        let mut p = Pieces::default();
        p.u64(0x10_1478, 0x20_0000);
        let mut script_object = vec![0u8; 0x50];
        script_object[..8].copy_from_slice(&0x90_0000u64.to_le_bytes());
        script_object[0x40..0x48].copy_from_slice(&0x30_0000u64.to_le_bytes());
        script_object[0x48..0x50].copy_from_slice(&0x30_0070u64.to_le_bytes());
        p.put(0x20_0000, &script_object);
        p.put(0x30_0000, &[0; 0xA8]);
        p.u64(0x90_0020, 0x90_1000);
        let game = |a: u64| (0x90_0000..0xA0_0000).contains(&a);
        assert_eq!(p.with(|m| script(m, 0x10_0000, &game)), Some((0x20_0000, 0x90_1000)));
        assert_eq!(p.with(|m| script(m, 0x10_0000, &|_| false)), None);
        script_object[0x48] = 0x71;
        p.put(0x20_0000, &script_object);
        assert_eq!(p.with(|m| script(m, 0x10_0000, &game)), None);
        assert_eq!(p.with(|m| script(m, 0x40_0000, &game)), None);
    }

    #[test]
    fn a_held_task_is_found_again_after_the_game_moved_it() {
        let mut p = Pieces::default();
        p.u64(0x10_1470, 0x20_0000);
        p.u64(0x20_1610, 0x30_0000);
        p.put(0x20_161C, &24u32.to_le_bytes());
        p.u64(0x30_0000 + 5 * 24, 0x8000_0000_0040_0000 | 0x0100_0000_0000_0000);
        assert_eq!(p.with(|m| held(m, 0x10_0000, 0x51)), Some(0x40_0000));
        p.u64(0x30_0000 + 5 * 24, 0x44_0000);
        assert_eq!(p.with(|m| held(m, 0x10_0000, 0x51)), Some(0x44_0000));
        assert_eq!(p.with(|m| held(m, 0x10_0000, 0)), None);
    }

    #[test]
    fn a_copy_ends_up_with_the_same_parts_also_when_some_do_not_take_at_once() {
        let mut head = vec![0u8; 0x28];
        (head[8], head[0x10]) = (3, 8);
        assert_eq!(parts_layout(&head), Some((3, 8)));
        assert_eq!(parts(&[5, 0, 0, 0, 9, 9, 9, 9, 3, 0, 0, 0, 0, 0, 0, 0, 5, 0, 0, 0, 0, 0, 0, 0], 8), [3, 5]);
        (head[8], head[9]) = (0, 0);
        assert_eq!(parts_layout(&head), None);

        let want: Vec<u32> = (1..=20).collect();
        let mut has: Vec<u32> = (11..=30).collect();
        let mut d = Dress::new(want.clone(), 1000);
        let (mut now, mut stubborn, mut calls) = (1000, true, 0);
        let end = loop {
            now += 40;
            assert!(now < 20_000);
            if d.due(now) {
                assert!(now >= 1400, "not in its first updates");
                has.sort_unstable();
                if let Some(end) = d.look(&has, now) {
                    break end;
                }
            }
            for f in d.next(8, now) {
                calls += 1;
                match f {
                    Fit::Off(p) => has.retain(|h| *h != p),
                    Fit::On(4) if std::mem::take(&mut stubborn) => {}
                    Fit::On(p) => has.push(p),
                }
            }
        };
        assert_eq!((end, calls), (Dressed { parts: 20, missing: 0, extra: 0 }, 21));
        assert_eq!(has, want);

        // one that never takes: said, not tried for ever
        let mut d = Dress::new(vec![1, 2], 0);
        let mut now = 0;
        let end = loop {
            now += 100;
            if d.due(now) {
                if let Some(end) = d.look(&[1], now) {
                    break end;
                }
            }
            d.next(8, now);
        };
        assert_eq!((end.missing, now < 10_000), (1, true));
    }
}
