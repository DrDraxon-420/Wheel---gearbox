//! Force-feedback effects through SDL3's haptic API (run-time loaded, like the rest of `sdl`). On Windows SDL drives
//! DirectInput force feedback underneath, which is what wheel bases such as Moza's speak.
//!
//! The structs mirror SDL3's `SDL_haptic.h` (checked against the header: the effect union is 72 bytes, 8-aligned).

use std::ffi::{c_int, c_void};
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};

pub const FEATURE_CONSTANT: u32 = 1 << 0;
pub const FEATURE_SINE: u32 = 1 << 1;
pub const FEATURE_SPRING: u32 = 1 << 7;
pub const FEATURE_DAMPER: u32 = 1 << 8;
pub const FEATURE_GAIN: u32 = 1 << 16;
pub const FEATURE_AUTOCENTER: u32 = 1 << 17;
pub const FEATURE_STATUS: u32 = 1 << 18;

const TYPE_CONSTANT: u16 = 1 << 0;
const TYPE_SINE: u16 = 1 << 1;
const TYPE_SPRING: u16 = 1 << 7;
const TYPE_DAMPER: u16 = 1 << 8;
const DIRECTION_CARTESIAN: u8 = 1;
const INFINITE: u32 = u32::MAX;

#[repr(C)]
#[derive(Clone, Copy)]
struct Direction {
    kind: u8,
    dir: [i32; 3],
}

#[repr(C)]
#[derive(Clone, Copy)]
struct Constant {
    kind: u16,
    direction: Direction,
    length: u32,
    delay: u16,
    button: u16,
    interval: u16,
    level: i16,
    attack_length: u16,
    attack_level: u16,
    fade_length: u16,
    fade_level: u16,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct Periodic {
    kind: u16,
    direction: Direction,
    length: u32,
    delay: u16,
    button: u16,
    interval: u16,
    period: u16,
    magnitude: i16,
    offset: i16,
    phase: u16,
    attack_length: u16,
    attack_level: u16,
    fade_length: u16,
    fade_level: u16,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct Condition {
    kind: u16,
    direction: Direction,
    length: u32,
    delay: u16,
    button: u16,
    interval: u16,
    right_sat: [u16; 3],
    left_sat: [u16; 3],
    right_coeff: [i16; 3],
    left_coeff: [i16; 3],
    deadband: [u16; 3],
    center: [i16; 3],
}

/// `SDL_HapticEffect`: 72 bytes, 8-aligned (its custom-effect member holds a pointer).
#[repr(C)]
pub union RawEffect {
    kind: u16,
    constant: Constant,
    periodic: Periodic,
    condition: Condition,
    _size: [u64; 7],
}

/// What to play. Strengths are SDL's raw units: levels and coefficients -32768..32767, saturation 0..65535.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Effect {
    /// A steady push; positive and negative levels push opposite ways.
    Constant { level: i16 },
    /// Pulls toward `center` (a self-centering spring).
    Spring { coeff: i16, sat: u16, center: i16 },
    /// Resists fast movement.
    Damper { coeff: i16, sat: u16 },
    /// A vibration.
    Sine { period_ms: u16, magnitude: i16 },
}

impl Effect {
    /// The same effect at `factor` (0..1) of its strength.
    pub fn scaled(self, factor: f32) -> Effect {
        let f = factor.clamp(0.0, 1.0);
        let s16 = |v: i16| (f32::from(v) * f).round() as i16;
        let u16s = |v: u16| (f32::from(v) * f).round() as u16;
        match self {
            Effect::Constant { level } => Effect::Constant { level: s16(level) },
            Effect::Spring { coeff, sat, center } => Effect::Spring { coeff: s16(coeff), sat: u16s(sat), center },
            Effect::Damper { coeff, sat } => Effect::Damper { coeff: s16(coeff), sat: u16s(sat) },
            Effect::Sine { period_ms, magnitude } => Effect::Sine { period_ms, magnitude: s16(magnitude) },
        }
    }

    pub fn feature(self) -> u32 {
        match self {
            Effect::Constant { .. } => FEATURE_CONSTANT,
            Effect::Spring { .. } => FEATURE_SPRING,
            Effect::Damper { .. } => FEATURE_DAMPER,
            Effect::Sine { .. } => FEATURE_SINE,
        }
    }

    /// The C effect. `flip` reverses a constant force (a wheel's axis sign varies by device). 0.25.7: by the sign of
    /// its level, not its direction: some drivers (Simagic's) ignore the direction of a one-axis effect, so a flipped
    /// direction changed nothing there and Reverse force direction did nothing. A negative level works on every
    /// driver, and where the direction did work the two are the same force.
    pub fn to_raw(self, flip: bool) -> RawEffect {
        let still = Direction { kind: DIRECTION_CARTESIAN, dir: [1, 0, 0] };
        let dir = still;
        let flip_level = |level: i16| if flip { level.saturating_neg() } else { level };
        match self {
            Effect::Constant { level } => RawEffect {
                constant: Constant {
                    kind: TYPE_CONSTANT,
                    direction: dir,
                    length: INFINITE,
                    delay: 0,
                    button: 0,
                    interval: 0,
                    level: flip_level(level),
                    attack_length: 0,
                    attack_level: 0,
                    fade_length: 0,
                    fade_level: 0,
                },
            },
            Effect::Sine { period_ms, magnitude } => RawEffect {
                periodic: Periodic {
                    kind: TYPE_SINE,
                    direction: still,
                    length: INFINITE,
                    delay: 0,
                    button: 0,
                    interval: 0,
                    period: period_ms.max(1),
                    magnitude,
                    offset: 0,
                    phase: 0,
                    attack_length: 0,
                    attack_level: 0,
                    fade_length: 0,
                    fade_level: 0,
                },
            },
            Effect::Spring { coeff, sat, center } => RawEffect { condition: condition(TYPE_SPRING, still, coeff, sat, center) },
            Effect::Damper { coeff, sat } => RawEffect { condition: condition(TYPE_DAMPER, still, coeff, sat, 0) },
        }
    }
}

fn condition(kind: u16, direction: Direction, coeff: i16, sat: u16, center: i16) -> Condition {
    Condition {
        kind,
        direction,
        length: INFINITE,
        delay: 0,
        button: 0,
        interval: 0,
        right_sat: [sat, 0, 0],
        left_sat: [sat, 0, 0],
        right_coeff: [coeff, 0, 0],
        left_coeff: [coeff, 0, 0],
        deadband: [0, 0, 0],
        center: [center, 0, 0],
    }
}

/// The haptic entry points of SDL3 (all copied function pointers; the library must outlive them).
#[derive(Clone, Copy)]
pub struct HapticFns {
    pub init_subsystem: unsafe extern "C" fn(u32) -> bool,
    pub is_joystick_haptic: unsafe extern "C" fn(*mut c_void) -> bool,
    pub open_from_joystick: unsafe extern "C" fn(*mut c_void) -> *mut c_void,
    pub close: unsafe extern "C" fn(*mut c_void),
    pub features: unsafe extern "C" fn(*mut c_void) -> u32,
    pub create_effect: unsafe extern "C" fn(*mut c_void, *const RawEffect) -> c_int,
    pub update_effect: unsafe extern "C" fn(*mut c_void, c_int, *const RawEffect) -> bool,
    pub run_effect: unsafe extern "C" fn(*mut c_void, c_int, u32) -> bool,
    pub stop_effect: unsafe extern "C" fn(*mut c_void, c_int) -> bool,
    pub destroy_effect: unsafe extern "C" fn(*mut c_void, c_int),
    pub set_gain: unsafe extern "C" fn(*mut c_void, c_int) -> bool,
    pub set_autocenter: unsafe extern "C" fn(*mut c_void, c_int) -> bool,
    pub stop_all: unsafe extern "C" fn(*mut c_void) -> bool,
    pub get_error: unsafe extern "C" fn() -> *const std::ffi::c_char,
    /// The id-based entry points, used when a wheel's joystick driver cannot hand out its force feedback directly.
    pub list: Option<unsafe extern "C" fn(*mut c_int) -> *mut u32>,
    pub name_for_id: Option<unsafe extern "C" fn(u32) -> *const std::ffi::c_char>,
    pub open_id: Option<unsafe extern "C" fn(u32) -> *mut c_void>,
    pub free: unsafe extern "C" fn(*mut c_void),
    /// `SDL_GetHapticEffectStatus`: whether an effect is playing (devices with the status feature).
    pub status: Option<unsafe extern "C" fn(*mut c_void, c_int) -> bool>,
}

/// An effect's strength in DirectInput's units: 10000 is full, times in microseconds, angles in hundredths of a degree.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Params {
    Constant { magnitude: i32 },
    Periodic { magnitude: u32, phase: u32, period: u32 },
    Condition { offset: i32, coefficient: i32, saturation: u32 },
}

impl Effect {
    /// The same numbers SDL sends to DirectInput for this effect, so both ways feel alike.
    pub fn params(self, flip: bool) -> Params {
        let share = |v: i16| i32::from(v) * 10000 / 0x7FFF;
        // (SDL halves a saturation first: 65535 is full)
        let half = |v: u16| u32::from(v / 2) * 10000 / 0x7FFF;
        match self {
            Effect::Constant { level } => Params::Constant { magnitude: share(if flip { level.saturating_neg() } else { level }) },
            Effect::Sine { period_ms, magnitude } => Params::Periodic {
                magnitude: share(magnitude).unsigned_abs(),
                phase: if magnitude < 0 { 18000 } else { 0 },
                period: u32::from(period_ms.max(1)) * 1000,
            },
            Effect::Spring { coeff, sat, center } => Params::Condition { offset: share(center), coefficient: share(coeff), saturation: half(sat) },
            Effect::Damper { coeff, sat } => Params::Condition { offset: 0, coefficient: share(coeff), saturation: half(sat) },
        }
    }
}

/// What the wheel's driver is being asked to do. When a call into it never comes back, the watchdog's line names it.
///
/// Why (Biqjunior, 0.58.0, 2026-12-27: F8, and then not even the menu opened): the log only said "reading devices".
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u32)]
pub enum Asked {
    Nothing,
    Read,
    Open,
    Make,
    Change,
    Start,
    Status,
    Stop,
    Unload,
    StopAll,
    TakeAgain,
    LetGo,
}

const ASKED: [&str; 12] = [
    "nothing",
    "for the wheel's position and buttons",
    "to open for force",
    "to make a force",
    "to change a force",
    "to start a force",
    "whether a force still plays",
    "to stop a force",
    "to remove a force",
    "to stop every force",
    "to be taken again",
    "to let go",
];
static NOW: AtomicU32 = AtomicU32::new(0);

/// Marks what is asked until dropped; then it is again what it was before.
pub struct Asking(&'static AtomicU32, u32);

pub fn asking(what: Asked) -> Asking {
    mark(&NOW, what)
}

fn mark(on: &'static AtomicU32, what: Asked) -> Asking {
    Asking(on, on.swap(what as u32, Relaxed))
}

impl Drop for Asking {
    fn drop(&mut self) {
        self.0.store(self.1, Relaxed);
    }
}

/// What the wheel's driver is busy with right now, for the log ("" when it is not).
pub fn asked_now() -> String {
    words(&NOW)
}

fn words(on: &AtomicU32) -> String {
    match on.load(Relaxed) {
        0 => String::new(),
        n => format!("; the wheel's driver was asked {} and has not answered", ASKED.get(n as usize).copied().unwrap_or("?")),
    }
}

/// What plays effects on a wheel: SDL ([`HapticDevice`]) or DirectInput itself (`native::dinput`).
pub trait Player {
    fn name(&self) -> &str;
    /// Which way the force goes, for the log when the wheel is opened.
    fn how(&self) -> String;
    /// The same in a word.
    fn short(&self) -> &'static str;
    /// Whether an effect really plays until it is stopped. If not, it has to be started again in time.
    fn for_ever(&self) -> bool;
    fn error(&self) -> String;
    fn supports(&self, e: Effect) -> bool;
    fn create(&self, e: Effect, flip: bool) -> Result<i32, String>;
    fn update(&self, id: i32, e: Effect, flip: bool) -> bool;
    fn run(&self, id: i32) -> bool;
    fn playing(&self, id: i32) -> Option<bool>;
    fn stop(&self, id: i32);
    fn destroy(&self, id: i32);
    fn set_gain(&self, percent: i32) -> bool;
    fn stop_all(&self);
}

impl Player for HapticDevice {
    fn name(&self) -> &str {
        &self.name
    }
    fn how(&self) -> String {
        "through SDL; started again every 20 to 28 s".into()
    }
    fn short(&self) -> &'static str {
        "SDL"
    }
    fn for_ever(&self) -> bool {
        false
    }
    fn error(&self) -> String {
        self.error()
    }
    fn supports(&self, e: Effect) -> bool {
        self.supports(e)
    }
    fn create(&self, e: Effect, flip: bool) -> Result<i32, String> {
        self.create(e, flip)
    }
    fn update(&self, id: i32, e: Effect, flip: bool) -> bool {
        self.update(id, e, flip)
    }
    fn run(&self, id: i32) -> bool {
        self.run(id)
    }
    fn playing(&self, id: i32) -> Option<bool> {
        self.playing(id)
    }
    fn stop(&self, id: i32) {
        self.stop(id);
    }
    fn destroy(&self, id: i32) {
        self.destroy(id);
    }
    fn set_gain(&self, percent: i32) -> bool {
        self.set_gain(percent)
    }
    fn stop_all(&self) {
        self.stop_all();
    }
}

/// An open force-feedback device. Dropping it stops every effect and closes it.
pub struct HapticDevice {
    pub(crate) f: HapticFns,
    pub(crate) h: *mut c_void,
    pub features: u32,
    pub name: String,
}

impl HapticDevice {
    /// SDL's words for the last call that failed.
    pub fn error(&self) -> String {
        // SAFETY: SDL_GetError returns a valid NUL-terminated string.
        unsafe { std::ffi::CStr::from_ptr((self.f.get_error)()).to_string_lossy().into_owned() }
    }

    pub fn supports(&self, e: Effect) -> bool {
        self.features & e.feature() != 0
    }

    /// Uploads an effect to the device. Returns its id.
    pub fn create(&self, e: Effect, flip: bool) -> Result<i32, String> {
        let raw = e.to_raw(flip);
        // SAFETY: `raw` is a fully initialised effect that lives across the call.
        let id = unsafe { (self.f.create_effect)(self.h, &raw) };
        if id < 0 {
            Err(self.error())
        } else {
            Ok(id)
        }
    }

    pub fn update(&self, id: i32, e: Effect, flip: bool) -> bool {
        let raw = e.to_raw(flip);
        // SAFETY: as above.
        unsafe { (self.f.update_effect)(self.h, id, &raw) }
    }

    pub fn run(&self, id: i32) -> bool {
        // SAFETY: valid effect id from `create`; one iteration of an infinite effect.
        unsafe { (self.f.run_effect)(self.h, id, 1) }
    }

    /// Whether the effect is still playing; `None` when the device cannot tell.
    pub fn playing(&self, id: i32) -> Option<bool> {
        let f = self.f.status?;
        if self.features & FEATURE_STATUS == 0 {
            return None;
        }
        // SAFETY: valid effect id on an open device.
        Some(unsafe { f(self.h, id) })
    }

    pub fn stop(&self, id: i32) {
        // SAFETY: valid effect id.
        unsafe { (self.f.stop_effect)(self.h, id) };
    }

    pub fn destroy(&self, id: i32) {
        // SAFETY: valid effect id.
        unsafe { (self.f.destroy_effect)(self.h, id) };
    }

    /// Overall strength 0..100.
    pub fn set_gain(&self, percent: i32) -> bool {
        // SAFETY: plain call on an open device.
        unsafe { (self.f.set_gain)(self.h, percent.clamp(0, 100)) }
    }

    /// The device's own centering spring, 0 turns it off.
    pub fn set_autocenter(&self, percent: i32) -> bool {
        // SAFETY: plain call on an open device.
        unsafe { (self.f.set_autocenter)(self.h, percent.clamp(0, 100)) }
    }

    pub fn stop_all(&self) {
        // SAFETY: plain call on an open device.
        unsafe { (self.f.stop_all)(self.h) };
    }
}

impl Drop for HapticDevice {
    fn drop(&mut self) {
        // SAFETY: the device is open and the library is still loaded (callers keep `Sdl` alive).
        unsafe {
            (self.f.stop_all)(self.h);
            (self.f.close)(self.h);
        }
    }
}

/// A stand-in wheel for tests. It plays effects the way Biqjunior's Simagic seems to (2026-12-27): the length goes
/// through SDL's Windows conversion (milliseconds * 1000 in 32 bits), the driver keeps 16 bits of the milliseconds,
/// and an effect that ran out still says it is playing.
#[cfg(test)]
pub(crate) mod short_timer {
    use super::*;
    use std::cell::RefCell;
    use std::time::{Duration, Instant};

    #[derive(Default)]
    pub struct Wheel {
        pub now: Option<Instant>,
        /// Each effect: its kind, its length as the driver has it, and when it was last started.
        pub effects: Vec<(u16, Duration, Option<Instant>)>,
        /// Effect ids that refuse to start.
        pub refuse: Vec<i32>,
        /// The steering force it was last sent.
        pub level: i16,
        /// Every start asked for, refused ones too.
        pub runs: u32,
        /// Ids sent a new strength, in order, and ids that stopped by themselves and say so.
        pub updates: Vec<i32>,
        pub stopped: Vec<i32>,
        pub opened: u32,
        pub closed: u32,
    }

    thread_local!(pub static WHEEL: RefCell<Wheel> = RefCell::new(Wheel::default()));

    impl Wheel {
        /// Whether the effect really pushes, whatever it reports.
        pub fn pushes(&self, id: i32) -> bool {
            let (_, length, started) = self.effects[id as usize];
            started.is_some_and(|t| self.now.unwrap().saturating_duration_since(t) < length)
        }
    }

    unsafe extern "C" fn init(_: u32) -> bool {
        true
    }
    unsafe extern "C" fn yes(_: *mut c_void) -> bool {
        true
    }
    unsafe extern "C" fn open(_: *mut c_void) -> *mut c_void {
        std::ptr::null_mut()
    }
    unsafe extern "C" fn close(_: *mut c_void) {
        WHEEL.with_borrow_mut(|w| w.closed += 1);
    }
    unsafe extern "C" fn features(_: *mut c_void) -> u32 {
        u32::MAX
    }
    unsafe extern "C" fn create(_: *mut c_void, e: *const RawEffect) -> c_int {
        let (kind, length) = unsafe { ((*e).kind, (*e).constant.length) };
        let ms = length.wrapping_mul(1000) / 1000;
        WHEEL.with_borrow_mut(|w| {
            w.effects.push((kind, Duration::from_millis(u64::from(ms & 0xFFFF)), None));
            w.effects.len() as c_int - 1
        })
    }
    unsafe extern "C" fn update(_: *mut c_void, id: c_int, e: *const RawEffect) -> bool {
        WHEEL.with_borrow_mut(|w| w.updates.push(id));
        unsafe {
            if (*e).kind == TYPE_CONSTANT {
                WHEEL.with_borrow_mut(|w| w.level = (*e).constant.level);
            }
        }
        true
    }
    unsafe extern "C" fn run(_: *mut c_void, id: c_int, _: u32) -> bool {
        WHEEL.with_borrow_mut(|w| {
            w.runs += 1;
            let ok = !w.refuse.contains(&id);
            if ok {
                w.effects[id as usize].2 = w.now;
                w.stopped.retain(|s| *s != id);
            }
            ok
        })
    }
    unsafe extern "C" fn one(_: *mut c_void, _: c_int) -> bool {
        true
    }
    unsafe extern "C" fn status(_: *mut c_void, id: c_int) -> bool {
        WHEEL.with_borrow(|w| !w.stopped.contains(&id))
    }
    unsafe extern "C" fn destroy(_: *mut c_void, _: c_int) {}
    unsafe extern "C" fn error() -> *const std::ffi::c_char {
        c"not acquired".as_ptr()
    }
    unsafe extern "C" fn free(_: *mut c_void) {}

    /// A fresh stand-in wheel at `now`.
    pub fn plug_in(now: Instant) -> HapticDevice {
        WHEEL.set(Wheel { now: Some(now), opened: 1, ..Wheel::default() });
        let f = HapticFns {
            init_subsystem: init,
            is_joystick_haptic: yes,
            open_from_joystick: open,
            close,
            features,
            create_effect: create,
            update_effect: update,
            run_effect: run,
            stop_effect: one,
            destroy_effect: destroy,
            set_gain: one,
            set_autocenter: one,
            stop_all: yes,
            get_error: error,
            list: None,
            name_for_id: None,
            open_id: None,
            free,
            status: Some(status),
        };
        HapticDevice { f, h: std::ptr::null_mut(), features: u32::MAX, name: "stand-in".into() }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::mem::{align_of, offset_of, size_of};

    #[test]
    fn layouts_match_sdl3s_header() {
        assert_eq!(size_of::<Direction>(), 16);
        assert_eq!(size_of::<Constant>(), 40);
        assert_eq!(offset_of!(Constant, direction), 4);
        assert_eq!(offset_of!(Constant, length), 20);
        assert_eq!(offset_of!(Constant, level), 30);
        assert_eq!(size_of::<Periodic>(), 48);
        assert_eq!(offset_of!(Periodic, period), 30);
        assert_eq!(offset_of!(Periodic, magnitude), 32);
        assert_eq!(size_of::<Condition>(), 68);
        assert_eq!(offset_of!(Condition, right_sat), 30);
        assert_eq!(offset_of!(Condition, right_coeff), 42);
        assert_eq!(offset_of!(Condition, deadband), 54);
        assert_eq!(offset_of!(Condition, center), 60);
        // the C union: largest member is the condition effect (68 bytes), 8-aligned because the custom effect holds a
        // pointer, so 72 bytes
        assert_eq!(size_of::<RawEffect>(), 72);
        assert_eq!(align_of::<RawEffect>(), 8);
    }

    #[test]
    fn effects_convert_with_the_right_type_tags() {
        unsafe {
            let c = Effect::Constant { level: 1234 }.to_raw(false);
            assert_eq!((c.constant.kind, c.constant.level, c.constant.direction.dir[0]), (1, 1234, 1));
            let flipped = Effect::Constant { level: 1234 }.to_raw(true);
            assert_eq!((flipped.constant.direction.dir[0], flipped.constant.level), (1, -1234), "flipped by the level's sign");
            assert_eq!(Effect::Constant { level: -32768 }.to_raw(true).constant.level, 32767);
            let s = Effect::Spring { coeff: 100, sat: 2000, center: -5 }.to_raw(false);
            assert_eq!((s.condition.kind, s.condition.right_coeff[0], s.condition.left_sat[0], s.condition.center[0]), (128, 100, 2000, -5));
            let d = Effect::Damper { coeff: 7, sat: 9 }.to_raw(false);
            assert_eq!(d.condition.kind, 256);
            let v = Effect::Sine { period_ms: 0, magnitude: 50 }.to_raw(false);
            assert_eq!((v.periodic.kind, v.periodic.period, v.periodic.magnitude), (2, 1, 50));
        }
    }

    /// 0.58.0: sent past SDL, a force must be as strong and point the same way as through it.
    #[test]
    fn directinput_gets_the_numbers_sdl_would_send() {
        assert_eq!(Effect::Constant { level: 32767 }.params(false), Params::Constant { magnitude: 10000 });
        assert_eq!(Effect::Constant { level: 32767 }.params(true), Params::Constant { magnitude: -10000 });
        assert_eq!(Effect::Constant { level: -12345 }.params(false), Params::Constant { magnitude: -3767 }, "rounded toward 0, as in C");
        assert_eq!(Effect::Spring { coeff: 32767, sat: 65535, center: -32767 }.params(true), Params::Condition { offset: -10000, coefficient: 10000, saturation: 10000 }, "never flipped");
        assert_eq!(Effect::Damper { coeff: 100, sat: 2001 }.params(false), Params::Condition { offset: 0, coefficient: 30, saturation: 305 });
        assert_eq!(Effect::Sine { period_ms: 25, magnitude: -32767 }.params(false), Params::Periodic { magnitude: 10000, phase: 18000, period: 25000 });
    }

    #[test]
    fn what_the_wheel_was_asked_is_named_until_it_answers() {
        // (a mark of its own: other tests drive stand-in wheels at the same time)
        static MARK: AtomicU32 = AtomicU32::new(0);
        assert_eq!(words(&MARK), "");
        {
            let _outer = mark(&MARK, Asked::LetGo);
            assert_eq!(words(&MARK), "; the wheel's driver was asked to let go and has not answered");
            {
                let _a = mark(&MARK, Asked::Stop);
                let _a = mark(&MARK, Asked::StopAll);
                assert!(words(&MARK).contains("asked to stop every force and"));
            }
            assert!(words(&MARK).contains("asked to let go and"), "what is around it again");
        }
        assert_eq!(words(&MARK), "");
        assert!(ASKED[Asked::Read as usize].starts_with("for the wheel's position"));
        assert_eq!(ASKED.len(), Asked::LetGo as usize + 1);
    }

    #[test]
    fn scaling_changes_strength_and_never_exceeds_the_original() {
        let e = Effect::Spring { coeff: 20000, sat: 40000, center: 7 };
        assert_eq!(e.scaled(0.5), Effect::Spring { coeff: 10000, sat: 20000, center: 7 });
        assert_eq!(e.scaled(0.0), Effect::Spring { coeff: 0, sat: 0, center: 7 });
        assert_eq!(e.scaled(5.0), e);
        assert_eq!(Effect::Constant { level: -10000 }.scaled(0.3), Effect::Constant { level: -3000 });
    }
}
