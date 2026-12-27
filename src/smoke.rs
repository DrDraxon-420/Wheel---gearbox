//! Tyre smoke, the plain part: how hot a tyre gets and how much it smokes, the box of air around the car, the
//! camera's numbers for the shaders, and finding the place the FSR call goes through. The drawing is
//! `native::smoke_gpu` with `smoke/smoke.hlsl`; the game side is `native::smoke`.

pub type V3 = [f32; 3];

pub fn add(a: V3, b: V3) -> V3 {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}
pub fn sub(a: V3, b: V3) -> V3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}
pub fn mul(a: V3, k: f32) -> V3 {
    a.map(|v| v * k)
}
pub fn dot(a: V3, b: V3) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
pub fn len(a: V3) -> f32 {
    dot(a, a).sqrt()
}
pub fn finite(a: V3) -> bool {
    a.iter().all(|v| v.is_finite())
}

/// The menu's amounts: off, then how thick the smoke is drawn and how much a tyre gives.
pub const AMOUNTS: &[&str] = &["Off", "Light", "Normal", "Thick"];
/// (drawn thickness, given off) of an amount.
pub fn amount(level: u32) -> (f32, f32) {
    match level {
        0 => (0.0, 0.0),
        1 => (0.55, 0.6),
        2 => (1.0, 1.0),
        _ => (1.6, 1.5),
    }
}

/// The grid, as in smoke.hlsl.
pub const NX: i32 = 256;
pub const NZ: i32 = 32;
pub const CELL: f32 = 0.25;
/// Smoke is kept and drawn this long after the last tyre stopped smoking, then all of it rests (seconds).
pub const REST_AFTER: f64 = 14.0;

/// What one wheel is doing, from the game's own wheel object.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Tyre {
    /// How fast the rubber slides over the road, m/s: sideways (right +) and along (spinning +, locked -).
    pub side: f32,
    pub along: f32,
    pub on_ground: bool,
    /// Grass, sand and dirt: no tyre smoke there.
    pub rough: bool,
    pub radius: f32,
}

/// How fast a tyre has to slide before it smokes, and where it smokes fully (m/s).
const SLIDE: (f32, f32) = (2.5, 9.0);

fn ramp(v: f32, lo: f32, hi: f32) -> f32 {
    let t = ((v - lo) / (hi - lo)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// The four tyres' heat: a tyre has to slide for a moment before it smokes, and goes on a little after.
#[derive(Clone, Copy, Debug, Default)]
pub struct Heat {
    heat: [f32; 4],
    out: [f32; 4],
}

impl Heat {
    /// One frame on: how much each tyre smokes, 0..1.
    pub fn step(&mut self, tyres: &[Tyre; 4], dt: f32) -> [f32; 4] {
        for (i, t) in tyres.iter().enumerate() {
            let slide = t.side.hypot(t.along);
            let work = if t.on_ground && !t.rough && slide.is_finite() { ramp(slide, SLIDE.0, SLIDE.1) } else { 0.0 };
            self.heat[i] = (self.heat[i] + dt * if work > 0.05 { work * 1.6 } else { -0.9 }).clamp(0.0, 1.0);
            let want = work * ramp(self.heat[i], 0.08, 0.75);
            let rate = if want > self.out[i] { 7.0 } else { 10.0 };
            self.out[i] += (want - self.out[i]) * (1.0 - (-dt * rate).exp());
            if self.out[i] < 0.003 {
                self.out[i] = 0.0;
            }
        }
        self.out
    }
}

/// The car as the game had it in one frame.
#[derive(Clone, Copy, Debug, Default)]
pub struct Car {
    pub at: V3,
    pub right: V3,
    pub fwd: V3,
    pub up: V3,
    /// Half width, length and height of the body.
    pub half: V3,
    /// World, m/s.
    pub vel: V3,
    pub yaw: f32,
    /// Where each tyre meets the road.
    pub contact: [V3; 4],
    pub tyres: [Tyre; 4],
    /// How much each smokes, 0..1.
    pub smoke: [f32; 4],
}

impl Car {
    pub fn ground(&self) -> f32 {
        self.contact.iter().map(|c| c[2]).fold(f32::INFINITY, f32::min)
    }

    /// The speed tyre `i` throws its smoke at: some of the car's own, some of the tread's (a spinning wheel throws
    /// backwards, a locked one drags forwards), out to the side it slides from, and a little up.
    pub fn throw(&self, i: usize) -> V3 {
        let t = &self.tyres[i];
        let back = (-t.along * 0.42).clamp(-7.0, 7.0);
        let side = (-t.side * 0.12).clamp(-2.0, 2.0);
        let v = add(mul(self.vel, 0.22), add(mul(self.fwd, back), mul(self.right, side)));
        [v[0], v[1], v[2] + 0.7 + 0.05 * back.abs()]
    }
}

/// Where the box of air lies: around the car, further back the faster it goes, so that the smoke it leaves stays in.
pub fn origin(car: &Car) -> [i32; 3] {
    let speed = car.vel[0].hypot(car.vel[1]);
    let back = (speed * 0.9).min(20.0) / speed.max(0.1);
    let c = [car.at[0] - car.vel[0] * back, car.at[1] - car.vel[1] * back];
    let cell = |v: f32| (v / CELL).floor() as i32;
    [cell(c[0]) - NX / 2, cell(c[1]) - NX / 2, cell(car.ground()) - 5]
}

/// The camera of the picture being drawn, from the game's own record of it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct View {
    pub at: V3,
    pub right: V3,
    pub up: V3,
    pub fwd: V3,
    /// Half the picture's width and height at one metre.
    pub tan: [f32; 2],
    /// distance = b / (depth + a)
    pub depth: [f32; 2],
}

/// The game's camera record (jaxe's reading of it): rows right, up, back and position; near and far distance, vertical
/// field of view in degrees, aspect. `planes` and `fov` (radians) are what the FSR call itself says: a record that is
/// not of the same picture is refused. The planes come swapped when the depth buffer is (1 near, 0 far).
pub fn view(m: &[[f32; 4]; 4], lens: [f32; 4], planes: [f32; 2], fov: f32) -> Result<View, &'static str> {
    let row = |i: usize| [m[i][0], m[i][1], m[i][2]];
    let (right, up, back, at) = (row(0), row(1), row(2), row(3));
    if ![right, up, back, at].iter().all(|v| finite(*v)) || !lens.iter().chain(&planes).all(|v| v.is_finite()) {
        return Err("the camera record is not finite");
    }
    let unit = |a: V3| (dot(a, a) - 1.0).abs() < 0.02;
    if !(unit(right) && unit(up) && unit(back) && dot(right, up).abs() < 0.02 && dot(up, back).abs() < 0.02 && dot(back, right).abs() < 0.02) {
        return Err("the camera record is not a camera");
    }
    let (near, far) = (lens[0].min(lens[1]), lens[0].max(lens[1]));
    let angle = lens[2].to_radians();
    if !(near > 0.0 && far > near && (0.01..3.1).contains(&angle) && (0.1..10.0).contains(&lens[3])) {
        return Err("the camera's lens is out of range");
    }
    let close = |a: f32, b: f32| (a - b).abs() <= 2e-3 * a.abs().max(b.abs());
    if !(close(near, planes[0].min(planes[1])) && close(far, planes[0].max(planes[1])) && close(angle, fov)) {
        return Err("the camera record is of another picture");
    }
    let t = (angle / 2.0).tan();
    let (n, f) = (f64::from(near), f64::from(far));
    let depth = if planes[0] > planes[1] { [n / (f - n), n * f / (f - n)] } else { [f / (n - f), n * f / (n - f)] };
    Ok(View { at, right, up, fwd: mul(back, -1.0), tan: [t * lens[3], t], depth: depth.map(|v| v as f32) })
}

/// Of the frames the game went through lately, the one the picture is of: where the camera stood closest. The game is
/// already working on later frames while one is drawn. `cams` is newest first; of equals the newest wins.
pub fn matching(cams: &[V3], at: V3) -> Option<(usize, f32)> {
    let mut best: Option<(usize, f32)> = None;
    for (i, c) in cams.iter().enumerate() {
        let d = len(sub(*c, at));
        if d.is_finite() && best.is_none_or(|b| d < b.1 - 0.002) {
            best = Some((i, d));
        }
    }
    best
}

/// The place in `words` (a program's data) the FSR call's address is kept: the loader's five calls stand side by
/// side there. `calls` are the five addresses, the last of them `ffxDispatch`. When another mod has already put its
/// own address in, the other four give the place away, and the fifth has to be `code`. `None` if it is not there, or
/// could be more than one.
pub fn find_call(words: &[usize], calls: &[usize; 5], code: impl Fn(usize) -> bool) -> Option<usize> {
    let mut whole = std::collections::BTreeSet::new();
    let mut taken = std::collections::BTreeSet::new();
    for (i, w) in words.windows(5).enumerate() {
        let known = calls.iter().filter(|c| w.contains(c)).count();
        if known == 5 {
            whole.extend(w.iter().position(|v| *v == calls[4]).map(|at| i + at));
        } else if known == 4 && !w.contains(&calls[4]) {
            taken.extend(w.iter().position(|v| !calls.contains(v)).filter(|at| code(w[*at])).map(|at| i + at));
        }
    }
    let found = if whole.is_empty() { taken } else { whole };
    (found.len() == 1).then(|| found.first().copied()).flatten()
}

/// What the shaders are told each frame (`cbuffer Frame`).
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct Frame {
    pub org: [i32; 3],
    pub dt: f32,
    pub org_before: [i32; 3],
    pub time: f32,
    pub car_at: V3,
    pub half_w: f32,
    pub car_right: V3,
    pub half_l: f32,
    pub car_fwd: V3,
    pub half_h: f32,
    pub car_up: V3,
    pub ground: f32,
    pub car_vel: V3,
    pub yaw: f32,
    pub wheel: [[f32; 4]; 4],
    pub wheel_before: [[f32; 4]; 4],
    pub throw: [[f32; 4]; 4],
    pub cam_at: V3,
    pub tan_x: f32,
    pub cam_right: V3,
    pub tan_y: f32,
    pub cam_up: V3,
    pub depth_a: f32,
    pub cam_fwd: V3,
    pub depth_b: f32,
    pub render: [u32; 2],
    pub low: [u32; 2],
    pub box_lo: V3,
    pub thick: f32,
    pub box_hi: V3,
    pub bright: f32,
    pub frame_no: u32,
    pub reset: u32,
    pub ambient_keep: f32,
    pub has_car: f32,
}

/// The smoke from frame to frame.
#[derive(Default)]
pub struct Smoke {
    heat: Heat,
    time: f64,
    last_smoke: Option<f64>,
    org: Option<[i32; 3]>,
    before: Option<[V3; 4]>,
    /// Where the tyres smoked lately, and when: the part of the world worth drawing.
    trail: std::collections::VecDeque<(f64, V3)>,
    car: Option<Car>,
    frame_no: u32,
}

impl Smoke {
    /// One picture on. `car`: the car in this picture, `None` on foot. `dt`: seconds since the last one, 0 while the
    /// game is paused. `None`: nothing to simulate or draw.
    pub fn frame(&mut self, car: Option<Car>, view: &View, dt: f32, level: u32, bright: f32, render: [u32; 2], low: [u32; 2]) -> Option<Frame> {
        let dt = if dt.is_finite() { dt.clamp(0.0, 0.05) } else { 0.0 };
        self.time += f64::from(dt);
        let (thick, gives) = amount(level);
        let now = self.time;
        let has_car = car.is_some();
        let mut smoking = false;
        if let Some(mut c) = car {
            c.smoke = self.heat.step(&c.tyres, dt).map(|s| s * gives);
            smoking = c.smoke.iter().any(|s| *s > 0.01);
            self.car = Some(c);
        } else {
            self.heat = Heat::default();
            self.before = None;
        }
        let rested = self.last_smoke.is_none_or(|t| now - t > REST_AFTER);
        if rested && !smoking {
            self.trail.clear();
            self.org = None;
            self.before = None;
            return None;
        }
        let c = self.car?;
        let reset = rested || self.org.is_none();
        if reset {
            self.trail.clear();
            self.org = None;
        }
        if smoking {
            self.last_smoke = Some(now);
        }
        // On foot, or stopped: the box stays where it is.
        let org = if has_car { origin(&c) } else { self.org.unwrap_or_else(|| origin(&c)) };
        let org_before = self.org.unwrap_or(org);
        self.org = Some(org);
        for (i, at) in c.contact.iter().enumerate() {
            let due = self.trail.back().is_none_or(|(t, p)| now - t > 0.1 || len(sub(*p, *at)) > 3.0);
            if has_car && c.smoke[i] > 0.01 && due {
                self.trail.push_back((now, *at));
            }
        }
        while self.trail.front().is_some_and(|(t, _)| now - t > REST_AFTER) || self.trail.len() > 400 {
            self.trail.pop_front();
        }
        let (mut lo, mut hi) = ([f32::INFINITY; 3], [f32::NEG_INFINITY; 3]);
        for (t, p) in &self.trail {
            let r = 2.0 + ((now - t) as f32 * 1.2).min(6.0);
            for k in 0..3 {
                let (down, up) = if k == 2 { (1.0, r) } else { (r, r) };
                lo[k] = lo[k].min(p[k] - down);
                hi[k] = hi[k].max(p[k] + up);
            }
        }
        if lo[0] > hi[0] {
            (lo, hi) = (c.at, c.at);
        }
        let before = self.before.filter(|b| b.iter().zip(&c.contact).all(|(b, n)| len(sub(*b, *n)) < 5.0)).unwrap_or(c.contact);
        self.before = has_car.then_some(c.contact);
        self.frame_no = self.frame_no.wrapping_add(1);
        let four = |v: V3, w: f32| [v[0], v[1], v[2], w];
        let gives = |i: usize| if has_car { c.smoke[i] } else { 0.0 };
        Some(Frame {
            org,
            dt,
            org_before,
            time: (now % 3000.0) as f32,
            car_at: c.at,
            half_w: c.half[0],
            car_right: c.right,
            half_l: c.half[1],
            car_fwd: c.fwd,
            half_h: c.half[2],
            car_up: c.up,
            ground: c.ground(),
            car_vel: c.vel,
            yaw: c.yaw,
            wheel: std::array::from_fn(|i| four(c.contact[i], gives(i))),
            wheel_before: std::array::from_fn(|i| four(before[i], c.tyres[i].radius)),
            throw: std::array::from_fn(|i| four(c.throw(i), 0.0)),
            cam_at: view.at,
            tan_x: view.tan[0],
            cam_right: view.right,
            tan_y: view.tan[1],
            cam_up: view.up,
            depth_a: view.depth[0],
            cam_fwd: view.fwd,
            depth_b: view.depth[1],
            render,
            low,
            box_lo: lo,
            thick,
            box_hi: hi,
            bright,
            frame_no: self.frame_no,
            reset: u32::from(reset),
            ambient_keep: (-dt * 2.5).exp(),
            has_car: if has_car { 1.0 } else { 0.0 },
        })
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;

    pub fn car_at(at: V3, vel: V3) -> Car {
        let c = |x: f32, y: f32| [at[0] + x, at[1] + y, at[2] - 0.6];
        Car {
            at,
            right: [1.0, 0.0, 0.0],
            fwd: [0.0, 1.0, 0.0],
            up: [0.0, 0.0, 1.0],
            half: [0.9, 2.2, 0.4],
            vel,
            contact: [c(-0.8, 1.4), c(0.8, 1.4), c(-0.8, -1.4), c(0.8, -1.4)],
            tyres: [Tyre { on_ground: true, radius: 0.33, ..Default::default() }; 4],
            ..Default::default()
        }
    }

    fn spinning(mut c: Car) -> Car {
        c.tyres[2].along = 15.0;
        c.tyres[3].along = 15.0;
        c
    }

    const RECORD: [[f32; 4]; 4] = [[1.0, 0.0, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0], [0.0, -1.0, 0.0, 0.0], [10.0, 20.0, 5.0, 1.0]];

    #[test]
    fn a_burnout_smokes_from_the_driven_tyres_only_and_builds_up() {
        let mut h = Heat::default();
        let c = spinning(car_at([0.0; 3], [0.0; 3]));
        let first = h.step(&c.tyres, 0.016);
        assert!(first[2] < 0.05, "no puff out of nothing: {first:?}");
        let mut s = first;
        for _ in 0..120 {
            s = h.step(&c.tyres, 0.016);
        }
        assert!(s[2] > 0.9 && s[3] > 0.9, "{s:?}");
        assert_eq!([s[0], s[1]], [0.0, 0.0]);
        for _ in 0..60 {
            s = h.step(&car_at([0.0; 3], [0.0; 3]).tyres, 0.016);
        }
        assert_eq!(s, [0.0; 4], "it stops when the tyre grips again");
    }

    #[test]
    fn no_tyre_smoke_in_the_air_on_grass_or_in_a_normal_corner() {
        for change in [|t: &mut Tyre| t.on_ground = false, |t: &mut Tyre| t.rough = true, |t: &mut Tyre| t.along = 1.5, |t: &mut Tyre| t.along = f32::NAN] {
            let mut c = spinning(car_at([0.0; 3], [0.0; 3]));
            c.tyres.iter_mut().for_each(change);
            let mut h = Heat::default();
            for _ in 0..200 {
                assert_eq!(h.step(&c.tyres, 0.016), [0.0; 4]);
            }
        }
    }

    #[test]
    fn depth_gives_the_distance_back_both_ways_round() {
        let (near, far, fov) = (0.1f32, 5000.0f32, 50f32);
        for planes in [[far, near], [near, far]] {
            let v = view(&RECORD, [near, far, fov, 1.78], planes, fov.to_radians()).unwrap();
            for d in [0.5f64, 10.0, 80.0] {
                let (n, f) = (f64::from(near), f64::from(far));
                let depth = if planes[0] > planes[1] { n * (f - d) / (d * (f - n)) } else { f * (d - n) / (d * (f - n)) };
                let back = f64::from(v.depth[1]) / (depth + f64::from(v.depth[0]));
                assert!((back - d).abs() < 0.01 * d, "{planes:?}: {d} gave {back}");
            }
            assert_eq!(v.fwd, [0.0, 1.0, 0.0]);
        }
    }

    #[test]
    fn a_camera_of_another_picture_or_garbage_is_refused() {
        let ok = [0.1, 5000.0, 50.0, 1.78];
        let fov = 50f32.to_radians();
        assert!(view(&RECORD, ok, [5000.0, 0.1], fov).is_ok());
        assert!(view(&RECORD, ok, [5000.0, 0.1], fov * 1.1).is_err());
        assert!(view(&RECORD, ok, [900.0, 0.1], fov).is_err());
        assert!(view(&[[0.0; 4]; 4], ok, [5000.0, 0.1], fov).is_err());
        assert!(view(&[[f32::NAN; 4]; 4], ok, [5000.0, 0.1], fov).is_err());
    }

    #[test]
    fn the_picture_is_matched_to_the_frame_its_camera_is_from() {
        let cams = [[3.0, 0.0, 0.0], [2.0, 0.0, 0.0], [1.0, 0.0, 0.0]];
        assert_eq!(matching(&cams, [2.05, 0.0, 0.0]).unwrap().0, 1);
        assert_eq!(matching(&[[1.0; 3]; 3], [1.0; 3]).unwrap().0, 0, "standing still: the newest");
        assert!(matching(&[], [0.0; 3]).is_none());
    }

    #[test]
    fn the_fsr_call_is_found_also_when_another_mod_took_it_and_never_guessed() {
        let calls = [101, 102, 103, 104, 105];
        let code = |v: usize| v > 100;
        assert_eq!(find_call(&[0, 7, 101, 102, 103, 104, 105, 9], &calls, code), Some(6));
        assert_eq!(find_call(&[0, 105, 102, 101, 104, 103], &calls, code), Some(1), "in any order");
        assert_eq!(find_call(&[0, 7, 101, 102, 103, 104, 999, 9], &calls, code), Some(6), "taken by another mod");
        assert_eq!(find_call(&[101, 102, 103, 0, 0, 105], &calls, code), None);
        assert_eq!(find_call(&[101, 102, 103, 104, 105, 0, 101, 102, 103, 104, 105], &calls, code), None, "twice: not sure which");
    }

    #[test]
    fn smoke_rests_when_there_is_none_and_wakes_with_a_clean_box() {
        let v = view(&RECORD, [0.1, 5000.0, 50.0, 1.78], [5000.0, 0.1], 50f32.to_radians()).unwrap();
        let mut s = Smoke::default();
        let calm = car_at([100.0, 50.0, 10.0], [0.0; 3]);
        let go = |s: &mut Smoke, c: Option<Car>, n: usize| (0..n).map(|_| s.frame(c, &v, 0.02, 2, 1.0, [1920, 1080], [960, 540])).collect::<Vec<_>>();
        assert!(go(&mut s, Some(calm), 50).iter().all(Option::is_none), "driving normally costs nothing");
        let burn = go(&mut s, Some(spinning(calm)), 100);
        let first = burn.iter().flatten().next().unwrap();
        assert_eq!(first.reset, 1);
        assert_eq!(burn.iter().flatten().filter(|f| f.reset == 1).count(), 1);
        let after = go(&mut s, None, 800);
        assert!(after[0].is_some_and(|f| f.has_car == 0.0 && f.wheel.iter().all(|w| w[3] == 0.0)), "it hangs in the air after getting out");
        assert!(after.last().unwrap().is_none(), "and is gone after a while");
        let again = go(&mut s, Some(spinning(calm)), 100);
        assert_eq!(again.iter().flatten().next().unwrap().reset, 1);
    }

    #[test]
    fn a_teleport_leaves_no_line_of_smoke() {
        let v = view(&RECORD, [0.1, 5000.0, 50.0, 1.78], [5000.0, 0.1], 50f32.to_radians()).unwrap();
        let mut s = Smoke::default();
        for _ in 0..60 {
            s.frame(Some(spinning(car_at([0.0; 3], [0.0; 3]))), &v, 0.02, 2, 1.0, [64, 64], [32, 32]);
        }
        let f = s.frame(Some(spinning(car_at([500.0, 0.0, 0.0], [0.0; 3]))), &v, 0.02, 2, 1.0, [64, 64], [32, 32]).unwrap();
        assert_eq!(f.wheel[2][..3], f.wheel_before[2][..3]);
    }

    #[test]
    fn the_shader_block_has_the_size_the_shaders_read() {
        assert_eq!(std::mem::size_of::<Frame>(), 16 * 27);
        assert_eq!(std::mem::offset_of!(Frame, wheel), 7 * 16);
        assert_eq!(std::mem::offset_of!(Frame, render), 23 * 16);
    }
}
