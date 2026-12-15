# Changelog

## 0.13.5

- Getting in a car next to others could lock the mod onto a neighbour's gearbox (with the pedal up, every parked car "followed" it), so gears, revs and the steering lock came from the wrong car until you got out and back in. A released pedal alone no longer picks a car when others are about: the first touch of gas does, since only yours follows it.
- Sanity check on the locked car: if its throttle stays shut for about a second under a half-pressed pedal (not while the game shifts or limits, the clutch is held or in reverse), the lock goes (`gearbox: unlocked (its throttle does not follow your pedal ...)`) and your car is found again.

## 0.13.4

- Steering lock changer removed: it wrote the lock, but drift cars kept their own (other tools' lock changes do nothing there either), so it did little. The 0.13.3 lock check went with it. The mod still reads each car's lock for 1:1 steering and the soft lock, and writes nothing there any more (the lease's write path is gone too).
- Auto clutch removed: it did not help in practice. The clutch pedal and the controller's clutch work as before.

## 0.13.3

- Manual reverse: the "Manual: reverse on brake" switch is gone. Switched off it left manual cars unable to back up (reverse only from R, which the gearbox would not give). Reverse is always: stop, hold the brake.
- Lock check: once per car, holding full lock at low speed without sliding, the log says how far the car really turns (worked out from how it turns: within about 15%) next to the lock in use. When the car turns clearly less than the lock written, the car keeps its own lock (drift setups do this: other tools' lock changes do nothing there either), and with an override set the screen says so.

## 0.13.2

- A car spawned into the same vehicle handle as the last one (a mod menu's spawner does that) took the previous car's steering lock for its ratio ("keeping 75.1 deg found earlier for this car" on a car whose own lock was never found). What was found or remembered for a car is now forgotten when you leave it.
- Known: cars with a drift setup keep their steering lock somewhere the search does not find (other tools' lock multipliers do nothing on them either); the override cannot change those yet.

## 0.13.1

- Steering lock override that stopped working mid-drive: when the game rebuilt a car's handling (the lease caught it, nothing was written), the lock search could not find the new data and gave up for the rest of the drive, leaving the car at its stock lock (seen on an 8-gear car: 80 degrees set, then back to 39.5 after 35 s). Now the search has two more routes, both tied to your car: the component list that points back at its transmission, looked for up to 256 KB away (was 32 KB), and the car object's own pointers, two steps deep. And while an override is set it tries again every 3 s until it finds the lock. When nothing is found, the log names the nearest near-miss and what it lacked.
- Steering dips after a hitch: the first frame after a long hitch looked like a frame's second write next to the hitch's gap, and its steering was zeroed. Frames are now also judged against the usual frame length.

## 0.13.0 (release candidate)

- Steering never doubles: the game's two steering writes in a frame are now told apart by their rhythm instead of a fixed 4 ms gate (a hitch spread them apart and both carried the wheel for a moment), and the hook never carries the wheel in a frame where the mod's own write already landed.
- Calmer centre: the damper at speed defaults to 8% (5% still let the force swing side to side 1.5-3 times a second near centre); profiles still on the old default move up, a value set by hand stays.
- First run: with a wheel or pedals plugged in and nothing set up, the screen says where setup is (menu, Controls, Set up everything).
- README: quick start first, a section for testers, credits; history moved here; `make-release.ps1` builds the DLL and the zip to share.

## 0.12.8

- Telemetry hunter, car parts: 0.12.7 read only the skeleton's first 9 parts (the body, the steering wheel inside the car, something on the boot); it now reads about 60, skips the ones that never leave the body's centre, and also reports each part's spin (degrees a frame, and whether it follows speed: a rolling wheel does). The wheels should be among them, sitting near the corners.
- 0.12.7's run showed the lease at work: the car's handling moved mid-drive, the lock write was refused, and the lock was found again 9 ms later.

## 0.12.7

- Telemetry hunter, car parts: the block that follows the steering (r 0.98 in 0.12.6's run) is a row of matrices every 0xd0 bytes, the first ones copies of the body's: the car's skeleton, each part's place and turn in the world. The driving step now works out every part's place relative to the body each frame and reports, per part: where it sits (metres right, forward, up), how far it moves up and down (cm), how far it turns, and whether its turn follows the steering and its height the roll, pitch and bumps. Wheels show up as four parts near the corners; the front pair turns with the steering; their up-and-down is the suspension. (The lists of same-type objects 0.12.6 found never changed while driving: not the wheels.)

## 0.12.6

- Telemetry hunter: 0.12.5's run showed the block that followed cornering is the body's yaw rate (r 1.00), not a tyre force, and found nothing for suspension within reach. A car keeps its wheels as a list of same-type objects, so the hunter now looks for such lists (4 to 8 pointers in a row to objects with the same type) in every region and one step past each, adds their objects (up to 24) to the driving step, and reports the best matches inside them on their own line per signal. Expect a short stutter at the "park" step while it looks.

## 0.12.5

- **Leases on every place the mod writes**: the game moves its data around while it runs, so an address found once can belong to something else later. The steering lock (the only game memory the mod writes that it found by searching) now keeps the route that led to it: the player's gearbox, the handling pointer in it, the pointers on the way, and the component's own type. Before every write that route is walked again; if any link has changed the write is refused, logged (`steering lock: moved out (...)`), and the lock is found again at once. The write itself goes through a Windows copy that fails instead of crashing if the memory vanished in between. The health line counts refused writes. Every other write was checked: it goes into memory the game hands over at that moment (the gearbox during its own update, the steering during its own write, the pad buffer), or into code at start-up, checked byte for byte.

## 0.12.4

- **Crash fix (steering lock)**: the lock override checked the car's lock four times a second and wrote the stock value back whenever the number there differed. When the game rebuilt the car's handling mid-drive, that place held something else, and the write corrupted the game's memory (the crash right after "steering lock back to stock" with no override set; 0.11.5 logged it twice without crashing). Now the lock is only written over a value the mod knows (the car's stock lock or the one it set); anything else means the handling moved, so it is left alone and the lock is found again (logged as `steering lock: the car's handling moved`). The same guard covers putting the old place back when the handling moves.

## 0.12.3

- Telemetry hunter, driving step: also compares every value with the steering (the front wheels are the records that follow it), speed (wheel spin) and yaw rate, lists up to 12 matches per signal, and leaves out the input table (the mod's own pedals and steering read back). 0.12.2's run found a block behind the vehicle (`vehicle->0x38->0x20`) whose values follow the cornering force at r 0.92 and the slide at r 0.67, laid out like per-wheel records; this run is to tell which records are the front wheels.

## 0.12.2

- **Auto clutch** (Gearbox & display, on by default): in manual, at walking pace with the gas up, the clutch goes down by itself. Stop in any gear without the engine fighting the brakes, then pull away in the gear you hold (2nd for a slippery start). It never changes gear, and a clutch pedal or button still works on top. In reverse it stays out (the brake is the gas there).
- **Steady gear display**: a gear change shows once it has held for 0.15 s; at a standstill the game flips between first and reverse while it decides, and the gauge flickered with it.
- **Telemetry hunter no longer crashes**: the driving step read the car's memory directly, and a block the game freed mid-drive crashed it (0.12.0 at 19%). Every hunter read now goes through a copy that fails safely instead, and the step's 169 ms start-up stall is gone. A region that goes away is left out of the results.

## 0.12.1

- **The force has an order now.** The rack force (the front tyres pulling toward where they really point) is the steering force. Load only shapes it: weight on the front makes it heavier, weight off lighter, held to 0.75-1.35x (was up to 1.6x and competing with it). Load ramps with the body (about a tenth of a second), so flicking left to right the roll drains through the middle, the wheel goes light for a moment, and it reloads on the other side. Suspension kicks ride in the room the rack force leaves, so they shrink near the top instead of fighting it.
- The log gets a `force mix` line every 30 s: how hard the rack pulled, how far load moved it each way, and how big the bumps were.

## 0.12.0

- **Gear hold**: in manual, the gear you pick stays. Slowing down, rolling to a stop or a brake tap no longer drops 2nd to 1st; only standing still with the brake held for 0.7 s goes to first (so reverse is next). If the game itself ever caps the gear, the log says so.
- **The wheel's B is B**: controller shift buttons (B up, X down by default) count only from a real controller. The wheel's own buttons reach the game as they are, so B backs out of the map and pause menu and never shifts; the paddles shift.
- **Any frame rate**: while driving, the mod's tick runs once per game frame (it used to stop at about 80 a second, so above that some frames got no throttle or brake). The in-air check and the force model's timing go by time, not frames.
- **Force feedback scaling**: dive and roll together are capped at 1.6x the tyre force (braking hard into a corner asked up to 3x and pinned the wheel), and the force rounds off near the top instead of clipping flat, so detail survives at the limit. Load, roll and suspension are held to 0-200% like the rest.
- **Telemetry hunter, step 5**: after the four moments, about 40 s of normal driving. Every frame, each candidate value is compared with the car's cornering force, braking and accelerating, sideways slide and bumps; the best matches are logged. This is how suspension travel or tyre load would show up.
- **Removed**: the steering-assist hunter (raw steering replaced it), the Manual 6 mirror and HUD-file reader (the gearbox is built in), and jaxe's key-import swap (the keyboard hook replaced it). About 1,100 lines.

## 0.11.5

- Steering 1:1 again: 0.11.4 steered about twice as far as the wheel (the game writes steering twice a frame and adds both, and both carried the wheel). Now the wheel rides in one of the game's writes only, once a frame, and the rest are zeroed. The log names the game code that writes steering and which one carries the wheel (`raw steering: the game writes steering from ...`).
- The menu's arrow keys and Enter are kept from the game with a Windows keyboard hook, which works whatever jaxe build or keyboard mode you use. The `health` line counts the key presses kept back.

## 0.11.4

- Raw steering rides in the game's own steering write: while the wheel is live, every steering write the game makes for your car carries the wheel's value (centre included), and the mod writes no steering of its own. This fixes the car's wheels flicking to centre in slides (0.11.3's log: the steering read exactly 0 for 40-140 ms on frames the mod's own write missed) and the game's steering slipping through near centre. With the wheel plugged in, a controller's stick no longer steers the car near centre; F7 (direct inputs) hands steering back.
- Vice dusk colours: night-purple panels, hot-pink highlights, aqua for on and connected, sunset orange for warnings, and a sunset stripe on the menu and gauge.

## 0.11.3

- The menu's arrow keys and Enter no longer reach the game while the menu is open (no more phone, radio or character switch while tuning). The log's `keyboard:` line at startup says whether this is active.
- New log lines every 30 seconds:
  - `health`: force feedback updates per second and any the wheel refused, how fresh the car telemetry is, raw steering on or off, and menu keys held back.
  - `slide steering`: while sliding with the wheel turned, how often the car's steering dipped toward centre though the wheel held, how quickly it came back, and whether the game's own steering slipped past raw steering.
  - `slide check`: the force snapping toward centre in a slide, if it ever does.
- One stray "in the air" reading mid-slide no longer cuts the force (it takes three in a row), and the force ramps on take-off and landing.
- Damper at speed defaults to 5%, with a `centre check` line in the log (0.11.2).

