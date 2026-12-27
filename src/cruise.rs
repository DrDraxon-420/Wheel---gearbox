//! Speed limiter and cruise control, from DriveLab 0.6.3's `cruise_control.py` (MIT, DriveLab
//! contributors; codefloe.com/eswrg1243124srg/DriveLab): the speed limit of the road under the car, read from the
//! game's own road table (the one traffic takes its limits from), and the pedals that keep the car at it. Ported to
//! Rust; their constants and logic. DriveLab applies it to a controller; here it shapes the wheel's own throttle and
//! brake before they are written into the car, so it works with pedals.
//!
//! This part is pure (decoding and the controller); `native::roads` reads the table from the game.

use std::collections::{HashMap, HashSet};

/// The speed limit setting: 0 off, 1 the limiter, 2 cruise.
pub const LIMITER: u32 = 1;
pub const CRUISE: u32 = 2;

pub const MPH: f32 = 2.236_936_3;

// ---- the road table

pub const GRID_W: i32 = 60;
pub const GRID_H: i32 = 80;
pub const CELL: f32 = 512.0;
pub const NODE: usize = 0x34;
pub const LINK: usize = 16;
/// Traffic uses a fixed 70 mph on these.
pub const FAST_FLAG: u32 = 1 << 17;
pub const FAST_LIMIT: f32 = 31.2928;
/// Metres from the road line that still count as on it; height difference that keeps bridges and tunnels apart.
pub const REACH: f32 = 22.0;
pub const HEIGHT: f32 = 7.0;

/// A road point: position, limit (m/s), and for an intermediate point the two junctions it lies between.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Node {
    pub x: f32,
    pub y: f32,
    pub z: f32,
    pub limit: f32,
    pub ends: (u32, u32),
}

pub fn region_at(x: f32, y: f32) -> Option<i32> {
    let column = (x / CELL).floor() as i32 + 30;
    let row = (y / CELL).floor() as i32 + 40;
    ((0..GRID_W).contains(&column) && (0..GRID_H).contains(&row)).then_some(row * GRID_W + column)
}

/// IEEE half precision to f32.
pub fn f16(bits: u16) -> f32 {
    let sign = if bits & 0x8000 != 0 { -1.0 } else { 1.0 };
    let exp = (bits >> 10) & 0x1F;
    let frac = (bits & 0x3FF) as f32;
    sign * match exp {
        0 => frac * 2f32.powi(-24),
        0x1F => {
            if frac == 0.0 {
                f32::INFINITY
            } else {
                f32::NAN
            }
        }
        e => (1.0 + frac / 1024.0) * 2f32.powi(i32::from(e) - 15),
    }
}

fn f32_at(b: &[u8], at: usize) -> f32 {
    f32::from_le_bytes([b[at], b[at + 1], b[at + 2], b[at + 3]])
}
fn u32_at(b: &[u8], at: usize) -> u32 {
    u32::from_le_bytes([b[at], b[at + 1], b[at + 2], b[at + 3]])
}
fn u16_at(b: &[u8], at: usize) -> u16 {
    u16::from_le_bytes([b[at], b[at + 1]])
}

/// The nodes of one region's table, in table order.
pub fn decode_nodes(raw: &[u8]) -> Vec<Node> {
    raw.chunks_exact(NODE)
        .map(|n| {
            let flags = u32_at(n, 0xC);
            let (a, b) = (u32_at(n, 0x18), u32_at(n, 0x1C));
            Node {
                x: f32_at(n, 0),
                y: f32_at(n, 4),
                z: f32_at(n, 8),
                limit: if flags & FAST_FLAG != 0 { FAST_LIMIT } else { f16(u16_at(n, 0x24)) },
                ends: (a.min(b), a.max(b)),
            }
        })
        .collect()
}

/// A link: (from region, node, to region, node).
pub fn decode_links(raw: &[u8]) -> Vec<(u16, u16, u16, u16)> {
    raw.chunks_exact(LINK).map(|l| (u16_at(l, 0), u16_at(l, 2), u16_at(l, 4), u16_at(l, 6))).collect()
}

/// The road pieces of a region (pairs of points), and whether every neighbour it links to was loaded (if not, build
/// again later). `nodes_of` gives another region's nodes when loaded.
pub fn segments<'a>(region: i32, nodes: &'a [Node], links: &[(u16, u16, u16, u16)], nodes_of: &dyn Fn(i32) -> Option<&'a [Node]>) -> (Vec<(Node, Node)>, bool) {
    let mut out = Vec::new();
    let mut complete = true;
    let mut linked = HashSet::new();
    let add = |out: &mut Vec<(Node, Node)>, a: Node, b: Node, longest: f32| {
        if (a.x - b.x).hypot(a.y - b.y) <= longest && a != b {
            out.push((a, b));
        }
    };
    for &(from, a, to, b) in links {
        if i32::from(from) != region || usize::from(a) >= nodes.len() {
            continue;
        }
        linked.insert(a as usize);
        let other = if i32::from(to) == region {
            Some(nodes)
        } else if i32::from(to) < GRID_W * GRID_H {
            nodes_of(i32::from(to))
        } else {
            None
        };
        let Some(other) = other else {
            complete = complete && i32::from(to) == region;
            continue;
        };
        if let Some(&q) = other.get(usize::from(b)) {
            add(&mut out, nodes[usize::from(a)], q, 400.0);
        }
    }
    // intermediate points between the same two junctions follow the road in table order
    let mut chains: HashMap<(u32, u32), Vec<Node>> = HashMap::new();
    let mut order: Vec<(u32, u32)> = Vec::new();
    for (i, n) in nodes.iter().enumerate() {
        if !linked.contains(&i) {
            chains.entry(n.ends).or_insert_with(|| {
                order.push(n.ends);
                Vec::new()
            });
            chains.get_mut(&n.ends).map(|c| c.push(*n));
        }
    }
    for ends in order {
        let chain = &chains[&ends];
        for w in chain.windows(2) {
            add(&mut out, w[0], w[1], 80.0);
        }
        let mut junctions = Vec::new();
        for end in [ends.0, ends.1] {
            let r = (end & 0xFFFF) as i32;
            if r < GRID_W * GRID_H {
                if let Some(place) = if r == region { Some(nodes) } else { nodes_of(r) } {
                    if let Some(&j) = place.get((end >> 16) as usize) {
                        junctions.push(j);
                    }
                }
            }
        }
        if !junctions.is_empty() {
            let mut ends_of_chain = vec![chain[0]];
            if chain.len() > 1 {
                ends_of_chain.push(chain[chain.len() - 1]);
            }
            for node in ends_of_chain {
                let nearest = junctions
                    .iter()
                    .min_by(|a, b| (a.x - node.x).hypot(a.y - node.y).total_cmp(&(b.x - node.x).hypot(b.y - node.y)))
                    .copied();
                if let Some(j) = nearest {
                    add(&mut out, node, j, 80.0);
                }
            }
        }
    }
    (out, complete)
}

/// The limit (m/s) of the road the car is on, from the pieces of the regions around it, or None away from any road.
/// `current` (the limit in use) wins near-ties, so side roads and driveways do not flicker in.
pub fn limit_at(pieces: &[&[(Node, Node)]], position: (f32, f32, f32), heading: (f32, f32), current: Option<f32>) -> Option<f32> {
    let (x, y, z) = position;
    let length = heading.0.hypot(heading.1);
    if length < 0.1 {
        return None;
    }
    let (hx, hy) = (heading.0 / length, heading.1 / length);
    let mut best: Option<(f32, f32)> = None;
    for list in pieces {
        for (first, second) in list.iter() {
            if x < first.x.min(second.x) - REACH || x > first.x.max(second.x) + REACH || y < first.y.min(second.y) - REACH || y > first.y.max(second.y) + REACH {
                continue;
            }
            let (sx, sy) = (second.x - first.x, second.y - first.y);
            let size = sx.hypot(sy);
            if size < 0.1 {
                continue;
            }
            let along = (((x - first.x) * sx + (y - first.y) * sy) / (size * size)).clamp(0.0, 1.0);
            let away = (first.x + sx * along - x).hypot(first.y + sy * along - y);
            let height = (first.z + (second.z - first.z) * along - z).abs();
            if away > REACH || height > HEIGHT {
                continue;
            }
            let value = if along < 0.5 { first.limit } else { second.limit };
            if !(value > 1.0 && value < 90.0) {
                continue;
            }
            let aligned = (hx * sx + hy * sy).abs() / size;
            let mut cost = away + height + 25.0 * (1.0 - aligned);
            if current.is_some_and(|c| (value - c).abs() > 0.1) {
                cost += 3.0;
            }
            if best.is_none_or(|b| cost < b.0) {
                best = Some((cost, value));
            }
        }
    }
    best.filter(|b| b.0 < 32.0).map(|b| b.1)
}

/// The player's lane ahead (DriveLab's `RoadMap.path`): metres left of the road line, and points (x, y, distance
/// along) at that same offset, following the straightest way at every junction (preferring the road that keeps its
/// limit when two are about as straight). None away from a road.
pub fn lane_path(pieces: &[&[(Node, Node)]], position: (f32, f32, f32), heading: (f32, f32), length: f32) -> Option<crate::lead::Lane> {
    let (x, y, z) = position;
    let hl = heading.0.hypot(heading.1);
    if hl < 0.1 {
        return None;
    }
    let (hx, hy) = (heading.0 / hl, heading.1 / hl);
    let key = |n: &Node| (n.x.to_bits(), n.y.to_bits(), n.z.to_bits());
    let mut joins: HashMap<(u32, u32, u32), Vec<Node>> = HashMap::new();
    for list in pieces {
        for (a, b) in list.iter() {
            joins.entry(key(a)).or_default().push(*b);
            joins.entry(key(b)).or_default().push(*a);
        }
    }
    let mut best: Option<(f32, Node, Node, f32, f32)> = None;
    for list in pieces {
        for (first, second) in list.iter() {
            if x < first.x.min(second.x) - REACH || x > first.x.max(second.x) + REACH || y < first.y.min(second.y) - REACH || y > first.y.max(second.y) + REACH {
                continue;
            }
            let (sx, sy) = (second.x - first.x, second.y - first.y);
            let size = sx.hypot(sy);
            if size < 0.5 {
                continue;
            }
            let (sx, sy) = (sx / size, sy / size);
            let along = (x - first.x) * sx + (y - first.y) * sy;
            let facing = hx * sx + hy * sy;
            if !(-2.0..=size + 2.0).contains(&along) || facing.abs() < 0.9 || (first.z + (second.z - first.z) * along / size - z).abs() > HEIGHT {
                continue;
            }
            let side = (y - first.y) * sx - (x - first.x) * sy;
            let (f, s, side, along) = if facing < 0.0 { (*second, *first, -side, size - along) } else { (*first, *second, side, along) };
            let cost = side.abs() + 20.0 * (1.0 - facing.abs());
            if side.abs() < REACH && best.is_none_or(|b| cost < b.0) {
                best = Some((cost, f, s, side, along));
            }
        }
    }
    let (_, first, second, offset, along) = best?;
    let dist = |a: &Node, b: &Node| (a.x - b.x).hypot(a.y - b.y);
    let mut line = vec![first, second];
    let mut reach = dist(&first, &second) - along;
    while reach < length && line.len() < 80 {
        let (a, b) = (line[line.len() - 2], line[line.len() - 1]);
        let (ax, ay, size) = (b.x - a.x, b.y - a.y, dist(&a, &b));
        let joined: Vec<Node> = joins.get(&key(&b)).cloned().unwrap_or_default();
        let mut pool = joined.clone();
        if joined.len() <= 1 {
            // nodes near a loose road end: some pieces of one road are not linked
            for list in pieces {
                for (p, q) in list.iter() {
                    for n in [p, q] {
                        if dist(n, &b) < 45.0 && !pool.contains(n) {
                            pool.push(*n);
                        }
                    }
                }
            }
        }
        let mut options: Vec<(f32, f32, Node, f32)> = Vec::new();
        for q in pool {
            let step = dist(&b, &q);
            if line.contains(&q) || step < 0.5 || (q.z - b.z).abs() > HEIGHT {
                continue;
            }
            let turn = (ax * (q.x - b.x) + ay * (q.y - b.y)) / (size * step);
            let score = turn - if (q.limit - b.limit).abs() > 0.1 { 0.03 } else { 0.0 } - if joined.contains(&q) { 0.0 } else { step / 200.0 };
            options.push((score, turn, q, step));
        }
        let Some(&(_, turn, q, step)) = options.iter().max_by(|a, b| a.0.total_cmp(&b.0).then(a.1.total_cmp(&b.1))) else { break };
        if turn < 0.7 {
            break;
        }
        line.push(q);
        reach += step;
    }
    let mut points = Vec::with_capacity(line.len());
    let mut total = -along;
    for i in 0..line.len() {
        let (before, after) = (line[i.saturating_sub(1)], line[(i + 1).min(line.len() - 1)]);
        let (dx, dy) = (after.x - before.x, after.y - before.y);
        let size = dx.hypot(dy).max(1e-6);
        if i > 0 {
            total += dist(&line[i - 1], &line[i]);
        }
        points.push((line[i].x - dy / size * offset, line[i].y + dx / size * offset, total));
    }
    Some((offset, points))
}

// ---- the controller

/// What to do with the pedals: leave them, cap the throttle, or hold both for the driver.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Pedals {
    Untouched,
    Cap(f32),
    Hold { throttle: f32, brake: f32 },
}

#[derive(Clone, Debug)]
pub struct CruiseControl {
    pub limit: Option<f32>,
    candidate: Option<f32>,
    candidate_for: f32,
    lost_for: f32,
    pub engaged: bool,
    target: Option<f32>,
    trim: f32,
    steady: f32,
    sent: f32,
    /// Over or under the road's limit (m/s), and how quickly a held speed climbs and falls (m/s²; 0.23.1).
    pub offset: f32,
    pub accel: f32,
    pub decel: f32,
}

impl Default for CruiseControl {
    fn default() -> Self {
        CruiseControl {
            limit: None,
            candidate: None,
            candidate_for: 0.0,
            lost_for: 0.0,
            engaged: false,
            target: None,
            trim: 0.2,
            steady: 0.2,
            sent: 0.0,
            offset: 0.0,
            accel: Self::ACCEL,
            decel: Self::DECEL,
        }
    }
}

/// The limit offsets the menu offers (mph), and the one at an index.
pub const OFFSETS: [&str; 13] = ["-30 mph", "-25 mph", "-20 mph", "-15 mph", "-10 mph", "-5 mph", "the limit", "+5 mph", "+10 mph", "+15 mph", "+20 mph", "+25 mph", "+30 mph"];
pub fn offset_mps(index: u32) -> f32 {
    (index.min(12) as f32 - 6.0) * 5.0 / MPH
}

impl CruiseControl {
    const KP: f32 = 0.22;
    const KI: f32 = 0.10;
    const ACCEL: f32 = 1.5;
    const DECEL: f32 = 2.0;
    const GAS: f32 = 0.6;
    const GAS_RATE: f32 = 0.8;
    const BRAKE_MAX: f32 = 0.30;
    const FOLLOW_BRAKE: f32 = 0.50;
    const STOP_GAP: f32 = 4.0;
    const HEADWAY: f32 = 1.8;
    const COMFORT: f32 = 3.0;
    const DROP_BACK: f32 = 2.5;
    const KEEP: f32 = 3.0;
    const CONFIRM: f32 = 0.5;

    pub fn reset(&mut self) {
        let (offset, accel, decel) = (self.offset, self.accel, self.decel);
        *self = CruiseControl { offset, accel, decel, ..CruiseControl::default() };
    }

    /// Feed the road lookup; smooths over junctions and short gaps.
    pub fn observe_limit(&mut self, limit: Option<f32>, elapsed: f32) {
        let Some(limit) = limit else {
            self.candidate = None;
            self.lost_for += elapsed;
            if self.lost_for > Self::KEEP {
                self.limit = None;
                self.engaged = false;
            }
            return;
        };
        self.lost_for = 0.0;
        if self.limit.is_none_or(|l| (limit - l).abs() < 0.1) {
            self.limit = Some(limit);
            self.candidate = None;
            return;
        }
        if self.candidate.is_none_or(|c| (limit - c).abs() > 0.1) {
            self.candidate = Some(limit);
            self.candidate_for = 0.0;
        }
        self.candidate_for += elapsed;
        if self.candidate_for >= Self::CONFIRM {
            self.limit = Some(limit);
            self.candidate = None;
        }
    }

    /// Fastest speed that still closes up on a lead gently.
    pub fn follow_speed(gap: f32, lead_speed: f32) -> f32 {
        let spare = gap - Self::STOP_GAP - Self::HEADWAY * lead_speed;
        let (gain, knee) = (0.6, Self::COMFORT / 0.36);
        if spare > knee {
            return lead_speed + (2.0 * Self::COMFORT * (spare - knee / 2.0)).sqrt();
        }
        (lead_speed + if spare > 0.0 { gain * spare } else { (-Self::DROP_BACK).max(0.35 * spare) }).max(0.0)
    }

    /// `speed` forward (m/s); `throttle`, `brake` the driver's pedals (0..1); `handbrake` held; `lead` (gap m, speed
    /// m/s) of a vehicle to stay behind (only while held).
    #[allow(clippy::too_many_arguments)]
    pub fn update(&mut self, mode: u32, speed: f32, throttle: f32, brake: f32, handbrake: bool, elapsed: f32, hold_allowed: bool, lead: Option<(f32, f32)>) -> Pedals {
        let finite = [speed, throttle, brake].iter().all(|v| v.is_finite()) && lead.is_none_or(|l| l.0.is_finite() && l.1.is_finite());
        let Some(limit) = self.limit.map(|l| (l + self.offset).max(2.0)).filter(|_| (mode == LIMITER || mode == CRUISE) && elapsed > 0.0 && elapsed <= 0.2 && finite) else {
            self.engaged = false;
            self.target = None;
            return Pedals::Untouched;
        };
        let follow = lead.map_or(f32::INFINITY, |(g, s)| Self::follow_speed(g, s));
        // deceleration that ends 2.5 m short of touching the lead
        let needed = match lead {
            Some((gap, ls)) if speed > ls => (speed - ls).powi(2) / (2.0 * (gap - 2.5).max(0.5)),
            _ => 0.0,
        };
        let crawling = speed < (3.5f32).min(limit * 0.4);
        if mode != CRUISE || !hold_allowed || brake > 0.05 || handbrake || speed < -1.0 || (crawling && !(self.engaged && lead.is_some())) {
            self.engaged = false;
        } else if throttle > 0.1 && speed > (6.7f32).min(limit * 0.6) {
            self.engaged = true;
        }
        if (speed < 0.0 && !self.engaged) || brake > 0.05 {
            self.target = None;
            return Pedals::Untouched;
        }
        let driving = throttle > 0.1 || !self.engaged;
        let goal = if driving {
            self.target = None;
            self.sent = throttle;
            limit
        } else {
            let mut target = self.target.unwrap_or(speed);
            let ahead = limit.min(follow) - target;
            if ahead > 0.0 {
                target += ahead.min(self.accel.min(0.25 + 0.4 * ahead) * elapsed);
            } else {
                // ease off; only a lead that really needs it is braked for harder
                let rate = (if follow < limit { Self::COMFORT } else { self.decel }).max(1.5 * needed + 1.0);
                target += ahead.max(-rate * elapsed);
            }
            // do not let the goal run away from a car that cannot follow it
            target = (speed - 4.0).max(0.0).max((speed + 4.0).min(target));
            self.target = Some(target);
            target
        };
        let error = goal - speed;
        let wanted = Self::KP * error + self.trim;
        let limited_by_driver = driving && throttle < wanted;
        // throttle that is already capped must not keep winding the trim up
        let capped = limited_by_driver || (!driving && wanted > Self::GAS);
        if error < 0.0 && !driving {
            self.trim += Self::KI * error * elapsed * if error < -1.0 && self.trim > self.steady { 4.0 } else { 1.0 };
        } else if error.abs() < 2.5 && !(capped && error > 0.0) {
            self.trim += Self::KI * error * elapsed * if error > 0.0 && self.trim < self.steady - 0.05 { 5.0 } else { 1.0 };
        }
        // below zero the trim is a light brake for downhills; only a held cruise brakes
        self.trim = self.trim.clamp(if driving { 0.0 } else { -Self::BRAKE_MAX }, 1.0);
        let command = Self::KP * error + self.trim;
        let output = command.clamp(0.0, 1.0);
        if driving {
            return Pedals::Cap(output);
        }
        if speed < 0.7 && follow < 1.0 {
            // standing behind the lead: the brake pedal would select reverse
            self.target = Some(speed);
            self.trim = 0.1;
            self.sent = 0.0;
            return Pedals::Hold { throttle: 0.0, brake: 0.0 };
        }
        let mut gas = if error > 2.0 { output } else { output.min(Self::GAS) };
        gas = gas.min(self.sent + Self::GAS_RATE * elapsed);
        self.sent = gas;
        if error.abs() < 0.4 && gas > 0.02 {
            self.steady += (gas - self.steady) * (elapsed / 3.0).min(1.0);
        }
        let mut stop = (0.4 * (-command - 0.04)).clamp(0.0, Self::BRAKE_MAX);
        if needed > 1.5 {
            gas = 0.0;
            stop = stop.max(Self::FOLLOW_BRAKE.min(needed / 12.0));
        }
        Pedals::Hold { throttle: gas, brake: if speed < 0.7 { 0.0 } else { stop } }
    }
}

/// The wheel's pedals after the cruise control: throttle capped, or both held.
pub fn apply(p: Pedals, throttle: f32, brake: f32) -> (f32, f32) {
    match p {
        Pedals::Untouched => (throttle, brake),
        Pedals::Cap(c) => (throttle.min(c), brake),
        Pedals::Hold { throttle, brake } => (throttle, brake),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn node(x: f32, y: f32, limit: f32) -> Node {
        Node { x, y, z: 0.0, limit, ends: (0, 0) }
    }

    #[test]
    fn half_floats_and_nodes_decode() {
        assert_eq!(f16(0x3C00), 1.0);
        assert!((f16(0x4F80) - 30.0).abs() < 1e-3);
        let mut raw = vec![0u8; NODE * 2];
        raw[0..4].copy_from_slice(&10.0f32.to_le_bytes());
        raw[0x24..0x26].copy_from_slice(&0x4F80u16.to_le_bytes());
        raw[NODE + 0xC..NODE + 0x10].copy_from_slice(&FAST_FLAG.to_le_bytes());
        let n = decode_nodes(&raw);
        assert_eq!(n.len(), 2);
        assert_eq!(n[0].x, 10.0);
        assert!((n[0].limit - 30.0).abs() < 1e-3);
        assert_eq!(n[1].limit, FAST_LIMIT);
        assert_eq!(region_at(0.0, 0.0), Some(40 * 60 + 30));
        assert_eq!(region_at(1e6, 0.0), None);
    }

    #[test]
    fn the_road_under_the_car_gives_its_limit() {
        // a 20 m/s road along x, and a 13 m/s side road along y crossing it
        let main = [(node(0.0, 0.0, 20.0), node(200.0, 0.0, 20.0))];
        let side = [(node(100.0, -100.0, 13.0), node(100.0, 100.0, 13.0))];
        let pieces: [&[(Node, Node)]; 2] = [&main, &side];
        assert_eq!(limit_at(&pieces, (50.0, 3.0, 0.0), (1.0, 0.0), None), Some(20.0));
        // at the crossing, heading along the main road: the main road (aligned)
        assert_eq!(limit_at(&pieces, (100.0, 1.0, 0.0), (1.0, 0.1), None), Some(20.0));
        // heading up the side road there: the side road
        assert_eq!(limit_at(&pieces, (100.0, 1.0, 0.0), (0.0, 1.0), None), Some(13.0));
        // far off any road: none
        assert_eq!(limit_at(&pieces, (50.0, 60.0, 0.0), (1.0, 0.0), None), None);
        // a bridge 10 m above: not this road
        assert_eq!(limit_at(&pieces, (50.0, 0.0, 10.0), (1.0, 0.0), None), None);
    }

    #[test]
    fn the_lane_ahead_follows_the_straightest_road() {
        // a straight road north, and at its end a junction: on north, or a turn east
        let n = |x: f32, y: f32| node(x, y, 20.0);
        let pieces_v = vec![(n(0.0, 0.0), n(0.0, 50.0)), (n(0.0, 50.0), n(0.0, 120.0)), (n(0.0, 50.0), n(60.0, 50.0)), (n(0.0, 120.0), n(0.0, 200.0))];
        let pieces: [&[(Node, Node)]; 1] = [&pieces_v];
        // 2 m left of the line, heading north
        let (offset, points) = lane_path(&pieces, (-2.0, 10.0, 0.0), (0.0, 1.0), 160.0).unwrap();
        assert!((offset - 2.0).abs() < 1e-3, "{offset}");
        assert!(points.iter().all(|p| (p.0 + 2.0).abs() < 1e-3), "{points:?}");
        assert!(points.last().unwrap().2 >= 160.0);
        // heading the other way on the same road: the lane runs south and ends where the road does
        let (_, back) = lane_path(&pieces, (2.0, 100.0, 0.0), (0.0, -1.0), 160.0).unwrap();
        assert!(back.last().unwrap().1 <= 0.0 + 1e-3);
        assert!(lane_path(&pieces, (40.0, 10.0, 0.0), (0.0, 1.0), 160.0).is_none());
    }

    #[test]
    fn links_and_chains_make_road_pieces() {
        // nodes 0 and 1 linked; 2, 3 an intermediate chain between junctions 0 and 1 of this region
        let r = 2430;
        let j = |i: u32| (i << 16) | r as u32;
        let nodes = vec![
            Node { x: 0.0, y: 0.0, z: 0.0, limit: 20.0, ends: (0, 0) },
            Node { x: 100.0, y: 0.0, z: 0.0, limit: 20.0, ends: (0, 0) },
            Node { x: 30.0, y: 0.0, z: 0.0, limit: 20.0, ends: (j(0), j(1)) },
            Node { x: 60.0, y: 0.0, z: 0.0, limit: 20.0, ends: (j(0), j(1)) },
        ];
        let links = vec![(r as u16, 0, r as u16, 1)];
        let none = |_: i32| -> Option<&[Node]> { None };
        let (segs, complete) = segments(r, &nodes, &links, &none);
        assert!(complete);
        // the link, the chain's own piece, and the chain's two ends to their nearest junctions
        assert_eq!(segs.len(), 4, "{segs:?}");
    }

    #[test]
    fn the_limiter_caps_and_never_presses_gas() {
        let mut c = CruiseControl::default();
        c.observe_limit(Some(20.0), 0.1);
        // well under the limit, full throttle: the cap lets it through
        let p = c.update(LIMITER, 10.0, 1.0, 0.0, false, 0.05, true, None);
        assert!(matches!(p, Pedals::Cap(x) if x > 0.9), "{p:?}");
        // at the limit, the cap comes down to what holds it; the driver's lift is respected
        let mut cap = 1.0;
        for _ in 0..200 {
            if let Pedals::Cap(x) = c.update(LIMITER, 21.0, 1.0, 0.0, false, 0.05, true, None) {
                cap = x;
            }
        }
        // over the limit the cap closes; a driver lifting below a cap keeps their own throttle
        assert!(cap < 0.05, "{cap}");
        assert_eq!(apply(Pedals::Cap(0.5), 0.1, 0.0).0, 0.1);
        // no throttle: nothing pressed for the driver
        let p = c.update(LIMITER, 15.0, 0.0, 0.0, false, 0.05, true, None);
        assert!(matches!(p, Pedals::Cap(_)));
        assert_eq!(apply(p, 0.0, 0.0), (0.0, 0.0));
    }

    #[test]
    fn cruise_holds_the_limit_after_the_gas_and_the_brake_cancels() {
        let mut c = CruiseControl::default();
        c.observe_limit(Some(25.0), 0.1);
        // gas at speed engages it
        c.update(CRUISE, 22.0, 0.8, 0.0, false, 0.05, true, None);
        assert!(c.engaged);
        // a simple car: acceleration from the pedals, drag
        let mut v = 22.0f32;
        for _ in 0..1200 {
            let (t, b) = apply(c.update(CRUISE, v, 0.0, 0.0, false, 0.05, true, None), 0.0, 0.0);
            v += (6.0 * t - 9.0 * b - 0.004 * v * v - 0.3) * 0.05;
        }
        assert!((v - 25.0).abs() < 1.0, "held {v}");
        // the brake cancels: pedals back to the driver
        assert_eq!(c.update(CRUISE, v, 0.0, 0.3, false, 0.05, true, None), Pedals::Untouched);
        assert!(!c.engaged);
    }

    #[test]
    fn the_offset_moves_the_limit_and_survives_a_reset() {
        let mut c = CruiseControl::default();
        c.offset = offset_mps(4); // -10 mph
        c.observe_limit(Some(70.0 / MPH), 0.1);
        let mut v = 30.0f32;
        c.update(CRUISE, v, 0.8, 0.0, false, 0.05, true, None);
        for _ in 0..2400 {
            let (t, b) = apply(c.update(CRUISE, v, 0.0, 0.0, false, 0.05, true, None), 0.0, 0.0);
            v += (6.0 * t - 9.0 * b - 0.004 * v * v - 0.3) * 0.05;
        }
        assert!((v * MPH - 60.0).abs() < 2.0, "held {} mph", v * MPH);
        c.reset();
        assert!((c.offset - offset_mps(4)).abs() < 1e-6);
        assert_eq!(OFFSETS[6], "the limit");
    }

    #[test]
    fn a_new_limit_must_last_half_a_second() {
        let mut c = CruiseControl::default();
        c.observe_limit(Some(20.0), 0.1);
        c.observe_limit(Some(13.0), 0.2);
        assert_eq!(c.limit, Some(20.0));
        c.observe_limit(Some(13.0), 0.4);
        assert_eq!(c.limit, Some(13.0));
        // three seconds off any road: no limit
        for _ in 0..40 {
            c.observe_limit(None, 0.1);
        }
        assert_eq!(c.limit, None);
    }
}
