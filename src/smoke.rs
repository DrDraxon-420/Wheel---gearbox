//! Tyre smoke, the plain part: how hot a tyre gets and how much it smokes, when the game's own smoke is started and how
//! big, the air around the car, the camera's numbers for the shaders, and finding the place the FSR call goes through.
//! The drawing is `native::smoke_gpu` with `smoke/smoke.hlsl`; the game side is `native::smoke` and `native::game_smoke`.

use crate::ground::{raise, Flying, Ground, Raised, BITS, GIVES, GROUNDS};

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

/// The menu's kinds of smoke: drawn by us, or the game's own effect started once more at each sliding tyre.
pub const KINDS: &[&str] = &["3D smoke", "The game's own, fuller"];

/// The two grids, as in smoke.hlsl: the simulated air around the car, and the wide one the trail drifts in.
pub const FINE: [i32; 3] = [128, 128, 64];
pub const FINE_CELL: f32 = 0.125;
pub const WIDE: [i32; 3] = [256, 256, 32];
pub const WIDE_CELL: f32 = 0.375;
/// Other cars the smoke is pushed by, at most, and how near they have to be (m).
pub const CARS: usize = 6;
pub const CARS_WITHIN: f32 = 30.0;
/// The longest step the air takes at once (seconds): down to ten pictures a second the smoke keeps real time.
pub const LONGEST: f32 = 0.1;
/// How long tyre smoke takes to thin out to nothing (seconds): light, normal, thick.
pub const GONE_AFTER: [f32; 3] = [1.5, 3.0, 6.0];
pub fn gone_after(level: u32) -> f32 {
    GONE_AFTER[level.clamp(1, 3) as usize - 1]
}
/// Tyre smoke is kept and drawn this long after the last of it came off a tyre: longer than
/// said above (`thinner` in smoke.hlsl), as young smoke takes a moment to grow and the trail can be thicker still.
fn kept(level: u32) -> f64 {
    f64::from(gone_after(level)) * 1.4 + 1.5
}
/// The same for dust and spray.
pub const DUST_KEPT: f64 = 14.0;
/// Whatever is still there at the very end goes in this time, not at once (seconds).
const LAST_BIT: f64 = 1.5;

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

/// What to do with the game's own effect at a tyre.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Puff {
    Nothing,
    Start(f32),
    Scale(f32),
    Stop,
}

/// The game's effect at one tyre: started when the tyre smokes, as big as it slides, stopped when it grips.
#[derive(Clone, Copy, Debug, Default)]
pub struct Puffer {
    running: Option<f32>,
}

impl Puffer {
    /// `smoke`: how much the tyre smokes, 0..1; `gives`: the menu's amount. The gap between starting and stopping keeps
    /// a tyre on the edge from flickering.
    pub fn step(&mut self, smoke: f32, gives: f32) -> Puff {
        let size = (0.55 + 0.75 * smoke.clamp(0.0, 1.0)) * (0.55 + 0.45 * gives);
        match self.running {
            None if smoke > 0.12 => {
                self.running = Some(size);
                Puff::Start(size)
            }
            Some(_) if smoke <= 0.04 => {
                self.running = None;
                Puff::Stop
            }
            Some(was) if (size - was).abs() > 0.02 => {
                self.running = Some(size);
                Puff::Scale(size)
            }
            _ => Puff::Nothing,
        }
    }
    pub fn stop(&mut self) -> bool {
        self.running.take().is_some()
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
    /// The same places from the car's own middle: right, ahead, up.
    pub local: [V3; 4],
    /// What each tyre stands on.
    pub under: [Ground; 4],
    /// How wet the road is, 0..1.
    pub wet: f32,
    /// How much each smokes, 0..1.
    pub smoke: [f32; 4],
}

/// A wet road cools the tyre and washes most of the smoke away.
pub fn dry_share(wet: f32) -> f32 {
    1.0 - 0.7 * if wet.is_finite() { wet.clamp(0.0, 1.0) } else { 0.0 }
}

impl Car {
    pub fn ground(&self) -> f32 {
        self.contact.iter().map(|c| c[2]).fold(f32::INFINITY, f32::min)
    }

    /// How the road leans under the car (rise a metre, east and north), from where its four tyres stand; `None` when one
    /// of them is in the air.
    pub fn slope(&self) -> Option<[f32; 2]> {
        if !self.tyres.iter().all(|t| t.on_ground) {
            return None;
        }
        let c = &self.contact;
        let lean = |a: V3, b: V3| {
            let flat = (a[0] - b[0]).hypot(a[1] - b[1]);
            if flat > 0.5 { ((a[2] - b[2]) / flat).clamp(-0.35, 0.35) } else { 0.0 }
        };
        let ahead = (lean(c[0], c[2]) + lean(c[1], c[3])) / 2.0;
        let aside = (lean(c[1], c[0]) + lean(c[3], c[2])) / 2.0;
        let flat = |v: V3| {
            let n = v[0].hypot(v[1]).max(1e-3);
            [v[0] / n, v[1] / n]
        };
        let (f, r) = (flat(self.fwd), flat(self.right));
        let s = [f[0] * ahead + r[0] * aside, f[1] * ahead + r[1] * aside];
        s.iter().all(|v| v.is_finite()).then_some(s)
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

/// Where a grid lies: around the car, further back the faster it goes, so that the smoke it leaves stays in.
pub fn origin(car: &Car, cells: [i32; 3], cell: f32, lag: f32, most: f32, below: i32) -> [i32; 3] {
    let speed = car.vel[0].hypot(car.vel[1]);
    let back = (speed * lag).min(most) / speed.max(0.1);
    let at = |v: f32| (v / cell).floor() as i32;
    let c = [car.at[0] - car.vel[0] * back, car.at[1] - car.vel[1] * back];
    [at(c[0]) - cells[0] / 2, at(c[1]) - cells[1] / 2, at(car.ground()) - below]
}
fn origins(car: &Car) -> [[i32; 3]; 2] {
    [origin(car, FINE, FINE_CELL, 0.16, 3.5, 4), origin(car, WIDE, WIDE_CELL, 1.1, 30.0, 6)]
}

/// The size the smoke itself is drawn at: half the picture's, and never more than 620 lines (it is soft anyway).
pub fn low_size(render: [u32; 2]) -> [u32; 2] {
    let k = (620.0 / render[1].max(1) as f32).min(0.5);
    render.map(|v| ((v as f32 * k) as u32).max(32))
}

/// The direction to the sun or the moon as the smoke uses it; a plain one from above when the game's is not known.
pub fn light(read: Option<V3>) -> V3 {
    let mut d = read.filter(|d| finite(*d) && (len(*d) - 1.0).abs() < 0.05).unwrap_or([0.35, 0.25, 0.90]);
    if d[2] < -0.02 {
        d = mul(d, -1.0);
    }
    d[2] = d[2].max(0.15);
    mul(d, 1.0 / len(d))
}

/// Another car: its middle, its axes and half sizes, its speed (the shaders' four rows).
pub type Other = [[f32; 4]; 4];

pub fn other(v: &crate::lead::Vehicle, ago: f32) -> Other {
    let (fwd, right) = ([v.heading.0, v.heading.1, 0.0], [v.heading.1, -v.heading.0, 0.0]);
    let (low, high) = v.size;
    let mid = |k: usize| (low[k] + high[k]) / 2.0;
    let vel = [v.vel.0, v.vel.1, v.vel.2];
    let at = add(add([v.pos.0, v.pos.1, v.pos.2 + mid(2)], mul(vel, ago)), add(mul(right, mid(0)), mul(fwd, mid(1))));
    let row = |a: V3, w: f32| [a[0], a[1], a[2], w];
    [row(at, (high[0] - low[0]) * 0.43), row(right, (high[1] - low[1]) * 0.48), row(fwd, (high[2] - low[2]) * 0.5), row(vel, 0.0)]
}

/// What else the picture's smoke has to do with.
#[derive(Clone, Debug, Default)]
pub struct Around {
    pub light: Option<V3>,
    pub others: Vec<Other>,
    /// Dust, bits and spray are wanted too.
    pub ground: bool,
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
#[derive(Clone, Copy, Debug)]
pub struct Frame {
    pub org: [i32; 3],
    pub dt: f32,
    pub org_before: [i32; 3],
    pub time: f32,
    pub wide: [i32; 3],
    pub spare: f32,
    pub wide_before: [i32; 3],
    pub cars: f32,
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
    pub light: V3,
    pub shade: f32,
    pub slope: [f32; 2],
    /// Seconds until tyre smoke is gone.
    pub fade: f32,
    pub spare2: f32,
    pub other: [Other; CARS],
    /// Dust from each tyre, how much it spins.
    pub dirt: [[f32; 4]; 4],
    pub dust_tint: V3,
    pub dust_follow: f32,
    pub dust_half: f32,
    pub dust_thick: f32,
    /// 0 no dust anywhere, 1 it starts with this picture, 2 it goes on.
    pub dusty: f32,
    pub bits: f32,
    pub gives_back: f32,
    pub spare3: V3,
    pub bit_tint: [[f32; 4]; GROUNDS],
    pub bit: [[[f32; 4]; 2]; BITS],
}

// The places smoke.hlsl reads them from, checked while compiling.
const _: () = {
    assert!(std::mem::size_of::<Frame>() == 16 * 326);
    assert!(std::mem::offset_of!(Frame, other) == 31 * 16);
    assert!(std::mem::offset_of!(Frame, dirt) == 55 * 16);
    assert!(std::mem::offset_of!(Frame, dusty) == 60 * 16 + 8);
    assert!(std::mem::offset_of!(Frame, bit_tint) == 62 * 16);
    assert!(std::mem::offset_of!(Frame, bit) == 70 * 16);
};

impl Default for Frame {
    fn default() -> Frame {
        // SAFETY: numbers only, for which all zero is a value.
        unsafe { std::mem::zeroed() }
    }
}

/// The smoke from frame to frame.
#[derive(Default)]
pub struct Smoke {
    heat: Heat,
    time: f64,
    /// When everything in the air is gone, and how much of it is shown (1 but for the very end).
    until: Option<f64>,
    shown: f32,
    org: Option<[[i32; 3]; 2]>,
    slope: [f32; 2],
    before: Option<[V3; 4]>,
    /// Where the tyres smoked lately, when, and when that is gone: the part of the world worth drawing.
    trail: std::collections::VecDeque<(f64, f64, V3)>,
    car: Option<Car>,
    frame_no: u32,
    flying: Flying,
    last_dust: Option<f64>,
    dusty: bool,
}

impl Smoke {
    /// Bits of dirt, grass or water in the air.
    pub fn bits(&self) -> usize {
        self.flying.count()
    }

    /// Nothing in the air and nothing to draw.
    pub fn resting(&self) -> bool {
        self.org.is_none()
    }

    /// One picture on. `car`: the car in this picture, `None` on foot. `dt`: seconds since the last one, 0 while the
    /// game is paused. `None`: nothing to simulate or draw.
    pub fn frame(&mut self, car: Option<Car>, view: &View, dt: f32, level: u32, bright: f32, render: [u32; 2], around: &Around) -> Option<Frame> {
        let dt = if dt.is_finite() { dt.clamp(0.0, LONGEST) } else { 0.0 };
        self.time += f64::from(dt);
        let (thick, gives) = amount(level);
        let now = self.time;
        let has_car = car.is_some();
        let mut smoking = false;
        let (mut raised, mut raising) = ([Raised::default(); 4], false);
        if let Some(mut c) = car {
            c.smoke = self.heat.step(&c.tyres, dt).map(|s| s * gives * dry_share(c.wet));
            if around.ground {
                raised = raise(&c);
                for r in &mut raised {
                    // a breath of it is not worth the card's time
                    (r.dust, r.bits) = if r.dust.max(r.bits) < 0.06 { (0.0, 0.0) } else { (r.dust * gives, r.bits * gives) };
                }
            }
            raising = raised.iter().any(|r| r.dust.max(r.bits) > 0.0);
            smoking = raising || c.smoke.iter().any(|s| *s > 0.01);
            self.car = Some(c);
        } else {
            self.heat = Heat::default();
            self.before = None;
        }
        let rested = self.until.is_none_or(|t| now > t);
        if rested && !smoking {
            self.trail.clear();
            self.org = None;
            self.before = None;
            self.flying.clear();
            (self.last_dust, self.dusty) = (None, false);
            return None;
        }
        let c = self.car?;
        let reset = rested || self.org.is_none();
        if reset {
            self.trail.clear();
            self.org = None;
        }
        let keep = |smoke: bool, dust: bool| now + (if smoke { kept(level) } else { 0.0 }).max(if dust { DUST_KEPT } else { 0.0 });
        if smoking {
            let until = keep(c.smoke.iter().any(|s| *s > 0.01), raising);
            self.until = Some(self.until.filter(|_| !reset).map_or(until, |u| u.max(until)));
        }
        let left = ((self.until.unwrap_or(now) - now) / LAST_BIT).clamp(0.0, 1.0) as f32;
        self.shown = if reset { 1.0 } else { left.min(self.shown + dt / 0.5) };
        // On foot, or stopped: the box stays where it is.
        let org = if has_car { origins(&c) } else { self.org.unwrap_or_else(|| origins(&c)) };
        let org_before = self.org.unwrap_or(org);
        self.org = Some(org);
        if let Some(s) = c.slope().filter(|_| has_car) {
            let k = if reset { 1.0 } else { 1.0 - (-dt * 6.0).exp() };
            self.slope = [0, 1].map(|i| self.slope[i] + (s[i] - self.slope[i]) * k);
        }
        for (i, at) in c.contact.iter().enumerate() {
            let due = self.trail.back().is_none_or(|(t, _, p)| now - t > 0.1 || len(sub(*p, *at)) > 3.0);
            if has_car && (c.smoke[i] > 0.01 || raised[i].dust > 0.0) && due {
                self.trail.push_back((now, keep(c.smoke[i] > 0.01, raised[i].dust > 0.0), *at));
            }
        }
        self.trail.retain(|(_, until, _)| now <= *until);
        while self.trail.len() > 700 {
            self.trail.pop_front();
        }
        // Only cars near enough to matter, the nearest first.
        let away = |o: &Other| len(sub([o[0][0], o[0][1], o[0][2]], c.at));
        let mut others: Vec<Other> = around.others.iter().copied().filter(|o| o.iter().flatten().all(|v| v.is_finite()) && away(o) < CARS_WITHIN).collect();
        others.sort_by(|a, b| away(a).total_cmp(&away(b)));
        others.truncate(CARS);
        let (mut lo, mut hi) = ([f32::INFINITY; 3], [f32::NEG_INFINITY; 3]);
        for (t, _, p) in &self.trail {
            // it spreads; a car driving through takes some of it along
            let r = 2.0 + ((now - t) as f32 * 1.2).min(5.0) + if others.is_empty() { 0.0 } else { ((now - t) as f32 * 6.0).min(6.0) };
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
        // The road's height under the car's middle: its tyres stand around it.
        let road = if c.slope().is_some() { c.contact.iter().map(|p| p[2]).sum::<f32>() / 4.0 } else { c.ground() };
        let slope = self.slope;
        let height = |p: V3| road + slope[0] * (p[0] - c.at[0]).clamp(-25.0, 25.0) + slope[1] * (p[1] - c.at[1]).clamp(-25.0, 25.0);
        self.flying.step(has_car.then_some((&c, &raised)), height, dt);
        if raising {
            self.last_dust = Some(now);
        }
        let dust = self.last_dust.is_some_and(|t| now - t < DUST_KEPT);
        let went_on = std::mem::replace(&mut self.dusty, dust) && !reset;
        let seen = self.flying.seen_by(view);
        let four = |v: V3, w: f32| [v[0], v[1], v[2], w];
        let gives = |i: usize| if has_car { c.smoke[i] } else { 0.0 };
        Some(Frame {
            org: org[0],
            dt,
            org_before: org_before[0],
            time: (now % 3000.0) as f32,
            wide: org[1],
            spare: 0.0,
            wide_before: org_before[1],
            cars: others.len() as f32,
            car_at: c.at,
            half_w: c.half[0],
            car_right: c.right,
            half_l: c.half[1],
            car_fwd: c.fwd,
            half_h: c.half[2],
            car_up: c.up,
            ground: road,
            car_vel: c.vel,
            yaw: c.yaw,
            wheel: std::array::from_fn(|i| four(c.contact[i], gives(i))),
            wheel_before: std::array::from_fn(|i| four(before[i], c.tyres[i].radius)),
            throw: std::array::from_fn(|i| four(c.throw(i), dot(c.vel, c.fwd) + c.tyres[i].along)),
            cam_at: view.at,
            tan_x: view.tan[0],
            cam_right: view.right,
            tan_y: view.tan[1],
            cam_up: view.up,
            depth_a: view.depth[0],
            cam_fwd: view.fwd,
            depth_b: view.depth[1],
            render,
            low: low_size(render),
            box_lo: lo,
            thick: thick * self.shown,
            box_hi: hi,
            bright,
            frame_no: self.frame_no,
            reset: u32::from(reset),
            ambient_keep: (-dt * 2.5).exp(),
            has_car: if has_car { 1.0 } else { 0.0 },
            light: light(around.light),
            shade: 0.45 * self.shown,
            slope: self.slope,
            fade: gone_after(level),
            spare2: 0.0,
            other: std::array::from_fn(|i| others.get(i).copied().unwrap_or_default()),
            dirt: std::array::from_fn(|i| [raised[i].dust, raised[i].spin, 0.0, 0.0]),
            dust_tint: self.flying.tint,
            dust_follow: self.flying.follow,
            dust_half: self.flying.half,
            dust_thick: self.flying.thick,
            dusty: if !dust { 0.0 } else if went_on { 2.0 } else { 1.0 },
            bits: seen.len() as f32,
            gives_back: self.flying.light,
            spare3: [0.0; 3],
            bit_tint: std::array::from_fn(|i| four(GIVES[i].color, GIVES[i].solid)),
            bit: std::array::from_fn(|i| seen.get(i).copied().unwrap_or_default()),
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
        let go = |s: &mut Smoke, c: Option<Car>, n: usize| (0..n).map(|_| s.frame(c, &v, 0.02, 2, 1.0, [1920, 1080], &Around::default())).collect::<Vec<_>>();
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
            s.frame(Some(spinning(car_at([0.0; 3], [0.0; 3]))), &v, 0.02, 2, 1.0, [64, 64], &Around::default());
        }
        let f = s.frame(Some(spinning(car_at([500.0, 0.0, 0.0], [0.0; 3]))), &v, 0.02, 2, 1.0, [64, 64], &Around::default()).unwrap();
        assert_eq!(f.wheel[2][..3], f.wheel_before[2][..3]);
    }

    #[test]
    fn the_shader_block_has_the_size_the_shaders_read() {
        assert_eq!(std::mem::size_of::<Frame>(), 16 * 326);
        assert_eq!(std::mem::offset_of!(Frame, dirt), 55 * 16);
        assert_eq!(std::mem::offset_of!(Frame, dusty), 60 * 16 + 8);
        assert_eq!(std::mem::offset_of!(Frame, bit), 70 * 16);
        assert_eq!(std::mem::offset_of!(Frame, wheel), 9 * 16);
        assert_eq!(std::mem::offset_of!(Frame, render), 25 * 16);
        assert_eq!(std::mem::offset_of!(Frame, light), 29 * 16);
        assert_eq!(std::mem::offset_of!(Frame, other), 31 * 16);
    }

    #[test]
    fn smoke_did_not_fade_but_went_all_at_once_after_a_time() {
        // until 0.66.1 everything was cut 14 s after the last smoke, whatever was still in the air
        let mut lasted = Vec::new();
        for level in 1..=3 {
            let mut s = Smoke::default();
            let burning = spinning(car_at([0.0; 3], [0.0; 3]));
            let go = |s: &mut Smoke, c: Car| s.frame(Some(c), &camera(), 0.02, level, 1.0, [64, 64], &Around::default());
            let full = (0..100).filter_map(|_| go(&mut s, burning)).last().unwrap();
            assert_eq!((full.thick, full.fade), (amount(level).0, gone_after(level)));
            let after: Vec<f32> = (0..1000).map_while(|_| go(&mut s, car_at([0.0; 3], [0.0; 3]))).map(|f| f.thick / full.thick).collect();
            assert!(after.windows(2).all(|w| w[1] <= w[0] && w[0] - w[1] < 0.03), "never a jump");
            assert!(*after.last().unwrap() < 0.03, "nothing is left when it ends: {:?}", after.last());
            let whole = after.iter().filter(|v| **v == 1.0).count() as f32 * 0.02;
            assert!(whole >= gone_after(level) * 1.4, "the smoke itself is through before the end: {whole}");
            lasted.push(after.len());
        }
        assert!(lasted[0] < lasted[1] && lasted[1] < lasted[2] && lasted[2] < 14 * 50, "{lasted:?}");
    }

    #[test]
    fn smoke_that_starts_again_at_the_very_end_does_not_flash() {
        let mut s = Smoke::default();
        let mut go = |c: Car| s.frame(Some(c), &camera(), 0.02, 2, 1.0, [64, 64], &Around::default());
        let (calm, burning) = (car_at([0.0; 3], [0.0; 3]), spinning(car_at([0.0; 3], [0.0; 3])));
        for _ in 0..100 {
            go(burning);
        }
        let mut was = 1.0;
        while was > 0.3 {
            was = go(calm).unwrap().thick;
        }
        for _ in 0..100 {
            let now = go(burning).unwrap().thick;
            assert!(now - was < 0.05, "{was} to {now}");
            was = now;
        }
        assert_eq!(was, 1.0);
    }

    fn camera() -> View {
        view(&RECORD, [0.1, 5000.0, 50.0, 1.78], [5000.0, 0.1], 50f32.to_radians()).unwrap()
    }

    #[test]
    fn the_smoke_keeps_real_time_below_twenty_pictures_a_second() {
        // 0.30.0 to 0.59.1 let no more than 50 ms pass a picture: at 17 a second the smoke ran in slow motion
        let mut s = Smoke::default();
        let c = spinning(car_at([0.0; 3], [0.0; 3]));
        let times: Vec<f32> = (0..60).filter_map(|_| s.frame(Some(c), &camera(), 0.08, 2, 1.0, [64, 64], &Around::default())).map(|f| f.time).collect();
        let passed = times.last().unwrap() - times[0];
        assert!((passed - 0.08 * (times.len() - 1) as f32).abs() < 0.01, "{passed}");
    }

    #[test]
    fn the_games_own_effect_starts_once_grows_with_the_slide_and_always_stops() {
        let mut p = Puffer::default();
        assert_eq!(p.step(0.05, 1.0), Puff::Nothing);
        let Puff::Start(small) = p.step(0.2, 1.0) else { panic!("it starts") };
        let Puff::Scale(big) = p.step(1.0, 1.0) else { panic!("it grows") };
        assert!(small < big && big <= 1.35, "fuller, not a wall: {small} {big}");
        assert_eq!(p.step(0.99, 1.0), Puff::Nothing, "no call for nothing");
        assert!(matches!(p.step(0.08, 1.0), Puff::Scale(_)), "it does not flicker on the edge");
        assert_eq!(p.step(0.0, 1.0), Puff::Stop);
        assert_eq!(p.step(0.0, 1.0), Puff::Nothing);
        assert!(!p.stop());
        p.step(1.0, 1.0);
        assert!(p.stop(), "leaving the car stops it");
    }

    #[test]
    fn dirt_wakes_the_picture_only_when_it_is_wanted_and_a_dry_road_has_no_dust_in_it() {
        let c = Car { under: [Ground::Dirt; 4], ..car_at([0.0; 3], [0.0, 15.0, 0.0]) };
        let mut c = Car { tyres: c.tyres.map(|t| Tyre { rough: true, ..t }), ..c };
        let go = |s: &mut Smoke, c: Car, ground: bool| s.frame(Some(c), &camera(), 0.04, 2, 1.0, [64, 64], &Around { ground, ..Default::default() });
        assert!((0..50).all(|_| go(&mut Smoke::default(), c, false).is_none()), "switched off: as before");
        let mut s = Smoke::default();
        assert_eq!(go(&mut s, c, true).unwrap().dusty, 1.0, "it starts clean");
        let f = go(&mut s, c, true).unwrap();
        assert!(f.dusty == 2.0 && f.dirt[2][0] > f.dirt[0][0] && f.wheel.iter().all(|w| w[3] == 0.0), "dust, no rubber smoke");
        c.under = [Ground::Hard; 4];
        c = Car { tyres: car_at([0.0; 3], [0.0; 3]).tyres, ..c };
        let mut s = Smoke::default();
        let burn = (0..60).filter_map(|_| go(&mut s, spinning(c), true)).last().unwrap();
        assert!(burn.dusty == 0.0 && burn.bits == 0.0 && burn.wheel[2][3] > 0.5);
    }

    #[test]
    fn a_wet_road_gives_less_smoke() {
        let go = |wet: f32| {
            let mut s = Smoke::default();
            let c = Car { wet, ..spinning(car_at([0.0; 3], [0.0; 3])) };
            (0..100).filter_map(|_| s.frame(Some(c), &camera(), 0.02, 2, 1.0, [64, 64], &Around::default())).last().unwrap().wheel[2][3]
        };
        assert!(go(1.0) < 0.4 * go(0.0));
        assert_eq!(go(f32::NAN), go(0.0), "not read: as dry");
    }

    #[test]
    fn on_a_hill_the_road_leans_with_the_car() {
        let mut c = car_at([0.0; 3], [0.0; 3]);
        assert_eq!(c.slope(), Some([0.0, 0.0]));
        c.contact[0][2] += 0.28;
        c.contact[1][2] += 0.28;
        let s = c.slope().unwrap();
        assert!(s[0].abs() < 1e-5 && (s[1] - 0.1).abs() < 1e-4, "10% uphill to the north: {s:?}");
        c.tyres[0].on_ground = false;
        assert_eq!(c.slope(), None, "a wheel in the air says nothing about the road");
    }

    #[test]
    fn only_the_nearest_cars_push_the_smoke_and_garbage_does_not() {
        let car = |x: f32| {
            let v = crate::lead::Vehicle { index: 1, pos: (x, 0.0, 0.0), heading: (0.0, 1.0), vel: (0.0, 10.0, 0.0), size: ([-1.0, -2.0, -0.5], [1.0, 2.0, 1.0]) };
            other(&v, 0.1)
        };
        assert_eq!(car(5.0)[0][..3], [5.0, 1.0, 0.25], "where it is now, not where it was read");
        assert_eq!(car(5.0)[1][..3], [1.0, 0.0, 0.0], "its right side is east when it goes north");
        let around = Around { others: [90.0, 20.0, f32::NAN, 4.0, 6.0, 8.0, 10.0, 12.0, 14.0].map(car).to_vec(), ..Default::default() };
        let mut s = Smoke::default();
        let c = spinning(car_at([0.0; 3], [0.0; 3]));
        let f = (0..50).filter_map(|_| s.frame(Some(c), &camera(), 0.02, 2, 1.0, [64, 64], &around)).last().unwrap();
        assert_eq!(f.cars, 6.0);
        assert_eq!(f.other.map(|o| o[0][0]), [4.0, 6.0, 8.0, 10.0, 12.0, 14.0]);
    }

    #[test]
    fn the_light_comes_from_above_also_when_the_game_says_nothing_or_nonsense() {
        for read in [None, Some([f32::NAN; 3]), Some([0.0; 3]), Some([0.0, 0.0, -1.0]), Some([1.0, 0.0, 0.0])] {
            let l = light(read);
            assert!((len(l) - 1.0).abs() < 1e-4 && l[2] > 0.1, "{read:?}: {l:?}");
        }
        assert!(dot(light(Some([0.6, 0.0, 0.8])), [0.6, 0.0, 0.8]) > 0.999, "the game's own is used as it is");
    }

    #[test]
    fn the_smoke_is_never_drawn_at_more_than_620_lines() {
        assert_eq!(low_size([1920, 1080]), [960, 540]);
        let l = low_size([3440, 1440]);
        assert!(l[1] <= 620 && (l[0] as f32 / l[1] as f32 - 3440.0 / 1440.0).abs() < 0.01, "{l:?}");
    }
}
