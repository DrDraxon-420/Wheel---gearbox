//! The colours of the menu, the gauge and the dashboards.

/// A colour as Windows takes it (blue, green, red from the top).
pub const fn rgb(r: u8, g: u8, b: u8) -> u32 {
    (r as u32) | ((g as u32) << 8) | ((b as u32) << 16)
}

/// A colour theme, in the order of the menu's "Menu theme" (`tune::THEMES`).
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
    /// The menu pages' own accents, top to bottom; none: every page has the one accent.
    pub pages: &'static [u32],
}

/// Where the themes with something of their own sit in [`THEMES`]. New themes go at the end: the settings file keeps the number.
pub const BLADE: usize = 5;
pub const CHRISTMAS: usize = 6;
pub const CANDY_CANE: usize = 7;
pub const NORTH_POLE: usize = 8;

/// Blade's pages: violet, blue, sky, cyan, teal, green, leaf green, lime, yellow, amber, orange, red, pink, magenta, lilac, grey blue.
const BLADE_PAGES: [u32; 16] = [
    rgb(124, 92, 255),
    rgb(86, 120, 255),
    rgb(64, 160, 255),
    rgb(40, 196, 230),
    rgb(32, 200, 170),
    rgb(70, 206, 110),
    rgb(112, 210, 84),
    rgb(160, 210, 60),
    rgb(230, 214, 50),
    rgb(255, 184, 48),
    rgb(255, 130, 60),
    rgb(250, 92, 84),
    rgb(255, 84, 150),
    rgb(214, 80, 230),
    rgb(176, 132, 255),
    rgb(140, 160, 200),
];

/// Christmas's pages, a string of lights over and over: red, green, gold, ice blue, orange.
const LIGHTS: [u32; 5] = [rgb(230, 46, 54), rgb(62, 200, 108), rgb(255, 204, 92), rgb(120, 200, 255), rgb(255, 146, 66)];

/// Candy cane's stripes: red, then white (a little off it, so a white knob still shows).
const STRIPES: [u32; 2] = [rgb(224, 40, 50), rgb(240, 214, 212)];
/// North Pole's: the northern lights over snow: green, ice, violet, turquoise.
const AURORA: [u32; 4] = [rgb(38, 160, 128), rgb(176, 216, 255), rgb(168, 140, 255), rgb(72, 214, 220)];

/// The Christmas themes' dots down the side are lights and stay bright; the others' dim until their page is open.
pub fn lights(theme: usize) -> bool {
    matches!(theme, CHRISTMAS | CANDY_CANE | NORTH_POLE)
}

/// A menu page's accent in a theme (page 0's is the name block's too).
pub fn page_accent(theme: usize, page: usize) -> u32 {
    let t = &THEMES[theme.min(THEMES.len() - 1)];
    if t.pages.is_empty() { t.accent } else { t.pages[page % t.pages.len()] }
}

pub const THEMES: [Theme; 9] = [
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
        pages: &[],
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
        pages: &[],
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
        pages: &[],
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
        pages: &[],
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
        pages: &[],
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
        pages: &BLADE_PAGES,
    },
    // Christmas: pine green in the dark, gold, snow white. Red stays the warning on the gauge, so the accent is the gold.
    Theme {
        panel: rgb(9, 25, 20),
        raised: rgb(20, 48, 39),
        track: rgb(40, 78, 65),
        text: rgb(250, 251, 246),
        dim: rgb(152, 184, 170),
        label: rgb(216, 233, 224),
        accent: rgb(255, 204, 92),
        on: rgb(62, 200, 108),
        warn: rgb(255, 66, 66),
        dark: rgb(4, 13, 10),
        sunset: [(230, 46, 54), (255, 204, 92), (62, 200, 108), (250, 251, 246)],
        pages: &LIGHTS,
    },
    // Candy cane: deep red panels, white stripes, a breath of mint. White is the accent: the warning is the only bright red on the gauge.
    Theme {
        panel: rgb(40, 8, 15),
        raised: rgb(70, 18, 28),
        track: rgb(108, 40, 50),
        text: rgb(255, 250, 247),
        dim: rgb(222, 170, 172),
        label: rgb(247, 222, 220),
        accent: rgb(255, 244, 240),
        on: rgb(128, 236, 192),
        warn: rgb(255, 62, 62),
        dark: rgb(22, 3, 7),
        sunset: [(224, 40, 50), (255, 244, 240), (224, 40, 50), (255, 244, 240)],
        pages: &STRIPES,
    },
    // North Pole: a deep blue night, ice, and the northern lights.
    Theme {
        panel: rgb(9, 17, 42),
        raised: rgb(22, 38, 78),
        track: rgb(44, 66, 116),
        text: rgb(246, 251, 255),
        dim: rgb(154, 178, 220),
        label: rgb(214, 228, 250),
        accent: rgb(176, 216, 255),
        on: rgb(64, 232, 172),
        warn: rgb(255, 72, 92),
        dark: rgb(4, 8, 24),
        sunset: [(64, 232, 172), (72, 214, 220), (176, 216, 255), (168, 140, 255)],
        pages: &AURORA,
    },
];

/// The new dashboards' colours; the first are the menu theme's.
pub const DASH_COLOURS: &[&str] = &["as menu", "Reactor", "Ember", "Ultraviolet", "Toxic", "Arctic", "Heat", "Christmas", "Candy cane", "North Pole"];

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
        7 => palette(0, CHRISTMAS, revs),
        8 => palette(0, CANDY_CANE, revs),
        9 => palette(0, NORTH_POLE, revs),
        _ => {
            let theme = theme.min(THEMES.len() - 1);
            let t = &THEMES[theme];
            // Blade's two violets are nearly one: its second is a cool blue here
            let b = if theme == BLADE { [0.36, 0.78, 1.0] } else { part(t.on) };
            Palette { panel: part(t.panel), line: part(t.track), text: part(t.text), dim: part(t.dim), a: part(t.accent), b, hot: part(t.warn) }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// How well one colour reads on another, 1 (not at all) to 21.
    fn contrast(a: Rgb, b: Rgb) -> f32 {
        let light = |c: Rgb| {
            let l = c.map(|v| if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) });
            0.2126 * l[0] + 0.7152 * l[1] + 0.0722 * l[2] + 0.05
        };
        let (a, b) = (light(a), light(b));
        a.max(b) / a.min(b)
    }
    fn apart(a: Rgb, b: Rgb) -> f32 {
        (0..3).map(|i| (a[i] - b[i]).powi(2)).sum::<f32>().sqrt()
    }

    #[test]
    fn blade_keeps_its_colours_with_a_theme_after_it() {
        // Blade was known as "the last theme": the next one would have taken its page colours and its blue
        assert_eq!((crate::tune::THEMES.len(), crate::tune::THEMES[BLADE], crate::tune::THEMES[CHRISTMAS]), (THEMES.len(), "Blade", "Christmas"));
        assert_eq!((page_accent(BLADE, 0), page_accent(BLADE, 9)), (rgb(124, 92, 255), rgb(255, 184, 48)));
        assert_eq!(palette(0, BLADE, 0.5).b, [0.36, 0.78, 1.0]);
        // the one-accent themes, and a number from a newer version
        assert_eq!(page_accent(0, 9), THEMES[0].accent);
        assert_eq!(page_accent(99, 1), page_accent(THEMES.len() - 1, 1));
    }

    #[test]
    fn the_christmas_themes_are_the_same_on_the_gauge_and_in_the_menu() {
        for (theme, name) in [(CHRISTMAS, "Christmas"), (CANDY_CANE, "Candy cane"), (NORTH_POLE, "North Pole")] {
            assert_eq!(crate::tune::THEMES[theme], name);
            let named = DASH_COLOURS.iter().position(|c| *c == name).unwrap() as u32;
            assert_eq!(palette(named, BLADE, 0.5), palette(0, theme, 0.5), "{name}");
        }
    }

    #[test]
    fn the_christmas_themes_can_be_read_and_red_still_warns() {
        for theme in [CHRISTMAS, CANDY_CANE, NORTH_POLE] {
            let t = &THEMES[theme];
            for back in [t.panel, t.raised, t.dark] {
                assert!(contrast(part(t.text), part(back)) > 7.0, "{theme}");
                assert!(contrast(part(t.dim), part(back)) > 4.5, "{theme}");
                for page in 0..t.pages.len() {
                    assert!(contrast(part(page_accent(theme, page)), part(back)) > 2.9, "{theme}, page {page}");
                }
            }
            // the name block carries white text
            assert!(contrast(part(t.text), part(page_accent(theme, 0))) > 2.9, "{theme}");
            // a refused shift against the manual gear, and the gas against the brake
            let p = palette(0, theme, 0.5);
            assert!(apart(p.hot, p.a) > 0.5 && apart(p.hot, p.b) > 0.5, "{theme}");
            // the warning against the panel it is on
            assert!(contrast(p.hot, p.panel) > 4.5, "{theme}");
        }
    }

    #[test]
    fn the_christmas_themes_can_be_told_apart_at_a_glance() {
        for (a, b) in [(CHRISTMAS, CANDY_CANE), (CHRISTMAS, NORTH_POLE), (CANDY_CANE, NORTH_POLE)] {
            let (a, b) = (palette(0, a, 0.5), palette(0, b, 0.5));
            assert!(apart(a.line, b.line) > 0.2 && apart(a.a, b.a) > 0.3);
        }
    }
}
