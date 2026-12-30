//! The six dashboards.

use super::canvas::{ink, Canvas, P};
use super::{arrow, limit, signs, warmth, Frame, SCOPE_HZ, SCOPE_S, SOON};
use crate::extras::Tyre;
use crate::theme::{mix, Palette, Rgb};
use std::f32::consts::{PI, TAU};

pub fn still(c: &mut Canvas, which: u32, p: &Palette) {
    match which {
        0 => sunrise_still(c, p),
        1 => cockpit_still(c, p),
        2 => orbit_still(c, p),
        3 => circuit_still(c, p),
        4 => pulse_still(c, p),
        _ => blades_still(c, p),
    }
}

pub fn moving(c: &mut Canvas, which: u32, f: &Frame) {
    match which {
        0 => sunrise(c, f),
        1 => cockpit(c, f),
        2 => orbit(c, f),
        3 => circuit(c, f),
        4 => pulse(c, f),
        _ => blades(c, f),
    }
}

/// A dark see-through plate with a thin edge.
fn panel(c: &mut Canvas, p: &Palette, x: f32, y: f32, w: f32, h: f32, cut: f32) {
    c.plate(x, y, w, h, cut, 0.0, ink(p.panel).alpha(0.82));
    c.plate(x, y, w, h, cut, 1.2, ink(p.line).alpha(0.9));
}

fn label(c: &mut Canvas, p: &Palette, s: &str, at: P, align: f32) {
    c.text(s, at, 7.0, 0.15, 0.0, align, ink(p.dim).alpha(0.9));
}

/// An upright or lying bar filled to `v`.
fn meter(c: &mut Canvas, x: f32, y: f32, w: f32, h: f32, v: f32, colour: Rgb, back: Rgb) {
    let v = v.clamp(0.0, 1.0);
    c.bar(x, y, w, h, ink(back).alpha(0.6));
    if v > 0.01 {
        let k = ink(colour).glow(6.0, 0.35);
        if h > w { c.bar(x, y + h * (1.0 - v), w, h * v, k) } else { c.bar(x, y, w * v, h, k) }
    }
}

/// A tyre's colour by its heat: grey, amber, then the one for trouble, the same in every scheme.
fn heat_colour(p: &Palette, heat: f32) -> Rgb {
    let w = warmth(heat) * 2.0;
    if w < 1.0 { mix(p.dim, super::WARM, w) } else { mix(super::WARM, p.hot, w - 1.0) }
}

/// One tyre. `v`: how strongly it shows, 0 to 1; `soon`: about to burst.
#[allow(clippy::too_many_arguments)]
fn tyre(c: &mut Canvas, f: &Frame, x: f32, y: f32, w: f32, h: f32, state: Tyre, colour: Rgb, v: f32, soon: bool) {
    let p = &f.p;
    let (cut, lit) = (w * 0.27, !soon || f.blink());
    match state {
        Tyre::Good => c.plate(x, y, w, h, cut, 0.0, ink(colour).alpha(if lit { 0.35 + 0.6 * v } else { 0.3 }).glow(w * 0.4, 0.4 * v)),
        Tyre::Flat => c.plate(x - w * 0.13, y + h * 0.32, w * 1.27, h * 0.68, cut, 0.0, ink(p.hot).alpha(if f.blink() { 0.95 } else { 0.4 })),
        Tyre::Rim => c.plate(x + w * 0.13, y + h * 0.16, w * 0.73, h * 0.68, w * 0.2, w * 0.147, ink(p.hot).alpha(if f.blink() { 1.0 } else { 0.45 }).glow(w * 0.4, 0.4)),
    }
    c.plate(x, y, w, h, cut, 1.0, ink(if state == Tyre::Good { colour } else { p.hot }).alpha(0.8));
    if f.d.bulletproof {
        c.plate(x - 2.0, y - 2.0, w + 4.0, h + 4.0, cut + 1.0, 1.2, ink(p.text).alpha(0.9));
    }
}

/// The four tyres small, on the dashboards without a place of their own for them: while they heat up, or cannot burst.
const SMALL: (f32, f32) = (24.0, 38.0);
fn small_tyres(c: &mut Canvas, f: &Frame, at: P) {
    if f.d.heat.is_none() && !f.d.bulletproof {
        return;
    }
    let (w, h) = (8.0, 16.0);
    for i in 0..4 {
        let (x, y) = (at.0 + (i % 2) as f32 * (SMALL.0 - w), at.1 + (i / 2) as f32 * (SMALL.1 - h));
        let t = f.d.heat.map_or_else(Default::default, |h| h[i]);
        tyre(c, f, x, y, w, h, f.d.tyres[i], heat_colour(&f.p, t.heat), warmth(t.heat), t.pressure > SOON);
    }
}

// ------------------------------------------------------------------------------------------------ Sunrise
// The sun climbs over the road with the revs; the road runs under you with the speed.

const HORIZON: f32 = 124.0;
const SUN: P = (138.0, 66.0);

fn sunrise_still(c: &mut Canvas, p: &Palette) {
    panel(c, p, 1.0, 1.0, 478.0, 212.0, 22.0);
    // a few stars, always the same ones
    let mut seed = 7u32;
    for _ in 0..26 {
        seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12_345);
        let (x, y) = ((seed >> 8 & 1023) as f32 / 1023.0 * 440.0 + 20.0, (seed >> 18 & 255) as f32 / 255.0 * 92.0 + 12.0);
        c.disc((x, y), 0.6 + (seed >> 28) as f32 / 16.0 * 0.7, ink(p.text).alpha(0.35));
    }
    // hills beyond the road
    for (x, w, h) in [(300.0, 90.0, 22.0), (372.0, 110.0, 32.0), (440.0, 60.0, 18.0)] {
        c.poly(&[(x - w / 2.0, HORIZON), (x - w * 0.12, HORIZON - h), (x + w * 0.1, HORIZON - h * 0.8), (x + w / 2.0, HORIZON)], ink(mix(p.panel, p.line, 0.55)));
    }
}

fn sunrise(c: &mut Canvas, f: &Frame) {
    let p = &f.p;
    // the sun, cut off by the horizon, sliced toward its foot
    let y = HORIZON + 46.0 - 86.0 * f.revs;
    let r = 56.0;
    let low = if f.redline() { p.hot } else { p.a };
    let high = if f.redline() { p.hot } else { mix(p.b, [1.0, 0.95, 0.75], 0.45) };
    let glow = 0.18 + 0.34 * f.revs;
    c.shape([SUN.0 - r, y - r, SUN.0 + r, HORIZON.min(y + r)], ink(low).glow(30.0, glow), |q| {
        let disc = (q.0 - SUN.0).hypot(q.1 - y) - r;
        // slits, wider toward the bottom
        let down = (q.1 - y) / r;
        let slit = if down > 0.0 { let k = (q.1 - y) / 9.0; let at = (k - k.floor() - 0.5).abs() * 9.0; (0.6 + 3.2 * down) - at } else { f32::MIN };
        let below = q.1 - HORIZON;
        let cut = disc.max(below);
        if cut <= 0.0 && slit > 0.0 { slit.min(1.0) * 40.0 } else if below > 0.0 { 99.0 } else { cut }
    }, |q| mix(high, low, (q.1 - (y - r)) / (2.0 * r)));
    // the road: lines to the vanishing point, bands rolling toward you
    let left = 10.0;
    let right = 470.0;
    let bottom = 204.0;
    for i in -9..=16 {
        let foot = SUN.0 + 60.0 + i as f32 * 46.0;
        let top = SUN.0 + 60.0 + i as f32 * 12.0;
        let (mut a, mut b) = ((top, HORIZON), (foot, bottom));
        // kept inside the plate
        for (edge, out) in [(left, true), (right, false)] {
            let past = |q: P| if out { q.0 < edge } else { q.0 > edge };
            if past(a) && past(b) { a = (0.0, 0.0); b = a; break; }
            let cross = |a: P, b: P| (edge, a.1 + (b.1 - a.1) * (edge - a.0) / (b.0 - a.0));
            if past(b) { b = cross(a, b); } else if past(a) { a = cross(b, a); }
        }
        if a != b {
            c.line(a, b, 1.0, ink(p.a).alpha(0.4));
        }
    }
    let roll = (f.road / 6.0).fract();
    for i in 0..9 {
        let z = i as f32 + 1.0 - roll;
        let y = HORIZON + (bottom - HORIZON) / z.max(0.6);
        if y < bottom {
            c.line((left, y), (right, y), 1.0, ink(p.a).alpha((0.75 / z.sqrt()).min(0.7)));
        }
    }
    c.line((left, HORIZON), (right, HORIZON), 1.6, ink(p.a).glow(9.0, 0.55));
    // the gear in the sun, the speed over the hills
    c.text(&f.d.gear, (SUN.0, 58.0), 54.0, 0.13, 0.0, 0.5, ink(p.panel).alpha(0.9).glow(5.0, 0.6));
    c.text(&f.d.gear, (SUN.0, 58.0), 54.0, 0.085, 0.0, 0.5, ink(if f.d.refused || f.d.clutch { p.hot } else { p.text }));
    c.text(&f.speed_text(), (444.0, 38.0), 62.0, 0.12, 0.12, 1.0, ink(p.panel).alpha(0.7).glow(6.0, 0.5));
    c.text(&f.speed_text(), (444.0, 38.0), 62.0, 0.09, 0.12, 1.0, ink(p.text).glow(10.0, 0.16));
    label(c, p, &f.d.unit.to_uppercase(), (446.0, 107.0), 1.0);
    c.text(f.mode(), (SUN.0, 20.0), 8.0, 0.16, 0.0, 0.5, ink(f.gear()).alpha(0.95));
    limit(c, f, (250.0, 90.0));
    arrow(c, f, (92.0, 24.0), -1.0, 14.0);
    arrow(c, f, (184.0, 24.0), 1.0, 14.0);
    small_tyres(c, f, (28.0, 56.0));
    signs(c, f, 466.0, 184.0, 1.0);
}

// ------------------------------------------------------------------------------------------------ Cockpit
// A lopsided rev arc over the speed; pedals and steering on the left, tyres and cornering on the right.

const COCKPIT: P = (320.0, 132.0);
const ARC: (f32, f32) = (PI * 0.93, PI * 2.17);

fn cockpit_still(c: &mut Canvas, p: &Palette) {
    c.shape([188.0, 2.0, 452.0, 224.0], ink(p.panel).alpha(0.82), |q| {
        ((q.0 - COCKPIT.0).hypot(q.1 - COCKPIT.1) - 128.0).max(q.1 - 224.0)
    }, |_| p.panel);
    panel(c, p, 2.0, 66.0, 178.0, 142.0, 18.0);
    panel(c, p, 460.0, 66.0, 178.0, 142.0, 18.0);
    // the plates' links to the dial
    for (a, b) in [((180.0, 100.0), (206.0, 84.0)), ((460.0, 100.0), (434.0, 84.0))] {
        c.line(a, b, 1.2, ink(p.line));
    }
    let n = 11;
    for i in 0..n {
        let s = i as f32 / (n - 1) as f32;
        let a = ARC.0 + (ARC.1 - ARC.0) * s;
        let (r0, r1) = (91.0, 97.0);
        c.line((COCKPIT.0 + r0 * a.cos(), COCKPIT.1 + r0 * a.sin()), (COCKPIT.0 + r1 * a.cos(), COCKPIT.1 + r1 * a.sin()), 1.4, ink(if s > 0.85 { p.hot } else { p.dim }));
    }
    c.arc(COCKPIT, 125.0, 1.2, ARC.0, ARC.1, ink(p.line), false);
    for (s, x) in [("GAS", 31.0), ("BRAKE", 67.0)] {
        label(c, p, s, (x, 192.0), 0.5);
    }
    label(c, p, "STEER", (131.0, 192.0), 0.5);
    label(c, p, "TYRES", (506.0, 192.0), 0.5);
    label(c, p, "G", (590.0, 192.0), 0.5);
    c.arc((131.0, 132.0), 32.0, 1.2, 0.0, TAU, ink(p.line), false);
    for r in [16.0, 32.0] {
        c.arc((590.0, 132.0), r, 1.0, 0.0, TAU, ink(p.line), false);
    }
    c.line((558.0, 132.0), (622.0, 132.0), 0.8, ink(p.line));
    c.line((590.0, 100.0), (590.0, 164.0), 0.8, ink(p.line));
}

fn cockpit(c: &mut Canvas, f: &Frame) {
    let p = &f.p;
    let n = 42;
    let span = ARC.1 - ARC.0;
    for i in 0..n {
        let s = (i as f32 + 0.5) / n as f32;
        let a = ARC.0 + span * s;
        let half = span / n as f32 * 0.36;
        let lit = f.revs >= s;
        // the blocks grow toward the redline
        let w = 9.0 + 9.0 * s;
        let k = if lit { ink(f.rev(s)).glow(5.0, 0.28) } else { ink(p.line).alpha(0.55) };
        c.arc(COCKPIT, 103.0 + w / 2.0, w, a - half, a + half, k, false);
    }
    c.text(&f.d.gear, (320.0, 66.0), 56.0, 0.115, 0.0, 0.5, ink(f.gear()).glow(12.0, 0.3));
    c.text(&f.speed_text(), (320.0, 136.0), 36.0, 0.11, 0.0, 0.5, ink(p.text));
    label(c, p, &f.d.unit.to_uppercase(), (320.0, 179.0), 0.5);
    c.text(&f.d.rpm.to_string(), (320.0, 194.0), 10.0, 0.13, 0.0, 0.5, ink(p.dim));
    c.text(f.mode(), (320.0, 49.0), 8.0, 0.16, 0.0, 0.5, ink(f.gear()));
    // pedals and steering
    meter(c, 24.0, 86.0, 14.0, 96.0, f.d.throttle, p.b, p.line);
    meter(c, 60.0, 86.0, 14.0, 96.0, f.d.brake, p.hot, p.line);
    let a = f.d.steer.clamp(-1.0, 1.0) * PI * 0.75;
    let hub = (131.0, 132.0);
    let to = |ang: f32, r: f32| (hub.0 + r * ang.cos(), hub.1 + r * ang.sin());
    if a.abs() > 0.02 {
        c.arc(hub, 32.0, 3.0, -PI / 2.0 + a.min(0.0), -PI / 2.0 + a.max(0.0), ink(p.a).glow(6.0, 0.4), true);
    }
    for spoke in [0.0, PI / 2.0, PI] {
        c.line(to(a + spoke, 6.0), to(a + spoke, 25.0), 5.0, ink(p.dim));
    }
    c.arc(hub, 25.0, 4.0, 0.0, TAU, ink(p.dim), false);
    // the tyres: cool rolling, hot sliding; with tyre heat on, how hot each one is
    for (i, (x, y)) in [(484.0, 88.0), (514.0, 88.0), (484.0, 138.0), (514.0, 138.0)].into_iter().enumerate() {
        let slip = f.d.slip[i].clamp(0.0, 1.0);
        let (colour, v, soon) = match f.d.heat {
            Some(h) => (heat_colour(p, h[i].heat), warmth(h[i].heat), h[i].pressure > SOON),
            None => (mix(p.b, p.hot, slip), slip, false),
        };
        tyre(c, f, x, y, 15.0, 38.0, f.d.tyres[i], colour, v, soon);
    }
    c.line((506.5, 92.0), (506.5, 172.0), 1.2, ink(p.line));
    let g = |v: f32| (v / 1.2).clamp(-1.0, 1.0) * 30.0;
    // the way a loose weight would swing: out of the corner, back under power
    let dot = (590.0 - g(f.d.g.0), 132.0 + g(f.d.g.1));
    c.line((590.0, 132.0), dot, 2.0, ink(p.a).alpha(0.5));
    c.disc(dot, 4.0, ink(p.a).glow(9.0, 0.6));
    limit(c, f, (252.0, 198.0));
    arrow(c, f, (252.0, 166.0), -1.0, 17.0);
    arrow(c, f, (388.0, 166.0), 1.0, 17.0);
    signs(c, f, 636.0, 210.0, 1.0);
    if let Some(v) = f.d.fuel {
        meter(c, 474.0, 74.0, 64.0, 4.0, v, if v < 0.12 { p.hot } else { p.dim }, p.line);
    }
}

// ------------------------------------------------------------------------------------------------ Orbit
// Rings round the gear: revs outside with a comet at the head, then speed, then gas and brake as two halves.

const ORBIT: P = (138.0, 138.0);

fn orbit_still(c: &mut Canvas, p: &Palette) {
    c.disc(ORBIT, 135.0, ink(p.panel).alpha(0.8));
    c.arc(ORBIT, 135.0, 1.2, 0.0, TAU, ink(p.line), false);
    c.arc(ORBIT, 118.0, 2.0, 0.0, TAU, ink(p.line).alpha(0.8), false);
    c.arc(ORBIT, 98.0, 1.4, 0.0, TAU, ink(p.line).alpha(0.7), false);
    for i in 0..60 {
        let a = i as f32 / 60.0 * TAU;
        let r = if i % 5 == 0 { 108.0 } else { 110.5 };
        c.line((ORBIT.0 + r * a.cos(), ORBIT.1 + r * a.sin()), (ORBIT.0 + 113.0 * a.cos(), ORBIT.1 + 113.0 * a.sin()), 0.9, ink(p.dim).alpha(0.5));
    }
    for (a0, a1) in [(PI * 0.56, PI * 1.44), (-PI * 0.44, PI * 0.44)] {
        c.arc(ORBIT, 80.0, 6.0, a0, a1, ink(p.line).alpha(0.5), true);
    }
}

fn orbit(c: &mut Canvas, f: &Frame) {
    let p = &f.p;
    let top = -PI / 2.0;
    let at = |a: f32, r: f32| (ORBIT.0 + r * a.cos(), ORBIT.1 + r * a.sin());
    // the comet: its tail fades back toward the start
    let head = top + TAU * 0.97 * f.revs;
    let parts = 26;
    let tail = (head - top).min(TAU * 0.8);
    for i in 0..parts {
        let (s0, s1) = (i as f32 / parts as f32, (i + 1) as f32 / parts as f32);
        let a0 = head - tail * (1.0 - s0);
        let fade = 0.12 + 0.88 * s1 * s1;
        c.arc(ORBIT, 118.0, 3.0 + 6.0 * s1, a0, head - tail * (1.0 - s1) + 0.004, ink(f.rev(f.revs * s1)).alpha(fade), false);
    }
    c.disc(at(head, 118.0), 7.0, ink(if f.redline() { p.hot } else { p.text }).glow(18.0, 0.75));
    // speed: once round is 200 mph or 320 km/h
    let round = if f.d.unit == "mph" { 200.0 } else { 320.0 };
    let v = top + TAU * (f.speed / round).clamp(0.0, 0.999);
    c.arc(ORBIT, 98.0, 3.0, top, v, ink(p.b).glow(5.0, 0.3), true);
    c.disc(at(v, 98.0), 4.6, ink(p.b).glow(9.0, 0.6));
    if let Some(l) = f.d.limit {
        let a = top + TAU * (l as f32 / round).clamp(0.0, 0.999);
        c.line(at(a, 91.0), at(a, 105.0), 2.4, ink(p.hot));
    }
    // brake on the left half, gas on the right, both filling from the foot
    let (g, b) = (f.d.throttle.clamp(0.0, 1.0), f.d.brake.clamp(0.0, 1.0));
    if g > 0.01 {
        c.arc(ORBIT, 80.0, 6.0, PI * 0.44 - PI * 0.88 * g, PI * 0.44, ink(p.a).glow(6.0, 0.35), true);
    }
    if b > 0.01 {
        c.arc(ORBIT, 80.0, 6.0, PI * 0.56, PI * 0.56 + PI * 0.88 * b, ink(p.hot).glow(6.0, 0.35), true);
    }
    c.text(&f.d.gear, (138.0, 88.0), 58.0, 0.11, 0.0, 0.5, ink(f.gear()).glow(12.0, 0.3));
    c.text(&f.speed_text(), (138.0, 158.0), 25.0, 0.115, 0.0, 0.5, ink(p.text));
    label(c, p, &f.d.unit.to_uppercase(), (138.0, 189.0), 0.5);
    c.text(f.mode(), (138.0, 75.0), 7.0, 0.16, 0.0, 0.5, ink(f.gear()).alpha(0.9));
    arrow(c, f, (89.0, 172.0), -1.0, 14.0);
    arrow(c, f, (187.0, 172.0), 1.0, 14.0);
    small_tyres(c, f, (174.0, 101.0));
    signs(c, f, 138.0, 268.0, 0.5);
}

// ------------------------------------------------------------------------------------------------ Circuit
// A printed board: the revs run along the traces from the gear's chip to the speed's, sparks with the gas.

const LANES: usize = 9;

/// Trace `i` from chip to chip, with its two bends.
fn trace(i: usize) -> [P; 4] {
    let k = i as f32 - (LANES as f32 - 1.0) / 2.0;
    let (y0, y1) = (82.0 + k * 8.5, 82.0 + k * 14.5);
    let bend = 150.0 + k.abs() * 5.0;
    let rise = (y1 - y0).abs();
    let back = 446.0 - k.abs() * 5.0;
    [(122.0, y0), (bend, y0), (bend + rise, y1), (back - rise, y1)]
}
fn trace_end(i: usize) -> [P; 2] {
    let k = i as f32 - (LANES as f32 - 1.0) / 2.0;
    let y0 = 82.0 + k * 8.5;
    [(446.0 - k.abs() * 5.0, y0), (468.0, y0)]
}
fn lane(i: usize) -> Vec<P> {
    trace(i).into_iter().chain(trace_end(i)).collect()
}

/// The first part of a path, up to `share` of its length, and the point it ends at.
fn along(path: &[P], share: f32) -> (Vec<P>, P) {
    let len: f32 = path.windows(2).map(|w| (w[1].0 - w[0].0).hypot(w[1].1 - w[0].1)).sum();
    let mut left = len * share.clamp(0.0, 1.0);
    let mut out = vec![path[0]];
    for w in path.windows(2) {
        let l = (w[1].0 - w[0].0).hypot(w[1].1 - w[0].1);
        if left <= l {
            let t = left / l.max(1e-6);
            let q = (w[0].0 + (w[1].0 - w[0].0) * t, w[0].1 + (w[1].1 - w[0].1) * t);
            out.push(q);
            return (out, q);
        }
        left -= l;
        out.push(w[1]);
    }
    (out, path[path.len() - 1])
}

fn circuit_still(c: &mut Canvas, p: &Palette) {
    panel(c, p, 1.0, 1.0, 598.0, 162.0, 16.0);
    for i in 0..LANES {
        let path = lane(i);
        c.path(&path, 3.4, ink(p.line).alpha(0.75));
        for q in [path[0], path[path.len() - 1]] {
            c.disc(q, 3.0, ink(p.dim).alpha(0.8));
        }
    }
    // the chips, with their legs, and the board's small parts
    for (x, w) in [(24.0, 90.0), (476.0, 104.0)] {
        for i in 0..7 {
            let lx = x + 10.0 + i as f32 * (w - 20.0) / 6.0;
            c.bar(lx - 2.0, 26.0, 4.0, 112.0, ink(p.dim).alpha(0.45));
        }
        c.plate(x, 34.0, w, 96.0, 8.0, 0.0, ink(mix(p.panel, [0.0; 3], 0.45)));
        c.plate(x, 34.0, w, 96.0, 8.0, 1.4, ink(p.dim).alpha(0.8));
        c.disc((x + 10.0, 44.0), 2.0, ink(p.dim));
    }
    for (x, y) in [(150.0, 20.0), (446.0, 20.0), (150.0, 146.0), (446.0, 146.0)] {
        c.arc((x, y), 4.0, 2.0, 0.0, TAU, ink(p.line), false);
    }
}

fn circuit(c: &mut Canvas, f: &Frame) {
    let p = &f.p;
    for i in 0..LANES {
        let k = (i as f32 - (LANES as f32 - 1.0) / 2.0).abs();
        // the middle leads, the outer ones follow
        let share = (f.revs * 1.16 - k * 0.04).clamp(0.0, 1.0);
        let path = lane(i);
        if share > 0.02 {
            let (lit, end) = along(&path, share);
            c.path(&lit, 3.0, ink(f.rev(f.revs - k * 0.03)).glow(4.0, 0.22));
            c.disc(end, 3.6, ink(p.text).glow(9.0, 0.6));
            // sparks run along what is lit, more and quicker with the gas
            if f.d.throttle > 0.1 {
                let run = (f.t * (0.7 + 1.1 * f.d.throttle) + i as f32 * 0.37).fract();
                let (_, q) = along(&path, run * share);
                c.disc(q, 2.0, ink([1.0; 3]).alpha(f.d.throttle).glow(6.0, 0.6));
            }
        }
    }
    c.text(&f.d.gear, (69.0, 52.0), 46.0, 0.12, 0.0, 0.5, ink(f.gear()).glow(10.0, 0.35));
    c.text(f.mode(), (69.0, 111.0), 8.0, 0.16, 0.0, 0.5, ink(f.gear()));
    c.text(&f.speed_text(), (528.0, 58.0), 33.0, 0.12, 0.0, 0.5, ink(p.text).glow(8.0, 0.18));
    label(c, p, &f.d.unit.to_uppercase(), (528.0, 101.0), 0.5);
    c.text(&f.d.rpm.to_string(), (528.0, 114.0), 8.5, 0.14, 0.0, 0.5, ink(p.dim));
    if f.d.brake > 0.02 {
        meter(c, 200.0, 151.0, 200.0, 3.0, f.d.brake, p.hot, p.line);
    }
    arrow(c, f, (36.0, 15.0), -1.0, 13.0);
    arrow(c, f, (564.0, 15.0), 1.0, 13.0);
    small_tyres(c, f, (120.0, 6.0));
    signs(c, f, 300.0, 6.0, 0.5);
}

// ------------------------------------------------------------------------------------------------ Pulse
// A scope: the last six seconds of gas, brake and steering.

const SCOPE: (f32, f32, f32, f32) = (206.0, 22.0, 338.0, 104.0);

fn pulse_still(c: &mut Canvas, p: &Palette) {
    panel(c, p, 1.0, 1.0, 558.0, 162.0, 18.0);
    let (x, y, w, h) = SCOPE;
    c.plate(x - 6.0, y - 6.0, w + 12.0, h + 12.0, 8.0, 0.0, ink([0.0; 3]).alpha(0.35));
    for i in 0..=6 {
        let gx = x + w * i as f32 / 6.0;
        c.line((gx, y), (gx, y + h), 0.7, ink(p.line).alpha(0.7));
    }
    for i in 0..=4 {
        let gy = y + h * i as f32 / 4.0;
        c.line((x, gy), (x + w, gy), if i == 2 { 1.1 } else { 0.7 }, ink(p.line).alpha(0.7));
    }
    c.line((194.0, 18.0), (194.0, 146.0), 1.0, ink(p.line));
}

fn pulse(c: &mut Canvas, f: &Frame) {
    let p = &f.p;
    let (x, y, w, h) = SCOPE;
    let full = SCOPE_S * SCOPE_HZ;
    let n = f.scope.len();
    let sx = |i: usize| x + w - (n - 1 - i) as f32 / (full - 1.0) * w;
    // short pieces: each is drawn over its own small box
    let mut wave = |get: &dyn Fn(&super::Moment) -> f32, k: super::canvas::Ink, width: f32| {
        let pts: Vec<P> = f.scope.iter().enumerate().step_by(2).map(|(i, m)| (sx(i), get(m))).collect();
        for part in pts.windows(2) {
            // older is fainter
            let age = 0.25 + 0.75 * ((part[1].0 - x) / w).clamp(0.0, 1.0);
            c.line(part[0], part[1], width, k.alpha(age));
        }
    };
    wave(&|m| y + h * (0.5 + 0.48 * m.steer.clamp(-1.0, 1.0)), ink(p.dim), 1.3);
    wave(&|m| y + h * (1.0 - m.brake.clamp(0.0, 1.0)), ink(p.hot).glow(4.0, 0.18), 2.0);
    wave(&|m| y + h * (1.0 - m.throttle.clamp(0.0, 1.0)), ink(p.a).glow(5.0, 0.22), 2.4);
    if let Some(m) = f.scope.back() {
        for (v, k) in [(1.0 - m.brake, p.hot), (1.0 - m.throttle, p.a)] {
            c.disc((x + w, y + h * v.clamp(0.0, 1.0)), 3.6, ink(k).glow(9.0, 0.6));
        }
    }
    // the revs under it, as a row of ticks
    let ticks = 48;
    for i in 0..ticks {
        let s = (i as f32 + 0.5) / ticks as f32;
        let lit = f.revs >= s;
        let tx = x + w * s;
        let tall = if lit { 11.0 } else { 6.0 };
        c.bar(tx - 1.7, 151.0 - tall, 3.4, tall, if lit { ink(f.rev(s)).glow(3.0, 0.25) } else { ink(p.line) });
    }
    c.text(&f.d.gear, (52.0, 36.0), 58.0, 0.115, 0.0, 0.5, ink(f.gear()).glow(12.0, 0.3));
    c.text(f.mode(), (52.0, 106.0), 7.5, 0.16, 0.0, 0.5, ink(f.gear()));
    c.text(&f.speed_text(), (184.0, 44.0), 36.0, 0.115, 0.0, 1.0, ink(p.text));
    label(c, p, &f.d.unit.to_uppercase(), (184.0, 90.0), 1.0);
    limit(c, f, (112.0, 113.0));
    arrow(c, f, (30.0, 18.0), -1.0, 14.0);
    arrow(c, f, (166.0, 18.0), 1.0, 14.0);
    small_tyres(c, f, (154.0, 108.0));
    signs(c, f, 210.0, 26.0, 0.0);
}

// ------------------------------------------------------------------------------------------------ Blades
// Leaning blades that rise with the revs, the numbers cut into the space over them. No plate behind.

fn blade(i: usize, n: usize) -> [P; 4] {
    let s = i as f32 / (n - 1) as f32;
    let h = 26.0 + 72.0 * s * s;
    let x = 112.0 + i as f32 * 22.4;
    let (foot, lean) = (126.0, 0.32);
    [(x + h * lean, foot - h), (x + h * lean + 15.0, foot - h), (x + 15.0, foot), (x, foot)]
}
const BLADES: usize = 18;

fn blades_still(c: &mut Canvas, p: &Palette) {
    for i in 0..BLADES {
        c.poly(&blade(i, BLADES), ink(p.panel).alpha(0.72));
        let b = blade(i, BLADES);
        c.path(&[b[3], b[0], b[1], b[2], b[3]], 1.0, ink(if i + 3 > BLADES { p.hot } else { p.line }).alpha(0.8));
    }
    c.poly(&[(30.0, 22.0), (112.0, 22.0), (86.0, 126.0), (4.0, 126.0)], ink(p.panel).alpha(0.86));
    c.path(&[(30.0, 22.0), (112.0, 22.0), (86.0, 126.0), (4.0, 126.0), (30.0, 22.0)], 1.4, ink(p.line));
    c.poly(&[(112.0, 14.0), (326.0, 14.0), (312.0, 70.0), (98.0, 70.0)], ink(p.panel).alpha(0.6));
}

fn blades(c: &mut Canvas, f: &Frame) {
    let p = &f.p;
    for i in 0..BLADES {
        let s = (i as f32 + 1.0) / BLADES as f32;
        let fill = ((f.revs - (s - 1.0 / BLADES as f32)) * BLADES as f32).clamp(0.0, 1.0);
        if fill <= 0.0 {
            break;
        }
        let b = blade(i, BLADES);
        // the last one lit is still rising
        let up = |foot: P, top: P| (foot.0 + (top.0 - foot.0) * fill, foot.1 + (top.1 - foot.1) * fill);
        c.poly(&[up(b[3], b[0]), up(b[2], b[1]), b[2], b[3]], ink(f.rev(s)).alpha(0.95).glow(7.0, 0.3));
    }
    c.text(&f.d.gear, (54.0, 40.0), 58.0, 0.12, 0.25, 0.5, ink(f.gear()).glow(12.0, 0.3));
    c.text(f.mode(), (47.0, 108.0), 7.5, 0.16, 0.25, 0.5, ink(f.gear()));
    c.text(&f.speed_text(), (226.0, 22.0), 40.0, 0.115, 0.25, 1.0, ink(p.text).glow(8.0, 0.2));
    label(c, p, &f.d.unit.to_uppercase(), (246.0, 54.0), 0.0);
    c.text(&f.d.rpm.to_string(), (250.0, 24.0), 11.0, 0.13, 0.25, 0.0, ink(p.dim));
    limit(c, f, (24.0, 12.0 + 4.0));
    arrow(c, f, (62.0, 12.0), -1.0, 13.0);
    arrow(c, f, (92.0, 12.0), 1.0, 13.0);
    // gas and brake along the foot
    let foot = 133.0;
    meter(c, 112.0, foot, 196.0, 4.0, f.d.throttle, p.b, p.line);
    meter(c, 316.0, foot, 196.0, 4.0, f.d.brake, p.hot, p.line);
    if f.d.heat.is_some() || f.d.bulletproof {
        panel(c, p, 336.0, 20.0, 40.0, 50.0, 6.0);
    }
    small_tyres(c, f, (344.0, 26.0));
    signs(c, f, 558.0, 1.0, 1.0);
}
