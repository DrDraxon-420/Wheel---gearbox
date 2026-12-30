# Wheel + Gearbox 0.59.1

Sim wheel support for GTA VI on jaxe (Xbox Series build 1.0.2.1): force feedback from the car's own tyres, a manual
gearbox (jackonick's Manual 6, built in) with paddles and a clutch pedal, 1:1 steering, and a gear / rpm / speed gauge.
Works with a wheel and pedals, or with a controller alone.

One DLL in jaxe's `mods` folder: no script extender, no patched jaxe.

## New in 0.59.1

- **One key is left: F5, the menu.** F2, F3, F4, F7 and F8 do nothing any more. What they did is in the menu: gauge (Display), Manual or automatic (Gearbox), Restart force feedback (Force feedback),
  Direct inputs (Steering), Wheel on or off (Wheel & pedals). Manual / automatic and the wheel on / off can also go on a wheel button, on the Controls page.
- **Fixed: F8 could freeze the mod, menu included.** The wheel now goes limp but stays open when you switch it off or take a controller or the keyboard.
- **Auto start is on** from the beginning (Everyday driving). Switch it off to start the engine with the gas.

## New in 0.59.0

- **The gas pedal starts the engine.** Or switch on **Auto start** (Everyday driving), and it starts as you get in. With **Ignition button** on, only that button starts it from the wheel.
- **The Shift mode button goes one step further**: automatic, H-shifter, H-shifter with clutch, manual with paddles, and round again.

## New in 0.58.0

- **The force goes straight to Windows** (DirectInput), so it plays until it is stopped, on wheels with a small timer too. Nothing to switch on, and it is as strong as before. If a wheel does not
  take it that way, the force goes the old way. `wheel-gearbox.log` says which: look for "force feedback on". Not tried on a real wheel yet.

## New in 0.57.2

- **The force stays on.** On a Simagic Alpha EVO Sport it went away after about 35 seconds, until F4. The mod now starts the forces again every 20 to 28 seconds, when you are
  least likely to feel it. Nothing to switch on. Not tried on a Simagic yet: if it still goes away, please send `wheel-gearbox.log`.

## New in 0.57.1

- **Tyre life is in seconds of drifting** now, from 10 seconds to 30 minutes, 3 minutes to start with.
- **Drift tyres put on by a trainer are recognised**: the mod reads the list of all parts on the car, not only what the shop shows in its slots.

## New in 0.57.0

- **Tyre heat and blowouts** (Drifting, off until switched on): sliding and wheelspin heat each tyre, a hot one loses grip, and if you keep pushing it bursts. Drift tyres last longest;
  bulletproof ones never burst. **Tyre life** sets how long they last, **Repair tyres** (menu or a wheel button) puts four good ones on. The gauge shows all of it.
- **The gauge goes where you want it** (Display): pull it with the mouse, freely or along a grid.

## New in 0.56.0

- **Sim steering** (Force feedback, off until switched on): the wheel pulls the way it does in Assetto Corsa and other sims, with a caster setting.

## New in 0.55.0

- **The drift partner has steering help**, like a controller has: its front wheels follow the slide by themselves, and go as far over as its car needs. Your recording is
  the suggestion (angle, speed, gas, brake, handbrake, gear); staying on your line comes first. Meant for any car you can drift, rear or all-wheel drive.

## New in 0.54.0

- **Two more Christmas looks** beside Christmas (Display, **Menu theme** or **Gauge colours**): **Candy cane**, deep red with white stripes and a little mint, and **North Pole**, a
  blue night with ice and northern lights. Red still means redline, brake or trouble on the gauge.

## New in 0.53.0

- **The mod remembers how each car's tyres grip.** It reads from the game where a car's front tyres lose their grip, and lets the wheel go light in a
  slide past that point. The reading takes some driving, and it was gone with every restart; now it is kept, so a car you have driven feels right from the first corner.
  Nothing to set. A car's very first reading comes in over 5 seconds instead of at once.

## New in 0.52.0

- **Christmas colours** (Display, **Menu theme**): pine green, gold and red, with a string of lights down the side of the menu. The gauge takes the
  same colours while **Gauge colours** is on "as menu"; for the six dashboards they are also there on their own. Green rises to gold, and red still means redline, brake or trouble.

## New in 0.51.0

- **The menu is sorted anew, with plainer names and shorter explanations.** Setting up comes first, then how it feels, then the car,
  then the extras, and **Help** at the bottom. All settings that belong to the car you are in are on one page, **This car**, and all
  bumps, tugs and thumps are on one page, **Road & car effects**. Nothing drives differently, and your settings and buttons stay.
- Coming from an older version and looking for a setting? The old and the new names are in the CHANGELOG.

## New in 0.45.0

- **Anti-lag** (Turbo & cheats, off by default): the turbo builds pressure about twice as fast, also at low revs, and keeps it when you
  lift, letting it bleed off over 6 seconds or whatever **Bleed-off time** says (1 to 30). Never more than the car's own full pressure. Gas
  with the clutch in builds some as well, up to about 9 psi, so a clutch kick at low speed has boost.
- **Added boost** (Turbo & cheats, off by default), 1 to 45 psi: extra engine power that builds and falls with the car's own boost gauge, in
  any car. About 7% a psi: 5 is +34%, 15 is +103%, 30 is +207%, 45 is +310%.
- **Landings** and **Nitrous kick** (Road & car effects, both off by default): a thump in the wheel when both front wheels come down after a
  jump, and a short shudder as the nitrous fires.

## New in 0.30.0

- **3D tyre smoke** (Weather & smoke, **Tyre smoke**, off by default): tyres that slide or spin on tarmac make smoke with volume. It
  swirls, drifts, is pushed by the car and hides behind it. Light, Normal or Thick, and a brightness of its own. It is not
  tied to one make of graphics card. It needs jaxe with **FSR as the upscaler** in the launcher; with XeSS, DLSS or no
  upscaler there is no smoke, and the log says so. **Not tried in the game yet.** The game's own tyre smoke stays on beside it.

## New in 0.29.0

- **Controls page**: every wheel, pedal, shifter and button control in one grid, in groups. Pick one and press the button
  for it; each is set on its own, so a miss never means doing the whole set again. A control lights up while it is
  pressed, and **Pressed now** names every button held on any device. Nothing you press reaches the game meanwhile, and
  the camera stays put while you click in the menu.
- **Six dashboards** of our own (Display, Gauge style): Sunrise, Cockpit, Orbit, Circuit, Pulse and Blades, in the menu's
  colours or nine sets of their own. On the Display page they show with a made-up drive when you are not in a car.
- **Car buttons straight to the game**: headlights, blinkers (off by themselves after the turn), hazards, folding roof, cabin
  light and nitrous, beside the horn, high beam, windows, ignition and radio.
- **Weather control** (Weather & smoke): rain that stays until you switch it off, light, steady or heavy, and a road held as wet as
  you like.
- **Flat tyres** you feel: the wheel pulls to the flat side and thumps; on the bare rim it grinds.
- **Cheats** (off by default): drift tyres (Drifting) and nitrous in any car (Turbo & cheats). Also as codes on the rim or a controller, each
  press within 1.5 seconds of the last:

  | Code | What |
  | --- | --- |
  | left, right, left, right, LB, RB, LB, RB | drift tyres |
  | up, down, up, down, LB, RB, LB, RB | rain |
  | up, up, right, right, LB, LB, RB, RB | nitrous in any car |

  The presses still do what they do in the game (the D-pad, say), as with any cheat code.

## Radio, ignition and the H-shifter

**Radio:** the station and volume buttons show a message once the game itself says it changed. The volume is the game's own media setting, 10% a press, so it also changes other media in the game. The 22 station names are built in; `radio-names.ini` in `mods/wheel_gearbox/` (or `enhanced-radio-names.ini` there or in `mods/EnhancedMotion/`) overrides them.

**Starting the engine:** it starts when you get in. With **Auto start** off (Everyday driving), press the gas.

**Ignition:** to do it by hand, switch on **Ignition button** (Everyday driving) and set the button on the Controls page. Start at a standstill with the brake pressed, or the clutch in manual; switching off needs no pedal. A running engine stays on when you get out. While it is on, the gas pedal and Auto start do not start the engine. The keyboard still can: that is the game's own.

**H-shifter clutch release:** the previous committed gear stays selected while the clutch is held and the lever moves through neutral or other gates. Torque remains disconnected. At the existing configured clutch release/bite threshold, the final shifter position is committed in one step. Example: 1 -> press clutch -> move through N -> select 2 -> release clutch = 1, 1, 1, 1, 2.

**Neutral:** with the pedal released, no held shifter button commits N immediately, including in clutch-required mode. If the clutch is held and the lever stays in N, N is committed at clutch release. In clutch-required mode a new gear otherwise requires a complete clutch cycle; in no-clutch-required mode a shift without the pedal still works. The HUD and `wg_effective_gear_v1` publish the same committed logical H gear on a verified gearbox update, never the transient internal ratio. An unavailable gear is N. The game's existing physical gear caps remain in place; a logical selection may differ from the physical ratio while the game restricts the available range. Existing Enhanced Motion encoding (UINT32_MAX N, 0 R) is unchanged. See SIMHUB-HANDOFF.md.

**Build:** run BUILD-TEST.cmd on Windows (Rust/Cargo installed). This checks the unit tests and calls make-release.ps1. The updated package contains source, not a precompiled DLL. In-game verification is still required.

## Quick start

1. Copy `wheel_gearbox.dll` into jaxe's `bin\mods\` folder. Use a stock jaxe (the gearbox is built in).
2. Start the game and get in a car.
3. **Wheel and pedals:** a message says the wheel was found. Press **F5** for the menu, go to **Controls** and pick
   **Everything**: it walks you through steering, pedals, paddles and the main buttons (Space skips a step). Any one of them
   can be set again on its own from the same page.
4. On the **Steering** page set **Wheel rotation** to what your wheel's own software uses (Moza Pit House, G HUB,
   Fanalab...). If the wheel pushes away from centre instead of toward it, turn on **Reverse force direction**.
5. **Manual or automatic** on the **Gearbox** page switches the gearbox, and so do both paddles together. Paddles shift; the clutch pedal works as a clutch.

**Controller or keyboard only:** nothing to set up. B / X tap to shift, LB held is the clutch, B + X together switch
manual; hold View and press Start for the menu.

## What you get

- **Force feedback from the game's own tyre forces.** Our own implementation for GTA VI, using ikt's FFB v3 formula
  and research from his Manual Transmission mod for GTA V (credit to him for the model): the steering force is the sideways force the game itself works out for each front tyre, over the car's mass;
  the tyres' loads add weight transfer, bumps and crests; past the grip peak (read from the game's own tyre curve, per
  car) the force fades as the front washes out. Small viscous damping and rack friction, tyre scrub when parked, a
  knock on collisions. Everything in Nm against your wheelbase's rated torque, so it feels the same on a 4 Nm or an
  8 Nm base. Forces fade out while the game is paused. **Force safety** (off until switched on) brings them back over a second
  after a pause, and cuts them for a moment when they drive the wheel to the end of its travel, as with a force direction set wrong.
- **Sim steering** (off until switched on). The same tyre forces, turned into a pull the way Assetto Corsa and other sims do it: through the
  suspension's lever (**Caster**, a setting) and the tyre's own, which is gone just before the front slides. A steady pull into the
  countersteer however deep the slide, and a wheel that eases off before the front lets go. Written from public descriptions, no code of theirs.
- **Settings per car.** The menu shows the car you are in by name; give it its own force, steering angle (50 to
  250% of stock, up to 77 degrees: more for drift cars), steering range or ratio, engine power and wheelspin, and they come back whenever you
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
- **Speed limiter and cruise** (DriveLab's; Everyday driving, Speed limit). The limit of the road you are on, the
  one traffic follows, read from the game's own road table. Limiter: your throttle stops pulling at the limit; it
  never presses gas for you. Cruise: use the gas, let go, and the car holds the limit; brake or handbrake cancels, gas
  again resumes. Cruise keeps about two seconds behind slower traffic, stops behind stopped cars and pulls away with
  them. Works with the wheel's pedals (direct inputs). It does not see red lights or people: be ready to brake.
- **H-shifter.** Controls page, "H-shifter gears": put the shifter in each gear when asked (1st to 7th, then R;
  Space skips a gear you do not have), then press a button for the shift mode, or skip. In manual the shifter picks
  the gear. While the clutch is held the last committed gear is retained; the final position is committed at clutch release. With the pedal up, no gear is neutral, where the engine still revs and the car rolls. "H-shifter" on the Gearbox page: no clutch needed (pedal-free shifts also work), or clutch needed (a new gear needs a completed clutch cycle).
  The shift mode button cycles automatic, H-shifter, H-shifter with clutch, manual with the paddles (the lever does nothing there). A gear the car does not have (7th in a
  6-speed) is neutral.
  The paddles work alongside the lever: a pull shifts from the gear you are in, through every gear the car has, with no
  clutch needed, until you move the lever. Both paddles together switch to manual with the paddles in charge.
- **Steering range per vehicle** (ikt's soft-lock approach): a car turns to full lock over 630 degrees of rim (any car, whatever its lock), a bike over 180,
  a boat over 360, with a soft lock past it. Set your wheel itself wider (e.g. 900).
- **1:1 steering and soft lock** (optional): the rim turns the front wheels by the car's own ratio, with a wall of
  force where its steering lock ends.
- **The steering wheel inside the car turns with yours** (off until switched on), degree for degree instead of the game's third of
  a turn. The driver's hands do not follow that far: past about 135 degrees the arms look wrong.
- **Steering lock from the car.** The mod measures how far the front wheels really turn on your first turn, so 1:1
  steering and the soft lock fit every car, drift builds included.
- **Gauge:** four plain styles and six dashboards, anywhere on screen (pulled with the mouse, with or without a grid) at any size, or off (Display page). Nine themes for the menu
  and gauge: Vice dusk, Outrun, Miami nights, Laser grid, Sunset strip, Blade, Christmas, Candy cane and North Pole.
- **On foot:** the pedals walk and the wheel turns you, if you like (Everyday driving page).

## The menu (F5)

Opens over the left of the game. The pages run down a sidebar: up / down picks a page, right or A goes into it, left /
right change a setting, A switches; the mouse works too (click, drag a slider, wheel to move). F5 closes. No page
scrolls. You can tune while driving; changes save by themselves. The bar at the bottom shows the force being played
(red = clipping).

- **Controls**: the grid of every control, and the guided setup. A or a click sets one; X, Delete or a right click clears it.
- **Wheel & pedals**: turn a control round that works backwards, reverse force direction, force safety, what is connected.
- **Steering**: wheel rotation, how far you turn in cars, on bikes and in boats (or one ratio for all cars), soft lock, the steering wheel you
  see in the car, and how your wheel reaches the game. Settings the mode does not use are dimmed.
- **Force feedback**: on/off; strength; Sim steering and its caster; weight transfer, damping, friction and parked weight; what is left when the front tyres slide.
- **Force details**: smoothing, and the fine points of damping, friction and parked weight. Fine to leave alone.
- **Road & car effects**: kerbs and bumps, rough ground, puddles; the rear sliding, gear shifts, landings, collisions, flat tyres, nitrous.
- **This car**: force, range, ratio, steering angle, engine power and wheelspin, kept for the car you are in.
- **Gearbox**: manual, paddles, H-shifter, clutch, and the shift buttons on a controller.
- **Everyday driving**: speed limiter and cruise, blinkers, ignition, walking with the pedals.
- **Drifting**: drift tyres, gradual handbrake, drift score, tyre heat and the repair, and the drift partner. The score is angle times speed while the
  rear tyres slide, with the full angle set by how much the car drives its front wheels, so rear drive and all-wheel drive
  earn alike; a spin or a crash loses the run. The partner: record a route by driving it once (for a lap, drive on past the start until it says recorded), the mod makes a copy of your car with
  a driver of its own (or takes a car that stands there), and it drifts the route after your recording: your
  angle, speed, gas, brake, handbrake, clutch and gear are the suggestion, it steers by itself and keeps to your line, a little differently every lap. Stuck against something, it backs up and drives back to the line. Where the mod cannot work that car's controls, the game's own driver
  follows the line. It gets the tyres you recorded on, normal or drift. Menu only, no wheel buttons.
- **Turbo & cheats**: anti-lag, added boost, nitrous in any car, insane reverse.
- **Weather & smoke**: rain, how wet the ground is, 3D tyre smoke.
- **Camera & slow-mo**: drift camera, head movement in first person, the slow motion button.
- **Display**: the gauge (style, colours, place, grid, size), km/h, menu theme.
- **Help**: pick what is happening (too heavy, nervous at speed, numb, goes light in slides...) and it says which settings to change.

**First:** set **Wheelbase maximum torque** to your wheelbase's rated torque (Moza R3 3.9, R5 5.5, CSL DD 8...), then
see the **Help** page.

## Keys

**F5** opens the menu (controller: View + Start); Backspace or a controller's B goes back, Esc closes. It is the only key:
everything else is in the menu. If the wheel went limp after alt-tab: Force feedback page, **Restart force feedback**.

## Good to know

- **The camera does not follow the car** without the wheel (controller, or keyboard and mouse): newer jaxe versions
  switch it off themselves. **F8** switches jaxe's camera follow on and off.
- **The game loses frames while you move the mouse:** set the mouse to 1000 Hz in its own software. At 4000 Hz a tester
  lost frames.
- **Drift tyres, rain and the rest** act on the game you are playing alone; nothing is written to its files.

- **Braking and reverse:** rolling, the brake is the brake (left-foot braking works). Stopped, hold the brake to back
  up; in manual the gearbox drops to first by itself so the game can take reverse.
- **The wheel feels slow or heavy?** Check your wheel's software: its own damping, friction, inertia and maximum
  wheel speed act on top of the game's forces. The mod's own damping is on the Force feedback page.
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

- **OverkillLabs3/driveclub-recomp** (github.com/OverkillLabs3/driveclub-recomp, pull request 319): the idea of starting the forces again on a timer for wheels that end them early; our own code.
- **jackonick**: Manual 6, the manual gearbox this mod has built in.
- **VIctory**: the hooks the gearbox started from.
- **jaxe-coop**: the way the mod calls the game's natives.
- **FiveNine's truekeys** (GPL-3.0, github.com/FiveNine/truekeys): the method of pressing the game's own actions,
  its hooked addresses and action ids, the table of which actions each controller input drives, and the pad writer
  (pressing the game's own controller).
- **VISE** (MIT licence): what the game's native functions really do in this build (weather, lights, roof, tyres, nitrous,
  slow motion, fuel, camera and bone positions, driving orders and people nearby for the tandem partner, and how people and cars are made and removed); their addresses checked against the **ScriptHook VI** database (CC BY 4.0) and **gta6-hash-database** (MIT), which
  come with the GTA Script Decompiler.
- **Kerosene** (ACDevkit, MIT licence): the names of the game's tyre parts, by which the mod knows a drift tyre from a road tyre; how the game takes and keeps a weather, its number of weather types and their names; the names and keys of the racers.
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
  inside the car, how to tell that the game drives the car itself, and where a wheel says it is in a puddle or in water. Their findings; our own code.
- **VISE** (MIT licence), **gta6-vr** (vilaherba-design, GPL-3.0) and **VIper** (GPL-3.0-or-later): how the game poses a person and how
  a skeleton lies in memory, for the hands on the wheel inside the car. Their findings; our own code.
- **kipavy** and **gorys4121** (WheelFFB, GPL-3.0): the ideas of a guard on the forces and of a gradual clutch through the game's own
  slipping clutch. The rules and the code are our own.
- **gorys4121** (WheelFFB) and **reqlay** (fp-drivecam, MIT licence): the ideas of a drift camera and of a first person that moves
  with the drive, and where the game finishes its camera. Where the follow camera keeps its heading, and how to switch to first
  person: **jaxe** and WheelFFB. Our own code.
- **maruyamajin** (wheel-bridge, GPL-3.0-or-later): where the game keeps a car's turbo pressure, torque and extra power, how to tell
  a turbo from them, and the ideas of a thump on landing and a kick from the nitrous; how fast front wheels move up on a road and at a
  kerb, from their recorded drives. Their findings; our own code.
- **MirachWhale**: the H-shifter setup (teach each gear, no gear = neutral, a shift mode button), from how their own
  mod does it, and testing on a Logitech RS50.
- **DriveLab** (MIT licence, codefloe.com/eswrg1243124srg/DriveLab): the speed limiter and cruise control (0.6.3's
  road table reader and controller, ported to Rust), the car map, the game's component registry and the wheel, engine and transmission offsets the mod reads through it, the car names, the pause flag, the lock-up / wheelspin classifier, and where a wheel's own grip can be lowered for one physics step (0.7.6), which hot tyres use (their research and data, reimplemented in Rust).

GPL-3.0-or-later (see LICENSE), like the work it builds on. Whoever passes the DLL on passes the source with it:
`make-release.ps1` puts it in the zip.

