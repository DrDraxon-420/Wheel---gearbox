//! What the mod draws over the game: a gauge (gear, speed, rpm, rev lights), short messages, and the tuning menu.
//!
//! GTA VI's scripts have no drawing natives (GTA V's DRAW_TEXT and DRAW_RECT are gone), so this is a see-through,
//! click-through window of our own kept over the game's window, painted 20 times a second with plain GDI into an
//! off-screen bitmap (no flicker). Everything sits on solid rounded panels, scaled with the game window's height
//! (1080p is 1:1). It only shows while the game window is in front. F2 (`key_overlay`) hides the gauge.

use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicU32, AtomicU64, Ordering::Relaxed};
use std::sync::Mutex;

use windows_sys::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, POINT, RECT, SIZE, WPARAM};
use windows_sys::Win32::Graphics::Gdi::{
    BeginPaint, BitBlt, ClientToScreen, CreateCompatibleBitmap, CreateCompatibleDC, CreateFontW, CreatePolygonRgn, CreateRoundRectRgn, CreateSolidBrush,
    DeleteDC, DeleteObject, DrawTextW, EndPaint, FillRect, FillRgn, GetDC, GetTextExtentPoint32W, InvalidateRect, ReleaseDC,
    SelectObject, SetBkMode, SetTextColor, DT_CENTER, DT_CALCRECT, DT_END_ELLIPSIS, DT_LEFT, DT_NOPREFIX, DT_RIGHT, DT_SINGLELINE, DT_VCENTER,
    DT_WORDBREAK, HDC, HFONT, PAINTSTRUCT, SRCCOPY,
};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{ReleaseCapture, SetCapture};
use windows_sys::Win32::System::Threading::GetCurrentProcessId;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, GetWindowLongPtrW, LoadCursorW, SetCursor, SetWindowLongPtrW, GWL_EXSTYLE, IDC_ARROW, MA_NOACTIVATE,
    WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEACTIVATE, WM_MOUSEMOVE, WM_MOUSEWHEEL, WM_SETCURSOR, DispatchMessageW, EnumWindows, GetClientRect, GetForegroundWindow, GetMessageW,
    GetWindowThreadProcessId, IsWindowVisible, RegisterClassW, SetLayeredWindowAttributes, SetTimer, SetWindowPos, ShowWindow,
    TranslateMessage, HWND_TOPMOST, LWA_ALPHA, LWA_COLORKEY, MSG, SWP_NOACTIVATE, SWP_SHOWWINDOW, SW_HIDE, WM_ERASEBKGND, WM_PAINT,
    WM_TIMER, WNDCLASSW, WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_EX_TRANSPARENT, WS_POPUP,
};

use super::{gearbox, tick};
use crate::tune::View;

pub static SHOW_GAUGE: AtomicBool = AtomicBool::new(true);
/// A wheel is set up and connected (else the "pad steering" reminder makes no sense: controller players).
pub static WHEEL: AtomicBool = AtomicBool::new(false);
pub static KMH: AtomicBool = AtomicBool::new(false);
static MESSAGE: Mutex<(String, u64)> = Mutex::new((String::new(), 0));
/// A line that stays up until cleared (the hunter's step and what to do), over the messages.
static STATUS: Mutex<Option<String>> = Mutex::new(None);
static OUR: AtomicIsize = AtomicIsize::new(0);
/// The banner's window: top centre, for the status line and messages (away from the gauge, wrapped, never cut off).
static BANNER: AtomicIsize = AtomicIsize::new(0);
/// When the game (any window of this process) was last in front (ms): the overlay hides only after a moment
/// without it, so a focus blip does not make it flicker.
static FRONT_SEEN: AtomicU64 = AtomicU64::new(0);
static GAME: AtomicIsize = AtomicIsize::new(0);
/// The scale the window was last laid out at (f32 bits), so painting matches placing.
static SCALE: AtomicU32 = AtomicU32::new(0x3F80_0000);
/// The scale each window was last laid out at (the gauge has its own size setting); `SCALE` is set from the right
/// one before a window is placed or painted (both windows run on the overlay's one thread).
static SCALE_BANNER: AtomicU32 = AtomicU32::new(0x3F80_0000);
static SCALE_MAIN: AtomicU32 = AtomicU32::new(0x3F80_0000);
/// Where the gauge sits (0 bottom right, 1 bottom centre, 2 bottom left, 3 top right, 4 top left) and its size
/// (percent).
pub static GAUGE_POS: AtomicU32 = AtomicU32::new(0);
pub static GAUGE_SIZE: AtomicU32 = AtomicU32::new(100);
/// The gauge's style (0.18.2), in the order of `tune::GAUGE_STYLES`: full, compact, speed only, rev strip.
pub static GAUGE_STYLE: AtomicU32 = AtomicU32::new(0);

/// The gauge's size for its style, unscaled.
fn gauge_dims() -> (i32, i32) {
    match GAUGE_STYLE.load(Relaxed) {
        1 => (230, 96),
        2 => (190, 96),
        3 => (420, 56),
        _ => (GW, GH),
    }
}

/// The tuning menu while it is open (the device thread sets it).
static MENU: Mutex<Option<View>> = Mutex::new(None);
/// The constant force being played now (f32 bits), for the bar under the menu.
pub static FORCE: AtomicU32 = AtomicU32::new(0);
/// The car's steering lock in degrees (f32 bits, 0 = unknown), shown in the menu.
pub static LOCK_DEG: AtomicU32 = AtomicU32::new(0);

const fn rgb(r: u8, g: u8, b: u8) -> COLORREF {
    (r as u32) | ((g as u32) << 8) | ((b as u32) << 16)
}

/// The see-through colour (nothing else uses it).
const KEY: COLORREF = rgb(1, 0, 1);
/// A colour theme (0.17.3): all 80s synth, in the order of the menu's "Menu theme" (`tune::THEMES`).
struct Theme {
    panel: COLORREF,
    raised: COLORREF,
    track: COLORREF,
    text: COLORREF,
    dim: COLORREF,
    /// Row labels that are not selected.
    label: COLORREF,
    /// The brand colour (selection, manual gear, headers).
    accent: COLORREF,
    /// On, connected, force in range.
    on: COLORREF,
    /// Refused shift, clutch, force at its limit.
    warn: COLORREF,
    dark: COLORREF,
    /// The stripe across the top, left to right.
    sunset: [(u8, u8, u8); 4],
}

const THEMES: [Theme; 6] = [
    // Vice dusk: a night-purple sky, hot-pink neon, aqua water, a sunset on the horizon.
    Theme {
        panel: rgb(22, 12, 36),
        raised: rgb(44, 26, 66),
        track: rgb(74, 46, 100),
        text: rgb(255, 243, 250),
        dim: rgb(178, 152, 200),
        label: rgb(236, 216, 244),
        accent: rgb(255, 56, 158),
        on: rgb(28, 226, 214),
        warn: rgb(255, 122, 40),
        dark: rgb(30, 8, 34),
        sunset: [(255, 56, 158), (255, 92, 92), (255, 150, 50), (255, 212, 80)],
    },
    // Outrun: midnight blue, an electric-cyan grid, magenta, a yellow sun.
    Theme {
        panel: rgb(8, 8, 30),
        raised: rgb(22, 24, 64),
        track: rgb(42, 46, 104),
        text: rgb(238, 248, 255),
        dim: rgb(140, 160, 214),
        label: rgb(204, 222, 255),
        accent: rgb(0, 232, 255),
        on: rgb(255, 64, 214),
        warn: rgb(255, 196, 40),
        dark: rgb(4, 6, 24),
        sunset: [(255, 40, 200), (255, 90, 140), (255, 160, 60), (255, 234, 90)],
    },
    // Miami nights: dark teal water, flamingo pink, mint neon.
    Theme {
        panel: rgb(6, 24, 32),
        raised: rgb(14, 48, 60),
        track: rgb(26, 80, 94),
        text: rgb(240, 255, 252),
        dim: rgb(138, 196, 200),
        label: rgb(206, 240, 236),
        accent: rgb(255, 110, 186),
        on: rgb(70, 255, 196),
        warn: rgb(255, 168, 60),
        dark: rgb(4, 18, 24),
        sunset: [(64, 224, 208), (120, 176, 255), (198, 120, 255), (255, 110, 186)],
    },
    // Laser grid: near-black, violet lasers, acid green.
    Theme {
        panel: rgb(10, 4, 18),
        raised: rgb(32, 12, 46),
        track: rgb(62, 24, 84),
        text: rgb(252, 240, 255),
        dim: rgb(184, 140, 206),
        label: rgb(228, 208, 244),
        accent: rgb(186, 86, 255),
        on: rgb(40, 255, 150),
        warn: rgb(255, 64, 96),
        dark: rgb(6, 2, 12),
        sunset: [(110, 40, 255), (176, 60, 255), (255, 60, 200), (255, 120, 130)],
    },
    // Sunset strip: warm plum, gold chrome, coral.
    Theme {
        panel: rgb(32, 10, 22),
        raised: rgb(60, 22, 42),
        track: rgb(94, 38, 66),
        text: rgb(255, 244, 236),
        dim: rgb(218, 168, 180),
        label: rgb(250, 222, 222),
        accent: rgb(255, 192, 48),
        on: rgb(64, 226, 230),
        warn: rgb(255, 84, 64),
        dark: rgb(24, 6, 14),
        sunset: [(255, 60, 110), (255, 110, 80), (255, 170, 60), (255, 222, 100)],
    },
    // Blade (0.24.0, the default): graphite, one violet accent, white knobs.
    Theme {
        panel: rgb(22, 22, 28),
        raised: rgb(40, 40, 52),
        track: rgb(62, 62, 80),
        text: rgb(246, 246, 252),
        dim: rgb(148, 148, 170),
        label: rgb(214, 214, 228),
        accent: rgb(124, 92, 255),
        on: rgb(166, 144, 255),
        warn: rgb(255, 92, 112),
        dark: rgb(12, 12, 16),
        sunset: [(124, 92, 255), (146, 110, 255), (170, 132, 255), (200, 170, 255)],
    },
];

/// The menu and gauge theme (index into [`THEMES`]).
pub static THEME: AtomicU32 = AtomicU32::new(0);

fn th() -> &'static Theme {
    &THEMES[(THEME.load(Relaxed) as usize).min(THEMES.len() - 1)]
}

// Unscaled sizes (1080p).
const GW: i32 = 330;
const GH: i32 = 128;
const MW: i32 = 1010;
const ROW: i32 = 38;
const MARGIN: i32 = 28;

/// Shows `text` over the game for `seconds`.
pub fn message(text: impl Into<String>, seconds: f32) {
    if let Ok(mut m) = MESSAGE.lock() {
        *m = (text.into(), tick::now_ms() + (seconds.clamp(0.5, 30.0) * 1000.0) as u64);
    }
}

/// A line kept on screen until `None` (top centre, above the messages).
pub fn status(text: Option<String>) {
    if let Ok(mut st) = STATUS.lock() {
        *st = text;
    }
}

fn current_status() -> Option<String> {
    STATUS.lock().ok().and_then(|s| s.clone())
}

pub fn set_menu(view: Option<View>) {
    if let Ok(mut m) = MENU.lock() {
        *m = view;
    }
}

fn menu_view() -> Option<View> {
    MENU.lock().ok().and_then(|m| m.clone())
}

fn current_message() -> Option<String> {
    MESSAGE.lock().ok().filter(|m| m.1 > tick::now_ms()).map(|m| m.0.clone())
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// What the gauge shows now (None: nothing to show).
#[derive(Clone, Debug, PartialEq)]
struct Gauge {
    gear: String,
    manual: bool,
    clutch: bool,
    known: bool,
    rpm: u32,
    revs: f32,
    refused: bool,
    speed: f32,
    unit: &'static str,
    pad: bool,
}

fn gauge() -> Option<Gauge> {
    if !SHOW_GAUGE.load(Relaxed) || tick::VEHICLE.load(Relaxed) != 2 {
        return None;
    }
    let f = |i: usize| f32::from_bits(tick::TELEM[i].load(Relaxed));
    let speed = (f(0) * f(0) + f(1) * f(1)).sqrt();
    let g = gearbox::reading();
    let kmh = KMH.load(Relaxed);
    Some(Gauge {
        gear: if !g.driving || g.gear == i32::MIN {
            "-".into()
        } else if g.gear < 0 {
            "R".into()
        } else if g.gear == 0 {
            "N".into()
        } else {
            g.gear.to_string()
        },
        manual: g.manual,
        clutch: g.clutch,
        known: g.driving && g.gear != i32::MIN,
        rpm: g.rpm,
        revs: g.revs,
        refused: g.refused,
        speed: if kmh { speed * 3.6 } else { speed * 2.237 },
        unit: if kmh { "km/h" } else { "mph" },
        pad: WHEEL.load(Relaxed) && !tick::DIRECT_ACTIVE.load(Relaxed),
    })
}

/// The overlay's fonts, made once per size and weight (a handful at most).
static FONTS: Mutex<Vec<((i32, i32), isize)>> = Mutex::new(Vec::new());

fn font(px: i32, weight: i32) -> HFONT {
    let key = (px.max(6), weight);
    let mut fonts = match FONTS.lock() {
        Ok(f) => f,
        Err(e) => e.into_inner(),
    };
    if let Some((_, f)) = fonts.iter().find(|(k, _)| *k == key) {
        return *f as HFONT;
    }
    let face = wide("Segoe UI");
    // SAFETY: plain font creation; kept for the life of the process. Quality 5 = ClearType (drawn on solid panels).
    let f = unsafe { CreateFontW(-key.0, 0, 0, 0, weight, 0, 0, 0, 1, 0, 0, 5, 0, face.as_ptr()) };
    fonts.push((key, f as isize));
    f
}

fn scale() -> f32 {
    f32::from_bits(SCALE.load(Relaxed))
}

fn sc(v: i32) -> i32 {
    (v as f32 * scale()).round() as i32
}

unsafe fn measure(dc: HDC, text: &str, px: i32, weight: i32) -> i32 {
    let w = wide(text);
    let mut size = SIZE { cx: 0, cy: 0 };
    // SAFETY: a valid device context and our own string.
    unsafe {
        SelectObject(dc, font(px, weight) as _);
        GetTextExtentPoint32W(dc, w.as_ptr(), (w.len() - 1) as i32, &mut size);
    }
    size.cx
}

unsafe fn fill(dc: HDC, r: RECT, color: COLORREF) {
    // SAFETY: a valid device context; the brush is ours and freed.
    unsafe {
        let b = CreateSolidBrush(color);
        FillRect(dc, &r, b);
        DeleteObject(b as _);
    }
}

/// A thin horizontal band fading pink to orange to gold, like the horizon at dusk.
unsafe fn sunset(dc: HDC, r: RECT) {
    let w = (r.right - r.left).max(1);
    let steps = (w / 3).clamp(1, 96);
    for i in 0..steps {
        let t = i as f32 / (steps - 1).max(1) as f32 * (th().sunset.len() - 1) as f32;
        let k = (t as usize).min(th().sunset.len() - 2);
        let f = t - k as f32;
        let (a, b) = (th().sunset[k], th().sunset[k + 1]);
        let mix = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * f).round() as u8;
        let l = r.left + w * i / steps;
        let rr = r.left + w * (i + 1) / steps;
        // SAFETY: the caller's device context.
        unsafe { fill(dc, rect(l, r.top, rr, r.bottom), rgb(mix(a.0, b.0), mix(a.1, b.1), mix(a.2, b.2))) };
    }
}

unsafe fn round(dc: HDC, r: RECT, radius: i32, color: COLORREF) {
    // SAFETY: a valid device context; the region and brush are ours and freed.
    unsafe {
        let rgn = CreateRoundRectRgn(r.left, r.top, r.right + 1, r.bottom + 1, radius * 2, radius * 2);
        let b = CreateSolidBrush(color);
        FillRgn(dc, rgn, b);
        DeleteObject(b as _);
        DeleteObject(rgn as _);
    }
}

unsafe fn draw(dc: HDC, text: &str, mut r: RECT, px: i32, weight: i32, color: COLORREF, flags: u32) {
    let w = wide(text);
    // SAFETY: a valid device context and our own string.
    unsafe {
        SelectObject(dc, font(px, weight) as _);
        SetTextColor(dc, color);
        DrawTextW(dc, w.as_ptr(), (w.len() - 1) as i32, &mut r, flags | DT_NOPREFIX);
    }
}

fn rect(l: i32, t: i32, r: i32, b: i32) -> RECT {
    RECT { left: l, top: t, right: r, bottom: b }
}

const ONE: u32 = DT_SINGLELINE | DT_VCENTER;

/// The menu's height for `rows` rows, unscaled.
fn menu_height(_rows: usize) -> i32 {
    // always room for a full window of rows, so the panel does not jump in size between pages
    112 + ROW * crate::tune::VISIBLE as i32 + 206
}

/// The banner's lines: the status, then a message (or the pad-steering reminder). (text, is status, is warning)
/// When the gauge last turned to pad steering (0.23.1: the reminder shows for a few seconds, not the whole time).
static PAD_SINCE_MS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
static PAD_WAS: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

fn banner_lines(g: Option<&Gauge>) -> Vec<(String, bool, bool)> {
    let mut out = Vec::new();
    let pad = g.is_some_and(|g| g.pad);
    let now = tick::now_ms();
    if pad && !PAD_WAS.swap(true, Relaxed) {
        PAD_SINCE_MS.store(now, Relaxed);
    } else if !pad {
        PAD_WAS.store(false, Relaxed);
    }
    let pad_reminder = pad && now.saturating_sub(PAD_SINCE_MS.load(Relaxed)) < 5000;
    if let Some(st) = current_status() {
        out.push((st, true, false));
    }
    match current_message() {
        Some(m) => out.push((m, false, false)),
        None => {
            if pad_reminder {
                out.push(("pad steering - F7 for the wheel".to_string(), false, true));
            }
        }
    }
    out
}

const BANNER_PAD: i32 = 16;

fn banner_px(status: bool) -> i32 {
    if status { 26 } else { 22 }
}

/// Each banner line's rectangle height for a text width `tw` (wrapped), and the widest line, scaled.
unsafe fn banner_layout(dc: HDC, lines: &[(String, bool, bool)], max_w: i32) -> (i32, Vec<i32>) {
    let mut widest = 0;
    let mut heights = Vec::new();
    for (text, status, _) in lines {
        let px = sc(banner_px(*status));
        let wide_text = wide(text);
        let mut r = rect(0, 0, max_w, 0);
        // SAFETY: a valid device context and our own string.
        unsafe {
            SelectObject(dc, font(px, if *status { 700 } else { 600 }) as _);
            DrawTextW(dc, wide_text.as_ptr(), (wide_text.len() - 1) as i32, &mut r, DT_WORDBREAK | DT_CALCRECT | DT_NOPREFIX);
        }
        widest = widest.max(r.right - r.left);
        heights.push(r.bottom - r.top);
    }
    (widest, heights)
}

fn front() -> bool {
    // SAFETY: plain window queries.
    unsafe {
        let fg = GetForegroundWindow();
        let mut pid = 0u32;
        if !fg.is_null() {
            GetWindowThreadProcessId(fg, &mut pid);
        }
        if pid == GetCurrentProcessId() && pid != 0 {
            FRONT_SEEN.store(tick::now_ms(), Relaxed);
        }
    }
    tick::now_ms().saturating_sub(FRONT_SEEN.load(Relaxed)) < 1000
}

unsafe fn hide(hwnd: HWND) {
    // SAFETY: our window.
    unsafe {
        if IsWindowVisible(hwnd) != 0 {
            ShowWindow(hwnd, SW_HIDE);
        }
    }
}

unsafe fn place(hwnd: HWND) {
    let game = GAME.load(Relaxed) as HWND;
    let menu = menu_view();
    let g = gauge();
    // SAFETY: plain window calls.
    unsafe {
        if game.is_null() || !front() {
            hide(hwnd);
            return;
        }
        let mut r: RECT = std::mem::zeroed();
        GetClientRect(game, &mut r);
        let s = ((r.bottom - r.top) as f32 / 1080.0).clamp(0.7, 2.5);
        let is_banner = hwnd as isize == BANNER.load(Relaxed);
        // the gauge alone (no menu) has its own size
        let s = if !is_banner && menu.is_none() { s * (GAUGE_SIZE.load(Relaxed).clamp(50, 200) as f32 / 100.0) } else { s };
        SCALE.store(s.to_bits(), Relaxed);
        (if is_banner { &SCALE_BANNER } else { &SCALE_MAIN }).store(s.to_bits(), Relaxed);
        let (w, h, mut corner) = if is_banner {
            let lines = banner_lines(g.as_ref());
            if lines.is_empty() {
                hide(hwnd);
                return;
            }
            let max_w = (((r.right - r.left) as f32 * 0.6) as i32).min(sc(1100)) - sc(BANNER_PAD) * 2 - sc(14);
            let dc = GetDC(hwnd);
            let (widest, heights) = if dc.is_null() { (max_w, vec![sc(30); lines.len()]) } else { banner_layout(dc, &lines, max_w) };
            if !dc.is_null() {
                ReleaseDC(hwnd, dc);
            }
            let w = widest + sc(BANNER_PAD) * 2 + sc(14);
            let h = heights.iter().sum::<i32>() + sc(BANNER_PAD) * 2 + sc(8) * (heights.len() as i32 - 1);
            (w, h, POINT { x: (r.right - w) / 2, y: sc(48) })
        } else {
            if menu.is_none() && g.is_none() {
                hide(hwnd);
                return;
            }
            match &menu {
                Some(v) => {
                    let h = sc(menu_height(v.rows.len()));
                    (sc(MW), h, POINT { x: sc(40), y: ((r.bottom - h) / 2).max(sc(10)) })
                }
                None => {
                    let (dw, dh) = gauge_dims();
                    let (gw, gh, m) = (sc(dw), sc(dh), sc(28));
                    let x = match GAUGE_POS.load(Relaxed) {
                        1 => (r.right - gw) / 2,
                        2 | 4 => m,
                        _ => r.right - gw - m,
                    };
                    // at the top, below the banner's place
                    let y = if GAUGE_POS.load(Relaxed) >= 3 { sc(160) } else { r.bottom - gh - m };
                    (gw, gh, POINT { x, y })
                }
            }
        };
        ClientToScreen(game, &mut corner);
        // Every time: topmost, shown, in place. A flag of our own could go stale when the game or Windows hides us
        // (alt-tab, a fullscreen switch), which left the gauge gone until something else changed.
        // The menu takes clicks; the gauge and banner let them through to the game (0.24.1).
        if !is_banner {
            let ex = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
            let want = if menu.is_some() { ex & !(WS_EX_TRANSPARENT as isize) } else { ex | WS_EX_TRANSPARENT as isize };
            if want != ex {
                SetWindowLongPtrW(hwnd, GWL_EXSTYLE, want);
            }
        }
        SetWindowPos(hwnd, HWND_TOPMOST, corner.x, corner.y, w.max(1), h.max(1), SWP_NOACTIVATE | SWP_SHOWWINDOW);
        InvalidateRect(hwnd, std::ptr::null(), 0);
    }
}

unsafe fn paint_gauge(dc: HDC, top: i32, w: i32, g: &Gauge) {
    // SAFETY: as below, a valid device context.
    match GAUGE_STYLE.load(Relaxed) {
        1 => return unsafe { paint_compact(dc, top, w, g) },
        2 => return unsafe { paint_speed(dc, top, w, g) },
        3 => return unsafe { paint_strip(dc, top, w, g) },
        _ => {}
    }
    let left = w - sc(GW);
    let r = |l: i32, t: i32, rr: i32, b: i32| rect(left + sc(l), top + sc(t), left + sc(rr), top + sc(b));
    // SAFETY: a valid device context.
    unsafe {
        round(dc, r(0, 0, GW, GH), sc(16), th().panel);
        sunset(dc, r(16, 0, GW - 16, 3));
        // gear block
        round(dc, r(12, 12, 112, 96), sc(12), th().raised);
        let gear_color = if g.refused { th().warn } else if g.manual { th().accent } else { th().text };
        draw(dc, &g.gear, r(12, 8, 112, 92), sc(70), 800, gear_color, ONE | DT_CENTER);
        let (tag, tag_color) = if g.clutch { ("CLUTCH", th().warn) } else if g.manual { ("MANUAL", th().accent) } else { ("AUTO", th().dim) };
        draw(dc, tag, r(12, 96, 112, 114), sc(14), 700, tag_color, ONE | DT_CENTER);
        // speed and rpm
        draw(dc, &format!("{:.0}", g.speed), r(120, 2, GW - 16, 66), sc(54), 700, th().text, ONE | DT_RIGHT);
        draw(dc, g.unit, r(120, 60, GW - 16, 80), sc(16), 600, th().dim, ONE | DT_RIGHT);
        if g.known {
            let rpm = format!("{} rpm", group(g.rpm));
            draw(dc, &rpm, r(120, 80, GW - 16, 104), sc(19), 600, if g.refused { th().warn } else { th().text }, ONE | DT_RIGHT);
        }
        // rev lights
        if g.known {
            let n = 18;
            let x0 = 124;
            let span = GW - 16 - x0;
            let seg = span as f32 / n as f32;
            let flash = g.revs > 0.96;
            for i in 0..n {
                let share = (i as f32 + 1.0) / n as f32;
                let lit = g.revs >= share - 0.5 / n as f32;
                let color = if !lit {
                    th().track
                } else if flash || share > 0.88 {
                    th().warn
                } else if share > 0.7 {
                    th().accent
                } else {
                    th().on
                };
                let a = x0 as f32 + i as f32 * seg;
                round(dc, rect(left + sc(a as i32), top + sc(108), left + sc((a + seg) as i32) - sc(2).max(1), top + sc(116)), sc(2), color);
            }
        }
    }
}

/// The rev lights across `x0..x1` (unscaled) at `y`, `hgt` tall.
unsafe fn rev_lights(dc: HDC, left: i32, top: i32, g: &Gauge, x0: i32, x1: i32, y: i32, hgt: i32, n: usize) {
    let seg = (x1 - x0) as f32 / n as f32;
    let flash = g.revs > 0.96;
    for i in 0..n {
        let share = (i as f32 + 1.0) / n as f32;
        let lit = g.known && g.revs >= share - 0.5 / n as f32;
        let color = if !lit {
            th().track
        } else if flash || share > 0.88 {
            th().warn
        } else if share > 0.7 {
            th().accent
        } else {
            th().on
        };
        let a = x0 as f32 + i as f32 * seg;
        // SAFETY: a valid device context.
        unsafe { round(dc, rect(left + sc(a as i32), top + sc(y), left + sc((a + seg) as i32) - sc(2).max(1), top + sc(y + hgt)), sc(2), color) };
    }
}

fn gear_colour(g: &Gauge) -> COLORREF {
    if g.refused {
        th().warn
    } else if g.manual {
        th().accent
    } else {
        th().text
    }
}

/// Compact: the gear and the speed, a thin rev bar under them.
unsafe fn paint_compact(dc: HDC, top: i32, w: i32, g: &Gauge) {
    let (gw, gh) = gauge_dims();
    let left = w - sc(gw);
    let r = |l: i32, t: i32, rr: i32, b: i32| rect(left + sc(l), top + sc(t), left + sc(rr), top + sc(b));
    // SAFETY: a valid device context.
    unsafe {
        round(dc, r(0, 0, gw, gh), sc(14), th().panel);
        sunset(dc, r(14, 0, gw - 14, 3));
        round(dc, r(10, 10, 82, 78), sc(10), th().raised);
        draw(dc, &g.gear, r(10, 6, 82, 76), sc(52), 800, gear_colour(g), ONE | DT_CENTER);
        draw(dc, &format!("{:.0}", g.speed), r(88, 4, gw - 12, 58), sc(46), 700, th().text, ONE | DT_RIGHT);
        draw(dc, g.unit, r(88, 54, gw - 12, 72), sc(14), 600, th().dim, ONE | DT_RIGHT);
        rev_lights(dc, left, top, g, 10, gw - 10, 84, 6, 14);
    }
}

/// Speed only: one big number.
unsafe fn paint_speed(dc: HDC, top: i32, w: i32, g: &Gauge) {
    let (gw, gh) = gauge_dims();
    let left = w - sc(gw);
    let r = |l: i32, t: i32, rr: i32, b: i32| rect(left + sc(l), top + sc(t), left + sc(rr), top + sc(b));
    // SAFETY: a valid device context.
    unsafe {
        round(dc, r(0, 0, gw, gh), sc(14), th().panel);
        sunset(dc, r(14, 0, gw - 14, 3));
        draw(dc, &format!("{:.0}", g.speed), r(8, 4, gw - 8, 70), sc(60), 800, th().text, ONE | DT_CENTER);
        draw(dc, g.unit, r(8, 68, gw - 8, 88), sc(15), 600, th().dim, ONE | DT_CENTER);
    }
}

/// Rev strip: a long rev bar with the gear at one end and the speed at the other.
unsafe fn paint_strip(dc: HDC, top: i32, w: i32, g: &Gauge) {
    let (gw, gh) = gauge_dims();
    let left = w - sc(gw);
    let r = |l: i32, t: i32, rr: i32, b: i32| rect(left + sc(l), top + sc(t), left + sc(rr), top + sc(b));
    // SAFETY: a valid device context.
    unsafe {
        round(dc, r(0, 0, gw, gh), sc(12), th().panel);
        draw(dc, &g.gear, r(8, 2, 56, 54), sc(40), 800, gear_colour(g), ONE | DT_CENTER);
        rev_lights(dc, left, top, g, 62, gw - 98, 22, 12, 20);
        draw(dc, &format!("{:.0}", g.speed), r(gw - 94, 2, gw - 10, 40), sc(30), 700, th().text, ONE | DT_RIGHT);
        draw(dc, g.unit, r(gw - 94, 36, gw - 10, 52), sc(12), 600, th().dim, ONE | DT_RIGHT);
    }
}

/// 4250 -> "4,250".
fn group(n: u32) -> String {
    let s = n.to_string();
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

unsafe fn paint_banner(dc: HDC, w: i32, h: i32) {
    let lines = banner_lines(gauge().as_ref());
    // SAFETY: a valid device context.
    unsafe {
        round(dc, rect(0, 0, w, h), sc(14), th().panel);
        let text_w = w - sc(BANNER_PAD) * 2 - sc(14);
        let (_, heights) = banner_layout(dc, &lines, text_w);
        let mut y = sc(BANNER_PAD);
        for ((text, status, warn), lh) in lines.iter().zip(heights) {
            let bar = if *status || *warn { th().accent } else { th().on };
            round(dc, rect(sc(BANNER_PAD), y + sc(2), sc(BANNER_PAD) + sc(5), y + lh - sc(2)), sc(2), bar);
            let x = sc(BANNER_PAD) + sc(14);
            draw(dc, text, rect(x, y, x + text_w, y + lh), sc(banner_px(*status)), if *status { 700 } else { 600 }, if *status { th().accent } else { th().text }, DT_WORDBREAK | DT_LEFT);
            y += lh + sc(8);
        }
    }
}

/// `a` moved toward `b` by `t` (0..1).
fn mix(a: COLORREF, b: COLORREF, t: f32) -> COLORREF {
    let ch = |c: COLORREF, s: u32| ((c >> s) & 0xFF) as f32;
    let m = |s: u32| (ch(a, s) + (ch(b, s) - ch(a, s)) * t).round().clamp(0.0, 255.0) as u8;
    rgb(m(0), m(8), m(16))
}

unsafe fn polygon(dc: HDC, pts: &[(i32, i32)], color: COLORREF) {
    let p: Vec<POINT> = pts.iter().map(|&(x, y)| POINT { x, y }).collect();
    // SAFETY: a valid device context; the region and brush are ours and freed.
    unsafe {
        let rgn = CreatePolygonRgn(p.as_ptr(), p.len() as i32, 1);
        let b = CreateSolidBrush(color);
        FillRgn(dc, rgn, b);
        DeleteObject(b as _);
        DeleteObject(rgn as _);
    }
}

/// What a click on the menu hit (0.24.1).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Click {
    Page(usize),
    /// A row's item, and where on its slider bar (0..1) if the bar was hit.
    Row(usize, Option<f32>),
    /// The mouse wheel: rows down (positive) or up.
    Scroll(i32),
}

#[derive(Clone, Copy)]
enum Hit {
    Page(usize),
    Row(usize),
    Bar(usize, i32, i32),
}

/// The menu's clickable areas as last drawn, and the clicks waiting for the input loop.
static HITS: Mutex<Vec<(RECT, Hit)>> = Mutex::new(Vec::new());
static CLICKS: Mutex<Vec<Click>> = Mutex::new(Vec::new());
/// The slider being dragged (its item and bar ends), while the left button is held.
static DRAG: Mutex<Option<(usize, i32, i32)>> = Mutex::new(None);

/// The clicks since the last call.
pub fn take_clicks() -> Vec<Click> {
    CLICKS.lock().map(|mut c| std::mem::take(&mut *c)).unwrap_or_default()
}

fn push_click(c: Click) {
    if let Ok(mut q) = CLICKS.lock() {
        if q.len() < 64 {
            q.push(c);
        }
    }
}

fn mouse_at(x: i32, y: i32, down: bool) {
    let frac = |l: i32, r: i32| ((x - l) as f32 / (r - l).max(1) as f32).clamp(0.0, 1.0);
    if !down {
        if let Some((item, l, r)) = DRAG.lock().ok().and_then(|d| *d) {
            push_click(Click::Row(item, Some(frac(l, r))));
        }
        return;
    }
    let hits = HITS.lock().map(|h| h.clone()).unwrap_or_default();
    let inside = |r: &RECT| x >= r.left && x < r.right && y >= r.top && y < r.bottom;
    // bars first: they sit inside their rows
    let hit = hits.iter().find(|(r, h)| matches!(h, Hit::Bar(..)) && inside(r)).or_else(|| hits.iter().find(|(r, _)| inside(r)));
    match hit.map(|(_, h)| *h) {
        Some(Hit::Page(i)) => push_click(Click::Page(i)),
        Some(Hit::Row(i)) => push_click(Click::Row(i, None)),
        Some(Hit::Bar(i, l, r)) => {
            if let Ok(mut d) = DRAG.lock() {
                *d = Some((i, l, r));
            }
            push_click(Click::Row(i, Some(frac(l, r))));
        }
        None => {}
    }
}

/// Each page's own accent in the Blade theme (0.24.4), in sidebar order: violet, blue, sky, cyan, teal, green, lime,
/// yellow, amber, orange, pink, magenta. Other themes keep their one accent.
const PAGE_ACCENTS: [COLORREF; 13] = [
    rgb(124, 92, 255),
    rgb(86, 120, 255),
    rgb(64, 160, 255),
    rgb(40, 196, 230),
    rgb(32, 200, 170),
    rgb(70, 206, 110),
    rgb(160, 210, 60),
    rgb(230, 214, 50),
    rgb(255, 184, 48),
    rgb(255, 130, 60),
    rgb(255, 84, 150),
    rgb(214, 80, 230),
    rgb(150, 110, 255),
];

fn page_accent(page: usize) -> COLORREF {
    if THEME.load(Relaxed) as usize == THEMES.len() - 1 {
        PAGE_ACCENTS[page % PAGE_ACCENTS.len()]
    } else {
        th().accent
    }
}

/// The sidebar's width, unscaled (0.24.0: the pages run down the left, so they never run off the edge).
const SIDEBAR: i32 = 236;

/// The menu (0.24.0, after the "Blade" interface concept): the pages in a sidebar under a slanted brand block, a
/// breadcrumb bar, the rows on a card with hairlines between them, pill switches, slider bars with a round knob,
/// choices in chips, then the help, the force bar and the keys.
unsafe fn paint_menu(dc: HDC, w: i32, h: i32, v: &View) {
    // SAFETY: a valid device context.
    unsafe {
        let t = th();
        let acc = page_accent(v.page);
        let mut hits: Vec<(RECT, Hit)> = Vec::new();
        round(dc, rect(0, 0, w, h), sc(18), t.panel);
        // sidebar
        let sb = sc(SIDEBAR);
        let side = mix(t.panel, t.dark, 0.7);
        round(dc, rect(0, 0, sb, h), sc(18), side);
        fill(dc, rect(sb - sc(20), 0, sb, h), side);
        // the brand: a slanted accent block with the name across it
        polygon(dc, &[(sc(16), sc(16)), (sb - sc(16), sc(16)), (sb - sc(16), sc(46)), (sc(16), sc(94))], t.accent);
        draw(dc, "WHEEL +", rect(sc(28), sc(18), sb - sc(16), sc(54)), sc(30), 900, t.text, ONE | DT_LEFT);
        draw(dc, "GEARBOX", rect(sc(28), sc(54), sb - sc(16), sc(92)), sc(30), 900, t.text, ONE | DT_LEFT);
        draw(dc, concat!("v", env!("CARGO_PKG_VERSION")), rect(sc(28), sc(98), sb - sc(16), sc(118)), sc(13), 600, t.dim, ONE | DT_LEFT);
        // the pages, top to bottom
        let mut y = sc(128);
        let item_h = sc(42);
        for (i, name) in v.pages.iter().enumerate() {
            let r = rect(sc(14), y, sb - sc(14), y + item_h - sc(6));
            hits.push((r, Hit::Page(i)));
            if i == v.page {
                if v.on_tabs {
                    round(dc, rect(r.left - sc(2), r.top - sc(2), r.right + sc(2), r.bottom + sc(2)), sc(12), acc);
                }
                round(dc, r, sc(10), t.raised);
                round(dc, rect(r.left, r.top + sc(9), r.left + sc(4), r.bottom - sc(9)), sc(2), acc);
                round(dc, rect(r.left + sc(18), (r.top + r.bottom) / 2 - sc(5), r.left + sc(28), (r.top + r.bottom) / 2 + sc(5)), sc(5), acc);
                draw(dc, name, rect(r.left + sc(40), r.top, r.right - sc(8), r.bottom), sc(18), 600, t.text, ONE | DT_LEFT | DT_END_ELLIPSIS);
            } else {
                round(dc, rect(r.left + sc(19), (r.top + r.bottom) / 2 - sc(4), r.left + sc(27), (r.top + r.bottom) / 2 + sc(4)), sc(4), mix(page_accent(i), t.panel, 0.45));
                draw(dc, name, rect(r.left + sc(40), r.top, r.right - sc(8), r.bottom), sc(18), 400, t.dim, ONE | DT_LEFT | DT_END_ELLIPSIS);
            }
            y += item_h;
        }
        // the car's steering lock, at the foot of the sidebar
        let lock = f32::from_bits(LOCK_DEG.load(Relaxed));
        draw(dc, "STEERING LOCK", rect(sc(28), h - sc(76), sb - sc(16), h - sc(58)), sc(12), 800, t.dim, ONE | DT_LEFT);
        let info = if lock > 0.0 { format!("{lock:.1} deg") } else { "unknown".to_string() };
        draw(dc, &info, rect(sc(28), h - sc(58), sb - sc(16), h - sc(30)), sc(20), 700, t.text, ONE | DT_LEFT);

        // content
        let left = sb + sc(24);
        let right = w - sc(MARGIN);
        // breadcrumb: the page, then the selected row
        let bar = rect(left, sc(18), right, sc(62));
        round(dc, bar, sc(12), t.raised);
        round(dc, rect(bar.left + sc(16), (bar.top + bar.bottom) / 2 - sc(7), bar.left + sc(30), (bar.top + bar.bottom) / 2 + sc(7)), sc(7), acc);
        round(dc, rect(bar.left + sc(20), (bar.top + bar.bottom) / 2 - sc(3), bar.left + sc(26), (bar.top + bar.bottom) / 2 + sc(3)), sc(3), t.raised);
        let page = v.pages.get(v.page).copied().unwrap_or("");
        let pw = measure(dc, page, sc(18), 600);
        draw(dc, page, rect(bar.left + sc(42), bar.top, bar.left + sc(42) + pw + sc(2), bar.bottom), sc(18), 600, t.text, ONE | DT_LEFT);
        if let Some(sel) = v.rows.iter().find(|r| r.selected && !r.header) {
            let x = bar.left + sc(42) + pw + sc(12);
            draw(dc, "->", rect(x, bar.top, x + sc(26), bar.bottom), sc(16), 600, t.dim, ONE | DT_LEFT);
            draw(dc, &sel.label, rect(x + sc(30), bar.top, bar.right - sc(16), bar.bottom), sc(17), 400, t.dim, ONE | DT_LEFT | DT_END_ELLIPSIS);
        } else if v.on_tabs {
            let x = bar.left + sc(42) + pw + sc(12);
            draw(dc, "up / down: pages     right or A: open", rect(x, bar.top, bar.right - sc(16), bar.bottom), sc(15), 500, t.dim, ONE | DT_LEFT);
        }
        // the rows, on a card
        let row = sc(ROW);
        let card_top = sc(76);
        let card_bottom = card_top + sc(16) + row * crate::tune::VISIBLE as i32;
        round(dc, rect(left, card_top, right, card_bottom), sc(14), mix(t.panel, t.raised, 0.45));
        let more = |dc: HDC, text: &str, top: i32| {
            let tw = measure(dc, text, sc(12), 700) + sc(20);
            let r = rect(right - sc(14) - tw, top, right - sc(14), top + sc(18));
            round(dc, r, sc(9), t.track);
            draw(dc, text, r, sc(12), 700, t.text, ONE | DT_CENTER);
        };
        let (rl, rr) = (left + sc(18), right - sc(18));
        let mut y = card_top + sc(8);
        let mut prev_plain = false;
        for item in &v.rows {
            let r = rect(left + sc(6), y, right - sc(6), y + row - sc(2));
            if item.header {
                round(dc, rect(rl, r.top + sc(17), rl + sc(3), r.bottom - sc(5)), sc(1), acc);
                draw(dc, &item.label.to_uppercase(), rect(rl + sc(10), r.top + sc(8), rr, r.bottom), sc(12), 800, acc, ONE | DT_LEFT);
                y += row;
                prev_plain = false;
                continue;
            }
            if prev_plain {
                fill(dc, rect(rl, y - sc(1), rr, y - sc(1) + sc(1).max(1)), mix(t.panel, t.track, 0.6));
            }
            prev_plain = true;
            if item.inactive {
                // does nothing in the current mode: dimmed, no click, and only its label and value shown
                let faint = mix(t.dim, t.panel, 0.45);
                draw(dc, &item.label, rect(rl, r.top, left + (right - left) * 11 / 20, r.bottom), sc(18), 400, faint, ONE | DT_LEFT | DT_END_ELLIPSIS);
                draw(dc, &format!("{}  (not used)", item.value), rect(left + (right - left) / 2, r.top, rr, r.bottom), sc(14), 500, faint, ONE | DT_RIGHT);
                y += row;
                continue;
            }
            if item.item != usize::MAX && !item.info {
                hits.push((r, Hit::Row(item.item)));
            }
            if item.selected {
                round(dc, r, sc(10), t.raised);
                round(dc, rect(r.left, r.top + sc(8), r.left + sc(4), r.bottom - sc(8)), sc(2), acc);
            }
            let label_color = if item.info { t.dim } else if item.selected { t.text } else { t.label };
            draw(dc, &item.label, rect(rl, r.top, left + (right - left) * 11 / 20, r.bottom), sc(18), if item.selected { 600 } else { 400 }, label_color, ONE | DT_LEFT | DT_END_ELLIPSIS);
            let mid = (r.top + r.bottom) / 2;
            if item.action {
                let bw = sc(92);
                let br = rect(rr - bw, r.top + sc(6), rr, r.bottom - sc(6));
                round(dc, br, (br.bottom - br.top) / 2, if item.selected { acc } else { t.track });
                draw(dc, if item.selected { "A: start" } else { "start" }, br, sc(14), 700, t.text, ONE | DT_CENTER);
            } else if item.info {
                draw(dc, &item.value, rect(left + (right - left) / 2, r.top, rr, r.bottom), sc(15), 500, if item.value == "connected" { t.on } else { t.dim }, ONE | DT_RIGHT);
            } else if let Some(on) = item.switch {
                // a pill switch with a dot menu beside it, as in the concept
                let (pw, ph) = (sc(48), sc(24));
                let pr = rect(rr - pw, mid - ph / 2, rr, mid + ph / 2);
                round(dc, pr, ph / 2, if on { acc } else { t.track });
                let k = ph - sc(6);
                let kx = if on { pr.right - sc(3) - k } else { pr.left + sc(3) };
                round(dc, rect(kx, pr.top + sc(3), kx + k, pr.top + sc(3) + k), k / 2, if on { t.text } else { t.dim });
                draw(dc, &item.value, rect(left + (right - left) / 2, r.top, pr.left - sc(14), r.bottom), sc(15), 600, if on { t.text } else { t.dim }, ONE | DT_RIGHT);
            } else if let Some(f) = item.fill {
                // a slider: the value on the right, a bar with a round white knob before it
                let vw = sc(96);
                draw(dc, &item.value, rect(rr - vw - sc(40), r.top, rr, r.bottom), sc(17), 600, if item.selected { t.text } else { t.label }, ONE | DT_RIGHT);
                let tw = sc(190);
                let tr = rect(rr - vw - sc(18) - tw, mid - sc(3), rr - vw - sc(18), mid + sc(3));
                hits.push((rect(tr.left - sc(10), r.top, tr.right + sc(10), r.bottom), Hit::Bar(item.item, tr.left, tr.right)));
                round(dc, tr, sc(3), t.track);
                let fx = tr.left + ((tr.right - tr.left) as f32 * f.clamp(0.0, 1.0)) as i32;
                if fx > tr.left {
                    round(dc, rect(tr.left, tr.top, fx.max(tr.left + sc(6)), tr.bottom), sc(3), if item.selected { acc } else { mix(acc, t.track, 0.5) });
                }
                let kr = if item.selected { sc(9) } else { sc(7) };
                round(dc, rect(fx - kr, mid - kr, fx + kr, mid + kr), kr, if item.selected { t.text } else { t.dim });
            } else {
                // a choice: its value in a chip, arrows when selected
                let text = if item.selected { format!("<  {}  >", item.value) } else { item.value.clone() };
                let cw = (measure(dc, &text, sc(15), 600) + sc(28)).min((right - left) / 2);
                let cr = rect(rr - cw, r.top + sc(6), rr, r.bottom - sc(6));
                round(dc, cr, sc(9), if item.selected { acc } else { t.raised });
                draw(dc, &text, cr, sc(15), 600, t.text, ONE | DT_CENTER | DT_END_ELLIPSIS);
            }
            y += row;
        }
        if v.more_above {
            more(dc, "more above", card_top - sc(9));
        }
        if v.more_below {
            more(dc, "more below", card_bottom - sc(9));
        }
        // help for the selected row (room for six lines; smaller type if it would still not fit)
        let mut y = card_bottom + sc(14);
        let help_box = rect(left + sc(4), y, right, y + sc(124));
        let help_px = {
            let mut calc = help_box;
            let wv = wide(&v.help);
            SelectObject(dc, font(sc(16), 400) as _);
            DrawTextW(dc, wv.as_ptr(), (wv.len() - 1) as i32, &mut calc, DT_WORDBREAK | DT_LEFT | DT_CALCRECT | DT_NOPREFIX);
            if calc.bottom > help_box.bottom { 14 } else { 16 }
        };
        draw(dc, &v.help, help_box, sc(help_px), 400, t.dim, DT_WORDBREAK | DT_LEFT);
        y += sc(130);
        // the force now: a bar from the middle, red when at full scale (clipping)
        draw(dc, "FORCE", rect(left + sc(4), y, left + sc(70), y + sc(16)), sc(12), 800, t.dim, ONE | DT_LEFT);
        let f = f32::from_bits(FORCE.load(Relaxed)).clamp(-1.0, 1.0);
        let fb = rect(left + sc(70), y + sc(3), right, y + sc(13));
        round(dc, fb, sc(5), t.track);
        let fm = (fb.left + fb.right) / 2;
        let end = fm + (f * ((fb.right - fb.left) / 2) as f32) as i32;
        let (a, b) = if end < fm { (end, fm) } else { (fm, end) };
        if b > a {
            round(dc, rect(a, fb.top, b, fb.bottom), sc(5), if f.abs() > 0.98 { t.warn } else { acc });
        }
        fill(dc, rect(fm - sc(1), fb.top - sc(4), fm + sc(1).max(1), fb.bottom + sc(4)), t.text);
        y += sc(28);
        draw(dc, "F5 or View + Start: close     up / down: move     left / right: change     A: switch     mouse: click, drag, wheel", rect(left + sc(4), y, right, y + sc(24)), sc(14), 500, t.dim, ONE | DT_LEFT);
        if let Ok(mut hs) = HITS.lock() {
            *hs = hits;
        }
    }
}

unsafe fn paint(hwnd: HWND) {
    // SAFETY: a paint cycle of our own window, drawn into a bitmap of ours first.
    unsafe {
        let mut ps: PAINTSTRUCT = std::mem::zeroed();
        let screen = BeginPaint(hwnd, &mut ps);
        let mut r: RECT = std::mem::zeroed();
        GetClientRect(hwnd, &mut r);
        let (w, h) = (r.right.max(1), r.bottom.max(1));
        SCALE.store((if hwnd as isize == BANNER.load(Relaxed) { &SCALE_BANNER } else { &SCALE_MAIN }).load(Relaxed), Relaxed);
        let dc = CreateCompatibleDC(screen);
        let bmp = CreateCompatibleBitmap(screen, w, h);
        let old = SelectObject(dc, bmp as _);
        SetBkMode(dc, 1); // TRANSPARENT
        fill(dc, rect(0, 0, w, h), KEY);
        if hwnd as isize == BANNER.load(Relaxed) {
            paint_banner(dc, w, h);
        } else if let Some(v) = menu_view() {
            paint_menu(dc, w, h, &v);
        } else if let Some(g) = gauge() {
            paint_gauge(dc, 0, w, &g);
        }
        BitBlt(screen, 0, 0, w, h, dc, 0, 0, SRCCOPY);
        SelectObject(dc, old);
        DeleteObject(bmp as _);
        DeleteDC(dc);
        EndPaint(hwnd, &ps);
    }
}

unsafe extern "system" fn find_game(hwnd: HWND, best: LPARAM) -> i32 {
    let mut pid = 0u32;
    // SAFETY: plain window queries.
    unsafe {
        GetWindowThreadProcessId(hwnd, &mut pid);
        if pid != GetCurrentProcessId() || hwnd as isize == OUR.load(Relaxed) || hwnd as isize == BANNER.load(Relaxed) || IsWindowVisible(hwnd) == 0 {
            return 1;
        }
        let mut r: RECT = std::mem::zeroed();
        GetClientRect(hwnd, &mut r);
        let area = i64::from(r.right - r.left) * i64::from(r.bottom - r.top);
        let best = &mut *(best as *mut (isize, i64));
        if area > best.1 {
            *best = (hwnd as isize, area);
        }
    }
    1
}

unsafe extern "system" fn proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_TIMER => {
            // SAFETY: our window.
            unsafe { place(hwnd) };
            0
        }
        WM_ERASEBKGND => 1,
        // The menu takes the mouse (0.24.1): never the focus, the arrow cursor over it, clicks and the wheel.
        WM_MOUSEACTIVATE => MA_NOACTIVATE as LRESULT,
        WM_SETCURSOR if menu_view().is_some() => {
            // SAFETY: a system cursor.
            unsafe { SetCursor(LoadCursorW(std::ptr::null_mut(), IDC_ARROW)) };
            1
        }
        WM_LBUTTONDOWN => {
            mouse_at((lp & 0xFFFF) as i16 as i32, ((lp >> 16) & 0xFFFF) as i16 as i32, true);
            // SAFETY: our window.
            unsafe { SetCapture(hwnd) };
            0
        }
        WM_MOUSEMOVE => {
            if wp & 1 != 0 && DRAG.lock().is_ok_and(|d| d.is_some()) {
                mouse_at((lp & 0xFFFF) as i16 as i32, ((lp >> 16) & 0xFFFF) as i16 as i32, false);
            }
            0
        }
        WM_LBUTTONUP => {
            if let Ok(mut d) = DRAG.lock() {
                *d = None;
            }
            // SAFETY: our capture.
            unsafe { ReleaseCapture() };
            0
        }
        WM_MOUSEWHEEL => {
            let delta = ((wp >> 16) & 0xFFFF) as i16 as i32;
            push_click(Click::Scroll(if delta < 0 { 1 } else { -1 }));
            0
        }
        WM_PAINT => {
            // SAFETY: our window.
            unsafe { paint(hwnd) };
            0
        }
        // SAFETY: default handling.
        _ => unsafe { DefWindowProcW(hwnd, msg, wp, lp) },
    }
}

/// Runs the overlay's window on the calling thread (call from a thread of its own; it never returns).
pub fn run() {
    // SAFETY: plain window creation on this thread, which then pumps its messages.
    unsafe {
        let inst = GetModuleHandleW(std::ptr::null());
        let class = wide("wheel_gearbox_overlay");
        let wc = WNDCLASSW { lpfnWndProc: Some(proc), hInstance: inst, lpszClassName: class.as_ptr(), ..std::mem::zeroed() };
        RegisterClassW(&wc);
        let title = wide("");
        let make = || {
            CreateWindowExW(
                WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
                class.as_ptr(),
                title.as_ptr(),
                WS_POPUP,
                0,
                0,
                GW,
                GH,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                inst,
                std::ptr::null(),
            )
        };
        let banner = make();
        let hwnd = make();
        if hwnd.is_null() || banner.is_null() {
            super::log::line("overlay: could not create its windows");
            return;
        }
        OUR.store(hwnd as isize, Relaxed);
        BANNER.store(banner as isize, Relaxed);
        // The key colour is see-through; the panels are slightly see-through too.
        SetLayeredWindowAttributes(hwnd, KEY, 236, LWA_COLORKEY | LWA_ALPHA);
        SetLayeredWindowAttributes(banner, KEY, 240, LWA_COLORKEY | LWA_ALPHA);
        SetTimer(banner, 2, 50, None);
        SetTimer(hwnd, 1, 50, None);
        let mut last_find = 0u64;
        let mut msg: MSG = std::mem::zeroed();
        while GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) > 0 {
            let now = tick::now_ms();
            if now.saturating_sub(last_find) > 2000 {
                last_find = now;
                let mut best: (isize, i64) = (0, 0);
                EnumWindows(Some(find_game), &mut best as *mut (isize, i64) as LPARAM);
                if best.0 != 0 {
                    GAME.store(best.0, Relaxed);
                }
            }
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn rpm_reads_with_thousands_separators() {
        assert_eq!(super::group(4250), "4,250");
        assert_eq!(super::group(850), "850");
        assert_eq!(super::group(12000), "12,000");
    }
}
