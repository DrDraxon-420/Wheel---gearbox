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

/// Who started the engine, with the Ignition button off.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StartBy { GettingIn, Gas }
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Engine {
    /// Ask the game to start it now.
    Start(StartBy),
    /// The game says it runs, this many ms after we asked.
    Runs(StartBy, u64),
    /// We asked, and it still does not run.
    Refused(StartBy),
    /// It was off and now runs, and we did not ask.
    RunsByItself,
}

/// Starts the engine of the car you sit in, with the Ignition button off: by itself when you get in (Auto start), and
/// with a press of the gas. One of these per car you get into.
#[derive(Clone, Copy, Debug, Default)]
pub struct Starter {
    off_since: Option<u64>,
    on_since: Option<u64>,
    /// Getting in is over: it has run for a while, or the Ignition button was in charge.
    settled: bool,
    tries: u8,
    /// This press of the gas has had its start, or was there while the engine ran: let go first.
    gas_used: bool,
    asked: Option<(StartBy, u64)>,
}

impl Starter {
    /// The game may start or stop it itself as you sit down: only an engine that stays off this long is started.
    const SETTLE_MS: u64 = 500;
    const RAN_MS: u64 = 2000;
    /// A start took the game 0.3 to 0.7 s in the logs.
    const ANSWER_MS: u64 = 2500;
    const TRIES: u8 = 3;
    const PRESSED: f32 = 0.10;
    const LET_GO: f32 = 0.05;

    /// The Ignition button is in charge: nothing is started here, also not once it is switched off (but by the gas).
    pub fn stand_down(&mut self) {
        *self = Starter { settled: true, ..Starter::default() };
    }

    pub fn step(&mut self, now: u64, running: bool, auto: bool, gas: f32) -> Option<Engine> {
        if !(gas >= Self::LET_GO) { self.gas_used = false; }
        let pressed = gas >= Self::PRESSED;
        if running {
            let was_off = self.off_since.take().is_some();
            let since = *self.on_since.get_or_insert(now);
            self.settled |= now.saturating_sub(since) >= Self::RAN_MS;
            // held on while it ran: getting out must not start it again
            self.gas_used |= pressed;
            return match self.asked.take() {
                Some((by, at)) => Some(Engine::Runs(by, now.saturating_sub(at))),
                None => was_off.then_some(Engine::RunsByItself),
            };
        }
        self.on_since = None;
        let off = *self.off_since.get_or_insert(now);
        if let Some((by, at)) = self.asked {
            if now.saturating_sub(at) < Self::ANSWER_MS { return None; }
            self.asked = None;
            return Some(Engine::Refused(by));
        }
        let by = if pressed && !self.gas_used {
            self.gas_used = true;
            StartBy::Gas
        } else if auto && !self.settled && self.tries < Self::TRIES && now.saturating_sub(off) >= Self::SETTLE_MS {
            self.tries += 1;
            StartBy::GettingIn
        } else {
            return None;
        };
        self.asked = Some((by, now));
        Some(Engine::Start(by))
    }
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
    /// The game's side: runs `delay` ms after a start is asked for (None: never). Steps every 100 ms; what happened, and when.
    fn sit(s: &mut Starter, from: u64, to: u64, running: &mut bool, auto: bool, delay: Option<u64>, gas: impl Fn(u64)->f32) -> Vec<(u64,Engine)> {
        let (mut out,mut due)=(Vec::new(),None);
        for now in (from..to).step_by(100) {
            if due.is_some_and(|d| now>=d) { *running=true; due=None; }
            if let Some(e)=s.step(now,*running,auto,gas(now)) {
                if matches!(e,Engine::Start(_)) { due=delay.map(|d| now+d); }
                out.push((now,e));
            }
        }
        out
    }
    #[test] fn auto_start_starts_the_engine_when_you_get_in() {
        let mut s=Starter::default();
        let mut on=false;
        assert_eq!(sit(&mut s,0,5000,&mut on,true,Some(600),|_| 0.0),
            [(500,Engine::Start(StartBy::GettingIn)),(1100,Engine::Runs(StartBy::GettingIn,600))]);
        // off again later (you get out, or it broke): getting in is over
        on=false;
        assert_eq!(sit(&mut s,5000,20000,&mut on,true,Some(600),|_| 0.0),[]);
    }
    #[test] fn with_auto_start_off_only_the_gas_starts_the_engine() {
        let mut s=Starter::default();
        let mut on=false;
        assert_eq!(sit(&mut s,0,10000,&mut on,false,Some(500),|_| 0.04),[]);
        assert_eq!(sit(&mut s,10000,15000,&mut on,false,Some(500),|_| 0.3),
            [(10000,Engine::Start(StartBy::Gas)),(10500,Engine::Runs(StartBy::Gas,500))]);
    }
    #[test] fn an_engine_the_game_starts_itself_is_left_alone() {
        // his 0.33.0 log: on as he sat down, off 0.1 s later, on again after 1.1 s; and one that is simply on
        let mut s=Starter::default();
        assert_eq!(s.step(0,true,true,0.0),None);
        assert_eq!(s.step(100,false,true,0.0),None);
        assert_eq!(s.step(400,true,true,0.0),Some(Engine::RunsByItself));
        let (mut s,mut on)=(Starter::default(),true);
        assert_eq!(sit(&mut s,0,10000,&mut on,true,None,|t| if t<3000 {0.0} else {1.0}),[]);
    }
    #[test] fn a_dead_engine_is_not_asked_for_ever() {
        let (mut s,mut on)=(Starter::default(),false);
        let all=sit(&mut s,0,60000,&mut on,true,None,|_| 0.0);
        assert_eq!(all.iter().filter(|e| e.1==Engine::Start(StartBy::GettingIn)).count(),3);
        assert_eq!(all.iter().filter(|e| e.1==Engine::Refused(StartBy::GettingIn)).count(),3);
        // the gas held down asks once, pressed again once more
        let all=sit(&mut s,60000,90000,&mut on,true,None,|t| if (75000..75300).contains(&t) {0.0} else {1.0});
        assert_eq!(all.iter().filter(|e| e.1==Engine::Start(StartBy::Gas)).count(),2);
    }
    #[test] fn getting_out_with_the_gas_down_does_not_start_it_again() {
        let (mut s,mut on)=(Starter::default(),true);
        assert_eq!(sit(&mut s,0,5000,&mut on,true,None,|_| 0.8),[]);
        on=false;
        assert_eq!(sit(&mut s,5000,8000,&mut on,true,Some(500),|_| 0.8),[]);
    }
    #[test] fn after_the_ignition_button_only_the_gas_starts_it() {
        let (mut s,mut on)=(Starter::default(),false);
        s.stand_down();
        assert_eq!(sit(&mut s,0,10000,&mut on,true,Some(500),|_| 0.0),[]);
        assert_eq!(sit(&mut s,10000,10100,&mut on,true,Some(500),|_| 0.5),[(10000,Engine::Start(StartBy::Gas))]);
        assert_eq!(Starter::default().step(0,false,false,f32::NAN),None);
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
