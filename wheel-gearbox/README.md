# Wheel + Gearbox 0.13.5

Force feedback for sim wheels, a manual gearbox (jackonick's Manual 6, built in) and a speed / rpm / gear gauge for
GTA VI (Xbox Series build 1.0.2.1) on jaxe. Works with a wheel and pedals, or with a controller alone.

One DLL in jaxe's `mods` folder. No script extender, no patched jaxe: it finds the game in memory itself, so a jaxe
update does not break it; only a different game build would.

(Before 0.9.0 this mod was called vise-wheel. See "Coming from vise-wheel" below. Version history: CHANGELOG.md.)

## Quick start

1. Copy `wheel_gearbox.dll` into jaxe's `bin\mods\` folder. Use a stock jaxe (the Manual 6 gearbox is built in).
2. Start the game and get in a car.
3. **Wheel and pedals:** a message says the wheel was found. Open the menu with **F5** (or hold View and press
   Start on a controller), go to **Controls** and pick **Set up everything**: it walks you through steering, pedals
   and paddles. Then set **Wheel rotation** on the Steering page to what your wheel's own software uses (Moza Pit
   House, G HUB, Fanalab...). If the wheel pushes away from centre instead of toward it, turn on **Reverse force
   direction**.
4. **Controller or keyboard only:** nothing to set up. The gearbox, gauge and menu just work (see "Controller only").
5. **Manual gearbox:** F3 switches manual and automatic. Paddles (or B/X on a controller) shift.

Everything the mod does is written to `bin\mods\wheel_gearbox\wheel-gearbox.log`.

## For testers

Thanks for trying it. After 15 minutes or so of driving, send the log (`bin\mods\wheel_gearbox\wheel-gearbox.log`)
with a line or two on:

- your wheel, pedals and shifter (or controller / keyboard only), and your frame rate;
- did setup find everything without help;
- does the force feedback push the right way, and is the strength sensible out of the box;
- anything in the menu that was confusing, or that you never touched;
- anything that felt wrong while driving (steering, gearbox, gauge).

The log's `health` line every 30 seconds says whether each part works, so it helps even when nothing went wrong.

## Install (jaxe)

1. Build: `cargo build --release`, then copy `target\release\wheel_gearbox.dll` to `bin\mods\wheel_gearbox.dll`
   (or run `make-release.ps1`, which also makes the zip to share).
2. First start creates `bin\mods\wheel_gearbox\` (the mod's folder: its log `wheel-gearbox.log`, a private SDL3 copy,
   and the profile `wheel-gearbox-profile.json`).
3. With a wheel: set it up in the menu (Controls, Set up everything); the profile is saved in that folder. With a
   controller only: nothing to set up; the menu's settings are saved there when you change one.
4. **Use a stock jaxe** (no Manual 6 patch): the gearbox is built in now. With the patched jaxe the built-in gearbox
   sees the game's code already changed, stays off, and says so in the log.
5. Leave jaxe's `SDL3.dll` where it is (its updates put it back anyway). The mod keeps jaxe reading pads through
   XInput, which the wheel-as-pad and controller shifting need: before the game starts it points `JAXE_SDL_PATH` at
   a folder without SDL3, so jaxe falls back to XInput (log: "asked jaxe to read pads through XInput"). For its own
   use (wheel, pedals, force feedback) the mod copies jaxe's `SDL3.dll` into `mods\wheel_gearbox\wheel-gearbox-SDL3.dll`
   whenever jaxe's version changes, and keeps using the copy it has if jaxe's is gone. Don't put an `SDL3.dll` loose
   in `mods`: jaxe loads every DLL there as a mod. Xbox pads keep working; PlayStation pads need jaxe's SDL, so they
   don't. If you set `JAXE_SDL_PATH` yourself, the mod leaves it alone.

## Coming from vise-wheel

Delete `bin\mods\vise_wheel.dll` (while it is there the new DLL stays off and says so on screen, so the game is
not hooked twice). Your profile is copied over by itself the first time: from `mods\vise_wheel\`, beside the DLL or
the old `plugins` folder, into `mods\wheel_gearbox\wheel-gearbox-profile.json`. Then the old `mods\vise_wheel\`
folder can go too.

## Controller only

Everything but force feedback and the wheel itself works with a controller:

- **Manual gearbox**: B taps shift up, X down (held past a moment, the game gets the button back), LB held is the
  clutch, B and X together switch manual and automatic. All three are set in the menu (Gearbox page).
- **Gauge**: gear, M/A, rpm, speed, rev lights.
- **Menu**: hold View and press Start to open and close it (F5 too). D-pad moves and changes, A switches, B closes.
  While it is open the D-pad and buttons drive the menu only; the sticks and triggers still drive the car.

## How it works

- **Finding the game**: walks memory for the game's PE header (build stamp and size), then checks each native's
  address against the code there (its embedded id). Anything that does not check out stays off and is logged.
- **Frame tick**: a hook on the game's own `PLAYER_PED_ID` (called by its scripts every frame), the way jaxe's
  co-op does it. Hooks are written with the game's threads paused, only when none is inside the bytes being changed.
  Cost per tick is logged every 30 s (`cost:`).
- **Gearbox**: Manual 6's gearbox, built in. Paddles shift directly (no pad buttons, no weapon wheel); both paddles
  together switch manual/automatic; the clutch pedal goes straight to the gearbox. A controller works as with Manual 6
  (B/X taps shift, LB holds the clutch, B+X switches) when pads go through XInput.
- **Wheel as a pad**: XInput's `XInputGetState` import of the program is pointed at the mod (an import-table pointer,
  nothing in Windows is patched). All pads are joined into the first slot with the wheel's pad added.
- **Overlay**: a small click-through window over the game's corner (GTA VI has no script drawing): gear and M/A,
  rpm, speed. F2 toggles it; if it ever costs frames, turn it off.

## Hotkeys (game window focused; set in the profile, "none" turns one off)

| Key | What |
| --- | --- |
| F7 | direct inputs on / off |
| F3 | manual / automatic gearbox |
| F2 | speed / rpm / gear readout |
| F4 | restart force feedback (if the wheel went limp after a menu or alt-tab) |
| F5 | tuning menu (a controller: View + Start) |

## On foot

With no walk axes mapped: the throttle pedal walks forward, brake or clutch walks back, the wheel moves left and right
(`foot_pedals_walk`, `foot_wheel_turns`). The hat is the D-pad. `buttons_foot` in the profile gives the rim buttons
other jobs on foot (same format as `buttons`; empty = the same as in the car). In a car, any rim button can be LB,
RB and so on (hold LB for the radio, for example); with manual on, the gearbox owns the paddles only.

## Tuning menu (F5)

Opens over the left of the game, scaled to the game's resolution: page tabs at the top (left / right on the tabs turn
pages), sliders and switches per row, and a line under the rows saying what the selected one does. The wheel's hat
moves and changes values (held: repeats), the button bound to A switches, Start or Back (or F5) closes; arrows and
Enter work too. While it is open the wheel's buttons do not reach
the game, but driving goes on, so you can tune on the move. A bar at the bottom shows the force being played now
(red = at full scale, clipping). Changes apply at once and are saved a moment after the last one.

- **Force feedback**: on/off, strength, front tyre force, grip loss, prediction, response curve (linear / gamma / boosted) and
  its amount, anti-deadzone, damper standing and at speed, centre spring, road and engine, bumps and knocks,
  smoothing (raw by default), rate limit (off by default), reverse direction.
- **Steering**: direct inputs, wheel rotation (set it to what your wheel's software uses), 1:1 steering, steering ratio, soft lock,
  the lock to use when the car's is unknown, sensitivity, brake via pad only.
- **Experiments**: insane reverse (the brake pedal is a negative throttle at any speed: left-foot braking at speed
  throws the car into reverse), and the car telemetry hunter. Raw steering replaced the steering-assist hunter (0.12);
  the log still measures the assist (`assist gap`) every 30 s of sliding.
- **Gearbox and display**: paddles shift directly, start in manual, clutch bite point, gauge, km/h, walking with the
  pedals and turning with the wheel on foot.

### Raw steering (0.10.0, Steering page, on by default)

0.9.4's hunt showed what the "assist" was: every frame the game writes its own steering for the player's car into
the car's requested inputs, through the same function the mod's steering goes through (game+0x5299ca0), and that
value (countersteering on its own while you slide) won about half the time. The mod now hooks that function: when
the game itself writes steering into your car while the wheel drives it directly, its value is set to zero (0.10.0
wrote the wheel's value there, and since the game adds its steering sources together the car steered twice as far as
the wheel). Every other car and every other input pass untouched. The log's `assist gap` line counts the replacements;
the gap itself should drop to about 0.

### Steering lock

The mod reads each car's steering lock (for 1:1 steering's ratio and the soft lock) and never changes it. The lock
changer of 0.11.0 to 0.13.3 is gone (0.13.4): drift cars ignored it, as they ignore other tools' lock changes.

### Raw steering diagnostics (0.11.0)

The `assist gap` line now also counts how often the game wrote steering, how often the mod did, and how many of the
game's writes came in a frame the mod's missed. 0.11.0's "fill missed frames" (the wheel's value in those
frames) tripled the gap, so the mod's value carries over between the game's writes; it is gone again. 0.11.1 logs a
`flicker check` line instead: how often the wheel's own reading jumped (a sensor or USB glitch) and how often the
car steered well away from the wheel while not sliding.

### Gauge (0.11.0)

Gearbox & display: gauge position (bottom right, bottom centre, bottom left, top right, top left) and size.

### Controls page (0.10.0)

- **Set up**: everything, steering, pedals, paddles or rim buttons, in the game (what `wheel-setup.exe` does). The
  menu closes and the banner at the top says what to do; each step watches every connected device, so a new pedal box
  is found without editing anything. Space skips a step, F5 stops (nothing saved). When it is done the bindings are
  saved to the profile. `wheel-setup.exe` is now only needed to look at raw device readings (`monitor`).
- **Directions**: invert steering, throttle, brake, clutch, handbrake (for a control that reads backwards).
- **Connected devices**: what the mod sees right now.

The menu has section titles on every page and scrolls when a page is longer than the screen.

### 1:1 steering

With 1:1 on, the rim turns the front wheels by the steering ratio instead of full rim = full lock: the car's own
steering lock (read from its handling data, else "lock if unknown") times the ratio is where the soft lock sits. A
40 degree car at ratio 9 locks at 360 degrees each way (720 lock to lock). Set "Wheel rotation" to Pit House's value.
The log says what lock each car has (`handling: steering lock ...`), or what it found instead.

## The telemetry hunter (Experiments: "Hunt car telemetry")

Looks for the car's own state that force feedback could use (suspension, wheel loads, tyre slip, temperatures:
GTA VI's handling has tyre temperatures and suspension damping, so the game simulates them). The steering native
reads steering from a table of keyed values the car keeps; this hunt copies that table, the component holding it and
the vehicle object at four moments (parked, cruising straight, cornering, sliding: the top of the screen says which
next) and logs every value that differs between them (`telemetry:` lines). Send that log. Nothing is changed.

## Braking and reverse

Rolling faster than about 5 km/h, the brake pedal is the brake and the throttle the throttle, both at once if you
left-foot brake; the car never drops into reverse. Standing still, holding the brake backs up (the game's own way).
In manual too: stop, hold the brake, and after a moment the gearbox drops to first so the game can take reverse.

## Gearbox lock

Once the gearbox has picked your car and kept it for 1.5 s while the game says you drive, it is locked to that car:
no other car can become "yours" until the game says you left it or sit in another (log: `gearbox: locked` and
`gearbox: unlocked (reason)`). The lock also checks a fingerprint of the gearbox (gear count, ratios, handling).
With the pedal up, every parked car agrees with it, so a released pedal alone never picks a car while others are
about: touch the gas and only yours follows. And if the locked gearbox's throttle stays shut for about a second under
a half-pressed pedal, it is another car's: the log says `gearbox: unlocked (its throttle does not follow your pedal
...)` and yours is found again (0.13.5).

## USB dropouts

When a device disconnects and comes back, its axes are ignored until they move: a returning pedal box cannot leave a
phantom brake or handbrake on. The overlay says when a device disconnects.

## Force feedback

Front-tyre model (like IKT's GTA V mod): the wheel pulls toward where the front axle is really travelling, gets light
past the front tyres' grip, a light damper, road and bump vibration, engine vibration from the gearbox's rpm.

Response (0.8.0): the game reports the car's motion about 30 times a second, so the force used to step at that rate
and trail the car by a reading. **Prediction** (100% by default) carries the force along its trend between readings
and one reading ahead. The constant force now goes to the wheel up to 125 times a second (was 60). The damper no
longer grows with the strength, and its defaults are 15% standing and off at speed (it is what makes a wheel feel
slow). If the wheel still feels slow, check Pit House: its own damping, friction, inertia and "maximum wheel speed"
act on top of the game's forces.
Strengths in the profile: `ffb_strength` (50), `ffb_cornering`, `ffb_slide`, `ffb_centering`, `ffb_damper`, `ffb_road`
(100 each), `ffb_flip` if it pushes the wrong way. Needs Pit House running with force feedback on.

### Load transfer (0.9.3)

GTA VI's cars move a lot on their suspension, like GTA IV's: the nose dives under braking, squats under throttle, and
the body rolls in corners. The mod reads the body's pitch and roll from the car's own orientation (the log's
`motion:` lines show them) and takes the slow part out (the road's slope, the car's stance), leaving the suspension
working. Three sliders on the Force feedback page:

- **Load from dive** (100%): the nose diving loads the front tyres, so the wheel gets heavier on the brakes and
  lighter on the throttle (about 2 degrees of dive = full effect, up to +50% / -50% at 100%).
- **Weight from roll** (50%): body roll adds weight as a corner loads up (3 degrees = full, +40% at 100%).
- **Suspension** (50%): the suspension's quick movements (bumps, kerbs, landings) as short kicks through the wheel.

## Profile settings added in 0.5.0

`foot_pedals_walk`, `foot_wheel_turns`, `buttons_foot`, `paddles_direct`, `start_manual`, `overlay`, `speed_kmh`,
`key_overlay`. `key_mode` (car/foot by hand) is off by default now: the game says when you drive.

## Map devices outside the game

The in-game setup is the usual way. For checking hardware outside the game: `wheel-setup.exe setup` (beside an
SDL3.dll) writes `wheel-gearbox-profile.json`; `wheel-setup monitor` shows every axis and button; `wheel-setup ffb`
plays test forces.

## Credits and license

- **jackonick**: Manual 6, the manual gearbox this mod has built in.
- **VIctory**: the hooks the gearbox started from.
- **jaxe-coop**: the way the mod calls the game's natives.
- **MrEikka and the jaxe contributors**: jaxe itself.
- The force feedback is inspired by ikt's Manual Transmission mod for GTA V (ideas only, no code).

GPL-3.0-or-later (see LICENSE), like the work it builds on. Whoever passes the DLL on passes the source with it:
`make-release.ps1` puts it in the zip.
