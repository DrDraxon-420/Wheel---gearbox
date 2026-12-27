# Wheel + Gearbox: notes for developers

How the mod works inside, and what was found on the way. Players do not need any of this (see README.md).
Version history: CHANGELOG.md.

## Hooks beside other mods

- A hook that only reads (the frame update on `PLAYER_PED_ID`, the camera's auto-center call, `XInputGetState`) goes
  in front of another mod's hook and hands every call on to it (`hook::prepare_entry_chained`, `camera::prepare`,
  the import's current value in `xinput`).
- A hook that changes something (raw steering, the gearbox, the action rows, the pad writer) needs the game's own
  bytes and stands down otherwise. `hook::culprit` names the module a jump or call there leads into, or says it is
  not sure; that goes in the log.
- Data writes (handling, volume) read first, check the build, read back.

## Finding the game

The mod walks memory for the game's PE header (build stamp and size), then checks each native's address against the
code there (its embedded id). Anything that does not check out stays off and is logged. Every place it reads or
hooks is checked by its bytes first, so a different game build turns parts off instead of crashing.

- **Frame tick**: a hook on the game's own `PLAYER_PED_ID` (called by its scripts every frame), the way jaxe's co-op
  does it. Hooks are written with the game's threads paused, only when none is inside the bytes being changed. Cost
  per tick is logged every 30 s (`cost:`).
- **The player's car**: the game's own functions, the way `GET_VEHICLE_STEERING_ANGLE` does it: the vehicle handle to
  its object (game+0xd35050), the object's id at +0x9c to its keyed-value component (game+0x4ec2d10).
- **Wheel as a pad**: the program's `XInputGetState` import points at the mod (an import-table pointer; nothing in
  Windows is patched). All pads are joined into the first slot with the wheel's pad added.
- **Overlay**: a small click-through window over the game's corner (GTA VI has no script drawing).

## The car map (DriveLab's research)

The game keeps each car's parts in a component registry, looked up by the car's handle (the u32 at the vehicle
object's +0x9c). The lookup code is at game+0x50572a0 on jaxe, exactly where DriveLab found it in the "b99f876b"
image; the mod finds it by its bytes and reads the table width, mapping and arrays through its RIP-relative
instructions (+0x14, +0x1b, +0x31). Every read checks the part's owner (+0x8, low 4 bits clear) against the car.

| Slot | Part | Size | What the mod reads |
| --- | --- | --- | --- |
| 16 | transmission | 0x108 | the gearbox the game updates is the part +0x10; gear +0xd4, gear count +0xe4 |
| 18 | dynamics | 0x218 | engine at +0xf0: speed +0x34 (rad/s), redline +0x70, idle +0x74 |
| 50 | wheels | 0x400 | count +0x94, list +0x98 (front-left, front-right, rear-left, rear-right) |

Per wheel object: +0x8 drive share, +0x14 spin (rad/s), +0xa0 contact count (0 = in the air), +0xb60 sideways slip
(sideways over forward speed), +0xb64 forward slip, +0xb90/+0xb94 the contact patch's sideways and forward speed
(m/s), +0x1160 the car, +0x1188 the wheel itself, +0x1198 flags (0x10 driven), +0x1290 radius (m), +0x12bc steering
angle (radians, positive LEFT; the inner wheel turns more), mount position about +0x990 (x) and +0x994 (y).

Also from DriveLab (0.17.1): the car's model is the u32 at (vehicle object +0x20) + 0x68, a Jenkins one-at-a-time
hash of the lower-case model name (`src/cars.rs` names 181 of them from DriveLab's spec files); the per-car settings
are kept under it. The pause flag is the byte the code at game+0x4f7b6a0 tests (`cmp byte [rip+x], 0; setne al;
ret`), used only if those bytes are there. Lock-up and wheelspin follow DriveLab's wheel classifier: the forward slip
along the direction of travel, checked against the wheel's own speeds, braking only with the brake pedal down,
spinning only on a driven wheel, confirmed after two readings and 80 ms; only the two fronts reach the rim.

Not taken from DriveLab: its retuning (it rewrites gear ratios and the torque curve to real-world figures), which
changes how cars perform rather than how they feel, and writes to parts the game can move.

Checks in the log once per car, then every 5 minutes: each wheel's contact patch speed against the car's speed (1.00
when the map is right). Suspension travel is not found yet: Experiments > "Map the wheel objects" logs candidates
(+0xa8c, +0x2c0, +0x140 and +0x80 to +0x88 so far).

## Handling modules (read from the Nova GTA VI menu's binary, 2026-12-15; facts only, no code taken)

Registry slot 23 (0x17) is a per-car module set: +0x20 module count, +0x28 module pointers, +0x30 group count, +0x38
groups of 0x90 bytes (16 control bytes, then 16 entries of u32 key hash and u32 module index; a control byte >= 0 is
an entry in use). Modules by key:

| Key | Module | Field |
| --- | --- | --- |
| 0xedf48412 | drive handling | +0x08 steering lock (radians), +0xb4 brake force, +0xcc handbrake force, +0x108 low-speed traction loss |
| 0xb4e0f8b0 | body | +0x08 mass (kg) |

Each wheel object's +0x1170 points at the drive handling it reads (its brakes come from there). Nova's steering lock
slider multiplies the stock lock by 0.5 to 2.5, refuses a stock value outside 0.10..1.5 rad, caps the result at
0.15..1.35 rad (9 to 77 degrees), and leaves a module shared with other cars alone. 0.18.0 reads and changes the lock this way (`native/handling.rs`): registry slot 23, the module set's owner checked
(+0x8, low 4 bits clear, as Nova checks it), the module found by key afresh before every write, the sharing check over
every car's slot-23 part in the registry. Its hydraulics write strut
objects: +0x30, +0x3c (ride height offset), +0x48 floats, +0x94 flags (bit 0 set after a change); how it reaches the
struts was not traced.

## Force feedback

Front-tyre model (like ikt's GTA V mod): the wheel pulls toward where the front tyres are really going and gets light
past their grip. Since 0.16.2 the front tyres' slip comes from the game's own wheel objects (both fronts averaged,
only those on the ground), after 200 checks in corners against the slip worked out from the car's movement (which
also settles the game's sign); a front wheel off the ground takes half the grip away. Load transfer shapes the force
(the nose diving loads the front, body roll adds weight), suspension kicks ride in the room the rack leaves.

The game reports the car's motion about 30 times a second; **Prediction** carries the force along its trend between
readings and one reading ahead, and the force goes to the wheel up to 125 times a second.

## Raw steering

Every frame the game writes its own steering for the player's car into the car's requested inputs, through the same
function the mod's steering goes through (game+0x5299ca0); that value (countersteering on its own while you slide)
won about half the time. The mod hooks the function: the game's own steering for your car is zeroed while the wheel
drives it directly, and the wheel's value rides in one write per frame (learnt by return address). The log's `assist
gap` line counts it; `flicker check` counts glitches.

## Gradual clutch

0.41.0, off by default (`clutch_bite` 0). `clutch.rs` turns the pedal into "pressed" (for shifting and no drive at all) and a share 0..1;
`native/gearbox.rs` (`hold_back`, `give_back`) writes it after the gearbox update: drive state +0x50 = 4 and the share at +0x58, only when the
game's own state gives torque (0; 1 or 2 without the byte at +0x6c; 4, multiplied by its own share). The game's own state and share are
put back at the entry of the next update. "Pressed" starts at the end of the bite, so the H-shifter's new gear is in at a share under
0.05. Not known: what the revs do in state 4 (in state 1 the game ties them to the wheels within 0.1 s, see the shelved clutch kick). The
log line "gradual clutch: released through the bite" has revs and speed before and after. No stalling, on purpose.

## Force safety

`guard.rs`, 0.39.0, off by default; runs last on the constant force and the vibration, before the direction test and the driver. Ease in:
0.5 s or more without a live reading, then 1 s. Cut, three rules: (1) 60 degrees past the soft lock, still moving out and at least 10%
faster than it went in: a wall that works slows the rim, a reversed one pulls it (a light rim let go in a drift goes 60 degrees in too,
at 1500 degrees a second, but slower all the way); (2) not sliding, over 3 m/s: a run of 150 degrees, the last 100 under one steady push
against it, into the end of the steering at 800 degrees a second or more and still getting faster; (3) not sliding: a run of 150
degrees pushed outward by the force itself, past 180 degrees. Sliding (rear tyres past 0.12 rad, or the car 12% sideways, or in the
air) counts for one second more. The tests are a rim with weight on six kinds of base and rim, hands of 3 to 10 Nm.

## Steering at the last step

`native/last_step.rs`, 0.38.0; since 0.42.0 always on with Raw steering, no switch (he: "it felt better"). game+0x5135ca0 (first bytes `41 57 41 56 41 55 41 54`) turns a car's steering into front
wheel angles: rcx = the car's wheel part (slot 50, owner at +8), xmm1 = steering (-1..1, left positive), xmm3 = what the game's steering
help adds, fifth argument = who steers (0 nobody, 1 and 2 a driver, 3 the game sets the angle). It runs for every car, several times
a frame. The hook only touches the player's car, only in 1 and
2, only with a value under 100 ms old, and sets xmm1 to the wheel and xmm3 to 0. The device thread writes the value itself. Raw
steering keeps running underneath and takes over when this stands aside. After it the game still limits how fast road wheels turn (10
rad/s) and gives each its own angle. Auto-drive: the words at +0x9c and +0xa8 in the input part go from not 0 to 0.

## Steering lock

The stock lock comes from the car's drive handling (0.18.0, see Handling modules), and is measured on the car itself
(0.17.2): each front wheel object's steering angle (+0x12bc) over the steering the game was
given, with the wheel held still (both fronts averaged, which evens out Ackermann; the median of 15 readings, below
90 km/h). Remembered per model for the session. Until the first turn measures it, the handling data's lock is used,
else 40 degrees. Used for 1:1 steering's ratio, the soft lock and the force feedback; never changed (drift cars keep
their own lock whatever is written; the changer of 0.11 to 0.13.3 is gone).

## Things that were tried and dropped

- The telemetry hunter (0.8 to 0.16.2), the wheel hunt and memory scans (0.14 to 0.15): found a summary of the
  wheels (0x70 records, labelled by axle and side) but no lasting route to them; DriveLab's registry replaced it all.
- Finding the player's gearbox by its throttle following the pedal (up to 0.16.0): it could pick a neighbour's car.
  It stays only as a fallback if the car map's gearbox is never updated by the game.
- Auto clutch, manual reverse on brake, the steering lock changer: removed in 0.13.

## Coming from vise-wheel (before 0.9.0)

Delete `bin\mods\vise_wheel.dll` (while it is there the new DLL stays off and says so). The old profile is copied
over by itself the first time.


## IKT's force feedback (concepts only, from his readme, release notes and menu text; no code)

Manual Transmission 5.9.x has two models: the "legacy" one (5.5 to 5.8: the steered wheels' slip angle against the car's
optimal slip angle, fTractionCurveLateral, through a response curve, with normalisation for GTA's high slip values) and
"V3" ("uses GTA's native tyre forces"). V3, as its menu describes it, works in newton-metres at the rim:

- rack: the steered wheels' own lateral force (the game's), as self-aligning torque; past the grip peak a fade down to
  a minimum ("understeer fade end", "steering force kept after the front tyres exceed the fade end");
- wheel load: the two fronts' normal load, left against right, split into low, mid and high frequency bands;
- suspension: compression velocity, averaged over a set time, clamped;
- tyre scrub when standing or slow (fades out with speed), mechanical steering resistance, and viscous rack damping
  (Nm per degree a second of rim speed, capped), calibrated to the wheelbase's maximum torque;
- surface texture per material, collisions from acceleration and jerk thresholds, an optional LUT.

### His telemetry (GTA V Enhanced, MT 5.9.1 V3, defaults, wheelbase 4 Nm; a 236 s drive, Dec 2026)

Measured from the CSV, not read from code:

- lateral_acceleration = Σ over steered wheels (projected Fy × lock-up factor × understeer factor) / mass, exactly.
- steering output = 666.67 × that (full 10000 at 15 m/s²); Nm = output × 4 / 10000.
- Understeer factor per axle (both fronts the same): 1 up to the peak, 0.25 by 1.5 × peak (fade end 1.5).
- Normal load: signed = right − left (N); bands 1 Hz / 10 Hz, strengths 0.5 / 1 / 0; component = blended N × 10000 /
  (mass × 15); it goes with the rack in corners (correlation +0.56).
- Viscous: −0.005 Nm per °/s, capped 0.1 Nm. Rack resistance 0.2 Nm against rim motion, smoothstep ~8 → 60 °/s,
  active almost always. Scrub up to ~1.1 Nm below ~3.2 m/s. Suspension force off (0); smoothing 0.1 s.
- Output = plain sum of the parts, clipped. Typical rack 0.5 / 1.7 / 2.9 Nm (median / p90 / p99) on 4 Nm.
- Game readings every ~27 ms (37 fps) in that drive.

### His settings_wheel.ini (MT 5.9.1, [FORCE_FEEDBACK_V3], defaults apart from the 4 Nm wheelbase)

SATAmpMult 1, LateralAccelerationAtFullFFB 15, WheelbaseMaximumTorqueNm 4, LooseSurfaceSATStrength 1,
LooseSurfaceUndersteerFadeEnd 2.25, UndersteerFadeEnd 1.5, UndersteerMinimumStrength 0.25, Suspension 0 (limit 10000,
smoothing 0.1 s), NormalLoad 0.5 / 1 Hz / 1 / 10 Hz / 0, TyreScrub on: 0.5 Nm/deg, breakaway 1 Nm, relaxation 0.25 m,
full below 0.1 m/s, zero at 2 m/s; RackResistance on: 0.2 Nm, dead zone 0.05 Nm, 5 to 60 deg/s; viscous 0.005 Nm per
deg/s capped 0.1 Nm; collision ×1, acceleration 75 m/s², jerk log 3.3 to 5.3, limit 10000, 0.1 s; SurfaceMult 1.

## Next build (after Update 2, 0.21.0): to do

- **Cleaner menu**, understandable at a glance: a short Force feedback page (on/off, model, reverse, wheelbase torque,
  strength, full-force acceleration, this car, and four quick sliders: road feel, damping, surface, collision); the
  detail on its own "FFB tuning" page; only the chosen model's settings shown; a one-line summary at the top
  ("V3 · 3.9 Nm · 15 m/s²"); Steering page hides what does not apply (sensitivity and ranges under 1:1).
- **Steering range:** car default 630 degrees (the user found 540-720 the sweet spot; 900 too much range, the game
  wants quicker input). A per-car range override under "This car". The range mode already maps any car's lock to
  the set rim range (no per-car tuning needed); 1:1 is the per-car alternative.
- **Surface feel:** find the road material under each tyre. Lead: the game's tyre data must reach the surface for its
  grip (the SDK's `_0xA95E2621` material has friction +0x50, rolling friction +0x60, a tyre profile +0x1C), so the
  wheel object or its tyre data likely points at the current material. Then ikt-style per-surface texture and his
  loose-surface settings (strength 1.0, fade end 2.25).
- Watch: the centre check still counts 3-5 swings a second at speed (not felt on the R3; check on stronger bases).
- **Liveliness at speed (Comet S2):** first ask the user to restore damping cap 0.10 and rack friction 0.20 (they had
  0.05 / 0.05 in the 0.21.0 log). If still lively: optional "damping at speed" (more viscous damping above a set
  speed), our own addition, off by default. ikt's V3 has no speed term; his V2 damper went the other way (max standing,
  min at speed). The Comet's tyre curve peaks at ~5.5 deg against the Elegy's ~16.5: its rack builds ~3x faster.
- **Log gap:** the "force feedback settings" line only prints for the previous model; log the V3 settings too.

## 0.21.2 done
- Delay fill (game cornering stiffness × front load × steering since the last game reading, near centre) and scrub
  damping while parked. Check in the next log: "delay fill: ... the fill helps" and the centre swings per second.
- Still open: Set centre button + centre-rest log line; damping 0.010 / cap 0.20 defaults (user's call);
  surface material; optional damping at speed.

## 0.22.0 H-shifter
- Neutral = drive state 3 (same as the clutch held); gear = both limits on the gear; R = both on +0xe4's index.
- To check in a tester's log: reverse with the throttle (the game may want the brake to back up), launching from
  neutral into 1st, the "H" lines matching the shifter.
- MirachWhale's RS50 settings (profile v13): 8 Nm, strength 40%, reverse force on, damping 0.008 up to 0.40,
  friction 0.40, scrub 20%, surface/collision 100%, 1:1 at 9:1, car range 1080. More damping and friction and less
  scrub is what calmed their light rim: supports 0.21.2's scrub damping and the damping-defaults question.

## 0.22.1
- Frame smoothing 20 ms on rack + load only. Delay fill and the cornering-stiffness reader removed (no gain in any
  window across two logs). Profile v15: v3_suspension → 0.
- User's R3 log (25-28 readings/s, oldest 186 ms): damping 0.010/0.20 sat at its cap (avg 0.15-0.19) and felt stiff;
  back to ikt's 0.005/0.10. Centre swings 2.9-4.6/s unchanged by damping, fill, high band: watch with smoothing.
- Possible later if hitches still bite: a hitch guard (ease toward 0 when the reading is > ~2 frames old; stale is
  600 ms now).

## Ideas (user, Dec 18): not started
- Cruise control / speed limiter: DriveLab has the game's speed limit per road; we already write throttle directly,
  so holding a set speed is our own throttle. Speed limiter per road from DriveLab's table.
- Auto drive: ikt / trainers have one; the game has one for its cinematic camera. Look for a way to start it without
  the cinematic camera.
- truekeys actions: in main since 0.27.0. The wheel's Pad (mapper::build_pad) goes through crate::actions::from_pad
  (truekeys.ini [groups] per pad input) into native::actions (row-read + pressed-bit redirects). XInput VPAD removed.
  WATCH actions (VEH_ACCELERATE/BRAKE/MOVE_LR/HANDBRAKE, MOVE_LR/UD) are always published as pass-through slots: their
  original row value > 0.2 = a real controller/keyboard (handover in input.rs).
- FFB at speed (user's R3, Comet/Elegy highway): force arrives late then steep. Next: log the lag between steering and
  rack (cross-correlation, ms) per car/speed before changing the model.

## 0.23.0 limiter / cruise (DriveLab 0.6.3)
- Road store: code at 0x2F59D6 (`48 8b 15 e3 2e 6f 0a 48 8b 8c ca 30 0c 00 00`), store = [rip]; region ptr at
  store+0xC30+region*8; header 0x1A: nodes u64 @0, count u16 @8, links u64 @16, count u16 @24. Node 0x34: xyz, flags
  @0xC (bit 17 = fixed 70 mph), ends 2xu32 @0x18, limit f16 @0x24 (m/s). Link 16: from region, a, to region, b (u16).
  Grid 60x80 of 512 m: col = floor(x/512)+30, row = floor(y/512)+40.
- Car pose: entity +0x70 xyz + i16 cells (32 m) at +0x7C/+0x7E; forward xy at +0x50; type byte +0x30 == 2.
- Next: lead following (research/drivelab-0.6.3/lead_vehicle.py: vehicle table descriptor rip(0x50BB785,7,3),
  archetype 0x40000, physical slot field +0x66, record+0x80 velocity, model+0x30 box), GearChooser (lowest gear while
  cruising), AutodriveWatch (component +0x10B0 target speed).

## Ideas after 0.23.1
- DriveLab 0.6.3 also has: traffic speed (NPC road limits 1.00-2.00x: hooks 0x82BFE0 limit range etc., see the
  speedscale notes), autodrive speed (the game's own autodrive, incl. cinematic camera), its own "Autodriver"
  autopilot (Dev Mode), no traffic, vehicle spawn, drift assist / traction control (controller triggers), less-lethal.
- Cruise: distance keeping (lead_vehicle.py), tall gear (GearChooser), a speed-limit sign on the gauge.
- Menu look: user's "interface blade" idea (dribbble 27431620): needs a screenshot.


## Grip (0.25.2, from reading Nova's GTA6.dll)
- Nova "Drift mode (low grip)": native 0x119635536CC86D8E (vehicle, on/off) = the game's reduce-grip switch; Nova
  checks it took by bit 0x20 of the u32 at slot-12 part +0xFC. Also sets handling module edf48412 +0x64 to 0 / 0.5 /
  1.0 by level (refused when the module is shared), and a yaw push while the handbrake is held (assist: not wanted).
- Nova's handling lab: power, downforce (a force, not handling), low-speed traction loss, handbrake, mass, steering
  lock, ride height, air drag, top speed. No overall tyre-grip slider.
- Rain: per-wheel ground grip (+0xB00) drops about 0.95 -> 0.78 on tarmac; wheel +0x8 (0.12 -> 0.05 front, 0.38 ->
  0.45 rear) also changed with it. Grip Watch should show which is the wetness input.
- 0.25.3 grip watch (Sultan): part12 +0xFC bit 0x20 followed Nova's drift mode on/off (126.5, 132.2, 134.7, 143.1,
  367.9 s); bit 0x4 flickers on its own (unknown). Nova "Drivetrain swap" = edf48412 +0x64 (0.48 -> 0.50 at 84 s);
  "Handbrake force" = edf48412 +0xCC (0.44 -> 0.88 -> 0.66). Traction loss and top speed showed no handling change
  (the Sultan's low-speed traction loss, drive +0x108, is 0, so a multiplier changes nothing; top speed is likely a
  native). Modules 42673d59 and 0da11ed9 are shorter than 0x110: the watch's tail reads there are neighbouring memory.
- Nova handling lab (read from its dll): one writer for all sliders, new = clamp(stock x mult, 0, 12) with stock
  trusted only in 0.01..20, module refused when other cars share it. Traction loss = drive +0x108, handbrake +0xCC,
  steering lock +0x08, mass = body b4e0f8b0 +0x08. Its "Top speed" is SET_VEHICLE_CHEAT_POWER_INCREASE (0xAD41E5E73182066B,
  VISE rva 0x04A92630) with (mult - 1), mult 1..5, re-given when the game resets it. Drift tyres (0.25.5 log) leave
  wheel +0xB00 alone.
- JF PC Native Controls 1.3.0 (GPL-3.0-or-later; parts from Night6767's NativeKeyboardandMouse and truekeys
  research), tested by its author on VODKA, LARP, larp-more-better, VIctory Bogdy. Findings for us:
  * The title is the Xbox build: pads come through GameInput, not XInput. Import slot game+0x6793F10 = GameInput.dll
    ordinal 1 (GameInputCreate); each launcher binds its own there, JF swaps in its own wrapper after the launcher
    (image.rs). That is the one controller path common to every launcher: the place to see real pad use (handover)
    or, later, to add the wheel as a pad on any launcher. Explains "the game never asked XInput" on vodka.
  * Full mode: subscribes the control system (0xAB77B90) to the KB/M device (0x41C9310(0)), gives each mapping a
    copy of its source set with KB/M stand-in sources (input update 0x2232FF0, KBM set-source 0xA75A50).
  * PhoneOnly mode = truekeys method on function entries: VALUE 0x4DB8640, VALUE_BEFORE 0x501BD10, PRESSED 0x7CCB90
    (jmp at entry). Our actions build redirects call sites instead: should coexist (to test).
  * Vehicle menu by keys via INPUT_HUD_QUICK_SELECT_STICK_* + INPUT_HUD_QUICK_SELECT_QUICK_USE_RDOWN.
  * Focus test identical to ours (foreground window's process == ours).
- 0.27.5: actions step once per frame after the game's input update (truekeys INPUT_UPDATE 0x41CB8E0, its call at
  0x223303A): "just pressed" = the one frame where now != last frame. Script-tick stepping lost or doubled taps.
  Headlights = VEH_HEADLIGHT_NEXT (pad B tap). truekeys' [native] section gives many actions a key binding list on
  the game's own keyboard device instead (VEH_HORN, VEH_EXIT, VEH_HANDBRAKE ...): if rows still don't fire an
  action, that is the other path (crates/controls/src/lib.rs NATIVE, INPUT_ENTRY 0x41CBF80).

## 0.29.0: car extras, weather, blocking, dashboards

- **Arguments and quirks** of the natives are in `native/natives.rs`, from VISE's docs for 1.0.2.1. The ones that bite:
  `SET_RAIN` writes a value nothing reads; `SET_WIND_DIRECTION` is really the ground wetness; `SET_VEHICLE_LIGHTS` takes only
  1 (off) and 2 (on); engine health is 0..1; `IS_VEHICLE_WHEEL_DESTROYED` takes a pointer and crashes on a wheel number (not
  used).
- **Weather table**: count u32 at game+0x0AB45E80 (168 in the running game; a limit of 128 broke rain in 0.29.0), table pointer
  +0x0AB45EB8, entries of 0x38 (hash +0). The game swaps 15 old names for new ones first (RAIN, THUNDER ... to AM_ types; count
  +0x0AB45ED4, pairs +0x0AB45ED8), so only AM_ names are used: what is set is then what is reported back. `GET_RAIN_LEVEL` stays 0
  even in heavy rain (Kerosene). Rain on: `SET_WEATHER_TYPE` as a blend; in the stock game it always stays afterwards,
  whatever its persist argument. jaxe's weather fix (apps/jaxe/src/weather.rs, from larp-weather-fix; `JAXE_WEATHER_FIX`, on by
  default) patches 0x3E95141 so it stays only when asked, and lets go of any kept weather in free roam after 120 s (15 s after a
  mission, 30 s after a save). So: ask to stay, and put it back at once when nothing is kept. Looked at every second with `GET_WEATHER_OVERRIDE` (kept, blending to) and put back if a script changed it. Rain off:
  blend to what was coming before, then `CLEAR_WEATHER_TYPE_PERSIST` once that blend is over.
- **Wet road**: the game's own values are road +0x0AB46220 and puddles +0x0AB4622C (read only, for the log). His 0.29.0 log: ground grip
  0.78 on every smooth surface while it was held, back to 0.94 to 1.00 after. The exact slider value was not logged then.
- **Tyre numbers**: 0 LF, 1 RF, 4 LR, 5 RR; 6 and 7 a bike's (the game's table at 0x066CEA50).
- **Blocking** (`native::actions::set_block`): an action row or pressed bit the game may not see reads as at rest. The menu leaves the
  driving and walking rows alone. Also in the pad writer and XInput. Renewed every pass, void after 500 ms. A loader that
  reads the wheel as a pad of its own, past all three, is not covered.
- **To check in game** (each is logged): headlight state values before and after a press, the road limit against the road table's,
  fuel numbers, whether forced wetness lowers the tyres' ground grip (+0xB00), the nitrous action's reads on a car with it.
- **Dashboards** (`src/dash`): pure Rust on a premultiplied canvas; pictures without the game:
  `DASH_OUT=<folder> cargo test --release --lib dash_pictures -- --ignored`.

## 0.29.1 paddles in the H modes
- `hshifter::Lead` (input thread) says who picks the gear in an H mode, `PADDLES_LEAD` tells the gearbox hook. With the
  paddles leading, `h_active()` is false, so the plain paddle path runs: `decide`, `limits`, reverse on the held brake.
- The lead goes to the paddles on a pull or the both-paddles switch; to the lever when it moves to any other position
  (neutral counts), on the mode button, and when manual goes off. An unplugged shifter does not count as moved.
- The H path no longer clears `PENDING` (a pull landing during an update was lost); controller shifts are not queued there.
- Check in a log: "the paddles pick the gear now", then "shift up pulled: 5 to 6 of 8", then "the shifter was moved".

## 0.30.0 tyre smoke
- **Where**: jaxe on AMD calls `ffxDispatch` in `amd_fidelityfx_loader_dx12.dll` through a table of five pointers (create, destroy,
  configure, query, dispatch) in jaxe.exe's own writable data. `smoke::find_call` finds the table by the loader's exports, and
  that one pointer is exchanged. No code is patched; whoever stood there before gets every call after ours. Only the upscale
  call is touched, and only its colour picture is swapped for ours, in render size, before FSR.
- **Camera**: the game's viewport record (from jaxe's `jaxe-game/src/hooks.rs`, build 1.0.2.1): table game+0x0A94BBB0, records of
  0x730, index at game+0x0A210D14, matrix +0xC0 (right, up, back, position), lens +0x6D0 (near, far, fov in degrees, aspect).
  Used only if near, far and fov agree with the FSR call; otherwise nothing is drawn and the log says why. Read only.
- **Car**: wheel places from the bones, tyre slide and spin from the car map's wheels (`carmap::smoke_tyres`), read in the tick.
- **The smoke** (`src/smoke/smoke.hlsl`): 256 x 256 x 32 cells of 25 cm that follow the car, air flow with 14 pressure steps, drawn at
  half size, lit by the picture's own brightness. It rests 14 s after the last smoke.
- **After a change to smoke.hlsl**: `src/smoke/build-shaders.sh` (needs Microsoft's dxc). The .dxil files are in the source, so
  building the mod does not need it.
- **Tests on a device** (Windows or Wine, a DirectX 12 card or a software one), left out of the normal run:
  `cargo test --release --lib smoke -- --ignored --nocapture`. The FSR test needs `stand-in-loader.c` built as a DLL, named
  in `SMOKE_LOADER`. `SMOKE_PICTURES=<folder>` keeps the pictures of the other one.
- **Licence**: gta6-volumetric-drift-smoke has no licence, so nothing was copied from it.
- **To check in game**: smoke sits on the tyres at speed (the log gives the camera's age in frames), the cost line, brightness at
  night and in sun, and whether the game's own smoke should go. Ideas after that: other cars push it, motion data for FSR.

## Drift and handbrake (0.31.0, trimmed in 0.33.0)
- **Wheel feel** (`drift::ShiftFeel`, `drift::RearFeel`): added after either force model, scaled by Strength. No game writes.
  `RearFeel` uses hypot(forward, sideways); a car rolling backward over 2 m/s counts as spun.
- **Handbrake by pull** (`handling::HandbrakeTuner`): the game is told "fully on" and its handbrake force (+0xCC) is scaled by the
  pull, in steps of 3%; the stock value goes back 250 ms after the lever is let go. Needs Direct inputs. Works in game.
- **Slow motion**: one press on, the next off since 0.44.2 (`drift::SlowSwitch`, he asked: hard to hold while drifting). SET_TIME_SCALE, never under 0.2 (0 locks the game's clock). Not used while the game has its own scale.
- **Backfires, left out**: in 0.31.0 no name for the game's exhaust effect was known. Found since (2026-12-25): effect
  `veh_exhaust_backfire` in the asset `core`, started on the bone `exhaust`. Not tried by us; it may have no sound.
- **To check in game**, each is logged: "wheel feel so far ...", "handbrake: follows the lever", "slow motion: on".

## Shelved: clutch kick, boost and anti-lag (0.34.0 to 0.36.0, not in this source)
- **Why**: DrDraxon dropped them on 2026-12-26 after five test runs. In the end it is only added power, which his trainer does too. The source
  went back to 0.33.0. The code and its own notes are in the 0.36.0 source zip (`src/kick.rs`, `src/boost.rs`, `src/native/kick.rs`,
  `src/native/boost.rs`).
- **Revs**: within 0.1 s of the clutch coming back the game drops the revs to about what the road speed gives (7170 to 2229 in 5th). The spin of
  the engine never reaches the tyres, so a real clutch kick is not possible this way, and holding revs up with the clutch in is pointless.
- **Turbo pressure**: none found in VISE's docs or in the car data the mod reads (live memory was not searched). The boost was the mod's own number.
- **Power native** (SET_VEHICLE_CHEAT_POWER_INCREASE): can be changed every game update, the car follows it. Rear tyres in 5th, +100% for about a
  second: +13 to +15 m/s. In 3rd with +200%: at the rev limiter in 0.2 s.
- **Rear grip** (wheel +0xB00, ground grip): the game puts its own back about once a frame; written from the gearbox hook (about 120 a second)
  ours was there 3 of 4 times, at about 0.1 ms an update with plain writes. 80% less grip alone gave only +5 to +7 m/s at the rear tyres.
  +0xB00 also falls slowly for all wheels on a wetter road.

## Drift score (0.37.0)
Rules, plain and tested: `src/score.rs`. Game side: `src/native/score.rs`, from the tick; only reads. Screen: `overlay::live`, a line of its own beside the messages.
This is the public version: a feature still being tested lives in the test version's source, not here.
- **Score**: 100 points a second at the full angle and 45 mph. Runs from 10 to 75 degrees over 7 m/s while a rear tyre slides sideways at 1.2 m/s
  or more; lives through 1.2 s of gap. Lost past 100 degrees, or when 3 m/s go in one update at over 30 m/s² (tyres manage about 12). Game time, so slow
  motion does not pay more. The front share is the larger of the wheels' (+0x8) and half the handling's number, so rain does not move the target
  (a Sultan's wheels read 24% dry, 10% wet; the handling stays 0.48); fronts at 0 count as rear drive whatever the number says, unless the game drives them (0.42.0).
- **Front drive read as 0% (0.41.0, in game; since 0.42.0 a 0 on driven fronts is not believed and read again)**: wheels' +0x8 gave 0 for the fronts of a parked Sultan with the engine off, once; 24% on another day. The driven flags
  (+0x1198, 0x10) said yes for all four at that moment.

## Cabin steering wheel and the driver's hands (looked into 2026-12-26; the wheel written in 0.40.0, ran on jaxe the same day: works, the arms cross on big turns; the hands in 0.43.0: next section)
- **What 0.40.0 does** (`native/cabin_wheel.rs`): the call at game+0x3d00ca0 goes through a thunk; for the player's car (rcx = its vehicle
  object, `tick::my_car`) and part 0x80 with an angle under 100 ms old, xmm3 becomes the rim's angle (radians, right positive, `Wheel rotation`
  sets the scale). The 53 bytes before the call are checked. No writes to the car. A car whose wheel is turned somewhere else gets one log
  line after 10 s and stays the game's own.
Read from other mods for facts; write our own code and credit them. Addresses are offsets from the game's base, build 1.0.2.1.
- **Sources**: github.com/kipavy/gta6-wheel (GPL-3.0, `docs/research/research-wheel-anim.md`, at a22a4a4; found it and ran it in game on VODKA), github.com/gorys4121/Larp-FFB-mod (uses the
  same call, "Cabin Wheel Sync"), github.com/vilaherba-design/gta6-vr (GPL-3.0, `vivr/src/pose.rs`: arms), VISE `docs/re-deep/skeleton-pose-1.0.2.1.md`.
- **The call**: +0x03D00CA0, `call 0x0528A820` = SetComponentRotation(vehicle rcx, part id edx 0x80 `steeringwheel`, axis r8d 4, angle xmm3 in radians, right positive). About 30 a second for the
  player's car. The angle comes from a one-shot slot at [rsi+0x46C] (FLT_MAX = empty). Checked bytes start at +0x03D00C6B: C5 FA 10 9E 6C 04 00 00, 0x3A long up to the end of the call.
- **Way in**: redirect that call; for our car, while the wheel's angle is fresh (100 ms), replace xmm3 with it. rcx is the vehicle object. `hook.rs` only reads xmm so far (`saved_xmm_f32`): it needs the
  setter. The angle is `rim_deg_now` in `input.rs`. It changes something, so stand down if another mod already redirected the call.
- **Dead ends (kipavy)**: the calls at +0x03D00C4E (part 0x7F, axis 5) and +0x03D6CAD3 (driver) never ran for the player's car.
- **The game's angle**: written at +0x0548BC48 by the driver's animation update = steering x about 135 degrees at full (103 at 0.763, Buffalo).
- **Hands**: attached to the rim by the game (IK), clips made for that range only. Tried by kipavy and taken out again: the animation's float 0x39D4B9C3 (it is the car's largest wheel angle, not the
  steering), the steering the hands ease to (read at +0x0548B92C) looped every 180 degrees, the real wheel's range given to the animation, and the rim put back at the game's angle for the hands only (call at +0x0548BBDB).
- **Own hands, a lead**: gta6-vr runs after the pose function (+0x04DA5740: skeleton rcx, bones at *rcx, locals first, then model space), bends upper arm and forearm so the hand lands on a goal, for the
  player's skeleton only; seen in game, also for shooting from a car. Off while driving unarmed (`arms_in_vehicle`), so not proven on a steering wheel. Long sleeves can stay on the game's arm. The goals would be ours:
  each hand holds the rim over an arc, lets go, takes it again. Fingers are extra. SET_IK_TARGET (0x903113263CD8863E, +0x04BD7220) and SET_PED_CAN_ARM_IK (0xEC4B37BE93C4B292, +0x04BD7EF0) exist, not seen in use.
- **Clips** (VISE 790b0ba, MIT, `docs/re-deep/ped-flags-anims-tasks-1.0.2.1.md` 5.2, read not run by us): PLAY_ENTITY_SCRIPTED_ANIM (0xB818030E885E113A, +0x044C15B0) replaces TASK_PLAY_ANIM: entity (16 bytes) and a pointer to a plain 0x90-byte
  struct: dict hash +0x08, clip hash +0x0C, start phase 0..1 +0x10, rate +0x14, weight +0x18, filter +0x1C, blend in/out seconds +0x20/+0x24, duration ms +0x28 (-1 = all), flags +0x38, IK flags +0x48, +0x50 = -1.0. First REQUEST_ANIM_DICT, HAS_ANIM_DICT_LOADED.
  A start phase with rate 0 may hold a clip at a point; to follow a wheel it would have to be started again for every step. Not tried, nor in a car, where IK holds the hands. ikt uses SET_ENTITY_ANIM_CURRENT_TIME; VI's named list has only the getter and SET_ANIM_RATE.
- **Bones, two ways, both seen in game by others**: before the pose step, write the rotation channels it reads (VISE: `frame + index*4`, index = u16 at record 12*bone + 2, & 0x7FFF; writing the bones themselves before it is lost), or after it, write the bones (gta6-vr). VISE hooks the same entry (+0x04DA5740), so chain or stand down.
- **Own clip files** (.zcd): must be registered with the game's clip store; VISE's vise-vfs does that and has a Blender exporter. Not needed for hands that follow the wheel.
- **To read the result without writing**: _GET_WORLD_ROTATION_OF_ENTITY_BONE (0x8D09B8C0C54C5889, +0x03C0CD60: entity, bone, bool, order) on `steeringwheel`.
- **To check in game**: jaxe's bytes there, first person and outside view, several cars, cars whose wheel part is missing.

## The driver's hands on that wheel
`hands.rs` (no game calls, tested with a made-up person) and `native/driver_hands.rs`, 0.43.0, off by default. Not run in game.
- **Where**: the entry of the pose function game+0x4da5740 (`41 57 41 56 41 55 41 54` checked; skeleton rcx, frame rdx, list r8), every person, worker
  threads: one comparison for all but the player's skeleton. Nothing after the function is needed.
- **What**: up to 90 degrees of the wheel in the car nothing is written, only remembered: each arm's bones relative to their parents, and the
  hand in the body's space. Past it the frame's own values of those bones become the remembered ones, upper arm and forearm bent so
  that the hand stays put although the body leans. The function then works out fingers, clothes and all else from there. Back within
  90 degrees the game's arms fade in over 150 ms. Fixed in the body's space is fixed in the car: the driver's root sits still in it.
- **The frame** (VISE): a value is 16 bytes at frame + 4 * (index & 0x7FFF); the list has 12 bytes a bone, u16 place, turn, scale; bit 15 set = a
  stand-in shared with others; all ones = the bone's default (skeleton data +0x28, 0x50 a bone: turn, place, id at +0x1c). Values more than one bone reads are
  never written; an arm whose three bones have none of their own stays the game's (counted in the log).
- **The skeleton** (VIper, VISE): +0 the bone buffer (0x30 a bone: relative ones, then the root's, then the body-space ones), +0x18 the data, +0x1d0 / +0x1d4 / +0x1d8
  body / all / active bones; data +0x40 parents (i16). With fewer active bones than all of them the order is another: it stands aside.
- **Checked before the first write**: the hand worked out from the frame against what the function put in the buffer, 20 looks, nine in
  ten within 3 cm. After that the same check says in the log whether the game used what was put in.
- **When**: only while `cabin_wheel` turned the wheel in the last 250 ms (that call comes from the driving animation, so getting out ends it), and not
  while IS_PED_DOING_DRIVEBY.
- **The watch** hangs from the spine, not the arm (gta6-vr): bones on the forearm at rest that hang from elsewhere are moved with it.
- **Open**: whether another mod or the loader hooks the same place on jaxe (then "not possible" and whose); long sleeves (their cloth is worked
  out before this function, game+0x48b0590, VISE); a gear shift animation caught at the limit would be held mid-air.

## The other two wheel mods against ours (read 2026-12-26: gta6-wheel a22a4a4 = 0.8.4, WheelFFB d1d4b46 = 3.1.0; facts only, no code taken)
- **Where the steering goes in.** Order in the game: pad curve, speed factor (+0x381c290, 1 up to a start speed, then falling), smoothing (+0x5138df0), the "Steering" write (+0x5299a50, which calls our setter +0x5299ca0), the assist offset (vehicle component +0xf0), then `SetSteerAngles` +0x5135ca0 (rcx = component 0x32, xmm1 = steering, left positive, xmm3 = assist offset, u32 mode at entry rsp+0x28), then the angle goes to the wheels (at most 10 rad/s, no limit for a hand).
- Ours replaces the "Steering" write, so curve, speed factor and smoothing are already behind us. What is left is the assist offset: the input table takes last step's off and +0x5135ca0 adds this step's back, so only its change gets through. Fits the assist gap in his logs: 0.022 average, 0.047 worst block, 17,966 readings.
- Theirs: at +0x5135ca0, modes 1 and 2 only, player's car only, value under 100 ms old, xmm1 = the wheel, xmm3 = 0. Mode 3 is the game's own direct setting: leave alone. The game's own auto-drive also goes through here: stand aside (kipavy does).
- **Delay.** Ours: device thread (120/s) to the frame tick to the next game write. Theirs: device loop (250/s) straight to the last step. Cheap half of it: let the device thread publish `steer::WHEEL` itself. Not measured; log the age of the value when it is used, before and after.
- Written since: steering at the last step (0.38.0), the ease-in and the runaway check (0.39.0), the wheel in the car (0.40.0), the gradual clutch (0.41.0). Each has its own section above. The bullets here describe ours as it was in 0.33.0 to 0.37.1.
- **Lock check**: his measured locks (69.3 of 75.1, 40.7 of 43.5 degrees) are the average of both fronts; the inner wheel turns more (kipavy: 0.690 and 0.524 rad at a 39.5 degree lock), so they are not a sign of the speed factor.
- **Force feedback.** kipavy: device spring (setting + speed x setting, keeps at least 40%), aligning torque from the front slip angle with a fixed 7 degree peak, at most 17% of full force, tyres read every 50 ms, impacts every 4 ms, loop 4 ms. WheelFFB: wheel position x speed x suspension load, slide angle on top, rate limited, 250/s. Ours: tyre side forces (+0xB40) and each car's own peak.
- **Gradual clutch**: gearbox drive state +0x50 = 4 gives the wheels the torque times the float at +0x58. Both write it after the gearbox update and put the game's own back before the next. kipavy's zone: middle 45%, width 25% of the pedal, off by default, "experimental".
- **Safety.** Ours (`ffb3.rs`): fades out without readings (3 per second), comes back in one step, no runaway check. kipavy: 1 s fade-in after 0.5 s away; cuts the constant force for 2 s when it pushes the rim outward 90 degrees or more within 0.4 s and past 135 (wider limits in a slide).
- **Moza rev lights**: serial port of the base (R3 = USB 346E:0005 / 0015), Pit House must be closed. Both do it.
- Pauses explain the long "steering was off the wheel" counts in his 0.33.0 log (700 to 1025 s): the game does not steer while paused.

## Taken out in 0.33.0 (the code is in the 0.32.0 source)
- **Front drive split.** Handling +0x64 is not read live: written and kept, the wheels' shares (wheel +0x8) did not follow. Writing
  the four wheels too did not help: the game renewed them every update (5777 times in 9 minutes) with its own numbers, whatever the
  handling said, and the tyres did not follow. The tick went from 0.03 to 10.8 ms, most likely the four guarded writes
  (WriteProcessMemory) an update: never do that every tick. Lead, not searched: a second fDriveBiasFront, struct 0x6FDD2F18 +172.
- **Line lock** (SET_VEHICLE_BURNOUT) and **two-step** (clutch held in, gas cut at set revs): never tried in game. Not wanted.
- Action ids 0x2030 and 0x2031 were theirs: do not reuse them, or an old profile's button would do something else.

## Cameras (0.44.0; ran in game 2026-12-27; the button fixed in 0.44.1, works)
- `drive_cam.rs` is the thinking (tested, no game): `look` = angle from the nose, minus the slide times a share, plus yaw rate times 0.25 s (at most 12 degrees); nothing below 4 m/s, fades out from 75 to 110 degrees of slide. At most 55 degrees. All easing goes by time, not by frames.
- `native/camera.rs`: call game+0x7C5EE1 to game+0xB69900. The game's update runs first, then our heading goes in. Object: +0xD8 pointer to the heading, +0xE8 pointer to the answer (heading, pitch, 0, 0), +0xF0 the same again, +0x80 heading spring (+0x10 its goal). Only the heading is written, five places, all looked at first. Heading = atan2(-x, y), radians. The set of places as in WheelFFB; jaxe writes the same ones to hold the camera, except the first pointer's.
- We redirect the call and pass jaxe's hook by while following, so jaxe's F8 mode does not stop it. WheelFFB hooks the function's start: with both mods in, both write.
- `native/first_person.rs`: call game+0x420C5A1 to game+0xFBCF70, camera in the caller's rsi (`hook::prepare_call_with_rsi`), not used: the call is only where the view is read and switched. Stands aside when another mod has that call (fp-drivecam, WheelFFB).
- That call runs in first person only (his logs: none in 9 minutes from outside). So since 0.44.1 the view is read and switched from the outside camera's update too (`first_person::from_outside`, first thing in `camera::auto_center`).
- Normal play = the pointers at game+0x98C14E8 and game+0x99FECE8 are the same (fp-drivecam). Only that source: the 30 s log line counts it.
- View object: accessor game+0x5073C20 (jaxe and WheelFFB; fp-drivecam's newest has another address, 0x5047900, not used), +0x98 = view, 2 = first person, +0xD4 = 1 while the game wants back into it. Written once per press, on the camera's thread.
- jaxe reports a first person it did not start as native and leaves it alone; one it holds (V or F10) it writes back every time. A V tap (SendInput) makes it let go; done once, 0.4 s after the press, only when the program runs from a folder with jaxe in its name.
- Tests under Wine need a clean environment here (`env -i PATH=/usr/bin:/bin HOME=... wine64 <test exe>`), else Wine dies with "free(): invalid pointer".
