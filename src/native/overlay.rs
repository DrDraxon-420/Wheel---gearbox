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
    BeginPaint, BitBlt, ClientToScreen, CreateCompatibleBitmap, CreateCompatibleDC, CreateFontW, CreateRoundRectRgn, CreateSolidBrush,
    DeleteDC, DeleteObject, DrawTextW, EndPaint, FillRect, FillRgn, GetDC, GetTextExtentPoint32W, InvalidateRect, ReleaseDC,
    SelectObject, SetBkMode, SetTextColor, DT_CENTER, DT_CALCRECT, DT_END_ELLIPSIS, DT_LEFT, DT_NOPREFIX, DT_RIGHT, DT_SINGLELINE, DT_VCENTER,
    DT_WORDBREAK, HDC, HFONT, PAINTSTRUCT, SRCCOPY,
};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::Threading::GetCurrentProcessId;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DispatchMessageW, EnumWindows, GetClientRect, GetForegroundWindow, GetMessageW,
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

const THEMES: [Theme; 5] = [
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
];

/// The menu and gauge theme (index into [`THEMES`]).
pub static THEME: AtomicU32 = AtomicU32::new(0);

fn th() -> &'static Theme {
    &THEMES[(THEME.load(Relaxed) as usize).min(THEMES.len() - 1)]
}

// Unscaled sizes (1080p).
const GW: i32 = 330;
const GH: i32 = 128;
const MW: i32 = 780;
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
        gear: if !g.driving {
            "-".into()
        } else if g.gear == 0 {
            "R".into()
        } else {
            g.gear.to_string()
        },
        manual: g.manual,
        clutch: g.clutch,
        known: g.driving,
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
    112 + ROW * crate::tune::VISIBLE as i32 + 172
}

/// The banner's lines: the status, then a message (or the pad-steering reminder). (text, is status, is warning)
fn banner_lines(g: Option<&Gauge>) -> Vec<(String, bool, bool)> {
    let mut out = Vec::new();
    if let Some(st) = current_status() {
        out.push((st, true, false));
    }
    match current_message() {
        Some(m) => out.push((m, false, false)),
        None => {
            if g.is_some_and(|g| g.pad) {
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

unsafe fn paint_menu(dc: HDC, w: i32, h: i32, v: &View) {
    // SAFETY: a valid device context.
    unsafe {
        round(dc, rect(0, 0, w, h), sc(18), th().panel);
        let pad = sc(MARGIN);
        // header
        draw(dc, "WHEEL + GEARBOX", rect(pad, sc(14), w - pad, sc(40)), sc(15), 800, th().accent, ONE | DT_LEFT);
        let lock = f32::from_bits(LOCK_DEG.load(Relaxed));
        let info = if lock > 0.0 { format!("car steering lock {lock:.1} deg") } else { "car steering lock unknown".to_string() };
        draw(dc, &info, rect(pad, sc(14), w - pad, sc(40)), sc(15), 500, th().dim, ONE | DT_RIGHT);
        sunset(dc, rect(pad, sc(40), w - pad, sc(40) + sc(2).max(2)));
        // page tabs
        let mut x = pad;
        let (ty, tb) = (sc(48), sc(84));
        for (i, name) in v.pages.iter().enumerate() {
            let tw = measure(dc, name, sc(17), 600) + sc(28);
            let r = rect(x, ty, x + tw, tb);
            if i == v.page {
                if v.on_tabs {
                    round(dc, rect(r.left - sc(3), r.top - sc(3), r.right + sc(3), r.bottom + sc(3)), sc(13), th().text);
                }
                round(dc, r, sc(11), th().accent);
                draw(dc, name, r, sc(17), 700, th().dark, ONE | DT_CENTER);
            } else {
                round(dc, r, sc(11), th().raised);
                draw(dc, name, r, sc(17), 600, th().dim, ONE | DT_CENTER);
            }
            x += tw + sc(8);
        }
        // rows (a window of the page: arrows say when there is more above or below)
        let mut y = sc(100);
        let row = sc(ROW);
        let more = |dc: HDC, text: &str, top: i32| {
            let tw = measure(dc, text, sc(13), 700) + sc(20);
            let r = rect(w - pad - tw, top, w - pad, top + sc(18));
            round(dc, r, sc(9), th().raised);
            draw(dc, text, r, sc(13), 700, th().text, ONE | DT_CENTER);
        };
        if v.more_above {
            more(dc, "more above", sc(88));
        }
        for item in &v.rows {
            let r = rect(pad - sc(10), y, w - pad + sc(10), y + row - sc(4));
            if item.header {
                // a section title: small caps in the accent colour, with a hairline
                draw(dc, &item.label.to_uppercase(), rect(pad, r.top + sc(8), w - pad, r.bottom), sc(13), 800, th().accent, ONE | DT_LEFT);
                let tw = measure(dc, &item.label.to_uppercase(), sc(13), 800);
                fill(dc, rect(pad + tw + sc(12), (r.top + r.bottom) / 2 + sc(4), w - pad, (r.top + r.bottom) / 2 + sc(4) + sc(1).max(1)), th().track);
                y += row;
                continue;
            }
            if item.selected {
                round(dc, r, sc(9), th().raised);
                round(dc, rect(r.left, r.top + sc(7), r.left + sc(4), r.bottom - sc(7)), sc(2), th().accent);
            }
            let label_color = if item.info { th().dim } else if item.selected { th().text } else { th().label };
            draw(dc, &item.label, rect(pad + sc(6), r.top, w * 3 / 5, r.bottom), sc(19), if item.selected { 600 } else { 400 }, label_color, ONE | DT_LEFT | DT_END_ELLIPSIS);
            let right = w - pad;
            if item.action {
                // a button
                let bw = sc(86);
                let br = rect(right - bw, r.top + sc(5), right, r.bottom - sc(5));
                round(dc, br, sc(8), if item.selected { th().accent } else { th().track });
                draw(dc, if item.selected { "A: start" } else { "start" }, br, sc(15), 700, if item.selected { th().dark } else { th().text }, ONE | DT_CENTER);
            } else if item.info {
                draw(dc, &item.value, rect(w / 2, r.top, right, r.bottom), sc(16), 500, if item.value == "connected" { th().on } else { th().dim }, ONE | DT_RIGHT);
            } else if let Some(on) = item.switch {
                let pw = sc(46);
                let ph = sc(24);
                let pr = rect(right - pw, (r.top + r.bottom - ph) / 2, right, (r.top + r.bottom + ph) / 2);
                round(dc, pr, ph / 2, if on { th().on } else { th().track });
                let k = ph - sc(6);
                let kx = if on { pr.right - sc(3) - k } else { pr.left + sc(3) };
                round(dc, rect(kx, pr.top + sc(3), kx + k, pr.top + sc(3) + k), k / 2, if on { th().text } else { th().dim });
                draw(dc, &item.value, rect(w / 2, r.top, pr.left - sc(12), r.bottom), sc(17), 600, if on { th().text } else { th().dim }, ONE | DT_RIGHT);
            } else {
                let vw = sc(92);
                let value_color = if item.selected { th().accent } else { th().text };
                let value = if item.selected && item.fill.is_none() { format!("<  {}  >", item.value) } else { item.value.clone() };
                draw(dc, &value, rect(right - vw - sc(60), r.top, right, r.bottom), sc(19), 600, value_color, ONE | DT_RIGHT);
                if let Some(f) = item.fill {
                    let tw = sc(200);
                    let tr = rect(right - vw - sc(16) - tw, (r.top + r.bottom) / 2 - sc(3), right - vw - sc(16), (r.top + r.bottom) / 2 + sc(3));
                    round(dc, tr, sc(3), th().track);
                    let fx = tr.left + ((tr.right - tr.left) as f32 * f) as i32;
                    if fx > tr.left {
                        round(dc, rect(tr.left, tr.top, fx.max(tr.left + sc(6)), tr.bottom), sc(3), if item.selected { th().accent } else { th().dim });
                    }
                    let kr = sc(7);
                    round(dc, rect(fx - kr, (tr.top + tr.bottom) / 2 - kr, fx + kr, (tr.top + tr.bottom) / 2 + kr), kr, if item.selected { th().text } else { th().dim });
                }
            }
            y += row;
        }
        if v.more_below {
            more(dc, "more below", y - sc(2));
        }
        y += sc(14);
        // help for the selected row
        y += sc(6);
        fill(dc, rect(pad, y, w - pad, y + sc(1).max(1)), th().track);
        draw(dc, &v.help, rect(pad, y + sc(10), w - pad, y + sc(76)), sc(17), 400, th().dim, DT_WORDBREAK | DT_LEFT);
        y += sc(82);
        // the force now: a bar from the middle, red when at full scale (clipping)
        draw(dc, "force", rect(pad, y, pad + sc(60), y + sc(16)), sc(14), 600, th().dim, ONE | DT_LEFT);
        let f = f32::from_bits(FORCE.load(Relaxed)).clamp(-1.0, 1.0);
        let bar = rect(pad + sc(60), y + sc(3), w - pad, y + sc(13));
        round(dc, bar, sc(5), th().track);
        let mid = (bar.left + bar.right) / 2;
        let end = mid + (f * ((bar.right - bar.left) / 2) as f32) as i32;
        let (a, b) = if end < mid { (end, mid) } else { (mid, end) };
        if b > a {
            round(dc, rect(a, bar.top, b, bar.bottom), sc(5), if f.abs() > 0.98 { th().warn } else { th().on });
        }
        fill(dc, rect(mid - sc(1), bar.top - sc(4), mid + sc(1).max(1), bar.bottom + sc(4)), th().text);
        y += sc(30);
        // keys
        draw(dc, "F5 or View + Start: close     up / down: move     left / right: change     A: switch", rect(pad, y, w - pad, y + sc(24)), sc(15), 500, th().dim, ONE | DT_LEFT);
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
