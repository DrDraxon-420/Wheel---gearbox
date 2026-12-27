//! The colours of the menu, the gauge and the dashboards.

/// A colour as Windows takes it (blue, green, red from the top).
pub const fn rgb(r: u8, g: u8, b: u8) -> u32 {
    (r as u32) | ((g as u32) << 8) | ((b as u32) << 16)
}

/// A colour theme: all 80s synth, in the order of the menu's "Menu theme" (`tune::THEMES`).
pub struct Theme {
    pub panel: u32,
    pub raised: u32,
    pub track: u32,
    pub text: u32,
    pub dim: u32,
    /// Row labels that are not selected.
    pub label: u32,
    /// The brand colour (selection, manual gear, headers).
    pub accent: u32,
    /// On, connected, force in range.
    pub on: u32,
    /// Refused shift, clutch, force at its limit.
    pub warn: u32,
    pub dark: u32,
    /// The stripe across the top, left to right.
    pub sunset: [(u8, u8, u8); 4],
}

pub const THEMES: [Theme; 6] = [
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
    // Blade (the default): graphite, one violet accent, white knobs.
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

/// The new dashboards' colours; the first are the menu theme's.
pub const DASH_COLOURS: &[&str] = &["as menu", "Reactor", "Ember", "Ultraviolet", "Toxic", "Arctic", "Heat"];

/// Red, green, blue, 0..1.
pub type Rgb = [f32; 3];

/// A dashboard's palette.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Palette {
    pub panel: Rgb,
    pub line: Rgb,
    pub text: Rgb,
    pub dim: Rgb,
    /// The main colour, the second one, and the warning.
    pub a: Rgb,
    pub b: Rgb,
    pub hot: Rgb,
}

pub fn mix(a: Rgb, b: Rgb, t: f32) -> Rgb {
    let t = t.clamp(0.0, 1.0);
    std::array::from_fn(|i| a[i] + (b[i] - a[i]) * t)
}

fn part(c: u32) -> Rgb {
    [(c & 255) as f32 / 255.0, (c >> 8 & 255) as f32 / 255.0, (c >> 16 & 255) as f32 / 255.0]
}

/// The palette for a "Dashboard colours" setting with this menu theme, at these revs (0..1).
pub fn palette(colours: u32, theme: usize, revs: f32) -> Palette {
    let own = |panel: u32, line: u32, a: u32, b: u32, hot: u32| Palette {
        panel: part(panel),
        line: part(line),
        text: [0.96, 0.98, 1.0],
        dim: mix(part(line), [0.8, 0.85, 0.95], 0.55),
        a: part(a),
        b: part(b),
        hot: part(hot),
    };
    match colours {
        1 => own(rgb(4, 12, 24), rgb(20, 62, 88), rgb(34, 224, 255), rgb(58, 108, 255), rgb(255, 92, 60)),
        2 => own(rgb(20, 8, 6), rgb(88, 36, 24), rgb(255, 122, 32), rgb(255, 208, 72), rgb(255, 40, 52)),
        3 => own(rgb(12, 5, 26), rgb(66, 34, 116), rgb(178, 84, 255), rgb(255, 72, 206), rgb(255, 180, 60)),
        4 => own(rgb(7, 16, 8), rgb(36, 78, 34), rgb(164, 255, 48), rgb(28, 226, 150), rgb(255, 86, 40)),
        5 => own(rgb(12, 18, 26), rgb(66, 88, 110), rgb(222, 242, 255), rgb(120, 196, 255), rgb(255, 78, 96)),
        6 => {
            let (cool, warm, hot) = ([0.16, 0.58, 1.0], [1.0, 0.62, 0.12], [1.0, 0.16, 0.12]);
            let a = if revs < 0.6 { mix(cool, warm, revs / 0.6) } else { mix(warm, hot, (revs - 0.6) / 0.35) };
            Palette { a, b: mix(a, [1.0, 0.95, 0.8], 0.45), ..own(rgb(12, 12, 18), rgb(64, 60, 74), 0, 0, rgb(255, 52, 40)) }
        }
        _ => {
            let t = &THEMES[theme.min(THEMES.len() - 1)];
            // Blade's two violets are nearly one: its second is a cool blue here
            let b = if theme >= THEMES.len() - 1 { [0.36, 0.78, 1.0] } else { part(t.on) };
            Palette { panel: part(t.panel), line: part(t.track), text: part(t.text), dim: part(t.dim), a: part(t.accent), b, hot: part(t.warn) }
        }
    }
}
