//! A recording of the force, 20 seconds of it, one row for every round of the device thread (125 a second): where the rim
//! was, what the game's front tyres gave, what the mod made of it and what the wheel was sent. For finding out where a
//! notchy feel while driving comes from (DrDraxon, 0.70.0); the log only has averages over 30 seconds.
//!
//! Started from the menu (Force details). It begins a few seconds later, so that the menu can be closed. The rows are kept in
//! memory and written at the end, on a thread of their own: a disk in the middle would be felt as the very thing looked
//! for. It changes nothing in the force and reads nothing of the game that the force does not read anyway.

use std::path::Path;

pub const FILE: &str = "force-data.csv";
/// Seconds from the button to the first row, and how long it records.
pub const WAIT: f32 = 5.0;
pub const LENGTH: f32 = 20.0;
/// More rows than this in one recording are not kept (a profile that asks for 1000 rounds a second).
const MOST: usize = 20_000;

/// One round. Forces in Nm at the rim, plus pushes it right, like everywhere in the force; NaN: not read.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Row {
    /// Seconds since the recording began.
    pub t: f32,
    /// Degrees of rim, plus right, and the share of full steering the game gets.
    pub rim_deg: f32,
    pub input: f32,
    /// How old the car's motion is (ms), and its forward and sideways speed (m/s) and yaw rate (rad/s).
    pub age_ms: f32,
    pub forward: f32,
    pub side: f32,
    pub yaw: f32,
    /// The front tyres, left and right: sideways force and load, newtons; the slip of both, degrees.
    pub fy: [f32; 2],
    pub load: [f32; 2],
    pub slip_deg: f32,
    /// The parts: from the game's tyre force as it came, after Fill in the force and smoothing, damping, parked weight,
    /// everything else (kerbs, road, shifts, the soft lock).
    pub tyres: f32,
    pub steering: f32,
    pub damping: f32,
    pub parked: f32,
    pub rest: f32,
    /// Of that: the road, the left/right tug and the rear slide. And what the wet did inside `steering`: how wet (0..1), the
    /// share of the force it left; and how fast the fronts moved up, m/s.
    pub road: f32,
    pub tug: f32,
    pub rear: f32,
    pub wet: f32,
    pub wet_left: f32,
    pub up: [f32; 2],
    /// The force worked out, what the wheel was last sent, and the vibration's strength.
    pub total: f32,
    pub sent: f32,
    pub vibration: f32,
}

const HEADER: &str = "take,ms,rim_deg,input,car_age_ms,forward,side,yaw,fl_fy,fr_fy,fl_load,fr_load,front_slip_deg,from_tyres_nm,steering_nm,damping_nm,parked_nm,rest_nm,total_nm,sent_nm,vibration_nm,road_nm,tug_nm,rear_nm,wet,wet_left,fl_up,fr_up";

impl Row {
    fn text(&self, take: u32) -> String {
        use std::fmt::Write;
        let mut s = format!("{take},{:.2}", self.t * 1000.0);
        let mut put = |v: f32, places: usize| {
            // (an empty cell: not read)
            let _ = if v.is_finite() { write!(s, ",{v:.places$}") } else { write!(s, ",") };
        };
        put(self.rim_deg, 3);
        put(self.input, 5);
        put(self.age_ms, 0);
        [self.forward, self.side, self.yaw].into_iter().for_each(|v| put(v, 3));
        [self.fy, self.load].into_iter().flatten().for_each(|v| put(v, 1));
        put(self.slip_deg, 3);
        [self.tyres, self.steering, self.damping, self.parked, self.rest, self.total, self.sent, self.vibration, self.road, self.tug, self.rear, self.wet, self.wet_left, self.up[0], self.up[1]].into_iter().for_each(|v| put(v, 4));
        s
    }
}

/// What the recording has to say.
#[derive(Clone, Debug, PartialEq)]
pub enum Said {
    /// Begun now.
    Begun,
    /// Done: the rows of this take, ready to be written.
    Done(Take),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Take {
    /// The first since the game started begins the file anew, the next ones are added to it.
    pub number: u32,
    pub rows: Vec<Row>,
}

#[derive(Debug, Default)]
pub struct Recorder {
    /// Seconds until it begins, and the time since it began while it runs.
    waits: Option<f32>,
    runs: Option<f32>,
    rows: Vec<Row>,
    takes: u32,
}

impl Recorder {
    /// The menu's button. While it waits or runs: false, and it goes on as it was.
    pub fn start(&mut self) -> bool {
        if self.waits.is_some() || self.runs.is_some() {
            return false;
        }
        self.waits = Some(WAIT);
        true
    }

    /// One round, `dt` seconds after the last. `row` is only asked for while it records.
    pub fn step(&mut self, dt: f32, row: impl FnOnce() -> Row) -> Option<Said> {
        if let Some(left) = self.waits.as_mut() {
            *left -= dt;
            if *left > 0.0 {
                return None;
            }
            // all the room at once: growing in the middle would cost a round
            self.rows = Vec::with_capacity(MOST);
            (self.waits, self.runs) = (None, Some(0.0));
            self.rows.push(Row { t: 0.0, ..row() });
            return Some(Said::Begun);
        }
        let t = self.runs.as_mut()?;
        *t += dt;
        let t = *t;
        if t <= LENGTH && self.rows.len() < MOST {
            self.rows.push(Row { t, ..row() });
            return None;
        }
        self.runs = None;
        self.takes += 1;
        Some(Said::Done(Take { number: self.takes, rows: std::mem::take(&mut self.rows) }))
    }
}

impl Take {
    /// Writes the rows; the text is for the log.
    pub fn write(&self, dir: &Path) -> std::io::Result<String> {
        use std::io::Write;
        let at = dir.join(FILE);
        let mut text = if self.number == 1 { format!("{HEADER}\n") } else { String::new() };
        for r in &self.rows {
            text += &r.text(self.number);
            text.push('\n');
        }
        let mut file = if self.number == 1 { std::fs::File::create(&at)? } else { std::fs::OpenOptions::new().append(true).create(true).open(&at)? };
        file.write_all(text.as_bytes())?;
        Ok(format!("force recording {}: {} rows in {} ({})", self.number, self.rows.len(), at.display(), tell(&self.rows)))
    }
}

/// The steps in words, for the log: how far each force jumps from one round to the next while the car drives.
pub fn tell(rows: &[Row]) -> String {
    let jumps = |of: fn(&Row) -> f32| {
        let mut v: Vec<f32> = rows.windows(2).filter(|w| w[1].forward.abs() > 5.0).map(|w| (of(&w[1]) - of(&w[0])).abs()).filter(|d| d.is_finite() && *d > 1e-5).collect();
        v.sort_by(f32::total_cmp);
        v
    };
    let part = |name: &str, v: &[f32]| match v.last() {
        Some(most) => format!("{name}: {} jumps, half of them over {:.3} Nm, a tenth over {:.3}, the largest {most:.3}", v.len(), v[v.len() / 2], v[v.len() * 9 / 10]),
        None => format!("{name}: none"),
    };
    let (tyres, sent) = (jumps(|r| r.tyres), jumps(|r| r.sent));
    if tyres.is_empty() && sent.is_empty() { "the car stood or crawled".into() } else { format!("driving, {}; {}", part("from the game's tyres", &tyres), part("sent to the wheel", &sent)) }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DT: f32 = 0.008;

    fn record(r: &mut Recorder, at: impl Fn(f32) -> Row) -> Take {
        assert!(r.start() && !r.start(), "a second press does not begin a second one");
        let mut begun = None;
        for i in 0..10_000 {
            let t = i as f32 * DT;
            match r.step(DT, || at(t)) {
                Some(Said::Begun) => begun = Some(t),
                Some(Said::Done(take)) => {
                    let from = begun.expect("it says when it begins");
                    assert!((from - WAIT).abs() < 0.05 && (t - from - LENGTH).abs() < 0.05, "{from} to {t}");
                    return take;
                }
                None => {}
            }
        }
        panic!("it never ended");
    }

    #[test]
    fn it_waits_records_20_seconds_every_round_and_stops() {
        let mut r = Recorder::default();
        for _ in 0..1000 {
            assert_eq!(r.step(DT, || panic!("nothing is read when nobody asked")), None);
        }
        let take = record(&mut r, |_| Row::default());
        assert!((2495..=2502).contains(&take.rows.len()), "{}", take.rows.len());
        assert!(take.rows.windows(2).all(|w| (w[1].t - w[0].t - DT).abs() < 1e-3), "none left out");
        assert_eq!(r.step(DT, || panic!("over")), None);
        assert_eq!(record(&mut r, |_| Row::default()).number, 2);
    }

    #[test]
    fn a_row_has_a_cell_for_every_column_whatever_is_missing() {
        let columns = HEADER.split(',').count();
        assert_eq!(Row::default().text(1).split(',').count(), columns);
        let r = Row { t: 1.25, rim_deg: -12.5, fy: [f32::NAN, 1500.0], load: [3300.0, f32::NAN], sent: -0.75, ..Row::default() };
        let text = r.text(2);
        assert_eq!(text.split(',').count(), columns, "{text}");
        assert!(text.starts_with("2,1250.00,-12.500,") && text.contains(",,1500.0,3300.0,,"), "{text}");
        let at = HEADER.split(',').position(|c| c == "sent_nm").unwrap();
        assert_eq!(text.split(',').nth(at), Some("-0.7500"));
    }

    #[test]
    fn the_first_take_begins_the_file_and_the_next_is_added() {
        let dir = std::env::temp_dir().join(format!("wheel-gearbox-force-rec-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join(FILE), "from an earlier drive").unwrap();
        for number in 1..=2 {
            Take { number, rows: vec![Row::default(); 3] }.write(&dir).unwrap();
        }
        let all = std::fs::read_to_string(dir.join(FILE)).unwrap();
        let _ = std::fs::remove_dir_all(&dir);
        let lines: Vec<&str> = all.lines().collect();
        assert_eq!((lines.len(), lines[0]), (7, HEADER));
        assert!(lines[1].starts_with("1,") && lines[6].starts_with("2,"));
    }

    #[test]
    fn the_log_line_tells_steps_from_a_smooth_force() {
        // the same corner, once as the game gives it (a new force every 24 ms) and once drawn through
        let row = |i: usize| {
            let t = i as f32 * DT;
            Row { forward: 20.0, tyres: (t / 0.024 + 1e-3).floor() * 0.024 * 2.0, sent: t * 2.0, ..Row::default() }
        };
        let text = tell(&(0..1000).map(row).collect::<Vec<_>>());
        assert_eq!(text, "driving, from the game's tyres: 333 jumps, half of them over 0.048 Nm, a tenth over 0.048, the largest 0.048; sent to the wheel: 999 jumps, half of them over 0.016 Nm, a tenth over 0.016, the largest 0.016");
        assert_eq!(tell(&[Row::default(); 9]), "the car stood or crawled");
    }
}
