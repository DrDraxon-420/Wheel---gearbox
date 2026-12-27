//! The grip peaks read from the game's tyres (`native::carmap::GripMeter`), kept per car from one session to the next in a
//! file of their own, and how a new one comes into the force.
//!
//! A reading takes tyres that have been past their peak, a minute of driving at times. Until then nothing fades in a slide,
//! and the wheel changed under your hands when the reading came. The last session's reading is used from the start; the
//! car is read again all the same, and the new reading takes its place.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::Path;

pub const FILE: &str = "wheel-gearbox-grip.json";

/// The seconds a car's first reading takes to come in.
pub const EASE_SECS: f32 = 5.0;

/// What `GripMeter` can give, degrees; anything else in the file is not a reading.
const DEGREES: std::ops::RangeInclusive<f32> = 2.0..=26.0;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Kept {
    /// For reading the file; the model's name hash is the key.
    #[serde(default)]
    name: String,
    degrees: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Reading {
    /// Radians of front slip.
    pub peak: f32,
    /// Read in this session: not read again.
    pub fresh: bool,
}

/// The reading of every car driven, by its model's name hash.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Readings(BTreeMap<u32, Reading>);

impl Readings {
    pub const fn new() -> Readings {
        Readings(BTreeMap::new())
    }

    /// Every car's reading from the file's text; what is not a reading is left out.
    pub fn parse(text: &str) -> Result<Readings, String> {
        let kept: BTreeMap<u32, Kept> = serde_json::from_str(text).map_err(|e| e.to_string())?;
        Ok(Readings(kept.into_iter().filter(|(model, k)| *model != 0 && DEGREES.contains(&k.degrees)).map(|(model, k)| (model, Reading { peak: k.degrees.to_radians(), fresh: false })).collect()))
    }

    pub fn text(&self) -> String {
        let kept: BTreeMap<u32, Kept> = self.0.iter().map(|(&model, r)| (model, Kept { name: crate::cars::label(model), degrees: (r.peak.to_degrees() * 10.0).round() / 10.0 })).collect();
        serde_json::to_string_pretty(&kept).unwrap_or_default()
    }

    /// Writes the file beside the old one and swaps them: a game that closes meanwhile leaves a whole file.
    pub fn save(&self, path: &Path) -> Result<(), String> {
        let new = path.with_extension("json.new");
        std::fs::write(&new, self.text()).and_then(|()| std::fs::rename(&new, path)).map_err(|e| e.to_string())
    }

    pub fn of(&self, model: u32) -> Option<Reading> {
        self.0.get(&model).copied()
    }

    /// A car read just now. Gives what was remembered of it.
    pub fn read(&mut self, model: u32, peak: f32) -> Option<f32> {
        if model == 0 {
            return None;
        }
        self.0.insert(model, Reading { peak, fresh: true }).map(|r| r.peak)
    }

    pub fn len(&self) -> usize {
        self.0.len()
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

/// A reading's way into the force: whole when the car's was known as you got in, else over `EASE_SECS`.
#[derive(Debug, Default)]
pub struct EaseIn {
    car: u32,
    peak: Option<f32>,
    share: f32,
}

impl EaseIn {
    /// `car` changes with every car got into. Gives the peak to use (radians; infinite until there is one) and how much of
    /// the fade past it counts, 0..1.
    pub fn step(&mut self, dt: f32, car: u32, read: Option<f32>) -> (f32, f32) {
        if car != self.car {
            *self = EaseIn { car, peak: read, share: if read.is_some() { 1.0 } else { 0.0 } };
        }
        let Some(read) = read else { return (f32::INFINITY, 0.0) };
        let dt = dt.clamp(0.0, 0.1);
        self.share = (self.share + dt / EASE_SECS).min(1.0);
        // a remembered peak goes over to the new reading in about the same time
        let was = self.peak.unwrap_or(read);
        let peak = was + (read - was) * dt / (dt + EASE_SECS / 4.0);
        self.peak = Some(peak);
        (peak, self.share)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SULTAN: u32 = 0x39da2754;

    #[test]
    fn a_cars_grip_reading_is_still_there_after_a_restart() {
        let dir = std::env::temp_dir().join(format!("wheel-gearbox-grip-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join(FILE);
        let mut first = Readings::default();
        assert_eq!(first.read(SULTAN, 6.5f32.to_radians()), None);
        first.save(&path).unwrap();
        let mut second = Readings::parse(&std::fs::read_to_string(&path).unwrap()).unwrap();
        let known = second.of(SULTAN).expect("remembered");
        assert!((known.peak.to_degrees() - 6.5).abs() < 0.01 && !known.fresh, "known, and read again: {known:?}");
        // the new reading takes its place, over the file that is there
        let was = second.read(SULTAN, 5.5f32.to_radians()).unwrap();
        assert!((was.to_degrees() - 6.5).abs() < 0.01 && second.of(SULTAN).unwrap().fresh);
        second.save(&path).unwrap();
        let third = Readings::parse(&std::fs::read_to_string(&path).unwrap()).unwrap();
        assert!((third.of(SULTAN).unwrap().peak.to_degrees() - 5.5).abs() < 0.01 && third.len() == 1);
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1, "nothing left beside it");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_damaged_grip_file_gives_no_readings() {
        assert!(Readings::parse("").is_err() && Readings::parse("{\"970598228\": {\"degr").is_err());
        let r = Readings::parse(r#"{"970598228": {"degrees": 6.5}, "0": {"degrees": 6.5}, "7": {"degrees": 0.0}, "8": {"degrees": -6.5}, "9": {"degrees": 900}}"#).unwrap();
        assert!(r.len() == 1 && r.of(SULTAN).is_some(), "{r:?}");
        let mut none = Readings::default();
        none.read(0, 0.1);
        assert!(none.is_empty(), "a car whose model was not read has no name to keep it under");
    }

    #[test]
    fn a_remembered_reading_counts_from_the_first_corner() {
        let mut e = EaseIn::default();
        assert_eq!(e.step(0.008, 1, Some(0.11)), (0.11, 1.0));
        // out and in again
        assert_eq!(e.step(0.008, 2, Some(0.11)), (0.11, 1.0));
        // a car never read
        assert_eq!(e.step(0.008, 3, None), (f32::INFINITY, 0.0));
    }

    #[test]
    fn a_new_reading_does_not_jump_in() {
        let (first, second) = (6.5f32.to_radians(), 5.5f32.to_radians());
        let mut e = EaseIn::default();
        e.step(0.008, 1, None);
        let mut last = 0.0;
        for k in 0..(EASE_SECS / 0.008) as usize + 2 {
            let (peak, share) = e.step(0.008, 1, Some(first));
            assert!((peak - first).abs() < 1e-6 && share - last < 0.002, "step {k}: {peak} {share}");
            last = share;
        }
        assert_eq!(last, 1.0);
        // and a remembered one that has changed
        let mut at = first;
        for _ in 0..1250 {
            let (peak, share) = e.step(0.008, 1, Some(second));
            assert!(share == 1.0 && peak <= at && at - peak < 0.0002, "{at} {peak}");
            at = peak;
        }
        assert!((at - second).abs() < 0.0002);
    }
}
