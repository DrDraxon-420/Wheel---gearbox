# Wheel + Gearbox 0.44.2

Sim wheel support for GTA VI on jaxe (Xbox Series build 1.0.2.1): force feedback from the car's own tyres, a manual
gearbox (jackonick's Manual 6, built in) with paddles and a clutch pedal, 1:1 steering, and a gear / rpm / speed gauge.
Works with a wheel and pedals, or with a controller alone.

One DLL in jaxe's `mods` folder: no script extender, no patched jaxe.

## New since 0.30.0

Everything here is off until you switch it on, unless it says otherwise.

- **More direct steering** (on, part of Raw steering): your wheel's position goes in at the game's last steering step.
- **Gradual clutch** (Gearbox & cruise): the pedal lets the drive in bit by bit; slip it, or drop it for a clutch kick.
- **Handbrake by pull** (Drift & handbrake): it brakes by how far you pull it. For a handbrake on an axis.
- **Rear slide and gear shifts** felt in the wheel (on at 50%), with a grind when a gear does not go in.
- **Force safety** (Devices): forces come back over a second after a pause, and are cut when they run away with the wheel.
- **The steering wheel inside the car** turns with yours (Steering), and the driver's **hands slide** on it.
- **Drift camera** (Drift & handbrake) that looks where the car is going, and a **Change camera** button (Controls): normal,
  drift, first person.
- **Drift score** (Drift & handbrake, on), balanced for rear and all-wheel drive.
- **Slow motion** button: one press on, the next press off.

## New in 0.30.0

- **3D tyre smoke** (Handling, **Tyre smoke**, off by default): tyres that slide or spin on tarmac make smoke with volume. It
  swirls, drifts, is pushed by the car and hides behind it. Light, Normal or Thick, and a brightness of its own. It is not
  tied to one make of graphics card. It needs jaxe with **FSR as the upscaler** in the launcher; with XeSS, DLSS or no
  upscaler there is no smoke, and the log says so. The game's own tyre smoke stays on beside it.

## New in 0.29.0

- **Controls page**: every wheel, pedal, shifter and button control in one grid, in groups. Pick one and press the button
  for it; each is set on its own, so a miss never means doing the whole set again. A control lights up while it is
  pressed, and **Pressed now** names every button held on any device. Nothing you press reaches the game meanwhile, and
  the camera stays put while you click in the menu.
- **Six dashboards** of our own (Display, Gauge style): Sunrise, Cockpit, Orbit, Circuit, Pulse and Blades, in the menu's
  colours or six sets of their own. On the Display page they show with a made-up drive when you are not in a car.
- **Car buttons straight to the game**: headlights, blinkers (off by themselves after the turn), hazards, folding roof, cabin
  light and nitrous, beside the horn, high beam, windows, ignition and radio.
- **Weather control** (Handling): rain that stays until you switch it off, light, steady or heavy, and a road held as wet as
  you like.
- **Flat tyres** you feel: the wheel pulls to the flat side and thumps; on the bare rim it grinds.
- **Cheats** (Handling, off by default): drift tyres, and nitrous in any car. Also as codes on the rim or a controller, each
  press within 1.5 seconds of the last:

  | Code | What |
  | --- | --- |
  | left, right, left, right, LB, RB, LB, RB | drift tyres |
  | up, down, up, down, LB, RB, LB, RB | rain |
  | up, up, right, right, LB, LB, RB, RB | nitrous in any car |

  The presses still do what they do in the game (the D-pad, say), as with any cheat code.

## Radio, ignition and the H-shifter

**Radio:** the station and volume buttons show a message once the game itself says it changed. The volume is the game's own media setting, 10% a press, so it also changes other media in the game. The 22 station names are built in; `radio-names.ini` in `mods/wheel_gearbox/` (or `enhanced-radio-names.ini` there or in `mods/EnhancedMotion/`) overrides them.

**Ignition:** switch on **Ignition button** (Gearbox & cruise) and set the button on the Controls page. Start at a standstill with the brake pressed, or the clutch in manual; switching off needs no pedal. A running engine stays on when you get out. Off, the game starts and stops the engine itself.

**H-shifter clutch release:** the previous committed gear stays selected while the clutch is held and the lever moves through neutral or other gates. Torque remains disconnected. At the existing configured clutch release/bite threshold, the final shifter position is committed in one step. Example: 1 -> press clutch -> move through N -> select 2 -> release clutch = 1, 1, 1, 1, 2.

**Neutral:** with the pedal released, no held shifter button commits N immediately, including in clutch-required mode. If the clutch is held and the lever stays in N, N is committed at clutch release. In clutch-required mode a new gear otherwise requires a complete clutch cycle; in no-clutch-required mode a shift without the pedal still works. The HUD and `wg_effective_gear_v1` publish the same committed logical H gear on a verified gearbox update, never the transient internal ratio. An unavailable gear is N. The game's existing physical gear caps remain in place; a logical selection may differ from the physical ratio while the game restricts the available range. Existing Enhanced Motion encoding (UINT32_MAX N, 0 R) is unchanged. See SIMHUB-HANDOFF.md.

**Build:** run BUILD-TEST.cmd on Windows (Rust/Cargo installed). This checks the unit tests and calls make-release.ps1.

## Quick start

1. Copy `wheel_gearbox.dll` into jaxe's `bin\mods\` folder. Use a stock jaxe (the gearbox is built in).
2. Start the game and get in a car.
3. **Wheel and pedals:** a message says the wheel was found. Press **F5** for the menu, go to **Controls** and pick
   **Everything**: it walks you through steering, pedals, paddles and the main buttons (Space skips a step). Any one of them
   can be set again on its own from the same page.
4. On the **Steering** page set **Wheel rotation** to what your wheel's own software uses (Moza Pit House, G HUB,
   Fanalab...). If the wheel pushes away from centre instead of toward it, turn on **Reverse force direction**.
5. **F3** switches manual and automatic. Paddles shift; the clutch pedal works as a clutch.

**Controller or keyboard only:** nothing to set up. B / X tap to shift, LB held is the clutch, B + X together switch
manual; hold View and press Start for the menu.

## What you get

- **Force feedback from the game's own tyre forces.** Our own implementation for GTA VI, using ikt's FFB v3 formula
  and research from his Manual Transmission mod for GTA V (credit to him for the model): the steering force is the sideways force the game itself works out for each front tyre, over the car's mass;
  the tyres' loads add weight transfer, bumps and crests; past the grip peak (read from the game's own tyre curve, per
  car) the force fades as the front washes out. Small viscous damping and rack friction, tyre scrub when parked, a
  knock on collisions. Everything in Nm against your wheelbase's rated torque, so it feels the same on a 4 Nm or an
  8 Nm base. Forces fade out while the game is paused. **Force safety** (off until switched on) brings them back over a second
  after a pause, and cuts them for a moment when they drive the wheel to the end of its travel, as with a force direction set wrong. The previous model is still there (Force feedback model).
- **Settings per car.** The menu shows the car you are in by name; give it its own force, steering lock (50 to
  250% of stock, up to 77 degrees: more lock for drift cars) and steering ratio, and they come back whenever you
  drive that model.
- **Raw steering.** The game's own steering help is taken out: the car steers exactly as the wheel, no
  countersteering by itself. The wheel's steering goes in right where the game turns the front wheels, so nothing of that help is
  left in a slide either.
- **The wheel presses the game's own controller.** Rim buttons, the D-pad, pedals and walking go into the game's
  controller inside the game (truekeys' pad writer), not through XInput, so every function works as on a pad and the
  loader does not matter; with no controller in the game they press the game's actions instead. Pick up a controller or press W and the wheel rests (no steering, no
  force); leave the controller for 1.5 s and turn the wheel or press a pedal, and it drives again. A rim button given to a car
  control does that in a car; on foot it is its controller button again (A still jumps).
- **Manual gearbox.** Paddles shift directly (no weapon wheel), the clutch pedal goes straight to the gearbox, and
  the mod knows your car's gearbox from the car itself, so parked cars nearby never confuse it. **Gradual clutch** (off until
  switched on) lets the drive in bit by bit as the pedal comes up; the engine never stalls.
- **Speed limiter and cruise** (DriveLab's, Gearbox & cruise: Speed limit). The limit of the road you are on, the
  one traffic follows, read from the game's own road table. Limiter: your throttle stops pulling at the limit; it
  never presses gas for you. Cruise: use the gas, let go, and the car holds the limit; brake or handbrake cancels, gas
  again resumes. Cruise keeps about two seconds behind slower traffic, stops behind stopped cars and pulls away with
  them. Works with the wheel's pedals (direct inputs). It does not see red lights or people: be ready to brake.
- **H-shifter.** Controls page, "H-shifter gears": put the shifter in each gear when asked (1st to 7th, then R;
  Space skips a gear you do not have), then press a button for the shift mode, or skip. In manual the shifter picks
  the gear. While the clutch is held the last committed gear is retained; the final position is committed at clutch release. With the pedal up, no gear is neutral, where the engine still revs and the car rolls. "H-shifter" on the Gearbox page: no clutch needed (pedal-free shifts also work), or clutch needed (a new gear needs a completed clutch cycle).
  The shift mode button cycles automatic, H-shifter, H-shifter with clutch. A gear the car does not have (7th in a
  6-speed) is neutral.
  The paddles work alongside the lever: a pull shifts from the gear you are in, through every gear the car has, with no
  clutch needed, until you move the lever. Both paddles together switch to manual with the paddles in charge.
- **Steering range per vehicle** (ikt's soft-lock approach): a car turns to full lock over 630 degrees of rim (any car, whatever its lock), a bike over 180,
  a boat over 360, with a soft lock past it. Set your wheel itself wider (e.g. 900).
- **1:1 steering and soft lock** (optional): the rim turns the front wheels by the car's own ratio, with a wall of
  force where its steering lock ends.
- **The steering wheel inside the car turns with yours** (off until switched on), degree for degree instead of the game's third of
  a turn. Past about 135 degrees the driver's arms cross, unless **Hands slide on the wheel** is on too.
- **Steering lock from the car.** The mod measures how far the front wheels really turn on your first turn, so 1:1
  steering and the soft lock fit every car, drift builds included.
- **Gauge:** four plain styles and six dashboards, anywhere on screen at any size, or off (F2). Six themes for the menu
  and gauge: Vice dusk, Outrun, Miami nights, Laser grid, Sunset strip and Blade.
- **On foot:** the pedals walk and the wheel turns you, if you like (Display page).

## The menu (F5)

Opens over the left of the game. The pages run down a sidebar: up / down picks a page, right or A goes into it, left /
right change a setting, A switches; the mouse works too (click, drag a slider, wheel to move). F5 closes. No page
scrolls. You can tune while driving; changes save by themselves. The bar at the bottom shows the force being played
(red = clipping).

- **Force feedback**: on/off; **Strength** (wheelbase maximum torque, strength, tyre force); **This car** (its own
  force); **Feel** (road feel, weight transfer, damping, steering friction, surface, collisions, tyre scrub).
- **FFB tuning**: after ikt's FFB v3 settings: understeer fade, frame smoothing, wheel-load bands, damping cap and
  friction speeds; flat tyres.
- **Parked feel**: tyre scrub when parked or crawling.
- **Steering**: direct inputs, raw steering, brake via pad, wheel rotation, steering mode (range per vehicle, fixed
  ratio or full rim), soft lock, the wheel in the car and the hands on it, the ranges (car, bike, boat). Settings the mode does not use are dimmed.
- **Ratio & this car**: the fixed ratio, sensitivity, and this car's own range and ratio.
- **Handling**: this car's steering lock, engine power and traction loss; weather control; tyre smoke; cheats.
- **Drift & handbrake**: the rear sliding and gear shifts felt in the wheel; the handbrake by how far it is pulled; the drift score
  (angle times speed while the rear tyres slide, with the full angle set by how much the car drives its front wheels, so rear drive and
  all-wheel drive earn alike; a spin or a crash loses the run); slow motion, one press on and the next press off (off until allowed; set
  the button on Controls); the drift camera.
- **Controls**: the grid of every control. A or a click sets one, X, Delete or a right click clears it.
- **Devices**: invert an axis, reverse force direction, force safety, what is connected.
- **Gearbox & cruise**: paddles, start in manual, H-shifter, clutch bite point, gradual clutch, controller buttons, speed limit and
  cruise.
- **Display**: menu theme, gauge (style, place, size), km/h, on foot.
- **Tuning guide**: pick what is happening (too heavy, lively at speed, numb, buzzy, goes light in slides...) and it
  says which settings to change.
- **Experiments**: insane reverse, and research tools that only write to the log.

**First:** set **Wheelbase maximum torque** to your wheelbase's rated torque (Moza R3 3.9, R5 5.5, CSL DD 8...), then
see the **Tuning guide** page.

## Hotkeys

| Key | What |
| --- | --- |
| F5 | menu (controller: View + Start); Backspace or a controller's B goes back, Esc closes |
| F3 | manual / automatic gearbox |
| F2 | gauge on / off |
| F7 | direct inputs on / off |
| F4 | restart force feedback (if the wheel went limp after alt-tab) |

## Good to know

- **The camera does not follow the car** without the wheel (controller, or keyboard and mouse): newer jaxe versions
  switch it off themselves. **F8** switches jaxe's camera follow on and off.
- **The game loses frames while you move the mouse:** set the mouse to 1000 Hz in its own software. At 4000 Hz a tester
  lost frames.
- **Drift tyres, rain and the rest** act on the game you are playing alone; nothing is written to its files.

- **Braking and reverse:** rolling, the brake is the brake (left-foot braking works). Stopped, hold the brake to back
  up; in manual the gearbox drops to first by itself so the game can take reverse.
- **The wheel feels slow or heavy?** Check your wheel's software: its own damping, friction, inertia and maximum
  wheel speed act on top of the game's forces. The mod's dampers are on the Force feedback page.
- **"SDL3.dll missing" on screen:** put jaxe's `SDL3.dll` in `bin\mods\wheel_gearbox\` (not loose in `mods`).
- **A device unplugs and comes back:** its axes are ignored until they move, so a pedal box can't leave a phantom
  brake on.

## Reporting a problem

Everything the mod does is written to `bin\mods\wheel_gearbox\wheel-gearbox.log`. Send it with the car, what you
were doing, and your wheel and pedals. The `health` line every 30 s says whether each part works.

`wheel-setup.exe` is optional, for checking hardware outside the game: `wheel-setup monitor` shows every axis and
button, `wheel-setup ffb` plays test forces (it needs `SDL3.dll` beside it).

## Building

`cargo build --release`, then copy `target\release\wheel_gearbox.dll` to `bin\mods\wheel_gearbox.dll`, or run
`make-release.ps1`, which also makes the zip to share. How it works inside: NOTES.md.

## Credits and license

- **jackonick**: Manual 6, the manual gearbox this mod has built in.
- **VIctory**: the hooks the gearbox started from.
- **jaxe-coop**: the way the mod calls the game's natives.
- **FiveNine's truekeys** (GPL-3.0, github.com/FiveNine/truekeys): the method of pressing the game's own actions,
  its hooked addresses and action ids, the table of which actions each controller input drives, and the pad writer
  (pressing the game's own controller).
- **VISE** (MIT licence): what the game's native functions really do in this build (weather, lights, roof, tyres, nitrous,
  slow motion, fuel, camera and bone positions); their addresses checked against the **ScriptHook VI** database (CC BY 4.0) and **gta6-hash-database** (MIT), which
  come with the GTA Script Decompiler.
- **Kerosene** (ACDevkit, MIT licence): how the game takes and keeps a weather, its number of weather types and their names.
- **GotTwoApples / TideOPL** (Enhanced Motion and the LARP radio, GPL-3.0): the radio.
- **OnePunchDoge** (PixelRacoon): the camera fix and work on the larp-vr side.
- **MrEikka and the jaxe contributors** (GPL-3.0-or-later): jaxe itself, and from its source where it calls FSR and where the
  game keeps the camera of the drawn picture, which the tyre smoke uses.
- **robin00795** (gta6-volumetric-drift-smoke, NVIDIA cards): the idea of 3D tyre smoke in GTA VI. None of their code is used.
- **ikt**: the force feedback model. Our force feedback is a fresh GTA VI implementation of the FFB v3 formula and
  research from his Manual Transmission mod for GTA V, based on his published notes, his settings' descriptions and
  defaults, and telemetry from his mod. None of his code is used; the model's design is his work. If you drive GTA V
  with a wheel, use his mod.
- **kipavy** (gta6-wheel, GPL-3.0): where the game turns the steering into front wheel angles, where it turns the steering wheel
  inside the car, and how to tell that the game drives the car itself. Their findings; our own code.
- **VISE** (MIT licence), **gta6-vr** (vilaherba-design, GPL-3.0) and **VIper** (GPL-3.0-or-later): how the game poses a person and how
  a skeleton lies in memory, for the hands on the wheel inside the car. Their findings; our own code.
- **kipavy** and **gorys4121** (WheelFFB, GPL-3.0): the ideas of a guard on the forces and of a gradual clutch through the game's own
  slipping clutch. The rules and the code are our own.
- **gorys4121** (WheelFFB) and **reqlay** (fp-drivecam, MIT licence): the idea of a drift camera, and where the game finishes
  its first person camera. Where the follow camera keeps its heading, and how to switch to first
  person: **jaxe** and WheelFFB. Our own code.
- **MirachWhale**: the H-shifter setup (teach each gear, no gear = neutral, a shift mode button), from how their own
  mod does it, and testing on a Logitech RS50.
- **DriveLab** (MIT licence, codefloe.com/eswrg1243124srg/DriveLab): the speed limiter and cruise control (0.6.3's
  road table reader and controller, ported to Rust), the car map, the game's component registry and the wheel, engine and transmission offsets the mod reads through it, the car names, the pause flag and the lock-up / wheelspin classifier (their research and data, reimplemented in Rust).

GPL-3.0-or-later (see LICENSE), like the work it builds on. Whoever passes the DLL on passes the source with it:
`make-release.ps1` puts it in the zip.

