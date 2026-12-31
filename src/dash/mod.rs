//! The dashboards: six of our own, drawn on [`canvas::Canvas`]. A dashboard has a still part, drawn once for its size and
//! colours, and a moving part drawn over a copy of it each frame.

pub mod canvas;
mod styles;

use crate::extras::Tyre;
use crate::theme::{palette, Palette};
use canvas::{ink, Canvas, P};
use std::collections::VecDeque;

/// Where the first of these sits in the menu's list of gauges (`tune::GAUGE_STYLES`); the plain ones come before.
pub const FIRST: u32 = 4;
pub const COUNT: u32 = 6;

/// Everything a dashboard can show.
#[derive(Clone, Debug, PartialEq)]
pub struct Data {
    pub gear: String,
    pub manual: bool,
    pub clutch: bool,
    /// The last shift was refused.
    pub refused: bool,
    pub revs: f32,
    pub rpm: u32,
    /// In `unit`; and in m/s for what moves with the road.
    pub speed: f32,
    pub unit: &'static str,
    pub mps: f32,
    /// The road's limit, in `unit`.
    pub limit: Option<u32>,
    pub throttle: f32,
    pub brake: f32,
    /// -1..1, right +.
    pub steer: f32,
    /// Sideways and forward acceleration, g.
    pub g: P,
    pub tyres: [Tyre; 4],
    /// How far past its grip each tyre is, 0 (rolling) to 1 (sliding).
    pub slip: [f32; 4],
    /// Heat and pressure of each tyre while tyre heat is on, and whether they cannot burst.
    pub heat: Option<[crate::tyre_heat::Tyre; 4]>,
    pub bulletproof: bool,
    pub engine: Option<f32>,
    pub fuel: Option<f32>,
    pub left: bool,
    pub right: bool,
    pub lights: bool,
    pub high_beam: bool,
    pub handbrake: bool,
    /// Wheels that stand still under the handbrake.
    pub locked: crate::locked::Light,
    pub nitrous: Option<bool>,
    pub drift: bool,
    pub rain: bool,
    pub cruise: bool,
    /// The force meter; none: switched off, or no wheel.
    pub force: Option<crate::meter::Shown>,
}

impl Data {
    /// A made-up drive, for choosing a dashboard in the menu while not in a car.
    pub fn demo(t: f32) -> Data {
        let turn = (t * 0.7).sin();
        let lap = (t / 4.0).fract();
        let revs = 0.35 + 0.62 * lap;
        let gear = 1 + (t / 4.0) as u32 % 6;
        let speed = 18.0 * (gear as f32 + lap);
        Data {
            gear: gear.to_string(),
            manual: true,
            clutch: lap < 0.05,
            refused: false,
            revs,
            rpm: (revs * 8200.0) as u32,
            speed,
            unit: "mph",
            mps: speed / 2.237,
            limit: Some(70),
            throttle: (lap * 5.0).min(1.0),
            brake: if lap < 0.06 { 0.7 } else { 0.0 },
            steer: turn,
            g: (turn * 0.9, 0.4 - lap * 0.3),
            tyres: [Tyre::Good; 4],
            slip: [turn.abs() * 0.5, turn.abs() * 0.7, turn.abs(), turn.abs() * 0.8],
            heat: None,
            bulletproof: false,
            engine: Some(0.95),
            fuel: Some(0.62),
            left: turn < -0.6,
            right: turn > 0.6,
            lights: true,
            high_beam: false,
            handbrake: false,
            locked: Default::default(),
            nitrous: Some(lap > 0.8),
            drift: false,
            rain: false,
            cruise: false,
            force: None,
        }
    }
}

/// Made-up tyre heat to go with [`Data::demo`]: the rears warm up and cool down again.
pub fn demo_heat(t: f32) -> [crate::tyre_heat::Tyre; 4] {
    let up = 0.5 - 0.5 * (t * 0.35).cos();
    [0.35, 0.45, 1.15, 1.0].map(|most| crate::tyre_heat::Tyre { heat: most * up, pressure: ((most * up - 0.9) * 4.0).max(0.0) })
}

/// A made-up force to go with [`Data::demo`].
pub fn demo_force(t: f32) -> crate::meter::Shown {
    let force = (t * 0.7).sin() * 0.7;
    crate::meter::Shown { force, most: [0.62, 0.74], limit: false }
}

/// The height the force meter adds under a gauge, in design units.
pub const METER: f32 = 16.0;

/// The force meter, in the strip under a dashboard whose own height is `top`.
fn force_meter(c: &mut Canvas, p: &Palette, m: &crate::meter::Shown, w: f32, top: f32) {
    let long = (w - 24.0).min(360.0);
    let (x, y, mid, half) = ((w - long) / 2.0, top + 3.0, w / 2.0, long / 2.0 - 8.0);
    c.plate(x, y, long, 11.0, 4.0, 0.0, ink(p.panel).alpha(0.82));
    c.plate(x, y, long, 11.0, 4.0, 1.0, ink(if m.limit { p.hot } else { p.line }).alpha(0.9));
    c.bar(mid - half, y + 4.0, half * 2.0, 3.0, ink(p.line).alpha(0.6));
    let end = m.force.clamp(-1.0, 1.0) * half;
    if end.abs() > 0.5 {
        c.bar(mid + end.min(0.0), y + 3.0, end.abs(), 5.0, ink(if m.limit { p.hot } else { p.a }).glow(4.0, 0.3));
    }
    for (most, side) in [(m.most[0], -1.0), (m.most[1], 1.0)] {
        if most > 0.02 {
            c.bar(mid + side * most.min(1.0) * half - 1.0, y + 2.0, 2.0, 7.0, ink(if most >= crate::meter::FULL { p.hot } else { p.text }));
        }
    }
    c.bar(mid - 0.75, y + 1.5, 1.5, 8.0, ink(p.text).alpha(0.9));
}

/// The size of a dashboard in design units (pixels at 1080p and 100%).
pub fn size(style: u32) -> (f32, f32) {
    match style - FIRST {
        0 => (480.0, 214.0),
        1 => (640.0, 226.0),
        2 => (276.0, 286.0),
        3 => (600.0, 164.0),
        4 => (560.0, 164.0),
        _ => (560.0, 150.0),
    }
}

/// One moment of the pedals and steering, for the scope.
#[derive(Clone, Copy, Debug, Default)]
struct Moment {
    throttle: f32,
    brake: f32,
    steer: f32,
}
/// The scope's length, seconds, and its moments a second.
const SCOPE_S: f32 = 6.0;
const SCOPE_HZ: f32 = 30.0;

/// Draws dashboards, keeping what lasts between frames.
#[derive(Default)]
pub struct Dash {
    still: Canvas,
    of: Option<(u32, u32, usize, u32, bool)>,
    out: Canvas,
    last: f32,
    /// Metres rolled, for the road.
    road: f32,
    /// The needle's own revs: the game's come in steps.
    revs: f32,
    speed: f32,
    scope: VecDeque<Moment>,
    scope_due: f32,
}

/// What a style draws with.
struct Frame<'a> {
    d: &'a Data,
    p: Palette,
    t: f32,
    revs: f32,
    speed: f32,
    road: f32,
    scope: &'a VecDeque<Moment>,
}

impl Frame<'_> {
    /// On and off for blinkers and warnings.
    fn blink(&self) -> bool {
        (self.t * 1.5).fract() < 0.5
    }
    fn redline(&self) -> bool {
        self.revs > 0.95
    }
    /// A rev light's colour, by where on the range it sits.
    fn rev(&self, share: f32) -> crate::theme::Rgb {
        if (self.redline() && (self.t * 12.0).fract() < 0.5) || share > 0.88 {
            self.p.hot
        } else {
            crate::theme::mix(self.p.b, self.p.a, (share - 0.1) / 0.6)
        }
    }
    fn gear(&self) -> crate::theme::Rgb {
        if self.d.refused || self.d.clutch { self.p.hot } else if self.d.manual { self.p.a } else { self.p.text }
    }
    fn mode(&self) -> &'static str {
        if self.d.clutch { "CLUTCH" } else if self.d.manual { "MANUAL" } else { "AUTO" }
    }
    fn speed_text(&self) -> String {
        format!("{:.0}", self.speed)
    }
}

impl Dash {
    /// The dashboard at time `t` (seconds), `scale` pixels a design unit.
    pub fn draw(&mut self, style: u32, colours: u32, theme: usize, scale: f32, d: &Data, t: f32) -> &Canvas {
        let dt = (t - self.last).clamp(0.0, 0.25);
        self.last = t;
        let ease = |now: f32, to: f32, secs: f32| now + (to - now) * (1.0 - (-dt / secs).exp());
        self.revs = ease(self.revs, d.revs.clamp(0.0, 1.0), 0.05);
        self.speed = if (self.speed - d.speed).abs() > 30.0 { d.speed } else { ease(self.speed, d.speed, 0.08) };
        self.road = (self.road + d.mps * dt).rem_euclid(1000.0);
        self.scope_due += dt * SCOPE_HZ;
        while self.scope_due >= 1.0 {
            self.scope_due -= 1.0;
            self.scope.push_back(Moment { throttle: d.throttle, brake: d.brake, steer: d.steer });
            while self.scope.len() > (SCOPE_S * SCOPE_HZ) as usize {
                self.scope.pop_front();
            }
        }
        let p = palette(colours, theme, self.revs);
        let of = (style, colours, theme, scale.to_bits(), d.force.is_some());
        if self.of != Some(of) {
            self.of = Some(of);
            let (w, h) = size(style);
            self.still = Canvas::new(w, h + if d.force.is_some() { METER } else { 0.0 }, scale);
            styles::still(&mut self.still, style - FIRST, &p);
            self.out = self.still.clone();
        }
        self.out.px.copy_from_slice(&self.still.px);
        let f = Frame { d, p, t, revs: self.revs, speed: self.speed, road: self.road, scope: &self.scope };
        styles::moving(&mut self.out, style - FIRST, &f);
        if let Some(m) = &d.force {
            let (w, h) = size(style);
            force_meter(&mut self.out, &f.p, m, w, h);
        }
        &self.out
    }
}

/// A tyre with this much pressure bursts soon: the last tenth or so of its life.
pub const SOON: f32 = 0.88;

/// A warm tyre, halfway to trouble.
pub const WARM: crate::theme::Rgb = [1.0, 0.72, 0.2];

/// How far along from cold to as hot as it should ever get, for a colour: cool, warm, then hot.
pub fn warmth(heat: f32) -> f32 {
    (heat / 1.1).clamp(0.0, 1.0)
}

/// The small signs that only show when there is something to say (at most four, the most pressing first), in a row with
/// its left end, middle or right end (`align` 0, 0.5, 1) at `x`.
fn signs(c: &mut Canvas, f: &Frame, x: f32, y: f32, align: f32) {
    let d = f.d;
    let flat = d.tyres.iter().any(|t| *t != Tyre::Good);
    let bursting = d.heat.is_some_and(|h| h.iter().any(|t| t.pressure > SOON));
    let low = |v: Option<f32>, under: f32| v.is_some_and(|v| v < under);
    let list = [
        (flat, if d.tyres.contains(&Tyre::Rim) { "RIM" } else { "FLAT" }, f.p.hot, f.blink()),
        (bursting, "TYRES HOT", f.p.hot, f.blink()),
        (low(d.engine, 0.4), "ENGINE", f.p.hot, f.blink()),
        (low(d.fuel, 0.12), "FUEL", f.p.hot, f.blink()),
        // amber while it is pulled, red once wheels stand still
        (d.handbrake || d.locked.word().is_some(), d.locked.word().unwrap_or("HANDBRAKE"), if d.locked.word().is_some() { f.p.hot } else { WARM }, true),
        (d.nitrous == Some(true), "NITROUS", f.p.b, true),
        (d.drift, "DRIFT", f.p.a, true),
        (d.cruise, "CRUISE", f.p.b, true),
        (d.bulletproof, "BULLETPROOF", f.p.text, true),
        (d.high_beam, "HIGH", f.p.b, true),
        (d.lights && !d.high_beam, "LIGHTS", f.p.dim, true),
        (d.rain, "RAIN", f.p.dim, true),
    ];
    let on: Vec<_> = list.into_iter().filter(|s| s.0).take(4).map(|(_, word, colour, lit)| (word, colour, lit, canvas::width(word, 7.5) + 13.0)).collect();
    let whole: f32 = on.iter().map(|s| s.3 + 5.0).sum::<f32>() - 5.0;
    let mut x = x - whole * align;
    for (word, colour, lit, w) in on {
        let a = if lit { 1.0 } else { 0.35 };
        c.plate(x, y, w, 15.0, 4.0, 0.0, ink(f.p.panel).alpha(0.8));
        c.plate(x, y, w, 15.0, 4.0, 1.0, ink(colour).alpha(0.8 * a));
        c.text(word, (x + w / 2.0, y + 3.9), 7.5, 0.16, 0.0, 0.5, ink(colour).alpha(a));
        x += w + 5.0;
    }
}

/// A blinker arrow pointing left (`dir` -1) or right.
fn arrow(c: &mut Canvas, f: &Frame, at: P, dir: f32, size: f32) {
    let on = if dir < 0.0 { f.d.left } else { f.d.right };
    let k = if on && f.blink() { ink(f.p.b).glow(9.0, 0.6) } else { ink(f.p.line).alpha(if on { 0.9 } else { 0.55 }) };
    let (x, y, s) = (at.0, at.1, size);
    c.path(&[(x - dir * s * 0.35, y - s * 0.5), (x + dir * s * 0.25, y), (x - dir * s * 0.35, y + s * 0.5)], s * 0.26, k);
}

/// The road's limit, as a small sign; hot when over it.
fn limit(c: &mut Canvas, f: &Frame, at: P) {
    let Some(l) = f.d.limit else { return };
    let over = f.speed > l as f32 * 1.05 + 2.0;
    let colour = if over { f.p.hot } else { f.p.dim };
    c.plate(at.0 - 15.0, at.1 - 13.0, 30.0, 26.0, 6.0, 1.6, ink(colour).glow(if over { 8.0 } else { 0.0 }, if over { 0.5 } else { 0.0 }));
    c.text(&l.to_string(), (at.0, at.1 - 5.5), 11.0, 0.15, 0.0, 0.5, ink(if over { f.p.hot } else { f.p.text }));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_dashboard_draws_in_every_colour() {
        let mut dash = Dash::default();
        assert_eq!(crate::tune::GAUGE_STYLES.len() as u32, FIRST + COUNT);
        for style in FIRST..FIRST + COUNT {
            for colours in 0..crate::theme::DASH_COLOURS.len() as u32 {
                let mut d = Data::demo(3.4);
                d.tyres = [Tyre::Good, Tyre::Rim, Tyre::Flat, Tyre::Good];
                d.force = (colours % 2 == 0).then(|| demo_force(3.4));
                (d.engine, d.fuel, d.limit) = (None, Some(0.05), None);
                let c = dash.draw(style, colours, 5, 0.7, &d, 1.0);
                assert!(c.px.iter().any(|p| p[3] > 200), "style {style}");
                assert!(c.px.iter().all(|p| p[0].max(p[1]).max(p[2]) <= p[3].saturating_add(1)));
            }
        }
        // odd readings never panic
        let d = Data { gear: "R".into(), revs: 1.4, speed: 999.0, mps: -80.0, steer: 3.0, g: (9.0, -9.0), slip: [5.0; 4], ..Data::demo(0.0) };
        for style in FIRST..FIRST + COUNT {
            dash.draw(style, 6, 0, 2.5, &d, 5.0);
        }
    }

    #[test]
    fn the_force_meter_stands_under_the_gauge_and_changes_nothing_in_it() {
        let red = crate::meter::Shown { force: -1.0, most: [1.0, 0.3], limit: true };
        for style in FIRST..FIRST + COUNT {
            let with = |force| Dash::default().draw(style, 0, 5, 1.0, &Data { force, ..Data::demo(3.4) }, 1.0).clone();
            let (off, on, limit) = (with(None), with(Some(demo_force(3.4))), with(Some(red)));
            assert_eq!((on.w, on.h), (off.w, off.h + METER as usize));
            assert!(on.px[..off.px.len()] == off.px[..], "style {style}: the gauge itself stays as it was");
            assert!(on.px[off.px.len()..] != limit.px[off.px.len()..]);
        }
    }

    /// Pictures to look at: `DASH_OUT=<folder> cargo test dash_pictures -- --ignored`.
    #[test]
    #[ignore]
    fn dash_pictures() {
        let out = std::path::PathBuf::from(std::env::var("DASH_OUT").unwrap());
        for style in FIRST..FIRST + COUNT {
            for (n, colours) in [(0, 0), (1, 1), (2, 2)] {
                let mut dash = Dash::default();
                let start = 1.0 + n as f32 * 4.0;
                for i in 0..200 {
                    dash.draw(style, colours, 0, 2.0, &Data::demo(start + i as f32 * 0.03), start + i as f32 * 0.03);
                }
                let mut d = Data::demo(start + 200.0 * 0.03);
                d.force = Some(if n == 2 { crate::meter::Shown { force: 1.0, most: [0.4, 1.0], limit: true } } else { demo_force(start + 6.0) });
                if n == 1 {
                    d.heat = Some([0.1, 0.45, 1.1, 0.8].map(|heat| crate::tyre_heat::Tyre { heat, pressure: heat - 0.2 }));
                }
                if n == 2 {
                    d.bulletproof = true;
                    d.tyres[1] = Tyre::Flat;
                    d.drift = true;
                    d.handbrake = true;
                    d.locked = crate::locked::Light::Rears;
                }
                let began = std::time::Instant::now();
                let c = dash.draw(style, colours + if n == 2 { 0 } else { 0 }, 0, 2.0, &d, start + 6.02);
                println!("{} {:?} {}x{}", crate::tune::GAUGE_STYLES[style as usize], began.elapsed(), c.w, c.h);
                let mut ppm = format!("P7\nWIDTH {}\nHEIGHT {}\nDEPTH 4\nMAXVAL 255\nTUPLTYPE RGB_ALPHA\nENDHDR\n", c.w, c.h).into_bytes();
                ppm.extend(c.px.iter().flat_map(|p| [p[2], p[1], p[0], p[3]]));
                std::fs::write(out.join(format!("{style}-{n}.pam")), ppm).unwrap();
            }
        }
    }
}
