//! The drift score of the car you drive, and the tandem partner: a car that follows a route you recorded, through its
//! checkpoints, driven the way you drove it (`crate::redrive`, its controls worked through `reins`), or by the game's own
//! driver where that is not possible. Everything goes through the game's own natives on its script thread and the mod's
//! hooks; nothing is written into the game's memory. The rules are in `crate::score` and `crate::tandem`.
//!
//! The partner's car is a copy of yours, or one that stands there already (the one you got out of last, or the nearest).
//! Its driver is made for the job (`make`); where that is not possible, someone who was already walking about.

use std::path::{Path as FilePath, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};
use std::sync::Mutex;

use super::natives::{self, Native};
use super::overlay::{self, Live};
use super::make::{self, Job, No};
use super::reins::{self, Pull, Reins, Steers, Stop, Turns, Ways};
use super::{gearbox, image, last_step, log, steer, tick, trace};
use crate::make::{Dress, Fit, Kind, Task, RACERS};
use crate::redrive::{Car, Freedom, Kind as CarKind, Redrive};
use crate::unstuck::{Spot, Unstuck, Word};
use crate::score::{self, Event, Keeper, Now, Why, MPH};
use crate::tandem::{entities, flat, turn, Ask, Follower, How, Path, Recorder, Recording, Route, Rows, MOST_ENTITIES, P3};

type Ent = [u64; 2];
const NONE: Ent = [0, 0];

#[cfg(not(test))]
use parts as sight;
#[cfg(test)]
use tests::world as sight;

// ---- from the device thread
pub static SCORE_ON: AtomicBool = AtomicBool::new(true);
/// The partner's speed, percent of the recorded.
pub static SPEED: AtomicU32 = AtomicU32::new(100);
/// The partner drives a copy of your car, not one that stands there.
pub static COPY: AtomicBool = AtomicBool::new(true);
static ASKED: Mutex<Vec<Ask>> = Mutex::new(Vec::new());

pub fn ask(a: Ask) {
    if let Ok(mut q) = ASKED.lock() {
        if q.len() < 8 {
            q.push(a);
        }
    }
}

// ---- to the device thread
static ROWS: Mutex<Option<Rows>> = Mutex::new(None);
/// A route recorded and not saved yet.
static TO_SAVE: Mutex<Option<Route>> = Mutex::new(None);

/// What the menu's buttons stand at.
pub fn rows() -> Rows {
    ROWS.lock().ok().and_then(|r| r.clone()).unwrap_or_else(|| Rows { record: "start".into(), car: "make it".into(), go: "start".into() })
}

pub const ROUTE_FILE: &str = "drift-route.json";

/// The saved route, at the start (the device thread's: files never wait on the game's thread).
pub fn load(dir: &FilePath) {
    let at = dir.join(ROUTE_FILE);
    let Ok(text) = std::fs::read_to_string(&at) else { return };
    let read = serde_json::from_str::<Route>(&text).ok().and_then(|mut r| {
        let turned = r.right_way_round();
        Path::new(&r).map(|p| (p, turned, r.start_is_made_up()))
    });
    match read {
        Some((p, turned, made_up)) => {
            if turned {
                log::line(format!("tandem: this route was recorded with the front wheels' left and right swapped (0.42.0 to 0.44.0); put right, no need to record it again; {}", side(&p)));
            }
            log::line(format!("tandem: the saved route, {:.0} m{}, {} checkpoints{}", p.length(), if p.looped { ", a lap" } else { "" }, p.checkpoints(), if p.has_how() { "" } else { "; recorded before 0.42.0, without how you drove it: record it again for a partner that drives like you" }));
            if made_up {
                log::line("tandem: this lap is from before 0.44.4: the speed over its first metres is not the one you drove, and the partner runs wide there. Record it again");
            }
            if let Ok(mut s) = STATE.lock() {
                s.route = Some(p);
            }
        }
        None => log::line(format!("tandem: {} is not a route; record a new one", at.display())),
    }
}

/// The gears of a recording, for the log.
fn geared(p: &Path) -> String {
    match p.gears() {
        (known, _) if known < 0.5 => "without your gears (they could not be read, or the route is from before 0.44.3)".into(),
        (_, 0) => format!("in one gear ({}) with your clutch", p.how(p.length() / 2.0).map_or(0, |d| d.how.gear)),
        (_, n) => format!("with your {n} shifts and your clutch"),
    }
}

/// The tyres of a recording, for the log.
fn tyres(p: &Path) -> &'static str {
    match p.drift_tyres {
        Some(true) => "on drift tyres",
        Some(false) => "on normal tyres",
        None => "on tyres it does not know",
    }
}

/// Whether the recorded front wheels point where the car went, for the log.
fn side(p: &Path) -> String {
    p.front_agrees().map_or("too few bends to say whether its front wheels point the right way".into(), |a| {
        // (a driver who hardly countersteers is at about half: it says how he drives, not which way round the angle is)
        format!("its front wheels point where the car went in {:.0}% of the bends and slides{}", a * 100.0, if a < 0.7 { " (little countersteer: the partner steers its own way)" } else { "" })
    })
}

/// Where a lap goes round, for the log.
fn seam(p: &Path) -> String {
    match (p.looped, p.run_up(), p.how(0.0)) {
        (false, ..) => String::new(),
        (true, Some((_, joins)), Some(d)) => format!("; it goes round {joins:.0} m past where you set off, at {:.0} mph and {:.0} deg; your pulling away is kept for the partner's start", d.speed * MPH, d.slide.abs().to_degrees()),
        (true, Some((_, joins)), None) => format!("; it goes round {joins:.0} m past where you set off"),
        (true, None, Some(d)) if d.speed > 8.0 => format!("; it goes round right where you set off, at {:.0} mph and {:.0} deg", d.speed * MPH, d.slide.abs().to_degrees()),
        (true, None, _) => "; it goes round right where you set off, as slow as you were there (drive on past the start until it says recorded, and it goes round at speed)".into(),
    }
}

/// Saves a route recorded since the last call, and the rows of partner-data.csv.
pub fn save(dir: &PathBuf) {
    trace::save(dir);
    let Some(route) = TO_SAVE.try_lock().ok().and_then(|mut r| r.take()) else { return };
    let at = dir.join(ROUTE_FILE);
    let written = serde_json::to_string(&route).map_err(|e| e.to_string()).and_then(|t| std::fs::write(&at, t).map_err(|e| e.to_string()));
    log::line(match written {
        Ok(()) => format!("tandem: route saved to {}", at.display()),
        Err(e) => format!("tandem: the route could not be saved ({e}); it lasts until the game closes"),
    });
}

// ------------------------------------------------------------------------------------------------ the game's cars, read

/// What is read of a car's own data (the car map's). The tests put a small world of their own in its place.
#[cfg_attr(test, allow(dead_code))]
mod parts {
    use super::super::reins::Ways;
    use super::super::{carmap, gearbox, handling, tick, vehicle};
    use super::{Ent, Wheels, NO_WHEELS, SLIDES};

    /// The object of the car you drive, 0 until it is found.
    pub fn yours() -> usize {
        tick::my_car() as usize
    }

    /// Where the controls of a car go in, by its handle and its object.
    ///
    /// # Safety
    /// On the game's script thread, inside its update.
    pub unsafe fn ways(handle: Ent, ent: usize) -> Option<Ways> {
        // SAFETY: the caller's promise.
        let (_, inputs, table) = unsafe { vehicle::locate(handle) }?;
        let wheels = carmap::wheel_part(ent).ok()?.0;
        let gearbox = carmap::gearbox_of(ent).ok()?;
        (table != 0).then_some(Ways { wheels: wheels as u64, gearbox: gearbox as u64, inputs: inputs as u64 })
    }

    /// Whether a car is on the game's reduced grip, whoever switched it on.
    pub fn reduced_grip(ent: usize) -> Option<bool> {
        carmap::reduced_grip(ent)
    }

    /// Your gear (1 = first, 0 not known, reverse or neutral), your clutch (0..1 pressed) and the engine's rpm.
    pub fn your_box() -> (i8, f32, u32) {
        let r = gearbox::reading();
        (if (1..=16).contains(&r.gear) { r.gear as i8 } else { 0 }, gearbox::clutch_pressed_share(), r.rpm)
    }

    /// The four tyres, for partner-data.csv.
    pub fn tyres(ent: usize) -> Option<[super::trace::Tyre; 4]> {
        let w = carmap::wheels(ent).ok().filter(|w| w.len() >= 4)?;
        Some([0, 1, 2, 3].map(|i: usize| [w[i].spin * w[i].radius, w[i].side_slip, w[i].fwd_slip, w[i].load, w[i].fy]))
    }

    /// Where the front tyres of the car you drive grip most, radians; the copy has the same.
    pub fn peak() -> Option<f32> {
        carmap::tyre_peak_slip()
    }

    /// Your car: its name, its wheels' front share and its handling's number.
    pub fn own_car() -> Option<(String, Option<f32>, Option<f32>)> {
        let ent = tick::vehicle_object() as usize;
        if ent == 0 || carmap::vehicle_kind() != 1 {
            return None;
        }
        let (wheels, number) = shares(ent);
        Some((crate::cars::label(carmap::current_model()), wheels, number))
    }

    pub fn own_rear_slides() -> bool {
        carmap::smoke_tyres()[2..].iter().any(|t| t.on_ground && t.side.abs() >= SLIDES)
    }

    pub fn shares(ent: usize) -> (Option<f32>, Option<f32>) {
        (carmap::front_share(ent), handling::drive_of(ent).ok().and_then(handling::read_drive).map(|d| d.front_bias))
    }

    /// A car by its handle: its object, whether it has the part that takes inputs, its name.
    ///
    /// # Safety
    /// On the game's script thread, inside its update.
    pub unsafe fn car(handle: Ent) -> Result<(usize, bool, String), String> {
        // SAFETY: the caller's promise.
        let (ent, _, table) = unsafe { vehicle::locate(handle) }.ok_or("that car could not be read")?;
        let count = carmap::wheels(ent).map(|w| w.len()).map_err(|e| format!("that car's wheels could not be read ({e})"))?;
        if count < 4 {
            return Err("that is not a car".into());
        }
        Ok((ent, table != 0, carmap::model_of(ent).map_or("a car".into(), crate::cars::label)))
    }

    pub fn look(ent: usize) -> Wheels {
        let Some(w) = carmap::wheels(ent).ok().filter(|w| w.len() >= 4) else { return NO_WHEELS };
        let rear = &w[2..4];
        let both = |i: usize| (w[i].spin * w[i].radius + w[i + 1].spin * w[i + 1].radius) / 2.0;
        Wheels {
            rims: Some([both(0), both(2)]).filter(|r| r.iter().all(|v| v.is_finite())),
            rear_rim: rear.iter().map(|x| (x.spin * x.radius).abs()).fold(f32::INFINITY, f32::min),
            front: carmap::angle_left((w[0].steer + w[1].steer) / 2.0),
            rear_slides: rear.iter().any(|x| x.contact > 0 && x.side_speed.abs() >= SLIDES),
        }
    }
}

// ------------------------------------------------------------------------------------------------ the game thread

/// Your own car's score.
struct Mine {
    car: Ent,
    name: String,
    /// The front drive share, once read; when it was last looked for, and how often.
    share: Option<f32>,
    asked: u64,
    asks: u32,
    keeper: Keeper,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Phase {
    /// Stands with its brakes on.
    Standing,
    /// Put on the route; goes at this time.
    Counting(u64),
    Driving,
}

struct Partner {
    car: Ent,
    driver: Ent,
    /// The car's object, for reading its wheels, and whether it has the part that takes inputs.
    ent: usize,
    takes_inputs: bool,
    name: String,
    /// Whether we took the car from the game's own traffic, to be given back.
    took_car: bool,
    /// Made by us, to be removed again.
    made_car: bool,
    made_driver: bool,
    /// Your car's parts going on the copy, and its dirt.
    dress: Option<(Dress, Option<f32>)>,
    /// The extra power your car had from this mod; when last given.
    power: (f32, u64),
    share: f32,
    phase: Phase,
    follower: Follower,
    keeper: Keeper,
    /// Your points when the run began, for the comparison.
    yours_from: f32,
    /// The mod's hands on its controls; whether the steering arrives; the first handbrake pull.
    reins: Reins,
    steers: Steers,
    /// The steering check was made while it rolled too.
    rolled: bool,
    pull: Pull,
    /// Whether it turns the way it is steered; the first press of the brake.
    turns: Turns,
    stop: Stop,
    hands: Hands,
    /// The controls as last worked.
    last: crate::redrive::Hands,
    /// When it was last told where it is, for the log.
    told: u64,
    /// Where it was made, until that is checked.
    made_at: Option<P3>,
    /// Drift tyres are on it, and when last given.
    grip: Option<u64>,
    ordered: u64,
    /// When it was taken (getting its driver in may take a moment), and when it was last looked after.
    taken: u64,
    looked: u64,
    wheels_at: u64,
    wheels: Wheels,
    /// Seconds it has not moved though it should; how often it was put back; waiting for you.
    stuck: f32,
    put_back: u32,
    waiting: bool,
    /// It could not get itself free.
    gave_up: bool,
    put_at: Option<(u64, P3)>,
    /// On your pulling away, before the lap.
    pulls_away: bool,
    /// Gets itself free when it is stuck.
    unstuck: Unstuck,
    /// Seconds it has been back on the line, ready to be taken over.
    calm: f32,
    leg: Leg,
}

/// Who drives the partner's car.
enum Hands {
    /// The mod, as in the recording.
    Ours(Redrive),
    /// The game's own driver until it is back on the line: the mod lost the car.
    Back,
    /// The game's own driver, all along.
    Games,
}

/// What the partner did since the last checkpoint.
#[derive(Clone, Copy, Default)]
struct Leg {
    seconds: f32,
    /// Seconds driven as recorded, and your angle and speed there.
    ours: f32,
    your_deg: f32,
    your_speed: f32,
    lost: u32,
    speed: f32,
    deg: f32,
    most_deg: f32,
    most_off: f32,
    /// The steering help: how far its front wheels were from where you had yours, radians times seconds; seconds of it with
    /// all the push the front tyres have; and seconds in a lower gear than you drove.
    help: f32,
    pushed: f32,
    lower: f32,
    /// Seconds it slowed down, being wide of the line.
    wide: f32,
}

/// The partner's wheels, a few times a second.
#[derive(Clone, Copy)]
struct Wheels {
    /// The tyres' speed over the road, m/s, front and rear, each the middle of its two.
    rims: Option<[f32; 2]>,
    /// The slower one at the rear.
    rear_rim: f32,
    /// The front wheels' angle, radians, positive left.
    front: f32,
    rear_slides: bool,
}
const NO_WHEELS: Wheels = Wheels { rims: None, rear_rim: f32::NAN, front: f32::NAN, rear_slides: false };

/// A partner on its way: its car first, then its driver.
struct Making {
    /// Your car, to be copied. `None` when a car that stands there was taken.
    copy: Option<Original>,
    car: Ent,
    how: String,
    step: Step,
    since: u64,
    /// When its model was last asked for; every model asked for is let go of in the end.
    asked: u64,
    models: Vec<u64>,
    racer: usize,
    /// "Partner drives" was pressed already.
    go: bool,
}
struct Original {
    car: Ent,
    model: u64,
    parts: Option<Vec<u32>>,
    dirt: Option<f32>,
    power: f32,
}
enum Step {
    CarModel,
    Car(Job),
    DriverModel,
    Driver(Job),
}
/// How far it is.
enum Got {
    Busy,
    Driver { who: Ent, made: bool },
}

/// Someone or something we made, on its way out.
struct Leaving {
    who: Ent,
    person: bool,
    since: u64,
    asked: u64,
    tries: u32,
}

struct State {
    last: u64,
    mine: Mine,
    /// The car you drive or drove last, and the one before it.
    cars: [Ent; 2],
    route: Option<Path>,
    recorder: Option<Recorder>,
    /// When your tyres were last looked at while recording.
    tyres_at: u64,
    partner: Option<Partner>,
    making: Option<Making>,
    leaving: Vec<Leaving>,
    /// Asked of the game and not wanted any more before it was there.
    late: Vec<Job>,
    rows_at: u64,
}

static STATE: Mutex<State> = Mutex::new(State {
    last: 0,
    mine: Mine { car: NONE, name: String::new(), share: None, asked: 0, asks: 0, keeper: Keeper::NEW },
    cars: [NONE; 2],
    route: None,
    recorder: None,
    tyres_at: 0,
    partner: None,
    making: None,
    leaving: Vec::new(),
    late: Vec::new(),
    rows_at: 0,
});

/// The partner is taken over again where the recording stays under this angle, radians; or after so many seconds on the line.
const CALM: f32 = 0.52;
const CALM_WAIT: f32 = 2.5;
/// The game's driver brings it back no faster than this, m/s, while it is off the line.
const COMES_BACK: f32 = 10.0;

/// How fast a rear tyre must slide sideways to count as sliding, m/s.
const SLIDES: f32 = 1.2;

fn bits(v: f32) -> u64 {
    u64::from(v.to_bits())
}
fn cells(p: P3) -> [u64; 2] {
    [bits(p[0]) | bits(p[1]) << 32, bits(p[2])]
}
const DRIVER_SEAT: u64 = 0xFFFF_FFFF;

/// A native on an entity. `None` when it is missing in this game.
unsafe fn on(e: Ent, n: Native, extra: &[u64]) -> Option<[u64; 4]> {
    let mut args = [0u64; 12];
    args[..2].copy_from_slice(&e);
    let len = 2 + extra.len().min(10);
    args[2..len].copy_from_slice(&extra[..len - 2]);
    // SAFETY: the caller's promise (the game's script thread); the arguments are as listed in `natives`.
    unsafe { natives::call(n, &args[..len]) }
}
unsafe fn yes(e: Ent, n: Native, extra: &[u64]) -> bool {
    // SAFETY: as above.
    unsafe { on(e, n, extra) }.is_some_and(|r| r[0] as u8 != 0)
}
unsafe fn place(e: Ent) -> Option<P3> {
    // SAFETY: as above; entity, alive; a vector back.
    unsafe { on(e, Native::GET_ENTITY_COORDS, &[1]) }.map(natives::vec3).filter(|p| p.iter().all(|v| v.is_finite()) && *p != [0.0; 3])
}
unsafe fn me() -> Option<Ent> {
    // SAFETY: as above; no arguments, an entity back.
    unsafe { natives::call(Native::PLAYER_PED_ID, &[]) }.map(|r| [r[0], r[1]]).filter(|e| *e != NONE)
}
unsafe fn driver_of(car: Ent) -> Ent {
    // SAFETY: as above; vehicle, seat; an entity back.
    unsafe { on(car, Native::GET_PED_IN_VEHICLE_SEAT, &[DRIVER_SEAT]) }.map_or(NONE, |r| [r[0], r[1]])
}
/// Forward and sideways speed, m/s.
unsafe fn speeds(car: Ent) -> Option<(f32, f32)> {
    // SAFETY: as above; entity, relative to the car; a vector back.
    let [side, forward, _] = natives::vec3(unsafe { on(car, Native::GET_ENTITY_SPEED_VECTOR, &[1]) }?);
    (side.is_finite() && forward.is_finite() && side.abs() < 200.0 && forward.abs() < 200.0).then_some((forward, side))
}

unsafe fn heading_of(e: Ent) -> f32 {
    // SAFETY: as above; an entity; radians back.
    unsafe { on(e, Native::GET_ENTITY_HEADING, &[]) }.map(|r| f32::from_bits(r[0] as u32)).filter(|h| h.is_finite()).unwrap_or(0.0)
}

/// Every tick; `car` is the vehicle the player drives, [0, 0] when none.
///
/// # Safety
/// On the game's script thread, inside its update.
pub unsafe fn update(car: Ent, now: u64) {
    let Ok(mut st) = STATE.try_lock() else { return };
    let st = &mut *st;
    let real = now.saturating_sub(st.last) as f32 / 1000.0;
    st.last = now;
    let dt = real * super::drift::time_scale();
    if car != NONE && car != st.cars[0] {
        st.cars = [car, st.cars[0]];
    }
    // SAFETY: the caller's promise, for each.
    unsafe {
        mine(&mut st.mine, car, now, dt);
        record(st, car, dt.min(0.25), now);
        let asked = ASKED.try_lock().map(|mut q| std::mem::take(&mut *q)).unwrap_or_default();
        for a in asked {
            press(st, a, car, now);
        }
        bring(st, car, now);
        partner(st, car, now, dt);
        clear(st, now);
    }
    if now.saturating_sub(st.rows_at) >= 200 {
        st.rows_at = now;
        if let Ok(mut r) = ROWS.try_lock() {
            *r = Some(describe(st));
        }
    }
}

fn describe(st: &State) -> Rows {
    Rows {
        record: match (&st.recorder, &st.route) {
            (Some(r), _) if r.length() > 0.0 => format!("stop ({:.0} m)", r.length()),
            (Some(_), _) => "drive off".into(),
            (None, Some(p)) => format!("again (now {:.0} m{})", p.length(), if p.looped { ", a lap" } else { "" }),
            (None, None) => "start".into(),
        },
        car: match (&st.partner, &st.making) {
            (Some(p), _) => p.name.clone(),
            (None, Some(_)) => "on its way".into(),
            (None, None) if COPY.load(Relaxed) => "make it".into(),
            (None, None) => "take it".into(),
        },
        go: match st.partner.as_ref().map(|p| p.phase) {
            None => "no partner yet".into(),
            Some(Phase::Standing) => "start".into(),
            Some(_) => "stop".into(),
        },
    }
}

fn say(text: impl Into<String>, seconds: f32) {
    overlay::message(text, seconds);
}

// ---- your own score

unsafe fn mine(m: &mut Mine, car: Ent, now: u64, dt: f32) {
    if car != m.car {
        if let Some(e) = m.keeper.leave() {
            tell(e, "drift", &m.name, m.share.unwrap_or(0.0), &m.keeper, None);
        }
        (m.car, m.share, m.asked, m.asks) = (car, None, now, 0);
    }
    if car == NONE || !SCORE_ON.load(Relaxed) {
        m.keeper.leave();
        return;
    }
    if m.share.is_none() {
        // once a car: the wheels' shares move in rain and with the handbrake
        if now.saturating_sub(m.asked) < 500 {
            return;
        }
        m.asked = now;
        m.asks += 1;
        // The wheels' shares do not add up while the handbrake is on: five seconds for that, then without them.
        if let Some((name, wheels, number)) = sight::own_car().filter(|c| c.1.is_some() || m.asks >= 10) {
            m.share = Some(share_of("drift score", wheels, number));
            m.name = name;
        }
        return;
    }
    let share = m.share.unwrap_or(0.0);
    let telemetry = |i: usize| f32::from_bits(tick::TELEM[i].load(Relaxed));
    let rear_slides = telemetry(4) < 0.5 && sight::own_rear_slides();
    let (forward, side) = (telemetry(0), telemetry(1));
    if let Some(e) = m.keeper.step(Now { dt, forward, side, rear_slides }, share) {
        tell(e, "drift", &m.name, share, &m.keeper, Some(Live::Score));
    } else if let Some(c) = m.keeper.live().filter(|c| c.seconds >= 0.4) {
        overlay::live(Live::Score, format!("drift {:.0}   {:.0} deg   {:.0} mph", c.points, score::slide_deg(forward, side).abs(), forward.hypot(side) * MPH), 0.6);
    }
}

/// The front drive share for the score, from what the wheels and the handling say.
fn share_of(what: &str, wheels: Option<f32>, number: Option<f32>) -> f32 {
    let share = score::front_drive(wheels, number);
    log::line(format!(
        "{what}: front drive {:.0}% (its wheels say {}, its handling {}): full angle points at {:.0} deg",
        share * 100.0,
        wheels.map_or("nothing".into(), |w| format!("{:.0}%", w * 100.0)),
        number.map_or("nothing".into(), |n| format!("{n:.2}")),
        score::target_deg(share)
    ));
    share
}

/// A chain's end: on screen where it has a line, and in the log when it was more than a twitch.
fn tell(e: Event, who: &str, car: &str, share: f32, k: &Keeper, screen: Option<Live>) {
    let (c, lost) = match e {
        Event::Banked(c) => (c, None),
        Event::Lost(c, why) => (c, Some(if why == Why::Spin { "spun" } else { "crashed" })),
    };
    if c.seconds < 0.8 {
        return;
    }
    if let Some(slot) = screen {
        overlay::live(
            slot,
            match lost {
                Some(why) => format!("{who}: {why}, {:.0} points lost", c.points),
                None if c.points >= k.best => format!("{who}: {:.0} points, the best yet", c.points),
                None => format!("{who}: {:.0} points (best {:.0})", c.points, k.best),
            },
            3.0,
        );
    }
    log::line(format!(
        "{who} score: {car}, front drive {:.0}%: {:.0} points{} ({:.0} without the balance), {:.1} s at {:.0} deg (most {:.0}) and {:.0} mph",
        share * 100.0,
        c.points,
        lost.map_or(String::new(), |w| format!(" LOST, {w}")),
        c.plain,
        c.seconds,
        c.mean_deg(),
        c.best_deg,
        c.mean_mph()
    ));
}

// ---- the route

unsafe fn record(st: &mut State, car: Ent, dt: f32, now: u64) {
    let Some(r) = st.recorder.as_mut() else { return };
    if car != NONE && now.saturating_sub(st.tyres_at) >= 500 {
        st.tyres_at = now;
        if let Some(drift) = sight::reduced_grip(sight::yours()) {
            r.tyres(drift);
        }
    }
    let end = if car == NONE {
        r.finish()
    } else {
        // SAFETY: the caller's promise.
        let Some(at) = (unsafe { place(car) }) else { return };
        let telemetry = |i: usize| f32::from_bits(tick::TELEM[i].load(Relaxed));
        let (forward, side) = (telemetry(0), telemetry(1));
        let speed = forward.hypot(side);
        // SAFETY: the caller's promise.
        let driven = unsafe { how(car, telemetry(3)) };
        r.driven(driven);
        if let Some(h) = driven.filter(|_| r.length() > 0.0) {
            let hands = crate::redrive::Hands { left: f32::NAN, gas: h.gas, brake: h.brake, hand: h.hand, gear: h.gear, clutch: h.clutch };
            let row = trace::Row {
                who: "you",
                along: r.length(),
                car: &Car { at, heading: h.heading, yaw: h.yaw, forward, side, ..Car::default() },
                front: h.front,
                hands,
                gear: i32::from(h.gear),
                rpm: sight::your_box().2,
                recorded: None,
            };
            trace::row(now, || sight::tyres(sight::yours()), &row);
        }
        let end = r.add(dt, at, speed, if speed > 3.0 { score::slide_deg(forward, side) } else { 0.0 });
        overlay::live(Live::Partner, if r.is_round() { "back at the start: keep going until it says recorded".into() } else if r.length() > 0.0 { format!("recording the route: {:.0} m", r.length()) } else { "recording the route: drive off".into() }, 0.6);
        end
    };
    recorded(st, end);
}

/// How you drive your car now: what the partner copies. The pedals as they went into the car, from the wheel or the
/// controller.
unsafe fn how(car: Ent, yaw: f32) -> Option<How> {
    // SAFETY: the caller's promise, for each call here.
    unsafe {
        let heading = f32::from_bits(on(car, Native::GET_ENTITY_HEADING, &[])?[0] as u32);
        let front = sight::look(sight::yours()).front;
        let [gas, brake, hand] = if tick::DIRECT_ACTIVE.load(Relaxed) {
            [1, 2, 3].map(|i: usize| f32::from_bits(tick::CTRL[i].load(Relaxed)))
        } else {
            let given = |key: u32| {
                let mut out = [0f32; 2];
                yes(car, Native::TRY_GET_VEHICLE_CONTROL_INPUT_VALUE, &[u64::from(key), out.as_mut_ptr() as u64]);
                // our own float, which the game may have written
                out.as_ptr().read_volatile()
            };
            let [_, gas, brake, hand] = steer::KEYS.map(given);
            [gas, brake.max(-gas), hand]
        };
        let (gear, clutch, _) = sight::your_box();
        Some(How { heading: turn(heading), yaw, front, gas: gas.clamp(0.0, 1.0), brake: brake.clamp(0.0, 1.0), hand: hand.clamp(0.0, 1.0), gear, clutch })
    }
}

fn recorded(st: &mut State, end: Recording) {
    match end {
        Recording::Going => return,
        Recording::Dropped(why) => {
            say(format!("no route: {why}"), 4.0);
            log::line(format!("tandem: recording dropped, {why}{}", if st.route.is_some() { "; the old route stays" } else { "" }));
        }
        Recording::Done(route) => match Path::new(&route) {
            Some(p) => {
                let kind = if p.looped { "a lap" } else { "from start to end" };
                say(format!("route recorded: {:.0} m, {kind}, {} checkpoints", p.length(), p.checkpoints()), 5.0);
                let (most, mean) = (
                    route.points.iter().map(|q| q.slide.abs()).fold(0.0, f32::max),
                    route.points.iter().map(|q| q.speed).sum::<f32>() / route.points.len() as f32 * MPH,
                );
                log::line(format!(
                    "tandem: route recorded, {:.0} m, {kind}, {} points, {} checkpoints, {mean:.0} mph on average, most angle {most:.0} deg; {}",
                    p.length(),
                    route.points.len(),
                    p.checkpoints(),
                    if p.has_how() { format!("with your steering, gas, brake and handbrake, {}, {}; {}", geared(&p), tyres(&p), side(&p)) + &seam(&p) } else { "without how you drove it (your car's wheels could not be read): the game's driver will follow the line".into() }
                ));
                // a partner on the old route stops: its place on it means nothing on the new one
                if let Some(q) = st.partner.as_mut() {
                    q.phase = Phase::Standing;
                }
                st.route = Some(p);
                if let Ok(mut s) = TO_SAVE.lock() {
                    *s = Some(route);
                }
            }
            None => {
                say("no route: it could not be used", 4.0);
                log::line("tandem: the recording did not make a usable route");
            }
        },
    }
    st.recorder = None;
}

// ---- the buttons

/// What the partner cannot do without.
const NEEDED: [Native; 12] = [
    Native::GET_ENTITY_COORDS,
    Native::SET_ENTITY_COORDS_NO_OFFSET,
    Native::SET_ENTITY_HEADING,
    Native::SET_ENTITY_AS_MISSION_ENTITY,
    Native::SET_ENTITY_AS_NO_LONGER_NEEDED,
    Native::GET_PED_NEARBY_PEDS,
    // without these two it could take a mission's people, or shop staff
    Native::IS_ENTITY_A_MISSION_ENTITY,
    Native::IS_PED_USING_ANY_SCENARIO,
    Native::SET_BLOCKING_OF_NON_TEMPORARY_EVENTS,
    Native::SET_PED_INTO_VEHICLE,
    Native::TASK_VEHICLE_DRIVE_STRAIGHT_TO_POINT,
    Native::TASK_VEHICLE_TEMP_ACTION,
];

unsafe fn press(st: &mut State, a: Ask, car: Ent, now: u64) {
    // SAFETY: the caller's promise, for each call here.
    unsafe {
        match a {
            Ask::Record => match st.recorder.as_mut() {
                Some(r) => {
                    let end = r.finish();
                    recorded(st, end);
                }
                None if car == NONE => say("get in the car you drive first", 3.0),
                None if !natives::has(Native::GET_ENTITY_COORDS) => say("the route is not available in this game version (see the log)", 4.0),
                None => {
                    st.recorder = Some(Recorder::default());
                    say("recording: close the menu and drive it once. For a lap, drive on past the start until it says recorded; 5 s standing still ends it too", 7.0);
                    log::line("tandem: recording a route");
                }
            },
            Ask::Car => {
                if st.partner.is_some() {
                    say("there is a partner already: let it go first", 3.0);
                } else if st.making.is_some() {
                    say("the partner is on its way", 2.0);
                } else if let Some(n) = NEEDED.iter().find(|n| !natives::has(**n)) {
                    say("the partner is not available in this game version (see the log)", 4.0);
                    log::line(format!("tandem: no partner, {} is not where build 1.0.2.1 has it", natives::name(*n)));
                } else {
                    let begun = if COPY.load(Relaxed) { copy_of(st.cars, now) } else { stands_there(st.cars, car, now) };
                    match begun {
                        Ok(m) => {
                            say(if m.copy.is_some() { "partner: copying your car" } else { "partner: getting its driver" }, 3.0);
                            st.making = Some(m);
                        }
                        Err(why) => no_partner(&why),
                    }
                }
            }
            Ask::Go => go(st, car, now),
            Ask::LetGo => {
                if let Some(p) = st.partner.take() {
                    let_go(p, "asked", now, &mut st.leaving);
                    say("the partner is let go", 3.0);
                } else if let Some(m) = st.making.take() {
                    stop_making(st, m, now);
                    say("no partner then", 2.0);
                    log::line("tandem: the partner was let go before it was there");
                } else {
                    say("there is no partner", 2.0);
                }
            }
        }
    }
}

fn no_partner(why: &str) {
    say(format!("no partner: {why}"), 6.0);
    log::line(format!("tandem: no partner, {why}"));
}

/// The first of these the game has not got where it should.
fn lacking(needed: &[Native]) -> Option<&'static str> {
    needed.iter().find(|n| !natives::has(**n)).map(|n| natives::name(*n))
}
const FOR_A_COPY: [Native; 5] =
    [Native::GET_ENTITY_MODEL, Native::REQUEST_MODEL, Native::HAS_MODEL_LOADED, Native::CREATE_VEHICLE_FROM_SETUP_ASYNC, Native::DELETE_VEHICLE];
const FOR_A_DRIVER: [Native; 7] = [
    Native::IS_MODEL_VALID,
    Native::REQUEST_MODEL,
    Native::HAS_MODEL_LOADED,
    Native::CREATE_PED_OUTFIT_VARIANT,
    Native::DELETE_PED,
    Native::SET_ENTITY_VISIBLE,
    Native::SET_ENTITY_ALPHA,
];

/// The partner's car is to be a copy of the car you drive, or drove last. Every refusal says what to do.
unsafe fn copy_of(cars: [Ent; 2], now: u64) -> Result<Making, String> {
    if let Some(n) = lacking(&FOR_A_COPY) {
        return Err(format!("this game version has no {n} where it should be. Turn off \"Copy of your car\""));
    }
    let of = cars[0];
    // SAFETY: the caller's promise, for each call here.
    unsafe {
        let here = me().and_then(|m| place(m)).ok_or("your place could not be read")?;
        let near = of != NONE && yes(of, Native::DOES_ENTITY_EXIST, &[]) && place(of).is_some_and(|p| flat(p, here) <= 60.0);
        if !near {
            return Err("get in the car it should be a copy of".into());
        }
        let (_, _, name) = sight::car(of)?;
        let model = on(of, Native::GET_ENTITY_MODEL, &[]).map_or(0, |r| r[0]);
        if model == 0 {
            return Err("your car's model could not be read".into());
        }
        let parts = parts_of(of);
        let dirt = on(of, Native::GET_VEHICLE_DIRT_LEVEL, &[]).map(|r| f32::from_bits(r[0] as u32)).filter(|d| (0.0..=1.0).contains(d));
        log::line(match &parts {
            Some(p) => format!("tandem: copying your {name} (model {model:#018x}, {} parts)", p.len()),
            None => format!("tandem: copying your {name} (model {model:#018x}); its parts could not be read, so the copy looks as the game makes it"),
        });
        Ok(Making {
            copy: Some(Original { car: of, model, parts, dirt, power: tick::power_of(of) }),
            car: NONE,
            how: format!("a copy of your {name}"),
            step: Step::CarModel,
            since: now,
            asked: 0,
            models: Vec::new(),
            racer: now as usize % RACERS.len(),
            go: false,
        })
    }
}

/// The partner's car is to be one that stands there.
unsafe fn stands_there(cars: [Ent; 2], driving: Ent, now: u64) -> Result<Making, String> {
    // SAFETY: the caller's promise, for each call here.
    unsafe {
        let me = me().ok_or("you were not found")?;
        let here = place(me).ok_or("your place could not be read")?;
        let usable = |c: Ent, most: f32| -> Option<f32> {
            (c != NONE && c != driving && yes(c, Native::DOES_ENTITY_EXIST, &[]) && !yes(c, Native::IS_ENTITY_DEAD, &[]))
                .then(|| place(c).map(|p| flat(p, here)))
                .flatten()
                .filter(|d| *d <= most)
        };
        // The car you got out of last, if it still stands nearby; else the nearest one.
        let mut chosen = cars.into_iter().find(|c| usable(*c, 60.0).is_some()).map(|c| (c, "the car you got out of last"));
        if chosen.is_none() {
            let mut near: Vec<(f32, Ent)> = nearby(me, Native::GET_PED_NEARBY_VEHICLES)
                .into_iter()
                .filter(|c| !yes(*c, Native::IS_ENTITY_A_MISSION_ENTITY, &[]))
                .filter_map(|c| usable(c, 25.0).map(|d| (d, c)))
                .collect();
            near.sort_by(|a, b| a.0.total_cmp(&b.0));
            chosen = near.first().map(|c| (c.1, "the nearest car"));
        }
        let (car, how) = chosen.ok_or("no other car within 25 m. Park one beside you, or get out of it last")?;
        let sits = driver_of(car);
        if sits != NONE && (sits == me || yes(sits, Native::IS_PED_A_PLAYER, &[])) {
            return Err("a player sits in that car".into());
        }
        sight::car(car)?;
        Ok(Making { copy: None, car, how: how.into(), step: Step::DriverModel, since: now, asked: 0, models: Vec::new(), racer: now as usize % RACERS.len(), go: false })
    }
}

/// Someone who walks nearby and is free to go: not a mission's people, not shop staff.
unsafe fn walker() -> Result<Ent, String> {
    // SAFETY: the caller's promise, for each call here.
    unsafe {
        let me = me().ok_or("you were not found")?;
        let here = place(me).ok_or("your place could not be read")?;
        let mut seen = [0u32; 3];
        let mut near: Vec<(f32, Ent)> = Vec::new();
        for p in nearby(me, Native::GET_PED_NEARBY_PEDS) {
            seen[0] += 1;
            if p == me || !yes(p, Native::IS_PED_HUMAN, &[]) || yes(p, Native::IS_PED_A_PLAYER, &[]) || !yes(p, Native::IS_PED_ON_FOOT, &[]) || yes(p, Native::IS_ENTITY_DEAD, &[]) {
                continue;
            }
            seen[1] += 1;
            if yes(p, Native::IS_ENTITY_A_MISSION_ENTITY, &[]) || yes(p, Native::IS_PED_USING_ANY_SCENARIO, &[0]) {
                continue;
            }
            seen[2] += 1;
            if let Some(at) = place(p) {
                near.push((flat(at, here), p));
            }
        }
        near.sort_by(|a, b| a.0.total_cmp(&b.0));
        log::line(format!("tandem: looking for a driver: {} people near, {} on foot, {} free to take", seen[0], seen[1], seen[2]));
        near.first().map(|p| p.1).ok_or("nobody walks near enough to drive it. Do this on a street with people, about 50 m around you".into())
    }
}

/// The parts on a car (paint, wheels, engine and all).
pub(super) unsafe fn parts_of(car: Ent) -> Option<Vec<u32>> {
    // SAFETY: the caller's promise; vehicle, a pointer to a cell of ours.
    let list = unsafe { script_array(car, Native::GET_MOD_ITEMS_ON_VEHICLE, &[]) }?;
    let (count, size) = crate::make::parts_layout(&image::read(list, 0x28)?)?;
    Some(crate::make::parts(&image::read(list + 0x28, count * size)?, size)).filter(|p| !p.is_empty())
}

/// Whether the model is there; asked for now and then until it is.
unsafe fn loaded(m: &mut Making, model: u64, now: u64) -> bool {
    // SAFETY: the caller's promise; a model's key.
    unsafe {
        if natives::call(Native::HAS_MODEL_LOADED, &[model]).is_some_and(|r| r[0] as u8 != 0) {
            return true;
        }
        if m.asked == 0 || now.saturating_sub(m.asked) >= 1000 {
            m.asked = now.max(1);
            if !m.models.contains(&model) {
                m.models.push(model);
            }
            natives::call(Native::REQUEST_MODEL, &[model]);
        }
    }
    false
}

/// Where the copy is made: 10 m in front of your car, up or down with the road as your car stands on it.
fn spot(car: P3, heading: f32, pitch: f32) -> P3 {
    const AHEAD: f32 = 10.0;
    let (s, c) = heading.sin_cos();
    let pitch = if pitch.abs() < 0.5 { pitch } else { 0.0 };
    [car[0] - s * AHEAD, car[1] + c * AHEAD, car[2] + pitch.tan() * AHEAD + 0.5]
}

/// Where something is from your car, in words.
fn whereabouts(you: P3, heading: f32, at: P3) -> String {
    let to = (-(at[0] - you[0])).atan2(at[1] - you[1]);
    let side = match turn(to - heading).to_degrees() {
        a if a.abs() <= 45.0 => "in front of you",
        a if a.abs() >= 135.0 => "behind you",
        a if a > 0.0 => "to your left",
        _ => "to your right",
    };
    format!("{:.0} m {side}", flat(you, at))
}

/// The next bit of getting the partner there.
unsafe fn bring(st: &mut State, car: Ent, now: u64) {
    let Some(mut m) = st.making.take() else { return };
    // SAFETY: the caller's promise, for each call here.
    unsafe {
        let ready = match further(&mut m, now) {
            Ok(Got::Busy) => {
                st.making = Some(m);
                return;
            }
            Ok(Got::Driver { who, made }) => {
                let seated = if m.car == car { Err("you got in its car".into()) } else { seat(&m, who, made, now) };
                if seated.is_err() && made {
                    st.leaving.push(Leaving { who, person: true, since: now, asked: 0, tries: 0 });
                }
                seated
            }
            Err(why) => Err(why),
        };
        let mut goes = false;
        match ready {
            Ok(p) => {
                let whereto = place(p.car).zip(place(st.cars[0])).map(|(at, you)| whereabouts(you, heading_of(st.cars[0]), at));
                say(format!("partner: {}, {}. Next: Partner drives", p.name, whereto.unwrap_or_default()), 6.0);
                st.partner = Some(p);
                m.car = NONE; // the partner's now
                goes = m.go;
            }
            Err(why) => no_partner(&why),
        }
        stop_making(st, m, now);
        if goes {
            go(st, car, now);
        }
    }
}

/// Tidies up after making a partner, whether it is there or not.
unsafe fn stop_making(st: &mut State, m: Making, now: u64) {
    for model in &m.models {
        // SAFETY: the caller's promise; a model we asked for.
        unsafe { natives::call(Native::SET_MODEL_AS_NO_LONGER_NEEDED, &[*model]) };
    }
    if m.copy.is_some() && m.car != NONE {
        st.leaving.push(Leaving { who: m.car, person: false, since: now, asked: 0, tries: 0 });
    }
    if let Step::Car(job) | Step::Driver(job) = m.step {
        if job.open() {
            st.late.push(job);
        }
    }
}

/// How long the game may take over each step, ms.
const PATIENCE: u64 = 15_000;

unsafe fn further(m: &mut Making, now: u64) -> Result<Got, String> {
    let late = now.saturating_sub(m.since) > PATIENCE;
    let step = |m: &mut Making, to: Step| {
        (m.step, m.since, m.asked) = (to, now, 0);
        Ok(Got::Busy)
    };
    // SAFETY: the caller's promise, for each call here.
    unsafe {
        match &mut m.step {
            Step::CarModel => {
                let Some((of, model)) = m.copy.as_ref().map(|c| (c.car, c.model)) else { return step(m, Step::DriverModel) };
                if !loaded(m, model, now) {
                    return if late { Err("the game did not load your car's model in 15 s: try again".into()) } else { Ok(Got::Busy) };
                }
                let Some(at) = place(of) else { return Err("your car is gone".into()) };
                let heading = heading_of(of);
                let at = spot(at, heading, f32::from_bits(tick::TELEM[5].load(Relaxed)));
                match make::start(Kind::Car, model, at, heading, now) {
                    Ok(job) => step(m, Step::Car(job)),
                    Err(No::NotYet(_)) if !late => Ok(Got::Busy),
                    Err(No::NotYet(why) | No::Never(why)) => {
                        log::line(format!("tandem: the copy could not be asked for: {why}"));
                        Err("your car could not be copied (see the log). Turn off \"Copy of your car\" to use one that stands there".into())
                    }
                }
            }
            Step::Car(job) => match make::look(job) {
                Task::Running if late => Err("the game did not make the copy in 15 s".into()),
                Task::Running => Ok(Got::Busy),
                Task::Made(e) if yes(e, Native::DOES_ENTITY_EXIST, &[]) => {
                    log::line(format!("tandem: the copy is there after {:.1} s", now.saturating_sub(job.since) as f32 / 1000.0));
                    on(e, Native::SET_ENTITY_AS_MISSION_ENTITY, &[1, 1]);
                    if natives::has(Native::IS_ENTITY_VISIBLE) && !yes(e, Native::IS_ENTITY_VISIBLE, &[]) {
                        show(e);
                    }
                    m.car = e;
                    step(m, Step::DriverModel)
                }
                end => Err(format!("the game would not make the copy ({end:?})")),
            },
            Step::DriverModel => {
                let sits = driver_of(m.car);
                if m.copy.is_none() && sits != NONE {
                    return Ok(Got::Driver { who: sits, made: false });
                }
                if let Some(n) = lacking(&FOR_A_DRIVER) {
                    return instead(&format!("this game version has no {n} where it should be"));
                }
                let (name, model) = RACERS[m.racer % RACERS.len()];
                if !natives::call(Native::IS_MODEL_VALID, &[model]).is_some_and(|r| r[0] as u8 != 0) {
                    return instead(&format!("the game does not know {name}"));
                }
                if !loaded(m, model, now) {
                    return if late { instead(&format!("the game did not load {name} in 15 s")) } else { Ok(Got::Busy) };
                }
                let Some(at) = place(m.car) else { return Err("its car is gone".into()) };
                let heading = heading_of(m.car);
                let (s, c) = heading.sin_cos();
                // beside the driver's door
                match make::start(Kind::Person, model, [at[0] - c * 2.0, at[1] - s * 2.0, at[2]], heading, now) {
                    Ok(job) => step(m, Step::Driver(job)),
                    Err(No::NotYet(_)) if !late => Ok(Got::Busy),
                    Err(No::NotYet(why) | No::Never(why)) => instead(&why),
                }
            }
            Step::Driver(job) => match make::look(job) {
                Task::Running if late => instead("the game did not make one in 15 s"),
                Task::Running => Ok(Got::Busy),
                Task::Made(e) if yes(e, Native::DOES_ENTITY_EXIST, &[]) => {
                    log::line(format!("tandem: its driver ({}) is there after {:.1} s", RACERS[m.racer % RACERS.len()].0, now.saturating_sub(job.since) as f32 / 1000.0));
                    // people arrive hidden
                    show(e);
                    Ok(Got::Driver { who: e, made: true })
                }
                end => instead(&format!("the game would not make one ({end:?})")),
            },
        }
    }
}

unsafe fn show(e: Ent) {
    // SAFETY: the caller's promise; entity, on; entity, 255 = solid, 0.
    unsafe {
        on(e, Native::SET_ENTITY_VISIBLE, &[1]);
        on(e, Native::SET_ENTITY_ALPHA, &[255, 0]);
    }
}

/// No driver could be made: someone from the street, then.
unsafe fn instead(why: &str) -> Result<Got, String> {
    log::line(format!("tandem: no driver of its own ({why}); looking for someone on the street"));
    // SAFETY: the caller's promise.
    unsafe { walker() }.map(|who| Got::Driver { who, made: false })
}

/// Puts the driver in the car: the partner is there.
unsafe fn seat(m: &Making, driver: Ent, made: bool, now: u64) -> Result<Partner, String> {
    // SAFETY: the caller's promise, for each call here.
    unsafe {
        let car = m.car;
        let (ent, takes_inputs, name) = sight::car(car)?;
        let sat_there = driver_of(car) == driver;
        let took_car = m.copy.is_none() && !yes(car, Native::IS_ENTITY_A_MISSION_ENTITY, &[]);
        if took_car {
            on(car, Native::SET_ENTITY_AS_MISSION_ENTITY, &[1, 1]);
        }
        on(driver, Native::SET_ENTITY_AS_MISSION_ENTITY, &[1, 1]);
        on(driver, Native::SET_BLOCKING_OF_NON_TEMPORARY_EVENTS, &[1]);
        if !sat_there {
            on(driver, Native::SET_PED_INTO_VEHICLE, &[car[0], car[1], DRIVER_SEAT]);
        }
        on(car, Native::SET_VEHICLE_ENGINE_ON, &[1, 1, 0]);
        let (wheels, number) = sight::shares(ent);
        let share = share_of("partner", wheels, number);
        let copy = m.copy.as_ref();
        let p = Partner {
            car,
            driver,
            ent,
            takes_inputs,
            name,
            took_car,
            made_car: copy.is_some(),
            made_driver: made,
            dress: copy.and_then(|c| c.parts.clone().map(|parts| (Dress::new(parts, now), c.dirt))),
            power: (copy.map_or(0.0, |c| c.power), 0),
            share,
            phase: Phase::Standing,
            follower: Follower::default(),
            keeper: Keeper::NEW,
            yours_from: 0.0,
            reins: Reins::new(car),
            steers: Steers::Unknown,
            rolled: false,
            pull: Pull::default(),
            turns: Turns::default(),
            stop: Stop::default(),
            hands: Hands::Games,
            last: Default::default(),
            told: 0,
            made_at: place(car).filter(|_| copy.is_some()),
            grip: None,
            ordered: 0,
            taken: now,
            looked: now,
            wheels_at: 0,
            wheels: NO_WHEELS,
            stuck: 0.0,
            put_back: 0,
            waiting: false,
            gave_up: false,
            put_at: None,
            pulls_away: false,
            unstuck: Unstuck::default(),
            calm: 0.0,
            leg: Leg::default(),
        };
        log::line(format!(
            "tandem: partner is {} ({}), {}; in the driver's seat: {}; takes inputs: {}",
            p.name,
            m.how,
            if made {
                "with a driver made for it"
            } else if sat_there {
                "with its own driver"
            } else {
                "with someone from the street as its driver"
            },
            if driver_of(car) == driver { "yes" } else { "NOT YET" },
            if p.takes_inputs { "yes" } else { "no, so the input check is left out" }
        ));
        Ok(p)
    }
}

/// The copy gets your car's parts, a few an update, then its dirt; and the extra power this mod gave your car.
unsafe fn dress(p: &mut Partner, now: u64) {
    // SAFETY: the caller's promise, for each call here.
    unsafe {
        if p.power.0 > 0.0 && now.saturating_sub(p.power.1) >= 1000 {
            p.power.1 = now;
            on(p.car, Native::SET_VEHICLE_CHEAT_POWER_INCREASE, &[bits(p.power.0)]);
        }
        let Some((d, dirt)) = p.dress.as_mut() else { return };
        if d.due(now) {
            let end = match parts_of(p.car) {
                Some(has) => d.look(&has, now).map(|e| match (e.missing, e.extra) {
                    (0, 0) => format!("has all {} parts of your car", e.parts),
                    (m, x) => format!("has {} of your car's {} parts, and {x} of its own that would not come off", e.parts - m, e.parts),
                }),
                None => Some("keeps the parts the game gave it: they could not be read".into()),
            };
            if let Some(end) = end {
                if let Some(d) = *dirt {
                    on(p.car, Native::SET_VEHICLE_DIRT_LEVEL, &[bits(d)]);
                }
                let (wheels, number) = sight::shares(p.ent);
                p.share = score::front_drive(wheels, number);
                p.dress = None;
                log::line(format!("tandem: the copy {end}"));
                return;
            }
        }
        for f in d.next(8, now) {
            match f {
                Fit::Off(part) => on(p.car, Native::REMOVE_MOD_ITEM_FROM_VEHICLE, &[u64::from(part)]),
                Fit::On(part) => on(p.car, Native::ADD_MOD_ITEM_TO_VEHICLE, &[u64::from(part), 0]),
            };
        }
    }
}

/// Removes what we made: people first, then the cars they sat in.
unsafe fn clear(st: &mut State, now: u64) {
    // SAFETY: the caller's promise, for each call here.
    unsafe {
        let leaving = &mut st.leaving;
        st.late.retain_mut(|job| match make::look(job) {
            Task::Running => true,
            Task::Made(who) => {
                leaving.push(Leaving { who, person: job.kind == Kind::Person, since: now, asked: 0, tries: 0 });
                false
            }
            Task::Refused { .. } => false,
        });
        if leaving.is_empty() {
            return;
        }
        let inside = my_car();
        let people = leaving.iter().any(|l| l.person);
        leaving.retain_mut(|l| {
            let what = if l.person { "driver we made" } else { "copy of your car" };
            if !yes(l.who, Native::DOES_ENTITY_EXIST, &[]) {
                log::line(format!("tandem: the {what} is removed"));
                return false;
            }
            if !l.person && people && now.saturating_sub(l.since) < 5000 {
                return true;
            }
            // Never from under someone: you, or whoever got in meanwhile.
            let taken = !l.person && (inside == l.who || driver_of(l.who) != NONE);
            if taken || l.tries >= 5 {
                log::line(format!("tandem: the {what} is left to the game ({})", if taken { "someone sits in it" } else { "it would not go" }));
                give_back(l.who);
                return false;
            }
            if l.tries == 0 || now.saturating_sub(l.asked) >= 500 {
                if l.tries == 0 {
                    log::line(format!("tandem: removing the {what}"));
                }
                (l.asked, l.tries) = (now, l.tries + 1);
                with_handle(l.who, if l.person { Native::DELETE_PED } else { Native::DELETE_VEHICLE });
            }
            true
        });
    }
}

/// The vehicle you sit in, driving or not.
unsafe fn my_car() -> Ent {
    // SAFETY: the caller's promise; ped, 0; an entity back.
    unsafe { me().and_then(|m| on(m, Native::GET_VEHICLE_PED_IS_USING, &[0])) }.map_or(NONE, |r| [r[0], r[1]])
}

/// Calls a native that answers with one of the game's script arrays: entity, a pointer to a cell of ours, `more`.
unsafe fn script_array(e: Ent, n: Native, more: &[u64]) -> Option<usize> {
    #[repr(align(16))]
    struct Out([u64; 2]);
    let mut out = Out([0; 2]);
    let mut args = vec![out.0.as_mut_ptr() as u64];
    args.extend(more);
    // SAFETY: the caller's promise.
    unsafe { on(e, n, &args) }?;
    // SAFETY: our own cell, which the game wrote.
    Some(unsafe { out.0.as_ptr().read_volatile() } as usize).filter(|p| *p != 0)
}

/// The game's list of what is near the player (about 50 m), copied at once: it lives in the game's script memory.
unsafe fn nearby(me: Ent, n: Native) -> Vec<Ent> {
    // for people -1: every kind
    let more: &[u64] = if n == Native::GET_PED_NEARBY_PEDS { &[DRIVER_SEAT] } else { &[] };
    // SAFETY: the caller's promise; ped, a pointer to a cell of ours.
    let Some(list) = (unsafe { script_array(me, n, more) }) else { return Vec::new() };
    let Some(head) = image::read(list, 0x28) else { return Vec::new() };
    let count = u32::from_le_bytes([head[8], head[9], head[10], head[11]]) as usize;
    if count == 0 || count > MOST_ENTITIES {
        return Vec::new();
    }
    image::read(list, 0x28 + count * 16).map(|raw| entities(&raw)).unwrap_or_default()
}

unsafe fn let_go(mut p: Partner, why: &str, now: u64, leaving: &mut Vec<Leaving>) {
    // SAFETY: the caller's promise, for each call here.
    unsafe {
        if let Some(e) = p.keeper.finish() {
            tell(e, "partner", &p.name, p.share, &p.keeper, None);
        }
        let car = yes(p.car, Native::DOES_ENTITY_EXIST, &[]);
        if car && p.grip.is_some() {
            on(p.car, Native::SET_VEHICLE_REDUCE_GRIP, &[0]);
        }
        reins::off();
        if car {
            p.reins.rest(now);
        }
        if yes(p.driver, Native::DOES_ENTITY_EXIST, &[]) {
            if p.made_driver {
                leaving.push(Leaving { who: p.driver, person: true, since: now, asked: 0, tries: 0 });
            } else {
                on(p.driver, Native::SET_BLOCKING_OF_NON_TEMPORARY_EVENTS, &[0]);
                give_back(p.driver);
            }
        }
        if car && p.made_car {
            if p.power.0 > 0.0 {
                on(p.car, Native::SET_VEHICLE_CHEAT_POWER_INCREASE, &[bits(0.0)]);
            }
            leaving.push(Leaving { who: p.car, person: false, since: now, asked: 0, tries: 0 });
        } else if car && p.took_car {
            give_back(p.car);
        }
        log::line(format!("tandem: the partner is let go ({why})"));
    }
}

/// Hands an entity back to the game, which then does with it as with any other.
unsafe fn give_back(e: Ent) {
    // SAFETY: the caller's promise.
    unsafe { with_handle(e, Native::SET_ENTITY_AS_NO_LONGER_NEEDED) }
}

/// The natives that end our hold on an entity: they take a pointer to its handle, and zero it.
unsafe fn with_handle(e: Ent, n: Native) {
    #[repr(align(16))]
    struct Handle(Ent);
    let mut h = Handle(e);
    // SAFETY: the caller's promise. Taken first, as only the script that holds an entity can let go of it; then a pointer
    // to an aligned copy of the handle.
    unsafe {
        on(e, Native::SET_ENTITY_AS_MISSION_ENTITY, &[1, 1]);
        natives::call(n, &[(&mut h.0) as *mut Ent as u64]);
    }
}

unsafe fn go(st: &mut State, car: Ent, now: u64) {
    let Some(p) = st.partner.as_mut() else {
        match st.making.as_mut() {
            Some(m) => {
                m.go = true;
                say("the partner goes as soon as it is there", 3.0);
            }
            None => say("get the partner's car first", 3.0),
        }
        return;
    };
    if p.phase != Phase::Standing {
        end_run(p, st.mine.keeper.total, "stopped");
        return;
    }
    let Some(route) = st.route.as_ref().filter(|_| st.recorder.is_none()) else {
        say("record a route first", 3.0);
        return;
    };
    // SAFETY: the caller's promise, for each call here.
    unsafe {
        let Some(you) = (if car != NONE { place(car) } else { me().and_then(|m| place(m)) }) else {
            say("your place could not be read: try again", 3.0);
            return;
        };
        // From standing it does what you did from standing: your pulling away, then the lap.
        let lap = route;
        let from = lap.run_up().and_then(|(run, joins)| Some((run, run.free_place(0.0, you).filter(|s| *s < joins)?)));
        let away = flat(you, lap.run_up().map_or(lap, |(run, _)| run).start());
        if away > 100.0 {
            say(format!("go to the start of the route first: it is {away:.0} m away"), 5.0);
            log::line(format!("tandem: not started, you are {away:.0} m from the start of the route"));
            return;
        }
        let Some((route, s)) = from.or_else(|| Some((lap, lap.free_place(0.0, you)?))) else {
            say("no room at the start of the route: move your car a little", 4.0);
            return;
        };
        p.pulls_away = from.is_some();
        p.unstuck.restart();
        put(p, route, s, now);
        p.follower = Follower::new(route, s);
        p.keeper.restart();
        p.yours_from = st.mine.keeper.total;
        (p.stuck, p.put_back, p.waiting) = (0.0, 0, false);
        p.phase = Phase::Counting(now + 4000);
        p.told = now;
        (p.pull, p.stop, p.leg) = (Pull::default(), Stop::default(), Leg::default());
        let whereto = whereabouts(you, heading_of(if car != NONE { car } else { st.cars[0] }), route.at(s));
        say(format!("partner on the start line, {whereto}"), 5.0);
        log::line(format!(
            "tandem: {} put on the route {s:.0} m from its start{}, {whereto}; {}, {}% of the recorded speed",
            p.name,
            if p.pulls_away { ", to pull away as you did" } else { "" },
            match route.drift_tyres {
                Some(true) => "drift tyres, as you recorded it",
                Some(false) => "normal tyres, as you recorded it",
                None => "normal tyres: this route does not know yours, record it again if you were on drift tyres",
            },
            SPEED.load(Relaxed)
        ));
    }
}

/// Puts the car down on the route, facing along it, a little above the ground.
unsafe fn put(p: &mut Partner, route: &Path, s: f32, now: u64) {
    let mut at = route.at(s);
    at[2] += 0.3;
    let [a, b] = cells(at);
    // SAFETY: the caller's promise; entity, vector, three switches, a number; entity, radians.
    unsafe {
        on(p.car, Native::SET_ENTITY_COORDS_NO_OFFSET, &[a, b, 0, 0, 0, bits(0.0)]);
        on(p.car, Native::SET_ENTITY_HEADING, &[bits(route.heading(s))]);
    }
    p.put_at = Some((now, at));
    p.ordered = 0;
}

fn end_run(p: &mut Partner, yours: f32, why: &str) {
    if let Some(e) = p.keeper.finish() {
        tell(e, "partner", &p.name, p.share, &p.keeper, None);
    }
    let (its, yours) = (p.keeper.total, (yours - p.yours_from).max(0.0));
    overlay::live(Live::Partner, format!("{why}: partner {its:.0} points, you {yours:.0}"), 6.0);
    log::line(format!("tandem: run over ({why}) after {} laps: partner {its:.0} points, you {yours:.0}", p.follower.laps));
    p.phase = Phase::Standing;
    p.ordered = 0;
    if matches!(p.steers, Steers::Asked(..)) {
        p.steers = Steers::Unknown;
    }
}

// ---- the partner, every tick

unsafe fn partner(st: &mut State, car: Ent, now: u64, dt: f32) {
    let Some(p) = st.partner.as_mut() else { return };
    // SAFETY: the caller's promise, for each call here.
    unsafe {
        // Still there, before anything is asked of it; and, four times a second, still ours?
        let look = now.saturating_sub(p.looked) >= 250;
        let gone = if !yes(p.car, Native::DOES_ENTITY_EXIST, &[]) {
            Some("its car is gone")
        } else if !yes(p.driver, Native::DOES_ENTITY_EXIST, &[]) {
            Some("its driver is gone")
        } else if look && yes(p.driver, Native::IS_ENTITY_DEAD, &[]) {
            Some("its driver died (a hard crash, or the car burnt)")
        } else if p.car == car {
            Some("you got in its car")
        } else if look && now.saturating_sub(p.taken) > 3000 && driver_of(p.car) != p.driver {
            Some("its driver left the car")
        } else {
            None
        };
        if let Some(why) = gone {
            if let Some(p) = st.partner.take() {
                let_go(p, why, now, &mut st.leaving);
            }
            say(format!("no partner any more: {why}"), 4.0);
            return;
        }
        if look {
            p.looked = now;
            // The script it was taken by may end, and the game then takes it back.
            for e in [p.car, p.driver] {
                if (e == p.driver || p.took_car || p.made_car) && !yes(e, Native::IS_ENTITY_A_MISSION_ENTITY, &[]) {
                    on(e, Native::SET_ENTITY_AS_MISSION_ENTITY, &[1, 1]);
                }
            }
        }
        grip(p, st.route.as_ref().and_then(|r| r.drift_tyres), now);
        dress(p, now);
        let Some(at) = place(p.car) else { return };
        if p.made_at.is_some() && now.saturating_sub(p.taken) >= 1500 {
            let want = p.made_at.take();
            seen(p, want, at, "was made");
        }
        if let Some((when, want)) = p.put_at {
            if now.saturating_sub(when) >= 700 {
                p.put_at = None;
                seen(p, Some(want), at, "was put on the route");
            }
        }
        match p.phase {
            Phase::Standing => {
                p.reins.rest(now);
                hold(p, now);
                return;
            }
            Phase::Counting(t) if now < t => {
                hold(p, now);
                check_steering(p, st.route.as_ref(), t - now, now);
                overlay::live(Live::Partner, format!("partner goes in {}", (t - now).div_ceil(1000)), 0.4);
                return;
            }
            Phase::Counting(_) => {
                p.phase = Phase::Driving;
                p.hands = who_drives(p, st.route.as_ref(), now);
                overlay::live(Live::Partner, "partner: go", 1.0);
            }
            Phase::Driving => {}
        }
        let Some(route) = st.route.as_ref() else { return };
        let Some((forward, side)) = speeds(p.car) else { return };
        let speed = forward.hypot(side);
        let you = if car != NONE { place(car) } else { me().and_then(|m| place(m)) };
        let apart = you.map_or(0.0, |y| flat(y, at));

        // Far from you the game stops keeping the road under it: it waits.
        if apart > 200.0 && !p.waiting {
            p.waiting = true;
            p.ordered = 0;
            log::line(format!("tandem: the partner waits, you are {apart:.0} m away"));
        } else if p.waiting && apart < 80.0 {
            p.waiting = false;
            log::line("tandem: the partner goes on");
        }
        if p.waiting {
            overlay::live(Live::Partner, format!("the partner waits for you, {apart:.0} m away"), 0.6);
            p.reins.rest(now);
            hold(p, now);
            return;
        }

        let lap = route;
        let (mut route, joins) = lap.run_up().filter(|_| p.pulls_away).unwrap_or((lap, 0.0));
        let mut o = p.follower.step(route, at, speed, SPEED.load(Relaxed).clamp(30, 150) as f32 / 100.0);
        if p.pulls_away {
            // (checkpoints are the lap's)
            (o.passed, o.lap, o.finished) = (None, false, false);
            if p.follower.along() >= joins {
                p.pulls_away = false;
                p.follower = Follower::new(lap, p.follower.along() - joins);
                route = lap;
                let to = lap.how(p.follower.along());
                log::line(format!(
                    "partner: pulled away and on the lap after {joins:.0} m: {:.0} mph{}, {:.0} deg{}, {:.1} m off it",
                    speed * MPH,
                    to.map_or(String::new(), |d| format!(" (you {:.0})", d.speed * MPH)),
                    score::slide_deg(forward, side).abs(),
                    to.map_or(String::new(), |d| format!(" (you {:.0})", d.slide.abs().to_degrees())),
                    o.off
                ));
            }
        }
        // (before the lap it counts down to it)
        let into = if p.pulls_away { p.follower.along() - joins } else { p.follower.along() };
        // The mod drives by what its tyres do; for the game's driver ten looks a second are enough.
        if now.saturating_sub(p.wheels_at) >= 100 || p.last.hand > 0.0 || matches!(p.hands, Hands::Ours(_)) {
            p.wheels_at = now;
            p.wheels = sight::look(p.ent);
        }
        let deg = score::slide_deg(forward, side).abs();
        let angle = if speed > 3.0 { deg } else { 0.0 };
        // (for the log: what the game's own steering help offers in slides, there and in your car)
        last_step::slides(last_step::PARTNER, angle > 15.0);
        let [ahead, across] = [0, 1].map(|i: usize| f32::from_bits(tick::TELEM[i].load(Relaxed)));
        last_step::slides(last_step::MINE, ahead.hypot(across) > 3.0 && score::slide_deg(ahead, across).abs() > 15.0);
        if let Some(e) = p.keeper.step(Now { dt, forward, side, rear_slides: p.wheels.rear_slides }, p.share) {
            tell(e, "partner", &p.name, p.share, &p.keeper, None);
        }
        let (yours, ours) = (route.how(p.follower.along()), matches!(p.hands, Hands::Ours(_)));
        let leg = &mut p.leg;
        leg.seconds += dt;
        leg.speed += speed * dt;
        leg.deg += angle * dt;
        leg.most_deg = leg.most_deg.max(angle);
        leg.most_off = leg.most_off.max(o.off);
        if ours {
            leg.ours += dt;
        }
        if let Some(d) = yours {
            leg.your_deg += d.slide.abs().to_degrees() * dt;
            leg.your_speed += d.speed * dt;
        }

        if let Some(n) = o.passed {
            let l = std::mem::take(&mut p.leg);
            let t = l.seconds.max(1e-3);
            overlay::live(
                Live::Partner,
                format!("partner: checkpoint {n} of {}, {:.0} mph, {:.0} deg, {:.0} points", route.checkpoints(), l.speed / t * MPH, l.most_deg, p.keeper.total),
                3.0,
            );
            log::line(format!(
                "partner: checkpoint {n} of {}{}: {:.1} s, {:.0} mph{}, angle {:.0} deg on average{}, {:.0} at most; {:.1} m off the route at most; driven like your recording {:.0}% of the time, lost {} times; {apart:.0} m from you",
                route.checkpoints(),
                if o.lap && route.looped { format!(", lap {} done", p.follower.laps) } else { String::new() },
                l.seconds,
                l.speed / t * MPH,
                if yours.is_some() { format!(" (you {:.0})", l.your_speed / t * MPH) } else { String::new() },
                l.deg / t,
                if yours.is_some() { format!(" (you {:.0})", l.your_deg / t) } else { String::new() },
                l.most_deg,
                l.most_off,
                100.0 * l.ours / t,
                l.lost
            ));
            if l.ours > 0.0 {
                log::line(format!(
                    "partner's steering help: its front wheels {:.0} deg from where you had yours on average, {:.1} of {:.1} s with all the push its front tyres have; {:.1} s in a lower gear than you drove; slowed down for {:.1} s because it was wide of the line; {}",
                    (l.help / l.ours).to_degrees(),
                    l.pushed,
                    l.ours,
                    l.lower,
                    l.wide,
                    if p.wheels.rims.is_some() { "its wheel speeds are read" } else { "its wheel speeds could NOT be read" }
                ));
                log::line(format!("partner's slides: {}", last_step::help_report()));
                log::line(format!("partner's gears: {}", gearbox::partner_gears()));
                log::line(format!("partner's controls: {}", reins::report()));
            }
            p.told = now;
        } else if now.saturating_sub(p.told) >= 10_000 {
            p.told = now;
            log::line(format!(
                "partner: {into:.0} m into the route, {:.0} mph, {:.0} deg, {:.1} m off it, {}; {apart:.0} m from you",
                speed * MPH,
                angle,
                o.off,
                match &p.hands {
                    Hands::Ours(_) => "driven like your recording",
                    Hands::Back => "on its way back to the line",
                    Hands::Games => "with the game's driver",
                }
            ));
        }
        if o.finished {
            end_run(p, st.mine.keeper.total, "the end of the route");
            p.reins.rest(now);
            hold(p, now);
            return;
        }

        // Stuck or thrown far off: put back, three times at most.
        // (while it gets itself free it may stand for a moment)
        p.stuck = if speed >= 1.0 || p.unstuck.busy() { 0.0 } else { p.stuck + dt };
        let gave_up = std::mem::take(&mut p.gave_up);
        if p.stuck > 6.0 || o.off > 35.0 || gave_up {
            let why = if o.off > 35.0 { format!("{:.0} m off the route", o.off) } else if gave_up { "it did not get itself free".into() } else { "it did not move for 6 s".into() };
            p.unstuck.restart();
            p.stuck = 0.0;
            p.put_back += 1;
            // Twice standing still with the mod's hands on it: they do not reach the car well enough. (Wedged in something is
            // another matter.)
            if p.put_back >= 2 && !gave_up && !matches!(p.hands, Hands::Games) {
                p.hands = Hands::Games;
                log::line(format!("partner: the game's driver takes over for the rest of this run ({})", reins::report()));
            }
            // (a little past what it is wedged in)
            let past = if gave_up { 10.0 } else { 0.0 };
            let free = route.free_place(p.follower.along() + past, you.unwrap_or([f32::MAX; 3]));
            match free.filter(|_| p.put_back <= 3) {
                Some(s) => {
                    log::line(format!("tandem: the partner is put back on the route ({why})"));
                    put(p, route, s, now);
                    p.follower.moved(route, s);
                }
                None => {
                    log::line(format!("tandem: the partner is stopped ({why})"));
                    end_run(p, st.mine.keeper.total, "the partner is stuck");
                    return;
                }
            }
        }

        // The game's own driver, told again every 300 ms where to go next.
        if now.saturating_sub(p.ordered) >= 300 {
            p.ordered = now;
            let [a, b] = cells(o.to);
            // (faster while the mod drives: what little of his still gets through must not brake; and gently back to the line
            // when it was lost: at 50 mph he met what stood 16 m beside it, 2026-12-27)
            let speed = match p.hands {
                Hands::Ours(_) => o.speed + 8.0,
                Hands::Back if o.off > 4.0 => o.speed.min(COMES_BACK),
                _ => o.speed,
            };
            on(p.driver, Native::TASK_VEHICLE_DRIVE_STRAIGHT_TO_POINT, &[p.car[0], p.car[1], a, b, bits(speed), bits(2.0), 0, 0]);
        }
        let yaw = on(p.car, Native::GET_ENTITY_ROTATION_VELOCITY, &[]).map_or(f32::NAN, |r| natives::vec3(r)[2]);
        let its = Car { at, heading: heading_of(p.car), yaw, forward, side, rims: p.wheels.rims, revs: gearbox::partner_revs() };
        let room = you.map_or(f32::INFINITY, |y| room_behind(&its, y));
        drive(p, route, &its, (o.off, into, room), dt, now);
        let (gear, rpm) = gearbox::partner_now();
        let row = trace::Row {
            who: match &p.hands {
                _ if p.unstuck.busy() => "partner_free",
                Hands::Ours(_) => "partner",
                Hands::Back => "partner_back",
                Hands::Games => "partner_game",
            },
            along: into,
            car: &its,
            front: p.wheels.front,
            hands: p.last,
            gear,
            rpm,
            recorded: route.how(p.follower.along()),
        };
        let ent = p.ent;
        trace::row(now, || sight::tyres(ent), &row);
    }
}

/// Stands with its brakes on. A driver with nothing to do brakes harder and harder, so this is told again.
unsafe fn hold(p: &mut Partner, now: u64) {
    if now.saturating_sub(p.ordered) >= 1500 {
        p.ordered = now.max(1);
        // SAFETY: the caller's promise; ped, vehicle, brake to a stop, ms.
        unsafe { on(p.driver, Native::TASK_VEHICLE_TEMP_ACTION, &[p.car[0], p.car[1], 27, 3000]) };
    }
}

/// Drift tyres if you recorded on them (`recorded`; normal ones when the route does not know): given again once a
/// second, taken off once.
unsafe fn grip(p: &mut Partner, recorded: Option<bool>, now: u64) {
    let want = recorded.unwrap_or(false);
    // SAFETY: the caller's promise; vehicle, on.
    unsafe {
        match (want, p.grip) {
            (true, last) if last.is_none_or(|t| now.saturating_sub(t) >= 1000) => {
                if on(p.car, Native::SET_VEHICLE_REDUCE_GRIP, &[1]).is_some() {
                    if last.is_none() {
                        let reads = sight::reduced_grip(p.ent).map_or("could not be read back", |on| if on { "the game says so too" } else { "the game does NOT say so" });
                        log::line(format!("tandem: the partner is on drift tyres ({reads})"));
                    }
                    p.grip = Some(now);
                }
            }
            (false, Some(_)) => {
                on(p.car, Native::SET_VEHICLE_REDUCE_GRIP, &[0]);
                p.grip = None;
                log::line("tandem: the partner is on its own tyres again");
            }
            _ => {}
        }
    }
}

/// Where it stands against where it should, and whether it can be seen: he saw nothing in front of him (0.37.1).
unsafe fn seen(p: &Partner, want: Option<P3>, at: P3, what: &str) {
    let Some(want) = want else { return };
    // SAFETY: the caller's promise; entity; a bool back.
    let [car, driver] = [p.car, p.driver].map(|e| unsafe { on(e, Native::IS_ENTITY_VISIBLE, &[]) }.map_or("not known", |r| if r[0] as u8 != 0 { "yes" } else { "NO" }));
    log::line(format!(
        "tandem: the partner {what}, and stands {:.1} m from there, {:+.1} m in height; visible: car {car}, driver {driver}",
        flat(at, want),
        at[2] - want[2]
    ));
}

/// The ways into its controls, looked up again now and then.
unsafe fn look_up(p: &mut Partner, now: u64) {
    if p.reins.stale(now) {
        // SAFETY: the caller's promise.
        let ways: Option<Ways> = unsafe { sight::ways(p.car, p.ent) };
        p.reins.found(ways, now);
    }
}

/// During the count: does our steering turn its front wheels? Only when there is a recording to drive.
unsafe fn check_steering(p: &mut Partner, route: Option<&Path>, left: u64, now: u64) {
    // SAFETY: the caller's promise, for each call here.
    unsafe {
        let wanted = p.takes_inputs && route.is_some_and(Path::has_how) && matches!(p.steers, Steers::Unknown | Steers::Asked(..));
        if wanted && left <= 3300 {
            look_up(p, now);
            if p.reins.whole() {
                let (hands, line) = p.steers.step(sight::look(p.ent).front, now, reins::PARKED_MS);
                if let Some(l) = line {
                    log::line(format!("tandem check: {l}; {}", reins::report()));
                }
                if let Some(h) = hands {
                    p.reins.work(h, now);
                    return;
                }
            }
        }
        p.reins.rest(now);
    }
}

/// At "go": the mod with the recording, or the game's driver, and why.
fn who_drives(p: &Partner, route: Option<&Path>, now: u64) -> Hands {
    let why = match p.steers {
        _ if !route.is_some_and(Path::has_how) => "the route has no recording of how you drove it: record it again",
        _ if !p.takes_inputs || !p.reins.whole() => "this car's controls were not found",
        Steers::Yes(lock) => {
            let free = route.map(Freedom::of).unwrap_or_default();
            log::line(format!(
                "partner: driven like your recording with steering help, {}, {}; {:.0} deg of steering, {:.0}% front drive, grip peak at {:.1} deg",
                if free.vary > 0.0 { "up to a metre off your line, another way every lap" } else { "close to your line" },
                route.map(geared).unwrap_or_default(),
                lock.to_degrees(),
                p.share * 100.0,
                peak().to_degrees()
            ));
            return Hands::Ours(Redrive::new(now as f32 / 1000.0));
        }
        _ if !p.rolled => "the mod's steering did not reach it while it stood; tried once more while it rolls",
        _ => "the mod's steering does not reach it",
    };
    log::line(format!("partner: the game's own driver drives it, along the line only ({why})"));
    say(format!("the partner follows the line only: {why}"), 6.0);
    Hands::Games
}

fn peak() -> f32 {
    sight::peak().filter(|p| (0.05..0.35).contains(p)).unwrap_or(0.12)
}

/// Metres free behind the partner before it meets your car; no end where you are not behind it.
fn room_behind(its: &Car, you: P3) -> f32 {
    let (s, c) = its.heading.sin_cos();
    let (x, y) = (you[0] - its.at[0], you[1] - its.at[1]);
    let (ahead, beside) = (c * y - s * x, c * x + s * y);
    // (two cars, and a car's length)
    if ahead < 0.0 && beside.abs() < 3.0 { (-ahead - 5.0).max(0.0) } else { f32::INFINITY }
}

/// Works its controls, or leaves them to the game's driver until it is back on the line.
unsafe fn drive(p: &mut Partner, route: &Path, car: &Car, (off, into, room): (f32, f32, f32), dt: f32, now: u64) {
    let speed = car.forward.hypot(car.side);
    // SAFETY: the caller's promise, for each call here.
    unsafe {
        look_up(p, now);
        let known = car.yaw.is_finite() && p.reins.whole() && dt < 0.25;
        let Steers::Yes(lock) = p.steers else {
            // Once more while it rolls, not too fast: a short nudge to the left.
            if !p.rolled && p.takes_inputs && p.reins.whole() && route.has_how() {
                if p.steers == Steers::No && speed > 4.0 && off < 4.0 && sight::look(p.ent).front.abs() < 0.12 {
                    p.steers = Steers::Unknown;
                }
                if p.steers != Steers::No {
                    let (hands, line) = p.steers.step(sight::look(p.ent).front, now, reins::ROLLING_MS);
                    if let Some(l) = line {
                        p.rolled = true;
                        log::line(format!("tandem check: {l}; {}", reins::report()));
                        if matches!(p.steers, Steers::Yes(_)) {
                            p.hands = Hands::Back;
                        }
                    }
                    if let Some(h) = hands {
                        p.reins.work(crate::redrive::Hands { gas: 0.4, ..h }, now);
                        return;
                    }
                }
            }
            p.reins.rest(now);
            return;
        };
        // Stuck: back, over to the line, and on.
        if known && !matches!(p.hands, Hands::Games) {
            let (hands, word) = p.unstuck.step(&Spot { path: route, along: p.follower.along(), off, car, lock, room }, dt);
            if let Some(w) = word {
                let gear = gearbox::partner_now().0;
                log::line(match w {
                    Word::Stuck(n) => format!("partner: stuck {into:.0} m into the route, {off:.1} m off the line, with {:.2} gas: it backs up (try {n} of 3)", p.last.gas),
                    Word::Waits => format!("partner: stuck {into:.0} m into the route, and you stand right behind it: it waits for you to move"),
                    Word::Backed(m, s) if m < 1.0 => format!("partner: it did NOT back up: {m:.1} m in {s:.1} s, in gear {gear} (-1 is reverse); now forward to the line"),
                    Word::Backed(m, s) => format!("partner: backed up {m:.1} m in {s:.1} s, in gear {gear} (-1 is reverse); now over to the line"),
                    Word::Over(true, s) => format!("partner: free, back on the line {into:.0} m into the route after {s:.1} s"),
                    Word::Over(false, s) => format!("partner: not on the line after {s:.1} s ({off:.1} m off it): the game's driver takes it there"),
                    Word::GaveUp => "partner: it did not get itself free".into(),
                });
                match w {
                    Word::Stuck(_) => {
                        // the game's driver has it afterwards, until the route is calm
                        p.hands = Hands::Back;
                        p.calm = 0.0;
                        p.follower.back(10.0);
                    }
                    Word::GaveUp => p.gave_up = true,
                    _ => {}
                }
            }
            if let Some(h) = hands {
                p.last = h;
                p.reins.work(h, now);
                return;
            }
        }
        let kind = CarKind { front_drive: p.share, lock, peak: peak(), speed: SPEED.load(Relaxed) as f32 / 100.0 };
        let along = p.follower.along();
        let told = match &mut p.hands {
            Hands::Ours(r) if known => {
                let was = r.wide;
                let told = r.step(route, along, car, dt, &kind, Freedom::of(route));
                p.leg.wide += r.wide - was;
                p.leg.help += r.off.help.abs() * dt;
                p.leg.pushed += if r.off.push > 0.95 { dt } else { 0.0 };
                p.leg.lower += if r.off.lower { dt } else { 0.0 };
                if r.lost(car) {
                    let how = if r.off.slide.abs() > 1.6 { "it spun".into() } else { format!("{:.0} m off its line", r.off.left.abs()) };
                    let (d, h, (gear, rpm)) = (route.how(along), p.last, gearbox::partner_now());
                    log::line(format!(
                        "partner: lost it {into:.0} m into the route ({how}, {:.0} mph); the game's driver brings it back. In gear {gear} (you {}) at {rpm} rpm; its last gas {:.2} (you {:.2}), brake {:.2} ({:.2}), handbrake {:.1} ({:.1}); you were at {:.0} deg and {:.0} mph there",
                        speed * MPH,
                        d.map_or(0, |d| d.how.gear),
                        h.gas,
                        d.map_or(0.0, |d| d.how.gas),
                        h.brake,
                        d.map_or(0.0, |d| d.how.brake),
                        h.hand,
                        d.map_or(0.0, |d| d.how.hand),
                        d.map_or(0.0, |d| d.slide.abs().to_degrees()),
                        d.map_or(0.0, |d| d.speed) * MPH
                    ));
                    p.calm = 0.0;
                    p.ordered = 0;
                    p.leg.lost += 1;
                    p.hands = Hands::Back;
                    None
                } else {
                    told
                }
            }
            Hands::Back if known => {
                // Back on the line, going its way, and nothing sideways: ours again, where the route is calm ahead. Taking
                // over in the middle of a deep slide lost it again at once (2026-12-27); but it does not wait long for calm.
                let way = route.how(along).map_or(9.0, |d| turn(car.heading - score::slide_deg(car.forward, car.side).to_radians() - d.course).abs());
                let calm = score::slide_deg(car.forward, car.side).abs() < 10.0;
                let ready = off < 4.0 && speed > 4.0 && way < 0.45 && calm;
                p.calm = if ready { p.calm + dt } else { 0.0 };
                if ready && (route.most_slide(along, 20.0) < CALM || p.calm > CALM_WAIT) {
                    log::line(format!("partner: back on the line {into:.0} m into the route, driven like your recording again"));
                    p.hands = Hands::Ours(Redrive::new(now as f32 / 1000.0));
                }
                None
            }
            _ => None,
        };
        if matches!(p.hands, Hands::Ours(_)) && known {
            if let Some((right, l)) = p.turns.step(dt, p.wheels.front, car.yaw, score::slide_deg(car.forward, car.side), speed) {
                log::line(format!("tandem check: {l}"));
                if !right {
                    (p.steers, p.rolled) = (Steers::No, true);
                    p.hands = Hands::Games;
                    log::line("partner: the game's own driver drives it from here, along the line only");
                    p.reins.rest(now);
                    return;
                }
            }
        }
        p.last = told.unwrap_or_default();
        match told {
            Some(h) => {
                p.reins.work(h, now);
                if let Some(l) = p.pull.step(dt, h.hand, p.wheels.rear_rim, speed) {
                    log::line(format!("tandem check: {l}"));
                }
                if let Some(l) = p.stop.step(dt, h.brake, speed) {
                    log::line(format!("tandem check: {l}"));
                }
            }
            None => {
                p.reins.rest(now);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A few square metres of game: you, your car, a parked car, some people, and the natives this file calls, so the
    /// whole run (record, take, drive, let go) can be driven without the game. It moves cars by a rule of thumb; it says
    /// nothing about how the game's cars or drivers really behave.
    pub mod world {
        use super::super::super::{last_step, steer};
        use super::super::{Ent, Ways, Wheels, DRIVER_SEAT, NONE};
        use super::super::super::natives::{self, Native, NativeContext};
        use super::super::super::make::stand_in;
        use super::super::super::tick;
        use crate::make::RACERS;
        use std::collections::BTreeMap;
        use std::sync::atomic::Ordering::Relaxed;
        use std::sync::Mutex;

        #[derive(Clone, Debug, Default)]
        pub struct Thing {
            /// Made by the mod: 1, on its way out: 2.
            pub made: u8,
            pub hidden: bool,
            pub parts: Vec<u32>,
            pub dirt: f32,
            pub power: f32,
            pub at: [f32; 3],
            pub heading: f32,
            pub speed: f32,
            pub mission: bool,
            pub scenario: bool,
            pub dead: bool,
            pub person: bool,
            /// The car a person sits in.
            pub seat: Ent,
            pub grip: bool,
            pub calm: bool,
        }
        #[derive(Clone, Copy, Debug, PartialEq)]
        pub enum Task {
            Brake(f32),
            To([f32; 3], f32),
        }
        pub struct World {
            pub things: BTreeMap<Ent, Thing>,
            pub task: Option<(Ent, Ent, Task)>,
            /// Seconds the seated driver went without an order, the worst.
            pub idle: f32,
            pub listens: bool,
            /// It does not steer a parked car.
            pub only_rolling: bool,
            /// It steers right when told left; or its wheels read left while the car goes right.
            pub mirrored: bool,
            pub other_way: bool,
            /// The inputs as last set in the partner's car, and those of yours: steering, gas, brake, handbrake.
            pub inputs: [f32; 4],
            pub yours: [f32; 4],
            /// Your front wheels, radians, positive left.
            pub your_front: f32,
            /// Whether a car's tyres can be read.
            pub grip_reads: bool,
            /// Your gear and clutch.
            pub your_box: (i8, f32),
            pub now: u64,
            /// Seconds the mod drove, and the front wheels' turning rate of the partner's car.
            pub ours: f32,
            pub yaw: f32,
            pub rim: f32,
            pub front: f32,
            pub given_back: Vec<Ent>,
            pub orders: u32,
            /// Something fixed the partner's car cannot pass, and whether it was asked to back up.
            pub post: Option<[f32; 2]>,
            pub backs: bool,
            /// Being made: the task, what, where, updates left.
            pub tasks: Vec<(usize, bool, [f32; 3], f32, u32)>,
            /// Whether the game knows the racers, and makes what it is asked for (people, cars).
            pub racers: bool,
            pub makes: [bool; 2],
            pub created: u32,
            pub removed: Vec<Ent>,
            pub models: Vec<u64>,
            list: Vec<u8>,
        }
        static WORLD: Mutex<World> = Mutex::new(World {
            things: BTreeMap::new(),
            task: None,
            idle: 0.0,
            listens: true,
            only_rolling: false,
            mirrored: false,
            other_way: false,
            inputs: [0.0; 4],
            yours: [0.0; 4],
            your_front: 0.0,
            grip_reads: false,
            your_box: (0, 0.0),
            now: 0,
            ours: 0.0,
            yaw: 0.0,
            rim: 0.0,
            front: 0.0,
            given_back: Vec::new(),
            orders: 0,
            post: None,
            backs: false,
            tasks: Vec::new(),
            racers: false,
            makes: [true; 2],
            created: 0,
            removed: Vec::new(),
            models: Vec::new(),
            list: Vec::new(),
        });
        pub fn world() -> std::sync::MutexGuard<'static, World> {
            WORLD.lock().unwrap_or_else(|e| e.into_inner())
        }
        pub const YOU: Ent = [1, 100];
        pub const YOUR_CAR: Ent = [2, 100];
        pub const PARKED: Ent = [3, 100];
        pub const CLERK: Ent = [4, 100];
        pub const ACTOR: Ent = [5, 100];
        pub const BODY: Ent = [6, 100];
        pub const WALKER: Ent = [7, 100];
        pub const FAR_WALKER: Ent = [8, 100];

        // ---- what `parts` reads
        pub fn own_car() -> Option<(String, Option<f32>, Option<f32>)> {
            Some(("Karin Sultan".into(), Some(0.10), Some(0.48)))
        }
        pub fn own_rear_slides() -> bool {
            f32::from_bits(tick::TELEM[1].load(Relaxed)).abs() > 1.2
        }
        pub fn shares(_: usize) -> (Option<f32>, Option<f32>) {
            (Some(0.0), Some(0.0))
        }
        pub unsafe fn car(e: Ent) -> Result<(usize, bool, String), String> {
            Ok((e[0] as usize, true, "Karin Futo".into()))
        }
        pub fn look(ent: usize) -> Wheels {
            let w = world();
            let front = if ent == yours() { w.your_front } else { w.front };
            Wheels { rims: None, rear_rim: w.rim, front, rear_slides: false }
        }
        pub fn yours() -> usize {
            YOUR_CAR[0] as usize
        }
        const WHEEL_PART: u64 = 0x7000;
        pub unsafe fn ways(_: Ent, _: usize) -> Option<Ways> {
            Some(Ways { wheels: WHEEL_PART, gearbox: 0x8000, inputs: 0x9000 })
        }
        pub fn your_box() -> (i8, f32, u32) {
            let (gear, clutch) = world().your_box;
            (gear, clutch, 3000)
        }
        pub fn tyres(_: usize) -> Option<[super::super::trace::Tyre; 4]> {
            Some([[1.0; 5]; 4])
        }
        pub fn reduced_grip(ent: usize) -> Option<bool> {
            let w = world();
            w.grip_reads.then(|| w.things.iter().find(|(e, _)| e[0] as usize == ent).is_some_and(|(_, t)| t.grip))
        }
        pub fn peak() -> Option<f32> {
            Some(0.15)
        }

        // ---- the natives
        fn f(cell: u64) -> f32 {
            f32::from_bits(cell as u32)
        }
        macro_rules! handlers {
            ($($name:ident($w:ident, $a:ident, $r:ident) $body:block)*) => {
                $(#[allow(non_snake_case)]
                unsafe extern "C" fn $name(ctx: *mut NativeContext) {
                    let ctx = unsafe { &mut *ctx };
                    let $a = unsafe { std::slice::from_raw_parts(ctx.args, ctx.argc as usize) };
                    let $r = unsafe { std::slice::from_raw_parts_mut(ctx.ret, 4) };
                    let mut guard = world();
                    let $w = &mut *guard;
                    $body
                })*
                pub fn bind() {
                    $(natives::bind_to(Native::$name, $name as *const () as usize);)*
                }
            };
        }
        /// As the game does it: only what a script holds, never a car someone sits in; gone by the next update.
        fn delete(w: &mut World, handle: u64, person: bool) {
            assert_eq!(handle % 16, 0);
            let h = unsafe { &mut *(handle as *mut Ent) };
            assert!(person || w.things.values().all(|t| t.seat != *h), "a car deleted from under its driver");
            let t = w.things.get_mut(h).unwrap();
            assert!(t.made > 0 && t.mission && t.person == person, "not ours to delete: {h:?}");
            t.made = 2;
            t.seat = NONE;
            w.removed.push(*h);
            *h = NONE;
        }
        fn e(a: &[u64]) -> Ent {
            [a[0], a[1]]
        }
        fn list(w: &mut World, of: Vec<Ent>, out: u64) {
            w.list = vec![0u8; 0x28];
            w.list[8] = of.len() as u8;
            w.list[0x10] = 16;
            for c in of.iter().flatten() {
                w.list.extend(c.to_le_bytes());
            }
            unsafe { (out as *mut u64).write(w.list.as_ptr() as u64) };
        }
        handlers! {
            PLAYER_PED_ID(_w, _a, r) { r[..2].copy_from_slice(&YOU); }
            DOES_ENTITY_EXIST(w, a, r) { r[0] = u64::from(w.things.contains_key(&e(a))); }
            GET_ENTITY_COORDS(w, a, r) {
                if let Some(t) = w.things.get(&e(a)) {
                    r[0] = u64::from(t.at[0].to_bits()) | u64::from(t.at[1].to_bits()) << 32;
                    r[1] = u64::from(t.at[2].to_bits());
                }
            }
            SET_ENTITY_COORDS_NO_OFFSET(w, a, _r) {
                assert_eq!(a.len(), 8);
                let t = w.things.get_mut(&e(a)).unwrap();
                t.at = [f(a[2]), f(a[2] >> 32), f(a[3])];
                t.speed = 0.0;
            }
            SET_ENTITY_HEADING(w, a, _r) { w.things.get_mut(&e(a)).unwrap().heading = f(a[2]); }
            SET_ENTITY_AS_MISSION_ENTITY(w, a, _r) {
                assert_eq!(a[2..], [1, 1]);
                w.things.get_mut(&e(a)).unwrap().mission = true;
            }
            SET_ENTITY_AS_NO_LONGER_NEEDED(w, a, _r) {
                assert_eq!((a.len(), a[0] % 16), (1, 0));
                let h = unsafe { &mut *(a[0] as *mut Ent) };
                assert!(std::mem::take(&mut w.things.get_mut(h).unwrap().mission));
                w.given_back.push(*h);
                *h = NONE;
            }
            IS_ENTITY_A_MISSION_ENTITY(w, a, r) { r[0] = u64::from(w.things[&e(a)].mission); }
            IS_ENTITY_DEAD(w, a, r) { r[0] = u64::from(w.things[&e(a)].dead); }
            IS_PED_HUMAN(w, a, r) { r[0] = u64::from(w.things[&e(a)].person); }
            IS_PED_A_PLAYER(_w, a, r) { r[0] = u64::from(e(a) == YOU); }
            IS_PED_ON_FOOT(w, a, r) { r[0] = u64::from(w.things[&e(a)].seat == NONE); }
            IS_PED_USING_ANY_SCENARIO(w, a, r) { r[0] = u64::from(w.things[&e(a)].scenario); }
            SET_BLOCKING_OF_NON_TEMPORARY_EVENTS(w, a, _r) { w.things.get_mut(&e(a)).unwrap().calm = a[2] != 0; }
            GET_PED_NEARBY_PEDS(w, a, _r) {
                let of = w.things.iter().filter(|t| t.1.person && *t.0 != YOU).map(|t| *t.0).collect();
                list(w, of, a[2]);
            }
            GET_PED_NEARBY_VEHICLES(w, a, _r) {
                let of = w.things.iter().filter(|t| !t.1.person).map(|t| *t.0).collect();
                list(w, of, a[2]);
            }
            GET_PED_IN_VEHICLE_SEAT(w, a, r) {
                assert_eq!(a[2], DRIVER_SEAT);
                if let Some(p) = w.things.iter().find(|t| t.1.seat == e(a)) { r[..2].copy_from_slice(p.0); }
            }
            SET_PED_INTO_VEHICLE(w, a, _r) {
                assert_eq!(a[4], DRIVER_SEAT);
                w.things.get_mut(&e(a)).unwrap().seat = [a[2], a[3]];
            }
            SET_VEHICLE_ENGINE_ON(_w, _a, _r) {}
            SET_VEHICLE_REDUCE_GRIP(w, a, _r) { w.things.get_mut(&e(a)).unwrap().grip = a[2] != 0; }
            GET_ENTITY_MODEL(_w, a, r) { r[0] = 0xCA5_0000 + a[0]; }
            GET_ENTITY_HEADING(w, a, r) { r[0] = u64::from(w.things[&e(a)].heading.to_bits()); }
            IS_MODEL_VALID(w, a, r) { r[0] = u64::from(w.racers && RACERS.iter().any(|m| m.1 == a[0])); }
            REQUEST_MODEL(w, a, _r) { assert_eq!(a.len(), 1); w.models.push(a[0]); }
            HAS_MODEL_LOADED(w, a, r) { r[0] = u64::from(a[0] >> 16 == 0xCA5 || w.models.iter().filter(|m| **m == a[0]).count() >= 2); }
            SET_MODEL_AS_NO_LONGER_NEEDED(w, a, _r) { assert!(w.models.contains(&a[0])); w.models.retain(|m| *m != a[0]); }
            CREATE_PED_OUTFIT_VARIANT(w, a, r) {
                assert_eq!((a.len(), a[13]), (14, u64::from(stand_in::PERSON_TOKEN)));
                assert!(RACERS.iter().any(|m| m.1 == a[0]));
                r[0] = stand_in::new_task() as u64;
                w.created += 1;
                w.tasks.push((r[0] as usize, true, [f(a[1]), f(a[1] >> 32), f(a[2])], f(a[3]), 30));
            }
            CREATE_VEHICLE_FROM_SETUP_ASYNC(w, a, r) {
                assert_eq!((a.len(), a[13], a[0]), (14, u64::from(stand_in::CAR_TOKEN), 0xCA5_0000 + YOUR_CAR[0]));
                r[0] = stand_in::new_task() as u64;
                w.created += 1;
                w.tasks.push((r[0] as usize, false, [f(a[4]), f(a[4] >> 32), f(a[5])], f(a[6]), 20));
            }
            IS_ENTITY_VISIBLE(w, a, r) { r[0] = u64::from(!w.things[&e(a)].hidden); }
            SET_ENTITY_VISIBLE(w, a, _r) { w.things.get_mut(&e(a)).unwrap().hidden = a[2] == 0; }
            SET_ENTITY_ALPHA(_w, a, _r) { assert_eq!(a[2..], [255, 0]); }
            DELETE_PED(w, a, _r) { delete(w, a[0], true); }
            DELETE_VEHICLE(w, a, _r) { delete(w, a[0], false); }
            GET_MOD_ITEMS_ON_VEHICLE(w, a, _r) {
                let parts = w.things[&e(a)].parts.clone();
                w.list = vec![0u8; 0x28];
                w.list[8] = parts.len() as u8;
                w.list[0x10] = 8;
                for p in parts {
                    w.list.extend((u64::from(p) | 7 << 40).to_le_bytes());
                }
                assert_eq!(a[2] % 16, 0);
                unsafe { (a[2] as *mut u64).write(w.list.as_ptr() as u64) };
            }
            ADD_MOD_ITEM_TO_VEHICLE(w, a, _r) { assert_eq!((a.len(), a[3]), (4, 0)); w.things.get_mut(&e(a)).unwrap().parts.push(a[2] as u32); }
            REMOVE_MOD_ITEM_FROM_VEHICLE(w, a, _r) { w.things.get_mut(&e(a)).unwrap().parts.retain(|p| u64::from(*p) != a[2]); }
            GET_VEHICLE_DIRT_LEVEL(w, a, r) { r[0] = u64::from(w.things[&e(a)].dirt.to_bits()); }
            SET_VEHICLE_DIRT_LEVEL(w, a, _r) { w.things.get_mut(&e(a)).unwrap().dirt = f(a[2]); }
            SET_VEHICLE_CHEAT_POWER_INCREASE(w, a, _r) { w.things.get_mut(&e(a)).unwrap().power = f(a[2]); }
            GET_VEHICLE_PED_IS_USING(w, a, r) { r[..2].copy_from_slice(&w.things[&e(a)].seat); }
            GET_ENTITY_ROTATION_VELOCITY(w, _a, r) { r[1] = u64::from(w.yaw.to_bits()); }
            GET_ENTITY_SPEED_VECTOR(w, a, r) { r[0] = u64::from(w.things[&e(a)].speed.to_bits()) << 32; }
            TASK_VEHICLE_DRIVE_STRAIGHT_TO_POINT(w, a, _r) {
                assert_eq!((a.len(), f(a[7]), a[8], a[9]), (10, 2.0, 0, 0));
                w.orders += 1;
                w.task = Some((e(a), [a[2], a[3]], Task::To([f(a[4]), f(a[4] >> 32), f(a[5])], f(a[6]))));
            }
            TASK_VEHICLE_TEMP_ACTION(w, a, _r) {
                assert_eq!(a[4], 27);
                w.task = Some((e(a), [a[2], a[3]], Task::Brake(a[5] as f32 / 1000.0)));
            }
            TRY_GET_VEHICLE_CONTROL_INPUT_VALUE(w, a, r) {
                let of = if e(a) == YOUR_CAR { w.yours } else { w.inputs };
                let i = steer::KEYS.iter().position(|k| u64::from(*k) == a[2]).unwrap();
                unsafe { (a[3] as *mut f32).write(of[i]) };
                r[0] = 1;
            }
            SET_VEHICLE_CONTROL_INPUT_FLOAT(w, a, _r) {
                assert!(e(a) != YOUR_CAR && w.things.contains_key(&e(a)));
                w.inputs[steer::KEYS.iter().position(|k| u64::from(*k) == a[2]).unwrap()] = f(a[3]);
            }
        }

        pub fn fresh(listens: bool) {
            bind();
            let mut w = world();
            let person = |at| Thing { at, person: true, ..Thing::default() };
            let car = |at| Thing { at, ..Thing::default() };
            w.things = BTreeMap::from([
                (YOU, person([0.0, -3.0, 5.0])),
                (YOUR_CAR, car([0.0, 0.0, 5.0])),
                (PARKED, car([6.0, 0.0, 5.0])),
                (CLERK, Thing { scenario: true, ..person([1.0, -3.0, 5.0]) }),
                (ACTOR, Thing { mission: true, ..person([2.0, -3.0, 5.0]) }),
                (BODY, Thing { dead: true, ..person([3.0, -3.0, 5.0]) }),
                (WALKER, person([12.0, -3.0, 5.0])),
                (FAR_WALKER, person([40.0, -3.0, 5.0])),
            ]);
            (w.post, w.backs) = (None, false);
            (w.task, w.idle, w.listens, w.inputs, w.yours, w.your_front, w.orders) = (None, 0.0, listens, [0.0; 4], [0.0; 4], 0.0, 0);
            (w.only_rolling, w.mirrored, w.other_way, w.grip_reads) = (false, false, false, false);
            w.your_box = (0, 0.0);
            (w.ours, w.yaw, w.front, w.rim) = (0.0, 0.0, 0.0, 0.0);
            w.given_back.clear();
            (w.racers, w.makes, w.created) = (false, [true; 2], 0);
            w.tasks.clear();
            w.removed.clear();
            w.models.clear();
            let yours = w.things.get_mut(&YOUR_CAR).unwrap();
            (yours.parts, yours.dirt) = ((100..240).collect(), 0.4);
        }

        /// One update of the parked car's driver.
        pub fn step(dt: f32) {
            let mut w = world();
            let w = &mut *w;
            w.things.retain(|_, t| t.made != 2);
            for t in &mut w.tasks {
                t.4 -= 1;
                if t.4 > 0 {
                    continue;
                }
                let (person, handle) = (t.1, [20 + (w.things.len() + w.removed.len()) as u64, 200]);
                if w.makes[usize::from(!person)] {
                    let own = if person { Vec::new() } else { (200..300).collect() };
                    w.things.insert(handle, Thing { made: 1, hidden: person, person, parts: own, at: t.2, heading: t.3, ..Thing::default() });
                    stand_in::finish(t.0, 5, 0, handle);
                } else {
                    stand_in::finish(t.0, 5, 3, NONE);
                }
            }
            w.tasks.retain(|t| t.4 > 0);
            let Some((driver, its)) = w.things.iter().find(|t| t.1.seat != NONE && *t.0 != YOU).map(|t| (*t.0, t.1.seat)) else { return };
            // The mod's hands, if this game lets them through: the steering at the last step, the rest as inputs.
            let (part, left, at) = last_step::told(last_step::PARTNER);
            let ours = w.listens && part == WHEEL_PART && w.now.saturating_sub(at) < 100 && !(w.only_rolling && w.things[&its].speed < 1.0);
            let [_, gas, brake, hand] = if w.listens { w.inputs } else { [0.0; 4] };
            let task = match w.task.as_mut() {
                Some((d, c, t)) if *d == driver && *c == its => {
                    if let Task::Brake(left) = t {
                        *left -= dt;
                    }
                    Some(*t).filter(|t| !matches!(t, Task::Brake(left) if *left <= 0.0))
                }
                _ => None,
            };
            if task.is_none() {
                w.idle += dt;
            }
            let Some(c) = w.things.get_mut(&its) else { return };
            let (mut turn, mut want) = (0.0, 0.0);
            if let Some(Task::To(to, v)) = task {
                want = v;
                let way = (-(to[0] - c.at[0])).atan2(to[1] - c.at[1]);
                turn = (way - c.heading + std::f32::consts::PI).rem_euclid(std::f32::consts::TAU) - std::f32::consts::PI;
            }
            const LOCK: f32 = 1.1;
            if ours {
                w.ours += if want > 0.0 { dt } else { 0.0 };
                w.front += (left * LOCK * if w.mirrored { -1.0 } else { 1.0 } - w.front) * 0.6;
            } else {
                w.front += ((turn * 1.5).clamp(-0.6, 0.6) - w.front) * 0.5;
            }
            if ours && want > 0.0 {
                // (it only rolls backwards when braked while it stands)
                let push = 6.0 * gas - if brake > 0.0 && c.speed < 0.5 { 5.0 } else { 9.0 * brake * c.speed.signum() } - 5.0 * hand * c.speed.min(1.0) - 0.05 * c.speed;
                c.speed += push * dt;
                w.yaw = c.speed * w.front.tan() / 2.6 * if w.other_way { -1.0 } else { 1.0 };
            } else {
                c.speed += (want - c.speed).clamp(-7.0 * dt, 4.0 * dt);
                let most = (9.0 / c.speed.max(3.0)).min(1.2);
                w.yaw = (turn / dt).clamp(-most, most);
            }
            w.backs = (w.backs || gas < 0.0) && c.speed < 0.1;
            assert!(c.speed > -0.5 || w.backs, "braked into reverse");
            let heading = c.heading + w.yaw * dt;
            let (s, k) = heading.sin_cos();
            let next = [c.at[0] - s * c.speed * dt, c.at[1] + k * c.speed * dt];
            // (three circles along the car)
            let hits = w.post.is_some_and(|p| [-1.5f32, 0.0, 1.5].iter().any(|m| (next[0] - s * m - p[0]).hypot(next[1] + k * m - p[1]) < 0.9));
            if hits {
                (c.speed, w.yaw) = (0.0, 0.0);
            } else {
                (c.at[0], c.at[1], c.heading) = (next[0], next[1], heading);
            }
            w.rim += (c.speed * (1.0 - hand) - w.rim) * 0.5;
            // (the inputs stay as last set: whoever pressed them lets go of them)
        }
    }

    use super::super::make::stand_in;
    use world::{world, Thing};

    // (one failed test does not take the others with it)
    fn state() -> std::sync::MutexGuard<'static, State> {
        STATE.lock().unwrap_or_else(|e| e.into_inner())
    }

    const TICK: u64 = 40;
    static ONE: Mutex<u64> = Mutex::new(0);

    struct Run {
        now: u64,
        driving: Ent,
        log: PathBuf,
        _one: std::sync::MutexGuard<'static, u64>,
    }

    impl Run {
        fn new(listens: bool) -> Run {
            let mut one = ONE.lock().unwrap_or_else(|e| e.into_inner());
            *one += 1;
            let path = std::env::temp_dir().join(format!("wheel-gearbox-tandem-test-{}-{}.log", std::process::id(), *one));
            log::open(&path);
            world::fresh(listens);
            stand_in::fresh(true);
            {
                let mut st = state();
                (st.route, st.recorder, st.partner, st.cars, st.making) = (None, None, None, [NONE; 2], None);
                st.leaving.clear();
                st.late.clear();
                (st.mine.car, st.mine.share, st.mine.keeper) = (NONE, None, Keeper::NEW);
            }
            ASKED.lock().unwrap().clear();
            SPEED.store(100, Relaxed);
            COPY.store(false, Relaxed);
            // each run starts later than the last: the state remembers when it last ran
            Run { now: *one * 10_000_000, driving: NONE, log: path, _one: one }
        }
        fn tick(&mut self) {
            self.now += TICK;
            world().now = self.now;
            world::step(TICK as f32 / 1000.0);
            unsafe { update(self.driving, self.now) };
        }
        fn seconds(&mut self, s: f32) {
            for _ in 0..(s * 1000.0) as u64 / TICK {
                self.tick();
            }
        }
        fn motion(&self, forward: f32, side: f32) {
            tick::TELEM[0].store(forward.to_bits(), Relaxed);
            tick::TELEM[1].store(side.to_bits(), Relaxed);
            tick::TELEM[4].store(0f32.to_bits(), Relaxed);
        }
        fn thing<T>(&self, e: Ent, f: impl FnOnce(&mut Thing) -> T) -> T {
            f(world().things.get_mut(&e).unwrap())
        }
        fn get_in(&mut self, car: Ent) {
            if self.driving != NONE {
                self.thing(world::YOU, |t| t.seat = NONE);
            }
            self.driving = car;
            if car != NONE {
                self.thing(world::YOU, |t| t.seat = car);
            }
        }
        /// Round a stadium: two straights of 120 m and two bends of 40 m radius.
        fn lap_place(s: f32) -> P3 {
            let (l, r) = (120.0, 40.0);
            let bend = std::f32::consts::PI * r;
            let s = s.rem_euclid(2.0 * (l + bend));
            if s < l {
                [0.0, s, 5.0]
            } else if s < l + bend {
                let a = (s - l) / r;
                [r * a.cos() - r, l + r * a.sin(), 5.0]
            } else if s < 2.0 * l + bend {
                [-2.0 * r, 2.0 * l + bend - s, 5.0]
            } else {
                let a = (s - 2.0 * l - bend) / r;
                [-r - r * a.cos(), -r * a.sin(), 5.0]
            }
        }
        /// Records that lap in your car, sideways at `side` m/s.
        fn record_a_lap(&mut self, side: f32) {
            self.record_a_lap_at(side, |_| 14.0);
        }
        /// ... with this speed at each place.
        fn record_a_lap_at(&mut self, side: f32, speed: impl Fn(f32) -> f32) {
            self.get_in(world::YOUR_CAR);
            ask(Ask::Record);
            let mut s = 0.0;
            for _ in 0..3000 {
                let v = speed(s);
                self.motion(v, side);
                let (at, to) = (Run::lap_place(s), Run::lap_place(s + 0.5));
                let bends = !matches!(s.rem_euclid(491.3), m if m < 120.0 || (245.7..365.7).contains(&m));
                self.thing(world::YOUR_CAR, |t| (t.at, t.heading) = (at, (-(to[0] - at[0])).atan2(to[1] - at[1])));
                tick::TELEM[3].store((if bends { v / 40.0 } else { 0.0 }).to_bits(), Relaxed);
                {
                    // gas against the drag, and one pull of the handbrake on the first straight
                    let mut w = world();
                    w.your_front = if bends { (2.6f32 / 40.0).atan() } else { 0.0 };
                    w.yours = [0.0, 0.12, 0.0, if (60.0..72.0).contains(&s) { 1.0 } else { 0.0 }];
                }
                self.tick();
                s += v * TICK as f32 / 1000.0;
                if state().route.is_some() {
                    break;
                }
            }
            self.motion(0.0, 0.0);
            world().yours = [0.0; 4];
            assert!(state().route.as_ref().is_some_and(Path::has_how), "{}", self.log());
            assert!(state().route.as_ref().is_some_and(|r| r.looped), "{}", self.log());
        }
        fn log(&self) -> String {
            std::fs::read_to_string(&self.log).unwrap_or_default()
        }
        fn partner(&self) -> Option<Phase> {
            state().partner.as_ref().map(|p| p.phase)
        }
    }
    impl Drop for Run {
        fn drop(&mut self) {
            let _ = std::fs::remove_file(&self.log);
        }
    }

    #[test]
    fn from_recording_to_letting_go() {
        let mut r = Run::new(true);
        // out of the parked car, into your own: it is the one you got out of last
        r.get_in(world::PARKED);
        r.seconds(0.2);
        r.record_a_lap(0.0);
        assert!(TO_SAVE.lock().unwrap().take().is_some(), "to be saved");
        r.seconds(0.4);
        assert!(rows().record.starts_with("again"), "{:?}", rows());

        ask(Ask::Car);
        r.seconds(1.0);
        assert_eq!(r.partner(), Some(Phase::Standing), "{}", r.log());
        // not the clerk, the mission's actor or the dead one, though they stand nearer
        assert_eq!(r.thing(world::WALKER, |t| (t.seat, t.mission, t.calm)), (world::PARKED, true, true));
        for left in [world::CLERK, world::BODY, world::FAR_WALKER, world::YOU] {
            assert!(!r.thing(left, |t| t.mission) && r.thing(left, |t| t.seat) != world::PARKED);
        }

        // you stand on the start line: it is put down in front of you, not on you
        r.thing(world::YOUR_CAR, |t| t.at = Run::lap_place(0.0));
        ask(Ask::Go);
        r.seconds(0.2);
        let at = r.thing(world::PARKED, |t| t.at);
        assert!((12.0..16.0).contains(&flat(at, Run::lap_place(0.0))), "{at:?}");
        assert!(matches!(r.partner(), Some(Phase::Counting(_))));
        assert_eq!(rows().go, "stop");
        r.seconds(3.0);
        assert!(r.thing(world::PARKED, |t| t.speed) < 0.1, "it waits for the count");
        r.seconds(90.0);
        let log = r.log();
        assert_eq!(r.partner(), Some(Phase::Driving), "{log}");
        for part in [
            "with your steering, gas, brake and handbrake",
            "steering: REACHES the partner's car: front wheels +0.0 to +25.2 deg for 40% left, so 63 deg at full steering",
            "partner: driven like your recording with steering help, up to a metre off your line",
            " s: REACHES the partner's car: rear tyres",
            "checkpoint 1 of 7",
            "checkpoint 7 of 7, lap 1 done",
            "lap 2 done",
            "driven like your recording 100% of the time, lost 0 times",
            "partner's controls: the last steering step",
            "the partner's car turns the way it is steered",
            "partner's steering help: its front wheels ",
            "its wheel speeds could NOT be read",
            "partner's slides: the game's own help wanted to add",
        ] {
            assert!(log.contains(part), "no \"{part}\" in\n{log}");
        }
        assert!(!log.contains("put back") && !log.contains("stuck"), "{log}");
        assert_eq!(log.matches("tandem check:").count(), 3, "steering, handbrake and which way it turns, once each: {log}");
        {
            let w = world();
            assert!(w.idle < 0.1, "a driver without an order for {} s", w.idle);
            assert!((250..400).contains(&w.orders), "{} orders in 90 s", w.orders);
            assert!(w.ours > 80.0, "the mod drove {} s", w.ours);
        }

        state().route.as_mut().unwrap().drift_tyres = Some(true);
        r.seconds(0.2);
        assert!(r.thing(world::PARKED, |t| t.grip));
        ask(Ask::Go);
        r.seconds(6.0);
        assert_eq!(r.partner(), Some(Phase::Standing));
        assert!(r.thing(world::PARKED, |t| t.speed) < 0.1);
        assert_eq!((world().inputs, last_step::told(last_step::PARTNER).0), ([0.0; 4], 0), "let go of what it pressed");
        ask(Ask::LetGo);
        r.seconds(0.2);
        assert_eq!(r.partner(), None);
        assert!(!r.thing(world::PARKED, |t| t.grip), "its own grip again");
        assert_eq!(world().given_back, vec![world::WALKER, world::PARKED]);
        assert!(!r.thing(world::WALKER, |t| t.calm));
    }

    /// In game 2026-12-27 (0.44.4) it stood on full gas against something beside the line, 4 m off it, until the end.
    #[test]
    fn a_partner_stuck_beside_the_line_gets_itself_free_and_goes_on() {
        let mut r = Run::new(true);
        r.record_a_lap(0.0);
        r.thing(world::YOUR_CAR, |t| t.at = [0.5, 0.0, 5.0]);
        ask(Ask::Car);
        ask(Ask::Go);
        r.seconds(9.0);
        // knocked 3.5 m to the side, with something in front of its nose
        let nose = r.thing(world::PARKED, |t| {
            (t.at[0], t.speed) = (t.at[0] - 3.5, 0.0);
            [t.at[0], t.at[1] + 2.5]
        });
        world().post = Some(nose);
        trace::waiting();
        r.seconds(25.0);
        let log = r.log();
        for part in ["partner: stuck ", "it backs up (try 1 of 3)", "partner: backed up ", "partner: free, back on the line", "partner: back on the line", "driven like your recording again"] {
            assert!(log.contains(part), "no \"{part}\" in\n{log}");
        }
        assert!(!log.contains("put back") && !log.contains("lost it") && !log.contains("try 2"), "{log}");
        assert!(trace::waiting().iter().any(|l| l.contains(",partner_free,")));
        // the next time round nothing is in its way
        world().post = None;
        r.seconds(40.0);
        assert!(r.log().contains("lap 1 done"), "{}", r.log());
        ask(Ask::LetGo);
        r.seconds(0.1);
    }

    #[test]
    fn a_partner_that_cannot_get_free_is_put_back_on_the_route() {
        let mut r = Run::new(true);
        r.record_a_lap(0.0);
        r.thing(world::YOUR_CAR, |t| t.at = [0.5, 0.0, 5.0]);
        ask(Ask::Car);
        ask(Ask::Go);
        r.seconds(9.0);
        // held where it is, whatever it does
        let at = r.thing(world::PARKED, |t| t.at);
        for _ in 0..(45.0 * 1000.0) as u64 / TICK {
            r.tick();
            if r.log().contains("put back") {
                break;
            }
            r.thing(world::PARKED, |t| (t.at, t.speed) = (at, 0.0));
        }
        let log = r.log();
        for part in ["it did NOT back up", "it did not get itself free", "put back on the route (it did not get itself free)"] {
            assert!(log.contains(part), "no \"{part}\" in\n{log}");
        }
        // (wedged: pushing on is no use, as in the semi trailer of 2026-12-27)
        assert!(!log.contains("try 2 of 3"), "{log}");
        ask(Ask::LetGo);
        r.seconds(0.1);
    }

    #[test]
    fn only_your_car_right_behind_it_is_in_its_way_back() {
        let its = Car { at: [10.0, 50.0, 0.0], heading: std::f32::consts::FRAC_PI_2, ..Car::default() };
        // pointed to -x: behind is +x
        assert!((room_behind(&its, [18.0, 51.0, 0.0]) - 3.0).abs() < 0.01);
        assert_eq!(room_behind(&its, [13.0, 50.0, 0.0]), 0.0);
        for free in [[18.0, 55.0, 0.0], [2.0, 50.0, 0.0], [10.0, 42.0, 0.0]] {
            assert_eq!(room_behind(&its, free), f32::INFINITY, "{free:?}");
        }
    }

    /// "they can drift wider and smack into things" (2026-12-27): the lap came round at 46 mph, and began with his pulling
    /// away, 46 mph written over it. Now that is driven once, from standing, and the lap goes round at speed.
    #[test]
    fn the_partner_pulls_away_as_you_did_and_then_laps_at_speed() {
        let mut r = Run::new(true);
        r.get_in(world::PARKED);
        r.seconds(0.2);
        trace::waiting();
        r.record_a_lap_at(0.0, |s| if s < 45.0 { 5.0 + 0.2 * s } else { 14.0 });
        let (joins, slowest) = {
            let st = state();
            let p = st.route.as_ref().unwrap();
            (p.run_up().unwrap().1, (0..240).map(|k| p.how(k as f32 * 2.0).unwrap().speed).fold(99.0, f32::min))
        };
        assert!((25.0..50.0).contains(&joins) && slowest > 11.5, "{joins} m, {slowest} m/s\n{}", r.log());
        ask(Ask::Car);
        r.seconds(1.0);
        r.thing(world::YOUR_CAR, |t| t.at = Run::lap_place(-20.0));
        trace::waiting();
        ask(Ask::Go);
        r.seconds(0.2);
        let at = r.thing(world::PARKED, |t| t.at);
        assert!(flat(at, Run::lap_place(0.0)) < 3.0, "it stands where you set off: {at:?}");
        r.seconds(90.0);
        let log = r.log();
        for part in [" m past where you set off, at ", "from its start, to pull away as you did", "partner: pulled away and on the lap after ", "checkpoint 1 of 7", "lap 1 done", "lap 2 done", "lost 0 times"] {
            assert!(log.contains(part), "no \"{part}\" in\n{log}");
        }
        assert_eq!(log.matches("pulled away and on the lap").count(), 1, "once a run");
        assert!(!log.contains("lost it") && !log.contains("put back"), "{log}");
        let along: Vec<f32> = trace::waiting().iter().filter(|l| l.contains(",partner,")).filter_map(|l| l.split(',').nth(2)?.parse().ok()).collect();
        assert!(along[0] < -20.0 && along.iter().any(|s| *s > 400.0), "before the lap it counts down to it: {:?}", &along[..5.min(along.len())]);
    }

    /// He held one gear for the whole route and the partner's car shifted by itself (2026-12-27).
    #[test]
    fn the_partner_holds_the_gear_you_recorded_in_and_presses_your_clutch() {
        let mut r = Run::new(true);
        world().your_box = (2, 0.0);
        r.get_in(world::PARKED);
        r.seconds(0.2);
        trace::waiting();
        r.record_a_lap(0.0);
        assert_eq!(TO_SAVE.lock().unwrap().take().unwrap().points[30].how.unwrap().gear, 2);
        let yours = trace::waiting();
        assert!(yours.len() > 300 && yours.iter().all(|l| l.contains(",you,")), "{} rows", yours.len());
        // (a stretch with the clutch in)
        if let Some(p) = state().route.as_mut() {
            p.edit(|s, h| h.clutch = if (200.0..230.0).contains(&s) { 1.0 } else { 0.0 });
        }
        ask(Ask::Car);
        r.seconds(1.0);
        r.thing(world::YOUR_CAR, |t| t.at = Run::lap_place(0.0));
        ask(Ask::Go);
        r.seconds(4.2);
        assert_eq!(gearbox::partner_wants(), (0, 0.0), "standing: the automatic pulls away");
        let (mut held, mut pressed) = (0, 0);
        for _ in 0..500 {
            r.tick();
            held += i32::from(gearbox::partner_wants().0 == 2);
            pressed += i32::from(gearbox::partner_wants().1 > 0.95);
        }
        let log = r.log();
        assert!(held > 400, "{held} of 500 in his gear\n{log}");
        assert!((20..120).contains(&pressed), "{pressed}");
        assert!(log.contains("in one gear (2) with your clutch") && log.contains("partner's gears: "), "{log}");
        assert!(trace::waiting().iter().any(|l| l.contains(",partner,")));
    }

    /// His partner was on drift tyres, he was not (2026-12-27).
    #[test]
    fn the_partner_gets_the_tyres_you_recorded_on() {
        for yours in [false, true] {
            let mut r = Run::new(true);
            world().grip_reads = true;
            r.thing(world::YOUR_CAR, |t| t.grip = yours);
            r.get_in(world::PARKED);
            r.seconds(0.2);
            r.record_a_lap(0.0);
            assert_eq!(TO_SAVE.lock().unwrap().take().unwrap().drift_tyres, Some(yours));
            ask(Ask::Car);
            r.seconds(1.0);
            r.thing(world::YOUR_CAR, |t| t.at = Run::lap_place(0.0));
            ask(Ask::Go);
            r.seconds(20.0);
            assert_eq!(r.thing(world::PARKED, |t| t.grip), yours);
            let log = r.log();
            assert!(log.contains(if yours { "drift tyres, as you recorded it" } else { "normal tyres, as you recorded it" }), "{log}");
            assert_eq!(log.contains("the partner is on drift tyres (the game says so too)"), yours, "{log}");
            assert!(log.contains("partner's steering help: its front wheels "), "{log}");
        }
    }

    #[test]
    fn a_car_that_does_not_listen_is_told_apart_and_still_driven_round() {
        let mut r = Run::new(false);
        r.record_a_lap(0.0);
        // never sat in the parked car: the nearest one is taken
        r.thing(world::YOUR_CAR, |t| t.at = [0.5, 0.0, 5.0]);
        ask(Ask::Car);
        ask(Ask::Go);
        r.seconds(60.0);
        let log = r.log();
        assert!(log.contains("the nearest car"), "{log}");
        assert_eq!(log.matches("does NOT reach").count(), 2, "once standing, once rolling: {log}");
        assert!(log.contains("the game's own driver drives it, along the line only (the mod's steering did not reach it"), "{log}");
        assert_eq!((world().inputs, last_step::told(last_step::PARTNER).0), ([0.0; 4], 0), "nothing pressed");
        assert!(log.contains("lap 1 done"), "{log}");
        ask(Ask::LetGo);
        r.seconds(0.1);
    }

    #[test]
    fn a_partner_that_disappears_or_is_left_behind_does_no_harm() {
        let mut r = Run::new(true);
        r.record_a_lap(0.0);
        r.thing(world::YOUR_CAR, |t| t.at = [0.5, 0.0, 5.0]);
        ask(Ask::Car);
        ask(Ask::Go);
        r.seconds(12.0);
        // you go far away: it stands, with an order all the time
        r.thing(world::YOUR_CAR, |t| t.at = [900.0, 0.0, 0.0]);
        r.seconds(10.0);
        assert!(r.thing(world::PARKED, |t| t.speed) < 0.1 && world().idle < 0.1);
        let there = r.thing(world::PARKED, |t| t.at);
        r.thing(world::YOUR_CAR, |t| t.at = there);
        r.seconds(5.0);
        assert!(r.thing(world::PARKED, |t| t.speed) > 5.0, "{}", r.log());
        // the car is gone, as when a trainer clears the area
        world().things.remove(&world::PARKED);
        r.seconds(1.0);
        assert_eq!(r.partner(), None);
        assert!(r.log().contains("its car is gone"));
        assert_eq!(world().given_back, vec![world::WALKER]);
    }

    #[test]
    fn stopping_in_the_middle_of_the_check_leaves_no_handbrake_on() {
        // in the middle of the steering check, and of the handbrake pull on the first straight
        for (ending, hand) in [(Ask::Go, true), (Ask::LetGo, true), (Ask::Go, false), (Ask::LetGo, false)] {
            let mut r = Run::new(true);
            r.record_a_lap(0.0);
            r.thing(world::YOUR_CAR, |t| t.at = [0.5, 0.0, 5.0]);
            ask(Ask::Car);
            ask(Ask::Go);
            let mut pressed = false;
            for _ in 0..1000 {
                r.tick();
                pressed = if hand { world().inputs[3] > 0.5 } else { last_step::told(last_step::PARTNER).1 == 0.4 };
                if pressed {
                    break;
                }
            }
            assert!(pressed, "{}", r.log());
            ask(ending);
            r.seconds(0.4);
            assert_eq!((world().inputs, last_step::told(last_step::PARTNER).0), ([0.0; 4], 0), "{ending:?}");
            if ending == Ask::Go {
                // and it goes again
                ask(Ask::Go);
                r.seconds(48.0);
                assert!(r.log().contains("lap 1 done"), "{}", r.log());
                assert!(r.log().contains("steering: REACHES") && r.log().contains("handbrake for 0.") && !r.log().contains("does NOT reach"), "{}", r.log());
                ask(Ask::LetGo);
                r.seconds(0.1);
            }
        }
    }

    #[test]
    fn a_game_that_does_not_steer_a_parked_car_is_asked_again_while_it_rolls() {
        let mut r = Run::new(true);
        r.record_a_lap(0.0);
        world().only_rolling = true;
        r.thing(world::YOUR_CAR, |t| t.at = [0.5, 0.0, 5.0]);
        ask(Ask::Car);
        ask(Ask::Go);
        r.seconds(60.0);
        let log = r.log();
        for part in ["steering: does NOT reach", "steering while it rolls: REACHES", "back on the line", "driven like your recording 100%", "lap 1 done"] {
            assert!(log.contains(part), "no \"{part}\" in\n{log}");
        }
        ask(Ask::LetGo);
        r.seconds(0.1);
    }

    /// Accepting whichever way the wheels went would drive it off the road: both kinds of swapped are left to the game.
    #[test]
    fn a_car_steered_with_left_and_right_swapped_is_left_to_the_games_driver() {
        for (mirrored, why) in [(true, "does NOT reach"), (false, "turns the OTHER WAY")] {
            let mut r = Run::new(true);
            r.record_a_lap(0.0);
            (world().mirrored, world().other_way) = (mirrored, !mirrored);
            r.thing(world::YOUR_CAR, |t| t.at = [0.5, 0.0, 5.0]);
            ask(Ask::Car);
            ask(Ask::Go);
            r.seconds(75.0);
            let log = r.log();
            assert!(log.contains(why) && log.contains("lap 1 done"), "{mirrored}: {log}");
            assert_eq!((world().inputs, last_step::told(last_step::PARTNER).0), ([0.0; 4], 0));
            ask(Ask::LetGo);
            r.seconds(0.1);
        }
    }

    #[test]
    fn a_partner_thrown_off_its_line_is_brought_back_by_the_games_driver_and_goes_on() {
        let mut r = Run::new(true);
        r.record_a_lap(0.0);
        r.thing(world::YOUR_CAR, |t| t.at = [0.5, 0.0, 5.0]);
        ask(Ask::Car);
        ask(Ask::Go);
        r.seconds(9.0);
        r.thing(world::PARKED, |t| t.at[0] += 15.0);
        r.seconds(1.0);
        assert_eq!((world().inputs, last_step::told(last_step::PARTNER).0), ([0.0; 4], 0), "the game's driver has it");
        assert!(matches!(world().task, Some((_, _, world::Task::To(_, v))) if v <= 10.0), "gently, off the line");
        r.seconds(40.0);
        let log = r.log();
        for part in ["partner: lost it", "off its line", "partner: back on the line", "lost 1 times", "lap 1 done"] {
            assert!(log.contains(part), "no \"{part}\" in\n{log}");
        }
        ask(Ask::LetGo);
        r.seconds(0.1);
    }

    #[test]
    fn a_route_without_the_pedals_is_followed_by_the_games_driver_at_the_recorded_speed() {
        let mut r = Run::new(true);
        r.record_a_lap(0.0);
        {
            let mut st = state();
            let mut route = TO_SAVE.lock().unwrap().take().unwrap();
            route.points.iter_mut().for_each(|p| p.how = None);
            st.route = Path::new(&route);
        }
        r.thing(world::YOUR_CAR, |t| t.at = [0.5, 0.0, 5.0]);
        ask(Ask::Car);
        ask(Ask::Go);
        r.seconds(20.0);
        let log = r.log();
        assert!(log.contains("record it again"), "{log}");
        assert!(world().ours == 0.0 && r.thing(world::PARKED, |t| t.speed) > 12.0, "{log}");
        ask(Ask::LetGo);
        r.seconds(0.1);
    }

    /// "nothing spawned infront of me for a driver car" (0.37.1): it stood at the start of the route, 50 m away.
    #[test]
    fn the_copy_appears_in_front_of_you_wherever_the_route_starts() {
        let mut r = with_a_route();
        r.thing(world::YOUR_CAR, |t| (t.at, t.heading) = ([60.0, 30.0, 5.0], 1.0));
        r.thing(world::YOU, |t| t.at = [60.0, 30.0, 5.0]);
        ask(Ask::Car);
        r.seconds(6.0);
        let (car, _) = theirs().unwrap_or_else(|| panic!("{}", r.log()));
        let at = r.thing(car, |t| t.at);
        assert!((9.0..11.0).contains(&flat(at, [60.0, 30.0, 5.0])), "{at:?}");
        assert_eq!(whereabouts([60.0, 30.0, 5.0], 1.0, at), "10 m in front of you");
        assert_eq!(whereabouts([60.0, 30.0, 5.0], 1.0 + std::f32::consts::FRAC_PI_2, at), "10 m to your right");
        assert_eq!(whereabouts([60.0, 30.0, 5.0], 1.0 + std::f32::consts::PI, at), "10 m behind you");
        assert!(r.log().contains("the partner was made, and stands 0.0 m from there") && r.log().contains("visible: car yes, driver yes"), "{}", r.log());
        // uphill
        assert!((spot([0.0; 3], 0.0, 0.1)[2] - 1.5).abs() < 0.01);
        ask(Ask::LetGo);
        r.seconds(2.0);
        assert_tidy(&r);
    }

    #[test]
    fn nothing_happens_out_of_order() {
        let mut r = Run::new(true);
        for a in [Ask::Go, Ask::LetGo, Ask::Record] {
            ask(a);
            r.seconds(0.2);
        }
        assert!(r.partner().is_none() && state().recorder.is_none(), "on foot, nothing taken");
        ask(Ask::Car);
        ask(Ask::Go);
        r.seconds(0.5);
        assert_eq!(r.partner(), Some(Phase::Standing), "no route yet");
        // no one near to drive another
        ask(Ask::LetGo);
        r.seconds(0.1);
        world().things.retain(|e, t| !t.person || *e == world::YOU);
        ask(Ask::Car);
        r.seconds(0.1);
        assert_eq!(r.partner(), None);
        assert!(r.log().contains("nobody walks near enough"));
        // far from the start
        let mut r = { drop(r); Run::new(true) };
        r.record_a_lap(0.0);
        ask(Ask::Car);
        r.thing(world::YOUR_CAR, |t| t.at = [500.0, 0.0, 0.0]);
        ask(Ask::Go);
        r.seconds(0.2);
        assert_ne!(r.partner(), Some(Phase::Driving));
        ask(Ask::LetGo);
        r.seconds(0.1);
    }

    /// Records a lap and leaves you at its start, with a game that makes what it is asked for.
    fn with_a_route() -> Run {
        let mut r = Run::new(true);
        r.record_a_lap(0.0);
        r.thing(world::YOUR_CAR, |t| t.at = [0.5, 0.0, 5.0]);
        world().racers = true;
        COPY.store(true, Relaxed);
        r
    }
    fn theirs() -> Option<(Ent, Ent)> {
        state().partner.as_ref().map(|p| (p.car, p.driver))
    }
    fn made() -> usize {
        world().created as usize
    }
    fn back_and_removed() -> (Vec<Ent>, Vec<Ent>) {
        let w = world();
        (w.given_back.clone(), w.removed.clone())
    }
    /// Nothing of ours is left in the game.
    fn assert_tidy(r: &Run) {
        let w = world();
        assert!(w.things.values().all(|t| t.made == 0), "{}", r.log());
        assert!(w.models.is_empty() && w.tasks.is_empty(), "{:?}", w.models);
        stand_in::heap(|h| assert!(h.held.iter().all(|t| *t == 0), "a task is still held"));
        let st = state();
        assert!(st.leaving.is_empty() && st.late.is_empty() && st.making.is_none());
    }

    #[test]
    fn a_copy_of_your_car_with_its_own_driver_goes_round_and_is_removed_again() {
        let mut r = with_a_route();
        r.seconds(0.4);
        assert_eq!(rows().car, "make it");
        ask(Ask::Car);
        r.seconds(0.4);
        assert_eq!(rows().car, "on its way");
        // pressed too early: it goes once it is there
        ask(Ask::Go);
        r.seconds(5.0);
        let (car, driver) = theirs().unwrap_or_else(|| panic!("{}", r.log()));
        assert_eq!(r.thing(driver, |t| (t.made, t.hidden, t.seat, t.mission, t.calm)), (1, false, car, true, true));
        assert_eq!(r.thing(car, |t| (t.made, t.mission)), (1, true));
        assert!(!r.thing(world::WALKER, |t| t.mission), "nobody from the street");
        r.seconds(6.0);
        let mut its = r.thing(car, |t| t.parts.clone());
        its.sort_unstable();
        assert_eq!((its, r.thing(car, |t| t.dirt)), ((100..240).collect(), 0.4), "{}", r.log());
        r.seconds(60.0);
        let log = r.log();
        for part in ["a copy of your Karin Futo", "with a driver made for it; in the driver's seat: yes", "has all 140 parts of your car", "lap 1 done"] {
            assert!(log.contains(part), "no \"{part}\" in\n{log}");
        }
        assert_eq!(world().created, 2);

        ask(Ask::LetGo);
        r.seconds(2.0);
        assert_eq!(world().removed, vec![driver, car], "the driver first");
        assert!(world().given_back.is_empty());
        assert!(r.log().contains("the copy of your car is removed"));
        assert_tidy(&r);
        // and again
        ask(Ask::Car);
        r.seconds(5.0);
        assert!(theirs().is_some_and(|t| t.0 != car || t.1 != driver));
        ask(Ask::LetGo);
        r.seconds(2.0);
        assert_tidy(&r);
    }

    #[test]
    fn without_the_right_token_the_game_is_never_asked_to_make_anything() {
        for loader_known in [true, false] {
            let mut r = with_a_route();
            stand_in::fresh(false);
            stand_in::heap(|h| h.known = loader_known);
            ask(Ask::Car);
            r.seconds(17.0);
            assert_eq!((theirs(), world().created), (None, 0));
            assert!(r.log().contains("could not be asked for") && r.log().contains("Turn off \"Copy of your car\""), "{}", r.log());
            assert_tidy(&r);
            // a car that stands there, driven by someone from the street, still works
            COPY.store(false, Relaxed);
            ask(Ask::Car);
            r.seconds(18.0);
            assert_eq!((theirs(), world().created), (Some((world::PARKED, world::WALKER)), 0), "{}", r.log());
            ask(Ask::LetGo);
            r.seconds(1.0);
            assert_eq!(world().given_back, vec![world::WALKER, world::PARKED]);
            assert_tidy(&r);
        }
    }

    #[test]
    fn a_car_or_driver_that_comes_too_late_is_removed() {
        for wait in [0.2, 0.9, 1.2, 2.6, 3.0] {
            let mut r = with_a_route();
            ask(Ask::Car);
            r.seconds(wait);
            assert!(theirs().is_none() && state().making.is_some(), "{wait}");
            ask(Ask::LetGo);
            r.seconds(6.0);
            assert_eq!(theirs(), None);
            assert_eq!(made(), world().removed.len(), "{wait} {}", r.log());
            assert_tidy(&r);
        }
    }

    #[test]
    fn a_copy_you_got_in_yourself_is_not_deleted_under_you() {
        let mut r = with_a_route();
        ask(Ask::Car);
        r.seconds(6.0);
        let (car, driver) = theirs().unwrap();
        // you pull its driver out and take the wheel
        r.thing(driver, |t| t.seat = NONE);
        r.get_in(car);
        r.seconds(3.0);
        assert_eq!(theirs(), None);
        assert_eq!(back_and_removed(), (vec![car], vec![driver]), "{}", r.log());
    }

    #[test]
    fn what_the_game_refuses_to_make_is_said_and_leaves_nothing_behind() {
        // no car
        let mut r = with_a_route();
        world().makes = [true, false];
        ask(Ask::Car);
        r.seconds(5.0);
        assert!(theirs().is_none() && r.log().contains("the game would not make the copy"), "{}", r.log());
        assert_tidy(&r);
        drop(r);
        // no driver: someone from the street drives the copy
        let mut r = with_a_route();
        world().makes = [false, true];
        ask(Ask::Car);
        r.seconds(6.0);
        let (car, driver) = theirs().unwrap_or_else(|| panic!("{}", r.log()));
        assert_eq!((driver, r.thing(car, |t| t.made)), (world::WALKER, 1));
        ask(Ask::LetGo);
        r.seconds(2.0);
        // who sits in it drives off in it: never deleted from under anyone
        assert_eq!(back_and_removed(), (vec![world::WALKER, car], vec![]));
        assert!(r.log().contains("the copy of your car is left to the game (someone sits in it)"));
        drop(r);
        // nor anyone on the street: the copy goes again
        let mut r = with_a_route();
        world().makes = [false, true];
        world().things.retain(|e, t| !t.person || *e == world::YOU);
        ask(Ask::Car);
        r.seconds(8.0);
        assert!(theirs().is_none() && r.log().contains("nobody walks near enough"), "{}", r.log());
        assert_tidy(&r);
    }

    #[test]
    fn your_drift_is_scored_against_your_cars_own_target_and_logged() {
        let mut r = Run::new(true);
        r.get_in(world::YOUR_CAR);
        r.seconds(1.0);
        // 34 degrees at 40 mph: a Sultan's full rate
        let v = 40.0 / MPH;
        r.motion(v * 34f32.to_radians().cos(), v * 34f32.to_radians().sin());
        r.seconds(3.0);
        r.motion(v, 0.0);
        r.seconds(2.0);
        let log = r.log();
        assert!(log.contains("front drive 24% (its wheels say 10%, its handling 0.48): full angle points at 34 deg"), "{log}");
        let line = log.lines().find(|l| l.contains("drift score: Karin Sultan")).unwrap_or_else(|| panic!("{log}"));
        assert!(line.contains(": 267 points (227 without the balance), 3.0 s at 34 deg (most 34) and 40 mph"), "{line}");
    }
}
