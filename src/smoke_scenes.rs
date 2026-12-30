//! Made-up drives to look at the smoke without the game: a road, a sky, a box for a car. For the tests that draw on a
//! graphics device, the same ones for Direct3D 12 (`native::smoke_gpu`) and Vulkan (`smoke_vk`).

use crate::ground::Ground;
use crate::smoke::{self, Around, Car, Tyre, View, V3};

pub fn half(h: u16) -> f32 {
    let (e, m) = (i32::from(h >> 10 & 31), f32::from(h & 1023));
    let v = if e == 0 { m / 1024.0 * 2f32.powi(-14) } else if e == 31 { f32::INFINITY } else { (1.0 + m / 1024.0) * 2f32.powi(e - 15) };
    if h >> 15 == 1 { -v } else { v }
}

/// The made-up scene: colour and depth of a road, a sky and the car as a dark box.
pub fn scene(view: &View, car: &Car, size: [u32; 2]) -> (Vec<f32>, Vec<f32>) {
    let (mut color, mut depth) = (Vec::new(), Vec::new());
    for y in 0..size[1] {
        for x in 0..size[0] {
            let (u, v) = ((x as f32 + 0.5) / size[0] as f32 * 2.0 - 1.0, 1.0 - (y as f32 + 0.5) / size[1] as f32 * 2.0);
            let ray = smoke::add(view.fwd, smoke::add(smoke::mul(view.right, u * view.tan[0]), smoke::mul(view.up, v * view.tan[1])));
            let (mut t, mut c) = (5000.0f32, [0.35f32, 0.5, 0.8]);
            if ray[2] < -1e-4 {
                let g = (car.ground() - view.at[2]) / ray[2];
                let at = smoke::add(view.at, smoke::mul(ray, g));
                let line = (at[0] - 4.0).abs() < 0.1 || ((at[0] + 4.0).abs() < 0.1 && at[1].rem_euclid(6.0) < 3.0);
                (t, c) = (g, if line { [0.6; 3] } else if at[0].abs() > 60.0 { [0.09, 0.14, 0.05] } else { [0.13, 0.13, 0.135] });
            }
            let o = smoke::sub(view.at, smoke::add(car.at, [0.0, 0.0, 0.15]));
            let axes = [car.right, car.fwd, car.up];
            let ext = [car.half[0], car.half[1], car.half[2] + 0.15];
            let (mut n, mut f, mut face) = (0.0f32, 1e9f32, 0);
            for k in 0..3 {
                let (p, d) = (smoke::dot(o, axes[k]), smoke::dot(ray, axes[k]));
                let (a, b) = ((-ext[k] - p) / d, (ext[k] - p) / d);
                if a.min(b) > n {
                    (n, face) = (a.min(b), k);
                }
                f = f.min(a.max(b));
            }
            if n < f && n < t && n > 0.0 {
                (t, c) = (n, [[0.3, 0.02, 0.02], [0.22, 0.015, 0.015], [0.5, 0.05, 0.05]][face]);
            }
            color.extend([c[0], c[1], c[2], 1.0]);
            depth.push(view.depth[1] / t.min(5000.0) - view.depth[0]);
        }
    }
    (color, depth)
}

pub fn look(at: V3, to: V3) -> View {
    let norm = |v: V3| smoke::mul(v, 1.0 / smoke::len(v));
    let cross = |a: V3, b: V3| [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]];
    let fwd = norm(smoke::sub(to, at));
    let right = norm(cross(fwd, [0.0, 0.0, 1.0]));
    let up = cross(right, fwd);
    let row = |v: V3| [v[0], v[1], v[2], 0.0];
    smoke::view(&[row(right), row(up), row(smoke::mul(fwd, -1.0)), row(at)], [0.1, 5000.0, 50.0, 16.0 / 9.0], [5000.0, 0.1], 50f32.to_radians()).unwrap()
}

pub fn car(at: V3, heading: f32, vel: V3, side: f32, along: f32) -> Car {
    let (s, c) = heading.sin_cos();
    let (fwd, right) = ([-s, c, 0.0], [c, s, 0.0]);
    let place = |x: f32, y: f32| smoke::add(at, smoke::add(smoke::mul(right, x), smoke::add(smoke::mul(fwd, y), [0.0, 0.0, -0.6])));
    let front = Tyre { on_ground: true, radius: 0.33, ..Default::default() };
    let rear = Tyre { side, along, ..front };
    Car {
        at, right, fwd, up: [0.0, 0.0, 1.0], half: [0.9, 2.2, 0.4], vel, yaw: 0.0,
        contact: [place(-0.8, 1.35), place(0.8, 1.35), place(-0.8, -1.35), place(0.8, -1.35)],
        tyres: [front, front, rear, rear], ..Default::default()
    }
}

fn changed(with: &[f32], without: &[f32]) -> f32 {
    let n = with.chunks(4).zip(without.chunks(4)).filter(|(a, b)| (0..3).any(|k| (a[k] - b[k]).abs() > 0.02 + 0.02 * b[k])).count();
    n as f32 / (with.len() / 4) as f32
}

/// Runs seconds of a drive and gives back the last picture with and without smoke, as linear colour.
pub type Film<'a> = dyn FnMut(&str, f32, [u32; 2], &Around, &dyn Fn(f32) -> Car, &dyn Fn(&Car) -> View) -> (Vec<f32>, Vec<f32>) + 'a;

/// The drives every way of drawing has to get right.
pub fn films(film: &mut Film) {
    let size = [960, 540];
    let none = Around::default();
    // a burnout, far from the world's middle, as the game's map is
    let far = [3000.0, -1200.0, 30.6];
    let burn = |t: f32| car(far, 0.0, [0.0; 3], 0.0, if t > 0.1 { 14.0 } else { 0.0 });
    let behind = |c: &Car| look(smoke::add(c.at, [5.0, -8.0, 2.4]), smoke::add(c.at, [0.0, -0.5, 0.3]));
    let (with, without) = film("burnout", 4.0, size, &none, &burn, &behind);
    assert!(with.iter().all(|v| v.is_finite()));
    let share = changed(&with, &without);
    assert!((0.03..0.9).contains(&share), "the smoke covers {share} of the picture");
    // the same with another car driving by where the smoke hangs, on a road that leans: it is pushed aside
    let hill = |t: f32| {
        let mut c = burn(t);
        c.contact.iter_mut().for_each(|p| p[2] += 0.08 * (p[1] - far[1]));
        c
    };
    let passing = crate::lead::Vehicle { index: 9, pos: (far[0] + 1.5, far[1] - 4.0, far[2] - 0.2), heading: (1.0, 0.0), vel: (12.0, 0.0, 0.0), size: ([-0.9, -2.2, -0.4], [0.9, 2.2, 0.9]) };
    let (alone, _) = film("hill", 2.4, [480, 270], &none, &hill, &behind);
    let (pushed, bare) = film("hill-another-car", 2.4, [480, 270], &Around { light: Some([0.8, 0.0, 0.6]), others: vec![smoke::other(&passing, 0.0)], ..Default::default() }, &hill, &behind);
    assert!(pushed.iter().all(|v| v.is_finite()));
    assert!(changed(&alone, &bare) > 0.02 && changed(&pushed, &alone) > 0.01, "{} {}", changed(&alone, &bare), changed(&pushed, &alone));
    // a drift round a circle at 15 m/s
    let drift = |t: f32| {
        let (r, w) = (22.0f32, 15.0 / 22.0f32);
        let a = t * w;
        let mut c = car([r * a.cos(), r * a.sin(), 0.6], a + 0.6, [-r * w * a.sin(), r * w * a.cos(), 0.0], if t > 0.2 { -8.0 } else { 0.0 }, 5.0);
        c.yaw = w;
        c
    };
    let chase = |c: &Car| look(smoke::add(c.at, smoke::add(smoke::mul(c.vel, -0.75), [0.0, 0.0, 3.6])), c.at);
    let (with, without) = film("drift", 4.5, size, &none, &drift, &chase);
    assert!(with.iter().all(|v| v.is_finite()));
    assert!(changed(&with, &without) > 0.05);
    let above = |c: &Car| look([0.0, -22.0, 30.0], [6.0, 6.0, c.ground()]);
    film("drift-from-above", 5.0, size, &none, &drift, &above);
    let aside = |c: &Car| look([0.0, 0.0, 2.2], smoke::add(smoke::sub(c.at, smoke::mul(c.vel, 0.7)), [0.0, 0.0, 0.8]));
    for (name, under, wet) in [("dirt", Ground::Dirt, 0.0), ("grass", Ground::Grass, 0.0), ("gravel", Ground::Gravel, 0.0), ("wet-road", Ground::Hard, 1.0)] {
        let loose = |t: f32| {
            let mut c = drift(t);
            c.under = [under; 4];
            c.wet = wet;
            c.tyres.iter_mut().for_each(|t| t.rough = under != Ground::Hard);
            c
        };
        let near = |c: &Car| look(smoke::add(c.at, smoke::add(smoke::mul(c.vel, -0.45), [0.0, 0.0, 1.7])), c.at);
        let ground = Around { ground: true, ..Default::default() };
        let (with, without) = film(name, 3.0, size, &ground, &loose, &near);
        assert!(with.iter().all(|v| v.is_finite()));
        assert!(changed(&with, &without) > 0.01, "{name}");
    }
    film("drift-from-inside", 4.0, size, &none, &drift, &aside);
}
