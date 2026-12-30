//! Vehicle radio and manual ignition, on the existing script tick only.
//! The guarded direct radio override is ported from the earlier Enhanced Motion v0.2.5
//! and LARP radio-v0.9.64 reference (GotTwoApples / TideOPL and contributors, GPL-3.0).
use super::{gearbox, image, log, natives::{self, Native}, overlay, tick};
use crate::{actions::{IGNITION, RADIO_NEXT, RADIO_PREV, RADIO_TOGGLE, RADIO_VOLUME_DOWN, RADIO_VOLUME_UP, VOLUME_MASK}, cabin_logic::{self, Engine, StartBy, Starter, RADIO_OFF}};
use std::{collections::{BTreeMap, VecDeque}, path::Path, sync::{Mutex, OnceLock, atomic::{AtomicBool, AtomicU32, Ordering::Relaxed}}};

type Vehicle = [u64; 2];
#[derive(Clone, Copy)]
struct Command { car: Vehicle, bit: u32, at: u64, brake: f32, clutch: f32 }
static QUEUE: Mutex<VecDeque<Command>> = Mutex::new(VecDeque::new());
static NAMES: OnceLock<BTreeMap<u32,String>> = OnceLock::new();
pub static IGNITION_ENABLED: AtomicBool = AtomicBool::new(false);
/// Auto start: the engine starts when you get in. Off, the gas starts it. The Ignition button, switched on, goes before both.
pub static AUTO_START: AtomicBool = AtomicBool::new(false);
/// The wheel's gas pedal as pressed, 0..1 (f32 bits), while it may start the engine.
static GAS: AtomicU32 = AtomicU32::new(0);
static BLOCK_DRIVE: AtomicBool = AtomicBool::new(false);
static ENABLE_INPUT: AtomicBool = AtomicBool::new(false);

#[derive(Default)]
struct Cabin {
    car: Vehicle,
    last_station: Option<u32>,
    // (target, index, verify after, deadline); serialized rapid dial detents.
    radio_pending: Option<(u32,u32,u64,u64)>,
    radio_scan: Option<Scan>,
    catalog: Vec<(u32,u32)>,
    catalog_at: u64,
    ignition_pending: Option<(bool,u64,u64)>,
    ignition_off_requested: bool,
    next_engine_poll: u64,
    engine_read_at: u64,
    manual_was_enabled: bool,
    starter: Starter,
    starts_logged: u32,
    // Remember the last requested persistence flag for this driver session. The game retains it on exit.
    keep_running_applied: Option<bool>,
}
static STATE: Mutex<Option<Cabin>> = Mutex::new(None);
// Bounded ownership history so disabling manual ignition after re-entering a car
// can undo OUR flag without altering normal stock vehicles or unattended cars.
static KEPT_RUNNING: Mutex<VecDeque<Vehicle>> = Mutex::new(VecDeque::new());

struct Scan { cmd: Command, count: u32, at: u64, index: u32, list: Vec<(u32,u32)> }

pub fn configure_names(dir: &Path) {
    let mut names = cabin_logic::built_in_names();
    if let Some(parent) = dir.parent() {
        if let Ok(s) = std::fs::read_to_string(parent.join("EnhancedMotion").join("enhanced-radio-names.ini")) {
            names.extend(cabin_logic::names(&s));
        }
    }
    if let Ok(s) = std::fs::read_to_string(dir.join("enhanced-radio-names.ini")) {
        names.extend(cabin_logic::names(&s));
    }
    if let Ok(s) = std::fs::read_to_string(dir.join("radio-names.ini")) {
        names.extend(cabin_logic::names(&s));
    }
    log::line(format!("radio: {} station names loaded; unknown stations use their index, hashes only in log", names.len()));
    let _ = NAMES.set(names);
}

pub fn set_input_active(active: bool) {
    let was = ENABLE_INPUT.swap(active, Relaxed);
    if !active { GAS.store(0,Relaxed); }
    if !active && was {
        if let Ok(mut q) = QUEUE.lock() { q.clear(); }
    }
}

/// Device thread, after [`set_input_active`]: the gas pedal, before cruise or the limiter shape it.
pub fn set_gas(gas: f32) {
    GAS.store(if ENABLE_INPUT.load(Relaxed) { gas.to_bits() } else { 0 },Relaxed);
}

/// Device thread, one entry per button edge, including fast rotary detents.
pub fn enqueue(bits: u32, brake: f32, clutch: f32) {
    if !ENABLE_INPUT.load(Relaxed) { return; }
    let car = tick::vehicle_handle();
    if car == [0,0] { return; }
    if let Ok(mut q) = QUEUE.lock() {
        let bits=if bits & VOLUME_MASK == VOLUME_MASK { bits & !VOLUME_MASK } else { bits };
        for bit in [IGNITION, RADIO_TOGGLE, RADIO_PREV, RADIO_NEXT, RADIO_VOLUME_DOWN, RADIO_VOLUME_UP] {
            if bits & bit == 0 { continue; }
            if q.len() >= 16 { log::line("cabin: command queue full"); break; }
            q.push_back(Command { car, bit, at: tick::now_ms(), brake, clutch });
        }
    }
}

pub fn blocks_drive() -> bool { IGNITION_ENABLED.load(Relaxed) && BLOCK_DRIVE.load(Relaxed) }

unsafe fn read(n: Native, a: &[u64]) -> Option<u32> {
    unsafe { natives::call_checked(n,a) }.map(|r| r[0] as u32).filter(|v| *v != u32::MAX)
}
unsafe fn boolean(n: Native, a: &[u64]) -> Option<bool> {
    match unsafe { natives::call_checked(n,a) }.map(|r| r[0] as u8) { Some(0) => Some(false), Some(1) => Some(true), _ => None }
}
unsafe fn current_driver(car: Vehicle) -> bool {
    let Some(me) = (unsafe { natives::call(Native::PLAYER_PED_ID,&[]) }) else { return false };
    let Some(veh) = (unsafe { natives::call(Native::GET_VEHICLE_PED_IS_USING,&[me[0],me[1],0]) }) else { return false };
    let Some(driver) = (unsafe { natives::call(Native::GET_PED_IN_VEHICLE_SEAT,&[car[0],car[1],u64::from((-1i32) as u32)]) }) else { return false };
    me[0] != u64::MAX && [me[0],me[1]] != [0,0] &&
        [veh[0],veh[1]] == car && [driver[0],driver[1]] == [me[0],me[1]]
}

unsafe fn radio_state(car: Vehicle) -> (Option<bool>, Option<u32>, Option<u32>) {
    let on = unsafe { boolean(Native::RADIO_IS_ON,&[car[0],car[1],0]) };
    let cur = unsafe { read(Native::RADIO_CURRENT,&car) };
    let tuned = unsafe { read(Native::RADIO_TUNED,&car) };
    (on,cur,tuned)
}
unsafe fn scan_start(cmd:Command,now:u64) -> Option<Scan> {
    let count=unsafe { read(Native::RADIO_COUNT,&[]) }.filter(|n| (1..=128).contains(n))?;
    Some(Scan {cmd,count,at:now,index:0,list:Vec::new()})
}

/// At most four native calls per script tick, never all 128 in a frame.
unsafe fn scan_step(scan:&mut Scan) {
    for _ in 0..4 {
        if scan.index>=scan.count { break; }
        let i=scan.index;
        scan.index+=1;
        if let Some(h)=unsafe { read(Native::RADIO_HASH_AT,&[u64::from(i)]) }.filter(|h| cabin_logic::valid_station(*h)) {
            if !scan.list.iter().any(|&(v,_)| v==h) { scan.list.push((h,i+1)); }
        }
    }
}
fn notice_station(hash: u32,index: u32) {
    let name = NAMES.get().and_then(|n| n.get(&hash)).cloned().unwrap_or_else(|| format!("Station {index:02}"));
    log::line(format!("radio: confirmed station {index} hash={hash:08x} label={name}"));
    overlay::message(format!("Radio: {name}"),2.5);
}

// Direct radio route from the previously game-confirmed reference. No retained audio pointers.
// Fail closed on signature, executable page, driver, manager, emitter, or station mismatch.
const FIND: usize=0x009c9040;
const GET: usize=0x04fd45c0;
const GET_MUT: usize=0x0183b510;
const CTOR: usize=0x014e4890;
const PUSH: usize=0x014e4fc0;
fn executable(at: usize) -> bool {
    use windows_sys::Win32::System::Memory::{VirtualQuery, MEMORY_BASIC_INFORMATION, MEM_COMMIT, PAGE_GUARD};
    let mut m: MEMORY_BASIC_INFORMATION = unsafe { std::mem::zeroed() };
    let n=unsafe { VirtualQuery(at as *const _,&mut m,std::mem::size_of::<MEMORY_BASIC_INFORMATION>()) };
    n != 0 && m.State == MEM_COMMIT && m.Protect & PAGE_GUARD == 0 && matches!(m.Protect & 0xff, 0x10|0x20|0x40|0x80)
}
fn ptr(p: usize, off: usize) -> Option<usize> {
    let b=image::read(p.checked_add(off)?,8)?;
    let v=u64::from_le_bytes(b.try_into().ok()?) as usize;
    (v >= 0x10000 && v < 0x0000_8000_0000_0000 && image::readable(v,8)).then_some(v)
}
fn uint(p:usize, off:usize) -> Option<u32> {
    Some(u32::from_le_bytes(image::read(p.checked_add(off)?,4)?.try_into().ok()?))
}
fn hash(p: usize) -> Option<u32> { uint(ptr(p,0x360)?,8) }
#[repr(C,align(16))]
struct Override([u8;0x40]);

unsafe fn direct_radio(car: Vehicle, active: Option<u32>, wanted: u32) -> Option<bool> {
    let base=image::base();
    if base==0 || ![FIND,GET,GET_MUT,CTOR,PUSH].iter().all(|r| executable(base+*r)) ||
        !image::read(base+PUSH,12).is_some_and(|b| b.as_slice()==&[0x41,0x57,0x41,0x56,0x41,0x55,0x41,0x54,0x56,0x57,0x55,0x53]) ||
        !image::read(base+GET,7).is_some_and(|b| b.as_slice()==&[0x48,0x83,0xec,0x28,0x48,0x85,0xc9]) { return None; }
    if !unsafe { current_driver(car) } { return None; }
    let mgr=ptr(base,0x0ab5cdf8)?;
    if image::read(mgr+0xfff,1)?.first().copied()!=Some(1) { return None; }
    let veh=ptr(mgr,0xf90)?;
    if ptr(base,0x0ab760c8)!=Some(veh) { return None; }
    let count=uint(mgr,0x840).filter(|c| (1..=256).contains(c))?;
    let get: unsafe extern "system" fn(usize)->usize=unsafe { std::mem::transmute(base+GET) };
    let get_mut: unsafe extern "system" fn(usize)->usize=unsafe { std::mem::transmute(base+GET_MUT) };
    let find: unsafe extern "system" fn(usize,u32)->usize=unsafe { std::mem::transmute(base+FIND) };
    let ctor: unsafe extern "system" fn(*mut u8)->*mut u8=unsafe { std::mem::transmute(base+CTOR) };
    let push: unsafe extern "system" fn(usize,*const u8)->u8=unsafe { std::mem::transmute(base+PUSH) };
    let em=unsafe { get(veh) };
    if em<0x10000 || !image::readable(em,0x1c8) { return None; }
    if active.is_some_and(cabin_logic::valid_station) && ptr(em,0x1c0).and_then(hash)!=active { return None; }
    let target=if wanted==RADIO_OFF { 0 } else {
        let target=unsafe { find(mgr,wanted) };
        if !(0..count).any(|i| ptr(mgr,0x40+i as usize*8)==Some(target)) || hash(target)!=Some(wanted) { return None; }
        target
    };
    if !unsafe { current_driver(car) } || ptr(mgr,0xf90)!=Some(veh) || ptr(base,0x0ab760c8)!=Some(veh) ||
        image::read(mgr+0xfff,1)?.first().copied()!=Some(1) || unsafe { get_mut(veh) }!=em { return None; }
    let mut packet=Override([0;0x40]);
    let addr=packet.0.as_mut_ptr();
    if unsafe { ctor(addr) }!=addr { return None; }
    packet.0[..8].copy_from_slice(&(target as u64).to_le_bytes());
    let state:u64=if wanted==RADIO_OFF { 0x0000000200000002 } else { 0x0000000100000001 };
    packet.0[0x20..0x28].copy_from_slice(&state.to_le_bytes());
    packet.0[0x28..0x2c].copy_from_slice(&4i32.to_le_bytes());
    packet.0[0x2c..0x30].copy_from_slice(&u32::MAX.to_le_bytes());
    packet.0[0x38]|=0x40;
    Some(unsafe { push(em,packet.0.as_ptr()) }!=0)
}

unsafe fn radio_command(s: &mut Cabin, cmd: Command, now:u64) {
    let car=s.car;
    let (on,cur,tuned)=unsafe { radio_state(car) };
    let active=cur.filter(|h| cabin_logic::valid_station(*h));
    if unsafe { boolean(Native::RADIO_HAS,&[]) }==Some(false) && active.is_none() &&
        !tuned.is_some_and(cabin_logic::valid_station) {
        log::line("radio: vehicle has no available radio");
        overlay::message("Radio unavailable",2.0);
        return;
    }
    if let Some(h)=active { s.last_station=Some(h); }
    if s.catalog.is_empty() || now.saturating_sub(s.catalog_at)>30_000 {
        s.radio_scan=unsafe { scan_start(cmd,now) };
        if s.radio_scan.is_none() {
            overlay::message("Radio unavailable",2.0);
            log::line("radio: station list unavailable");
        }
        return;
    }
    let list=&s.catalog;
    let pos=active.or(tuned.filter(|h| cabin_logic::valid_station(*h))).or(s.last_station);
    let (wanted,index)=if cmd.bit==RADIO_TOGGLE {
        match on {
            Some(true)=>(RADIO_OFF,0),
            Some(false)=>s.last_station.and_then(|h| list.iter().copied().find(|&(v,_)| v==h))
                .or_else(|| pos.and_then(|h| list.iter().copied().find(|&(v,_)| v==h))).unwrap_or(list[0]),
            None=>{ log::line("radio: on/off state unavailable"); overlay::message("Radio state unavailable",2.0); return; }
        }
    } else {
        cabin_logic::next_station(list,pos,cmd.bit==RADIO_PREV).unwrap_or(list[0])
    };
    let direct=unsafe { direct_radio(car,cur,wanted) };
    let accepted=match direct {
        Some(ok)=>ok,
        None=>unsafe {
            if wanted==RADIO_OFF {
                natives::call(Native::RADIO_OFF,&[car[0],car[1],1]).is_some()
            } else {
                if on==Some(false) { let _=natives::call(Native::RADIO_ON,&[car[0],car[1],1]); }
                let already=pos==Some(wanted) && cmd.bit==RADIO_TOGGLE;
                already || boolean(Native::RADIO_CHANGE,&[car[0],car[1],u64::from(wanted),1,0])==Some(true)
            }
        },
    };
    log::line(format!("radio: request {wanted:08x}, direct={direct:?}, accepted={accepted}"));
    if accepted { s.radio_pending=Some((wanted,index,now+200,now+2500)); }
    else { overlay::message("Radio request unavailable",2.0); }
}

// The older Enhanced Motion / Fusion media preference path: exactly this build, 0..10.
// This affects the in-game media slider (not Windows/master sound), not an unverified per-emitter gain native.
fn volume_command(up: bool) {
    use windows_sys::Win32::System::Memory::{VirtualQuery, MEMORY_BASIC_INFORMATION, MEM_COMMIT, PAGE_GUARD, PAGE_READWRITE, PAGE_WRITECOPY};
    const MEDIA_RVA: usize = 0x09F1_5E98;
    fn level(at:usize) -> Option<u32> {
        let mut bytes=[0u8;4];
        if !image::safe_read(at,&mut bytes) { return None; }
        let n=u32::from_le_bytes(bytes);
        (n<=10).then_some(n)
    }
    let result=(||->Option<(u32,u32,bool,Option<u32>)>{
        let base=image::base();
        if base==0 || MEDIA_RVA+4>image::IMAGE_SIZE as usize ||
            image::pe_identity(&image::read(base,0x1000)?)!=Some((image::TIMESTAMP,image::IMAGE_SIZE)) { return None; }
        let at=base.checked_add(MEDIA_RVA)?;
        let mut m:MEMORY_BASIC_INFORMATION=unsafe { std::mem::zeroed() };
        let queried=unsafe { VirtualQuery(at as *const _,&mut m,std::mem::size_of::<MEMORY_BASIC_INFORMATION>()) };
        if queried!=std::mem::size_of::<MEMORY_BASIC_INFORMATION>() || m.State!=MEM_COMMIT || m.Protect & PAGE_GUARD != 0 ||
            !matches!(m.Protect & 0xff,PAGE_READWRITE | PAGE_WRITECOPY) || at<m.BaseAddress as usize ||
            at.checked_add(4)? > (m.BaseAddress as usize).checked_add(m.RegionSize)? { return None; }
        let old=level(at)?;
        let next=cabin_logic::volume_step(old,up)?;
        if next==old { return Some((old,next,true,Some(old))); }
        if level(at)!=Some(old) { return None; }
        let written=image::safe_write(at,&next.to_le_bytes());
        Some((old,next,written,level(at)))
    })();
    log::line(format!("radio volume: media preference old/request/write/readback={result:?}"));
    match result {
        Some((_,next,true,Some(actual))) if actual==next => overlay::message(format!("Media volume: {}%",actual*10),1.5),
        _ => overlay::message("Radio volume unavailable",2.0),
    }
}

/// Native persistence flag, not an engine restart. Never touch another driver's vehicle.
unsafe fn apply_keep_running(s:&mut Cabin,wanted:bool) {
    if s.keep_running_applied==Some(wanted) || !natives::has(Native::SET_VEHICLE_KEEP_ENGINE_ON_WHEN_ABANDONED) ||
        !unsafe { current_driver(s.car) } { return; }
    if unsafe { natives::call(Native::SET_VEHICLE_KEEP_ENGINE_ON_WHEN_ABANDONED,&[s.car[0],s.car[1],u64::from(wanted)]) }.is_some() {
        s.keep_running_applied=Some(wanted);
        if let Ok(mut kept)=KEPT_RUNNING.lock() {
            kept.retain(|&v| v!=s.car);
            if wanted {
                if kept.len()>=64 { kept.pop_front(); }
                kept.push_back(s.car);
            }
        }
        // Void native: log request, do not claim a readback.
        log::line(format!("ignition: keep-engine-on-when-abandoned requested={wanted}"));
    }
}

unsafe fn engine_command(s: &mut Cabin, cmd: Command, now:u64) {
    if !IGNITION_ENABLED.load(Relaxed) { overlay::message("the Ignition button is off: switch it on in the menu, Everyday driving page",3.0); return; }
    let Some(running)=(unsafe { boolean(Native::GET_IS_VEHICLE_ENGINE_RUNNING,&s.car) }) else {
        overlay::message("Ignition unavailable",2.0); return;
    };
    let speed=unsafe { read(Native::GET_ENTITY_SPEED,&s.car) }.map(f32::from_bits);
    if !cabin_logic::ignition_permitted(speed,running,gearbox::is_manual(),cmd.brake,cmd.clutch) {
        log::line(format!("ignition: blocked speed={speed:?} running={running} brake={} clutch={}",cmd.brake,cmd.clutch));
        overlay::message(if running { "Ignition: stop vehicle first" } else { "Ignition: stop and press brake / clutch" },2.5);
        return;
    }
    // Before shutdown, clear persistence so the game cannot retain a stopped engine.
    if running { unsafe { apply_keep_running(s,false) }; }
    if unsafe { natives::call(Native::SET_VEHICLE_ENGINE_ON,&[s.car[0],s.car[1],u64::from(!running),0,1]) }.is_some() {
        s.ignition_pending=Some((!running,now+100,now+2000));
        s.ignition_off_requested=running;
        // Block wheel drive immediately when stopping, release for crank after positive readback.
        BLOCK_DRIVE.store(true,Relaxed);
        log::line(format!("ignition: requested {}",if running {"off"} else {"on"}));
    } else { overlay::message("Ignition native unavailable",2.0); }
}

/// With the Ignition button off: Auto start and the gas pedal.
unsafe fn start_engine(s:&mut Cabin,now:u64) {
    let Some(running)=(unsafe { boolean(Native::GET_IS_VEHICLE_ENGINE_RUNNING,&s.car) }) else { return };
    let auto=AUTO_START.load(Relaxed);
    let Some(did)=s.starter.step(now,running,auto,f32::from_bits(GAS.load(Relaxed))) else { return };
    let by=|b| if b==StartBy::Gas {"the gas pedal"} else {"Auto start"};
    let said=match did {
        Engine::Start(b)=>{
            // not instantly, and the game may go on starting it by itself (the last argument)
            let asked=unsafe { current_driver(s.car) &&
                natives::call(Native::SET_VEHICLE_ENGINE_ON,&[s.car[0],s.car[1],1,0,0]).is_some() };
            format!("engine: off, start asked for by {}{}",by(b),if asked {""} else {", but you are not its driver"})
        }
        Engine::Runs(b,ms)=>format!("engine: runs, {:.1} s after {} asked",ms as f32/1000.0,by(b)),
        Engine::Refused(b)=>format!("engine: did NOT start after {} asked",by(b)),
        Engine::RunsByItself=>format!("engine: runs, started by the game or another key (Auto start {})",if auto {"on"} else {"off"}),
    };
    // a bicycle or a wreck would say it for ever
    s.starts_logged+=1;
    if s.starts_logged<=12 { log::line(said); }
}

pub unsafe fn update(car:Vehicle,now:u64) {
    let Ok(mut slot)=STATE.lock() else { return };
    if car==[0,0] {
        // Do not clear the game's persistence flag when leaving a running vehicle.
        *slot=None;
        BLOCK_DRIVE.store(false,Relaxed);
        if let Ok(mut q)=QUEUE.lock(){ q.clear(); }
        return;
    }
    if slot.as_ref().is_none_or(|s| s.car!=car) {
        *slot=Some(Cabin { car,..Default::default() });
        BLOCK_DRIVE.store(false,Relaxed);
    }
    let Some(s)=slot.as_mut() else { return };
    let enabled=IGNITION_ENABLED.load(Relaxed) && natives::has(Native::SET_VEHICLE_ENGINE_ON) &&
        natives::has(Native::GET_IS_VEHICLE_ENGINE_RUNNING);
    if !enabled {
        let we_kept_it=s.keep_running_applied==Some(true) ||
            KEPT_RUNNING.lock().map(|kept| kept.contains(&car)).unwrap_or(false);
        if we_kept_it { unsafe { apply_keep_running(s,false) }; }
        if s.manual_was_enabled && s.ignition_off_requested && unsafe { current_driver(car) } {
            // Preserve a running engine if another game action started it in the meantime.
            if let Some(running)=unsafe { boolean(Native::GET_IS_VEHICLE_ENGINE_RUNNING,&car) } {
                let _=unsafe { natives::call(Native::SET_VEHICLE_ENGINE_ON,&[car[0],car[1],u64::from(running),1,0]) };
            }
        }
        s.ignition_pending=None;
        s.ignition_off_requested=false;
        BLOCK_DRIVE.store(false,Relaxed);
        if now>=s.next_engine_poll && natives::has(Native::SET_VEHICLE_ENGINE_ON) {
            s.next_engine_poll=now+100;
            unsafe { start_engine(s,now) };
        }
    } else { s.starter.stand_down(); }
    if enabled && !s.manual_was_enabled && !natives::has(Native::SET_VEHICLE_KEEP_ENGINE_ON_WHEN_ABANDONED) {
        log::line("ignition: keep-running-on-exit native unavailable on this image");
        overlay::message("Ignition: keep running on exit unavailable",2.5);
    }
    s.manual_was_enabled=enabled;
    if enabled && now>=s.next_engine_poll {
        s.next_engine_poll=now+100;
        if let Some(running)=unsafe { boolean(Native::GET_IS_VEHICLE_ENGINE_RUNNING,&car) } {
            s.engine_read_at=now;
            // Don't force the motor off merely because the feature is enabled. Preserve a running engine on entry.
            BLOCK_DRIVE.store(!running || s.ignition_pending.is_some(),Relaxed);
            if let Some((wanted,after,deadline))=s.ignition_pending {
                if now>=after && (running==wanted || now>=deadline) {
                    s.ignition_pending=None;
                    BLOCK_DRIVE.store(!running,Relaxed);
                    if running==wanted {
                        overlay::message(if running {"Ignition on"} else {"Ignition off"},2.0);
                        log::line(format!("ignition: confirmed running={running}"));
                    } else {
                        s.ignition_off_requested=false;
                        overlay::message("Ignition: no confirmed change",2.0);
                        log::line("ignition: readback did not match request");
                    }
                }
            }
            // Confirmed running engine -> retain on exit, confirmed stopped -> do not retain.
            let keep=cabin_logic::keep_engine_on(running,s.ignition_pending.map(|(wanted,_,_)| wanted));
            unsafe { apply_keep_running(s,keep) };
        } else if s.ignition_pending.is_some_and(|(_,_,d)| now>=d) || (s.ignition_pending.is_none() && now.saturating_sub(s.engine_read_at)>500 && BLOCK_DRIVE.load(Relaxed)) {
            s.ignition_pending=None;
            BLOCK_DRIVE.store(false,Relaxed);
            log::line("ignition: readback unavailable; wheel interlock released");
        }
    }
    if let Some((wanted,index,after,deadline))=s.radio_pending {
        if now>=after {
            let (on,cur,tuned)=unsafe { radio_state(car) };
            let ok=if wanted==RADIO_OFF { on==Some(false) || cur==Some(RADIO_OFF) }
                else { (cur==Some(wanted) && on!=Some(false)) ||
                    (cur.is_none() && tuned==Some(wanted) && on==Some(true) &&
                    unsafe { read(Native::RADIO_PLAYER_HASH,&[]) }==Some(wanted)) };
            if ok || now>=deadline {
                s.radio_pending=None;
                if ok {
                    if wanted==RADIO_OFF { overlay::message("Radio off",2.0); log::line("radio: confirmed off"); }
                    else { s.last_station=Some(wanted); notice_station(wanted,index); }
                } else {
                    log::line(format!("radio: no confirmed change wanted={wanted:08x} actual={cur:?} on={on:?}"));
                    overlay::message("Radio: no confirmed change",2.0);
                    if let Ok(mut q)=QUEUE.lock(){q.retain(|c| c.bit==IGNITION || c.bit & VOLUME_MASK != 0);}
                }
            } else {
                s.radio_pending=Some((wanted,index,now+100,deadline));
            }
        }
    }
    if !ENABLE_INPUT.load(Relaxed) { s.radio_scan=None; }
    if let Some(mut scan)=s.radio_scan.take() {
        if now.saturating_sub(scan.at)>2500 || !unsafe { current_driver(car) } {
            log::line("radio: station scan cancelled");
        } else {
            unsafe { scan_step(&mut scan) };
            if scan.index<scan.count { s.radio_scan=Some(scan); }
            else if scan.list.is_empty() {
                overlay::message("Radio: no available stations",2.0);
            } else {
                for &(h,i) in &scan.list {
                    let name=NAMES.get().and_then(|n| n.get(&h)).map(String::as_str).unwrap_or("(name not mapped)");
                    log::line(format!("radio catalog: index={i} hash={h:08x} name={name}"));
                }
                s.catalog=scan.list;
                s.catalog_at=now;
                unsafe { radio_command(s,scan.cmd,now) };
            }
        }
    }
    let cmd=QUEUE.lock().ok().and_then(|mut q| {
        q.retain(|c| c.car==car && now.saturating_sub(c.at)<3000);
        let i=q.iter().position(|c| if c.bit==IGNITION { s.ignition_pending.is_none() } else if c.bit & VOLUME_MASK != 0 { true } else { s.radio_pending.is_none() && s.radio_scan.is_none() })?;
        q.remove(i)
    });
    let Some(cmd)=cmd else { return };
    if !ENABLE_INPUT.load(Relaxed) || !unsafe { current_driver(car) } { return; }
    if cmd.bit==IGNITION { unsafe { engine_command(s,cmd,now) }; }
    else if cmd.bit & VOLUME_MASK != 0 { volume_command(cmd.bit==RADIO_VOLUME_UP); }
    else { unsafe { radio_command(s,cmd,now) }; }
}
