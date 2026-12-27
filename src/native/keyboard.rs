//! The menu's keys (the arrows, Enter and a few more) kept from the game while the tuning menu is open.
//!
//! jaxe turns keys into the D-pad (phone, radio, character switch) and A. Swapping its `GetAsyncKeyState` import
//!  is not enough on every jaxe build, so this is a Windows low-level keyboard hook: it sees each key before
//! any program does and, while the menu is open and the game window has focus, swallows the menu's keys so neither
//! jaxe nor the game ever gets them. It notes their state itself, and the menu reads it from here (a swallowed key
//! never shows up in `GetAsyncKeyState`, not even for this plugin).

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};

use windows_sys::Win32::Foundation::{LPARAM, LRESULT, WPARAM};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::Threading::GetCurrentProcessId;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, DispatchMessageW, GetForegroundWindow, GetMessageW, GetWindowThreadProcessId, SetWindowsHookExW,
    TranslateMessage, HC_ACTION, KBDLLHOOKSTRUCT, MSG, WH_KEYBOARD_LL, WM_KEYDOWN, WM_KEYUP, WM_SYSKEYDOWN, WM_SYSKEYUP,
};

/// Left, Up, Right, Down, Enter, Backspace (back), Esc (close), Space (skip a setup step), Delete (clear a button).
const KEYS: [u32; 9] = [0x25, 0x26, 0x27, 0x28, 0x0D, 0x08, 0x1B, 0x20, 0x2E];
static DOWN: [AtomicBool; KEYS.len()] = [const { AtomicBool::new(false) }; KEYS.len()];
/// The menu is open or buttons are being set up: swallow these keys.
static CAPTURE: AtomicBool = AtomicBool::new(false);
static INSTALLED: AtomicBool = AtomicBool::new(false);
/// Key presses swallowed, for the log.
static SWALLOWED: AtomicU64 = AtomicU64::new(0);

pub fn set_capture(on: bool) {
    CAPTURE.store(on, Relaxed);
}

pub fn installed() -> bool {
    INSTALLED.load(Relaxed)
}

/// Whether a menu key is held, as this hook saw it (`None` for other keys).
pub fn down(vk: u16) -> Option<bool> {
    KEYS.iter().position(|&k| k == u32::from(vk)).map(|i| DOWN[i].load(Relaxed))
}

pub fn take_swallowed() -> u64 {
    SWALLOWED.swap(0, Relaxed)
}

fn game_focused() -> bool {
    // SAFETY: plain window queries.
    unsafe {
        let hwnd = GetForegroundWindow();
        if hwnd.is_null() {
            return false;
        }
        let mut pid = 0u32;
        GetWindowThreadProcessId(hwnd, &mut pid);
        pid == GetCurrentProcessId()
    }
}

unsafe extern "system" fn proc(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if code == HC_ACTION as i32 && lparam != 0 {
        // SAFETY: for HC_ACTION, lparam points at the key's KBDLLHOOKSTRUCT.
        let vk = unsafe { (*(lparam as *const KBDLLHOOKSTRUCT)).vkCode };
        if let Some(i) = KEYS.iter().position(|&k| k == vk) {
            let msg = wparam as u32;
            let pressed = msg == WM_KEYDOWN || msg == WM_SYSKEYDOWN;
            if pressed || msg == WM_KEYUP || msg == WM_SYSKEYUP {
                DOWN[i].store(pressed, Relaxed);
            }
            // Only presses are kept back: a release always goes through, so no key is left stuck down in the game.
            if pressed && CAPTURE.load(Relaxed) && game_focused() {
                SWALLOWED.fetch_add(1, Relaxed);
                return 1;
            }
        }
    }
    // SAFETY: passing the event on.
    unsafe { CallNextHookEx(std::ptr::null_mut(), code, wparam, lparam) }
}

/// Starts the hook on its own thread (a low-level hook needs a thread that pumps messages).
pub fn start() -> Result<(), String> {
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::Builder::new()
        .name("wheel-gearbox-keys".into())
        .spawn(move || {
            // SAFETY: our own hook procedure; the module handle of the running program (allowed for global
            // low-level hooks).
            let hook = unsafe { SetWindowsHookExW(WH_KEYBOARD_LL, Some(proc), GetModuleHandleW(std::ptr::null()), 0) };
            let _ = tx.send(!hook.is_null());
            if hook.is_null() {
                return;
            }
            INSTALLED.store(true, Relaxed);
            // SAFETY: a plain message loop for this thread.
            unsafe {
                let mut msg: MSG = std::mem::zeroed();
                while GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) > 0 {
                    TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
            }
        })
        .map_err(|e| e.to_string())?;
    match rx.recv_timeout(std::time::Duration::from_secs(2)) {
        Ok(true) => Ok(()),
        Ok(false) => Err("Windows refused the keyboard hook".into()),
        Err(_) => Err("the keyboard hook did not start".into()),
    }
}
