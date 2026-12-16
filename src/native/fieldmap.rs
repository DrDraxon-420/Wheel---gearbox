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
