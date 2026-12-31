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

## WingVIn (0.64.0, hooks since 0.64.1, partner and controllers since 0.65.0, smoke since 0.66.0)

Read in WingVIn 0.1.19 (rad:z3LpR11DDTA6XyYrPfBAXGt4DGCho, clone from oak.radicle.garden). 0.64.0 ran in it on 2026-12-29: loaded, menu fine, no hook in. 0.64.1 drove in it the same day: 76 hooks written, tick about 36 a second (once a frame), force, gearbox and cameras in use. Which WingVIn version he has is not in the log.

- **Way in** (`src/native/wingvin.rs`): it takes a DLL only with an export named `pengvin_mod_entry` (read from the file, nothing is loaded for that). DllMain still starts the mod, once; the entry only says yes or no and asks for the
  frame call. It says no to another game stamp or size, and to a second copy (a process variable, WHEEL_GEARBOX_LOADED_IN). `start` asks `wingvin::settle` after its 3 s; under other loaders that returns at once.
- **When**: mods load with the game mapped but not running; WingVIn's last code changes come after all mods. So our hooks wait for its first frame call, 120 s at most.
- **Pages for thunks (0.64.1)**: by the first frame every address within 1 GiB of the game is taken (his 0.64.0 log: "no free page near the image" for every hook), so waiting for the frame and then looking is too late. `pengvin_mod_entry` takes 256
  pages before the game runs, from the host's `code` table (offset 1336, interface 1.6: near_alloc, near_protect, patch_paused; callable from any thread) or, without that table, from Windows. `hook::near` hands them out first; about 75 are used.
  `hook::commit` lets WingVIn write (`patch_paused`: it stops the game's threads, all or nothing) and does it our way if it says no. Other loaders: nothing kept, as before, only the search now goes the full 2 GiB of a jump instead of 1.
- **In place**: on Windows the DLL loads from its own folder (Linux: from a copy), so the data folder is `mods\wheel_gearbox\wheel_gearbox\`. mod.toml refuses unknown fields. New mods are off until switched on; a change needs a new start.
- **SDL3.dll** lies beside WingVIn.exe, where `load_sdl` looks first.
- **Same places hooked by WingVIn itself**: only the camera's auto-center call (0x7c5ee1, its mouse turning), which `camera` passes on. The pose function the hands use (0x4da5740) has a native copy there that steps aside once the
  first 8 bytes change. Found by comparing every address of ours with its source; its own mods (Villain Wear, for one) hook action rows too.
- **Thread data (0.65.0)**: it rewrites the game's `mov r64, gs:[58h]` to `gs:[1480h + 8n]`, a TlsAlloc cell of its own that holds the game's list of blocks; the slot in that list is still the game's number (0x06E0_8B2C). `make::reach` takes the
  place from the instruction at HOLD_REACH and accepts 0x58 and that range only; on a thread that is not the game's the cell is empty and nothing is made. WingVIn's own car maker (`route/downtown.rs`, `script_hook.rs`) and its Lobo Claus mod
  hold tasks with the same HOLD and LET_GO, find the same type number in the program's list (program +0x144/+0x148) and read the block's +0x1470/+0x1478, so the way itself is proven there; our use of it is not run yet.
- **Controllers (0.65.0)**: it reads pads through SDL and calls `on_gamepad` (ModCallbacks +48) for each of 4 seats about every 8 ms, before the game gets them, also for empty seats, with GameInput's button numbers. What we write into the pad counts; we answer 0.
  `seats::Seats` joins the seats, runs `xinput::rules` once a round (the gearbox filter keeps one state) and gives each seat its share. The XInput import is left alone there, so nothing goes through twice. Not called while another mod has the input
  focus. A window in the background counts as no controller. No rumble log: it sends rumble its own way.
- **View + Start held for 2 s ends the game in WingVIn** (`held_exit` in its gameinput.rs, looks at the real pads before any mod). Our menu opens on the press, so a tap is enough; we cannot switch that off.
- **Smoke (0.66.0, not run in game)**: it draws with Vulkan. `native/smoke_wing.rs` connects, `smoke_vk.rs` draws, `wing_smoke.rs` has what can be tested without a game.
  Its host table `world` (offset 648; `register_pre_upscale` at 688) calls us just before the upscaler with the device, the command buffer and the images of colour and depth, on the game's drawing thread, inside the game's own `ffxDispatch`. Only for FSR and DLSS;
  XeSS, its built-in upscaler and none have no such call. It puts full barriers round the mods and keeps every image in GENERAL. The colour has to be changed in place, so the finished picture is copied back over it.
  That call does not say how much of the picture is in use, its lens or the images' formats. The game's own description does, so the address of `ffxDispatch` in the game's imports (`amd_fidelityfx_loader_xbox.dll`) is exchanged through WingVIn's `code.patch`; ours keeps a copy of the description
  for the time of the call and hands everything on. Formats: the game's textures answer GetDesc (slot 10); how WingVIn keeps each kind is in `wing_smoke::colour_format` and `depth_format`. It may give a steadied 16 bit copy instead of an 11 bit picture: told apart by the memory it takes.
  Camera: angle (up or across) or near distance has to agree with the record's; the depth is always 1 near, 0 far. The lock on the drawer is only tried, never waited for: WingVIn may cut off a call that faults.
  Memory kinds and the clock come from the loaded vulkan-1.dll. If a log says "the game's own upscaler call was not seen", the game took a copy of the address before us.
- **The tick and WingVIn's guard (0.64.1)**: WingVIn (its phone code) and its mods call PLAYER_PED_ID under a fault guard; a fault in there is jumped out of, which would leave `TICKING` set and the tick dead for the session. Under WingVIn
  the tick now runs only when the call returns into the game or its scripts (below 0x5000_0000_0000, the same line as `gate::is_title_code` in pengvin-mod). If a log shows "hooked: frame tick yes" and still 0 ticks a second, look here first. In his 0.64.1 log such a foreign call came within the first 10 ms of the hooks, and the tick ran on beside it: the guard line works.
- **0x125000160 in his log** (0x125200160 the next start) is outside every module, on the auto-center call that WingVIn's `crates/rico/src/turn.rs` hooks. So most likely WingVIn's own; `camera` hands it every call it does not use itself.
- **Hooks read back** (every loader): after `commit` the bytes are compared, as a refused write was silent before.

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
angle (radians, positive LEFT, see 0.44.1 under Tandem partner; the inner wheel turns more), mount position about +0x990 (x) and +0x994 (y).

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

## Forces started again on a timer (0.57.2 and 0.56.1-public, `FfbDriver::renew` in `src/ffb.rs`; not run on a wheel)

- Report: Biqjunior, Simagic Alpha EVO Sport, vodka and larp-more-better, 0.56.0-public: no force after "exactly 35 secs", F4 brings it back. 0 updates refused, status "playing" all the time.
- SDL (3.2 and main, `SDL_dinputhaptic.c`): dwDuration = length * 1000 in 32 bits. u32::MAX gives 4294966296 us, not INFINITE (4294967295), and no length can give that. In ms, cut to 16 bits: 35126 = 35.1 s.
- Every effect is run again 20 s after the last start of all of them once |constant| < 10%, at 28 s at the latest; under 32.767 s, the other limit reported for wheels. A wake (pause, focus) restarts the count. No constant force on the
  wheel: the spring decides. Refused: again every second, logged once. After a restart all strengths are sent again. The device is never closed.
- If the Simagic still goes slack: the restart does not reset its timer. Next: the real INFINITE by DirectInput directly, as gta6-wheel does (Biqjunior: works fine on his wheel). That replaces SDL for the forces, a bigger change.
- Not taken: wheel-bridge's 0.3 s effects renewed every 0.1 s. Its main pull is a spring; ours is a constant force, and ten restarts a second could be felt.
- Tests: `haptic::short_timer` is a stand-in wheel with the 16-bit timer.

## The force straight through DirectInput (0.58.0, `src/native/dinput.rs`; not run on a real wheel)

- His ask: "a third with the rewrite to direct input". `haptic::Player` is what plays effects: `HapticDevice` (SDL) or `dinput::Direct`. `FfbDriver` holds either; `renew` does nothing when `for_ever()`.
- **One exclusive owner:** SDL opens every joystick with DISCL_EXCLUSIVE | DISCL_BACKGROUND (`SDL_dinputjoystick.c`), so a second device object cannot get force feedback. The effects are made on SDL's own IDirectInputDevice8: found by
  reading the SDL_Joystick object (64 words, then 4 words into each thing it points to) for an object whose function table is DirectInput's, compared with a device made for that; then its instance must be in the list of
  force feedback wheels. Found in SDL 3.2.28 and 3.4.4. Only when guid byte 14 is 0 (read by DirectInput).
- Read another way (raw HID): a device of our own, by vendor and product, only if there is exactly one.
- Same steps and order as SDL: reset, motors on, gain 10000, centring off, CARTESIAN | OBJECTOFFSETS, direction 1 on the first force axis, up to 3 axes. Numbers: `Effect::params`. Updates send only DIEP_TYPESPECIFICPARAMS (SDL 3.2 sends all, 3.4 what changed).
- DIPROP_ numbers (7 gain, 9 centring) are passed as the pointer itself; the `windows` crate's constants are GUIDs with that value, which DirectInput does not take.
- "the wheel's own centring not switched: not while it is in use": SDL's call is refused the same way on the stand-in. Whether Windows' own DirectInput refuses it is not known; the log line will say.
- Lost wheel: the update takes it again and starts what was playing; if SDL's reading took it first, the one-second check does.
- Test with a stand-in DirectInput: `research/fake-wheel/README.txt`.

### The wheel stays open while something else drives (0.59.1; not run in game)

- **Biqjunior, 0.58.0, vodka, Simagic:** F8, then no wheel and no menu. Log: "the mod's device thread has not run for 3.4 s (stuck at: reading devices)", and no "wheel: off". Between that stage and that line there is only `silence` and
  dropping the driver (stop and remove four effects, stop all, stop all again, Unacquire, Acquire). Two handovers in the same log did the same and came back. Which call hung is not known.
- **`rest` / `wake`:** wheel off and handover send zero and keep sending it (every 0.25 s); the device stays open, effects stay made. `wake` starts all four again and sends every strength anew. If none starts, the wheel is opened again.
- **`let_go` in input.rs** is the only place that closes: the restart button, no effect started after a rest, force feedback off / wheel gone / lost, the game closing. `f8_and_a_controller_taking_over_do_not_close_the_wheel` counts them.
- **`Direct::drop`** leaves SDL's hold alone (no second stop-all, no Unacquire and Acquire). A hold of our own is still released.
- **`haptic::asking`** marks what the wheel's driver is asked; the watchdog's line ends with it. Reading through SDL is marked too.
- **Not on a thread of its own**, though that was the first idea: SDL reads the wheel through the same DirectInput device on the device thread, so a stuck release would most likely stop the reading too. A release that hangs still takes the
  menu with it; the restart button is where a player can still get there.

## Raw steering

Every frame the game writes its own steering for the player's car into the car's requested inputs, through the same
function the mod's steering goes through (game+0x5299ca0); that value (countersteering on its own while you slide)
won about half the time. The mod hooks the function: the game's own steering for your car is zeroed while the wheel
drives it directly, and the wheel's value rides in one write per frame (learnt by return address; the log names it once). The counters of this (`assist gap`, `slide steering`, `flicker check`) went in
0.50.0: 0 dips in slides and the last step takes it all; the wheel's own reading jumps are in the `health` line.

## Gradual clutch

0.41.0, off by default (`clutch_bite` 0). `clutch.rs` turns the pedal into "pressed" (for shifting and no drive at all) and a share 0..1;
`native/gearbox.rs` (`hold_back`, `give_back`) writes it after the gearbox update: drive state +0x50 = 4 and the share at +0x58, only when the
game's own state gives torque (0; 1 or 2 without the byte at +0x6c; 4, multiplied by its own share). The game's own state and share are
put back at the entry of the next update. "Pressed" starts at the end of the bite, so the H-shifter's new gear is in at a share under
0.05. Not known: what the revs do in state 4 (in state 1 the game ties them to the wheels within 0.1 s, see the shelved clutch kick). The
log line "gradual clutch: released through the bite" has revs and speed before and after. No stalling, on purpose.

## Quick shifts and rev-matched shifts

0.69.0, both off by default. Rules in `shift.rs` (pure), used in `native/gearbox.rs` (`quicken`, the block before `if h_manual`) and `native/input.rs` (`matched`).
- **What the game does** (wheel-bridge 0.9.6, src/QuickShift.h, "295 recorded shifts"; read there, not checked by us): its clutch +0x58 opens in about 0.05 s (+0x60 = where it goes, 0 or 1), a timer +0x70 counts up to the car's own time (0.08 to 0.35 s),
  then +0xc4 becomes +0xcc and the clutch closes in about 0.1 s.
- **Quick**: at the entry of the player's update, after `give_back`. Timer = 1.0 while engaged != wanted and wanted == the held gear. Clutch = 0 at once (0.71.0). Clutch = 1 once, when the gear is in and the pedal
  is still down. No write if the timer is not 0..60, the clutch not 0..1 or +0x60 neither 0 nor 1.
- **Not known**: whether the game sets the timer back to 0 after a shift. The log line "the gear was in after N ms (...; the game's timer after it X)" says it. If X stays at 1.00, the next shift is quick by itself, the automatic's first one too: then put the old value back.
- H modes commit the gear when the clutch is let go, so the shift starts there.
- **Rev match**: `Final` measures engine speed x grip / ratio / road speed while coupled for 0.3 s, over 5 m/s, grip 0.9 to 1.1, revs 20 to 97% of the top. Need = that x ratio x speed. Window 10% of the top revs, from 4 m/s, only out of neutral, `H_MODE` 2 only.
  A lever held against a gear goes in as soon as the revs come by.
- Paddles need no clutch, so rev match does nothing for them.
- **In game (0.69.0, WingVIn, 2026-12-30, Sultan)**: one shift timed, 1 to 2 in 163 ms with quick shifts, timer 0.00 after it, so the game resets it. The wait was written once and stood, so most of the 163 ms was the game's clutch opening, longer than wheel-bridge's 0.05 s. No shift without
  quick shifts to compare. If he wants it faster: clutch +0x58 to 0 at once, as is done already when the drive is open.
- **0.70.0 in game, two logs (WingVIn, 2026-12-30)**: 13 blips with a line, the revs rose in 6 and fell in 7. In the first log the 2 that rose had his own gas on. So xmm1 of the gearbox update does not reach the engine. Upshifts 158 to 180 ms (Sultan), 99 to 116 (Elegy), nearly all of it clutch +0x58 on its way to 0; where it was written to 0 at once (blipped downshifts) 0 to 20 ms.
- **Quick (0.71.0)**: clutch +0x58 = 0 in every shift to the held gear, as soon as +0x60 is 0; the timer as before. The closing is the game's.
- **Blip (0.71.0)**: `gearbox::blip_gas` -> `tick::direct` writes INPUT_THROTTLE 1.0 (`blip_alone` when no wheel drives). Not over a negative throttle (a brake). It falls away 60 ms after the last gearbox update. Gas off when revs + climb x 30 ms reach 96% of the need;
  the drive stays open until engine +0x30 is within 0.15 of the pedal, 80 ms at most. No answer in 160 ms: given up. 350 ms in all. xmm1 is not written any more.
- Not known: how far the game smooths that input, so 30 and 80 ms are estimates; "half after N ms" in the log measures the way in. A controller's blip was never tried.
- **Backing up**: from a stop the mod holds first, the game takes reverse itself. A shift the game answers with another gear for 0.1 s is no longer timed.
- **0.71.0 in game (Sultan, 2026-12-30)**: the way in works, 6 of 6 blips off the gas. Engine +0x30 came to 0.25 to 0.33 at INPUT_THROTTLE 1.0, the same in blips of 109 and 188 ms, so more a limit than a slow rise (inferred). They end 4 to 8% under the target, which is capped at 97% of the redline. Upshifts 0 to 18 ms with +0x58 = 0 at once. How long the game's clutch takes to close afterwards is not logged.
- **Given-up gearbox**: `note_update` / `quiet_after` count time only while the game updates some gearbox. Before, a pause of over 3 s with the last speed over 1 m/s gave the car map's gearbox up (his log: pause 161.4, given up 164.6).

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
a frame. The hook only touches parts listed in `CARS` (the player's car; the second place is the tandem partner's since 0.42.0), only in 1 and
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
  ("V3 · 3.9 Nm · 15 m/s²"); Steering page hides what does not apply (the ranges under 1:1).
- **Steering range:** car default 630 degrees (the user found 540-720 the sweet spot; 900 too much range, the game
  wants quicker input). A per-car range override under "This car". The range mode already maps any car's lock to
  the set rim range (no per-car tuning needed); 1:1 is the per-car alternative.
- **Surface feel:** find the road material under each tyre. Lead: the game's tyre data must reach the surface for its
  grip (the SDK's `_0xA95E2621` material has friction +0x50, rolling friction +0x60, a tyre profile +0x1C), so the
  wheel object or its tyre data likely points at the current material. Then ikt-style per-surface texture and his
  loose-surface settings (strength 1.0, fade end 2.25).
- **Liveliness at speed (Comet S2):** first ask the user to restore damping cap 0.10 and rack friction 0.20 (they had
  0.05 / 0.05 in the 0.21.0 log). If still lively: optional "damping at speed" (more viscous damping above a set
  speed), our own addition, off by default. ikt's V3 has no speed term; his V2 damper went the other way (max standing,
  min at speed). The Comet's tyre curve peaks at ~5.5 deg against the Elegy's ~16.5: its rack builds ~3x faster. (The 16.5 was a wrong reading, see 0.53.1: the Elegy's is about 6.)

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

## Tyre smoke (0.30.0, made anew in 0.60.0)
- **Where**: jaxe on AMD calls `ffxDispatch` in `amd_fidelityfx_loader_dx12.dll` through a table of five pointers (create, destroy,
  configure, query, dispatch) in jaxe.exe's own writable data. `smoke::find_call` finds the table by the loader's exports, and
  that one pointer is exchanged. No code is patched; whoever stood there before gets every call after ours. Only the upscale
  call is touched, and only its colour picture is swapped for ours, in render size, before FSR.
- **Camera**: the game's viewport record (from jaxe's `jaxe-game/src/hooks.rs`, build 1.0.2.1): table game+0x0A94BBB0, records of
  0x730, index at game+0x0A210D14, matrix +0xC0 (right, up, back, position), lens +0x6D0 (near, far, fov in degrees, aspect).
  Used only if near, far and fov agree with the FSR call; otherwise nothing is drawn and the log says why. Read only.
- **Car**: wheel places from the bones, tyre slide and spin from the car map's wheels (`carmap::smoke_tyres`), read in the tick.
- **Two grids** (`src/smoke/smoke.hlsl`, engine `native/smoke_gpu.rs`): a simulated one, 128 x 128 x 64 cells of 12.5 cm with the car, and a passive one, 256 x 256 x 32 of 37.5 cm, for the trail. Both
  belong to fixed places in the world and wrap. Passes: Advect, Curl, Confine, Diverge, 7 x Red + Black (in place, starting from the last picture's pressure), Project, Guess + Carry (MacCormack), Trail
  (filled from the fine grid, spreads by itself, skipped outside the box that can hold smoke), bricks, Light (half size), Ambient, March, Compose. `smoke::GONE_AFTER` holds the seconds the smoke takes to thin out, `thinner` in smoke.hlsl the curve. Drawing rests 3.6 / 5.7 / 9.9 s after the last tyre smoke (14 s after dust), and the last 1.5 s blend out. Smoke also fades over the last 10 m of the wide grid. Device test: the_smoke_of_a_burnout_thins_out_until_nothing_is_left, SMOKE_LEVEL=1, 2 or 3. Shaders built with dxc 1.9.2602. About 90 MB on the card.
- **Road**: a plane through the four tyres (`Car::slope`), so that the smoke lies on a hill. Steps up to 0.1 s; slow motion scales the time.
- **Light**: the game's own direction at game+0x8617F90, only read when the function at game+0x5339370 still names it (Volumetriks). Else from above.
- **Other cars**: `traffic.rs`, on the smoke's own thread, only while there is smoke; six nearest within 30 m.
- **The game's own effect** (`native/game_smoke.rs`): USE_PARTICLE_FX_ASSET core, _START_PTFX_LOOPED_ON_ENTITY at the tyre's place in the car's axes (not on the wheel bone: it may turn with the wheel), then
  LOOPED_SCALE 0.45 to 1.6 by slide, STOP when it grips. The effect's evolution names are not known, none is set. SET_PARTICLE_FX_OVERRIDE to a name that does not exist leaves the game's own out;
  RESET takes it back 1.5 s after the last good 3D picture at the latest. In game 2026-12-29 (his log): wheel_burnout_hard starts at all four tyres (0.53 to 0.56) and still runs a second later, so the game
  takes it; it ran only some seconds before his tyres burst and he saw no clear difference. The override went in without an error.
- **Dust, bits and spray** (0.61.0; `ground.rs`, `native/ground_under.rs`; from Volumetriks, MIT): one ray test a frame, one tyre a time (START_EXPENSIVE_SYNCHRONOUS_SHAPE_TEST_LOS_PROBE, then
  GET_SHAPE_TEST_RESULT_INCLUDING_MATERIAL), gives the hash of the ground's name; the name is put together from a word list on the smoke's own thread. No name: the wheel's rough flag, as dirt. Dust is the 4th
  channel of the fine grid's gas and a texture of its own for the trail; `Dusty` 0 leaves all of it out, so a dry road is drawn as in 0.60.0. Bits (128 at most) are flown on the processor and drawn in Compose,
  sorted by blocks of 8 x 8 pixels. Emission is 5 to 14 (Volumetriks 16 to 85, on its own scale). Written without running it; on 2026-12-29, after his drive, the tests of 0.62.0 passed (375 on Linux) and the software device drew dirt, grass (faint), gravel and a fully wet road.
  In game (0.62.0) rain gave no spray: `Car.wet` was the road wetness (+0x0AB46220) alone, never confirmed by a log. Since 0.63.0 `ground::how_wet` takes the larger of it and GET_RAIN_LEVEL x 1.5, asked twice a second; both are logged. Spray needs over 0.15 and over 7 m/s. Grass is 0.55 of dirt's dust (0.40 before).
- **Logs** (0.63.0, `log::keep_last`): the five before this start stay as wheel-gearbox-1.log (the last) to -5.log.
- **After a change to smoke.hlsl**: `src/smoke/build-shaders.sh` (needs Microsoft's dxc with SPIR-V; its Linux release has it). It makes the .dxil files (jaxe) and the .spv files (WingVIn); both are in the source, so
  building the mod does not need it. A change to the passes in `native/smoke_gpu.rs` belongs in `smoke_vk.rs` too. `Pack` is for Vulkan only (pictures of 32 bits a pixel).
- **Tests on a device** (Windows or Wine, a DirectX 12 card or a software one), left out of the normal run:
  `cargo test --release --lib smoke -- --ignored --nocapture`. The FSR test needs `stand-in-loader.c` built as a DLL, named
  in `SMOKE_LOADER`. `SMOKE_PICTURES=<folder>` keeps the pictures of the others. `smoke_on_vulkan` (Linux too, about 8 minutes on a software device) wants Vulkan's validation layer; `wingvins_picture_gets_the_smoke...` goes the whole way with a stand-in for WingVIn.
  Under Wine these need a screen (Xvfb and `DISPLAY`), and the D3D12 ones vkd3d-proton's two DLLs beside the test exe with `WINEDLLOVERRIDES=d3d12,d3d12core=n`.
- **Licence**: gta6-volumetric-drift-smoke itself has no licence, but Volumetriks has parts of it under MIT with its author's yes. What we use comes from there (`licenses/Volumetriks-MIT.txt`).
- **In game 2026-12-29** (0.60.0, short try): the 3D smoke is "as intended". 2.4 to 2.6 ms a picture, 4.5 at most, 2000x832 to 3440x1440; about 29 to 32 game updates a second with and without it. Nothing on grass: on purpose, `Heat` gives none on rough ground (dirt too, he has not checked it).
- **Not in it, ideas**: smoke of the partner's own, motion data for FSR, headlights in the smoke.

## Drift and handbrake (0.31.0, trimmed in 0.33.0)
- **Wheel feel** (`drift::ShiftFeel`, `drift::RearFeel`): added after either force model, scaled by Strength. No game writes.
  `RearFeel` uses hypot(forward, sideways); a car rolling backward over 2 m/s counts as spun.
- **Handbrake by pull** (`handling::HandbrakeTuner`): the game is told "fully on" and its handbrake force (+0xCC) is scaled by the
  pull, in steps of 3%; the stock value goes back 250 ms after the lever is let go. Needs Direct inputs. Works in game.
- **Which wheels lock** (0.71.0, `src/locked.rs`): from the wheel objects the probe reads anyway. Locked = tread at most 10% of the road's speed along the wheel, or under 0.4 m/s. With under 1.5 m/s of road along the wheel (sideways) a locked one stays locked until it turns. The light needs both rears (one may be in the air) and lingers 0.1 s.
  In the log a wheel counts as locked from 0.08 s on, as SLOWED under 70% of the road. No line for pulls under 0.1 s or with the car under 2 m/s.
  Handbrake on = the lever over 2% with Direct inputs, else the game's own word (10 times a second); that word is ignored for 0.3 s after the lever, or it would count a second pull.
  In game (2026-12-31, 4 pulls: Sultan twice, Gauntlet Hellfire twice): the handbrake locks the rears only. "SLOWED" and "THE FRONTS LOCKED TOO" in the first line can come from the foot brake, or from a gap of a few mph near standstill: check the 0.1 s line, which covers only the first 2 s, before blaming the handbrake.
  Known before: 13 "tandem check: handbrake" lines in his logs have the partner's rear tyres going to 0 to 8 mph while the car went on. The notes of the old wheel hunt (CHANGELOG, 0.14/0.15) say the handbrake locked the rears only. No log had the fronts of his own car during a pull.
  Orbit is narrow: with four signs at once the outer two are cut by a few pixels.
- **Slow motion**: one press on, the next off since 0.44.2 (`drift::SlowSwitch`, he asked: hard to hold while drifting). SET_TIME_SCALE, never under 0.2 (0 locks the game's clock). Not used while the game has its own scale.
- **Backfires, left out**: in 0.31.0 no name for the game's exhaust effect was known. Found since (2026-12-25): effect
  `veh_exhaust_backfire` in the asset `core`, started on the bone `exhaust`. Not tried by us; it may have no sound.
- **To check in game**, each is logged: "wheel feel so far ...", "handbrake: follows the lever", "slow motion: on".

## Shelved: clutch kick, imitated boost and anti-lag (0.34.0 to 0.36.0, not in this source; the real pressure came back in 0.45.0, see Turbo pressure)
- **Why**: DrDraxon dropped them on 2026-12-26 after five test runs. In the end it is only added power, which his trainer does too. The source
  went back to 0.33.0. The code and its own notes are in the 0.36.0 source zip (`src/kick.rs`, `src/boost.rs`, `src/native/kick.rs`,
  `src/native/boost.rs`).
- **Revs**: within 0.1 s of the clutch coming back the game drops the revs to about what the road speed gives (7170 to 2229 in 5th). The spin of
  the engine never reaches the tyres, so a real clutch kick is not possible this way, and holding revs up with the clutch in is pointless.
- **Turbo pressure**: none found in VISE's docs or in the car data the mod reads (live memory was not searched). Found since by wheel-bridge (2026-12-27): engine object +0x44, see "Other mods, second look". The boost was the mod's own number.
- **Power native** (SET_VEHICLE_CHEAT_POWER_INCREASE): can be changed every game update, the car follows it. Rear tyres in 5th, +100% for about a
  second: +13 to +15 m/s. In 3rd with +200%: at the rev limiter in 0.2 s.
- **Rear grip** (wheel +0xB00, ground grip): the game puts its own back about once a frame; written from the gearbox hook (about 120 a second)
  ours was there 3 of 4 times, at about 0.1 ms an update with plain writes. 80% less grip alone gave only +5 to +7 m/s at the rear tyres.
  +0xB00 also falls slowly for all wheels on a wetter road.

## Other mods, second look (2026-12-27, read only, nothing run by us; facts, our own code)
Sources: github.com/maruyamajin/wheel-bridge at 5f8866d (GPL-3.0-or-later, needs ViceHook, tested by its author on VODKA), github.com/LoronsoDev/gta6-vise-mods at 84b6147 (MIT, needs VISE). Credit them if any of this is used.
- **Engine object** (ours: part 18 +0xF0, same +0x34 / +0x70 / +0x74): throttle +0x30, torque N m +0x3C, boost gauge -1..1 +0x44 (in every car, only a turbo makes torque with it: over 1.02 of the rated torque without nitro = turbo), temperature +0x68,
  rated torque +0x78, nitro's extra power +0xBC, rev limit factor +0xD0. Part 18: nitro left +0xA4, tank +0xD0, fuel +0xD4. Their `docs/research/CAR-OBJECT.md`, seven cars. Whether a written boost would stay is not known.
- **Weight in a slide**: `src/TrueSteer.h` `tailOut` (rear slip against front slip) and `SlideShare` (0.10 s in, 0.45 s out). Ours: `ffb3.rs`, `understeer` cannot tell a slide from the front washing wide. Data: slip over 1.5 x 6.5 deg in 578 of 593 of his slide readings, front Fy about 5,000 N.
  An own way: in the tail-out case let the fade end at a higher minimum, keep the game's own tyre force as it is.
- **Boost, second look (2026-12-27)**: no code of theirs writes +0x44. Torque over rated at full gas: 0.55 on an empty gauge, 1.39 on a full one (Elegy with turbo). Engine +0xBC is what SET_VEHICLE_CHEAT_POWER_INCREASE ends up in
  (VISE `docs/re-deep/vehicle-physics-controls-1.0.2.1.md`): nitro and our power number are the same lever. No turbo strength field seen in their engine bytes, turbo car against non-turbo. Our `carmap.rs` `drivetrain()` already reads 0x98 bytes of this object.
  Not known: does a written +0x44 stay, does torque follow it, does the Sultan have a turbo.
- **His drifts, partner-data.csv** (229 and 593 readings with 10+ deg of slide): median body slide 44 and 29 deg, front wheels 10 and 13 deg of countersteer, front axle's travel 29 deg further out, so front slip is about 29 deg nearly all the time: the tyres always push out,
  the same size wherever he turns. Worked out on 3.9 Nm, full at 18: 0.18 / 0.26 Nm at 35%, 0.36 / 0.52 at 70%, plus friction 0.20 and damping 0.10 on a quick swing in (friction is only let go when the rim moves the way the force pushes).
- **Their pull on the same readings** (rough copy: full tyre load and grip factors assumed, their default strengths): about 0 where he holds the wheel, 0.55 to 0.87 Nm 10 deg further in at Counter-steer 35%; at 85% 0.6 or more in both places. Their damper (50% of the wheel's own) comes on top.
  If more is wanted later: a lower force while the rim turns in with the tail out (idea, not tried, may shake).
- **Suspension and load (2026-12-27, his two partner-data.csv)**: in slides the low load band at 100% is 0.08 / 0.11 Nm (median), same sign as the rack, and is not cut by Minimum strength; the mid band is 0.02 Nm. Front share of the load 40 to 55%,
  follows braking and gas (correlation -0.6 to -0.8 with acceleration); the tyre force already follows the front load (0.55 to 0.7). Idea, not written: rack x (front load / its resting value) as weight transfer, `+0x2c4` travel speed per wheel as knocks, no steady left-right load.
  wheel-bridge: `src/SuspFeel.h` (one wheel over 0.4 m/s faster than the other = kick to its side, both over 0.25 = thump), `SimFeel.h` `Transfer` (from the change in speed, off by default). Shakes are fixed bursts: landing 10 Hz 0.28 s, nitro 20 Hz 0.24 s.
- **Hands**: `src/DriverPose.h` (`armTo`, `holdRim`, `Paddles`, `Feet`, fingers): one hand at a time lets go and takes hold again; both open when the wheel spins by itself. Could go on top of `hands.rs`.
- **Natives** (gta6-vise-mods): SET_VEHICLE_BRAKE_LIGHTS 0x50DA6AD7E0691AF6 (car, bool, every frame while wanted). GPS route: _HAS_ROUTE_IN_GPS_SLOT 0xA62271C0366ECBA9, _GET_POINTS_COUNT 0x5A9D873E78161EBA, _GET_POINT 0xD60E129B40A3CD50; the slot number is not
  checked by the game, only pass slots set in the mask at [game+0x7BC7E88]+0xC; the junction flags are in the slot's own data (their AutoIndicators.cpp).

## Turbo pressure (0.45.0 to 0.49.0; 0.48.0 ran in game 2026-12-27, 0.49.0 not)
- Engine object: dynamics part (slot 18) +0xF0 -> engine (`carmap::engine_of`, owner link and range checked, 4 times a second). Read plainly in the gearbox hook, at the entry of the player's gearbox update
  (`native/turbo.rs`; every read again checks the part's owner and engine pointer): +0x30 throttle, +0x34 rad/s, +0x3C torque, +0x44 gauge -1..1, +0x78 rated torque, +0x80 revs at its peak, +0xBC extra power. Offsets from wheel-bridge's CAR-OBJECT.md.
- In game (0.46.0, 0.48.0): the game steps on from the written gauge, by 0.04 to 0.05 an update, and never puts its own back. Over 1.0 it does not keep: 1.5 written, 1.0 read. So more than full pressure can only be added power.
- Rules in `turbo.rs` (pure), as of 0.49.0. Anti-lag keeps a level of its own; +0x44 is written whenever the game's is lower, never over 1. Full gas (95%), clutch out: up by 8 a second x revs over those of the torque peak (0.25 to 1), from 0;
  the game does 4 to 5 at good revs, next to nothing at 1000 rpm. Clutch in and gas over 30%: up by 4 a second x revs, to 0.6 x gas. Everything else, half gas included: down by 1 over the bleed-off time (1 to 30 s, 6). Under 0.02 the game has it back.
- Turbo yes: torque over 1.02 x rated, gauge over 0.1, +0xBC at 0, three updates in a row. Turbo no: 60 updates at full gas, gauge over 0.8, revs 0.7 to 1.15 of the peak, never over.
- Added boost: psi / 14.5 x gauge (0..1) x gas, in steps of 1%, added to the menu's power in `tick::power` (SET_VEHICLE_CHEAT_POWER_INCREASE, 4.0 at most together). `power_of` (the partner's copy) gives the menu's part only.
- 1 bar at gauge 1 is an assumption (wheel-bridge's too); nothing in the game says psi.
- Landings, nitrous (`jolts.rs`, called in input.rs after either force model): fronts' contact share 0 for 0.12 s, falling over 1.5 m/s, both down within 0.3 s; `landing_feel.active()` while it plays. Nitrous: IS_NITROUS_ACTIVE, asked every tick only while the setting is on.

## Sim feel: one road effect, the wet, the rear slide, the force meter (0.72.0; ran in game 2026-12-30, "felt real good")

- **In game**: he did not feel the wet shudder at 0.05 to 0.20 Nm (it is halved with the rear out, and he drifts most of the time). Force meter "alright for now". The rest of the strengths stay unless he says otherwise.
- **Notchy on dirt (0.72.0), fixed in 0.72.1 (in game 2026-12-31: dirt and kerbs "fine")**: force-data-0.72.0/. `road_nm` steps: half over 0.065 Nm a round, a tenth over 0.235; the tyre part 0.000 and 0.053. Strongest at 6 to 10 Hz. `roadmodel.py` there rebuilds `Surface` from fl_up and fr_up (correlation 1.0 with the recording), `fix.py` tries the change.
  Suspension speed, not travel, is what jumps; STEADY 0.35 is above what dirt gives (0.31), so it hardly turned down. Not the cause: gaps (17 of 371 big steps), our 8 ms clock (341 against 373 with the game's own times).
  Fix tried: blend by the shaking (0.08 to 0.20 Nm) into two 20 ms low-passes, STEADY 0.25: 419 to 75 jumps over 0.2 Nm in the sum (56 is the floor without the road), kerbs from a quiet road 0.27 / 0.66 / 0.94 Nm at 0.3 / 0.8 / 1.6 m/s (now 0.27 / 0.66 / 1.01).
- **As written in 0.72.1**: `ROUND` 20 ms twice, blended in between 0.08 and 0.20 Nm of shaking. STEADY left at 0.35, not 0.25 as tried: he thinks some would miss the dirt. His recording through the Rust code: 90 jumps, 0.18 Nm on average (now 419 and 0.31). `SHUDDER` 0.50, not halved with the rear out, so up to four times 0.72.0 in a drift.
  In game it is still not felt, or "for a hair, then it goes away", nothing in the Sultan. Why is not known (no log; it only plays past the front tyres' full slip, 1.0 to 1.5 times the peak). He agreed to take it out ("yea"): gone in 0.72.2, `ground_at` with it. The lightness stays.
- **Road feel from the left/right load difference instead (how a sim gets it), compared on the same recording, not written** (`load.py`, `load2.py`): at the same average strength (0.14 Nm, 0.83 Nm per kN) half the steps are over 0.007 Nm and a tenth over 0.039 (the fix: 0.024 and 0.063), jumps over 0.2 Nm in the sum 82 (75).
  Against it: a 1.6 m/s kerb comes to about 0.33 Nm (0.94), worked out with about 15 N per mm from the recording, no kerb in it; loads are missing in 112 of 2497 rows, when a wheel lifts or a reading is torn, and 6 of its 7 hardest peaks are beside such a gap; it goes with the tyre force's quick part at 0.21 (the fix 0.02), so part is there twice. The steering's lever already uses the load.
- **Why**: in his 0.71.0 recording (20 s, over 5 m/s, holes filled) the quick part of the tyre force was 0.12 Nm, of our effects 0.23, unrelated to each other (against each other 43% of the time). On dirt a made-up pattern ran beside knocks from the real suspension.
- **`surface.rs`, Road feel** (`ffb_road`; `ffb_kerbs` merged in with the higher value, profile version 21): suspension speed of both fronts (`Travel`, bridges 2 readings or 30 ms), `Glide`, high-pass of two 50 ms filters, 1.6 Nm per m/s side against side, 0.8 for both, tanh up to 1.2 Nm. A falling wheel counts half in the side part: the high-pass swings back after a hit, harder than the hit (0.79 against 1.04 Nm in a test).
  Slow turning down to about 0.35 Nm over 1 s of shaking. Nothing made up. Setting 100% = these numbers, strength on top.
- **Wet** (`WetRoad`): `how_wet` from wheel +0xB00, 0.97 dry to 0.78 fully wet, only when the road's own wetness (+0x0AB46220) is over 0.03 and the wheel has no bump flag. Logs: 0.98 at 1%, 0.95 at 10%, 0.92 at 12%. Share left on the front pull: down 45% at 100%, 70% at most, beginning at 60% of the full slip angle on a fully wet road. (The shudder of 0.72.0 is gone since 0.72.2.)
  Rain wets the road slowly (rain 1.00 with wetness 0.07, 0.46 three minutes later), so little happens at first. Ground wetness 100% gets there within 3 s.
- **`drift::RearFeel`**: Nm, from how far the rear slips and how fast that grows. 0.70 Nm at most going out, 0.12 standing.
- **All effects** (`ffb_effects`): engine, shifts, landings, collisions, flat tyres, nitrous. Not the Sim feel page.
- **`meter.rs`**: red from 98% of the wheel's force, or when the steering force alone was cut off at its limit; held 1 s; marks 4 s; the soft lock is left out. A strip of 16 units under any gauge (`dash::METER`, `overlay::plain_meter`).
- **Water per tyre is no longer read**; where it is: see "Kerbs, water and weight transfer" below.
- The Nm are ours, to be tuned from his words and "road feel:", "wet road:", "rear slide:" in the log.

## Road and ground, the tug, the filled-in force (0.67.0; the road part was replaced in 0.72.0)

- **Why the ground was nothing** (worked out from the code, his 0.66.1 log and profile): `0.35 x roughness x ground_at` has a mean (rms) of 0.30 x 0.35 x 0.85 = 0.09 Nm; his "steering force" lines say 0.15 to 1.10 Nm. Roads have bump size 0, so nothing. Suspension speeds under 0.35 m/s never made a knock.
- **`surface.rs`**: `Fronts::up` of both fronts, glided between readings, minus everything slower than about 3 Hz (two filters of 50 ms: a flick from drift to drift leaves under 0.1 Nm). 1.6 Nm per m/s left against right, 0.8 for both together, 0.5 Nm at most.
  Loose ground: 1.0 Nm x roughness (+0xb14 / 0.2, per front), layers 2.5, 0.9 and 0.45 m, each gone between 16 and 28 bumps a second. The Nm are ours, to be tuned from "road and ground:". It left `ffb3.rs`; the setting is still `ffb_road`.
- What the suspension does on GTA VI's tarmac was never recorded by us; wheel-bridge has up to 0.3 m/s between the fronts in ordinary driving. "the front wheels moving 0.0xx m/s by themselves" in the log says it. Near 0: the game's roads are flat, and only a made-up texture could help (0.24.3 had one, he had it removed).
- **`tug.rs`**: wheel +0xb44, right after the sideways force. wheel-bridge has sideways and lengthwise side by side in the car's own table (O+0x30, O+0x34, 0x10 a wheel); that the wheel object has the same order is NOT proven. `Check` compares the sum of four over the mass with the
  car's speeding up: 200 readings with gas and brake, fronts within 0.15 rad of straight, correlation 0.85, size 0.5 to 1.7. Runs whether the setting is on or not, three tries a start. +0xb48 and +0xb54 are only logged. The sign comes from it.
  2.2 Nm for a difference as big as the front's weight, 1.2 at most, a quarter of it in a slide.
- **`Glide`** (`v3_glide`): only the rack; damping, parked weight and soft lock stay instant. It adds up to one reading of delay. Sim steering's calm middle (`trail::calm`) was tuned without it: watch for a rim that swings by itself on a fast straight with the hands off.

## The beat (0.68.0, `src/beat.rs`; not run in game)

- **Found in the 0.67.0 code and his WingVIn logs of 2026-12-30:** 118 rounds/s, 45 to 78 forces/s driving. Three causes: `sleep(period - work)` kept each oversleep (about 0.5 ms); `MIN_INTERVAL` 8 ms in `ffb.rs` and `last_read` 8 ms in `carmap.rs` were as long as the round, so an early round skipped; `MIN_CHANGE` 0.003.
- A made-up drive through both ways (Python, not in the source): old 88 forces/s with 15 tyre looks a second skipped, new 117 and none; the time between forces for the slowest 5% 17 ms before, 9 after. The real log was lower than the old model, so something else may hold some back: the new log line counts it.
- **Do not fix the grid alone:** with exact 8 ms rounds and the two 8 ms limits left in, it gets worse (69/s). Any "at most this often" inside the round goes by `beat::AT_MOST` (6 ms).
- `Beat::rest`: next beat = last due + period; already past: 1 ms of sleep and a new grid.
- Rust's `thread::sleep` uses Windows' high-resolution timer since Rust 1.75. An older Rust gives 1 ms steps.
- Thread priority HIGHEST (`hurry`). If a weak PC stutters with it, that is the first thing to take out.
- `FfbDriver::apply` sends at most one of spring, damper, vibration a call; `silence` still sends all at once. `check_one` every 250 ms; one found stopped starts all that stopped.
- **Read for growth over a long session** (every list and map in the device thread, hooks, overlay, smoke): all have a limit or are emptied; nothing found that grows. His 21 minute log agrees: 1.2 to 1.4 ms a round from start to end. Memory use itself was not measured.
- Left as it was: the plain gauges and the menu repaint 20 times a second while shown; a dashboard is still drawn 30 times a second, only not handed over unchanged.
- The game gives a reading every 21 to 38 ms, and in hitches 100 to 200 ms: that is the game, no beat of ours changes it. Fill in the force bridges the first, not the second.
- Not done: waking the thread at the game's tick, to save up to 8 ms. When in the frame the tyre forces are written is not known.

## Notchy force (cause found in his 0.71.0 recording, fixed in 0.71.1, not run in game)

- **Holes in the tyre force** (force-data-0.71.0/, 2026-12-30): `from_tyres_nm` goes to 0 for one row and back, 70 times in 20 s, 68 of them exactly one row. Two kinds: +0xB40 reads 0 while load and slip stay; or +0xA0 (contact) reads 0, then load is NaN and slip 0 too. `car_age_ms` at them is 8 to 17, median 14: the end of the game's update, so it clears both while it works them out anew and our thread reads in between.
  Rows read on the game's own thread have none (partner-data of 0.44.3 and 0.44.4: 0 in 4189), so it is the reading from another thread. The same unguarded reading is in every version since 0.20.1; until 0.67.0 some readings and forces were skipped, so fewer holes will have reached the wheel. Not measured.
- **Fix (0.71.1, `holes::Keeper`, in `Probe::bridge`)**: all four wheels, contact, load, fy, the numbers beside it and both slips together from the last whole reading; 2 readings, 30 ms at most. The suspension (`Travel`) still gets the raw contact: its own rule drops a torn reading. A wheel read that fails as a whole clears the force only from the third in a row.
  `holes::Check` watches the force as sent (over 0.3 Nm, under a quarter, back to three quarters within 3 rounds). His recording run through both: holes in the sent force 39 -> 1 (a shift thump), steps over 0.5 Nm in the tyre force 76 -> 2.
- **In game (0.71.1, Hellfire, effects at 0)**: he thinks the notchiness is gone. `Tally::gone` came 10 to 54 times in 30 s, bridged 5 to 10% of rounds (each real lift adds two bridged). Most likely the inside front unloading; if a force-data.csv shows a LOADED front (over about 1000 N before and after) at 0 for 3 to 5 rows, MOST and LONGEST are too short. `Check` is blind to the loss of one front (needs a fall under a quarter).
- **Road and ground, still a bit notchy (0.71.1 log 3)**: `Travel` resets on a torn reading (contact 0), `Surface` then glides to 0 and back over some 30 to 50 ms. In the 0.71.0 recording the steps of `rest` next to torn rows were 0.049 Nm (median) against 0.026 elsewhere. With made-up movement: 3.5% torn readings put 0.024 Nm of error on 0.094, timing by our 8 ms rounds only 0.009, and no false kerb knocks. So it is real but small.
  Bigger: on loose ground `Surface::loose` (made up, 8 to 13 turns a second, about 0.25 Nm at a roughness of 0.85) runs beside `RoadFeel::kerbs` (real bumps, 108 knocks in 30 s, full size from one round to the next), and the tyre force has the load in it as well.
- Any new number read from a wheel object needs the same care: read it through `bridge`, or on the game's thread.

- **0.71.0, not run in game:** `force_rec.rs` is the row per round (menu: Force details, Record the force; `force-data.csv`). To look for in it: how far `from_tyres_nm` jumps per game reading on a straight, whether a value shows for one row only (a reading in the middle of the game's update), whether
  `sent_nm` follows `total_nm`, how the tyre force behaves parked. Written on a thread of its own; its log line gives the jumps while driving.
- **Parked weight since 0.71.0:** the damping counts only while the spring pushes the rim the way it turns (`back`). On a made-up light rim, 10 ms late, 200%: the old one shook by itself (1.1 to 1.4 Nm), the new one did not.

- With every effect at 0 the wheel gets the rack plus `trail::calm`. The rack is held between game readings (19 ms in his 0.70.0 log), so between them it does not answer the rim: a staircase, felt as detents.
- Size, Caster 12, full force at 28, 3.9 Nm, from partner-data 0.44.3 and 0.44.4 (Sultan, only 21 rows under 2 degrees of slip): 0.037 to 0.047 Nm per rim degree near straight.
- A made-up rim movement (Python, not in the source) through 17 to 21 ms readings and 8 ms rounds, 60 degrees at 0.7 Hz: held 51 mNm rms off the smooth force and 17 ms late; `Glide` 27 and 27 ms; following the rim 20 and 3 ms; still 27 with the stiffness 40% too low, 31 with it 40% too high.
- **Following the rim was already tried:** Delay fill, 0.21.2 (near centre only, over 5 m/s), out in 0.22.1. Its check in his log: next reading missed by 2135, 2231, 2219, 1621 N filled against 2214, 2258, 2208, 1700 held. The made-up rim above takes the force to follow the steering alone; the game's does not. Do not write it again without a recording that says otherwise.
- That check also says how much the force changes from one reading to the next: about 2000 N in that drive (slides included), some 0.4 to 0.6 Nm at Caster 12 and full force at 28. The load is steady meanwhile (50 to 80 N off the line, partner-data).
- **Parked weight before 0.71.0 was no clean test of the base:** `scrub` = (spring up to 0.25 Nm + damping 0.05 x stiffness x rim speed, up to another 0.25) x setting. At 200%: 0.5 Nm while the hand rests, 0.8 at 20 deg/s, 1.0 from 33 deg/s. Uneven turning is felt as letting go and catching. With a light rim and 10 ms of delay it can also shake by itself on paper (1.2 Nm swing), not at 4 ms.
- The game's tyre force is not faded out when standing (only the stand-in is), and the log's averages leave out under 1 m/s, so what it does parked is not known. In his parked log Cornering for full force was 28, later 10 (2.8 times as strong).
- Clean test from the menu: Parked weight 0 (only the game's force is left), then 200% with Parked: builds up at 0.01: a soft spring, 0.003 Nm per rim degree, 0.5 Nm at 158 degrees, under 0.002 Nm between two rounds, next to no damping.
- Not known: noise in +0xB40 itself on a straight, whether a reading can fall in the middle of the game's update, the R3's ripple under force. The recording is for the first two.

## Kerbs, water and weight transfer (0.46.0; kerbs replaced and water removed in 0.72.0)
- **Water per tyre**: wheel +0x139c (u32) = the name of what it stands in, `joaat("Puddle")` 0x600D74FE is a rain puddle, 0xCADD9676 "water"; +0x13d8 (f32) = metres of open water. From kipavy's `docs/research/research-weather-water-detach.md`,
  who saw both in the running game (VODKA, 2026-12-16: fronts first in rain puddles, 0.04 to 2.2 m in the sea). Same wheel object as ours (+0x128, +0x13c, +0xbbc agree). A puddle has no depth there; a 64x64 puddle map round the player
  (game+0x84DB974, 15 m) has one, but which way it lies is not proven, so it is not used. On jaxe the name comes up too (his 0.46.0 log, 4 puddles), and the ground grip +0xB00 stays the same in a puddle (0.98 before and in it).
- **Travel speed** (`road_feel::Travel`): time since the last CHANGE of +0x2c4, not since the last look. Up to 0.45.0 a frame's movement (25 to 40 ms) was divided by 8 ms and anything over 3 m/s dropped: kerbs were lost. Only the unused v3_suspension took it.
  0 with the tyre on the ground is a torn reading. Over 6.5 m/s the game has put the wheel somewhere.
- **Kerbs and bumps**: speed up minus its 0.25 s average (the body). Left against right over 0.35 m/s: 0.6 Nm per m/s, 1.2 at most, toward the side that hits. Both over 0.30: 0.5 Nm per m/s, 0.8 at most, one way and back. Holds 50 ms, gone at 130.
  Thresholds from wheel-bridge's drives (fronts differ by 0.3 m/s in 97% of normal driving, 1.5 to 2 at kerbs). The Nm are our choice, to be tuned from his log.
- **Landing**: `jolts::Landing::settling()` is true from the first wheel down to the end of the thump; knocks are left out then (counted in the log). With Landings at 0 it never is, and the knock takes the landing.
- **Water in the wheel**: drag 0.5 for a puddle, up to 1 at 0.3 m; tug 1.2 Nm x (right - left) from 20 m/s, 30% of it left after half a second, 0% in a slide; ripples 0.3 Nm. Our choice too.
- **Weight transfer** (`road_feel::Nose`, in `ffb3.rs` on the rack only): 1 + 2.5 x (front share / its share at steady speed - 1), 0.5 to 1.6. In a slide the part over 1 is taken out. Why 2.5: in his partner-data.csv the share is 0.90 of steady on the gas,
  1.16 on the brake, 0.93 to 0.98 in the middle of his slides. The old left-right setting (v3_load_low, Body roll) is gone since 0.50.0.

## Tandem partner and drift score (0.37.0 the first step, 0.37.1 its own driver and car, 2026-12-26; 0.37.1 ran in game once)
**0.55.0, steering help (not run in game)**: `Redrive::step` is new. His recording gives angle (capped near 34 deg), course, turning, speed, pedals, handbrake, gear; his `front` is NOT used any more.
- His data, 12,000 csv rows of Elegy, Coquette, Sultan, the game's tyre rule: side slip = speed across / max(rim, road speed); slip along = (rim - road) / road; force = grip x load along the two together, full from 6 to 7.5 deg on, no drop after it
  (grip 0.94 / 1.02 / 1.14). In the all-wheel cars the front rims spin along with the rear ones, so the same push across needs 25 deg and more. Turning weight about 3 m2 x mass, twice a textbook car.
- Steering: push the fronts must give (to hold against the rears + for the turning that is missing), turned into a slip angle by that rule and the front rims' spin, on top of where the front axle goes. `carmap` wheels are read every update while the mod drives.
- Two tables, `REAR_DRIVE` and `ALL_WHEELS` (from 3% front drive). Searched on fitted models, tools and models in `partner-tuning/` in the project folder (not in the source, he wants code tests only and tests the driving himself).
- Gear: his, from standing one by one up to it, a lower one when the revs fall under a fifth to half of the top ones (`gearbox::partner_revs`, top from xmm3 of the gearbox update). Clutch of the recording from about 80% of the recorded speed on.
- The brake goes off before a wheel locks. Inside of the line without the angle it points where it goes instead of further in.
- `unstuck::WEDGED`: under 1 m in 2.5 s of backing up = wedged: one try, then put back 10 m further on, and the game's driver does not take over for that.
- Log: "partner's steering help: ...", "partner's slides: the game's own help wanted to add ..." (`last_step::help_report`, xmm3 of the last steering step, over 15 deg of slide). Open: does the game's own help run for a car with a driver of the game's.
- Weak spot in the models: his 475 m Elegy lap, the corner about 57 m in, where he is at 74 deg himself.

**Stuck beside the line (0.44.4 in game, 2026-12-27)**: both laps it hit something near x -6672.5, y 2607, 705 m into his 743 m lap, 2.9 and 3.1 m inside his line, where 3 m was allowed (`Freedom` open 2, vary 1). Lap 1 it glanced off, lap 2 it stood on full gas 4 m off the line. Whole run: 0.65 m off in the middle, 2.9 m at 95%.
**0.44.5** (not run in game): `Freedom` 0.5 and 0.5 on a lap. Simulated: half as far off in the middle (1.2 to 0.8 m), hardly less at the far end (95%: 4.2 to 4.0 m, that is the car sliding, not the allowance), no more drifts lost. A stronger pull to the line gave nothing.
`src/unstuck.rs`: under 1 m/s for 1.2 s (2.5 s before it has rolled): backs up 5, 8, 11 m, nose to the line beside where it got stuck, handbrake, then steers to a point of the line 5 m ahead, then `Hands::Back`. After three tries `gave_up`, put back on the route.
Reverse: gas input under 0, as `mapper::direct_write` does for his own car; gear 0, so the limits stay the game's; the engine's gas is NOT put in by the mod then. The foot brake is not used at walking pace: it backs a standing car up. In the csv who = partner_free, ask_gas under 0, gear -1.

**The start line of a lap (0.44.3 in game, 2026-12-27)**: `Recorder::finish` sets the speed of the points before the first one as fast as the end to the end's speed; heading, slide, gas, clutch stay those of the pulling away. Slide jumps from 29 to 0 deg over the seam.
Lap 1: `front = sure * recorded + axle(v, slide, yaw) + correction`, with sure = 0 the correction is held to 1.3 peaks (8.5 deg): the first row (2.7 m/s, slide -18, yaw -35 deg/s) gives -0.36, exactly what was asked. What began the turn is not in the file.
**The cure, 0.44.4** (in game 2026-12-27: works, never lost, 100% on the recording): `Recorder` goes on past the start (`round`), compares each new point with the first pass beside it (`beside`: 2 m/s, 10 deg, 3 m, same gear) and ends at the best place, after 150 m at most or 15 m away from the first pass. The lap is cut there, what is left between the two is spread over the last 30 m, and what came before is `Route.run_up` (own open path with 80 m of the lap behind it). The partner drives `run_up` once, then the lap; in the csv `along` is negative until then. Stopped right at the start: no second pass, so it slows down to how it began.
`Redrive`: under 8 m/s the front wheels point to where the line goes; from 5 to 9 m wide, not coming back, off the gas and down to 80% (4 to 7 m and 65% cost 6 to 9 of 120 simulated drifts, this none). Game's driver when lost: 10 m/s at most while over 4 m off.
On a made-up lap with a drifted start line the simulated car does show the fault (lost 20 to 28 m into lap 2, 12 m wide, as in game): 1 of 32 with the old recording, 32 of 32 with the new.
The simulated car can NOT judge his real route: it loses it in nearly every try, with or without a cure, where the game's car does it within 2.6 m. Fit it to partner-data.csv first.

**0.44.3, in your gear** (ran in game 2026-12-27, the gear is held):
- `How.gear` (1 = first, 0 unknown; neutral keeps the one before) and `How.clutch` (0..1 pressed, the bite as the share it holds back). `Redrive` asks for the gear from 60% of the recorded speed on, until 35%; slower, the automatic picks.
- `gearbox::partner_gear` / `partner_limit`: both limits on the gear for the length of the partner's gearbox update, never reverse, inside the game's own limits, put back on return. Clutch: drive state 3 or 4 after the
  update, the game's own back at the next one's entry; `DRIVE_SAVED` has one place for your car and one for the partner's.
- Past 45 degrees (`DEEP`) half of the rest. Over 24 sets of recordings: 1299 of 1440 tries without, 1337 with it; a hard stop at 45 degrees gave 1330.
- Taking over again: under 30 degrees recorded over the next 20 m, or 2.5 s on the line.
- `native/trace.rs`: `partner-data.csv` in the mod's folder. who = you (recording), partner (the mod drives), partner_back, partner_game (the game's driver; gear and rpm are the last seen). Radians, m/s, N; heading, yaw, front, rec_slide and rec_* positive left,
  side positive right. The front angle of the partner is up to 0.1 s old, ask_left x lock is what went in. Use it to fit the simulated car to the game's: tyre force over slip and load, and torque per gear.

**Why the partner still loses the deepest slides (0.44.2 in game, 2026-12-27; not proven)**:
- "wheel feel so far: N shift thumps" stays the same through all three of his recordings: one gear, manual. The partner's gearbox is the game's automatic, with its own shift time and torque cut.
- To hold it in a gear: in `gearbox::update_entered_body` the partner's branch sets the gas only; the limits +0xD8 / +0xDC on the wanted gear for the length of the update, as manual does for your car.
- Experiment: `tandem-sim/redrive-gears-experiment-0.44.2.rs` (exp_box: gears; exp_rejoin: taking over at any point), a copy of `src/redrive.rs`, not part of the source. Its automatic (shift points, 0.25 s cut) is a guess.
  One gear too low is worse than one too high. Steering at 4 rad/s instead of 8 changes little, at 2 it fails.

**Why the partner spun (0.44.1 in game, 2026-12-27), fixed in 0.44.2 (not run in game)**:
- His front wheels in slides over 25 degrees: median 44 degrees off the front axle's direction, countersteer about 0 (78 motion lines, six logs). `Redrive::step` adds that as `recorded`, then limits the correction to `most = 1.3 * kind.peak` (8.5 degrees at a grip peak of 6.5). Around 44 degrees the front tyre is past its peak, so 8.5 degrees change nothing.
- Fix in 0.44.2: `most = CORRECT * kind.peak + (sure * recorded).abs()` (CORRECT = 1.3); gains as they are. In the search 237 to 498 of 504; in the kept test 19 to 112 of 120, weakest at 10% front drive (10 of 15). A fixed 4.0 x peak gives 493 there; dropping his scrub (clamping `recorded`) makes it worse, so keep it.
- Tyres: `Route.drift_tyres` (`None` before 0.44.2 = the menu's switch decides). Read twice a second while recording by `carmap::reduced_grip`: part slot 12, +0xFC bit 0x20, owner checked at +8. It sees
  any mod's drift mode, not only ours. 20% less grip than recorded: 20 of 42 before, 39 with the fix; 30% less: 12 of 42 even with it.
- `Path::front_agrees` is no test of the sign: a driver who hardly countersteers gives 0.35 to 0.6 with the right sign. The turn check while driving is the real one.
- The experiment (a recording driver who holds the wheels short, tests exp_slip and exp_fix): `tandem-sim/redrive-spin-experiment-0.44.1.rs`, a copy of `src/redrive.rs`, not part of the source.

**0.44.1, left and right** (ran in game 2026-12-27, the partner is steered by the mod):
- +0x12bc was taken as positive right; nothing had ever checked it (the lock meter takes the size only). His log: 0.4 left through the last step, 135 of 135 calls in mode 1, wheels at "-26.8" after our minus sign, so
  +26.8 in the game: 67 degrees of lock, as his own car measures (62 to 70). The last step is the same function for every car and left positive on his own car, so the car did go left and the reading was wrong.
- `carmap::angle_left`: the sign is measured with the lock on your own car (applied steering against angle), left positive until then; the "steering lock" line says which. `Wheels.front` in native/tandem.rs is left positive now.
- `Route.front_left`: missing in files of 0.42.0 to 0.44.0, whose `how.front` is swapped; `right_way_round` turns it at loading (the file stays as it is). `front_agrees` = share of points where the front wheels point where the front axle goes, in the log.
- `reins::Turns`: rolling at 3 to 15 m/s under 6 degrees of slide, wheels over 0.1 rad: 0.4 s in a row the same way as the yaw = right; 0.7 s the other way = the game's driver for the rest. `reins::Stop`: speed over the first press of the brake.
- Known in game now: the last step runs for a car with the game's driver in mode 1; the gas arrives (0.00 off). Not known: brake, handbrake, whether it holds the slides.
- Simulation: slides of 44 degrees (his recording's average) as well as 32: 75 of 75 each.
- Not recorded: the clutch. Gas pressed while he held the clutch is gas for the partner too.

**0.42.0, driving like the recording** (first run in game 2026-12-27, see 0.44.1):
- `src/redrive.rs`: the recording's inputs as they were, plus corrections. Front wheels: where the front axle goes + what the recording had on top of that + the
  missing turning. Gas: the recorded, + missing angle, speed and turning. Brake: the recorded, + too much speed. Handbrake: where the recording had it unless the angle is
  there already, and a pull of up to 0.5 s when a slide should have begun and did not. Gains for a front share of 0, 0.10 and 0.24 (searched in the simulation), mixed between.
  Pulling away: the recorded slide comes in with the speed (nothing under half of it). Under 2 m/s no brake (it would reverse) and at least 40% gas.
- Freedom: open route 0.5 m uncorrected; lap 2 m uncorrected and a line that wanders 1 m, speed by 2%. Lost: over 100 degrees, or 12 m off.
- `native/reins.rs`: the ways in. Steering `last_step::set(1, ..)`; gas at the gearbox's update (`gearbox::set_partner`, xmm1); all four by SET_VEHICLE_CONTROL_INPUT_FLOAT each tick,
  with every other write of the four inputs into that car's component zeroed in the raw steering hook (`steer::PARTNER_COMP`). Everything ends by itself 100 to 250 ms after the last tick.
  Checks: steering 40% left for 1.3 s during the count (front wheels' angle; gives the lock), once more for 0.45 s while it rolls; the handbrake at the first pull of
  0.25 s or more (rear tyres' speed). After a run the inputs are zeroed for 120 ms.
- The game's driver keeps getting orders (a driver without one brakes), 8 m/s faster than recorded while the mod drives, so nothing of his brakes.
- Recorded per point (every 2 m since 0.42.0, `how` in drift-route.json): heading, turning, front wheels' angle (left positive), gas, brake, the most handbrake since the last point. Pedals from
  the wheel (`tick::CTRL`) with direct inputs, else the game's input values. Clutch and gears since 0.44.3 (see above).
- Simulation (a textbook car, `cargo test it_drives -- --nocapture`): five front shares by fifteen conditions (grip -8 to +6%, power -20 to +30%, one to three updates late, 25 to 60 updates a
  second, loose, 90 and 105% speed, from standing), all 75 through; mostly 0.5 to 2 m off and 3 to 10 degrees off. The game's car is not that car.
- The aim for the game's driver: speed²/16 + 0.3 s + 2 m, 10 to 45 m, from the ORDERED speed, less in bends (2.5 m of corner cut at most).
- Not known in game: which mode the last step gets for a car with the game's driver, whether brake and handbrake arrive, whether the gains fit the game's tyres. The log has a line for each.

**The code.** Rules, plain and tested: `src/score.rs` (points), `src/tandem.rs` (route, checkpoints, where to drive next), `src/redrive.rs`. Game side: `src/native/tandem.rs`, from the tick, through natives and, for the partner's controls, the mod's hooks; no writes into game memory. Menu: page "Score & partner"
(`tune.rs`, a new row kind `Button`, `Action::Tandem`). Screen: `overlay::live`, two lines of their own beside the messages.
- **Score**: 100 points a second at the full angle and 45 mph. Runs from 10 to 75 degrees over 7 m/s while a rear tyre slides sideways at 1.2 m/s
  or more; lives through 1.2 s of gap. Lost past 100 degrees, or when 3 m/s go in one update at over 30 m/s² (tyres manage about 12). Game time, so slow
  motion does not pay more. The front share is the larger of the wheels' (+0x8) and half the handling's number, so rain does not move the target
  (a Sultan's wheels read 24% dry, 10% wet; the handling stays 0.48); fronts at 0 count as rear drive whatever the number says, unless the game drives them (0.42.0).
- **Route**: a point every 2 m (4 before 0.42.0) with speed and slide; closes into a lap within 10 m of the start going the same way after 150 m; ends after 5 s standing.
  A lap's pulling-away speeds are raised to the speed it came round at. Saved by the device thread as `drift-route.json` in the mod's folder.
- **Partner, "Copy of your car" off**: the car you got out of last (60 m), else the nearest that no script holds (25 m). Driver: who sits in it, else the nearest walking person that is
  not a mission's, not shop staff (IS_PED_USING_ANY_SCENARIO), not dead. Both are held with SET_ENTITY_AS_MISSION_ENTITY, looked after four times a second (the
  script it was taken in may end), and given back with SET_ENTITY_AS_NO_LONGER_NEEDED (a pointer to a 16-byte aligned handle, which the game zeroes).
- **Run on jaxe (0.37.1, 2026-12-26)**: making works. Thread block through the loader's helper (slot 29), car token 45309, person token 43802, car there in 0.1 s, person in 0.3 s, 175 parts all on, both deleted at the first try. Whether they can be seen is not proven: no log line for it.
- **Made driver and copied car (0.37.1)**: plain part `src/make.rs`, game side `src/native/make.rs`, steps in `native/tandem.rs` (`Making`, `further`, `seat`, `dress`, `clear`).
  From VISE (MIT): `docs/re-deep/entity-lifecycle-1.0.2.1.md` 2 and 3, `core/include/vise/script_task_tokens.hpp`, `plugins/vise-menu/src/title_tls_decode.hpp`, `scarlett_runtime.cpp`,
  `garage_menu.cpp`. It says 390 people and cars in 6 minutes, none failed.
  - Calls: _CREATE_PED_OUTFIT_VARIANT 0x84FAC91ED5FE7B56 and _CREATE_VEHICLE_FROM_SETUP_ASYNC 0xE964952958DEF7B3, 14 cells each, the last the token: the place of the result's
    type (person 0x50C400F33D4A0D55, car 0xB160382E3F59FF92) in the list of the script that runs now. There is no check in the game: a wrong one crashes it. So it is looked up in
    that list (about 46,000, 4096 an update), checked again where it was found right before the call, and without it nothing is called.
  - Way to the list: thread array gs:[0x58], the game's slot, block +0x1478 = script, its vtable +0x20 names the program, program +0x144 count and +0x148 ranges of 24 bytes
    (module, 0, first, end), module +0x30 records of 0x88 bytes, hash at +0x10. The slot: _tls_index +0x06E08B2C, or a loader's helper called at +0x0381A1EC (VODKA, Tequila, larp
    rewrite it). What jaxe does there is not known: the log says "the game's thread block is in slot N", or the 9 bytes it found. A script whose list lacks the type is passed over;
    after 15 s it gives up. VISE then lends the script another program's list by writing into the game: not done here.
  - The answer is a task: status u8 +0x12 (5 done), error +0x20, the new handle +0x28. Held with +0x0381A110 (4 cells, task) and let go with +0x0205D410 (4 cells, 0), both checked by
    their first bytes. The game moves it: found again through block +0x1470 heap, +0x1610 slots, +0x161C slot size, index (handle >> 4) & 0xFFFFFF. A task that is no longer wanted is
    still asked after until it is done, and what comes out is removed.
  - People arrive hidden: SET_ENTITY_VISIBLE and SET_ENTITY_ALPHA 255. Driver: cs_lc_racer_01 to 06 (Kerosene's list, MIT; looks not seen); else someone from the street.
  - Looks: GET_MOD_ITEMS_ON_VEHICLE 0xA94B764BC661FD57 (about 140, paint and engine parts too), REMOVE 0xBAF45734DD937C4E and ADD 0xF8D9720AB9633C40, 8 an update from 0.4 s after the
    car is there, read again 1.5 s later, three rounds at most; then the dirt. Plate and damage are not copied.
  - Removing: DELETE_PED, then DELETE_VEHICLE once nobody sits in it (pointer to an aligned handle, SET_ENTITY_AS_MISSION_ENTITY first). With you or anyone in it the copy is left to the game.
- **Driving**: TASK_VEHICLE_DRIVE_STRAIGHT_TO_POINT every 300 ms, at the recorded speed (how far ahead: see 0.42.0 above), braking at 4 m/s² for slower places ahead.
  Standing: TASK_VEHICLE_TEMP_ACTION 27 every 1.5 s, since a driver without an order brakes harder and harder. Put down 12 m or more from your car with
  SET_ENTITY_COORDS_NO_OFFSET and SET_ENTITY_HEADING (radians, 0 is +y), 0.3 m up. Waits when you are over 200 m away, until 80 m. Put back when it stands
  6 s or is 35 m off, three times at most.
- **Stuck at 14 mph (0.41.0, in game; aim changed in 0.42.0)**: with the point 0.9 s of its own speed ahead (6 m at least) the driver settles where it can stop for a point 6 m away, 13 to 14 mph on
  five legs of 70 m, whatever speed is ordered. VISE's 10 m/s had the point 1 s ahead of the TARGET's speed. The point's distance must come from the ordered speed.
- **Front drive read as 0% (0.41.0, in game; since 0.42.0 a 0 on driven fronts is not believed and read again)**: wheels' +0x8 gave 0 for the fronts of a parked Sultan with the engine off, once; 24% on another day and on the copy. The driven flags
  (+0x1198, 0x10) said yes for all four at that moment.
- **Tests**: `native/tandem.rs` has a small stand-in for the game (its natives, people, cars), so the whole run is tested on Linux. `mod parts` holds what is read from
  a car's memory; the tests put their own in its place.

**What was found before it was written:**
Source of the calls: VISE's docs for 1.0.2.1 (MIT), `docs/re-deep/vehicles-driving-traffic`, `ped-flags-anims-tasks`, `entity-lifecycle`. "Seen" = its authors ran it in game.
- **Drive orders**: TASK_VEHICLE_DRIVE_TO_COORD 0x9A6288581D5D55D0 at 0x044C9120 (ped, vehicle, vec3, speed m/s, mode 0, an unused cell, flags,
  stop range, straight-line distance). TASK_VEHICLE_DRIVE_STRAIGHT_TO_POINT 0x69A0F5D6F7600D04 at 0x044C9390 (ped, vehicle, vec3, speed, 2.0, 0,
  false): seen, given again every 300 ms it followed a point round a 15 m circle at 10 m/s, 1.2 m behind. TASK_VEHICLE_TEMP_ACTION
  0x4CC61ED63BD62311 at 0x044CA420 with 27 brakes to a stop: seen. Traffic's flags are 0x104083 (stops for cars, people, lights): leave out 0x80 for lights.
- **Driver**: SET_DRIVER_ABILITY 0xFBD03A3C4E6A0057 at 0x04BD6770, SET_DRIVER_RACING_MODIFIER 0xF15B4D68212A50A5 at 0x04BD6890 (ped, float), not
  seen in use. A seated driver without an order brakes harder and harder: always keep one on.
- **Reduce grip** (Drift tyres) takes any vehicle, so it works on a partner's car too.
- **Making a driver or a car**: async calls (_CREATE_PED_OUTFIT_VARIANT, _CREATE_VEHICLE_FROM_SETUP_ASYNC) need a type token of the running
  script. A wrong token crashes the game. SET_PED_INTO_VEHICLE 0x61E3F9C208A4F29D at 0x04BF8EA0 seats at once. Do not park and reuse entities (crashed 3 of 3).
  DELETE_VEHICLE crashes on cars the game made unless SET_ENTITY_AS_MISSION_ENTITY came first. GET_VEHICLE_STEERING_ANGLE crashes on a car with no driver.
- **Our inputs into another car**: SET_VEHICLE_CONTROL_INPUT_FLOAT takes any vehicle. VISE's notes disagree: once only with the override on, later without it
  while a ped sat at the wheel. The game's driver will write its own inputs beside ours, as it did for the player's car (the last one wins, about half the
  time), so the raw steering hook (game+0x5299ca0) should carry them: a second component next to PLAYER_COMP, and the gas, brake and handbrake keys.
  That also acts in the same frame, which matters (below).
- **Reading the partner**: `traffic.rs` lists nearby cars (place, heading, speed); `carmap::wheels`, `drivetrain` and `handling` take any vehicle object.
- **Simulation** (`tandem-sim/`, a textbook car, not the game's physics; five bends of 22 to 60 m, about 36 mph). Driver: front wheels to where the
  front axle is going plus a turn-rate correction, gas by missing angle and speed, a handbrake pull to start each slide. Tuned per car, 25 updates a
  second, one late, 40 runs each: rear drive 40/40 at a wanted 35 degrees; 10% front 38 to 40; 24% front (Sultan as measured) 26 to 40; a true 48% front 0/40.
  Angle held in runs that mostly finished: rear drive 31 to 35 (lock 42) and 34 to 49 (lock 75); 10% front 30 to 45; 24% front 22 to 29 at either lock.
  One tuning across cars of other weight, power and grip: 14, 49 and 32 of 60 (0, 10, 24% front). Two updates late: 4, 18, 14 of 60. 18 a second: 1, 24, 20.
- **Slides in his logs** (the 5-second motion lines, 10 to 75 degrees, over 7 m/s): rear drive 87 readings, all-wheel drive 82. Average angle and mph: Futo 23 at 36,
  Cypher 36 at 33, Gauntlet 24 at 34, Elegy 42 at 24, Sultan 29 at 43. Few readings, mixed settings and extra power: a first look, not proof.
- **Score**: angle over the car's target (40 rear drive, 38 at 10% front, 34 at 24%) times speed up to 45 mph, while the rear tyres slip. Front share from the wheels (+0x8), not
  the handling's number, which reads twice as high. Read once per car: +0x8 also moves in rain and with the handbrake.
- **Other race mods**: ViceCircuit (routes, checkpoints, a ghost), Fair Races (caps the game's racers), VISE Street Scene (street races; its source was not read,
  GitHub was not connected). GTA VI has no script drawing, so checkpoints would be map blips and our overlay.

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
- **A car he is not driving** (for the tandem partner; read from kipavy's disassembly notes, nobody has steered a second car this way, not run by us):
  - +0x5135ca0 runs for every car, not only the player's (`research-phase2.md` line 154, A4 from line 120). rcx is the car's component 0x32; the vehicle object is `[rcx+8] & ~0xF`, its handle at +0x9C (`research-gearbox-link.md` 1c). To go the other way: component 0x32 of the handle, as our car map does.
  - Mode (u32 at entry rsp+0x28): 0 rolls free, 1 and 2 driven, 3 set by script. Which one a car with the game's driver has is written nowhere: both mods only count the player's car. Log it.
  - Two ways in: cars with a simulation object (`[comp+0xC0]`, made when the car has wheels) through +0x51332f0; cars without one through +0x518d3c0. Nothing says when a far car loses it, or that the function is skipped. The prediction runs call it too, so more than once a frame.
  - Gas, brake and handbrake: both mods only press the player's own controller (kipavy: triggers; WheelFFB: `lib.rs` 354 to 436, its pad structure), so no use for a second car.
  - Every car's update (+0x518c6f0) fills steering, throttle (0xEA0151DC) and brake (0x0E83633C) from that car's own input table (component 0x0C). The table adds its sources, so our input lands on top of the game driver's; the last step replaces it.
  - Throttle at its end is xmm1 of the gearbox update (that car's own gearbox in rcx). No such place found for the brake or the handbrake. kipavy guesses 0x72510704 is the handbrake; the name's hash is 0x281E61A5, the one we use, so that guess is probably wrong. 0xCF46BC1A is `RearSteering`.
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

## Cameras (0.44.0; ran in game 2026-12-27; the button fixed in 0.44.1, not run)
- `drive_cam.rs` is the thinking (tested, no game): `look` = angle from the nose, minus the slide times a share, plus yaw rate times 0.25 s (at most 12 degrees); nothing below 4 m/s, fades out from 75 to 110 degrees of slide. Outside at most 55 degrees, head at most 32. All easing goes by time, not by frames.
- `native/camera.rs`: call game+0x7C5EE1 to game+0xB69900. The game's update runs first, then our heading goes in. Object: +0xD8 pointer to the heading, +0xE8 pointer to the answer (heading, pitch, 0, 0), +0xF0 the same again, +0x80 heading spring (+0x10 its goal). Only the heading is written, five places, all looked at first. Heading = atan2(-x, y), radians. The set of places as in WheelFFB; jaxe writes the same ones to hold the camera, except the first pointer's.
- The mod's own follow is gone since 0.66.1: every call goes to the loader's hook as it came. Drift camera since 0.67.0: every call goes to the loader's hook as it came, then our heading. A hand = the heading at +0xD8 is over 0.4 degrees from where it was left (small moves add up, 0.3 s); without a hand it was 0.00 off in his jaxe logs. While free the heading is written back unchanged. Return over 1.5 s. The hook stays for the drift camera and for `first_person::from_outside`. WheelFFB hooks the function's start: with both mods in, both write.
- Why it could go: on jaxe the flag came as 0 (follow) by itself in 99% of about 366,000 calls with the wheel driving (26 logs, 0.27.18 to 0.48.0). Not known for WingVIn, VODKA and the larp loaders: `camera::report_passed` counts it now ("the game itself held the view in N of them"). N near all of them = that loader does not follow with a wheel.
- WingVIn's hook there (`turn.rs`, `center`) puts the view back after the update when its setting Vehicle Camera Auto-Center is off (on by default).
- `native/first_person.rs`: call game+0x420C5A1 to game+0xFBCF70, camera in the caller's rsi (`hook::prepare_call_with_rsi`): right, forward, up, position at +0x20 to +0x50, zoom +0x1b20. Stands aside when another mod has that call (fp-drivecam, WheelFFB).
- That call runs in first person only (his logs: none in 9 minutes from outside). So since 0.44.1 the view is read and switched from the outside camera's update too (`first_person::from_outside`, first thing in `camera::auto_center`).
- Normal play = the pointers at game+0x98C14E8 and game+0x99FECE8 are the same (fp-drivecam). Only that source.
- View object: accessor game+0x5073C20 (jaxe and WheelFFB; fp-drivecam's newest has another address, 0x5047900, not used), +0x98 = view, 2 = first person, +0xD4 = 1 while the game wants back into it. Written once per press, on the camera's thread.
- jaxe reports a first person it did not start as native and leaves it alone; one it holds (V or F10) it writes back every time. A V tap (SendInput) makes it let go; done once, 0.4 s after the press, only when the program runs from a folder with jaxe in its name.
- Tests under Wine need a clean environment here (`env -i PATH=/usr/bin:/bin HOME=... wine64 <test exe>`), else Wine dies with "free(): invalid pointer".

## The public version (0.56.0-public, a separate source)

Since 0.59.1 the test source goes out as it is, without a -public package. 0.71.1 (update12) is on GitHub's main, unchanged.

- Since 2026-12-30 the README names no loader and not the game: INSTALL.md has those, CREDITS.md every credit. make-release.ps1 on GitHub's main branch puts both in the zip. Release notes and aVIary texts follow the same rule.
- Release tags stay "update" plus a number, the zip wheel-gearbox-<numbers>.zip: aVIary's bot goes by both. The aVIary entry's version is the tag (update10), because it sorts "update9" above "0.59.1".
- The same code as the test version 0.56.0. The difference (`0.56.0-public.patch`): the version name, "(experimental)" on the partner's header in the Drifting page, one help text and a test for them, and README, CHANGELOG and TEST-RESULTS written for players.
- Nothing is taken out any more: Head movement went in on 2026-12-27 ("in FPV its nice"), the partner and route recording as an experiment.
- To leave the partner out again: `0.54.0-public.patch` has a one-word switch (`tandem::PARTNER`, `partner_rows()`). Head movement cut out: the same patch.
- 0.56.1-public (2026-12-27) is 0.56.0-public plus only the forces started again on a timer.
- README and CHANGELOG go out to players: only what they get, compared with the last version they had.

## Cleanup in 0.48.0 (what went, so nobody looks for it)
- **Old force model** out of ffb.rs (`Model`, `Tuning`, `Curve`, `Mix`, `SnapStats`, `mass_factor`): last in 0.47.0. ffb.rs now has only the readings, the forces and `FfbDriver`. The one model is `ffb3::ModelV3`; its suspension kick is gone too (0 since profile v15, no menu line).
- **32 settings** gone, 140 to 108: auto_vehicle_detect, show_messages, ffb_centering, ffb_curve, ffb_curve_amount, ffb_antideadzone, ffb_smoothing, ffb_rate_limit, ffb_lead, ffb_roll, ffb_suspension, ffb_game_tyres, manual_reverse_on_brake, manual_auto_clutch, steer_lock_override, ffb_model, ffb_cornering, ffb_slide, ffb_damper, ffb_damper_min, ffb_bumps, ffb_buildup, ffb_load, ffb_slip_feel, ffb_mass, v3_suspension, v3_suspension_time, clutch_to_left_shoulder, clutch_only_in_manual, steering_gain, steer_ranges, partner_drift_tyres. Unknown names in a file are ignored, so older files load; going back to an older DLL gives these their defaults.
- **Profile v19**: `steer_ranges` false (Full rim) becomes the three ranges at wheel_rotation / Sensitivity (above 100% only), per-car ranges 0. `Profile::range` and `mapper::steer_at` are the one place for the range and the lock.
- **Steering through the pad** (Direct inputs off, or not up yet): input.rs sets `lx` from the same steering as the direct path. Not run in game.
- `ModelV3::take_interval` is the measured time between readings.
- Readings nobody used are gone from `Telemetry` / `Tyres`: engine, pitch, roll, spin, bump, load. (Pitch is still in `tick::TELEM[5]` for the partner.)
- FfbDriver still makes spring, damper and vibration effects although the model sends 0 for the first two: left alone, some wheels may count on the effects being there.
- Brake via pad only stays: ask OnePunchDoge.
- To find dead code: copy the source, make every `pub mod` in lib.rs a `mod`, drop the bin, `cargo check --lib --target x86_64-pc-windows-msvc`. What is left in that list (haptic, sdl, wizard, pad: 9 warnings) is for wheel-setup.exe.
- **Wine in a cloud container** (Ubuntu 24.04): install wine64 and gcc-mingw-w64-x86-64; `/usr/lib/wine/wine64` aborts with "free(): invalid pointer" unless started with a small environment: `env -i HOME=/root PATH=/usr/bin:/bin LANG=C.UTF-8 WINEPREFIX=/tmp/wine /usr/lib/wine/wine64 <test exe>`.

## Second cleanup in 0.50.0 (after his 0.48.0 drive with Road feel and Body roll at 0: "It feels better if not the same")
- **Five settings gone**, with the left-right load bands in `ffb3.rs`: v3_load_mid (Road feel), v3_load_low (Body roll), v3_load_high (Quick detail), v3_load_low_hz10, v3_load_high_hz. No new profile version: unknown names are ignored. The rack, Weight transfer and
  smoothing are untouched: 0.49.0's model with the bands at 0 against this one, 1.6 million steps with his settings and the defaults, the same to the bit.
- **Log lines gone with their counters**, and what they had answered: game actions (always 0 reads: jaxe takes the wheel through the game's controller), game controller runs, car camera calls (the mod let it follow; back in another form since 0.66.1), assist gap / slide steering (0 dips) / flicker check, centre check,
  direction check (`DirCheck`, +0.01 to +0.15 = "unclear" on a wheel whose direction is right), drift camera "a frame later" (0.00 degrees off), first person counts, gradual clutch 30 s line ("0 of N still as set": the game puts its own back before its next update, and it works all the same in his words; the line per release stays), load part and stand-in in the IKT line, direct: / motion: every 2 and 5 s,
  ground materials, suspension data, water names and passages, `VICTORY_MANUAL_LOG`.
- **Stays on purpose**: health, cost, settings, road feel, weight transfer, wheel feel, force safety, watchdog, the force direction test after a steering setup, `detect:`, the partner's lines and partner-data.csv, every once-a-run line that says a fix is in.
- `carmap::wheels` reads each wheel object once (0x12c0 bytes, 0x13dc for the fronts) instead of in eleven pieces; `decode_wheel` takes those bytes. Gearbox and engine are looked up together, 4 times a second. GET_VEHICLE_STEERING_ANGLE is only asked while the lock is not
  measured (`measured_lock_deg`), and again after a lock change. `GripMeter` stops at its peak.
- **Lighter countersteering**: no new setting. Minimum strength (v3_fade_min; he has 70%, and his fronts reached it in six of seven log windows) is what is left with the front tyres past their peak; Weight transfer stops at half, which he already reaches at 100%.
- Known and not read any more: material number +0x128 (low byte), ground grip +0xb00 (only checked), suspension module 0xC746F5ED (array at +8, 0xF0 each: damping +0x8 / +0xC, limits +0x8C / +0x90).

## The menu's names in 0.51.0

- Only labels, pages and texts changed. The settings file and the log's settings line keep their names (`ffb_water` is Puddles, `wet_road` is Ground wetness, `v3_fade_min` is Weight left in a slide,
  `v3_full_lat10` is Cornering for full force, `handbrake_pull` is Gradual handbrake). Older parts of these notes, CHANGELOG and STATUS.md use the old names: the table is in CHANGELOG, 0.51.0.
- `tune::pages()`: a label is used once in the whole menu; `applies` (dimmed rows) goes by the label. Page numbers: `CONTROLS_PAGE` 0, `DEVICES_PAGE` 1, `DISPLAY_PAGE` 13. A page name wider than "Road & car effects" is cut off in the sidebar.
- A slider's value has room for about 12 characters ("+400% (x5.0)"); longer runs into the bar.
- Tests that hold it: `every_setting_the_menu_had_is_still_in_it`, `a_page_named_in_a_text_is_in_the_menu` (also the messages over the game), `the_texts_are_short_and_for_a_player`,
  `puddles_felt_in_the_wheel_and_wet_ground_cannot_be_mixed_up`.
- **Pictures of every page** without the game: `MENU_OUT=<folder> cargo test menu_pictures -- --ignored` on Windows or under Wine (another font there, so the widths are not exact). Writes .ppm.

## Colour themes (0.52.0)

- `src/theme.rs` holds all of it: `THEMES` (names in `tune::THEMES`, same order) and `DASH_COLOURS`. **New ones go last**: the settings file keeps the number. An older DLL
  that meets a number it does not know takes its own last one (Blade), and "as menu" for the gauge.
- `Theme::pages` are the menu pages' own accents, repeated down the sidebar; page 0's is the name block too. Empty: one accent everywhere. White text sits on page 0's, so not a pale one.
- On the gauge: `accent` is the gear and the upper revs, `on` the lower revs and the gas, `warn` the redline, brake, sliding tyres and warnings. Keep `warn` well apart from both
  (that is why Christmas's accent is gold, not red). Dashboard palettes 7, 8 and 9 are the Christmas themes' own (Christmas, Candy cane, North Pole; 0.54.0).
- `theme::lights()`: the Christmas themes, whose sidebar dots stay bright. `overlay::knob_on()`: a dark knob on a nearly white switch.
- The tests in theme.rs hold readable text, a warning apart from the other colours, and Christmas themes that differ at a glance.
- Pictures in a theme: `MENU_THEME=<number>` with `menu_pictures`.
- Ideas shown to him 2026-12-27, not in the source: New Year, Race day, Panda, Amber (color-ideas.png). Their numbers: color-ideas.txt in the project folder.

## Grip peaks kept per car (0.53.0)

- `src/grip.rs`: `Readings` (the file `wheel-gearbox-grip.json`: model hash, name, degrees) and `EaseIn` (how a reading comes into the force). The reading itself is still `carmap::GripMeter`.
  In the public version too: nothing in it belongs to the partner.
- A remembered reading (`fresh` false) is used from the first step and the meter still runs; one read this session is final, as before. Two sessions can differ by a degree (5.5 and 6.5 for the
  same Sultan): the meter counts in whole degrees, so that is one step, not two different cars.
- `V3Tuning::fade_share` is how much of the fade counts. The peak itself cannot be eased in from infinity: deep in a slide the whole fade would come in a few tenths of a second.
- `carmap::cars_entered` tells `EaseIn` a new car from a new reading; both run on the device thread, so they cannot disagree.
- Saved on a thread of its own, to a second file that is then renamed over the first. Not in the profile: every save there overwrites its .bak, and this one happens without the player doing anything.
- The steering lock is still measured anew every session. With ranges (his setting) it only touches Parked weight; with 1:1 steering the ratio moves by about 6% when it is measured (his Sultan: 75.1 in the handling, 70.3 measured). Not changed: nobody asked.
- Why: his 0.51.0 log, drove off at 188 s, reading at 249 s, "understeer factor down to 1.00" in the windows before and 0.70 after. "it felt funny during driving for a hot second then settled out". That this was it is a guess.

## The grip reading in 0.53.1

- `GripMeter::find` needs the three degrees below the peak and the two above it read (30 readings each). Before, 5 degrees anywhere were enough: with 5 to 15 skipped it gave 16.5 (his Elegy, 0.51.0 log).
  Replayed over his three partner-data.csv from hundreds of starting points: 93 of the 95 readings above 8 degrees had such a gap below them. With the check: 5.5 to 8.5.
- `on_the_curve`: only the road (`WheelObj::rough` false). Not provable from the recordings (they do not hold the ground); it fits the two logs with 3.5 (clutch kicks on grip 0.60 to 0.76) and
  9.5 (slid onto grip 0.50 to 0.68 four seconds before).
- His tyres so far: every car between 5.5 and 7.5. After the peak the curve is flat and rises slightly (0.94 at 6 degrees, 0.97 at 30), so "95% of the highest" sits on its shoulder: a degree of scatter is normal.
- The partner's correction is limited by the same number (`CORRECT` x peak): with 16.5 it had 21 degrees instead of about 8 in the 0.51.0 Elegy log.

## Sim steering (0.56.0, `src/trail.rs`, used in `ffb3.rs` where the rack is worked out; not run in game)

- His ask: "can we try to copy assetto corsa? that one felt the best and im not against forza or AB2". And about the old force in a drift: "what is that light in the wheel in the drift ... is it possible to turn off".
- Pull = sum over the fronts of (game's side force +0xB40) x lever / mass / Cornering for full force. Lever = (0.33 m x sin(caster) + 30 mm x sqrt(load / quarter weight) x (1 - slip / peak) x (1 - lock)) / 33.2 mm.
  33.2 mm is the lever at 5 degrees of caster where force x lever is at its most (about 0.72 of the peak angle), so the hardest corner is as heavy as before. More caster is heavier everywhere, on purpose: that is what it does in a car.
- In a slide at 5 degrees 87% of the hardest corner is left, at 3 degrees 75%, at 8 degrees 95%. Assetto Corsa players know the same: little warning before the front slides, which is why it has an "enhanced understeer effect".
- What is known of Assetto Corsa: Aristotelis on Steam, Nov 2013 ("AC is simulating directly the forces from the tyres through the suspension", no made-up effects); kerb, slip, road and ABS effects are extras on top; a gyro and a damper calm direct-drive wheels.
  No description of its sum was found. Forza (support page): mechanical plus pneumatic trail. Published tyre data: tyre lever about 30 mm, its torque at its most at 2 to 4 degrees, gone at full grip. Ours alone peaks at 0.46 of the peak angle, 2.5 to 3.9 degrees.
- **Our choices, not the game's:** 30 mm, 0.33 m, 5 degrees, the damping. No caster was found in the game's data; nobody has searched memory for it. GTA V's handling had a caster entry (fCastor), so it is worth a look if one ever wants it per car.
- Backwards the tyre's lever turns round (it trails the way it rolls): without that it would pull harder to the lock in reverse.
- `fade_share` brings it in like the old fade: until a car's peak is read, lever 1 = the tyres' force as it is.
- **`trail::calm`**: lever 1.77 straight ahead against 1. On paper (a simple car, readings 30 ms late, 0.1 Nm of friction; not in the source, he wants tests on code only) the rim swung from 72 km/h, before from 90. With 0.003 Nm per degree a second (0.4 at most), times (1 - slip / peak), it is calm at 108. Nothing in a slide.
  The numbers of that car are not a real rim's. If his wheel swings hands-off, look here first.
- Replayed over his recordings (3.9 Nm, 15 m/s², 70%, Weight transfer 100%), average rack in Nm, gripping / sliding: Elegy 0.66 / 0.69 before, 0.62 / 0.82 now; Sultan 0.54 / 0.62 to 0.59 / 0.79 and 0.57 / 0.51 to 0.75 / 0.76.
  The lightest tenth of his slides: 0.33, 0.30, 0.18 before, 0.41, 0.42, 0.38 now. Full force never reached, also not at 10 m/s² (1.1 to 1.2 Nm in a slide, 2.7 at most).
- Rear slide (his 80%) is a tug of our own at the start of a slide; sims have none, the caster does it. Left on; to be tried off.
- His tyres change (sport, track, ...). The force over load and the peak are the game's, so other tyres are felt by themselves, but the peak is read once per start of the game: after a tyre change the wheel eases off at the old tyres' angle until the next start.

## Tyre heat and blowouts (0.57.0 and 0.57.1, `src/tyre_heat.rs` the rules, `src/native/tyre_heat.rs` the game; 0.57.0 ran on jaxe 2026-12-27)

- His ask: real damage, a tyre that pops from heat and pressure; drift tyres last longer, the others less; a repair button; bulletproof tyres checked and on the gauge. Size and stretched tyres: dropped by him.
- **Ours, not the game's:** every number of heat, pressure and grip. The game has nothing like it to read, only a wear number of its own at wheel+0xbec, which the half-minute line logs so we learn what it does.
  Since 0.57.1: life L = Tyre life in seconds x the kind's share (drift and unknown 1, road 0.7, ... vintage 0.5). Slide counts above 1 m/s + 0.04 per m/s of speed, in full from 3 m/s over that (work 0 to 1).
  Pressure goes by (work - (1 - work) / 3) / L a second, burst at 1. Heat goes toward 1.5 x work with a time of L / 2: 1.3 at the burst. Grip down to 80% between 0.5 and 1.5 of heat. Loose ground counts a quarter, so nothing bursts on it.
  0.57.0 had fixed rates and a percentage: about 35 s of drifting on unknown tyres at 100% in his Sultan, "short as hell for a drift car".
- **Parts beside the slots (0.57.1):** the game's own add command (ADD_MOD_ITEM_TO_VEHICLE, used by trainers) puts a part on beside what the slot has, and the slot read does not see it: it says 0 or the old part (Kerosene's vehshop.cpp, issue #363:
  "a forced tire read 00000000"). His Sultan with drift tyres read tyre_presets 0 and tread FAE74955 ("Tread 11", in none of the Sultan's own kits, so not its factory tread). GET_MOD_ITEMS_ON_VEHICLE lists everything; `tandem::parts_of` reads it.
  Drift tyres anywhere in it win. That his own were left there by the trainer is the likely reason, not seen yet: the 0.57.1 log shows it.
- **In game, 0.57.0 (jaxe, Sultan):** the grip hook goes in, the burst goes down to the rim on command (4 of 4, twice), the repair works, also from the wheel. The game's own wear number grows while sliding (0.01 to 0.10) and the repair sets it to 0.
- **Commands:** SET_VEHICLE_TYRE_BURST (car, tyre 0/1/4/5, down to the rim, 1000.0), SET_VEHICLE_TYRE_FIXED (car, 0 to 7, safe on any), GET_VEHICLE_TYRES_CAN_BURST (no = bulletproof), GET_CURRENT_MOD_ITEM_IN_SLOT_ON_VEHICLE
  (car, slot; the slot's own hash back = no answer). Other mods only ever used the burst with "to the rim" off; on works in game. Read back 0.3 s later; three refusals and the car is left alone.
- **Slots** (hashes of the names): tyre_presets 90C4FF07, tyre_presets_rear 113E14BB, tyres_tread 892F1B11, tyres_wall 17937B6A, tyres_performance 40665BB5, tyre_armour C496B855. The bulletproof part is 814A5969, in tyre_armour.
  Cars that come with it: Emancipator Stallion, Tsunami Zorrusso, chino, landstalker2, patriot3. Parts named only "Tyre Preset N" are not in our list: they last the whole Tyre life, and the log gives their hash.
- **Grip:** wheel+0xbe0, one multiplier per wheel. game+0x5191270 (step in rcx, its wheel part at +0x10) sets it from what is there, once per car and physics step; the same step's tyre calculation multiplies by it (game+0x4ea9fa3).
  Ours goes in when that function returns and comes out before its next call, by exact compare. DriveLab's find on a larp image; three places are compared before the hook goes in, and it only goes in once Tyre heat is on and you sit in a car.
  DriveLab's own Tyre heat uses the same function: whoever is there first keeps it, ours then says who and works without grip loss.
- **What it touches:** Sim steering and the old force read the game's tyre forces, so a hot front tyre feels lighter by itself. The car's grip reading (`GripMeter`) is not taken from hot fronts. The drift score works from angle and speed: unchanged.
  A route recorded on hot tyres is driven by a partner with cold ones.
- Bikes, six wheels: no heat. The repair works on anything.
- No command for flying pieces was found (VISE's, Kerosene's and gta6.gg's lists).

## The gauge anywhere (0.57.0, `src/gauge_place.rs`)

- Kept as a share of the free room (tenths of a percent), so it never leaves the screen at any size. Position 5 = anywhere; 0 to 4 as before.
- The plain gauges have a window of their own now (`GAUGE`), beside the menu's, the banner's and the dashboards'. On the Display page the gauge's window takes the mouse and stays in front of the menu; everywhere else it lets the mouse through.
- `the_mouse_pulls_the_gauge` (left out of the normal run) does it on real windows: Xvfb and `DISPLAY` in the small Wine environment. `plain_gauge_pictures` draws the plain ones.

## Starting the engine (0.59.0, `cabin_logic::Starter`, `native/cabin.rs`; Auto start works in game)

- **Found in his own logs:** in 0.44.2 the engine was off as he sat down and stayed off for 17 s with the wheel steering, until the keyboard or a controller drove (handover at 65.98 s, engine on at 67.1). So the game does not always start it by
  itself when you sit down. Biqjunior says only the keyboard starts it. Why the game does not take the wheel's gas for it: not looked into. The mod starts it itself now.
- `SET_VEHICLE_ENGINE_ON` (car, 1, 0 not instantly, 0 the game may go on starting it). The Ignition button passes 1 as the last one; its starts were confirmed after 0.3 to 0.7 s in his logs.
- **On by default since 0.59.1:** profile version 20 switches it on once (0.59.0 had saved it as off for everyone).
- **Auto start:** off for 0.5 s on end after getting in, then up to 3 tries, 2.5 s each. Over once it has run for 2 s, so nothing starts it as you get out. (0.33.0 log: on, off 0.1 s later, on by itself 1.1 s after that.)
- **Gas:** from 10% of the wheel's own pedal, before cruise and the limiter; one try per press, let go to 5% for the next. Gas that was down while the engine ran does not count. 0 with the menu open, in a setup, or the game not in front.
- **Ignition button on (and a button set):** `Starter::stand_down`, only the button. The game's own start from the keyboard is not blocked. Switched on without a button set, it counts as off, as before.
- A mission that wants the car dead would be started by the gas too. Not seen, only thought of.
- Log: "engine: off, start asked for by Auto start / the gas pedal", "engine: runs, 0.6 s after ...", "engine: did NOT start after ...", "engine: runs, started by the game or another key". At most 12 a car.
- **Shift mode button** (`hshifter::next_mode`): automatic, H, H with clutch, manual with paddles (h_shifter 0), automatic. From the paddles to automatic h_shifter goes back to 2, as it always was in automatic after a round:
  otherwise both paddles or the menu's button would switch to manual with a dead lever.
- **Keys (0.59.1):** only `key_menu` (F5) and `key_mode` ("none", by hand in the settings file) are left. The menu's own buttons are `tune::Action::{Gearbox, WheelOnOff, RestartForce}`; what they stand at comes in with `Menu::set_now`.

## Plan for more game functions (2026-12-29, thread "Plan uses for new game functions"; read only, nothing written or run)

- **Gauge speed limit sign:** `carfx::read` takes it from GET_VEHICLE_ROAD_SPEED_LIMIT. That gave no usable value (under 3 or over 70 m/s) in all 68 "car readings" lines of the older logs. The line is written only once per car, so later readings are not known. `roads.rs` gave real limits (10 to 70 mph) in the same logs, but only runs with the limiter or cruise on. Plan: sign from `roads.rs`, also with both off. _GET_SEGMENT_SPEED_LIMIT_FOR_VEHICLE (0x4A85BD0; vehicle, bool; float) not needed.
- **Controller rumble:** GameInputPad_ApplyEffects 0xC16250, CControl_SetPadShake 0x112D9D0; engine part on its own: VehicleEngineAudio_GetHapticsLevel 0x83C580, VehicleHapticsSettings_GetForClass 0x83CA10. Names only, arguments not known. Plan: a read-only log first (does the game send any while the wheel drives?), then only what we lack (engine). The final motor strength is a mix without labels, so passing it all on doubles kerbs, rough ground, landings and collisions.
- **_SET_VEHICLE_MAXIMUM_AND_MINIMUM_GEAR** (0x4A93D90) and **_GET_NUM_AVAILABLE_VEHICLE_GEARS** (0x4A84C90): not worth it. The gearbox hook already writes both limits and reads the count, and is needed anyway for clutch, neutral and reverse.
- **AeroWakes_Query** (0x27A5A0): the names around it are wind and graphics. A truck's buffet could come from `traffic.rs` (place, speed, size) instead. Low priority.
- **SET_ENABLE_VEHICLE_SLIPSTREAMING** (0x4A8F420; bool): lead for a real tow behind cars, not tried.

## Engine feel and the rumble log (0.62.0; `engine_feel.rs`, `rumble.rs`, `native/rumble.rs`; not run in game)

- **Engine feel** does not use the rumble. Revs, idle, gas and gear count come from the gearbox hook (`gearbox::idle_and_gears`). It plays on the vibration effect, 18 to 48 Hz; the missed-gear grind wins when it is stronger. Quiet at a steady speed on purpose (0.24.2's steady shake felt like a buzz). One forward gear counts as electric.
- **Rumble log:** the launcher's import of XInputSetState, passed on unchanged. The mod makes jaxe read pads through XInput, so its rumble should go out there too; not confirmed. "The motors were set 0 times" can also mean that the launcher sends nothing, or sends it another way.
- **Not used:** the game's own rumble functions, their arguments are not known. If the log shows engine rumble (average clearly higher at high revs than at low), it could be compared with ours.

## Cop blips for WingVIn (separate DLL; read from WingVIn 0.1.19's source, not run in game)

- With any mod loaded, WingVIn hooks the script interpreter (0x3DE2550), the same spot the original VI-CopBlips.dll hooks. So this version has no hook: it runs on `memory_ext.register_script_observer`, called for one script after another until it returns false.
- Map dots belong to the script that made them. The observer picks the first script with a script handler (getter 0xA54D90) and stays with it.
- It never calls PLAYER_PED_ID, because the wheel mod's tick runs inside that native. It reads the player's ped pointer (0xAB56E38) and turns it into a handle with 0x2A6520.

## Licence texts (0.72.3, `licenses/`)

- MIT wants its text passed on with copied code. Texts are there for DriveLab, PengVIn's pengvin-mod, Volumetriks, VISE, Kerosene (its lists of names and keys are in `make.rs` and `tyre_heat.rs`) and fp-drivecam (findings only, added to be safe), each taken from its own repository.
- `Rust-libraries.txt`: every library in Cargo.lock that ends up in the DLL, and Rust's standard library. After adding or updating a library, bring this file up to date.
- The GPL projects are covered by our own LICENSE. make-release.ps1 puts the whole folder in the zip, beside the DLL and in the source.
- New code from another mod: its licence text goes in `licenses/` in the same version.
- OnePunchDoge's credit (0.72.4) follows the 0.27.19 to 0.27.22 entries in CHANGELOG.md. "No gear = neutral" itself stays credited to MirachWhale.
- jackonick's Manual 6 (built in) is GPL-3, by DrDraxon's word (2026-12-31). Its licence file was not seen, so "only" or "or later" is not known.
- VIctory's hooks: no licence found. Closed by DrDraxon (2026-12-31: "ignore that"); the credit stays.

## Automatic off the wheel, and Reset this page (0.73.0; not run in game)

- `away.rs` decides, once a round, right after the handover in `native/input.rs`. It acts on the moment something else takes over, not all the time, so manual picked on the keyboard stays. The handover sees W, A, S, D and a controller's driving; the mouse alone does not count. Nothing happens without a connected wheel or pedals.
- Back to manual: the handover ended (controls idle for 1.5 s, then the wheel moved or a pedal past 20%), or, after getting out and in, a pedal past 20%.
- In automatic the lever's state and the paddles' lead are forgotten, so both are put back by hand (`State::in_gear`, `away_paddles`). Without that, "clutch needed" came back in neutral.
- The reset goes through the page's own rows, so a new setting is in it by itself. A setting that depends on the player's hardware goes in `KEPT` (tune.rs).
- `Settings::standard()` is what a reset goes back to: the defaults with Direct inputs ON. `Settings::default()` has it off, and every saved profile has had it on since version 5.
- The button is not a row (`tune::RESET`), because some pages have all 15.
