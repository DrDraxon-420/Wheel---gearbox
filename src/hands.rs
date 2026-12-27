//! The driver's hands on the steering wheel inside the car: they go along with the rim up to about a quarter turn, then
//! stay where they are while the rim slides through them, so the arms never cross.
//!
//! The game glues the hands to the rim. With the wheel in the car turning as far as the real one, the arms would have to
//! go round with it. The game works a person's pose out in one function (game+0x4da5740) from an animation frame: every
//! bone's turn and place relative to its parent, in and after which nothing of ours is needed. So the arms are changed
//! where that function reads them: past a quarter turn the frame gets the arms as they were at a quarter turn, and the
//! two arm bones are bent a little so that the hand stays exactly where it was although the body moves. Everything that
//! hangs from the arms (fingers, clothes) follows because the game works it out from there. Within a quarter turn nothing
//! is written at all.
//!
//! How that function and a skeleton are laid out was found by VISE (MIT) and gta6-vr (vilaherba-design, GPL-3.0); facts
//! only, the code is ours. Before the first write the mod works the hands' places out itself from the frame, for a while,
//! and compares them with what the game made of it: if the two do not agree, nothing is ever written.
//!
//! No game calls in here, only plain memory in the shape above, so it is tested with a made-up skeleton.

pub type V3 = [f32; 3];
pub type Q4 = [f32; 4];

/// How far the hands go along with the rim to each side.
pub const LIMIT: f32 = 90.0 * std::f32::consts::PI / 180.0;
/// How long the hands take back to the game's own place (ms).
const BACK_MS: f32 = 150.0;
/// A bone's record in the skeleton: turn, place, scale, 16 bytes each.
const BONE: usize = 0x30;
/// A bone's entry in the list of where its values are in the frame: three 16-bit places (place, turn, scale).
const ENTRY: usize = 12;
/// A bone in the skeleton's data: its default turn and place first, its id at +0x1c.
const DATA_BONE: usize = 0x50;
const MAX_BONES: usize = 2048;
/// The most bones that move with one arm.
const MAX_ARM: usize = 320;
/// How near the mod's own reckoning must be to the game's (m).
const AGREE_M: f32 = 0.03;
/// So many comparisons must agree before the first write, and at least nine in ten.
const AGREE_FIRST: u32 = 20;
/// A bone that lies on the forearm or hand without hanging from it (a watch's): this near to it in the rest pose, and no
/// further than this from that place now (m).
const RIDER_NEAR_M: f32 = 0.08;
const RIDER_KEPT_M: f32 = 0.06;

pub const L_ARM: [u32; 4] = [0xFB61_FBB5, 0x3363_E579, 0x052E_A8FA, 0xA49B_BD43]; // collarbone, upper arm, forearm, hand
pub const R_ARM: [u32; 4] = [0xB130_45DC, 0x0295_D8F8, 0xB409_B89D, 0xB35A_BA83];

fn add(a: V3, b: V3) -> V3 {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}
fn sub(a: V3, b: V3) -> V3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}
fn scale(a: V3, k: f32) -> V3 {
    [a[0] * k, a[1] * k, a[2] * k]
}
fn dot(a: V3, b: V3) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
fn cross(a: V3, b: V3) -> V3 {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}
pub fn len(a: V3) -> f32 {
    dot(a, a).sqrt()
}
fn unit(a: V3) -> Option<V3> {
    let n = len(a);
    (n.is_finite() && n > 1e-5).then(|| scale(a, 1.0 / n))
}
fn qmul(a: Q4, b: Q4) -> Q4 {
    [
        a[3] * b[0] + a[0] * b[3] + a[1] * b[2] - a[2] * b[1],
        a[3] * b[1] - a[0] * b[2] + a[1] * b[3] + a[2] * b[0],
        a[3] * b[2] + a[0] * b[1] - a[1] * b[0] + a[2] * b[3],
        a[3] * b[3] - a[0] * b[0] - a[1] * b[1] - a[2] * b[2],
    ]
}
fn conj(q: Q4) -> Q4 {
    [-q[0], -q[1], -q[2], q[3]]
}
fn rotate(q: Q4, v: V3) -> V3 {
    let u = [q[0], q[1], q[2]];
    let t = scale(cross(u, v), 2.0);
    add(add(v, scale(t, q[3])), cross(u, t))
}
fn unit_q(q: Q4) -> Q4 {
    let n = q.iter().map(|v| v * v).sum::<f32>().sqrt();
    if n > 1e-6 && n.is_finite() { q.map(|v| v / n) } else { [0.0, 0.0, 0.0, 1.0] }
}
/// Part `k` of the way from turn `a` to turn `b`, the short way round.
fn between(a: Q4, b: Q4, k: f32) -> Q4 {
    let d: f32 = a.iter().zip(&b).map(|(x, y)| x * y).sum();
    let s = if d < 0.0 { -1.0 } else { 1.0 };
    unit_q(std::array::from_fn(|i| a[i] + (b[i] * s - a[i]) * k))
}
/// The shortest turn that takes the direction `a` to the direction `b` (both of length 1).
fn arc(a: V3, b: V3) -> Q4 {
    let d = dot(a, b);
    if d < -0.9999 {
        let axis = unit(cross(a, if a[0].abs() < 0.9 { [1.0, 0.0, 0.0] } else { [0.0, 1.0, 0.0] })).unwrap_or([0.0, 0.0, 1.0]);
        return [axis[0], axis[1], axis[2], 0.0];
    }
    let c = cross(a, b);
    unit_q([c[0], c[1], c[2], 1.0 + d])
}

/// A turn and a place.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct X {
    pub q: Q4,
    pub t: V3,
}

impl X {
    pub const ONE: X = X { q: [0.0, 0.0, 0.0, 1.0], t: [0.0; 3] };

    /// `child`, given relative to `self`, in the space `self` is given in.
    pub fn then(self, child: X) -> X {
        X { q: qmul(self.q, child.q), t: add(self.t, rotate(self.q, child.t)) }
    }
    /// `other`, given in the same space as `self`, relative to `self`.
    pub fn relative(self, other: X) -> X {
        X { q: qmul(conj(self.q), other.q), t: rotate(conj(self.q), sub(other.t, self.t)) }
    }
    fn mix(self, to: X, k: f32) -> X {
        X { q: between(self.q, to.q, k), t: add(self.t, scale(sub(to.t, self.t), k)) }
    }
    fn sound(self) -> bool {
        let n: f32 = self.q.iter().map(|v| v * v).sum();
        (0.98..1.02).contains(&n) && self.t.iter().all(|v| v.is_finite() && v.abs() < 50.0)
    }
}

/// The arm bent so that the wrist lands on `goal`: how the upper arm turns around the shoulder `s`, the elbow's new
/// place, and how the forearm turns around it after that. The elbow stays on the side it is on.
fn bend(s: V3, e: V3, w: V3, goal: V3) -> Option<(Q4, V3, Q4)> {
    let (l1, l2) = (len(sub(e, s)), len(sub(w, e)));
    if !(0.05..1.0).contains(&l1) || !(0.05..1.0).contains(&l2) {
        return None;
    }
    let to = sub(goal, s);
    let dir = unit(to)?;
    let far = len(to).clamp((l1 - l2).abs() + 0.01, (l1 + l2) * 0.999);
    let along = ((l1 * l1 + far * far - l2 * l2) / (2.0 * far)).clamp(-l1, l1);
    let out = (l1 * l1 - along * along).max(0.0).sqrt();
    let elbow_now = sub(e, s);
    let side = unit(sub(elbow_now, scale(dir, dot(elbow_now, dir)))).or_else(|| unit(cross(dir, [1.0, 0.0, 0.0]))).or_else(|| unit(cross(dir, [0.0, 1.0, 0.0])))?;
    let elbow = add(s, add(scale(dir, along), scale(side, out)));
    let wrist = add(s, scale(dir, far));
    let upper = arc(unit(elbow_now)?, unit(sub(elbow, s))?);
    let wrist_then = add(elbow, rotate(upper, sub(w, e)));
    let fore = arc(unit(sub(wrist_then, elbow))?, unit(sub(wrist, elbow))?);
    Some((upper, elbow, fore))
}

/// Reads game memory a piece at a time without ever crashing on a bad address.
pub trait Read {
    fn bytes(&self, at: usize, len: usize) -> Option<Vec<u8>>;

    fn u32(&self, at: usize) -> Option<u32> {
        Some(u32::from_le_bytes(self.bytes(at, 4)?.try_into().ok()?))
    }
    fn ptr(&self, at: usize) -> Option<usize> {
        let p = u64::from_le_bytes(self.bytes(at, 8)?.try_into().ok()?) as usize;
        (p > 0xFFFF && p < 0x7FFF_FFFF_FFFF).then_some(p)
    }
}

/// One arm of a skeleton.
#[derive(Clone, Debug, Default, PartialEq)]
struct Arm {
    /// The bones from the root down to the upper arm's parent.
    down_to: Vec<u16>,
    /// From the upper arm to the hand, every bone on the way.
    way: Vec<u16>,
    /// The forearm's place in `way`.
    fore: usize,
    /// Every bone whose turn belongs to the arm: what hangs from the collarbone, the ones of `way` first.
    all: Vec<u16>,
    /// Bones that lie on the forearm or hand without hanging from the arm, and where they are from the forearm at rest.
    riders: Vec<(u16, X)>,
}

/// What is known of a skeleton that does not change while it is the same one.
#[derive(Clone, Debug, PartialEq)]
pub struct Rig {
    pub skeleton: usize,
    data: usize,
    bones: usize,
    parents: Vec<i16>,
    rest: Vec<X>,
    arms: [Arm; 2],
}

fn x_from(b: &[u8]) -> X {
    let f = |i: usize| f32::from_le_bytes(b[4 * i..4 * i + 4].try_into().unwrap());
    X { q: [f(0), f(1), f(2), f(3)], t: [f(4), f(5), f(6)] }
}

/// The skeleton's signature: another body, other clothes or fewer bones change it.
fn signature(mem: &impl Read, skeleton: usize) -> Option<(usize, usize, usize, usize)> {
    Some((mem.ptr(skeleton + 0x18)?, mem.u32(skeleton + 0x1D0)? as usize, mem.u32(skeleton + 0x1D4)? as usize, mem.u32(skeleton + 0x1D8)? as usize))
}

impl Rig {
    /// Whether the skeleton still is what it was.
    pub fn holds(&self, mem: &impl Read) -> bool {
        signature(mem, self.skeleton).is_some_and(|(data, _, _, active)| data == self.data && active == self.bones)
    }

    /// Reads a person's skeleton and finds the arms by the bones' ids.
    pub fn read(mem: &impl Read, skeleton: usize) -> Result<Rig, String> {
        let (data, primary, total, active) = signature(mem, skeleton).ok_or("the skeleton is not readable")?;
        if active != total && active <= MAX_BONES && total <= MAX_BONES {
            return Err(format!("only {active} of its {total} bones are in use right now"));
        }
        if active == 0 || active > MAX_BONES || primary == 0 || primary > active {
            return Err(format!("{active} bones, {primary} of the body: not a skeleton as expected"));
        }
        let parents = mem.ptr(data + 0x40).and_then(|p| mem.bytes(p, 2 * primary)).ok_or("the bones' parents are not readable")?;
        let parents: Vec<i16> = parents.chunks_exact(2).map(|b| i16::from_le_bytes([b[0], b[1]])).collect();
        let raw = mem.ptr(data + 0x28).and_then(|p| mem.bytes(p, DATA_BONE * primary)).ok_or("the bones' data is not readable")?;
        let rest: Vec<X> = raw.chunks_exact(DATA_BONE).map(x_from).collect();
        let ids: Vec<u32> = raw.chunks_exact(DATA_BONE).map(|b| u32::from_le_bytes(b[0x1C..0x20].try_into().unwrap())).collect();
        if let Some(b) = parents.iter().enumerate().position(|(i, p)| *p < -1 || *p >= i as i16) {
            return Err(format!("bone {b} has parent {}", parents[b]));
        }
        let mut at_rest: Vec<X> = Vec::with_capacity(primary);
        for b in 0..primary {
            let x = if parents[b] < 0 { rest[b] } else { at_rest[parents[b] as usize].then(rest[b]) };
            at_rest.push(x);
        }
        let mut arms = [Arm::default(), Arm::default()];
        for (arm, wanted, side) in [(0, L_ARM, "left"), (1, R_ARM, "right")] {
            let find = |id: u32, what: &str| ids.iter().position(|i| *i == id).ok_or(format!("no {side} {what} among its {primary} bones"));
            let [collar, upper, fore, hand] = [find(wanted[0], "collarbone")?, find(wanted[1], "upper arm")?, find(wanted[2], "forearm")?, find(wanted[3], "hand")?];
            let up = |mut b: usize| {
                let mut v = vec![b as u16];
                while parents[b] >= 0 {
                    b = parents[b] as usize;
                    v.push(b as u16);
                }
                v.reverse();
                v
            };
            let line = up(hand);
            let place = |b: usize| line.iter().position(|x| usize::from(*x) == b);
            let (Some(u), Some(f)) = (place(upper), place(fore)) else {
                return Err(format!("the {side} hand does not hang from the arm"));
            };
            if u == 0 || f <= u || line.len() - 1 <= f {
                return Err(format!("the {side} arm's bones are in another order"));
            }
            // What hangs from the collarbone when the arm hangs right from it, else only what hangs from the arm.
            let top = if usize::from(line[u - 1]) == collar { collar } else { upper };
            let way: Vec<u16> = line[u..].to_vec();
            let mut all = way.clone();
            all.extend((0..primary as u16).filter(|b| !way.contains(b) && usize::from(*b) != collar && up(usize::from(*b)).contains(&(top as u16))));
            if all.len() > MAX_ARM {
                return Err(format!("{} bones hang from the {side} arm", all.len()));
            }
            // On the forearm or the hand at rest, but hanging from elsewhere.
            let (e, w) = (at_rest[fore].t, at_rest[hand].t);
            let end = add(w, scale(unit(sub(w, e)).unwrap_or([0.0; 3]), 0.1));
            let line_len = len(sub(end, e)).max(0.01);
            let on = |p: V3| {
                let k = (dot(sub(p, e), sub(end, e)) / (line_len * line_len)).clamp(0.0, 1.0);
                k > 0.3 && len(sub(p, add(e, scale(sub(end, e), k)))) < RIDER_NEAR_M
            };
            let riders = (0..primary).filter(|b| !all.contains(&(*b as u16)) && on(at_rest[*b].t)).map(|b| (b as u16, at_rest[fore].relative(at_rest[b]))).collect();
            arms[arm] = Arm { down_to: line[..u].to_vec(), way, fore: f - u, all, riders };
        }
        Ok(Rig { skeleton, data, bones: active, parents, rest, arms })
    }

    pub fn describe(&self) -> String {
        let a = |k: usize| format!("{} bones, {} on it", self.arms[k].all.len(), self.arms[k].riders.len());
        format!("{} bones; left arm {}; right arm {}", self.bones, a(0), a(1))
    }
}

/// The animation frame a skeleton is about to be posed from.
///
/// The values are read and written where the game's function reads them right after, so what it may read, this may.
struct Frame<'a> {
    rig: &'a Rig,
    frame: usize,
    map: usize,
    root: X,
}

impl Frame<'_> {
    /// Where a bone's place (0) or turn (1) is in the frame; `true` when it is this bone's own.
    unsafe fn at(&self, bone: u16, what: usize) -> (usize, bool) {
        // SAFETY: the caller's frame and list, one entry a bone.
        let v = unsafe { ((self.map + ENTRY * usize::from(bone) + 2 * what) as *const u16).read_unaligned() };
        (self.frame + 4 * usize::from(v & 0x7FFF), v & 0x8000 == 0)
    }
    /// A bone relative to its parent, as the game's function will have it.
    unsafe fn local(&self, bone: u16) -> X {
        let rest = self.rig.rest[usize::from(bone)];
        // SAFETY: as in `at`.
        unsafe {
            let read = |what| {
                let v = (self.at(bone, what).0 as *const [u32; 4]).read_unaligned();
                (v != [u32::MAX; 4]).then(|| v.map(f32::from_bits))
            };
            X { q: read(1).unwrap_or(rest.q), t: read(0).map_or(rest.t, |t| [t[0], t[1], t[2]]) }
        }
    }
    /// Whether the frame has a turn for this bone alone.
    unsafe fn own_turn(&self, bone: u16, shared: &Shared) -> bool {
        // SAFETY: as in `at`.
        unsafe {
            let (at, own) = self.at(bone, 1);
            own && at & 15 == 0 && !shared.has((at - self.frame) / 16) && (at as *const [u32; 4]).read_unaligned() != [u32::MAX; 4]
        }
    }
    /// Writes a bone's own values; one that shares them with other bones, or has none, stays the game's.
    unsafe fn put(&self, bone: u16, x: X, only_bones_own: &Shared) {
        // SAFETY: as in `at`; only places the frame keeps for this bone alone.
        unsafe {
            for (what, v) in [(1, x.q), (0, [x.t[0], x.t[1], x.t[2], 0.0])] {
                let (at, own) = self.at(bone, what);
                let p = at as *mut [f32; 4];
                if !own || at & 15 != 0 || only_bones_own.has((at - self.frame) / 16) || p.cast::<[u32; 4]>().read_unaligned() == [u32::MAX; 4] {
                    continue;
                }
                // The fourth number of a place is not ours.
                let v = if what == 0 { [v[0], v[1], v[2], (*p)[3]] } else { v };
                p.write_unaligned(v);
            }
        }
    }
    unsafe fn line(&self, bones: &[u16]) -> X {
        // SAFETY: as in `at`.
        bones.iter().fold(self.root, |x, b| x.then(unsafe { self.local(*b) }))
    }
}

/// The places in a frame (counted in 16 bytes) that more than one bone reads.
struct Shared {
    twice: [u64; 256],
}

impl Shared {
    fn has(&self, slot: usize) -> bool {
        slot >= 256 * 64 || self.twice[slot / 64] >> (slot % 64) & 1 == 1
    }
    /// # Safety
    /// `map` has an entry for each of the `bones`.
    unsafe fn of(map: usize, bones: usize) -> Shared {
        let (mut once, mut twice) = ([0u64; 256], [0u64; 256]);
        for b in 0..bones {
            for what in 0..3 {
                // SAFETY: the caller's list.
                let v = unsafe { ((map + ENTRY * b + 2 * what) as *const u16).read_unaligned() };
                let slot = usize::from(v & 0x7FFF) / 4;
                let bit = 1u64 << (slot % 64);
                twice[slot / 64] |= once[slot / 64] & bit;
                once[slot / 64] |= bit;
            }
        }
        Shared { twice }
    }
}

/// An arm as it is or was: the hand in the body's own space, and every bone of the arm relative to its parent.
#[derive(Clone, Debug, PartialEq)]
struct Held {
    hand: X,
    bones: Vec<X>,
    /// Where the bones that lie on the forearm are from it, while they do.
    riders: Vec<Option<X>>,
}

impl Held {
    fn mix(&self, to: &Held, k: f32) -> Held {
        Held {
            hand: self.hand.mix(to.hand, k),
            bones: self.bones.iter().zip(&to.bones).map(|(a, b)| a.mix(*b, k)).collect(),
            riders: self.riders.iter().zip(&to.riders).map(|(a, b)| a.zip(*b).map(|(a, b)| a.mix(b, k))).collect(),
        }
    }
}

/// What the mod reckoned a buffer of the skeleton would hold after the last pass.
#[derive(Clone, Copy, Debug)]
struct Guess {
    buffer: usize,
    hands: [V3; 2],
    written: bool,
}

/// What the log is told.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Counts {
    pub poses: u32,
    pub held: u32,
    /// Comparisons of the hands' places while nothing was written, how many agreed, and the furthest off (m).
    pub looks: u32,
    pub agreed: u32,
    pub worst: f32,
    /// The same after a write: whether the game used what was put in.
    pub written_looks: u32,
    pub written_agreed: u32,
    pub written_worst: f32,
    /// Arms left to the game: they could not be bent to where the hand was, or the frame has no values of their own.
    pub refused: u32,
}

/// The hands of one person.
pub struct Hands {
    rig: Rig,
    held: [Option<Held>; 2],
    /// The arms as last put in, while they are on their way back.
    shown: [Option<Held>; 2],
    /// How much of the held arm is shown: 1 past the limit, going down to 0 after it.
    share: f32,
    guesses: [Option<Guess>; 2],
    trusted: bool,
    pub counts: Counts,
    /// Comparisons so far, for the first write.
    looks: u32,
    agreed: u32,
}

impl Hands {
    pub fn new(rig: Rig) -> Hands {
        Hands { rig, held: [None, None], shown: [None, None], share: 0.0, guesses: [None; 2], trusted: false, counts: Counts::default(), looks: 0, agreed: 0 }
    }
    pub fn rig(&self) -> &Rig {
        &self.rig
    }
    /// Whether the mod's reckoning of the arms has been seen to agree with the game's.
    pub fn trusted(&self) -> bool {
        self.trusted
    }
    /// How many comparisons were made before the first write, and how many agreed.
    pub fn trial(&self) -> (u32, u32) {
        (self.looks, self.agreed)
    }

    /// Right before the game poses the skeleton. `angle`: how far the wheel in the car is turned (radians), or `None` when
    /// the hands are to be the game's (switched off, not driving, a hand needed for something else). `dt`: ms since the
    /// last call.
    ///
    /// # Safety
    /// Called at the entry of the game's pose function for this rig's skeleton, with that function's second and third
    /// arguments.
    pub unsafe fn before_pose(&mut self, frame: usize, map: usize, angle: Option<f32>, dt: f32) {
        // SAFETY: the skeleton the game is about to pose.
        let (data, active, buffer) = unsafe {
            let at = self.rig.skeleton;
            (((at + 0x18) as *const usize).read_unaligned(), ((at + 0x1D8) as *const u32).read_unaligned() as usize, (at as *const usize).read_unaligned())
        };
        if data != self.rig.data || active != self.rig.bones || buffer < 0x1_0000 || frame < 0x1_0000 || map < 0x1_0000 || frame & 15 != 0 {
            self.held = [None, None];
            self.share = 0.0;
            self.guesses = [None; 2];
            return;
        }
        self.counts.poses += 1;
        // SAFETY: the skeleton's bones: one record a bone relative to its parent, the root, one a bone in the body's space.
        unsafe { self.compare(buffer) };
        let root = unsafe { x_at(buffer + active * BONE) };
        let root = if root.sound() { root } else { X::ONE };
        let rig = std::mem::replace(&mut self.rig, Rig { skeleton: 0, data: 0, bones: 0, parents: Vec::new(), rest: Vec::new(), arms: Default::default() });
        let f = Frame { rig: &rig, frame, map, root };
        // SAFETY: the caller's promise.
        let hands = unsafe { self.step(&f, angle, dt) };
        self.rig = rig;
        if let Some((hands, written)) = hands {
            let slot = self.guesses.iter().position(|g| g.is_some_and(|g| g.buffer == buffer)).or_else(|| self.guesses.iter().position(Option::is_none)).unwrap_or(0);
            self.guesses[slot] = Some(Guess { buffer, hands, written });
        }
    }

    /// What the last pass made of a buffer against what the mod reckoned.
    unsafe fn compare(&mut self, buffer: usize) {
        let Some(slot) = self.guesses.iter().position(|g| g.is_some_and(|g| g.buffer == buffer)) else { return };
        let Some(g) = self.guesses[slot].take() else { return };
        let mut off = 0f32;
        for (arm, want) in self.rig.arms.iter().zip(g.hands) {
            let hand = usize::from(arm.way[arm.way.len() - 1]);
            // SAFETY: the caller's buffer.
            let is = unsafe { x_at(buffer + (self.rig.bones + 1 + hand) * BONE) }.t;
            let d = len(sub(is, want));
            off = if d.is_finite() { off.max(d) } else { f32::INFINITY };
        }
        let good = off < AGREE_M;
        let c = &mut self.counts;
        if g.written {
            c.written_looks += 1;
            c.written_agreed += u32::from(good);
            c.written_worst = c.written_worst.max(off);
            return;
        }
        c.looks += 1;
        c.agreed += u32::from(good);
        c.worst = c.worst.max(off);
        if !self.trusted {
            self.looks += 1;
            self.agreed += u32::from(good);
            self.trusted = self.agreed >= AGREE_FIRST && self.agreed * 10 >= self.looks * 9;
        }
    }

    unsafe fn step(&mut self, f: &Frame, angle: Option<f32>, dt: f32) -> Option<([V3; 2], bool)> {
        let past = angle.is_some_and(|a| a.abs() > LIMIT);
        let have = self.held.iter().all(Option::is_some);
        let was = self.share;
        self.share = if past && have && self.trusted { 1.0 } else { (was - dt.max(0.0) / BACK_MS).max(0.0) };
        // SAFETY: the caller's frame.
        let mut game: [Held; 2] = unsafe { [read_arm(f, 0)?, read_arm(f, 1)?] };
        let mut places = [game[0].hand.t, game[1].hand.t];
        // Past the limit again while the hands were still on their way back: they stay where they are now.
        if self.share >= 1.0 && was > 0.0 && was < 1.0 {
            for (held, shown) in self.held.iter_mut().zip(&mut self.shown) {
                *held = shown.take().or(held.take());
            }
        }
        if self.share <= 0.0 {
            // The game's own arms, untouched. Remembered while the hands go along with the rim.
            for (held, now) in self.held.iter_mut().zip(game) {
                *held = angle.filter(|a| a.abs() <= LIMIT).map(|_| now);
            }
            return Some((places, false));
        }
        let shared = unsafe { Shared::of(f.map, f.rig.bones) };
        // Smooth at both ends.
        let k = self.share * self.share * (3.0 - 2.0 * self.share);
        for (arm, now) in game.iter_mut().enumerate() {
            let Some(held) = self.held[arm].clone() else { continue };
            let shown = if k >= 1.0 { held } else { now.mix(&held, k) };
            // SAFETY: as above.
            match unsafe { write_arm(f, arm, &shown, &shared) } {
                Some(at) => places[arm] = at,
                None => self.counts.refused += 1,
            }
            self.shown[arm] = Some(shown);
        }
        self.counts.held += 1;
        Some((places, true))
    }
}

unsafe fn x_at(at: usize) -> X {
    // SAFETY: the caller's address.
    let v = unsafe { (at as *const [f32; 7]).read_unaligned() };
    X { q: [v[0], v[1], v[2], v[3]], t: [v[4], v[5], v[6]] }
}

/// An arm as the game is about to pose it; `None` when its values make no sense.
unsafe fn read_arm(f: &Frame, arm: usize) -> Option<Held> {
    let a = &f.rig.arms[arm];
    // SAFETY: the caller's frame.
    unsafe {
        let bones: Vec<X> = a.all.iter().map(|b| f.local(*b)).collect();
        if !bones[..a.way.len()].iter().all(|x| x.sound()) {
            return None;
        }
        let collar = f.line(&a.down_to);
        let fore = bones[..=a.fore].iter().fold(collar, |x, b| x.then(*b));
        let hand = bones[a.fore + 1..a.way.len()].iter().fold(fore, |x, b| x.then(*b));
        let riders = a
            .riders
            .iter()
            .map(|(b, rest)| {
                let now = fore.relative(line_to(f, *b));
                (now.sound() && len(sub(now.t, rest.t)) < RIDER_KEPT_M).then_some(now)
            })
            .collect();
        hand.sound().then_some(Held { hand, bones, riders })
    }
}

/// A bone of the body in the body's space.
unsafe fn line_to(f: &Frame, bone: u16) -> X {
    // SAFETY: the caller's frame.
    unsafe {
        let own = f.local(bone);
        match f.rig.parents[usize::from(bone)] {
            p if p < 0 => f.root.then(own),
            p => line_to(f, p as u16).then(own),
        }
    }
}

/// Puts an arm into the frame: every bone as in `want`, the upper arm and forearm bent so that the hand is where `want`
/// has it. The hand's place then, or `None` (and nothing written) when that cannot be.
unsafe fn write_arm(f: &Frame, arm: usize, want: &Held, shared: &Shared) -> Option<V3> {
    let a = &f.rig.arms[arm];
    let way = a.way.len();
    // SAFETY: the caller's frame.
    let collar = unsafe {
        if !a.all[..way].iter().all(|b| f.own_turn(*b, shared)) {
            return None;
        }
        f.line(&a.down_to)
    };
    // The arm as held, from where the shoulder is now.
    let mut now = Vec::with_capacity(way);
    let mut x = collar;
    for b in &want.bones[..way] {
        x = x.then(*b);
        now.push(x);
    }
    let (upper, _, fore) = bend(now[0].t, now[a.fore].t, now[way - 1].t, want.hand.t)?;
    let mut own: Vec<X> = want.bones.clone();
    // Each bone on the way with its new turn, relative to its parent's new one; the lengths stay.
    let mut parent = collar;
    let mut fore_now = collar;
    for i in 0..way {
        let q = match i {
            _ if i == way - 1 => want.hand.q,
            _ if i >= a.fore => qmul(fore, qmul(upper, now[i].q)),
            _ => qmul(upper, now[i].q),
        };
        own[i].q = unit_q(qmul(conj(parent.q), q));
        parent = parent.then(own[i]);
        if i == a.fore {
            fore_now = parent;
        }
    }
    if !own[..way].iter().all(|x| x.sound()) {
        return None;
    }
    // SAFETY: the caller's frame.
    unsafe {
        for (bone, x) in a.all.iter().zip(&own) {
            if x.sound() {
                f.put(*bone, *x, shared);
            }
        }
        // In the bones' order, so that one that hangs from another finds it already in place.
        for ((bone, _), from_fore) in a.riders.iter().zip(&want.riders) {
            let (Some(from_fore), p) = (from_fore, f.rig.parents[usize::from(*bone)]) else { continue };
            if p >= 0 {
                let x = line_to(f, p as u16).relative(fore_now.then(*from_fore));
                if x.sound() {
                    f.put(*bone, x, shared);
                }
            }
        }
    }
    Some(parent.t)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// A made-up person in a car seat, its memory laid out as the game's, and the game's pose function over it.
    pub(crate) struct World {
        mem: Vec<u128>,
        lean: f32,
        pub(crate) rim: f32,
        /// Told apart: the frame as the game made it, before the mod.
        game: Vec<u128>,
        /// What the game's function does wrong on purpose, for the tests that the mod notices.
        broken: bool,
    }

    const SKEL: usize = 0;
    const DATA: usize = 0x400;
    const PARENTS: usize = 0x800;
    const BONES: usize = 0x1000;
    const MAP: usize = 0x4000;
    const FRAME: usize = 0x6000;
    const BUFFER: usize = 0x8000;
    const END: usize = 0xC000;

    // 0 root, 1 pelvis, 2 spine, 3 neck, 4 head; an arm: collarbone, upper, twist (upper), fore, roll (fore), hand, finger, helper (collar)
    const N: usize = 24;
    const L: usize = 5;
    const R: usize = 13;
    /// The watch: on the left wrist, hanging from the spine. And a thigh.
    const WATCH: usize = 21;
    const THIGH: usize = 22;
    /// A sleeve bone below the left forearm that shares its values with the thigh.
    const SLEEVE: usize = 23;

    fn table() -> (Vec<i16>, Vec<u32>, Vec<X>) {
        let t = |t: V3| X { q: X::ONE.q, t };
        let mut p = vec![-1i16, 0, 1, 2, 3];
        let mut id = vec![1u32, 2, 3, 4, 5];
        let mut x = vec![X::ONE, t([0.0, 0.0, 0.5]), t([0.0, 0.0, 0.35]), t([0.0, 0.0, 0.25]), t([0.0, 0.0, 0.1])];
        for (first, ids, side) in [(L, L_ARM, -1.0f32), (R, R_ARM, 1.0)] {
            let f = first as i16;
            p.extend([2, f, f + 1, f + 1, f + 3, f + 3, f + 5, f]);
            id.extend([ids[0], ids[1], 100 + first as u32, ids[2], 101 + first as u32, ids[3], 102 + first as u32, 103 + first as u32]);
            // At rest the arms hang out to the sides.
            x.extend([t([side * 0.05, 0.0, 0.2]), t([side * 0.13, 0.0, 0.0]), t([side * 0.1, 0.0, 0.0]), t([side * 0.28, 0.0, 0.0]), t([side * 0.2, 0.0, 0.0]), t([side * 0.26, 0.0, 0.0]), t([side * 0.09, 0.0, 0.0]), t([side * 0.1, 0.0, 0.05])]);
        }
        p.extend([2, 1, L as i16 + 3]);
        id.extend([200, 201, 202]);
        x.extend([t([-0.05 - 0.13 - 0.28 - 0.25, 0.0, 0.2 + 0.02]), t([-0.1, 0.0, 0.0]), t([-0.1, 0.02, 0.0])]);
        (p, id, x)
    }

    impl World {
        pub(crate) fn new() -> World {
            let mut w = World { mem: vec![0; END / 16], lean: 0.0, rim: 0.0, game: Vec::new(), broken: false };
            let (parents, ids, rest) = table();
            assert_eq!((parents.len(), ids.len(), rest.len()), (N, N, N));
            let base = w.base();
            w.set(SKEL, (base + BUFFER) as u64);
            w.set(SKEL + 0x18, (base + DATA) as u64);
            for at in [0x1D0, 0x1D4, 0x1D8] {
                w.set(SKEL + at, N as u32);
            }
            w.set(DATA + 0x28, (base + BONES) as u64);
            w.set(DATA + 0x40, (base + PARENTS) as u64);
            for b in 0..N {
                w.set(PARENTS + 2 * b, parents[b]);
                w.set(BONES + DATA_BONE * b, rest[b]);
                w.set(BONES + DATA_BONE * b + 0x1C, ids[b]);
                // Place and turn of each bone's own, the scale shared by all; the spine takes its default place.
                let (place, turn) = (4 + 8 * b as u16, 8 + 8 * b as u16);
                let (place, turn) = if b == SLEEVE { (4 + 8 * THIGH as u16, 8 + 8 * THIGH as u16) } else { (place, turn) };
                w.set(MAP + ENTRY * b, [place, turn, 0x8000, 0xAAAA, 0xAAAA, 0xAAAA]);
            }
            w.set(BUFFER + N * BONE, X { q: X::ONE.q, t: [0.0, 0.0, -0.4] });
            w
        }
        fn base(&self) -> usize {
            self.mem.as_ptr() as usize
        }
        fn set<T: Copy>(&mut self, at: usize, v: T) {
            assert!(at + std::mem::size_of::<T>() <= END);
            // SAFETY: inside our own memory.
            unsafe { ((self.mem.as_mut_ptr() as usize + at) as *mut T).write_unaligned(v) }
        }
        fn get<T: Copy>(&self, at: usize) -> T {
            // SAFETY: inside our own memory, plain numbers.
            unsafe { ((self.base() + at) as *const T).read_unaligned() }
        }
        /// Where the game has a hand on the rim: a quarter to three, the hand turned with the rim.
        fn on_rim(arm: usize, rim: f32) -> X {
            let a = rim + if arm == 0 { std::f32::consts::PI } else { 0.0 };
            // Right positive: seen by the driver, clockwise, around the axis pointing away from the body.
            X { q: [0.0, (rim / 2.0).sin(), 0.0, (rim / 2.0).cos()], t: [0.18 * a.cos(), 0.42, 0.62 - 0.18 * a.sin()] }
        }
        /// The game's animation for the lean and the rim: every bone's values in the frame, the hands glued to the rim.
        pub(crate) fn animate(&mut self) {
            let (parents, _, mut x) = table();
            x[1].q = [0.0, 0.05, 0.0, (1.0f32 - 0.0025).sqrt()];
            x[2].q = [0.0, (self.lean / 2.0).sin(), 0.0, (self.lean / 2.0).cos()];
            let root: X = self.get(BUFFER + N * BONE);
            let at = |x: &[X], b: usize| {
                let mut line = vec![b];
                while parents[line[line.len() - 1]] >= 0 {
                    line.push(parents[line[line.len() - 1]] as usize);
                }
                line.iter().rev().fold(root, |a, b| a.then(x[*b]))
            };
            for (arm, first) in [(0, L), (1, R)] {
                let goal = Self::on_rim(arm, self.rim);
                // Bent to begin with, so that the elbow has a side.
                x[first + 1].q = unit_q([0.0, if arm == 0 { -0.5 } else { 0.5 }, 0.0, 0.8]);
                x[first + 3].q = unit_q([0.0, 0.0, if arm == 0 { -0.6 } else { 0.6 }, 0.8]);
                let (s, e, h) = (at(&x, first + 1), at(&x, first + 3), at(&x, first + 5));
                let (upper, _, fore) = bend(s.t, e.t, h.t, goal.t).unwrap();
                let collar = at(&x, first);
                x[first + 1].q = qmul(conj(collar.q), qmul(upper, s.q));
                let u = at(&x, first + 1);
                x[first + 3].q = qmul(conj(u.q), qmul(fore, qmul(upper, e.q)));
                let f = at(&x, first + 3);
                x[first + 5].q = qmul(conj(f.q), goal.q);
                // The twist bones share the hand's turn out, the finger holds the rim, the helper follows the upper arm.
                x[first + 4].q = between(X::ONE.q, x[first + 5].q, 0.5);
                x[first + 6].q = unit_q([0.3, 0.0, 0.0, 0.9]);
                x[first + 7].q = between(X::ONE.q, x[first + 1].q, 0.3);
            }
            // The game puts the watch on the wrist of the arm it animated.
            x[WATCH] = at(&x, 2).relative(at(&x, L + 3).then(X { q: X::ONE.q, t: [-0.25, 0.0, 0.02] }));
            for (b, v) in x.iter().enumerate().filter(|(b, _)| *b != SLEEVE) {
                self.set(FRAME + 4 * (8 + 8 * b), v.q);
                self.set(FRAME + 4 * (4 + 8 * b), [v.t[0], v.t[1], v.t[2], 7.0]);
            }
            self.set(FRAME + 4 * (4 + 8 * 2), [u32::MAX; 4]);
            self.set(FRAME, [1.0f32; 4]);
            self.game = self.mem.clone();
        }
        /// The game's own function, as VISE describes it.
        pub(crate) fn pose(&mut self) {
            let (parents, _, rest) = table();
            for b in 0..N {
                let map: [u16; 6] = self.get(MAP + ENTRY * b);
                let read = |w: &World, v: u16| {
                    let raw: [u32; 4] = w.get(FRAME + 4 * usize::from(v & 0x7FFF));
                    (raw != [u32::MAX; 4]).then(|| raw.map(f32::from_bits))
                };
                let mut x = X { q: read(self, map[1]).unwrap_or(rest[b].q), t: read(self, map[0]).map_or(rest[b].t, |t| [t[0], t[1], t[2]]) };
                if self.broken {
                    x.t[2] += 0.02;
                }
                self.set(BUFFER + b * BONE, x);
                let up = if parents[b] < 0 { N } else { N + 1 + parents[b] as usize };
                let parent: X = self.get(BUFFER + up * BONE);
                self.set(BUFFER + (N + 1 + b) * BONE, parent.then(x));
            }
        }
        fn body(&self, bone: usize) -> X {
            self.get(BUFFER + (N + 1 + bone) * BONE)
        }
        fn frame(&mut self, h: &mut Hands, rim_deg: f32, on: bool) {
            self.rim = rim_deg.to_radians();
            self.animate();
            let base = self.base();
            // SAFETY: our own made-up memory.
            unsafe { h.before_pose(base + FRAME, base + MAP, on.then_some(self.rim), 1000.0 / 30.0) };
            self.pose();
        }
        /// The skeleton, the frame and the list, as the game's function gets them.
        #[cfg(windows)]
        pub(crate) fn arguments(&self) -> [usize; 3] {
            [SKEL, FRAME, MAP].map(|at| self.base() + at)
        }
        #[cfg(windows)]
        pub(crate) fn hands_at(&self) -> [V3; 2] {
            [L, R].map(|first| self.body(first + 5).t)
        }
        fn hands(&self) -> Hands {
            Hands::new(Rig::read(self, self.base() + SKEL).unwrap())
        }
        pub(crate) fn untouched(&self) -> bool {
            self.mem[FRAME / 16..BUFFER / 16] == self.game[FRAME / 16..BUFFER / 16]
        }
    }

    impl Read for World {
        fn bytes(&self, at: usize, len: usize) -> Option<Vec<u8>> {
            let from = at.checked_sub(self.base())?;
            // SAFETY: inside our own memory, checked.
            (from + len <= END).then(|| unsafe { std::slice::from_raw_parts(at as *const u8, len).to_vec() })
        }
    }

    /// At the wheel for a second, straight ahead.
    fn driving() -> (World, Hands) {
        let mut w = World::new();
        let mut h = w.hands();
        for i in 0..30 {
            w.frame(&mut h, i as f32 / 3.0, true);
            assert!(w.untouched());
        }
        assert!(h.trusted(), "{:?}", h.counts);
        (w, h)
    }

    fn off(a: V3, b: V3) -> f32 {
        len(sub(a, b))
    }

    #[test]
    fn the_arms_are_found_with_all_that_belongs_to_them() {
        let r = World::new().hands().rig;
        assert_eq!(r.arms[0].way, [6, 8, 10]);
        assert_eq!((r.arms[0].down_to.as_slice(), r.arms[0].fore), ([0u16, 1, 2, 5].as_slice(), 1));
        assert_eq!(r.arms[0].all, [6, 8, 10, 7, 9, 11, 12, 23], "twist bones, finger, the helper beside it, the sleeve");
        assert_eq!(r.arms[0].riders.iter().map(|x| x.0).collect::<Vec<_>>(), [WATCH as u16]);
        assert_eq!((r.arms[1].way.as_slice(), r.arms[1].riders.len()), ([14u16, 16, 18].as_slice(), 0));
    }

    #[test]
    fn the_arms_no_longer_cross_when_the_wheel_goes_round() {
        let (mut w, mut h) = driving();
        let mut last = [w.body(L + 5).t, w.body(R + 5).t];
        let mut stay = None;
        // Two turns to the right, back, and two to the left, at 360 degrees a second.
        let way: Vec<i32> = (10..720).step_by(12).chain((-720..720).rev().step_by(12)).chain((-720..=0).step_by(12)).collect();
        for deg in way {
            let deg = deg as f32;
            w.lean = 0.12 * (deg / 720.0);
            w.frame(&mut h, deg, true);
            let now = [w.body(L + 5).t, w.body(R + 5).t];
            assert!(now[0][0] < now[1][0] + 0.02, "at {deg} the left hand is at {:?}, the right at {:?}", now[0], now[1]);
            for k in 0..2 {
                // The rim itself moves a hand 4 cm in a frame at this speed.
                assert!(off(now[k], last[k]) < 0.06, "at {deg} hand {k} jumps {} m", off(now[k], last[k]));
            }
            if deg.abs() > 90.0 {
                let s: [V3; 2] = *stay.get_or_insert(now);
                assert!(off(s[0], now[0]) < 0.001 && off(s[1], now[1]) < 0.001, "at {deg} the hands move with the body");
                assert!(!w.untouched());
            } else {
                stay = None;
            }
            last = now;
        }
        assert!(h.counts.held > 150 && h.counts.refused == 0, "{:?}", h.counts);
        assert_eq!(h.counts.written_looks, h.counts.written_agreed, "the game took what was put in: {:?}", h.counts);
        assert_eq!(h.counts.looks, h.counts.agreed);
    }

    #[test]
    fn within_a_quarter_turn_nothing_is_written() {
        let (mut w, mut h) = driving();
        for deg in (-90..=90).chain((-90..=90).rev()) {
            w.frame(&mut h, deg as f32, true);
            assert!(w.untouched(), "at {deg}");
        }
        assert_eq!(h.counts.held, 0);
    }

    #[test]
    fn fingers_twist_bones_and_watch_stay_with_the_arm() {
        let (mut w, mut h) = driving();
        w.frame(&mut h, 88.0, true);
        let from = |w: &World, b: usize| w.body(L + 3).relative(w.body(b));
        let want: Vec<X> = [L + 4, L + 6, WATCH].iter().map(|b| from(&w, *b)).collect();
        let thigh = w.body(THIGH);
        for deg in [120.0, 200.0, 280.0, 360.0] {
            w.frame(&mut h, deg, true);
            for (b, x) in [L + 4, L + 6, WATCH].iter().zip(&want) {
                let is = from(&w, *b);
                assert!(off(is.t, x.t) < 0.001 && between(is.q, x.q, 0.5).iter().zip(&is.q).all(|(a, b)| (a.abs() - b.abs()).abs() < 0.01), "bone {b} at {deg}: {is:?}, {x:?}");
            }
            assert_eq!(w.body(THIGH), thigh, "the sleeve's values are the thigh's too: they stay the game's");
        }
    }

    #[test]
    fn the_hands_go_back_smoothly_and_the_game_has_them_again() {
        let (mut w, mut h) = driving();
        w.frame(&mut h, 50.0, true);
        // A flick: from 50 degrees to two turns between two frames, and back to 85.
        w.frame(&mut h, 700.0, true);
        let held = w.body(R + 5).t;
        assert!(off(held, World::on_rim(1, 50f32.to_radians()).t) < 0.001, "where they last were within the limit");
        let mut last = held;
        for _ in 0..6 {
            w.frame(&mut h, 85.0, true);
            let now = w.body(R + 5).t;
            assert!(off(now, last) < 0.06, "{}", off(now, last));
            last = now;
        }
        assert!(w.untouched());
        // And out again halfway back.
        w.frame(&mut h, 700.0, true);
        w.frame(&mut h, 20.0, true);
        w.frame(&mut h, 20.0, true);
        let halfway = w.body(R + 5).t;
        w.frame(&mut h, 400.0, true);
        assert!(off(w.body(R + 5).t, halfway) < 0.001, "they stay where they were on the way back");
    }

    #[test]
    fn switched_off_or_a_hand_needed_elsewhere_gives_the_arms_back() {
        let (mut w, mut h) = driving();
        w.frame(&mut h, 80.0, true);
        w.frame(&mut h, 300.0, true);
        assert!(!w.untouched());
        for _ in 0..6 {
            w.frame(&mut h, 300.0, false);
        }
        assert!(w.untouched());
        // On again with the wheel already past the limit: nothing to hold on to until it has been back once.
        w.frame(&mut h, 300.0, true);
        assert!(w.untouched());
        w.frame(&mut h, 60.0, true);
        w.frame(&mut h, 300.0, true);
        assert!(!w.untouched());
    }

    #[test]
    fn nothing_is_ever_written_when_the_reckoning_does_not_agree_with_the_game() {
        let mut w = World::new();
        w.broken = true;
        let mut h = w.hands();
        for deg in (0..720).chain((0..720).rev()) {
            w.frame(&mut h, deg as f32, true);
            assert!(w.untouched());
        }
        assert!(!h.trusted() && h.counts.agreed == 0 && h.counts.worst > 0.05, "{:?}", h.counts);
    }

    #[test]
    fn another_body_or_a_strange_skeleton_is_left_alone() {
        let (mut w, mut h) = driving();
        w.frame(&mut h, 80.0, true);
        w.set(SKEL + 0x1D8, N as u32 - 1);
        assert!(!h.rig().holds(&w));
        w.frame(&mut h, 300.0, true);
        assert!(w.untouched());
        let read = |w: &World| Rig::read(w, w.base() + SKEL).unwrap_err();
        assert!(read(&w).contains("only 23 of its 24 bones"));
        w.set(SKEL + 0x1D8, N as u32);
        w.set(BONES + DATA_BONE * (R + 5) + 0x1C, 0u32);
        assert!(read(&w).contains("no right hand"));
        w.set(PARENTS + 2 * 3, 9i16);
        assert!(read(&w).contains("bone 3 has parent 9"));
        w.set(DATA + 0x28, 0u64);
        w.set(PARENTS + 2 * 3, 2i16);
        assert!(read(&w).contains("data is not readable"));
    }

    #[test]
    fn an_arm_without_values_of_its_own_is_left_to_the_game() {
        let (mut w, mut h) = driving();
        w.frame(&mut h, 80.0, true);
        // The left forearm reads its turn where the head does.
        let head: [u16; 6] = w.get(MAP + ENTRY * 4);
        let mut fore: [u16; 6] = w.get(MAP + ENTRY * (L + 3));
        fore[1] = head[1];
        w.set(MAP + ENTRY * (L + 3), fore);
        w.frame(&mut h, 300.0, true);
        assert_eq!(h.counts.refused, 1, "the left one only");
        assert_eq!(w.get::<[u32; 4]>(FRAME + 4 * usize::from(head[1])), w.game_at(FRAME + 4 * usize::from(head[1])));
    }

    impl World {
        fn game_at(&self, at: usize) -> [u32; 4] {
            // SAFETY: inside our own copy.
            unsafe { ((self.game.as_ptr() as usize + at) as *const [u32; 4]).read_unaligned() }
        }
    }
}
