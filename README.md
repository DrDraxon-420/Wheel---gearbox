# Wheel + Gearbox 0.27.23

Sim wheel support for GTA VI on jaxe (Xbox Series build 1.0.2.1): force feedback from the car's own tyres, a manual
gearbox (jackonick's Manual 6, built in) with paddles and a clutch pedal, 1:1 steering, and a gear / rpm / speed gauge.
Works with a wheel and pedals, or with a controller alone.

One DLL in jaxe's `mods` folder: no script extender, no patched jaxe.

## Cockpit controls (0.27.22)

F5 → **Car buttons**: assign **Radio on / off**, **Radio previous station**, **Radio next station**, **Radio volume down**, **Radio volume up** and **Ignition button** just like the existing car buttons. Existing bindings remain in the profile. Fast station detents are queued; a station message is shown only when the game's readback confirms a change. The old Radio / car menu entry is still available.

**Radio volume:** uses the existing Enhanced Driving / Motion game media preference (0–10, 10% per press). Reads the actual current setting before each change and displays the percentage only after the value is read back. This is the in-game media slider (can affect other media as well as radio), not master or Windows volume. Exact supported image and writable page required; if unavailable no write is attempted. Works in both gearbox modes and independent of pending radio station changes.

**Ignition** defaults to **No** (stock game behavior). Set it to **Yes** and bind Ignition button to use manual ignition. A running engine is preserved when entering a vehicle. While manual ignition is active, a confirmed running engine sets the native `SET_VEHICLE_KEEP_ENGINE_ON_WHEN_ABANDONED` flag so it stays running on exit; stopping the engine clears the flag before shutdown. Disabling manual ignition clears the mod-owned flag in the current vehicle and when re-entering a previously flagged vehicle. The flag is not reset when a player leaves a running car and this mod does not restart unattended cars. Exact native identity checked at runtime. Start only while stationary with brake ≥20%, or clutch ≥65% when in manual; stationary shutdown needs no pedal. Wheel throttle/reverse and cruise requests are blocked when the verified engine state is off. Brake and accessory buttons remain available. Direct game natives are checked against the supported image; missing bindings are logged. This route does not suppress arbitrary input from another controller or another mod. Real engine persistence and audible volume still require in-game validation.

**Radio names:** the 22 exact station hashes from the previous in-game enumeration are now bundled inside the DLL, using the recovered station-label database (`src/radio-stations.ini`). No external file is required. Optional user mappings in `mods/wheel_gearbox/radio-names.ini`, `enhanced-radio-names.ini` in the same folder, or `mods/EnhancedMotion/enhanced-radio-names.ini` override built-in names. Unknown stations still display “Station NN”; actual hashes remain in the log.

**H-shifter clutch release (0.27.22):** the previous committed gear stays selected while the clutch is held and the lever moves through neutral or other gates. Torque remains disconnected. At the existing configured clutch release/bite threshold, the final shifter position is committed in one step. Example: 1 -> press clutch -> move through N -> select 2 -> release clutch = 1, 1, 1, 1, 2.

**Neutral:** with the pedal released, no held shifter button commits N immediately, including in clutch-required mode. If the clutch is held and the lever stays in N, N is committed at clutch release. In clutch-required mode a new gear otherwise requires a complete clutch cycle; in no-clutch-required mode a shift without the pedal still works. The HUD and `wg_effective_gear_v1` publish the same committed logical H gear on a verified gearbox update, never the transient internal ratio. An unavailable gear is N. The game's existing physical gear caps remain in place; a logical selection may differ from the physical ratio while the game restricts the available range. Existing Enhanced Motion encoding (UINT32_MAX N, 0 R) is unchanged. See SIMHUB-HANDOFF.md.

**Build:** run BUILD-TEST.cmd on Windows (Rust/Cargo installed). This checks the unit tests and calls make-release.ps1. The updated package contains source, not a precompiled DLL. In-game verification is still required.

## Quick start

1. Copy `wheel_gearbox.dll` into jaxe's `bin\mods\` folder. Use a stock jaxe (the gearbox is built in).
2. Start the game and get in a car.
3. **Wheel and pedals:** a message says the wheel was found. Press **F5** for the menu, go to **Controls** and pick
   **Set up everything**: it walks you through steering, pedals and paddles (Space skips a step).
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
  8 Nm base. Forces fade out while the game is paused. The previous model is still there (Force feedback model).
- **Settings per car.** The menu shows the car you are in by name; give it its own force, steering lock (50 to
  250% of stock, up to 77 degrees: more lock for drift cars) and steering ratio, and they come back whenever you
  drive that model.
- **Raw steering.** The game's own steering help is taken out: the car steers exactly as the wheel, no
  countersteering by itself.
- **The wheel presses the game's own controller.** Rim buttons, the D-pad, pedals and walking go into the game's
  controller inside the game (truekeys' pad writer), not through XInput, so every function works as on a pad and the
  loader does not matter; with no controller in the game they press the game's actions instead. Pick up a controller or press W and the wheel rests (no steering, no
  force); leave the controller for 1.5 s and turn the wheel or press a pedal, and it drives again. The **Car buttons** page
  puts horn, headlights, high beam, indicators, front windows and the radio /
  car menu on rim buttons of your choice. Pick one, press A, press the rim button; Left clears it. In a car
  that button does its car control; on foot it is its pad button again (A still jumps).
- **Manual gearbox.** Paddles shift directly (no weapon wheel), the clutch pedal goes straight to the gearbox, and
  the mod knows your car's gearbox from the car itself, so parked cars nearby never confuse it.
- **Speed limiter and cruise** (DriveLab's, Gearbox & cruise: Speed limit). The limit of the road you are on, the
  one traffic follows, read from the game's own road table. Limiter: your throttle stops pulling at the limit; it
  never presses gas for you. Cruise: use the gas, let go, and the car holds the limit; brake or handbrake cancels, gas
  again resumes. Cruise keeps about two seconds behind slower traffic, stops behind stopped cars and pulls away with
  them. Works with the wheel's pedals (direct inputs). It does not see red lights or people: be ready to brake.
- **H-shifter.** Controls page, "Set up H-shifter": put the shifter in each gear when asked (1st to 7th, then R;
  Space skips a gear you do not have), then press a button for the shift mode, or skip. In manual the shifter picks
  the gear. While the clutch is held the last committed gear is retained; the final position is committed at clutch release. With the pedal up, no gear is neutral, where the engine still revs and the car rolls. "H-shifter" on the Gearbox page: no clutch needed (pedal-free shifts also work), or clutch needed (a new gear needs a completed clutch cycle).
  The shift mode button cycles automatic, H-shifter, H-shifter with clutch. A gear the car does not have (7th in a
  6-speed) is neutral.
- **Steering range per vehicle** (ikt's soft-lock approach): a car turns to full lock over 630 degrees of rim (any car, whatever its lock), a bike over 180,
  a boat over 360, with a soft lock past it. Set your wheel itself wider (e.g. 900).
- **1:1 steering and soft lock** (optional): the rim turns the front wheels by the car's own ratio, with a wall of
  force where its steering lock ends.
- **Steering lock from the car.** The mod measures how far the front wheels really turn on your first turn, so 1:1
  steering and the soft lock fit every car, drift builds included.
- **Gauge:** four styles (full: gear, manual / automatic, rpm, speed, rev lights; compact; speed only; rev strip),
  anywhere on screen at any size, or off (F2). Five 80s synth themes for the menu and gauge:
  Vice dusk, Outrun, Miami nights, Laser grid, Sunset strip.
- **On foot:** the pedals walk and the wheel turns you, if you like (Display page).

## The menu (F5)

Opens over the left of the game. The pages run down a sidebar: up / down picks a page, right or A goes into it, left /
right change a setting, A switches; the mouse works too (click, drag a slider, wheel to move). F5 closes. No page
scrolls. You can tune while driving; changes save by themselves. The bar at the bottom shows the force being played
(red = clipping).

- **Force feedback**: on/off; **Strength** (wheelbase maximum torque, strength, tyre force); **This car** (its own
  force); **Feel** (road feel, weight transfer, damping, steering friction, surface, collisions, tyre scrub).
- **FFB tuning**: after ikt's FFB v3 settings: understeer fade, frame smoothing, wheel-load bands, damping cap and
  friction speeds.
- **Parked feel**: tyre scrub when parked or crawling.
- **Steering**: direct inputs, raw steering, brake via pad, wheel rotation, steering mode (range per vehicle, fixed
  ratio or full rim), soft lock, the ranges (car, bike, boat). Settings the mode does not use are dimmed.
- **Ratio & this car**: the fixed ratio, sensitivity, and this car's own range, lock and ratio.
- **Controls**: set up everything or one part (steering, pedals, paddles, rim buttons, wheel hotkeys, H-shifter),
  invert an axis, reverse force direction.
- **Devices**: what is connected.
- **Gearbox & cruise**: paddles, start in manual, H-shifter, clutch bite point, controller buttons, speed limit and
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
| F5 | menu (controller: View + Start); Backspace or a controller's B goes back |
| F3 | manual / automatic gearbox |
| F2 | gauge on / off |
| F7 | direct inputs on / off |
| F4 | restart force feedback (if the wheel went limp after alt-tab) |

## Good to know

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
- **MrEikka and the jaxe contributors**: jaxe itself.
- **ikt**: the force feedback model. Our force feedback is a fresh GTA VI implementation of the FFB v3 formula and
  research from his Manual Transmission mod for GTA V, based on his published notes, his settings' descriptions and
  defaults, and telemetry from his mod. None of his code is used; the model's design is his work. If you drive GTA V
  with a wheel, use his mod.
- **MirachWhale**: the H-shifter setup (teach each gear, no gear = neutral, a shift mode button), from how their own
  mod does it, and testing on a Logitech RS50.
- **DriveLab** (MIT licence, codefloe.com/eswrg1243124srg/DriveLab): the speed limiter and cruise control (0.6.3's
  road table reader and controller, ported to Rust), the car map, the game's component registry and the wheel, engine and transmission offsets the mod reads through it, the car names, the pause flag and the lock-up / wheelspin classifier (their research and data, reimplemented in Rust).

GPL-3.0-or-later (see LICENSE), like the work it builds on. Whoever passes the DLL on passes the source with it:
`make-release.ps1` puts it in the zip.

