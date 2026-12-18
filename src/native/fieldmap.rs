//! The wheel map's report ("Map the wheel objects", Experiments): what each field of the four wheel objects follows
//! while you drive, sorted by what it does.

/// 0.14.6 adds cornering force (speed x yaw rate) and acceleration (the speed's change a second), to tell a
/// wheel's sideways force from its forward one.
pub type Signals = [f32; 8];
pub const SIGNAL_NAMES: [&str; 8] = ["speed", "steer", "bumps", "roll", "pitch", "yaw", "cornering", "accel"];

/// Pearson correlation of two equal-length series.
pub fn corr(a: &[f32], b: &[f32]) -> f64 {
    let n = a.len().min(b.len()) as f64;
    if n < 2.0 {
        return 0.0;
    }
    let (mut sa, mut sb, mut saa, mut sbb, mut sab) = (0.0, 0.0, 0.0, 0.0, 0.0);
    for (x, y) in a.iter().zip(b) {
        let (x, y) = (f64::from(*x), f64::from(*y));
        sa += x;
        sb += y;
        saa += x * x;
        sbb += y * y;
        sab += x * y;
    }
    let va = saa / n - (sa / n).powi(2);
    let vb = sbb / n - (sb / n).powi(2);
    let r = (sab / n - sa / n * sb / n) / (va * vb).sqrt();
    if r.is_finite() { r } else { 0.0 }
}

/// The wheel map's report (0.16.1), with the wheels known as front-left, front-right, rear-left, rear-right
/// (0.16.0's log: w0 and w1 steer; w0 and w2 roll slower turning left; the objects' own mount positions agree). Instead
/// of every moving field (hundreds, cut at 150 lines), the ones that matter, by what they do:
///
/// - steering: both fronts follow the steering input, neither rear does;
/// - side to side: in corners the left and right wheels move opposite ways (load transfer, sideways force);
/// - front to back: under acceleration and braking the fronts and rears move opposite ways;
/// - suspension candidates: each wheel moves on its own (low "together"), within a suspension's range, with bumps.
///
/// Fields that are copies of one already listed (same ranges) are left out.
/// One car part read with the wheel map (0.18.2: the suspension lead, slot 20): its fields that move with the body's
/// bumps, roll or pitch, strongest first, with their range. The fields a suspension would show (travel, spring force)
/// follow the bumps and lean with roll and pitch.
pub fn part_report(label: &str, frames: &[Vec<f32>], sig: &[Signals]) -> Vec<String> {
    let n = frames.first().map_or(0, Vec::len);
    let signal = |i: usize| -> Vec<f32> { sig.iter().map(|s| s[i]).collect() };
    let (bumps, roll, pitch, accel) = (signal(2), signal(3), signal(4), signal(7));
    let mut found: Vec<(f64, String)> = Vec::new();
    for k in 0..n {
        let s: Vec<f32> = frames.iter().map(|f| f[k]).collect();
        if !s.iter().all(|x| x.is_finite() && x.abs() < 1e6) {
            continue;
        }
        let (lo, hi) = s.iter().fold((f32::MAX, f32::MIN), |(a, b), &x| (a.min(x), b.max(x)));
        if hi - lo < 1e-4 {
            continue;
        }
        let c = [corr(&s, &bumps), corr(&s, &roll), corr(&s, &pitch), corr(&s, &accel)];
        let best = c.iter().fold(0.0f64, |m, x| m.max(x.abs()));
        if best < 0.3 {
            continue;
        }
        found.push((best, format!("+{:#x} {lo:.3}..{hi:.3} (bumps {:+.2}, roll {:+.2}, pitch {:+.2}, accel {:+.2})", k * 4, c[0], c[1], c[2], c[3])));
    }
    found.sort_by(|a, b| b.0.total_cmp(&a.0));
    let mut out = vec![format!("{label}: {} fields move with the body (of {n} read)", found.len())];
    out.extend(found.into_iter().take(40).map(|(_, l)| format!("{label} {l}")));
    out
}

pub fn wheel_sections(frames: &[Vec<Vec<f32>>], sig: &[Signals], n_fields: usize) -> Vec<String> {
    const NAMES: [&str; 4] = ["FL", "FR", "RL", "RR"];
    let n_w = frames.first().map_or(0, Vec::len);
    if n_w < 4 {
        return vec![format!("wheel map: {n_w} wheels; the sections need four")];
    }
    let signal = |i: usize| -> Vec<f32> { sig.iter().map(|s| s[i]).collect() };
    let (steer, bumps, cornering, accel) = (signal(1), signal(2), signal(6), signal(7));
    struct Field {
        off: usize,
        series: Vec<Vec<f32>>,
        spans: Vec<(f32, f32)>,
        together: f64,
    }
    let mut fields = Vec::new();
    for k in 0..n_fields {
        let series: Vec<Vec<f32>> = (0..n_w).map(|w| frames.iter().map(|f| f[w][k]).collect()).collect();
        if !series.iter().all(|s| s.iter().all(|x| x.is_finite() && x.abs() < 1e6)) {
            continue;
        }
        let spans: Vec<(f32, f32)> =
            series.iter().map(|s| s.iter().fold((f32::INFINITY, f32::NEG_INFINITY), |(a, b), x| (a.min(*x), b.max(*x)))).collect();
        if !spans.iter().any(|(a, b)| b - a > 1e-4) {
            continue;
        }
        let mut pair = 0.0;
        let mut n = 0;
        for a in 0..n_w {
            for b in a + 1..n_w {
                pair += corr(&series[a], &series[b]);
                n += 1;
            }
        }
        fields.push(Field { off: k * 4, series, spans, together: pair / f64::from(n) });
    }
    let ranges = |f: &Field| -> String {
        f.spans.iter().take(4).enumerate().map(|(w, (a, b))| format!("{} {a:.3}..{b:.3}", NAMES[w])).collect::<Vec<_>>().join(", ")
    };
    let rs = |f: &Field, sg: &[f32]| -> Vec<f64> { f.series.iter().take(4).map(|s| corr(s, sg)).collect() };
    let rtext = |r: &[f64]| -> String { r.iter().enumerate().map(|(w, x)| format!("{} {x:+.2}", NAMES[w])).collect::<Vec<_>>().join(" ") };
    let mut out = vec![format!("wheel map: {} moving fields of {} wheels", fields.len(), n_w)];
    let mut section = |title: &str, mut picked: Vec<(f64, String, String)>, keep: usize| {
        picked.sort_by(|a, b| b.0.total_cmp(&a.0));
        let mut seen: Vec<String> = Vec::new();
        out.push(format!("wheel map: {title}: {} found", picked.len()));
        for (_, ranges, line) in picked {
            if seen.contains(&ranges) {
                continue;
            }
            seen.push(ranges);
            out.push(line);
            if seen.len() >= keep {
                break;
            }
        }
    };
    // steering
    let mut picked = Vec::new();
    for f in &fields {
        let r = rs(f, &steer);
        let score = r[0].abs().min(r[1].abs()) - r[2].abs().max(r[3].abs());
        if r[0].abs() > 0.7 && r[1].abs() > 0.7 && r[2].abs() < 0.3 && r[3].abs() < 0.3 {
            picked.push((score, ranges(f), format!("wheel map:   +{:#x}: steering {}; {}", f.off, rtext(&r), ranges(f))));
        }
    }
    section("steering (both fronts follow the steering, neither rear)", picked, 8);
    // side to side
    let mut picked = Vec::new();
    for f in &fields {
        let r = rs(f, &cornering);
        let left_same = r[0].signum() == r[2].signum();
        let right_same = r[1].signum() == r[3].signum();
        let opposite = r[0].signum() != r[1].signum();
        let score = r.iter().map(|x| x.abs()).fold(1.0, f64::min);
        if left_same && right_same && opposite && score > 0.3 {
            picked.push((score, ranges(f), format!("wheel map:   +{:#x}: cornering {}; {}", f.off, rtext(&r), ranges(f))));
        }
    }
    section("side to side (left and right wheels opposite in corners: load transfer, sideways force)", picked, 12);
    // front to back
    let mut picked = Vec::new();
    for f in &fields {
        let r = rs(f, &accel);
        let fronts_same = r[0].signum() == r[1].signum();
        let rears_same = r[2].signum() == r[3].signum();
        let opposite = r[0].signum() != r[2].signum();
        let score = r.iter().map(|x| x.abs()).fold(1.0, f64::min);
        if fronts_same && rears_same && opposite && score > 0.3 {
            picked.push((score, ranges(f), format!("wheel map:   +{:#x}: acceleration {}; {}", f.off, rtext(&r), ranges(f))));
        }
    }
    section("front to back (fronts and rears opposite under throttle and brakes)", picked, 12);
    // suspension candidates
    let mut picked = Vec::new();
    for f in &fields {
        let moving = f.spans.iter().all(|(a, b)| (0.005..3.0).contains(&(b - a)));
        let rb = rs(f, &bumps);
        let mean_b = rb.iter().map(|x| x.abs()).sum::<f64>() / rb.len() as f64;
        if moving && f.together < 0.6 {
            let score = (1.0 - f.together) + mean_b;
            picked.push((
                score,
                ranges(f),
                format!("wheel map:   +{:#x}: wheels together {:+.2}, bumps {}; {}", f.off, f.together, rtext(&rb), ranges(f)),
            ));
        }
    }
    section("suspension candidates (each wheel on its own, a suspension's range)", picked, 16);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_wheel_sections_find_steering_load_and_suspension() {
        let n = 200;
        let sig: Vec<Signals> = (0..n)
            .map(|i| {
                let t = i as f32 * 0.1;
                [20.0, t.sin(), (t * 3.1).sin(), 0.0, 0.0, 0.0, (t * 0.7).cos(), (t * 1.3).sin()]
            })
            .collect();
        // field 0: steering on the fronts; 1: load side to side; 2: front to back; 3: each wheel on its own
        let frames: Vec<Vec<Vec<f32>>> = (0..n)
            .map(|i| {
                let s = &sig[i];
                (0..4)
                    .map(|w| {
                        let side = if w % 2 == 0 { 1.0 } else { -1.0 };
                        let axle = if w < 2 { 1.0 } else { -1.0 };
                        vec![
                            if w < 2 { s[1] * 0.5 } else { 0.001 * (i % 3) as f32 },
                            side * s[6] * 100.0,
                            axle * s[7] * 50.0,
                            0.1 + 0.05 * ((i as f32 * (0.37 + w as f32 * 0.29)).sin()),
                        ]
                    })
                    .collect()
            })
            .collect();
        let lines = wheel_sections(&frames, &sig, 4);
        let has = |a: &str, b: &str| lines.iter().any(|l| l.contains(a) && l.contains(b));
        assert!(has("+0x0:", "steering FL +1.00 FR +1.00"), "{lines:#?}");
        assert!(has("+0x4:", "cornering FL +1.00 FR -1.00 RL +1.00 RR -1.00"), "{lines:#?}");
        assert!(has("+0x8:", "acceleration FL +1.00 FR +1.00 RL -1.00 RR -1.00"), "{lines:#?}");
        assert!(has("+0xc:", "wheels together"), "{lines:#?}");
    }
}

fn quantile(mut v: Vec<f32>, q: f32) -> f32 {
    v.retain(|x| x.is_finite());
    if v.is_empty() {
        return f32::NAN;
    }
    v.sort_by(|a, b| a.total_cmp(b));
    v[((v.len() - 1) as f32 * q).round() as usize]
}

/// The tyre fields IKT's newest force feedback is built on (0.19.1): each tyre's load and the sideways force the game
/// itself works out for it. Searched for in the wheel map's frames, by what such a field must do:
///
/// - load: positive on all four wheels, the four adding up to the car's weight (in kg, in newtons, or as shares of 1),
///   and moving to the fronts under braking (the front pair against the rear pair, against the car's acceleration);
/// - sideways force: on both fronts following that wheel's own side slip (the game's, +0xB60), the same way on both,
///   and big enough to be a force.
///
/// Frames are `[frame][wheel][field]`, wheels front-left, front-right, rear-left, rear-right.
pub fn tyre_force_report(frames: &[Vec<Vec<f32>>], sig: &[Signals], n_fields: usize, mass_kg: Option<f32>) -> Vec<String> {
    const SLIP: usize = 0xB60 / 4;
    let mut out = Vec::new();
    if frames.len() < 60 || frames.iter().any(|f| f.len() < 4) {
        return out;
    }
    let accel: Vec<f32> = sig.iter().map(|s| s[7]).collect();
    // load
    let mut loads: Vec<(f32, String)> = Vec::new();
    for i in 0..n_fields {
        if i == SLIP {
            continue;
        }
        let positive = frames.iter().filter(|f| f[..4].iter().all(|w| w.get(i).is_some_and(|v| v.is_finite() && *v > 0.0))).count();
        if (positive as f32) < frames.len() as f32 * 0.6 {
            continue;
        }
        let sums: Vec<f32> = frames.iter().map(|f| f[..4].iter().map(|w| w[i]).sum()).collect();
        let fore_aft: Vec<f32> = frames.iter().map(|f| (f[0][i] + f[1][i]) - (f[2][i] + f[3][i])).collect();
        let moves = quantile(fore_aft.clone(), 0.95) - quantile(fore_aft.clone(), 0.05);
        let med = quantile(sums, 0.5);
        if !(med.is_finite() && med > 0.0 && moves > med * 0.02) {
            continue;
        }
        let brake = corr(&fore_aft, &accel.iter().map(|a| -a).collect::<Vec<_>>());
        let mut units = vec![(1.0f32, "shares of 1")];
        if let Some(m) = mass_kg {
            units.push((m, "kg"));
            units.push((m * 9.81, "N"));
        }
        for (want, unit) in units {
            let off = (med / want - 1.0).abs();
            if off < 0.2 && brake > 0.2 {
                let per: Vec<String> = (0..4).map(|w| format!("{:.0}", quantile(frames.iter().map(|f| f[w][i]).collect(), 0.5))).collect();
                loads.push((off - brake as f32 * 0.1, format!(
                    "tyre search: load candidate +{:#x}: the four add up to {med:.1} ({unit}, {:.0}% off), each {}, to the front under braking {brake:+.2}",
                    i * 4, off * 100.0, per.join("/")
                )));
            }
        }
    }
    loads.sort_by(|a, b| a.0.total_cmp(&b.0));
    if loads.is_empty() {
        out.push("tyre search: no field that adds up to the car's weight and moves forward under braking (was there a hard stop?)".into());
    }
    out.extend(loads.into_iter().take(6).map(|l| l.1));
    // sideways force
    let slip_of = |w: usize| frames.iter().map(|f| f[w].get(SLIP).copied().unwrap_or(0.0).atan()).collect::<Vec<f32>>();
    let (sl, sr) = (slip_of(0), slip_of(1));
    let corner: Vec<f32> = sig.iter().map(|s| s[6]).collect();
    let weight_n = mass_kg.map(|m| m * 9.81 / 4.0);
    let mut forces: Vec<(f64, String)> = Vec::new();
    for i in 0..n_fields {
        if i == SLIP {
            continue;
        }
        let a: Vec<f32> = frames.iter().map(|f| f[0][i]).collect();
        let b: Vec<f32> = frames.iter().map(|f| f[1][i]).collect();
        if a.iter().chain(&b).any(|v| !v.is_finite()) {
            continue;
        }
        let (ca, cb) = (corr(&a, &sl), corr(&b, &sr));
        if ca * cb <= 0.0 || ca.abs().min(cb.abs()) < 0.5 {
            continue;
        }
        let big = quantile(a.iter().map(|v| v.abs()).collect(), 0.95);
        if big < 1e-3 {
            continue;
        }
        let scale = weight_n.map_or(String::new(), |w| format!(", {:.2} of a wheel's weight in N", big / w));
        forces.push((ca.abs().min(cb.abs()), format!(
            "tyre search: sideways force candidate +{:#x}: follows its own side slip {ca:+.2} (left) {cb:+.2} (right), with the car's cornering {:+.2}; 95% of readings within {big:.2}{scale}",
            i * 4, corr(&a, &corner)
        )));
    }
    forces.sort_by(|a, b| b.0.total_cmp(&a.0));
    if forces.is_empty() {
        out.push("tyre search: no field on the fronts that follows the tyre's side slip (were there corners both ways?)".into());
    }
    out.extend(forces.into_iter().take(10).map(|f| f.1));
    out
}

#[cfg(test)]
mod tyre_search_tests {
    use super::*;

    #[test]
    fn the_tyre_search_finds_a_load_and_a_sideways_force() {
        let n = 0x1300 / 4;
        let (load_i, force_i, slip_i) = (0x400 / 4, 0x500 / 4, 0xB60 / 4);
        let mass = 1400.0f32;
        let mut frames = Vec::new();
        let mut sig = Vec::new();
        for k in 0..400 {
            let t = k as f32 * 0.05;
            let accel = 6.0 * (t * 0.7).sin();
            let slip = 0.1 * (t * 1.3).sin();
            let mut wheels = Vec::new();
            for w in 0..4 {
                let mut f = vec![0.0f32; n];
                for (j, v) in f.iter_mut().enumerate() {
                    *v = ((j * 7 + k * 13 + w) % 17) as f32 * 0.01;
                }
                let front = w < 2;
                let shift = if front { -accel * 15.0 } else { accel * 15.0 };
                f[load_i] = mass / 4.0 + shift;
                f[slip_i] = slip;
                f[force_i] = -slip * 30_000.0 * if front { 1.0 } else { 0.5 };
                wheels.push(f);
            }
            frames.push(wheels);
            sig.push([20.0, 0.0, 0.0, 0.0, 0.0, 0.0, slip * 50.0, accel]);
        }
        let lines = tyre_force_report(&frames, &sig, n, Some(mass)).join("\n");
        assert!(lines.contains("load candidate +0x400") && lines.contains("(kg"), "{lines}");
        assert!(lines.contains("sideways force candidate +0x500"), "{lines}");
    }
}
