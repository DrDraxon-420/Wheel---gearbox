//! Pure cockpit logic; independent of the loader/game ABI.
pub const RADIO_OFF: u32 = 0x077e9145;
pub fn valid_station(hash: u32) -> bool {
    hash != 0 && hash != u32::MAX && hash != RADIO_OFF
}

/// Station IDs in game-provided order, with their original one-based indexes.
pub fn next_station(stations: &[(u32,u32)], active: Option<u32>, previous: bool) -> Option<(u32,u32)> {
    if stations.is_empty() { return None; }
    let at = active.and_then(|h| stations.iter().position(|&(v,_)| v == h));
    let i = match at {
        Some(i) if previous => (i + stations.len() - 1) % stations.len(),
        Some(i) => (i + 1) % stations.len(),
        None if previous => stations.len()-1,
        None => 0,
    };
    Some(stations[i])
}

/// Start requires a physical pedal; shutdown does not, but both require stationary speed.
pub fn ignition_permitted(speed: Option<f32>, running: bool, manual: bool, brake: f32, clutch: f32) -> bool {
    speed.is_some_and(|s| s.is_finite() && (0.0..0.8).contains(&s)) &&
        (running || (brake.is_finite() && brake >= 0.20) || (manual && clutch.is_finite() && clutch >= 0.65))
}

/// Game media preference is an integer 0..10. Never use a stale cached level.
pub fn volume_step(level: u32, up: bool) -> Option<u32> {
    if level > 10 { return None; }
    Some(if up { (level+1).min(10) } else { level.saturating_sub(1) })
}

/// The game's persistent keep-engine flag follows confirmed ignition, not a held pedal.
/// A pending shutdown clears it immediately; a pending start waits for actual running state.
pub fn keep_engine_on(running: bool, pending_target: Option<bool>) -> bool {
    running && pending_target != Some(false)
}

/// The station labels compiled into the DLL. External maps may override these labels.
pub fn built_in_names() -> std::collections::BTreeMap<u32,String> {
    names(include_str!("radio-stations.ini"))
}

pub fn names(text: &str) -> std::collections::BTreeMap<u32,String> {
    text.lines().filter_map(|line| {
        let line = line.trim().trim_start_matches('\u{feff}');
        if line.starts_with(';') || line.starts_with('#') { return None; }
        let (key, name) = line.split_once('=')?;
        let key = key.trim().trim_start_matches("0x");
        let hash = u32::from_str_radix(key, 16).ok()?;
        let name = name.trim();
        (valid_station(hash) && !name.is_empty() && name.chars().count() <= 100 && !name.chars().any(char::is_control))
            .then(|| (hash, name.to_owned()))
    }).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test] fn dial_wraps_and_handles_radio_off() {
        let list = [(1,1),(2,3),(3,4)];
        assert_eq!(next_station(&list,Some(3),false),Some((1,1)));
        assert_eq!(next_station(&list,Some(1),true),Some((3,4)));
        assert_eq!(next_station(&list,None,true),Some((3,4)));
        assert_eq!(next_station(&[],None,false),None);
        assert!(!valid_station(RADIO_OFF));
    }
    #[test] fn ignition_automatic_and_manual() {
        assert!(ignition_permitted(Some(0.0),false,false,0.2,0.0));
        assert!(ignition_permitted(Some(0.0),false,true,0.0,0.65));
        assert!(!ignition_permitted(Some(0.0),false,false,0.0,1.0));
        assert!(!ignition_permitted(Some(1.0),true,true,1.0,1.0));
        assert!(ignition_permitted(Some(0.0),true,false,0.0,0.0));
        assert!(!ignition_permitted(None,true,true,1.0,1.0));
    }
    #[test] fn media_volume_limits_and_invalid_values() {
        assert_eq!(volume_step(0,false),Some(0));
        assert_eq!(volume_step(0,true),Some(1));
        assert_eq!(volume_step(10,true),Some(10));
        assert_eq!(volume_step(10,false),Some(9));
        assert_eq!(volume_step(5,true),Some(6));
        assert_eq!(volume_step(5,false),Some(4));
        assert_eq!(volume_step(11,true),None);
        assert_eq!(volume_step(u32::MAX,false),None);
    }
    #[test] fn keep_engine_flag_tracks_confirmed_ignition() {
        assert!(keep_engine_on(true,None));
        assert!(!keep_engine_on(false,None));
        assert!(!keep_engine_on(true,Some(false)));
        assert!(!keep_engine_on(false,Some(true)));
        assert!(keep_engine_on(true,Some(true)));
    }
    #[test] fn all_22_observed_station_hashes_have_default_labels() {
        let n=built_in_names();
        assert_eq!(n.len(),22);
        for (hash,label) in [
            (0x6C585BEC,"Emotion 98.3"),
            (0x89290E4E,"Flash FM"),
            (0xC93A6878,"V-Rock"),
            (0xF3992334,"AfroBank FM"),
            (0xF2082835,"Rádio Back Country"),
            (0xACBC6409,"Worldwide FM"),
        ] {
            assert_eq!(n.get(&hash).map(String::as_str),Some(label));
        }
        assert!(!n.contains_key(&RADIO_OFF));
        // Preserve the existing optional configuration override mechanism.
        let mut custom=n;
        custom.extend(names("89290E4E=My Flash FM"));
        assert_eq!(custom.get(&0x89290E4E).map(String::as_str),Some("My Flash FM"));
    }
    #[test] fn station_names_are_keyed_by_hash_not_position() {
        let n=names("; sample\n00000001=Example FM\n077e9145=OFF\ninvalid=bad\n00000002= Test ");
        assert_eq!(n.get(&1).map(String::as_str),Some("Example FM"));
        assert_eq!(n.get(&2).map(String::as_str),Some("Test"));
        assert_eq!(n.len(),2);
    }
}
