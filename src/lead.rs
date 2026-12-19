//! The vehicle ahead in the player's own path, for cruise control's distance keeping (0.23.2). From DriveLab
//! 0.6.3's `lead_vehicle.py` (`LeadFinder`, MIT, DriveLab contributors), ported to Rust with its tests; the
//! game-side listing of nearby vehicles is in `native::traffic`.

/// A vehicle: its index in the game's vehicle table, position, forward (x, y, unit), velocity, and its box (low,
/// high corners in its own frame: x across, y along).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Vehicle {
    pub index: u32,
    pub pos: (f32, f32, f32),
    pub heading: (f32, f32),
    pub vel: (f32, f32, f32),
    pub size: ([f32; 3], [f32; 3]),
}

/// The player's lane ahead: metres left of the road line, and points (x, y, distance along).
pub type Lane = (f32, Vec<(f32, f32, f32)>);

/// Picks the vehicle to follow: (gap in metres, speed along the path in m/s).
#[derive(Clone, Debug, Default)]
pub struct LeadFinder {
    pub lead: Option<(f32, f32)>,
    index: Option<u32>,
    waiting: Option<u32>,
    since: f32,
    seen: f32,
    updated: f32,
    headings: Vec<(f32, (f32, f32))>,
    leaving: Vec<u32>,
}

const CONFIRM: f32 = 0.15;
const CONFIRM_FAR: f32 = 0.35;
const FAR_ASIDE: f32 = 1.6;
const KEEP: f32 = 1.0;
const HOLD_ASIDE: f32 = 0.7;

fn dot(a: (f32, f32), b: (f32, f32)) -> f32 {
    a.0 * b.0 + a.1 * b.1
}

impl LeadFinder {
    pub fn reset(&mut self) {
        *self = LeadFinder::default();
    }

    fn curvature(&mut self, heading: (f32, f32), speed: f32, tick: f32) -> f32 {
        self.headings.retain(|h| tick - h.0 < 0.35);
        self.headings.push((tick, heading));
        let (then, before) = self.headings[0];
        if tick - then < 0.1 || speed < 3.0 {
            return 0.0;
        }
        let turn = (before.0 * heading.1 - before.1 * heading.0).atan2(dot(before, heading));
        (turn / (tick - then) / speed).clamp(-0.08, 0.08)
    }

    /// (distance along, distance aside, direction, side) on the lane ahead; side 1 is right.
    fn along(points: &[(f32, f32, f32)], p: (f32, f32, f32)) -> Option<(f32, f32, (f32, f32), f32)> {
        let mut best: Option<(f32, f32, (f32, f32), f32)> = None;
        for w in points.windows(2) {
            let (a, b) = (w[0], w[1]);
            let (sx, sy) = (b.0 - a.0, b.1 - a.1);
            let size = sx.hypot(sy);
            if size < 0.01 {
                continue;
            }
            let t = (((p.0 - a.0) * sx + (p.1 - a.1) * sy) / (size * size)).clamp(0.0, 1.0);
            let (ex, ey) = (p.0 - a.0 - sx * t, p.1 - a.1 - sy * t);
            let aside = ex.hypot(ey);
            if best.is_none_or(|b| aside < b.1) {
                best = Some((a.2 + (b.2 - a.2) * t, aside, (sx / size, sy / size), if ex * sy > ey * sx { 1.0 } else { -1.0 }));
            }
        }
        best
    }

    fn candidates(&mut self, own: &Vehicle, vehicles: &[Vehicle], lane: Option<&Lane>, curvature: f32) -> Vec<(f32, f32, u32)> {
        self.leaving.clear();
        let (position, heading, bx) = (own.pos, own.heading, own.size);
        let (half, nose) = ((bx.1[0] - bx.0[0]) / 2.0, bx.1[1]);
        let mut out = Vec::new();
        for v in vehicles {
            let (dx, dy) = (v.pos.0 - position.0, v.pos.1 - position.1);
            let ahead = dx * heading.0 + dy * heading.1;
            if v.index == own.index || ahead < 1.0 || (v.pos.2 - position.2).abs() > 4.0 + ahead * 0.12 {
                continue;
            }
            let right = dx * heading.1 - dy * heading.0 + curvature * ahead * ahead / 2.0;
            let (mut aside, mut side) = (right.abs(), if right > 0.0 { 1.0 } else { -1.0 });
            let followed = Some(v.index) == self.index && self.lead.is_some();
            let (mut distance, mut way) = (ahead, heading);
            let place = lane.and_then(|l| Self::along(&l.1, v.pos));
            let near = aside;
            // straight ahead and pointing our way: believable without (or against) the road data
            let aligned = near < if followed { 2.2 } else { 1.3 } && ahead < if followed { 90.0 } else { 70.0 } && dot(v.heading, heading) > 0.985;
            match place {
                Some(p) if p.0 > 0.0 && ahead >= 18.0 => {
                    (distance, aside, way, side) = p;
                    if near < aside && ((aligned && aside < 4.0) || (ahead < 30.0 && near < 1.5 && aside < 2.5)) {
                        aside = near;
                        side = if right > 0.0 { 1.0 } else { -1.0 };
                    }
                }
                _ if ahead > 40.0 && !aligned => continue,
                _ => {}
            }
            let cosine = dot(v.heading, way).abs();
            let sine = (1.0 - cosine * cosine).max(0.0).sqrt();
            let (length, width) = (v.size.1[1] - v.size.0[1], v.size.1[0] - v.size.0[0]);
            let mut reach = half + (sine * length + cosine * width) / 2.0 - 0.2;
            if sine > 0.5 && aside > 2.4 {
                reach -= 0.4; // turned in the next lane: only its tail is near ours
            }
            let limit = if distance > 25.0 { reach.min(FAR_ASIDE) } else { reach };
            if aside > limit + if followed { HOLD_ASIDE } else { 0.0 } {
                continue;
            }
            let speed = v.vel.0 * way.0 + v.vel.1 * way.1;
            let across = (v.vel.0 * way.1 - v.vel.1 * way.0).abs();
            let gap = (distance - nose - (cosine * length + sine * width) / 2.0).max(0.0);
            // turning off or changing lane: clear of us by the time we get there
            let outward = (v.vel.0 * way.1 - v.vel.1 * way.0) * side;
            let closing = own.vel.0 * heading.0 + own.vel.1 * heading.1 - speed;
            if outward > 0.5 && aside > 1.2 && aside + outward * (gap / closing.max(1.0)).min(3.0) > reach + 0.3 {
                self.leaving.push(v.index);
                continue;
            }
            // oncoming cars (also standing ones), and cars just crossing well ahead, are not followed
            let facing_us = dot(v.heading, way) < -0.5;
            if speed < -2.0 || (gap > 12.0 && facing_us) || (across > 3.0 && gap > 25.0) {
                continue;
            }
            out.push((gap, speed.max(0.0), v.index));
        }
        out
    }

    /// The lead to follow now, or None.
    pub fn update(&mut self, own: &Vehicle, vehicles: &[Vehicle], lane: Option<&Lane>, speed: f32, tick: f32) -> Option<(f32, f32)> {
        let curvature = self.curvature(own.heading, speed, tick);
        let best = self
            .candidates(own, vehicles, lane, curvature)
            .into_iter()
            .min_by(|a, b| a.0.total_cmp(&b.0).then(a.1.total_cmp(&b.1)).then(a.2.cmp(&b.2)));
        let recent = self.lead.is_some() && tick - self.seen <= KEEP && !self.index.is_some_and(|i| self.leaving.contains(&i));
        if recent && best.is_none_or(|b| Some(b.2) != self.index) {
            // not seen just now: assume it carries on at the same speed
            let step = (tick - self.updated).clamp(0.0, 0.2);
            if let Some((gap, ls)) = self.lead {
                self.lead = Some(((gap - (speed - ls) * step).max(0.0), ls));
            }
        }
        self.updated = tick;
        let Some(best) = best else {
            self.waiting = None;
            if !recent {
                self.lead = None;
                self.index = None;
            }
            return self.lead;
        };
        if Some(best.2) != self.index {
            // keep the old lead until the new one has proved itself
            if self.waiting != Some(best.2) {
                self.waiting = Some(best.2);
                self.since = tick;
            }
            if tick - self.since < if best.0 > 25.0 { CONFIRM_FAR } else { CONFIRM } {
                if !recent {
                    self.lead = None;
                    self.index = None;
                }
                return self.lead;
            }
            self.index = Some(best.2);
        }
        self.waiting = None;
        self.seen = tick;
        self.lead = Some((best.0, best.1));
        self.lead
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cruise::{apply, CruiseControl, CRUISE, MPH};

    const BOX: ([f32; 3], [f32; 3]) = ([-0.95, -2.3, -0.7], [0.95, 2.3, 0.8]);

    fn car(index: u32, x: f32, y: f32, heading: (f32, f32), speed: f32, size: ([f32; 3], [f32; 3])) -> Vehicle {
        Vehicle { index, pos: (x, y, 0.0), heading, vel: (heading.0 * speed, heading.1 * speed, 0.0), size }
    }
    fn c(index: u32, x: f32, y: f32) -> Vehicle {
        car(index, x, y, (0.0, 1.0), 0.0, BOX)
    }

    fn find(others: &[Vehicle], lane: Option<&Lane>, speed: f32) -> Option<(f32, f32)> {
        let mut f = LeadFinder::default();
        let own = car(1, 0.0, 0.0, (0.0, 1.0), speed, BOX);
        let mut all = vec![own];
        all.extend_from_slice(others);
        let mut lead = None;
        for step in 0..10 {
            lead = f.update(&own, &all, lane, speed, step as f32 * 0.05);
        }
        lead
    }

    #[test]
    fn gap_is_bumper_to_bumper() {
        let (gap, speed) = find(&[car(2, 0.0, 20.0, (0.0, 1.0), 8.0, BOX)], None, 15.0).unwrap();
        assert!((gap - (20.0 - 4.6)).abs() < 1e-4);
        assert!((speed - 8.0).abs() < 1e-4);
    }

    #[test]
    fn nearest_in_lane_wins_and_other_lanes_are_ignored() {
        assert!((find(&[c(2, 0.0, 30.0), c(3, 0.5, 15.0), c(4, 3.6, 10.0)], None, 15.0).unwrap().0 - 10.4).abs() < 1e-4);
        assert!(find(&[c(2, 3.2, 12.0), car(3, -3.4, 12.0, (0.0, -1.0), 15.0, BOX), c(4, 0.0, -9.0)], None, 15.0).is_none());
    }

    #[test]
    fn oncoming_and_distant_crossing_cars_are_ignored() {
        assert!(find(&[car(2, 0.0, 30.0, (0.0, -1.0), 12.0, BOX)], None, 15.0).is_none());
        assert!(find(&[car(2, 0.0, 30.0, (0.0, -1.0), 0.0, BOX)], None, 15.0).is_none());
        assert!(find(&[car(2, 0.0, 35.0, (1.0, 0.0), 10.0, BOX)], None, 15.0).is_none());
        assert!(find(&[car(2, 0.0, 12.0, (1.0, 0.0), 10.0, BOX)], None, 15.0).is_some());
    }

    #[test]
    fn follows_the_lane_round_a_bend() {
        let radius = 60.0f32;
        let bend: Vec<(f32, f32, f32)> = (0..31).map(|i| i as f32 * 0.05).map(|a| (radius - radius * a.cos(), radius * a.sin(), radius * a)).collect();
        let lane: Lane = (0.0, bend);
        let angle = 0.8f32;
        let ahead = car(2, radius - radius * angle.cos(), radius * angle.sin(), (angle.sin(), angle.cos()), 5.0, BOX);
        let (gap, speed) = find(&[ahead], Some(&lane), 15.0).unwrap();
        assert!((gap - (radius * angle - 4.6)).abs() < 0.5, "{gap}");
        assert!((speed - 5.0).abs() < 0.2);
        assert!(find(&[c(3, 0.0, 55.0)], Some(&lane), 15.0).is_none());
    }

    #[test]
    fn wide_truck_in_the_next_lane_is_not_followed() {
        let truck = ([-1.7, -5.8, -1.9], [1.7, 5.8, 1.6]);
        let straight: Lane = (0.0, (0..17).map(|i| (0.0, i as f32 * 10.0, i as f32 * 10.0)).collect());
        assert!(find(&[car(2, 2.1, 70.0, (0.0, 1.0), 0.0, truck)], Some(&straight), 15.0).is_none());
        assert!(find(&[car(2, 0.3, 70.0, (0.0, 1.0), 0.0, truck)], Some(&straight), 15.0).is_some());
    }

    #[test]
    fn short_dropouts_keep_the_lead() {
        let mut f = LeadFinder::default();
        let (own, other) = (car(1, 0.0, 0.0, (0.0, 1.0), 10.0, BOX), c(2, 0.0, 20.0));
        for step in 0..5 {
            f.update(&own, &[own, other], None, 10.0, step as f32 * 0.05);
        }
        assert!(f.update(&own, &[own], None, 10.0, 0.5).is_some());
        assert!(f.update(&own, &[own], None, 10.0, 1.5).is_none());
    }

    #[test]
    fn car_straight_ahead_counts_without_road_data() {
        assert!((find(&[car(2, 0.5, 60.0, (0.0, 1.0), 5.0, BOX)], None, 15.0).unwrap().0 - 55.4).abs() < 1e-3);
        assert!(find(&[car(2, 2.0, 60.0, (0.0, 1.0), 5.0, BOX)], None, 15.0).is_none());
    }

    #[test]
    fn vehicle_turning_off_from_the_next_lane_is_ignored() {
        let truck = ([-1.2, -2.9, -0.5], [1.2, 2.9, 1.4]);
        for size in [BOX, truck] {
            for side in [1.0f32, -1.0] {
                for angle in [20.0f32, 35.0, 50.0, 70.0, 90.0] {
                    let a = angle.to_radians() * side;
                    for aside in [2.9f32, 3.3, 3.8] {
                        for distance in [8.0f32, 15.0, 25.0] {
                            let other = car(2, aside * side, distance, (a.sin(), a.cos()), 4.0, size);
                            assert!(find(&[other], None, 12.0).is_none(), "{angle} {aside} {distance}");
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn vehicle_turning_into_our_lane_is_followed() {
        assert!(find(&[car(2, 2.0, 12.0, (-0.5, 0.866), 4.0, BOX)], None, 12.0).is_some());
    }

    #[test]
    fn lead_turning_off_is_let_go_once_it_is_clearing() {
        let mut f = LeadFinder::default();
        let own = car(1, 0.0, 0.0, (0.0, 1.0), 10.0, BOX);
        for step in 0..10 {
            f.update(&own, &[own, car(2, 0.0, 20.0, (0.0, 1.0), 6.0, BOX)], None, 10.0, step as f32 * 0.05);
        }
        assert!(f.lead.is_some());
        assert!(f.update(&own, &[own, car(2, 1.8, 22.0, (0.77, 0.64), 5.0, BOX)], None, 10.0, 0.55).is_none());
    }

    #[test]
    fn lead_drifting_off_line_is_kept_and_a_gap_is_counted_down() {
        let mut f = LeadFinder::default();
        let own = car(1, 0.0, 0.0, (0.0, 1.0), 20.0, BOX);
        for step in 0..10 {
            f.update(&own, &[own, car(2, 0.0, 60.0, (0.0, 1.0), 10.0, BOX)], None, 20.0, step as f32 * 0.05);
        }
        assert!(f.update(&own, &[own, car(2, 2.1, 58.0, (0.0, 1.0), 10.0, BOX)], None, 20.0, 0.5).is_some());
        let before = f.lead.unwrap().0;
        let mut lead = None;
        for step in 11..25 {
            lead = f.update(&own, &[own], None, 20.0, step as f32 * 0.05);
        }
        assert!((before - lead.unwrap().0 - 7.0).abs() < 0.6);
    }

    #[test]
    fn changing_lead_never_leaves_a_hole() {
        let mut f = LeadFinder::default();
        let own = c(1, 0.0, 0.0);
        for step in 0..5 {
            f.update(&own, &[own, c(2, 0.0, 12.0)], None, 0.0, step as f32 * 0.05);
        }
        for step in 5..40 {
            let other = if step % 4 != 0 { c(2, 0.0, 12.0) } else { c(3, 0.0, 9.0) };
            assert!(f.update(&own, &[own, other], None, 0.0, step as f32 * 0.05).is_some());
        }
        let mut lead = None;
        for step in 40..45 {
            lead = f.update(&own, &[own, c(2, 0.0, 12.0), c(3, 0.0, 9.0)], None, 0.0, step as f32 * 0.05);
        }
        assert!((lead.unwrap().0 - 4.4).abs() < 1e-4);
    }

    /// DriveLab's test car: full throttle pulls 6 m/s², drag, pedals lag 0.15 s.
    struct Car {
        speed: f32,
        gas: f32,
        stop: f32,
        pull: f32,
        braking: f32,
        drag: f32,
    }
    impl Car {
        fn new(speed: f32) -> Car {
            Car { speed, gas: 0.0, stop: 0.0, pull: 6.0, braking: 9.0, drag: 0.3 }
        }
        fn strong(speed: f32, pull: f32) -> Car {
            Car { speed, gas: 0.0, stop: 0.0, pull, braking: 15.0, drag: 0.5 }
        }
        fn step(&mut self, throttle: f32, brake: f32, dt: f32) {
            self.gas += (throttle - self.gas) * (dt / 0.15).min(1.0);
            self.stop += (brake - self.stop) * (dt / 0.15).min(1.0);
            self.speed += (self.pull * self.gas - self.braking * self.stop - self.drag - 0.0009 * self.speed * self.speed) * dt;
        }
    }

    fn held(c: &mut CruiseControl, speed: f32, dt: f32, lead: Option<(f32, f32)>) -> (f32, f32) {
        apply(c.update(CRUISE, speed, 0.0, 0.0, false, dt, true, lead), 0.0, 0.0)
    }

    #[test]
    fn cruise_settles_behind_a_slower_car() {
        let (mut cruise, mut me, dt) = (CruiseControl::default(), Car::new(40.0 / MPH), 1.0 / 60.0);
        cruise.observe_limit(Some(40.0 / MPH), 0.2);
        cruise.engaged = true;
        let (mut gap, lead, mut hardest) = (80.0f32, 10.0f32, 0.0f32);
        for _ in 0..(40.0 / dt) as usize {
            let before = me.speed;
            let (g, b) = held(&mut cruise, me.speed, dt, Some((gap.max(0.0), lead)));
            me.step(g, b * 1.6, dt); // the game brakes about this much harder
            me.speed = me.speed.max(0.0);
            hardest = hardest.max((before - me.speed) / dt);
            gap += (lead - me.speed) * dt;
        }
        assert!((me.speed - 10.0).abs() < 0.5, "{}", me.speed);
        assert!((gap - 22.0).abs() < 3.0, "{gap}");
        assert!(hardest < 4.5, "{hardest}");
    }

    #[test]
    fn close_car_at_nearly_our_speed_is_not_braked_for_hard() {
        // DriveLab's: from a real drive, 54 mph 16 m behind a car doing 46, was braked down to 30
        let (mut cruise, mut me, dt) = (CruiseControl::default(), Car::strong(54.0 / MPH, 6.0), 1.0 / 60.0);
        cruise.observe_limit(Some(60.0 / MPH), 0.2);
        cruise.engaged = true;
        let (mut gap, lead) = (16.0f32, 46.0 / MPH);
        let (mut slowest, mut hardest) = (me.speed, 0.0f32);
        for _ in 0..(25.0 / dt) as usize {
            let before = me.speed;
            let (g, b) = held(&mut cruise, me.speed, dt, Some((gap, lead)));
            me.step(g, b, dt);
            gap += (lead - me.speed) * dt;
            slowest = slowest.min(me.speed);
            hardest = hardest.max((before - me.speed) / dt);
            assert!(gap > 6.0, "{gap}");
        }
        assert!(slowest * MPH > 37.0, "{}", slowest * MPH);
        assert!(hardest < 3.6, "{hardest}");
        assert!(gap > 24.0, "{gap}");
    }
}
