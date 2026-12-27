//! A small drawing surface with smooth edges, see-through colour and glow, for the dashboards (Windows' own GDI has
//! none of these). Plain Rust: the same code draws in the game and in the tests.

use crate::theme::Rgb;

/// Blue, green, red, alpha, already multiplied by the alpha (what a layered window takes).
#[derive(Clone, Debug, Default)]
pub struct Canvas {
    pub w: usize,
    pub h: usize,
    pub px: Vec<[u8; 4]>,
    /// Pixels per design unit.
    pub scale: f32,
}

/// How a shape is filled: a colour, its opacity, and a glow around it (reach in design units, strength 0..1).
#[derive(Clone, Copy, Debug)]
pub struct Ink {
    pub c: Rgb,
    pub a: f32,
    pub reach: f32,
    pub glow: f32,
}

pub fn ink(c: Rgb) -> Ink {
    Ink { c, a: 1.0, reach: 0.0, glow: 0.0 }
}

impl Ink {
    pub fn alpha(self, a: f32) -> Ink {
        Ink { a, ..self }
    }
    pub fn glow(self, reach: f32, glow: f32) -> Ink {
        Ink { reach, glow, ..self }
    }
}

pub type P = (f32, f32);

/// The distance from a point to a line's middle.
fn to_line(p: P, a: P, b: P) -> f32 {
    let (px, py, bx, by) = (p.0 - a.0, p.1 - a.1, b.0 - a.0, b.1 - a.1);
    let t = ((px * bx + py * by) / (bx * bx + by * by).max(1e-6)).clamp(0.0, 1.0);
    let (dx, dy) = (px - bx * t, py - by * t);
    (dx * dx + dy * dy).sqrt()
}

impl Canvas {
    pub fn new(w: f32, h: f32, scale: f32) -> Canvas {
        let (pw, ph) = ((w * scale).ceil().max(1.0) as usize, (h * scale).ceil().max(1.0) as usize);
        Canvas { w: pw, h: ph, px: vec![[0; 4]; pw * ph], scale }
    }

    #[inline]
    fn blend(&mut self, i: usize, c: Rgb, a: f32) {
        let a = a.clamp(0.0, 1.0);
        let p = &mut self.px[i];
        let keep = 1.0 - a;
        for (k, v) in [c[2], c[1], c[0], 1.0].into_iter().enumerate() {
            p[k] = (v * a * 255.0 + f32::from(p[k]) * keep + 0.5) as u8;
        }
    }

    /// Fills where `d` (the distance to the shape's edge in design units, negative inside) says, within the box
    /// `x0, y0, x1, y1`; `colour` can change across it.
    pub fn shape(&mut self, b: [f32; 4], k: Ink, d: impl Fn(P) -> f32, colour: impl Fn(P) -> Rgb) {
        self.spans(b, k, |_, _| [(b[0], b[2]), (0.0, 0.0)], d, colour);
    }

    /// [`shape`](Self::shape), where only two stretches of each row can be touched: `row` gives them for a height and the
    /// glow's reach (the reach is added to the ends here).
    fn spans(&mut self, b: [f32; 4], k: Ink, row: impl Fn(f32, f32) -> [(f32, f32); 2], d: impl Fn(P) -> f32, colour: impl Fn(P) -> Rgb) {
        let s = self.scale;
        let pad = k.reach + 1.0 / s;
        let clip = |v: f32, hi: usize| (v * s).clamp(0.0, hi as f32) as usize;
        let (y0, y1) = (clip(b[1] - pad, self.h), clip(b[3] + pad + 1.0 / s, self.h));
        for y in y0..y1 {
            let py = (y as f32 + 0.5) / s;
            let mut from = 0;
            for (a, z) in row(py, pad).into_iter().filter(|r| r.1 > r.0) {
                let (x0, x1) = (clip(a - pad, self.w).max(from), clip(z + pad + 1.0 / s, self.w));
                from = from.max(x1);
                for x in x0..x1 {
                    let p = ((x as f32 + 0.5) / s, py);
                    let e = d(p);
                    if e > pad {
                        continue;
                    }
                    let solid = (0.5 - e * s).clamp(0.0, 1.0);
                    let halo = if k.glow > 0.0 && e > 0.0 { k.glow * (1.0 - (e / k.reach).min(1.0)).powi(3) } else { 0.0 };
                    let a = k.a * solid.max(halo);
                    if a > 0.003 {
                        self.blend(y * self.w + x, colour(p), a);
                    }
                }
            }
        }
    }

    pub fn line(&mut self, a: P, b: P, width: f32, k: Ink) {
        let r = width / 2.0;
        let row = |y: f32, reach: f32| {
            // the stretch of the line near this row
            let (dy, near) = (b.1 - a.1, r + reach);
            let (t0, t1) = if dy.abs() < 1e-4 { (0.0, 1.0) } else { ((y - near - a.1) / dy, (y + near - a.1) / dy) };
            let x = |t: f32| a.0 + (b.0 - a.0) * t.clamp(0.0, 1.0);
            [(x(t0).min(x(t1)) - r, x(t0).max(x(t1)) + r), (0.0, 0.0)]
        };
        self.spans([a.0.min(b.0) - r, a.1.min(b.1) - r, a.0.max(b.0) + r, a.1.max(b.1) + r], k, row, |p| to_line(p, a, b) - r, |_| k.c);
    }

    /// A line through several points, each pixel once (no darker joints).
    pub fn path(&mut self, pts: &[P], width: f32, k: Ink) {
        if pts.len() < 2 {
            return;
        }
        let r = width / 2.0;
        let f = |i: fn(&P) -> f32, m: fn(f32, f32) -> f32, z: f32| pts.iter().map(i).fold(z, m);
        let b = [f(|p| p.0, f32::min, f32::MAX) - r, f(|p| p.1, f32::min, f32::MAX) - r, f(|p| p.0, f32::max, f32::MIN) + r, f(|p| p.1, f32::max, f32::MIN) + r];
        self.shape(b, k, |p| pts.windows(2).map(|w| to_line(p, w[0], w[1])).fold(f32::MAX, f32::min) - r, |_| k.c);
    }

    pub fn disc(&mut self, c: P, r: f32, k: Ink) {
        self.shape([c.0 - r, c.1 - r, c.0 + r, c.1 + r], k, |p| (p.0 - c.0).hypot(p.1 - c.1) - r, |_| k.c);
    }

    /// An arc of a ring: from angle `a0` to `a1` (radians, clockwise from three o'clock, `a1 > a0`), round ends or square.
    pub fn arc(&mut self, c: P, r: f32, width: f32, a0: f32, a1: f32, k: Ink, round: bool) {
        let half = ((a1 - a0) / 2.0).clamp(0.0, std::f32::consts::PI);
        if half <= 0.0 {
            return;
        }
        let mid = (a0 + a1) / 2.0;
        let (mc, ms, hc, hs) = (mid.cos(), mid.sin(), half.cos(), half.sin());
        let full = half >= std::f32::consts::PI - 1e-3;
        let w = width / 2.0;
        // the box: the two ends, and the ring's far points the arc passes
        let mut b = [f32::MAX, f32::MAX, f32::MIN, f32::MIN];
        let mut take = |a: f32| {
            let (x, y) = (c.0 + r * a.cos(), c.1 + r * a.sin());
            b = [b[0].min(x), b[1].min(y), b[2].max(x), b[3].max(y)];
        };
        take(a0);
        take(a1);
        for q in -8..=12 {
            let a = q as f32 * std::f32::consts::FRAC_PI_2;
            if a > a0 && a < a1 {
                take(a);
            }
        }
        let bx = [b[0] - w, b[1] - w, b[2] + w, b[3] + w];
        let row = |y: f32, reach: f32| {
            // the ring's two sides, without the empty middle
            let dy = y - c.1;
            let chord = |r: f32| (r * r - dy * dy).max(0.0).sqrt();
            let hole = chord((r - w - reach).max(0.0));
            let out = chord(r + w + reach);
            let gap = if hole > reach { hole + reach } else { 0.0 };
            [((c.0 - out).max(bx[0]), (c.0 - gap).min(bx[2])), ((c.0 + gap).max(bx[0]), (c.0 + out).min(bx[2]))]
        };
        self.spans(bx, k, row, |p| {
            let (dx, dy) = (p.0 - c.0, p.1 - c.1);
            let len = (dx * dx + dy * dy).sqrt();
            let ring = (len - r).abs() - w;
            if full {
                return ring;
            }
            // along the arc's middle, and across it (folded: both ends are one)
            let (along, across) = (dx * mc + dy * ms, (dy * mc - dx * ms).abs());
            // len * sin(angle from the middle - half): inside the wedge when not above 0
            let past = across * hc - along * hs;
            if past <= 0.0 {
                return if round { ring } else { ring.max(past) };
            }
            if round { (along - r * hc).hypot(across - r * hs) - w } else { ring.max(past) }
        }, |_| k.c);
    }

    /// A box with cut corners (`cut` design units); `border` > 0 draws only its outline that wide.
    pub fn plate(&mut self, x: f32, y: f32, w: f32, h: f32, cut: f32, border: f32, k: Ink) {
        let (cx, cy, hw, hh) = (x + w / 2.0, y + h / 2.0, w / 2.0, h / 2.0);
        self.shape([x, y, x + w, y + h], k, |p| {
            let (dx, dy) = ((p.0 - cx).abs(), (p.1 - cy).abs());
            let corner = (dx + dy - (hw + hh - cut)) * std::f32::consts::FRAC_1_SQRT_2;
            let d = (dx - hw).max(dy - hh).max(corner);
            if border > 0.0 { (d + border / 2.0).abs() - border / 2.0 } else { d }
        }, |_| k.c);
    }

    pub fn bar(&mut self, x: f32, y: f32, w: f32, h: f32, k: Ink) {
        self.plate(x, y, w, h, 0.0, 0.0, k);
    }

    /// Any shape with straight sides that bulges outwards, points clockwise.
    pub fn poly(&mut self, pts: &[P], k: Ink) {
        let f = |i: fn(&P) -> f32, m: fn(f32, f32) -> f32, z: f32| pts.iter().map(i).fold(z, m);
        let b = [f(|p| p.0, f32::min, f32::MAX), f(|p| p.1, f32::min, f32::MAX), f(|p| p.0, f32::max, f32::MIN), f(|p| p.1, f32::max, f32::MIN)];
        self.shape(b, k, |p| {
            let mut d = f32::MIN;
            for i in 0..pts.len() {
                let (a, b) = (pts[i], pts[(i + 1) % pts.len()]);
                let (ex, ey) = (b.0 - a.0, b.1 - a.1);
                let l = ex.hypot(ey).max(1e-6);
                d = d.max(((p.0 - a.0) * ey - (p.1 - a.1) * ex) / l);
            }
            d
        }, |_| k.c);
    }

    // ---- lettering: our own, in strokes

    /// Text `size` high (capitals), its strokes `weight` of the height, leaning by `lean` (0 upright). `at` is its left
    /// (`align` 0), middle (0.5) or right (1) end, and its top.
    pub fn text(&mut self, s: &str, at: P, size: f32, weight: f32, lean: f32, align: f32, k: Ink) {
        let u = size / 6.0;
        let mut x = at.0 - width(s, size) * align;
        for ch in s.chars() {
            let (adv, strokes) = glyph(ch);
            let pts: Vec<Vec<P>> = strokes.iter().map(|st| st.iter().map(|&(gx, gy)| (x + gx * u + (6.0 - gy) * u * lean, at.1 + gy * u)).collect()).collect();
            let r = size * weight / 2.0;
            if !pts.is_empty() {
                let b = [x - r, at.1 - r, x + 4.0 * u + 6.0 * u * lean + r, at.1 + size + r + u];
                self.shape(b, k, |p| pts.iter().flat_map(|st| st.windows(2)).map(|w| to_line(p, w[0], w[1])).fold(f32::MAX, f32::min) - r, |_| k.c);
            }
            x += adv * u;
        }
    }
}

/// How wide [`Canvas::text`] draws `s` at `size`.
pub fn width(s: &str, size: f32) -> f32 {
    let u = size / 6.0;
    (s.chars().map(|c| glyph(c).0).sum::<f32>() - GAP).max(0.0) * u
}

const GAP: f32 = 1.9;

type Strokes = &'static [&'static [P]];

/// A character on a grid 4 wide and 6 high: how far to the next one, and its strokes. Corners are cut, like the plates.
#[rustfmt::skip]
fn glyph(c: char) -> (f32, Strokes) {
    let s: Strokes = match c.to_ascii_uppercase() {
        '0' | 'O' => &[&[(1.,0.),(3.,0.),(4.,1.),(4.,5.),(3.,6.),(1.,6.),(0.,5.),(0.,1.),(1.,0.)]],
        '1' => return (2.0 + GAP, &[&[(0.2,1.2),(1.6,0.),(1.6,6.)]]),
        '2' => &[&[(0.,1.),(1.,0.),(3.,0.),(4.,1.),(4.,2.4),(0.,6.),(4.,6.)]],
        '3' => &[&[(0.,0.),(3.,0.),(4.,1.),(4.,2.),(3.,2.9),(4.,3.8),(4.,5.),(3.,6.),(0.,6.)],&[(1.2,2.9),(3.,2.9)]],
        '4' => &[&[(3.1,6.),(3.1,0.),(0.,4.2),(4.2,4.2)]],
        '5' => &[&[(4.,0.),(0.,0.),(0.,2.6),(3.,2.6),(4.,3.6),(4.,5.),(3.,6.),(0.,6.)]],
        '6' => &[&[(3.6,0.),(1.4,0.),(0.,1.6),(0.,5.),(1.,6.),(3.,6.),(4.,5.),(4.,3.6),(3.,2.7),(0.,2.7)]],
        '7' => &[&[(0.,0.),(4.,0.),(1.5,6.)]],
        '8' => &[&[(1.,0.),(3.,0.),(4.,1.),(4.,1.9),(3.,2.9),(1.,2.9),(0.,1.9),(0.,1.),(1.,0.)],&[(1.,2.9),(0.,3.9),(0.,5.),(1.,6.),(3.,6.),(4.,5.),(4.,3.9),(3.,2.9)]],
        '9' => &[&[(0.4,6.),(2.6,6.),(4.,4.4),(4.,1.),(3.,0.),(1.,0.),(0.,1.),(0.,2.4),(1.,3.3),(4.,3.3)]],
        'A' => &[&[(0.,6.),(0.,1.6),(1.6,0.),(2.4,0.),(4.,1.6),(4.,6.)],&[(0.,3.8),(4.,3.8)]],
        'B' => &[&[(0.,0.),(3.,0.),(3.8,0.8),(3.8,2.1),(3.,2.9),(4.,3.9),(4.,5.),(3.,6.),(0.,6.),(0.,0.)],&[(0.,2.9),(3.,2.9)]],
        'C' => &[&[(4.,0.),(1.2,0.),(0.,1.2),(0.,4.8),(1.2,6.),(4.,6.)]],
        'D' => &[&[(0.,0.),(2.8,0.),(4.,1.2),(4.,4.8),(2.8,6.),(0.,6.),(0.,0.)]],
        'E' => &[&[(4.,0.),(0.,0.),(0.,6.),(4.,6.)],&[(0.,2.9),(3.2,2.9)]],
        'F' => &[&[(4.,0.),(0.,0.),(0.,6.)],&[(0.,2.9),(3.2,2.9)]],
        'G' => &[&[(4.,0.),(1.2,0.),(0.,1.2),(0.,4.8),(1.2,6.),(4.,6.),(4.,3.2),(2.2,3.2)]],
        'H' => &[&[(0.,0.),(0.,6.)],&[(4.,0.),(4.,6.)],&[(0.,2.9),(4.,2.9)]],
        'I' => return (GAP, &[&[(0.,0.),(0.,6.)]]),
        'J' => &[&[(4.,0.),(4.,4.8),(2.8,6.),(1.2,6.),(0.,4.8)]],
        'K' => &[&[(0.,0.),(0.,6.)],&[(4.,0.),(0.,3.3)],&[(1.6,2.),(4.,6.)]],
        'L' => &[&[(0.,0.),(0.,6.),(3.8,6.)]],
        'M' => &[&[(0.,6.),(0.,0.),(2.,2.6),(4.,0.),(4.,6.)]],
        'N' => &[&[(0.,6.),(0.,0.),(4.,6.),(4.,0.)]],
        'P' => &[&[(0.,6.),(0.,0.),(3.,0.),(4.,1.),(4.,2.4),(3.,3.4),(0.,3.4)]],
        'Q' => &[&[(1.,0.),(3.,0.),(4.,1.),(4.,5.),(3.,6.),(1.,6.),(0.,5.),(0.,1.),(1.,0.)],&[(2.6,4.4),(4.2,6.4)]],
        'R' => &[&[(0.,6.),(0.,0.),(3.,0.),(4.,1.),(4.,2.4),(3.,3.4),(0.,3.4)],&[(2.2,3.4),(4.,6.)]],
        'S' => &[&[(4.,0.),(1.,0.),(0.,1.),(0.,2.),(1.,2.9),(3.,2.9),(4.,3.9),(4.,5.),(3.,6.),(0.,6.)]],
        'T' => &[&[(0.,0.),(4.,0.)],&[(2.,0.),(2.,6.)]],
        'U' => &[&[(0.,0.),(0.,4.8),(1.2,6.),(2.8,6.),(4.,4.8),(4.,0.)]],
        'V' => &[&[(0.,0.),(2.,6.),(4.,0.)]],
        'W' => &[&[(0.,0.),(0.8,6.),(2.,2.6),(3.2,6.),(4.,0.)]],
        'X' => &[&[(0.,0.),(4.,6.)],&[(4.,0.),(0.,6.)]],
        'Y' => &[&[(0.,0.),(2.,3.),(4.,0.)],&[(2.,3.),(2.,6.)]],
        'Z' => &[&[(0.,0.),(4.,0.),(0.,6.),(4.,6.)]],
        '-' => &[&[(0.6,3.),(3.4,3.)]],
        '+' => &[&[(0.4,3.),(3.6,3.)],&[(2.,1.4),(2.,4.6)]],
        '/' => &[&[(3.6,0.),(0.4,6.)]],
        '.' => return (GAP, &[&[(0.,5.9),(0.,6.)]]),
        ':' => return (GAP, &[&[(0.,1.7),(0.,1.8)],&[(0.,4.5),(0.,4.6)]]),
        '%' => &[&[(3.8,0.),(0.2,6.)],&[(0.4,0.6),(0.5,0.7)],&[(3.5,5.3),(3.6,5.4)]],
        _ => return (2.6, &[]),
    };
    (4.0 + GAP, s)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn alpha(c: &Canvas, x: f32, y: f32) -> u8 {
        c.px[(y * c.scale) as usize * c.w + (x * c.scale) as usize][3]
    }

    #[test]
    fn shapes_land_where_they_should() {
        let mut c = Canvas::new(100.0, 100.0, 1.0);
        c.arc((50.0, 50.0), 40.0, 6.0, 0.0, std::f32::consts::PI, ink([1.0; 3]), false);
        assert_eq!(alpha(&c, 50.0, 90.0), 255, "clockwise from the right: the bottom half");
        assert_eq!(alpha(&c, 50.0, 10.0), 0);
        assert_eq!(alpha(&c, 50.0, 50.0), 0);
        let mut c = Canvas::new(100.0, 100.0, 1.0);
        c.arc((50.0, 50.0), 40.0, 6.0, -4.0, 0.7, ink([1.0; 3]), true);
        assert_eq!(alpha(&c, 50.0, 10.0), 255, "a long one over the top");
        assert_eq!(alpha(&c, 50.0, 90.0), 0);
        let mut c = Canvas::new(100.0, 100.0, 1.0);
        c.poly(&[(20.0, 20.0), (80.0, 20.0), (80.0, 80.0), (20.0, 80.0)], ink([1.0; 3]));
        assert_eq!((alpha(&c, 50.0, 50.0), alpha(&c, 10.0, 50.0)), (255, 0));
        c.disc((200.0, -50.0), 10.0, ink([1.0; 3])); // off the canvas: nothing, and no panic
    }

    #[test]
    fn colour_never_outshines_its_alpha() {
        let mut c = Canvas::new(60.0, 60.0, 1.5);
        c.disc((30.0, 30.0), 10.0, ink([1.0, 0.5, 0.2]).glow(18.0, 0.7).alpha(0.8));
        c.text("R 88", (5.0, 20.0), 20.0, 0.12, 0.1, 0.0, ink([0.2, 1.0, 1.0]).glow(5.0, 0.5));
        assert!(c.px.iter().all(|p| p[0].max(p[1]).max(p[2]) <= p[3].saturating_add(1)), "Windows wants it multiplied in");
        assert!(c.px.iter().any(|p| p[3] > 0 && p[3] < 100), "it glows");
    }
}
