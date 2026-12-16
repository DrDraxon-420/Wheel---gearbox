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

Measured on the car itself (0.17.2): each front wheel object's steering angle (+0x12bc) over the steering the game was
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
