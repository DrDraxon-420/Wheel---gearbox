# Wheel + Gearbox: notes for developers

How the mod works inside, and what was found on the way. Players do not need any of this (see README.md).
Version history: CHANGELOG.md.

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
angle (radians, positive right; the inner wheel turns more), mount position about +0x990 (x) and +0x994 (y).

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
