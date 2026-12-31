//! What the mod draws over the game: a gauge (gear, speed, rpm, rev lights), short messages, and the tuning menu.
//!
//! GTA VI's scripts have no drawing natives (GTA V's DRAW_TEXT and DRAW_RECT are gone), so this is a see-through,
//! click-through window of our own kept over the game's window, painted 20 times a second with plain GDI into an
//! off-screen bitmap (no flicker). The new dashboards (`crate::dash`) have a window of their own with real see-through
//! edges and glow, 30 times a second. Everything sits on solid rounded panels, scaled with the game window's height
//! (1080p is 1:1). It only shows while the game window is in front. "Show the gauge" in the menu hides the gauge.

use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicU32, AtomicU64, Ordering::Relaxed};
use std::sync::Mutex;

use windows_sys::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, POINT, RECT, SIZE, WPARAM};
use windows_sys::Win32::Graphics::Gdi::{
    AC_SRC_ALPHA, AC_SRC_OVER, BITMAPINFO, BITMAPINFOHEADER, BLENDFUNCTION, CreateDIBSection, DIB_RGB_COLORS,
    BeginPaint, BitBlt, ClientToScreen, CreateCompatibleBitmap, CreateCompatibleDC, CreateFontW, CreatePolygonRgn, CreateRoundRectRgn, CreateSolidBrush, GdiFlush, HBITMAP, HGDIOBJ,
    DeleteDC, DeleteObject, DrawTextW, EndPaint, FillRect, FillRgn, GetDC, GetTextExtentPoint32W, InvalidateRect, ReleaseDC, ScreenToClient,
    SelectObject, SetBkMode, SetTextColor, DT_CENTER, DT_CALCRECT, DT_END_ELLIPSIS, DT_LEFT, DT_NOPREFIX, DT_RIGHT, DT_SINGLELINE, DT_VCENTER,
    DT_WORDBREAK, HDC, HFONT, PAINTSTRUCT, SRCCOPY,
};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{ReleaseCapture, SetCapture};
use windows_sys::Win32::System::Threading::GetCurrentProcessId;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, GetWindowLongPtrW, LoadCursorW, SetCursor, SetWindowLongPtrW, GWL_EXSTYLE, GetCursorPos, GetWindowRect, IDC_ARROW, IDC_SIZEALL, MA_NOACTIVATE,
    WM_LBUTTONDOWN, WM_LBUTTONUP, WM_RBUTTONDOWN, WM_MOUSEACTIVATE, WM_MOUSEMOVE, WM_MOUSEWHEEL, WM_SETCURSOR, DispatchMessageW, EnumWindows, GetClientRect, GetForegroundWindow, GetMessageW,
    GetWindowThreadProcessId, IsWindowVisible, RegisterClassW, SetLayeredWindowAttributes, SetTimer, SetWindowPos, ShowWindow,
    TranslateMessage, HWND_TOPMOST, LWA_ALPHA, LWA_COLORKEY, MSG, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_SHOWWINDOW, SW_HIDE, ULW_ALPHA, UpdateLayeredWindow, WM_ERASEBKGND, WM_PAINT,
    WM_TIMER, WNDCLASSW, WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_EX_TRANSPARENT, WS_POPUP,
};

use super::{gearbox, log, tick, tyre_heat as heat};
use crate::dash;
use crate::gauge_place;
use crate::theme::{rgb, Theme, THEMES};
use crate::tune::View;

pub static SHOW_GAUGE: AtomicBool = AtomicBool::new(true);
/// A wheel is set up and connected (else the "pad steering" reminder makes no sense: controller players).
pub static WHEEL: AtomicBool = AtomicBool::new(false);
pub static KMH: AtomicBool = AtomicBool::new(false);
/// The force meter under the gauge, and what it shows (f32 bits: force, the marks left and right; then 1 at the limit).
pub static SHOW_METER: AtomicBool = AtomicBool::new(false);
static METER: [AtomicU32; 4] = [const { AtomicU32::new(0) }; 4];
static MESSAGE: Mutex<(String, u64)> = Mutex::new((String::new(), 0));
/// A line that stays up until cleared (the hunter's step and what to do), over the messages.
static STATUS: Mutex<Option<String>> = Mutex::new(None);
static OUR: AtomicIsize = AtomicIsize::new(0);
/// The banner's window: top centre, for the status line and messages (away from the gauge, wrapped, never cut off).
static BANNER: AtomicIsize = AtomicIsize::new(0);
/// The new dashboards' window.
static DASH: AtomicIsize = AtomicIsize::new(0);
/// The plain gauges' window.
static GAUGE: AtomicIsize = AtomicIsize::new(0);
/// When the game (any window of this process) was last in front (ms): the overlay hides only after a moment
/// without it, so a focus blip does not make it flicker.
static FRONT_SEEN: AtomicU64 = AtomicU64::new(0);
static GAME: AtomicIsize = AtomicIsize::new(0);
/// The scale the window was last laid out at (f32 bits), so painting matches placing.
static SCALE: AtomicU32 = AtomicU32::new(0x3F80_0000);
/// The scale each window was last laid out at (the gauge has its own size setting); `SCALE` is set from the right
/// one before a window is placed or painted (all windows run on the overlay's one thread).
static SCALE_BANNER: AtomicU32 = AtomicU32::new(0x3F80_0000);
static SCALE_MAIN: AtomicU32 = AtomicU32::new(0x3F80_0000);
static SCALE_GAUGE: AtomicU32 = AtomicU32::new(0x3F80_0000);
/// Where the gauge sits (0 bottom right, 1 bottom centre, 2 bottom left, 3 top right, 4 top left) and its size
/// (percent).
pub static GAUGE_POS: AtomicU32 = AtomicU32::new(0);
pub static GAUGE_SIZE: AtomicU32 = AtomicU32::new(100);
/// Anywhere: how far across and down, tenths of a percent, and the grid the mouse pulls it along (`gauge_place`).
pub static GAUGE_AT: [AtomicU32; 2] = [AtomicU32::new(980), AtomicU32::new(970)];
pub static GAUGE_GRID: AtomicU32 = AtomicU32::new(0);
/// The gauge being pulled with the mouse: where on it the button went down.
static PULLED: Mutex<Option<[i32; 2]>> = Mutex::new(None);
/// The gauge's style, in the order of `tune::GAUGE_STYLES`: the plain ones, then the dashboards from `dash::FIRST`.
pub static GAUGE_STYLE: AtomicU32 = AtomicU32::new(0);
pub static DASH_COLOURS: AtomicU32 = AtomicU32::new(0);
/// Cruise holds the speed (for the dashboards).
pub static CRUISING: AtomicBool = AtomicBool::new(false);

pub fn set_meter(m: crate::meter::Shown) {
    for (cell, v) in METER.iter().zip([m.force.to_bits(), m.most[0].to_bits(), m.most[1].to_bits(), u32::from(m.limit)]) {
        cell.store(v, Relaxed);
    }
}

/// None: switched off, or no wheel to push.
fn meter() -> Option<crate::meter::Shown> {
    let at = |i: usize| f32::from_bits(METER[i].load(Relaxed));
    (SHOW_METER.load(Relaxed) && WHEEL.load(Relaxed)).then(|| crate::meter::Shown { force: at(0), most: [at(1), at(2)], limit: METER[3].load(Relaxed) != 0 })
}

/// The same while a gauge is chosen in the menu without a car.
fn demo_meter(secs: f32) -> Option<crate::meter::Shown> {
    SHOW_METER.load(Relaxed).then(|| dash::demo_force(secs))
}

fn is_dash() -> bool {
    GAUGE_STYLE.load(Relaxed) >= dash::FIRST
}

/// The gauge's size for its style, unscaled, without the force meter under it.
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

/// The see-through colour (nothing else uses it).
const KEY: COLORREF = rgb(1, 0, 1);
/// The menu and gauge theme (index into [`THEMES`]).
pub static THEME: AtomicU32 = AtomicU32::new(0);

fn th() -> &'static Theme {
    &THEMES[(THEME.load(Relaxed) as usize).min(THEMES.len() - 1)]
}

// Unscaled sizes (1080p).
const GW: i32 = 330;
const GH: i32 = 128;
const MW: i32 = 1160;
const ROW: i32 = 38;
const MARGIN: i32 = 28;

/// Shows `text` over the game for `seconds`.
pub fn message(text: impl Into<String>, seconds: f32) {
    if let Ok(mut m) = MESSAGE.lock() {
        *m = (text.into(), tick::now_ms() + (seconds.clamp(0.5, 30.0) * 1000.0) as u64);
    }
}

/// A line of its own for something that keeps changing (the drift score, the partner), under the status and over the
/// messages, gone when it is not renewed for `seconds`: gear and setting messages still show beside it.
pub fn live(slot: Live, text: impl Into<String>, seconds: f32) {
    if let Ok(mut l) = LIVE.lock() {
        l[slot as usize] = (text.into(), tick::now_ms() + (seconds.clamp(0.1, 30.0) * 1000.0) as u64);
    }
}
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Live {
    Score = 0,
    Partner = 1,
}
static LIVE: Mutex<[(String, u64); 2]> = Mutex::new([(String::new(), 0), (String::new(), 0)]);

fn live_lines() -> Vec<String> {
    let now = tick::now_ms();
    LIVE.lock().map(|l| l.iter().filter(|x| x.1 > now).map(|x| x.0.clone()).collect()).unwrap_or_default()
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

/// What a plain gauge shows: the drive, or outside a car a made-up one while you choose it in the menu.
fn shown_gauge() -> Option<Gauge> {
    gauge().or_else(|| {
        if !SHOW_GAUGE.load(Relaxed) || !choosing() {
            return None;
        }
        let secs = (tick::now_ms() % 3_600_000) as f32 / 1000.0;
        let d = dash::Data::demo(secs);
        let kmh = KMH.load(Relaxed);
        Some(Gauge {
            gear: d.gear,
            manual: d.manual,
            clutch: d.clutch,
            known: true,
            rpm: d.rpm,
            revs: d.revs,
            refused: false,
            speed: d.mps * if kmh { 3.6 } else { 2.237 },
            unit: if kmh { "km/h" } else { "mph" },
            pad: false,
            tyres: d.tyres,
            heat: heat::ENABLED.load(Relaxed).then(|| dash::demo_heat(secs)),
            bulletproof: false,
            locked: Default::default(),
            force: demo_meter(secs),
        })
    })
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
    tyres: [crate::extras::Tyre; 4],
    heat: Option<[crate::tyre_heat::Tyre; 4]>,
    bulletproof: bool,
    locked: crate::locked::Light,
    force: Option<crate::meter::Shown>,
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
        tyres: super::carfx::tyres(),
        heat: heat::tyres(),
        bulletproof: heat::bulletproof(),
        locked: super::carmap::locked(),
        force: meter(),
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
/// When the gauge last turned to pad steering (the reminder shows for a few seconds, not the whole time).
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
    out.extend(live_lines().into_iter().map(|l| (l, false, false)));
    match current_message() {
        Some(m) => out.push((m, false, false)),
        None => {
            if pad_reminder {
                out.push(("pad steering - Direct inputs in the menu for the wheel".to_string(), false, true));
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

/// Where a gauge this big sits in the game's window (`s` the scale).
fn gauge_corner(r: &RECT, w: i32, h: i32, s: f32) -> POINT {
    let share = [0, 1].map(|i: usize| GAUGE_AT[i].load(Relaxed));
    // at the top, below the banner's place
    let [x, y] = gauge_place::corner(GAUGE_POS.load(Relaxed), share, [r.right, r.bottom], [w, h], [28.0, 160.0].map(|v| (v * s) as i32));
    POINT { x, y }
}

/// The menu is open on the page with the gauge's settings: the gauge shows, and the mouse can pull it.
fn choosing() -> bool {
    MENU.lock().is_ok_and(|m| m.as_ref().is_some_and(|m| m.page == crate::tune::DISPLAY_PAGE))
}

fn is_gauge(hwnd: HWND) -> bool {
    let h = hwnd as isize;
    h != 0 && (h == GAUGE.load(Relaxed) || h == DASH.load(Relaxed))
}

/// Only a window the mouse has business with takes it; the others let it through to the game.
unsafe fn take_mouse(hwnd: HWND, takes: bool) {
    // SAFETY: our window.
    unsafe {
        let ex = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
        let want = if takes { ex & !(WS_EX_TRANSPARENT as isize) } else { ex | WS_EX_TRANSPARENT as isize };
        if want != ex {
            SetWindowLongPtrW(hwnd, GWL_EXSTYLE, want);
        }
    }
}

/// The mouse moved with the button down on the gauge: it follows at once, and the setting with it.
unsafe fn pull(hwnd: HWND) {
    let Some(grab) = PULLED.lock().ok().and_then(|p| *p) else { return };
    let game = GAME.load(Relaxed) as HWND;
    if game.is_null() || !choosing() {
        return;
    }
    // SAFETY: plain window calls on our window and the game's.
    unsafe {
        let (mut r, mut own, mut at): (RECT, RECT, POINT) = (std::mem::zeroed(), std::mem::zeroed(), std::mem::zeroed());
        GetClientRect(game, &mut r);
        GetWindowRect(hwnd, &mut own);
        if GetCursorPos(&mut at) == 0 || ScreenToClient(game, &mut at) == 0 {
            return;
        }
        // a click alone does not take it off its fixed place
        let mut from = POINT { x: own.left, y: own.top };
        ScreenToClient(game, &mut from);
        if GAUGE_POS.load(Relaxed) != gauge_place::ANYWHERE && (at.x - grab[0] - from.x).abs().max((at.y - grab[1] - from.y).abs()) < 5 {
            return;
        }
        let share = gauge_place::pulled([at.x - grab[0], at.y - grab[1]], [r.right, r.bottom], [own.right - own.left, own.bottom - own.top], GAUGE_GRID.load(Relaxed));
        let was = [0, 1].map(|i: usize| GAUGE_AT[i].swap(share[i], Relaxed));
        if GAUGE_POS.swap(gauge_place::ANYWHERE, Relaxed) != gauge_place::ANYWHERE || was != share {
            push_click(Click::Gauge(share));
        }
    }
}

unsafe fn place(hwnd: HWND) {
    let game = GAME.load(Relaxed) as HWND;
    let menu = menu_view();
    let g = shown_gauge();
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
        let is_plain = hwnd as isize == GAUGE.load(Relaxed);
        // the gauge has its own size
        let s = if is_plain { s * (GAUGE_SIZE.load(Relaxed).clamp(50, 200) as f32 / 100.0) } else { s };
        SCALE.store(s.to_bits(), Relaxed);
        (if is_banner { &SCALE_BANNER } else if is_plain { &SCALE_GAUGE } else { &SCALE_MAIN }).store(s.to_bits(), Relaxed);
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
        } else if is_plain {
            // under the menu only where you choose it
            if g.is_none() || is_dash() || (menu.is_some() && !choosing()) {
                hide(hwnd);
                return;
            }
            let (dw, dh) = gauge_dims();
            let under = if g.as_ref().is_some_and(|g| g.force.is_some()) { dash::METER as i32 } else { 0 };
            let (gw, gh) = (sc(dw), sc(dh + under));
            (gw, gh, gauge_corner(&r, gw, gh, s))
        } else {
            let Some(v) = &menu else {
                hide(hwnd);
                return;
            };
            let h = sc(menu_height(v.rows.len()));
            (sc(MW), h, POINT { x: sc(40), y: ((r.bottom - h) / 2).max(sc(10)) })
        };
        ClientToScreen(game, &mut corner);
        // Every time: topmost, shown, in place. A flag of our own could go stale when the game or Windows hides us
        // (alt-tab, a fullscreen switch), which left the gauge gone until something else changed.
        // The menu takes clicks, and the gauge while you place it; the banner lets them through to the game.
        if !is_banner {
            take_mouse(hwnd, !is_plain || choosing());
        }
        // The gauge you are placing stays in front of the menu.
        let front = (if is_dash() { &DASH } else { &GAUGE }).load(Relaxed) as HWND;
        let after = if !is_banner && !is_plain && choosing() && IsWindowVisible(front) != 0 { front } else { HWND_TOPMOST };
        SetWindowPos(hwnd, after, corner.x, corner.y, w.max(1), h.max(1), SWP_NOACTIVATE | SWP_SHOWWINDOW);
        InvalidateRect(hwnd, std::ptr::null(), 0);
    }
}

/// The force meter in the strip under a plain gauge.
unsafe fn plain_meter(dc: HDC, top: i32, w: i32, m: &crate::meter::Shown) {
    let (gw, gh) = gauge_dims();
    let (left, y) = (w - sc(gw), top + sc(gh + 3));
    let (mid, half) = (left + sc(gw / 2), sc(gw / 2 - 18));
    let x = |share: f32| mid + (share.clamp(-1.0, 1.0) * half as f32) as i32;
    let t = th();
    // SAFETY: a valid device context.
    unsafe {
        if m.limit {
            round(dc, rect(left + sc(8), y, left + sc(gw - 8), y + sc(12)), sc(6), t.warn);
        }
        round(dc, rect(left + sc(9), y + sc(1), left + sc(gw - 9), y + sc(11)), sc(5), t.panel);
        fill(dc, rect(x(-1.0), y + sc(5), x(1.0), y + sc(7)), t.track);
        let end = x(m.force);
        if end != mid {
            fill(dc, rect(end.min(mid), y + sc(4), end.max(mid), y + sc(8)), if m.limit { t.warn } else { t.accent });
        }
        for (most, side) in [(m.most[0], -1.0), (m.most[1], 1.0)] {
            if most > 0.02 {
                let at = x(side * most);
                fill(dc, rect(at - sc(1), y + sc(2), at + sc(1), y + sc(10)), if most >= crate::meter::FULL { t.warn } else { t.text });
            }
        }
        fill(dc, rect(mid - sc(1), y + sc(2), mid + sc(1), y + sc(10)), t.dim);
    }
}

unsafe fn paint_gauge(dc: HDC, top: i32, w: i32, g: &Gauge) {
    if let Some(m) = &g.force {
        // SAFETY: the caller's device context.
        unsafe { plain_meter(dc, top, w, m) };
    }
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
        under_speed(dc, g, r(120, 60, GW - 16, 80), (16, 13), DT_RIGHT);
        if g.known {
            let rpm = format!("{} rpm", group(g.rpm));
            draw(dc, &rpm, r(120, 80, GW - 16, 104), sc(19), 600, if g.refused { th().warn } else { th().text }, ONE | DT_RIGHT);
        }
        plain_tyres(dc, left, top, g, 126, 14, (124, 84));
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

/// The four tyres of a plain gauge, 26 by 50 at `x`, `y` (unscaled): grey, amber, red; a flat one is short. Only while they
/// heat up, are flat, or cannot burst: those have an edge of their own, and the word for it in `word`.
unsafe fn plain_tyres(dc: HDC, left: i32, top: i32, g: &Gauge, x: i32, y: i32, word: (i32, i32)) {
    let flat = g.tyres.iter().any(|t| *t != crate::extras::Tyre::Good);
    if g.heat.is_none() && !g.bulletproof && !flat {
        return;
    }
    let blink = tick::now_ms() % 700 < 350;
    for i in 0..4usize {
        let (tx, ty) = (x + (i as i32 % 2) * 16, y + (i as i32 / 2) * 27);
        let at = |l: i32, t: i32, r: i32, b: i32| rect(left + sc(tx + l), top + sc(ty + t), left + sc(tx + r), top + sc(ty + b));
        let t = g.heat.map_or_else(Default::default, |h| h[i]);
        let w = dash::warmth(t.heat) * 2.0;
        let warm = rgb(255, 184, 51); // dash::WARM
        let colour = if w < 1.0 { mix(th().dim, warm, w) } else { mix(warm, th().warn, w - 1.0) };
        let dim = |c: COLORREF| if blink { mix(c, th().panel, 0.6) } else { c };
        // SAFETY: a valid device context.
        unsafe {
            if g.bulletproof {
                round(dc, at(-2, -2, 12, 25), sc(4), th().text);
                round(dc, at(-1, -1, 11, 24), sc(4), th().panel);
            }
            match g.tyres[i] {
                crate::extras::Tyre::Good => round(dc, at(0, 0, 10, 23), sc(4), if t.pressure > dash::SOON { dim(colour) } else { colour }),
                crate::extras::Tyre::Flat => round(dc, at(-1, 9, 11, 23), sc(4), dim(th().warn)),
                crate::extras::Tyre::Rim => {
                    round(dc, at(1, 4, 9, 20), sc(3), dim(th().warn));
                    round(dc, at(3, 7, 7, 17), sc(2), th().panel);
                }
            }
        }
    }
    if g.bulletproof {
        let r = rect(left + sc(word.0), top + sc(word.1), left + sc(word.0 + 110), top + sc(word.1 + 16));
        // SAFETY: as above.
        unsafe { draw(dc, "BULLETPROOF", r, sc(11), 700, th().text, ONE | DT_LEFT) };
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
        under_speed(dc, g, r(88, 54, gw - 12, 72), (14, 12), DT_RIGHT);
        plain_tyres(dc, left, top, g, 94, 10, (90, 64));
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
        plain_tyres(dc, left, top, g, 9, 12, (10, 72));
        under_speed(dc, g, r(8, 68, gw - 12, 88), (15, 12), if g.bulletproof { DT_RIGHT } else { DT_CENTER });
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
        // the tyres take the start of the rev lights
        let tyres = g.heat.is_some() || g.bulletproof || g.tyres.iter().any(|t| *t != crate::extras::Tyre::Good);
        plain_tyres(dc, left, top, g, 62, 3, (100, 37));
        rev_lights(dc, left, top, g, if tyres { 98 } else { 62 }, gw - 98, 22, 12, 20);
        draw(dc, &format!("{:.0}", g.speed), r(gw - 94, 2, gw - 10, 40), sc(30), 700, th().text, ONE | DT_RIGHT);
        under_speed(dc, g, r(gw - 94, 36, gw - 10, 52), (12, 10), DT_RIGHT);
    }
}

/// Under a plain gauge's speed: its unit, or in red that wheels stand still under the handbrake. `px`: the size of each.
unsafe fn under_speed(dc: HDC, g: &Gauge, r: RECT, px: (i32, i32), side: u32) {
    // SAFETY: a valid device context.
    unsafe {
        match g.locked.word() {
            Some(word) => draw(dc, word, r, sc(px.1), 700, th().warn, ONE | side),
            None => draw(dc, g.unit, r, sc(px.0), 600, th().dim, ONE | side),
        }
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

/// What a click on the menu hit.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Click {
    Page(usize),
    /// A row's item, and where on its slider bar (0..1) if the bar was hit.
    Row(usize, Option<f32>),
    /// The mouse wheel: rows down (positive) or up.
    Scroll(i32),
    /// The right button on a control: take its button away.
    Clear(usize),
    /// The Skip and Stop buttons while something is being set up.
    Skip,
    Stop,
    /// The gauge pulled there (`gauge_place`'s shares).
    Gauge([u32; 2]),
}

#[derive(Clone, Copy)]
enum Hit {
    Page(usize),
    Row(usize),
    Bar(usize, i32, i32),
    Skip,
    Stop,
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
        Some(Hit::Skip) => push_click(Click::Skip),
        Some(Hit::Stop) => push_click(Click::Stop),
        Some(Hit::Bar(i, l, r)) => {
            if let Ok(mut d) = DRAG.lock() {
                *d = Some((i, l, r));
            }
            push_click(Click::Row(i, Some(frac(l, r))));
        }
        None => {}
    }
}

fn clear_at(x: i32, y: i32) {
    let hits = HITS.lock().map(|h| h.clone()).unwrap_or_default();
    if let Some((_, Hit::Row(i))) = hits.iter().find(|(r, h)| matches!(h, Hit::Row(_)) && x >= r.left && x < r.right && y >= r.top && y < r.bottom) {
        push_click(Click::Clear(*i));
    }
}

/// A menu page's accent in the theme now.
fn page_accent(page: usize) -> COLORREF {
    crate::theme::page_accent(THEME.load(Relaxed) as usize, page)
}

/// Text on an accent: dark on the light ones (yellow, lime), where white cannot be read.
fn on_accent(acc: COLORREF) -> COLORREF {
    let ch = |s: u32| ((acc >> s) & 0xFF) as f32;
    if ch(0) * 0.30 + ch(8) * 0.59 + ch(16) * 0.11 > 165.0 { th().dark } else { th().text }
}

/// A switch's knob on its accent: white, but dark on a nearly white one (Candy cane), where white cannot be seen.
fn knob_on(acc: COLORREF) -> COLORREF {
    let ch = |s: u32| ((acc >> s) & 0xFF) as f32;
    if ch(0) * 0.30 + ch(8) * 0.59 + ch(16) * 0.11 > 215.0 { th().dark } else { th().text }
}

/// The sidebar's width, unscaled (the pages run down the left, so they never run off the edge).
const SIDEBAR: i32 = 250;

/// The menu (after the "Blade" interface concept): the pages in a sidebar under a slanted brand block, a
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
        polygon(dc, &[(sc(16), sc(16)), (sb - sc(16), sc(16)), (sb - sc(16), sc(46)), (sc(16), sc(94))], page_accent(0));
        draw(dc, "WHEEL +", rect(sc(28), sc(18), sb - sc(16), sc(54)), sc(30), 900, t.text, ONE | DT_LEFT);
        draw(dc, "GEARBOX", rect(sc(28), sc(54), sb - sc(16), sc(92)), sc(30), 900, t.text, ONE | DT_LEFT);
        draw(dc, concat!("v", env!("CARGO_PKG_VERSION")), rect(sc(28), sc(98), sb - sc(16), sc(118)), sc(13), 600, t.dim, ONE | DT_LEFT);
        // the pages, top to bottom
        let mut y = sc(128);
        let item_h = sc(42);
        // the other pages' dots, dimmed; the Christmas themes' are lights and stay on
        let unlit = if crate::theme::lights(THEME.load(Relaxed) as usize) { 0.08 } else { 0.45 };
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
                round(dc, rect(r.left + sc(19), (r.top + r.bottom) / 2 - sc(4), r.left + sc(27), (r.top + r.bottom) / 2 + sc(4)), sc(4), mix(page_accent(i), t.panel, unlit));
                draw(dc, name, rect(r.left + sc(40), r.top, r.right - sc(8), r.bottom), sc(18), 400, t.dim, ONE | DT_LEFT | DT_END_ELLIPSIS);
            }
            y += item_h;
        }
        // the car's steering lock, at the foot of the sidebar
        let lock = f32::from_bits(LOCK_DEG.load(Relaxed));
        draw(dc, "STEERING ANGLE", rect(sc(28), h - sc(76), sb - sc(16), h - sc(58)), sc(12), 800, t.dim, ONE | DT_LEFT);
        let info = if lock > 0.0 { format!("{lock:.1}°") } else { "unknown".to_string() };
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
        } else if v.reset.is_some_and(|b| b.selected) {
            let x = bar.left + sc(42) + pw + sc(12);
            draw(dc, "->  Reset this page", rect(x, bar.top, bar.right - sc(16), bar.bottom), sc(17), 400, t.dim, ONE | DT_LEFT | DT_END_ELLIPSIS);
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
        if let Some(b) = &v.board {
            paint_board(dc, rect(left, card_top, right, card_bottom), b, acc, &mut hits);
        }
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
            if item.info {
                draw(dc, &item.value, rect(left + (right - left) / 2, r.top, rr, r.bottom), sc(15), 500, if item.value == "connected" { t.on } else { t.dim }, ONE | DT_RIGHT);
            } else if let Some(on) = item.switch {
                // a pill switch with a dot menu beside it, as in the concept
                let (pw, ph) = (sc(48), sc(24));
                let pr = rect(rr - pw, mid - ph / 2, rr, mid + ph / 2);
                round(dc, pr, ph / 2, if on { acc } else { t.track });
                let k = ph - sc(6);
                let kx = if on { pr.right - sc(3) - k } else { pr.left + sc(3) };
                round(dc, rect(kx, pr.top + sc(3), kx + k, pr.top + sc(3) + k), k / 2, if on { knob_on(acc) } else { t.dim });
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
                let text = if item.selected && !item.button { format!("<  {}  >", item.value) } else { item.value.clone() };
                let cw = (measure(dc, &text, sc(15), 600) + sc(28)).min((right - left) / 2);
                let cr = rect(rr - cw, r.top + sc(6), rr, r.bottom - sc(6));
                round(dc, cr, sc(9), if item.selected { acc } else { t.raised });
                draw(dc, &text, cr, sc(15), 600, if item.selected { on_accent(acc) } else { t.text }, ONE | DT_CENTER | DT_END_ELLIPSIS);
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
        if let Some(b) = &v.board {
            paint_board_foot(dc, help_box, b, &v.help, acc, &mut hits);
        }
        // Reset this page, at the foot of the help; the text keeps clear of it
        let mut help_box = help_box;
        if let Some(b) = v.reset {
            let text = if b.sure { "Sure? Press again" } else { "Reset this page" };
            let cw = measure(dc, text, sc(14), 600) + sc(28);
            let cr = rect(right - cw, help_box.bottom - sc(26), right, help_box.bottom);
            if b.selected {
                round(dc, rect(cr.left - sc(2), cr.top - sc(2), cr.right + sc(2), cr.bottom + sc(2)), sc(11), acc);
            }
            round(dc, cr, sc(9), if b.sure { t.warn } else { t.raised });
            draw(dc, text, cr, sc(14), 600, if b.sure { on_accent(t.warn) } else if b.selected { t.text } else { t.label }, ONE | DT_CENTER);
            hits.push((cr, Hit::Row(crate::tune::RESET)));
            help_box.bottom = cr.top - sc(4);
        }
        let help_text = if v.board.is_some() { "" } else { v.help.as_str() };
        let help_px = {
            let mut calc = help_box;
            let wv = wide(help_text);
            SelectObject(dc, font(sc(16), 400) as _);
            DrawTextW(dc, wv.as_ptr(), (wv.len() - 1) as i32, &mut calc, DT_WORDBREAK | DT_LEFT | DT_CALCRECT | DT_NOPREFIX);
            if calc.bottom > help_box.bottom { 14 } else { 16 }
        };
        draw(dc, help_text, help_box, sc(help_px), 400, t.dim, DT_WORDBREAK | DT_LEFT);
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
        let keys = if v.board.is_some() {
            "A or click: set     Delete, X or right click: clear     F5, Esc or View + Start: close"
        } else {
            "F5, Esc or View + Start: close     up / down: move     left / right: change     A: switch     mouse: click, drag, wheel"
        };
        draw(dc, keys, rect(left + sc(4), y, right, y + sc(24)), sc(14), 500, t.dim, ONE | DT_LEFT);
        if let Ok(mut hs) = HITS.lock() {
            *hs = hits;
        }
    }
}

/// The Controls page: every control in a cell, in groups; a cell lights up while its control is pressed.
unsafe fn paint_board(dc: HDC, card: RECT, b: &crate::board::Board, acc: COLORREF, hits: &mut Vec<(RECT, Hit)>) {
    let t = th();
    let (gap, cell_h, head) = (sc(4), sc(28), sc(20));
    let (l, r) = (card.left + sc(14), card.right - sc(14));
    let cols = crate::board::COLUMNS as i32;
    let cw = (r - l - gap * (cols - 1)) / cols;
    let mut y = card.top + sc(5);
    let mut item = 0usize;
    // SAFETY: the caller's device context.
    unsafe {
        for (name, cells) in &b.groups {
            draw(dc, &name.to_uppercase(), rect(l + sc(2), y, r, y + head), sc(11), 800, acc, ONE | DT_LEFT);
            y += head;
            for (k, c) in cells.iter().enumerate() {
                let (col, row) = (k as i32 % cols, k as i32 / cols);
                let x = l + col * (cw + gap);
                let cr = rect(x, y + row * (cell_h + gap), x + cw, y + row * (cell_h + gap) + cell_h);
                hits.push((cr, Hit::Row(item)));
                item += 1;
                if c.selected {
                    round(dc, rect(cr.left - sc(2), cr.top - sc(2), cr.right + sc(2), cr.bottom + sc(2)), sc(9), acc);
                }
                let set = c.guided || !c.on.is_empty();
                round(dc, cr, sc(7), if c.guided { mix(t.raised, acc, 0.22) } else if set { t.raised } else { mix(t.panel, t.raised, 0.7) });
                // pressed: filled as far as it is
                if c.live > 0.02 {
                    let full = cr.right - cr.left;
                    let to = cr.left + ((full as f32 * c.live.min(1.0)) as i32).max(sc(14));
                    round(dc, rect(cr.left, cr.top, to, cr.bottom), sc(7), mix(t.raised, t.on, 0.62));
                }
                let colour = if c.selected || c.live > 0.5 { t.text } else if set { t.label } else { t.dim };
                if c.guided {
                    draw(dc, c.label, cr, sc(14), 600, colour, ONE | DT_CENTER | DT_END_ELLIPSIS);
                } else {
                    let on = if set { c.on.as_str() } else { "-" };
                    let ow = measure(dc, on, sc(14), 700);
                    draw(dc, c.label, rect(cr.left + sc(10), cr.top, cr.right - ow - sc(14), cr.bottom), sc(14), if set { 600 } else { 400 }, colour, ONE | DT_LEFT | DT_END_ELLIPSIS);
                    draw(dc, on, rect(cr.right - ow - sc(10), cr.top, cr.right - sc(8), cr.bottom), sc(14), 700, if c.live > 0.5 { t.text } else if set { acc } else { t.dim }, ONE | DT_RIGHT);
                }
            }
            y += (cells.len() as i32 + cols - 1) / cols * (cell_h + gap);
        }
    }
}

/// Under the grid: what the selected control is, or what the setup asks for, and everything held on any device now.
unsafe fn paint_board_foot(dc: HDC, area: RECT, b: &crate::board::Board, help: &str, acc: COLORREF, hits: &mut Vec<(RECT, Hit)>) {
    let t = th();
    // SAFETY: the caller's device context.
    unsafe {
        let top = rect(area.left, area.top, area.right, area.top + sc(58));
        if let Some((ask, left)) = &b.asking {
            round(dc, top, sc(10), mix(t.panel, acc, 0.35));
            let bw = sc(76);
            for (k, (word, hit)) in [("Stop", Hit::Stop), ("Skip", Hit::Skip)].into_iter().enumerate() {
                let x = top.right - sc(10) - (k as i32 + 1) * bw - k as i32 * sc(8);
                let br = rect(x, top.top + sc(14), x + bw, top.bottom - sc(14));
                round(dc, br, sc(8), t.track);
                draw(dc, word, br, sc(14), 700, t.text, ONE | DT_CENTER);
                hits.push((br, hit));
            }
            let end = top.right - sc(10) - 2 * bw - sc(20);
            let secs = left.map_or("get ready".to_string(), |s| format!("{s} s"));
            draw(dc, &secs, rect(end - sc(84), top.top, end, top.bottom), sc(16), 700, t.text, ONE | DT_RIGHT);
            let mut tr = rect(top.left + sc(14), top.top, end - sc(92), top.bottom);
            // one line, or two when it is long
            if measure(dc, ask, sc(17), 700) > tr.right - tr.left {
                tr.top += sc(6);
                draw(dc, ask, tr, sc(15), 700, t.text, DT_WORDBREAK | DT_LEFT);
            } else {
                draw(dc, ask, tr, sc(17), 700, t.text, ONE | DT_LEFT);
            }
        } else {
            draw(dc, help, top, sc(15), 400, t.dim, DT_WORDBREAK | DT_LEFT);
        }
        let held = rect(area.left, area.top + sc(66), area.right, area.top + sc(120));
        draw(dc, "PRESSED NOW", rect(held.left, held.top, held.right, held.top + sc(16)), sc(11), 800, t.dim, ONE | DT_LEFT);
        let text = if b.pressed.is_empty() { "nothing: press any button on the wheel, shifter or button box".to_string() } else { b.pressed.join("     ") };
        draw(dc, &text, rect(held.left, held.top + sc(16), held.right, held.bottom), sc(16), 600, if b.pressed.is_empty() { t.dim } else { t.on }, DT_WORDBREAK | DT_LEFT);
    }
}

/// What the dashboards show, from the game; a made-up drive while one is chosen in the menu outside a car.
fn dash_data(secs: f32) -> Option<dash::Data> {
    use super::carfx::{self, state};
    let Some(g) = gauge() else {
        return (SHOW_GAUGE.load(Relaxed) && choosing()).then(|| dash::Data { force: demo_meter(secs), heat: heat::ENABLED.load(Relaxed).then(|| dash::demo_heat(secs)), ..dash::Data::demo(secs) });
    };
    let f = |i: usize| f32::from_bits(tick::TELEM[i].load(Relaxed));
    let c = |i: usize| f32::from_bits(tick::CTRL[i].load(Relaxed));
    let wheel = tick::DIRECT_ACTIVE.load(Relaxed);
    let s = carfx::STATE.load(Relaxed);
    let is = |bit: u32| s & bit != 0;
    let mps = (f(0) * f(0) + f(1) * f(1)).sqrt();
    let to_unit = if KMH.load(Relaxed) { 3.6 } else { 2.237 };
    // pushed toward the outside of a turn; forward from the change of speed between readings
    let forward = {
        static LAST: Mutex<(u64, f32, f32)> = Mutex::new((0, 0.0, 0.0));
        let at = tick::TELEM_STAMP.load(Relaxed);
        LAST.lock().map_or(0.0, |mut l| {
            if at > l.0 + 40 {
                let a = (f(0) - l.1) / ((at - l.0) as f32 / 1000.0) / 9.81;
                *l = (at, f(0), l.2 + (a.clamp(-2.0, 2.0) - l.2) * 0.35);
            }
            l.2
        })
    };
    let peak = super::carmap::tyre_peak_slip().unwrap_or(0.14).max(0.03);
    let slip = super::carmap::slips().map(|v| ((v.abs() / peak - 0.6) / 1.2).clamp(0.0, 1.0));
    Some(dash::Data {
        gear: g.gear,
        manual: g.manual,
        clutch: g.clutch,
        refused: g.refused,
        revs: if g.known { g.revs } else { 0.0 },
        rpm: g.rpm,
        speed: g.speed,
        unit: g.unit,
        mps,
        // to the nearest 5, as the signs are
        limit: carfx::limit().map(|l| (l * to_unit / 5.0).round() as u32 * 5),
        throttle: if wheel { c(1) } else { 0.0 },
        brake: if wheel { c(2) } else { 0.0 },
        steer: if wheel { c(0) } else { -f32::from_bits(tick::SENT_STEER.load(Relaxed)) },
        g: (-f(0) * f(3) / 9.81, forward),
        tyres: carfx::tyres(),
        slip,
        heat: heat::tyres(),
        bulletproof: heat::bulletproof(),
        engine: carfx::engine(),
        fuel: carfx::fuel(),
        left: is(state::LEFT),
        right: is(state::RIGHT),
        lights: is(state::LIGHTS),
        high_beam: is(state::HIGH_BEAM),
        handbrake: is(state::HANDBRAKE),
        locked: super::carmap::locked(),
        nitrous: is(state::HAS_NITROUS).then_some(is(state::NITROUS)),
        drift: is(state::DRIFT),
        rain: is(state::RAIN),
        cruise: CRUISING.load(Relaxed),
        force: g.force,
    })
}

/// The picture the dashboard's window shows, kept from one drawing to the next. Until 0.68.0 a new one was made and thrown
/// away thirty times a second, and handed to Windows also when nothing on it had changed.
struct Shown {
    dc: HDC,
    bmp: HBITMAP,
    old: HGDIOBJ,
    px: *mut [u8; 4],
    size: (i32, i32),
    at: (i32, i32),
    /// When Windows last got it and when the window was last put in front (ms).
    given: u64,
    raised: u64,
}

impl Drop for Shown {
    fn drop(&mut self) {
        // SAFETY: made in `Shown::new`, used by nobody else.
        unsafe {
            SelectObject(self.dc, self.old);
            DeleteObject(self.bmp as _);
            DeleteDC(self.dc);
        }
    }
}

impl Shown {
    fn new(w: i32, h: i32) -> Option<Shown> {
        // SAFETY: a bitmap of ours with a pointer to its pixels, freed on every way out.
        unsafe {
            let dc = CreateCompatibleDC(std::ptr::null_mut());
            if dc.is_null() {
                return None;
            }
            let mut info: BITMAPINFO = std::mem::zeroed();
            info.bmiHeader.biSize = std::mem::size_of::<BITMAPINFOHEADER>() as u32;
            (info.bmiHeader.biWidth, info.bmiHeader.biHeight) = (w, -h);
            (info.bmiHeader.biPlanes, info.bmiHeader.biBitCount) = (1, 32);
            let mut px: *mut core::ffi::c_void = std::ptr::null_mut();
            let bmp = CreateDIBSection(dc, &info, DIB_RGB_COLORS, &mut px, std::ptr::null_mut(), 0);
            if bmp.is_null() || px.is_null() {
                if !bmp.is_null() {
                    DeleteObject(bmp as _);
                }
                DeleteDC(dc);
                return None;
            }
            let old = SelectObject(dc, bmp as _);
            Some(Shown { dc, bmp, old, px: px.cast(), size: (w, h), at: (i32::MIN, 0), given: 0, raised: 0 })
        }
    }

    /// Takes over a new drawing. Whether it differs from the one before.
    fn take(&mut self, px: &[[u8; 4]]) -> bool {
        // SAFETY: the bitmap holds w x h pixels of 4 bytes as long as `self` lives, and only this thread touches it; what
        // Windows still had to do with it is done after GdiFlush.
        let mine = unsafe {
            GdiFlush();
            std::slice::from_raw_parts_mut(self.px, (self.size.0 * self.size.1) as usize)
        };
        if px.len() != mine.len() || *mine == *px {
            return false;
        }
        mine.copy_from_slice(px);
        true
    }
}

/// Draws the dashboard into its window (the overlay's thread only).
unsafe fn show_dash(hwnd: HWND, dash: &mut dash::Dash, shown: &mut Option<Shown>) {
    let game = GAME.load(Relaxed) as HWND;
    let now = tick::now_ms();
    let secs = (now % 3_600_000) as f32 / 1000.0;
    // SAFETY: our window, a bitmap of ours.
    unsafe {
        let data = if game.is_null() || !is_dash() || !front() { None } else { dash_data(secs) };
        let Some(data) = data else {
            hide(hwnd);
            return;
        };
        let mut r: RECT = std::mem::zeroed();
        GetClientRect(game, &mut r);
        let s = ((r.bottom - r.top) as f32 / 1080.0).clamp(0.7, 2.5) * (GAUGE_SIZE.load(Relaxed).clamp(50, 200) as f32 / 100.0);
        let c = dash.draw(GAUGE_STYLE.load(Relaxed).min(dash::FIRST + dash::COUNT - 1), DASH_COLOURS.load(Relaxed), THEME.load(Relaxed) as usize, s.min(3.0), &data, secs);
        let (w, h) = (c.w as i32, c.h as i32);
        let mut at = gauge_corner(&r, w, h, s.min(2.5));
        ClientToScreen(game, &mut at);
        if shown.as_ref().is_none_or(|p| p.size != (w, h)) {
            *shown = Shown::new(w, h);
        }
        let Some(p) = shown.as_mut() else { return };
        // Windows gets it when it changed or moved, and once a second in case Windows lost it.
        if p.take(&c.px) || p.at != (at.x, at.y) || now.saturating_sub(p.given) >= 1000 {
            let blend = BLENDFUNCTION { BlendOp: AC_SRC_OVER as u8, BlendFlags: 0, SourceConstantAlpha: 255, AlphaFormat: AC_SRC_ALPHA as u8 };
            if UpdateLayeredWindow(hwnd, std::ptr::null_mut(), &at, &SIZE { cx: w, cy: h }, p.dc, &POINT { x: 0, y: 0 }, 0, &blend, ULW_ALPHA) != 0 {
                (p.at, p.given) = ((at.x, at.y), now);
            }
        }
        take_mouse(hwnd, choosing());
        // In front of the game: at once when something hid the window, else twice a second.
        if IsWindowVisible(hwnd) == 0 || choosing() || now.saturating_sub(p.raised) >= 500 {
            p.raised = now;
            SetWindowPos(hwnd, HWND_TOPMOST, 0, 0, 0, 0, SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE | SWP_SHOWWINDOW);
        }
    }
}

std::thread_local! {
    static DASHBOARD: std::cell::RefCell<(dash::Dash, Option<Shown>)> = std::cell::RefCell::default();
}

unsafe fn paint(hwnd: HWND) {
    // SAFETY: a paint cycle of our own window, drawn into a bitmap of ours first.
    unsafe {
        let mut ps: PAINTSTRUCT = std::mem::zeroed();
        let screen = BeginPaint(hwnd, &mut ps);
        let mut r: RECT = std::mem::zeroed();
        GetClientRect(hwnd, &mut r);
        let (w, h) = (r.right.max(1), r.bottom.max(1));
        let is_plain = hwnd as isize == GAUGE.load(Relaxed);
        SCALE.store((if hwnd as isize == BANNER.load(Relaxed) { &SCALE_BANNER } else if is_plain { &SCALE_GAUGE } else { &SCALE_MAIN }).load(Relaxed), Relaxed);
        let dc = CreateCompatibleDC(screen);
        let bmp = CreateCompatibleBitmap(screen, w, h);
        let old = SelectObject(dc, bmp as _);
        SetBkMode(dc, 1); // TRANSPARENT
        fill(dc, rect(0, 0, w, h), KEY);
        if hwnd as isize == BANNER.load(Relaxed) {
            paint_banner(dc, w, h);
        } else if is_plain {
            if let Some(g) = shown_gauge() {
                paint_gauge(dc, 0, w, &g);
            }
        } else if let Some(v) = menu_view() {
            paint_menu(dc, w, h, &v);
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
        if pid != GetCurrentProcessId() || hwnd as isize == OUR.load(Relaxed) || hwnd as isize == BANNER.load(Relaxed) || is_gauge(hwnd) || IsWindowVisible(hwnd) == 0 {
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
        WM_TIMER if hwnd as isize == DASH.load(Relaxed) => {
            // SAFETY: our window, on its own thread.
            DASHBOARD.with(|d| if let Ok(mut d) = d.try_borrow_mut() { let (dash, shown) = &mut *d; unsafe { show_dash(hwnd, dash, shown) } });
            0
        }
        WM_TIMER => {
            // SAFETY: our window.
            unsafe { place(hwnd) };
            0
        }
        WM_ERASEBKGND => 1,
        // The menu takes the mouse: never the focus, the arrow cursor over it, clicks and the wheel.
        WM_MOUSEACTIVATE => MA_NOACTIVATE as LRESULT,
        WM_SETCURSOR if menu_view().is_some() => {
            // SAFETY: a system cursor.
            unsafe { SetCursor(LoadCursorW(std::ptr::null_mut(), if is_gauge(hwnd) { IDC_SIZEALL } else { IDC_ARROW })) };
            1
        }
        WM_LBUTTONDOWN => {
            let at = [(lp & 0xFFFF) as i16 as i32, ((lp >> 16) & 0xFFFF) as i16 as i32];
            if is_gauge(hwnd) {
                if let Ok(mut p) = PULLED.lock() {
                    *p = Some(at);
                }
            } else {
                mouse_at(at[0], at[1], true);
            }
            // SAFETY: our window.
            unsafe { SetCapture(hwnd) };
            0
        }
        WM_RBUTTONDOWN if !is_gauge(hwnd) => {
            clear_at((lp & 0xFFFF) as i16 as i32, ((lp >> 16) & 0xFFFF) as i16 as i32);
            0
        }
        WM_MOUSEMOVE => {
            if wp & 1 != 0 && is_gauge(hwnd) {
                // SAFETY: our window.
                unsafe { pull(hwnd) };
            } else if wp & 1 != 0 && DRAG.lock().is_ok_and(|d| d.is_some()) {
                mouse_at((lp & 0xFFFF) as i16 as i32, ((lp >> 16) & 0xFFFF) as i16 as i32, false);
            }
            0
        }
        WM_LBUTTONUP => {
            if let Ok(mut d) = DRAG.lock() {
                *d = None;
            }
            if PULLED.lock().is_ok_and(|mut p| p.take().is_some()) {
                log::line(format!("gauge: pulled to {:.1}% across, {:.1}% down", GAUGE_AT[0].load(Relaxed) as f32 / 10.0, GAUGE_AT[1].load(Relaxed) as f32 / 10.0));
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
        let dash = make();
        let plain = make();
        let hwnd = make();
        if hwnd.is_null() || banner.is_null() || dash.is_null() || plain.is_null() {
            log::line("overlay: could not create its windows");
            return;
        }
        OUR.store(hwnd as isize, Relaxed);
        BANNER.store(banner as isize, Relaxed);
        DASH.store(dash as isize, Relaxed);
        GAUGE.store(plain as isize, Relaxed);
        // The key colour is see-through; the panels are slightly see-through too.
        SetLayeredWindowAttributes(hwnd, KEY, 236, LWA_COLORKEY | LWA_ALPHA);
        SetLayeredWindowAttributes(plain, KEY, 236, LWA_COLORKEY | LWA_ALPHA);
        SetLayeredWindowAttributes(banner, KEY, 240, LWA_COLORKEY | LWA_ALPHA);
        SetTimer(banner, 2, 50, None);
        SetTimer(hwnd, 1, 50, None);
        SetTimer(dash, 3, 33, None);
        SetTimer(plain, 4, 50, None);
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
    /// The dashboard went to Windows thirty times a second whether or not a pixel had changed.
    #[cfg(windows)]
    #[test]
    fn an_unchanged_dashboard_is_not_handed_over_again() {
        let mut p = super::Shown::new(20, 10).unwrap();
        let mut picture = vec![[1u8, 2, 3, 255]; 200];
        assert!(p.take(&picture));
        assert!(!p.take(&picture), "the same again");
        picture[199] = [9, 9, 9, 255];
        assert!(p.take(&picture), "one pixel");
        assert!(!p.take(&picture[..100]), "never past its end");
    }

    #[test]
    fn rpm_reads_with_thousands_separators() {
        assert_eq!(super::group(4250), "4,250");
        assert_eq!(super::group(850), "850");
        assert_eq!(super::group(12000), "12,000");
    }

    /// What `paint` draws, into a file.
    #[cfg(windows)]
    fn picture(to: &std::path::Path, w: i32, h: i32, drawn: impl Fn(super::HDC)) {
        use super::*;
        // SAFETY: a picture of ours in memory, drawn as the window is.
        unsafe {
            let dc = CreateCompatibleDC(std::ptr::null_mut());
            let mut info: BITMAPINFO = std::mem::zeroed();
            info.bmiHeader.biSize = std::mem::size_of::<BITMAPINFOHEADER>() as u32;
            (info.bmiHeader.biWidth, info.bmiHeader.biHeight) = (w, -h);
            (info.bmiHeader.biPlanes, info.bmiHeader.biBitCount) = (1, 32);
            let mut px: *mut core::ffi::c_void = std::ptr::null_mut();
            let bmp = CreateDIBSection(dc, &info, DIB_RGB_COLORS, &mut px, std::ptr::null_mut(), 0);
            let old = SelectObject(dc, bmp as _);
            SetBkMode(dc, 1);
            drawn(dc);
            let bytes = std::slice::from_raw_parts(px.cast::<u8>(), (w * h * 4) as usize);
            let mut ppm = format!("P6\n{w} {h}\n255\n").into_bytes();
            ppm.extend(bytes.chunks_exact(4).flat_map(|b| [b[2], b[1], b[0]]));
            std::fs::write(to, ppm).unwrap();
            SelectObject(dc, old);
            DeleteObject(bmp as _);
            DeleteDC(dc);
        }
    }

    /// Pictures of the four plain gauges, each without tyres, with warm ones, and with bulletproof ones of which one is
    /// flat: `MENU_OUT=<folder> cargo test plain_gauge_pictures -- --ignored` (Windows or Wine).
    #[cfg(windows)]
    #[test]
    #[ignore]
    fn plain_gauge_pictures() {
        use super::*;
        let out = std::path::PathBuf::from(std::env::var("MENU_OUT").unwrap());
        SCALE.store(2f32.to_bits(), Relaxed);
        let hot = [0.1, 0.5, 1.15, 0.8].map(|heat| crate::tyre_heat::Tyre { heat, pressure: 0.0 });
        for style in 0..dash::FIRST {
            GAUGE_STYLE.store(style, Relaxed);
            for n in 0..3 {
                let mut g = Gauge { gear: "4".into(), manual: true, clutch: false, known: true, rpm: 7250, revs: 0.8, refused: false, speed: 128.0, unit: "mph", pad: false, tyres: Default::default(), heat: (n > 0).then_some(hot), bulletproof: n == 2, locked: if n == 1 { crate::locked::Light::Rears } else { Default::default() }, force: (n > 0).then_some(crate::meter::Shown { force: if n == 2 { 1.0 } else { -0.4 }, most: [0.6, if n == 2 { 1.0 } else { 0.3 }], limit: n == 2 }) };
                if n == 2 {
                    g.tyres[1] = crate::extras::Tyre::Flat;
                }
                let (w, h) = gauge_dims();
                let h = h + if g.force.is_some() { dash::METER as i32 } else { 0 };
                picture(&out.join(format!("gauge-{style}-{n}.ppm")), sc(w), sc(h), |dc| unsafe { paint_gauge(dc, 0, sc(w), &g) });
            }
        }
    }

    /// The overlay's real windows over a stand-in for the game's: the plain gauge shows on the Display page, the mouse pulls
    /// it, and with the menu closed it lets the mouse through again. Needs a desktop (Windows, or Wine with a display):
    /// `cargo test the_mouse_pulls -- --ignored`.
    #[cfg(windows)]
    #[test]
    #[ignore]
    fn the_mouse_pulls_the_gauge_where_it_should_go() {
        use super::*;
        use windows_sys::Win32::UI::WindowsAndMessaging::{PeekMessageW, SendMessageW, SetCursorPos, SetForegroundWindow, GetWindow, GW_HWNDNEXT, PM_REMOVE, WS_VISIBLE};
        // SAFETY: windows of our own, on this thread and the overlay's.
        unsafe {
            let class = wide("STATIC");
            let game = CreateWindowExW(0, class.as_ptr(), class.as_ptr(), WS_POPUP | WS_VISIBLE, 0, 0, 1600, 900, std::ptr::null_mut(), std::ptr::null_mut(), GetModuleHandleW(std::ptr::null()), std::ptr::null());
            assert!(!game.is_null());
            SetForegroundWindow(game);
            GAME.store(game as isize, Relaxed);
            std::thread::spawn(run);
            let wait = |ms: u64| {
                let mut msg: MSG = std::mem::zeroed();
                for _ in 0..ms / 10 {
                    while PeekMessageW(&mut msg, std::ptr::null_mut(), 0, 0, PM_REMOVE) != 0 {
                        DispatchMessageW(&msg);
                    }
                    std::thread::sleep(std::time::Duration::from_millis(10));
                }
            };
            let mut menu = crate::tune::Menu::default();
            menu.toggle();
            menu.go_page(crate::tune::DISPLAY_PAGE);
            let mut p = crate::profile::Profile::default();
            set_menu(Some(menu.view(&p)));
            for (style, window) in [(0, &GAUGE), (dash::FIRST, &DASH)] {
                (p.settings.gauge_pos, p.settings.gauge_grid) = (0, 0);
                GAUGE_POS.store(0, Relaxed);
                GAUGE_GRID.store(0, Relaxed);
                GAUGE_STYLE.store(style, Relaxed);
                wait(400);
                let hwnd = window.load(Relaxed) as HWND;
                let ex = |h: HWND| GetWindowLongPtrW(h, GWL_EXSTYLE) & WS_EX_TRANSPARENT as isize != 0;
                assert!(IsWindowVisible(hwnd) != 0 && !ex(hwnd), "style {style}: shown, and the mouse can take it");
                // the menu is behind it
                let (mut h, mut behind) = (hwnd, false);
                while !h.is_null() {
                    h = GetWindow(h, GW_HWNDNEXT);
                    behind |= h as isize == OUR.load(Relaxed);
                }
                assert!(behind, "style {style}: in front of the menu");
                let at = || {
                    let mut r: RECT = std::mem::zeroed();
                    GetWindowRect(hwnd, &mut r);
                    r
                };
                let from = at();
                take_clicks();
                let mouse = |msg: u32, x: i32, y: i32| {
                    SetCursorPos(x, y);
                    SendMessageW(hwnd, msg, 1, 10 | 12 << 16);
                };
                mouse(WM_LBUTTONDOWN, from.left + 10, from.top + 12);
                mouse(WM_MOUSEMOVE, from.left + 11, from.top + 12);
                assert_eq!(take_clicks(), [], "a click alone leaves it at its place");
                mouse(WM_MOUSEMOVE, 210, 112);
                wait(200);
                let to = at();
                assert!((to.left - 200).abs() <= 2 && (to.top - 100).abs() <= 2, "style {style}: {} {}", to.left, to.top);
                let Some(Click::Gauge(share)) = take_clicks().last().copied() else { panic!("no setting") };
                assert_eq!([GAUGE_AT[0].load(Relaxed), GAUGE_AT[1].load(Relaxed)], share);
                // past the corner, along the grid
                GAUGE_GRID.store(3, Relaxed);
                mouse(WM_MOUSEMOVE, 2, 3);
                assert_eq!(take_clicks().last(), Some(&Click::Gauge([0, 0])));
                mouse(WM_LBUTTONUP, 2, 3);
                mouse(WM_MOUSEMOVE, 500, 500);
                assert_eq!(take_clicks(), [], "let go");
            }
            // closed: the gauge is only for a car, and never in the way
            set_menu(None);
            wait(200);
            assert!(IsWindowVisible(DASH.load(Relaxed) as HWND) == 0 && IsWindowVisible(OUR.load(Relaxed) as HWND) == 0);
        }
    }

    /// Pictures of every menu page to look at: `MENU_OUT=<folder> cargo test menu_pictures -- --ignored` (Windows or Wine).
    #[cfg(windows)]
    #[test]
    #[ignore]
    fn menu_pictures() {
        use super::*;
        let out = std::path::PathBuf::from(std::env::var("MENU_OUT").unwrap());
        let mut p = crate::profile::Profile::default();
        let mut m = crate::tune::Menu::default();
        m.set_car(crate::cars::joaat("sultan"));
        m.set_lock(40.0);
        SCALE.store(1f32.to_bits(), Relaxed);
        // MENU_THEME=<number> for another one than Blade
        THEME.store(std::env::var("MENU_THEME").ok().and_then(|v| v.parse().ok()).unwrap_or(crate::theme::BLADE as u32), Relaxed);
        p.settings.theme = THEME.load(Relaxed);
        let (w, h) = (MW, menu_height(0));
        let pages = m.view(&p).pages.len();
        for page in 0..pages {
            m.go_page(page);
            m.nav(&mut p, crate::tune::Nav::Right);
            // the row with the longest text
            let mut long = (0, m.view(&p));
            for _ in 0..crate::tune::VISIBLE {
                let v = m.view(&p);
                if v.help.len() > long.0 {
                    long = (v.help.len(), v);
                }
                m.nav(&mut p, crate::tune::Nav::Down);
            }
            picture(&out.join(format!("{page:02}.ppm")), w, h, |dc| unsafe { paint_menu(dc, w, h, &long.1) });
        }
    }
}
