//! Console tool: see what your devices report, map them once, and write the profile the plugin reads.
//!
//!   wheel-setup monitor              live axes/buttons/hats of every device
//!   wheel-setup setup [profile.json] guided mapping (steering, pedals, handbrake, paddles, rim stick)
//!   wheel-setup pad [profile.json]   shows the gamepad state the game would receive (c = car, f = foot, then Enter)
//!   wheel-setup ffb [N] [--gain 30] [--flip]   feel spring, damper, constant-force and vibration effects on the wheel
//!
//! SDL3.dll must sit next to this program (jaxe's bin\SDL3.dll works).

use std::io::{self, BufRead, Write};
use std::path::PathBuf;
use std::sync::mpsc;
use std::time::{Duration, Instant};

use wheel_gearbox::haptic::{Effect, HapticDevice, FEATURE_AUTOCENTER, FEATURE_CONSTANT, FEATURE_DAMPER, FEATURE_GAIN, FEATURE_SINE, FEATURE_SPRING};
use wheel_gearbox::mapper::{build_pad, DeviceSnapshot, Mode};
use wheel_gearbox::pad::PadButton;
use wheel_gearbox::profile::Profile;
use wheel_gearbox::sdl::Sdl;
use wheel_gearbox::wizard::Wizard;

const DEFAULT_PROFILE: &str = "wheel-gearbox-profile.json";

fn open_sdl() -> Sdl {
    let mut dirs = Vec::new();
    if let Ok(exe) = std::env::current_exe() {
        if let Some(d) = exe.parent() {
            dirs.push(d.to_path_buf());
        }
    }
    if let Ok(cwd) = std::env::current_dir() {
        dirs.push(cwd);
    }
    match Sdl::load(&dirs) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("{e}\nPut SDL3.dll next to wheel-setup.exe (jaxe's bin\\SDL3.dll works).");
            std::process::exit(1);
        }
    }
}

fn stdin_lines() -> mpsc::Receiver<String> {
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        for line in io::stdin().lock().lines().map_while(Result::ok) {
            if tx.send(line).is_err() {
                break;
            }
        }
    });
    rx
}

fn profile_path(arg: Option<&String>) -> PathBuf {
    PathBuf::from(arg.map_or(DEFAULT_PROFILE, String::as_str))
}

fn monitor() {
    let mut sdl = open_sdl();
    println!("Reading devices. Move things; Ctrl+C to quit.\n");
    loop {
        let devices = sdl.poll();
        print!("\x1b[2J\x1b[H");
        println!("wheel-setup monitor ({} device(s))\n", devices.len());
        for d in &devices {
            println!("{}  [guid {} #{}]", d.name, d.key.guid, d.key.index);
            let axes: Vec<String> = d.axes.iter().enumerate().map(|(i, v)| format!("{i}:{v:>6}")).collect();
            println!("  axes   {}", axes.join("  "));
            let pressed: Vec<String> = d.buttons.iter().enumerate().filter(|(_, b)| **b).map(|(i, _)| i.to_string()).collect();
            println!("  buttons down: {}", if pressed.is_empty() { "-".into() } else { pressed.join(", ") });
            if !d.hats.is_empty() {
                println!("  hats   {:?}", d.hats);
            }
            println!();
        }
        let _ = io::stdout().flush();
        std::thread::sleep(Duration::from_millis(100));
    }
}

fn setup(path_arg: Option<&String>) {
    let path = profile_path(path_arg);
    let mut sdl = open_sdl();
    let lines = stdin_lines();

    let existing = Profile::load(&path).ok();
    if existing.is_some() {
        println!("Found {} and keeping its other settings; controls you map now replace the old ones.", path.display());
    }
    print!("Does your wheel rim have an analog stick you want to use for walking? [y/N] ");
    let _ = io::stdout().flush();
    let extended = lines.recv().map(|l| l.trim().to_lowercase().starts_with('y')).unwrap_or(false);

    println!("\nEach step: get ready, do what it says, then wait. Press Enter to skip a step.\nKeep everything at rest until the prompt appears.\n");
    let mut wizard = Wizard::new(extended, existing);
    let start = Instant::now();
    let mut devices: Vec<DeviceSnapshot>;
    while !wizard.finished() {
        devices = sdl.poll();
        if devices.is_empty() {
            print!("\rNo devices found. Plug in your wheel and pedals...   ");
            let _ = io::stdout().flush();
            std::thread::sleep(Duration::from_millis(250));
            continue;
        }
        if lines.try_recv().is_ok() {
            for m in wizard.skip() {
                println!("{m}");
            }
            continue;
        }
        let (i, n) = wizard.progress();
        for m in wizard.feed(start.elapsed().as_secs_f64(), &devices) {
            println!("[{}/{}] {m}", (i + 1).min(n), n);
        }
        std::thread::sleep(Duration::from_millis(10));
    }

    let profile = wizard.into_profile();
    match profile.save(&path) {
        Ok(()) => println!("\nSaved {}.\nPut it in jaxe\\bin\\mods\\wheel_gearbox\\ to use it in the game.", path.display()),
        Err(e) => {
            eprintln!("\nCould not save: {e}");
            std::process::exit(1);
        }
    }
    println!("Bound axes: {}, buttons: {}.", profile.axes.len(), profile.buttons.len());
    println!("Settings (pedals_on_foot, handbrake_button, steering_gain...) are in the JSON file.");
}

fn pad_view(path_arg: Option<&String>) {
    let path = profile_path(path_arg);
    let profile = match Profile::load(&path) {
        Ok(p) => p,
        Err(e) => {
            eprintln!("{e}\nRun `wheel-setup setup` first.");
            std::process::exit(1);
        }
    };
    let mut sdl = open_sdl();
    let lines = stdin_lines();
    let mut mode = Mode::Car;
    println!("Showing what the game would see. Type c or f and Enter to switch car/foot mode. Ctrl+C to quit.");
    loop {
        if let Ok(l) = lines.try_recv() {
            mode = if l.trim().eq_ignore_ascii_case("f") { Mode::Foot } else { Mode::Car };
        }
        let devices = sdl.poll();
        print!("\x1b[2J\x1b[H");
        println!("mode: {}\n", if mode == Mode::Car { "car" } else { "on foot" });
        match build_pad(&profile, &devices, mode, false, true) {
            None => println!("none of the profile's devices are connected: the virtual pad would be released"),
            Some(p) => {
                println!("left stick  {:>6} {:>6}", p.lx, p.ly);
                println!("right stick {:>6} {:>6}", p.rx, p.ry);
                println!("LT {:>3}   RT {:>3}", p.left_trigger, p.right_trigger);
                let names: Vec<&str> = PadButton::ALL_FOR_DISPLAY.iter().filter(|b| p.buttons & b.bit() != 0).map(|b| b.label()).collect();
                println!("buttons: {}", if names.is_empty() { "-".into() } else { names.join(" ") });
            }
        }
        let _ = io::stdout().flush();
        std::thread::sleep(Duration::from_millis(50));
    }
}

fn ramp(dev: &HapticDevice, from: i32, to: i32, ms: u64) {
    for i in 0..=20 {
        dev.set_gain(from + (to - from) * i / 20);
        std::thread::sleep(Duration::from_millis(ms / 20));
    }
}

fn play(dev: &HapticDevice, lines: &mpsc::Receiver<String>, name: &str, what: &str, effect: Effect, flip: bool, gain: i32) {
    if !dev.supports(effect) {
        println!("\n{name}: this device does not report support for it, skipped");
        return;
    }
    println!("\n== {name} ==\n{what}\nPress Enter to start (hold the wheel lightly), then Enter again to stop.");
    let _ = lines.recv();
    let has_gain = dev.features & FEATURE_GAIN != 0;
    let effect = if has_gain { effect } else { effect.scaled(gain as f32 / 100.0) };
    let id = match dev.create(effect, flip) {
        Ok(id) => id,
        Err(e) => {
            println!("could not create the effect: {e}");
            return;
        }
    };
    if has_gain {
        dev.set_gain(0);
    }
    if !dev.run(id) {
        println!("the device would not start the effect");
        dev.destroy(id);
        return;
    }
    if has_gain {
        ramp(dev, 0, gain, 1000);
    }
    println!("playing... (Enter to stop)");
    let _ = lines.recv();
    if has_gain {
        ramp(dev, gain, 0, 400);
    }
    dev.stop(id);
    dev.destroy(id);
}

fn ffb(args: &[String]) {
    let mut gain = 30i32;
    let mut flip = false;
    let mut pick: Option<usize> = None;
    let mut it = args.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--gain" => gain = it.next().and_then(|v| v.parse().ok()).unwrap_or(30),
            "--flip" => flip = true,
            n => pick = n.parse().ok().or(pick),
        }
    }
    let gain = gain.clamp(5, 100);

    let mut sdl = open_sdl();
    sdl.poll();
    std::thread::sleep(Duration::from_millis(200));
    sdl.poll();
    let list = sdl.haptic_devices();
    if list.is_empty() {
        println!("SDL3 does not see any device with force feedback. Is the wheel base powered and connected, and its software (Pit House, G HUB, Fanalab...) running?");
        return;
    }
    println!("Devices with force feedback:");
    for (i, (key, name)) in list.iter().enumerate() {
        println!("  [{i}] {name}  (guid {} #{})", key.guid, key.index);
    }
    let profile_wheel = Profile::load(&profile_path(None)).ok().and_then(|p| p.axes.get(&wheel_gearbox::profile::AxisRole::Steering).map(|b| b.device.clone()));
    let idx = pick
        .filter(|i| *i < list.len())
        .or_else(|| profile_wheel.and_then(|w| list.iter().position(|(k, _)| *k == w)))
        .unwrap_or(0);
    println!("Using [{idx}] {}", list[idx].1);

    let dev = match sdl.open_haptic(&list[idx].0) {
        Ok(d) => d,
        Err(e) => {
            println!("{e}");
            return;
        }
    };
    let yes = |f: u32| if dev.features & f != 0 { "yes" } else { "no" };
    println!(
        "Supports: constant {}, spring {}, damper {}, vibration {}, gain {}, autocenter {}",
        yes(FEATURE_CONSTANT), yes(FEATURE_SPRING), yes(FEATURE_DAMPER), yes(FEATURE_SINE), yes(FEATURE_GAIN), yes(FEATURE_AUTOCENTER)
    );
    println!(
        "\nEach test ramps up to {gain}% strength over a second. Keep your hands light on the wheel and ready to let go;\nthe test stops when you press Enter. Use --gain N for a different strength and --flip if the push goes\nthe wrong way. Press Enter to begin."
    );
    let lines = stdin_lines();
    let _ = lines.recv();

    if dev.features & FEATURE_AUTOCENTER != 0 {
        dev.set_autocenter(0);
    }
    play(&dev, &lines, "Spring", "A self-centering pull: the wheel should push back toward straight ahead.", Effect::Spring { coeff: 20000, sat: 32767, center: 0 }, flip, gain);
    play(&dev, &lines, "Damper", "Resistance to movement: the wheel should feel heavy when you turn it quickly.", Effect::Damper { coeff: 20000, sat: 32767 }, flip, gain);
    play(&dev, &lines, "Constant force +", "A steady push to one side. Note which side.", Effect::Constant { level: 12000 }, flip, gain);
    play(&dev, &lines, "Constant force -", "A steady push to the other side.", Effect::Constant { level: -12000 }, flip, gain);
    play(&dev, &lines, "Vibration", "A fast rumble in the wheel.", Effect::Sine { period_ms: 30, magnitude: 9000 }, flip, gain);
    dev.stop_all();
    println!("\nDone. Tell me which tests you felt and which way each constant push went (add --flip if it was reversed).");
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("monitor") => monitor(),
        Some("setup") => setup(args.get(1)),
        Some("pad") => pad_view(args.get(1)),
        Some("ffb") => ffb(&args[1..]),
        _ => {
            println!("wheel-setup monitor | setup [profile.json] | pad [profile.json] | ffb [N] [--gain 30] [--flip]");
        }
    }
}
