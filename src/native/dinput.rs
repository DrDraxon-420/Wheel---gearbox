//! The force straight through DirectInput (0.58.0), without SDL in between. SDL cannot say "for ever" to Windows: its
//! longest effect arrives 999 microseconds short of the value Windows takes for it, and a driver with a small timer
//! ends it (Biqjunior's Simagic, after 35 s).
//!
//! SDL still reads the wheel, and it holds it exclusively, which only one owner can. So the effects are made on the
//! very DirectInput device SDL has open, found in SDL's joystick object by reading it. Where SDL reads the wheel some
//! other way (raw HID), nobody holds it in DirectInput and a device of our own takes it. When neither works the caller
//! goes through SDL as before.
//!
//! Everything here runs on the device thread, the one SDL was started on.

use std::cell::{Cell, RefCell};
use std::ffi::c_void;

use windows::core::{IUnknown, Interface, BOOL, GUID, HRESULT};
use windows::Win32::Devices::HumanInterfaceDevice::*;
use windows::Win32::Foundation::{HINSTANCE, HWND};
use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_INPROC_SERVER};

use super::image;
use crate::haptic::{asking, Asked, Effect, Params, Player};
use crate::sdl::Handle;

const NOT_EXCLUSIVE: HRESULT = HRESULT(DIERR_NOTEXCLUSIVEACQUIRED);
/// DirectInput's device properties are small numbers in place of a pointer (`MAKEDIPROP`), not addresses of a GUID.
const FFGAIN: *const GUID = 7 as *const GUID;
const AUTOCENTER: *const GUID = 9 as *const GUID;

const SDLS: &str = "the hold SDL has on it";

type Res<T> = windows::core::Result<T>;

/// One effect on the wheel.
struct Playing {
    effect: IDirectInputEffect,
    /// Started and not stopped by us: started again when the wheel had to be taken again.
    on: bool,
}

/// A wheel opened for force through DirectInput.
pub struct Direct {
    name: String,
    /// [`SDLS`] or "a hold of our own".
    hold: &'static str,
    effects: RefCell<Vec<Option<Playing>>>,
    error: RefCell<String>,
    kinds: Vec<GUID>,
    /// The force axes, as places in DirectInput's joystick data.
    axes: Vec<u32>,
    centring: String,
    window: Cell<HWND>,
    // released last, in this order
    dev: IDirectInputDevice8W,
    _input: IDirectInput8W,
}

fn say(what: &str, e: &windows::core::Error) -> String {
    let code = e.code();
    let name = match code {
        DIERR_INPUTLOST => "the wheel was lost",
        DIERR_NOTACQUIRED => "not acquired",
        NOT_EXCLUSIVE => "not held exclusively",
        HRESULT(DIERR_OTHERAPPHASPRIO) => "another program holds it",
        HRESULT(DIERR_DEVICEFULL) => "no room for another effect",
        HRESULT(DIERR_UNSUPPORTED) => "not supported",
        HRESULT(DIERR_UNPLUGGED) => "unplugged",
        DIERR_ACQUIRED => "not while it is in use",
        _ => "",
    };
    format!("{what}: {name}{}0x{:08x}", if name.is_empty() { "" } else { " " }, code.0)
}

unsafe extern "system" fn on_device(d: *mut DIDEVICEINSTANCEW, out: *mut c_void) -> BOOL {
    // SAFETY: DirectInput hands a valid instance; `out` is the Vec passed to EnumDevices.
    unsafe { (*out.cast::<Vec<DIDEVICEINSTANCEW>>()).push(*d) };
    BOOL(1)
}

/// The force axes, the first three as SDL takes them.
unsafe extern "system" fn on_axis(o: *mut DIDEVICEOBJECTINSTANCEW, out: *mut c_void) -> BOOL {
    // SAFETY: as above.
    let (o, axes) = unsafe { (&*o, &mut *out.cast::<Vec<u32>>()) };
    let places = [GUID_XAxis, GUID_YAxis, GUID_ZAxis, GUID_RxAxis, GUID_RyAxis, GUID_RzAxis];
    if o.dwType & DIDFT_AXIS != 0 && o.dwFlags & DIDOI_FFACTUATOR != 0 {
        if let Some(i) = places.iter().position(|g| *g == o.guidType) {
            axes.push(i as u32 * 4);
        }
    }
    BOOL(i32::from(axes.len() < 3))
}

unsafe extern "system" fn on_kind(e: *mut DIEFFECTINFOW, out: *mut c_void) -> BOOL {
    // SAFETY: as above.
    unsafe { (*out.cast::<Vec<GUID>>()).push((*e).guid) };
    BOOL(1)
}

/// The DirectInput device inside SDL's joystick object: the first pointer in one of the objects it points to whose
/// function table is DirectInput's own (`table`). Only reads, and only memory that can be read.
fn device_in(joystick: usize, table: usize) -> Option<usize> {
    let word = |at: usize| Some(usize::from_le_bytes(image::read(at, 8)?.try_into().ok()?));
    let pointer = |p: &usize| *p > 0x1_0000 && *p % 8 == 0 && *p < 1 << 47;
    for i in 0..64 {
        // (in SDL 3.2 the joystick is about 0x180 bytes, its `hwdata` near the end, the device 16 bytes into that)
        let Some(inner) = word(joystick + i * 8).filter(pointer) else { continue };
        for k in 0..4 {
            let Some(dev) = word(inner + k * 8).filter(pointer) else { continue };
            if word(dev) == Some(table) {
                return Some(dev);
            }
        }
    }
    None
}

fn instance_of(dev: &IDirectInputDevice8W) -> Res<DIDEVICEINSTANCEW> {
    let mut i = DIDEVICEINSTANCEW { dwSize: std::mem::size_of::<DIDEVICEINSTANCEW>() as u32, ..Default::default() };
    // SAFETY: a live device and a struct of the size it says.
    unsafe { dev.GetDeviceInfo(&mut i)? };
    Ok(i)
}

impl Direct {
    /// Opens the wheel SDL reads as `joy`. The error says why it has to go through SDL.
    pub fn open(joy: &Handle) -> Result<Direct, String> {
        // SAFETY: COM was started on this thread by SDL; every pointer passed is to a live local.
        let (input, wheels) = unsafe {
            let input: IDirectInput8W = CoCreateInstance(&CLSID_DirectInput8, None::<&IUnknown>, CLSCTX_INPROC_SERVER).map_err(|e| say("DirectInput did not start", &e))?;
            let me = windows_sys::Win32::System::LibraryLoader::GetModuleHandleW(std::ptr::null());
            input.Initialize(HINSTANCE(me), DIRECTINPUT_VERSION).map_err(|e| say("DirectInput did not start", &e))?;
            let mut wheels: Vec<DIDEVICEINSTANCEW> = Vec::new();
            input
                .EnumDevices(DI8DEVCLASS_GAMECTRL, Some(on_device), (&raw mut wheels).cast(), DIEDFL_ATTACHEDONLY | DIEDFL_FORCEFEEDBACK)
                .map_err(|e| say("DirectInput gave no list of wheels", &e))?;
            (input, wheels)
        };
        let new_device = |w: &DIDEVICEINSTANCEW| -> Res<IDirectInputDevice8W> {
            let mut d = None;
            // SAFETY: the instance came from this DirectInput.
            unsafe { input.CreateDevice(&w.guidInstance, &mut d, None::<&IUnknown>)? };
            d.ok_or_else(|| windows::core::Error::from(HRESULT(DIERR_GENERIC)))
        };
        if wheels.is_empty() {
            return Err("DirectInput lists no wheel with force feedback".into());
        }

        if joy.by_directinput() {
            let probe = wheels.iter().find_map(|w| new_device(w).ok()).ok_or("DirectInput made no device")?;
            // SAFETY: a COM object starts with the pointer to its function table.
            let table = unsafe { *probe.as_raw().cast::<usize>() };
            drop(probe);
            let raw = device_in(joy.joystick as usize, table).ok_or("SDL's own DirectInput device was not found")? as *mut c_void;
            // SAFETY: the object has DirectInput's device functions and SDL keeps it alive; `clone` takes a share of our own.
            let dev = unsafe { IDirectInputDevice8W::from_raw_borrowed(&raw) }.ok_or("SDL's own DirectInput device was not found")?.clone();
            let i = instance_of(&dev).map_err(|e| say("SDL's own DirectInput device did not answer", &e))?;
            if !wheels.iter().any(|w| w.guidInstance == i.guidInstance) {
                return Err("SDL's own DirectInput device is not one with force feedback".into());
            }
            return Direct::take(input, dev, &joy.name, SDLS);
        }

        // SDL reads it another way: our own device, if DirectInput has exactly one such wheel
        let (vendor, product) = joy.vendor_product().ok_or("no vendor and product number to find the wheel by")?;
        let id = u32::from(product) << 16 | u32::from(vendor);
        let mut same = wheels.iter().filter(|w| w.guidProduct.data1 == id);
        let (Some(w), None) = (same.next(), same.next()) else {
            return Err(format!("DirectInput has not exactly one wheel {vendor:04x}:{product:04x}"));
        };
        let dev = new_device(w).map_err(|e| say("DirectInput made no device", &e))?;
        let mut axes: [DIOBJECTDATAFORMAT; 6] = Default::default();
        let kinds = [GUID_XAxis, GUID_YAxis, GUID_ZAxis, GUID_RxAxis, GUID_RyAxis, GUID_RzAxis];
        for (i, (a, kind)) in axes.iter_mut().zip(&kinds).enumerate() {
            // (0x80000000: DIDFT_OPTIONAL, a wheel without that axis is fine)
            *a = DIOBJECTDATAFORMAT { pguid: kind, dwOfs: i as u32 * 4, dwType: 0x8000_0000 | DIDFT_AXIS | DIDFT_ANYINSTANCE, dwFlags: 0 };
        }
        let mut format = DIDATAFORMAT {
            dwSize: std::mem::size_of::<DIDATAFORMAT>() as u32,
            dwObjSize: std::mem::size_of::<DIOBJECTDATAFORMAT>() as u32,
            dwFlags: DIDF_ABSAXIS,
            dwDataSize: 24,
            dwNumObjs: 6,
            rgodf: axes.as_mut_ptr(),
        };
        // SAFETY: the format and its axes live across the call.
        unsafe { dev.SetDataFormat(&mut format) }.map_err(|e| say("the wheel took no data format", &e))?;
        let window = helper_window();
        // SAFETY: a window of ours on this thread.
        unsafe { dev.SetCooperativeLevel(window, DISCL_EXCLUSIVE | DISCL_BACKGROUND) }.map_err(|e| say("the wheel could not be held", &e))?;
        let d = Direct::take(input, dev, &joy.name, "a hold of our own")?;
        d.window.set(window);
        Ok(d)
    }

    /// Makes a held device ready, with the same steps and in the same order as SDL, so that the wheel is in the same
    /// state as before.
    fn take(input: IDirectInput8W, dev: IDirectInputDevice8W, name: &str, hold: &'static str) -> Result<Direct, String> {
        let (mut axes, mut kinds): (Vec<u32>, Vec<GUID>) = Default::default();
        // SAFETY: plain calls on a live device; the callbacks fill the two local lists.
        let centring = unsafe {
            dev.Acquire().map_err(|e| say("the wheel could not be taken", &e))?;
            dev.EnumObjects(Some(on_axis), (&raw mut axes).cast(), DIDFT_AXIS).map_err(|e| say("no list of axes", &e))?;
            dev.SendForceFeedbackCommand(DISFFC_RESET).map_err(|e| say("the wheel did not reset", &e))?;
            dev.SendForceFeedbackCommand(DISFFC_SETACTUATORSON).map_err(|e| say("the wheel's motor did not switch on", &e))?;
            dev.EnumEffects(Some(on_kind), (&raw mut kinds).cast(), DIEFT_ALL).map_err(|e| say("no list of effects", &e))?;
            let _ = property(&dev, FFGAIN, 10000);
            property(&dev, AUTOCENTER, 0)
        };
        if axes.is_empty() {
            return Err("DirectInput sees no axis with a motor".into());
        }
        let centring = match centring {
            Ok(()) => "off".to_string(),
            Err(e) => say("not switched", &e),
        };
        Ok(Direct {
            name: name.to_string(),
            hold,
            effects: RefCell::default(),
            error: RefCell::default(),
            kinds,
            axes,
            centring,
            window: Cell::new(HWND::default()),
            dev,
            _input: input,
        })
    }

    fn guid(e: Effect) -> GUID {
        match e {
            Effect::Constant { .. } => GUID_ConstantForce,
            Effect::Spring { .. } => GUID_Spring,
            Effect::Damper { .. } => GUID_Damper,
            Effect::Sine { .. } => GUID_Sine,
        }
    }

    /// Hands `then` the effect as DirectInput wants it: no end, no trigger button, no fading in or out.
    fn with_effect<T>(&self, e: Effect, flip: bool, then: impl FnOnce(&mut DIEFFECT) -> T) -> T {
        let n = self.axes.len();
        let mut axes = self.axes.clone();
        // along the first force axis, as through SDL
        let mut direction = vec![0i32; n];
        direction[0] = 1;
        let mut constant = DICONSTANTFORCE::default();
        let mut periodic = DIPERIODIC { dwMagnitude: 0, lOffset: 0, dwPhase: 0, dwPeriod: 0 };
        let mut conditions = vec![DICONDITION::default(); n];
        let (size, params): (usize, *mut c_void) = match e.params(flip) {
            Params::Constant { magnitude } => {
                constant.lMagnitude = magnitude;
                (std::mem::size_of_val(&constant), (&raw mut constant).cast())
            }
            Params::Periodic { magnitude, phase, period } => {
                (periodic.dwMagnitude, periodic.dwPhase, periodic.dwPeriod) = (magnitude, phase, period);
                (std::mem::size_of_val(&periodic), (&raw mut periodic).cast())
            }
            Params::Condition { offset, coefficient, saturation } => {
                conditions[0] = DICONDITION {
                    lOffset: offset,
                    lPositiveCoefficient: coefficient,
                    lNegativeCoefficient: coefficient,
                    dwPositiveSaturation: saturation,
                    dwNegativeSaturation: saturation,
                    lDeadBand: 0,
                };
                (std::mem::size_of::<DICONDITION>() * n, conditions.as_mut_ptr().cast())
            }
        };
        let mut raw = DIEFFECT {
            dwSize: std::mem::size_of::<DIEFFECT>() as u32,
            dwFlags: DIEFF_CARTESIAN | DIEFF_OBJECTOFFSETS,
            dwDuration: u32::MAX, // INFINITE, the one value that means "for ever"
            dwSamplePeriod: 0,
            dwGain: 10000,
            dwTriggerButton: DIEB_NOTRIGGER,
            dwTriggerRepeatInterval: 0,
            cAxes: n as u32,
            rgdwAxes: axes.as_mut_ptr(),
            rglDirection: direction.as_mut_ptr(),
            lpEnvelope: std::ptr::null_mut(),
            cbTypeSpecificParams: size as u32,
            lpvTypeSpecificParams: params,
            dwStartDelay: 0,
        };
        then(&mut raw)
    }

    /// Runs `call`; when the wheel was lost in between, takes it again, runs it once more and starts what was playing.
    fn held(&self, call: impl Fn() -> Res<()>) -> Res<()> {
        let Err(e) = call() else { return Ok(()) };
        let _a = asking(Asked::TakeAgain);
        // SAFETY: plain calls on a live device, with a window of ours.
        unsafe {
            if e.code() == NOT_EXCLUSIVE {
                let _ = self.dev.Unacquire();
                if self.window.get().is_invalid() {
                    self.window.set(helper_window());
                }
                self.dev.SetCooperativeLevel(self.window.get(), DISCL_EXCLUSIVE | DISCL_BACKGROUND)?;
            } else if e.code() != DIERR_INPUTLOST && e.code() != DIERR_NOTACQUIRED {
                return Err(e);
            }
            self.dev.Acquire()?;
        }
        call()?;
        for p in self.effects.borrow().iter().flatten().filter(|p| p.on) {
            // SAFETY: a live effect.
            let _ = unsafe { p.effect.Start(1, 0) };
        }
        Ok(())
    }

    fn effect(&self, id: i32) -> Option<IDirectInputEffect> {
        self.effects.borrow().get(usize::try_from(id).ok()?)?.as_ref().map(|p| p.effect.clone())
    }

    fn set_on(&self, id: i32, on: bool) {
        if let Some(Some(p)) = self.effects.borrow_mut().get_mut(id as usize) {
            p.on = on;
        }
    }

    fn done(&self, what: &str, r: Res<()>) -> bool {
        if let Err(e) = &r {
            *self.error.borrow_mut() = say(what, e);
        }
        r.is_ok()
    }
}

/// # Safety
/// `which` is one of the numbers above, `dev` a live device.
unsafe fn property(dev: &IDirectInputDevice8W, which: *const GUID, value: u32) -> Res<()> {
    let mut p = DIPROPDWORD {
        diph: DIPROPHEADER {
            dwSize: std::mem::size_of::<DIPROPDWORD>() as u32,
            dwHeaderSize: std::mem::size_of::<DIPROPHEADER>() as u32,
            dwObj: 0,
            dwHow: 0, // the whole device
        },
        dwData: value,
    };
    unsafe { dev.SetProperty(which, &mut p.diph) }
}

/// A window nobody sees, for DirectInput to hold the wheel by (it asks for one of this program's). Kept for the run.
fn helper_window() -> HWND {
    use windows_sys::Win32::UI::WindowsAndMessaging::{CreateWindowExW, HWND_MESSAGE};
    thread_local!(static WINDOW: Cell<usize> = const { Cell::new(0) });
    if WINDOW.get() == 0 {
        let class: Vec<u16> = "STATIC\0".encode_utf16().collect();
        // SAFETY: a built-in window class, no menu, no data.
        let w = unsafe { CreateWindowExW(0, class.as_ptr(), std::ptr::null(), 0, 0, 0, 0, 0, HWND_MESSAGE, std::ptr::null_mut(), std::ptr::null_mut(), std::ptr::null()) };
        WINDOW.set(w as usize);
    }
    HWND(WINDOW.get() as *mut c_void)
}

impl Player for Direct {
    fn name(&self) -> &str {
        &self.name
    }

    fn how(&self) -> String {
        format!("straight through DirectInput, on {}; plays until stopped; {} force axis, the wheel's own centring {}", self.hold, self.axes.len(), self.centring)
    }

    fn short(&self) -> &'static str {
        "DirectInput"
    }

    fn for_ever(&self) -> bool {
        true
    }

    fn error(&self) -> String {
        self.error.borrow().clone()
    }

    fn supports(&self, e: Effect) -> bool {
        self.kinds.contains(&Direct::guid(e))
    }

    fn create(&self, e: Effect, flip: bool) -> Result<i32, String> {
        let mut made = None;
        // SAFETY: the effect description lives across the call.
        let r = self.with_effect(e, flip, |raw| unsafe { self.dev.CreateEffect(&Direct::guid(e), raw, &mut made, None::<&IUnknown>) });
        match (r, made) {
            (Ok(()), Some(effect)) => {
                let mut all = self.effects.borrow_mut();
                all.push(Some(Playing { effect, on: false }));
                Ok(all.len() as i32 - 1)
            }
            (r, _) => {
                self.done("effect not made", r);
                Err(self.error())
            }
        }
    }

    fn update(&self, id: i32, e: Effect, flip: bool) -> bool {
        let Some(effect) = self.effect(id) else { return false };
        // SAFETY: as above. Only the strength changes after `create`.
        let r = self.with_effect(e, flip, |raw| {
            let raw = Cell::new(*raw);
            self.held(|| unsafe { effect.SetParameters(raw.as_ptr(), DIEP_TYPESPECIFICPARAMS) })
        });
        self.done("force not taken", r)
    }

    fn run(&self, id: i32) -> bool {
        let Some(effect) = self.effect(id) else { return false };
        // SAFETY: a live effect.
        let ok = self.done("effect not started", self.held(|| unsafe { effect.Start(1, 0) }));
        self.set_on(id, ok);
        ok
    }

    fn playing(&self, id: i32) -> Option<bool> {
        let effect = self.effect(id)?;
        let mut status = 0;
        // SAFETY: a live effect and a local.
        match unsafe { effect.GetEffectStatus(&mut status) } {
            Ok(()) => Some(status & DIEGES_PLAYING != 0),
            // lost: whatever played was stopped
            Err(e) if [DIERR_INPUTLOST, DIERR_NOTACQUIRED, NOT_EXCLUSIVE].contains(&e.code()) => Some(false),
            Err(_) => None,
        }
    }

    fn stop(&self, id: i32) {
        self.set_on(id, false);
        if let Some(effect) = self.effect(id) {
            // SAFETY: a live effect.
            let _ = unsafe { effect.Stop() };
        }
    }

    fn destroy(&self, id: i32) {
        let gone = self.effects.borrow_mut().get_mut(id as usize).and_then(Option::take);
        if let Some(p) = gone {
            // SAFETY: a live effect, released right after.
            let _ = unsafe { p.effect.Unload() };
        }
    }

    fn set_gain(&self, percent: i32) -> bool {
        // SAFETY: a live device.
        self.done("strength not set", unsafe { property(&self.dev, FFGAIN, percent.clamp(0, 100) as u32 * 100) })
    }

    fn stop_all(&self) {
        // SAFETY: a live device.
        let _ = unsafe { self.dev.SendForceFeedbackCommand(DISFFC_STOPALL) };
    }
}

impl Drop for Direct {
    fn drop(&mut self) {
        // (`FfbDriver` has stopped and removed every effect by now)
        self.effects.get_mut().clear();
        // SDL's hold is left as it is: SDL reads through it, and its own force feedback, opened next when this way did
        // not work, needs the wheel taken. Before 0.59.1 it was let go and taken again here, two calls into the wheel's
        // driver more that could hang, for nothing.
        if self.hold != SDLS {
            // SAFETY: a live device.
            let _ = unsafe { self.dev.Unacquire() };
        }
    }
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;
    use crate::ffb::{FfbDriver, Forces};
    use crate::profile::DeviceKey;
    use crate::sdl::Sdl;
    use std::time::{Duration, Instant};

    #[test]
    fn structs_have_the_sizes_of_the_windows_header() {
        use std::mem::size_of;
        // dinput.h, x64 (printed by a C program)
        assert_eq!((size_of::<DIEFFECT>(), size_of::<DICONDITION>(), size_of::<DIPERIODIC>(), size_of::<DICONSTANTFORCE>()), (80, 24, 16, 4));
        assert_eq!((size_of::<DIDEVICEINSTANCEW>(), size_of::<DIDEVICEOBJECTINSTANCEW>(), size_of::<DIPROPDWORD>()), (1100, 576, 20));
        assert_eq!((size_of::<DIDATAFORMAT>(), size_of::<DIOBJECTDATAFORMAT>(), size_of::<DIEFFECTINFOW>()), (32, 24, 552));
    }

    #[test]
    fn the_device_is_found_in_a_joystick_object_and_nothing_else_is_taken_for_it() {
        let table = Box::new([0usize; 4]);
        let table_at = table.as_ptr() as usize;
        let device = Box::new([table_at, 1, 2, 3]);
        let hwdata = Box::new([0x1111_2222usize, 0x3333, device.as_ptr() as usize, 9]);
        let stray = Box::new([5usize, 0xffff_ffff_ffff_fff8, 0x10_0000_0008, 7]);
        let mut joystick = vec![0usize; 64];
        joystick[1] = stray.as_ptr() as usize;
        joystick[2] = 0x7fff_0000_1000; // nothing there
        assert_eq!(device_in(joystick.as_ptr() as usize, table_at), None);
        joystick[45] = hwdata.as_ptr() as usize;
        assert_eq!(device_in(joystick.as_ptr() as usize, table_at), Some(device.as_ptr() as usize));
        assert_eq!(device_in(0x10_0000, table_at), None, "memory that cannot be read");
    }

    /// What the stand-in DirectInput (research/fake-wheel) has of an effect.
    #[repr(C)]
    #[derive(Clone, Copy, Debug, Default, PartialEq)]
    struct Seen {
        kind: u32,
        duration: u32,
        flags: u32,
        gain: u32,
        trigger: u32,
        axes: u32,
        axis: [u32; 3],
        direction: [i32; 3],
        size: u32,
        params: [i32; 18],
        started: u32,
        pushes: u32,
    }

    /// The real SDL3.dll and the real mod code on a stand-in DirectInput: a wheel with the 16-bit timer that lets only
    /// one owner hold it. How to run it: research/fake-wheel/README.txt.
    #[test]
    #[ignore = "needs SDL3.dll and the stand-in DirectInput"]
    fn the_force_goes_past_sdl_on_a_wheel_sdl_holds_and_does_not_end() {
        use windows_sys::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
        let mut sdl = Sdl::load(&[std::path::PathBuf::from(std::env::var("WHEEL_SDL").unwrap())]).unwrap();
        let wheel = sdl.poll().into_iter().find(|d| d.name.contains("Stand-in")).expect("the wheel");
        let key: DeviceKey = wheel.key.clone();
        let fake: Vec<u16> = "fakedi.dll\0".encode_utf16().collect();
        let get = |n: &[u8]| unsafe { GetProcAddress(GetModuleHandleW(fake.as_ptr()), n.as_ptr()) }.unwrap();
        let seen: unsafe extern "C" fn(i32) -> *const Seen = unsafe { std::mem::transmute(get(b"fake_effect\0")) };
        let set: unsafe extern "C" fn(i32, i32) = unsafe { std::mem::transmute(get(b"fake_set\0")) };
        let (advance, lose, steer) = (|ms| unsafe { set(0, ms) }, || unsafe { set(1, 0) }, |x| unsafe { set(2, x) });
        let live = || (0..32).filter_map(|i| unsafe { seen(i).as_ref() }.copied()).collect::<Vec<Seen>>();
        let force = Forces { constant: -0.4, spring: 0.3, damper: 0.2, vibration: 0.5, vibration_hz: 40.0 };
        let play = |d: &mut FfbDriver| {
            for i in 1..4 {
                d.apply(&force, 1234, true, Instant::now() + Duration::from_secs(i));
            }
        };

        // through SDL, as before: it gives out after 35 s
        let (mut old, text) = FfbDriver::open(&mut sdl, &key, true).unwrap();
        println!("{text}");
        play(&mut old);
        let by_sdl = live();
        assert_eq!(by_sdl.len(), 4);
        advance(36_000);
        assert!(live().iter().all(|e| e.pushes == 0), "the bug");
        drop(old);
        assert!(live().is_empty());
        sdl.poll();

        // past it
        let handle = sdl.handle(&key).unwrap();
        assert!(handle.by_directinput());
        let direct = Direct::open(&handle).unwrap();
        let (mut new, text) = FfbDriver::start(Box::new(direct), true, Instant::now()).unwrap();
        println!("{text}");
        assert!(text.contains("constant force, spring, damper, vibration (straight through DirectInput, on the hold SDL has on it"), "{text}");
        play(&mut new);
        let mut direct_now = live();
        assert!(direct_now.iter().all(|e| e.duration == u32::MAX && e.pushes == 1), "{direct_now:?}");
        // the same effects as SDL's but for the length
        for (d, s) in direct_now.iter_mut().zip(&by_sdl) {
            assert_eq!(s.duration, 4_294_966_296);
            d.duration = s.duration;
        }
        assert_eq!(direct_now, by_sdl);
        advance(3_600_000);
        assert!(live().iter().all(|e| e.pushes == 1), "an hour later");
        assert_eq!(new.renew(Instant::now() + Duration::from_secs(60)), None);

        // SDL still reads the wheel
        for x in [-20000, 15000] {
            steer(x);
            let axis = sdl.poll().into_iter().find(|d| d.key == key).unwrap().axes[0];
            assert!((i32::from(axis) - x).abs() < 3, "{axis} for {x}");
        }

        // taken away and back: playing again with the next update
        lose();
        assert!(live().iter().all(|e| e.pushes == 0));
        new.apply(&force, 1234, true, Instant::now() + Duration::from_secs(9));
        assert!(live().iter().all(|e| e.pushes == 1), "{:?}", live());
        assert_eq!(new.take_counts().1, 0);

        // SDL takes it back first: the one-second check starts the effects
        lose();
        sdl.poll();
        assert_eq!(new.keep_alive(false, Instant::now()), 4);
        assert!(live().iter().all(|e| e.pushes == 1));

        // held, but no longer exclusively: taken again by a window of ours
        unsafe { set(3, 0) };
        new.apply(&force, 1234, true, Instant::now() + Duration::from_secs(12));
        assert!(live().iter().all(|e| e.pushes == 1), "{:?}", live());
        assert_eq!(new.take_counts().1, 0);

        // switched off (F8 before 0.59.1): limp but still open, SDL goes on reading, and back at full force
        let effects = live();
        let t0 = Instant::now() + Duration::from_secs(20);
        new.silence(true, t0);
        assert_eq!(live().iter().map(|e| e.params[0]).collect::<Vec<_>>()[0], 0, "{:?}", live());
        for i in 1..500 {
            new.rest(true, t0 + Duration::from_millis(8 * i));
        }
        steer(-9000);
        assert!((i32::from(sdl.poll().into_iter().find(|d| d.key == key).unwrap().axes[0]) + 9000).abs() < 3);
        assert!(live().iter().all(|e| e.pushes == 1) && live().len() == 4, "still there: {:?}", live());
        let text = new.wake(t0 + Duration::from_secs(5)).unwrap();
        println!("{text}");
        new.apply(&force, 1234, true, t0 + Duration::from_secs(5));
        let strengths = |all: &[Seen]| all.iter().map(|e| (e.kind, e.params)).collect::<Vec<_>>();
        assert_eq!(strengths(&live()), strengths(&effects));

        // closed: nothing left on the wheel, SDL reads on, and SDL's own way opens at once
        drop(new);
        assert!(live().is_empty());
        steer(7000);
        assert!((i32::from(sdl.poll().into_iter().find(|d| d.key == key).unwrap().axes[0]) - 7000).abs() < 3, "without being taken again");
        let (old, _) = FfbDriver::open(&mut sdl, &key, true).unwrap();
        assert!(live().iter().all(|e| e.pushes == 1));
        drop(old);

        // a wheel SDL reads another way: refused while someone holds it, taken by a device of our own when free
        sdl.poll();
        let guid = format!("{}6800", &handle.guid[..28]);
        let other = crate::sdl::Handle { joystick: std::ptr::null_mut(), guid, name: "Stand-in".into() };
        let refused = Direct::open(&other).err().unwrap();
        assert!(refused.contains("another program holds it"), "{refused}");
        sdl.restrict(Some(Default::default()));
        assert!(sdl.poll().is_empty(), "SDL let go of it");
        let (mut own, text) = FfbDriver::start(Box::new(Direct::open(&other).unwrap()), true, Instant::now()).unwrap();
        assert!(text.contains("on a hold of our own"), "{text}");
        play(&mut own);
        let mut own_now = live();
        advance(3_600_000);
        assert!(live().iter().all(|e| e.pushes == 1));
        own_now.iter_mut().for_each(|e| e.duration = by_sdl[0].duration);
        assert_eq!(own_now, by_sdl);
    }
}
