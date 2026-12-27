//! `partner-data.csv` beside the log, rewritten at every start: your car while you record a route and the partner's car
//! while it drives one, about twenty times a second, side by side with what the recording had there. For working out why
//! the partner loses the car; the log alone says only that it did. Read only: nothing here touches the game.

use std::io::Write;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::Mutex;

use super::log;
use crate::redrive::{Car, Hands};
use crate::tandem::Driven;

/// A wheel: tyre surface speed (m/s), sideways slip, slip along, load and sideways force (N).
pub type Tyre = [f32; 5];

pub const FILE: &str = "partner-data.csv";
/// Milliseconds between two rows.
const EVERY: u64 = 48;
/// About twenty minutes of driving, 8 MB.
const MOST: usize = 25_000;
const HEADER: &str = "ms,who,along,x,y,z,heading,yaw,forward,side,front,ask_left,ask_gas,ask_brake,ask_hand,ask_gear,ask_clutch,gear,rpm,\
fl_rim,fl_side_slip,fl_slip,fl_load,fl_fy,fr_rim,fr_side_slip,fr_slip,fr_load,fr_fy,rl_rim,rl_side_slip,rl_slip,rl_load,rl_fy,rr_rim,rr_side_slip,rr_slip,rr_load,rr_fy,\
rec_speed,rec_slide,rec_heading,rec_yaw,rec_front,rec_gas,rec_brake,rec_hand,rec_gear,rec_clutch";

struct Rows {
    last: u64,
    waiting: Vec<String>,
    count: usize,
}
static ROWS: Mutex<Rows> = Mutex::new(Rows { last: 0, waiting: Vec::new(), count: 0 });
/// Whether the file has been begun in this run of the game.
static BEGUN: AtomicBool = AtomicBool::new(false);

/// What one row says beside the car itself.
pub struct Row<'a> {
    pub who: &'a str,
    pub along: f32,
    pub car: &'a Car,
    /// The front wheels, radians, positive left.
    pub front: f32,
    /// The controls that went in (left: share of full steering).
    pub hands: Hands,
    pub gear: i32,
    pub rpm: u32,
    pub recorded: Option<Driven>,
}

/// Whether a row is due now; `tyres` is only read then.
pub fn row(now: u64, tyres: impl FnOnce() -> Option<[Tyre; 4]>, r: &Row) {
    let Ok(mut rows) = ROWS.try_lock() else { return };
    if now.saturating_sub(rows.last) < EVERY || rows.count >= MOST {
        return;
    }
    (rows.last, rows.count) = (now, rows.count + 1);
    let line = text(now, tyres(), r);
    rows.waiting.push(line);
}

fn text(now: u64, tyres: Option<[Tyre; 4]>, r: &Row) -> String {
    use std::fmt::Write;
    let (c, h) = (r.car, r.hands);
    let mut s = format!("{now},{},{:.1},{:.2},{:.2},{:.2}", r.who, r.along, c.at[0], c.at[1], c.at[2]);
    let mut put = |v: &[f32]| {
        for x in v {
            // (an empty cell: not known)
            let _ = if x.is_finite() { write!(s, ",{x:.3}") } else { write!(s, ",") };
        }
    };
    put(&[c.heading, c.yaw, c.forward, c.side, r.front, h.left, h.gas, h.brake, h.hand, f32::from(h.gear), h.clutch, r.gear as f32, r.rpm as f32]);
    tyres.unwrap_or([[f32::NAN; 5]; 4]).iter().for_each(|t| put(t));
    match &r.recorded {
        Some(d) => put(&[d.speed, d.slide, d.how.heading, d.how.yaw, d.how.front, d.how.gas, d.how.brake, d.how.hand, f32::from(d.how.gear), d.how.clutch]),
        None => put(&[f32::NAN; 10]),
    }
    s
}

/// From the device thread: writes what has gathered, about once a second.
pub fn save(dir: &Path) {
    let rows = {
        let Ok(mut r) = ROWS.try_lock() else { return };
        if r.waiting.len() < 20 {
            return;
        }
        std::mem::take(&mut r.waiting)
    };
    write(dir, &rows);
}

fn write(dir: &Path, rows: &[String]) {
    let at = dir.join(FILE);
    let begun = BEGUN.swap(true, Relaxed);
    let file = if begun { std::fs::OpenOptions::new().append(true).open(&at) } else { std::fs::File::create(&at) };
    let done = file.and_then(|mut f| {
        let head = if begun { String::new() } else { format!("{HEADER}\n") };
        f.write_all(format!("{head}{}\n", rows.join("\n")).as_bytes())
    });
    if !begun {
        log::line(match done {
            Ok(()) => format!("partner data: your car while recording and the partner's while it drives go to {} (send it with this log)", at.display()),
            Err(e) => format!("partner data: {} could not be written ({e})", at.display()),
        });
    }
}

#[cfg(test)]
pub fn waiting() -> Vec<String> {
    ROWS.lock().map(|mut r| std::mem::take(&mut r.waiting)).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_row_has_a_cell_for_every_column_whatever_is_missing() {
        let car = Car { at: [1.0, 2.0, 3.0], heading: 0.5, yaw: f32::NAN, forward: 10.0, side: -2.0, ..Car::default() };
        let mut r = Row { who: "you", along: 12.0, car: &car, front: 0.1, hands: Hands::default(), gear: 2, rpm: 3000, recorded: None };
        let columns = HEADER.split(',').count();
        assert_eq!(text(5, None, &r).split(',').count(), columns);
        r.recorded = Some(Driven::default());
        let full = text(5, Some([[1.0, 2.0, 3.0, 4.0, 5.0]; 4]), &r);
        assert_eq!(full.split(',').count(), columns, "{full}");
        assert!(full.starts_with("5,you,12.0,1.00,2.00,3.00,0.500,,10.000,-2.000,0.100,"), "{full}");
    }

    #[test]
    fn the_file_is_begun_once_and_added_to() {
        let dir = std::env::temp_dir().join(format!("wheel-gearbox-trace-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        write(&dir, &["a".into(), "b".into()]);
        write(&dir, &["c".into()]);
        let all = std::fs::read_to_string(dir.join(FILE)).unwrap();
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(all, format!("{HEADER}\na\nb\nc\n"));
    }
}
