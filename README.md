# Wheel + Gearbox 0.17.4 (Update 1)

Sim wheel support for GTA VI on jaxe (Xbox Series build 1.0.2.1): force feedback from the car's own tyres, a manual
gearbox (jackonick's Manual 6, built in) with paddles and a clutch pedal, 1:1 steering, and a gear / rpm / speed gauge.
Works with a wheel and pedals, or with a controller alone.

One DLL in jaxe's `mods` folder: no script extender, no patched jaxe.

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

- **Force feedback from the tyres.** The steering force comes from the game's own front tyres: it weighs up in a
  corner, goes light when the front washes out, pulls into the counter-steer in a slide, and goes light when a front
  wheel leaves the ground. Braking and body roll shape it; kerbs and landings kick through it. A front tyre locking
  under braking judders the rim, a driven front tyre spinning shudders it lighter. Forces fade out while the game
  is paused.
- **Settings per car.** The menu shows the car you are in by name; give it its own force and steering ratio and
  they come back whenever you drive that model.
- **Raw steering.** The game's own steering help is taken out: the car steers exactly as the wheel, no
  countersteering by itself.
- **Manual gearbox.** Paddles shift directly (no weapon wheel), the clutch pedal goes straight to the gearbox, and
  the mod knows your car's gearbox from the car itself, so parked cars nearby never confuse it.
- **1:1 steering and soft lock** (optional): the rim turns the front wheels by the car's own ratio, with a wall of
  force where its steering lock ends.
- **Steering lock from the car.** The mod measures how far the front wheels really turn on your first turn, so 1:1
  steering and the soft lock fit every car, drift builds included.
- **Gauge:** gear, manual / automatic, rpm, speed, rev lights (F2). Five 80s synth themes for the menu and gauge:
  Vice dusk, Outrun, Miami nights, Laser grid, Sunset strip.
- **On foot:** the pedals walk and the wheel turns you, if you like (Gearbox & display page).

## The menu (F5)

Opens over the left of the game. Arrows (or the wheel's hat) move and change, Enter (or A) switches, F5 closes. You can
tune while driving; changes save by themselves. The bar at the bottom shows the force being played (red = clipping).

- **Force feedback**: strength; **This car** (its own force and steering ratio); **Tyres** (tyres from the game, front tyre force, grip loss, prediction); **Body**
  (load from dive, weight from roll, suspension kicks); response curve, anti-deadzone, smoothing, rate limit; damper
  standing and at speed, centre spring; road and engine, bumps and knocks, lock-up and wheelspin.
- **Steering**: direct inputs, raw steering, wheel rotation, 1:1 steering and ratio, soft lock, sensitivity.
- **Controls**: set up everything or one part, invert an axis, reverse force direction, connected devices.
- **Gearbox & display**: paddles, start in manual, clutch bite point, controller buttons, menu theme, gauge, km/h,
  on foot.
- **Experiments**: insane reverse (the brake throws the car into reverse at any speed), and a research tool.

**If the steering feels too busy:** lower **Front tyre force** or **Grip loss** first, then **Prediction**; a little
**Smoothing** calms it further. **Strength** is the overall level.

## Hotkeys

| Key | What |
| --- | --- |
| F5 | menu (controller: View + Start) |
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
- **PlayStation pads** need jaxe's own SDL input and don't work alongside the wheel; Xbox pads do.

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
- **MrEikka and the jaxe contributors**: jaxe itself.
- The force feedback is inspired by ikt's Manual Transmission mod for GTA V (ideas only, no code).
- **DriveLab** (MIT licence, codefloe.com/eswrg1243124srg/DriveLab): the car map, the game's component registry and the wheel, engine and transmission offsets the mod reads through it, the car names, the pause flag and the lock-up / wheelspin classifier (their research and data, reimplemented in Rust).

GPL-3.0-or-later (see LICENSE), like the work it builds on. Whoever passes the DLL on passes the source with it:
`make-release.ps1` puts it in the zip.

