# Credits

- **OverkillLabs3/driveclub-recomp** (github.com/OverkillLabs3/driveclub-recomp, pull request 319): the idea of starting the forces again on a timer for wheels that end them early; our own code.
- **jackonick**: Manual 6 (GPL-3.0, by DrDraxon's word), the manual gearbox this mod has built in.
- **VIctory**: the hooks the gearbox started from.
- **jaxe-coop**: the way the mod calls the game's natives.
- **FiveNine's truekeys** (GPL-3.0, github.com/FiveNine/truekeys): the method of pressing the game's own actions,
  its hooked addresses and action ids, the table of which actions each controller input drives, and the pad writer
  (pressing the game's own controller).
- **VISE** (letilav0, MIT licence, `licenses/VISE-MIT.txt`): what the game's native functions really do in this build (weather, lights, roof, tyres, nitrous,
  slow motion, fuel, camera and bone positions, driving orders and people nearby for the tandem partner, and how people and cars are made and removed); their addresses checked against the **ScriptHook VI** database (CC BY 4.0) and **gta6-hash-database** (MIT), which
  come with the GTA Script Decompiler.
- **Kerosene** (ACDevkit, MIT licence, `licenses/Kerosene-MIT.txt`): the names of the game's tyre parts, by which the mod knows a drift tyre from a road tyre; how the game takes and keeps a weather, its number of weather types and their names; the names and keys of the racers.
- **GotTwoApples / TideOPL** (Enhanced Motion and the LARP radio, GPL-3.0): the radio.
- **OnePunchDoge** (PixelRacoon), co-developer: the radio controls (on/off, stations, station names), the radio volume, the ignition,
  neutral on the H-shifter (in at once without the clutch, and passed on to other programs with the gear), H-shifter gears that go in as
  the clutch is let go, the camera fix, and work on the larp-vr side.
- **MrEikka and the jaxe contributors** (GPL-3.0-or-later): jaxe itself, and from its source where it calls FSR and where the
  game keeps the camera of the drawn picture, which the tyre smoke uses.
- **PengVIn and WingVIn**: the way in for mods; the layouts of its tables are from their `pengvin-mod` (MIT licence, `licenses/PengVIn-mod-MIT.txt`).
- **ash** (MIT or Apache-2.0): Vulkan's types and function tables for Rust, used by the smoke in WingVIn. Its licence text and those of the other Rust libraries in the DLL: `licenses/Rust-libraries.txt`.
- **robin00795** (gta6-volumetric-drift-smoke, NVIDIA cards): the idea of 3D tyre smoke in GTA VI. Since 0.60.0 the parts of that code that are in Volumetriks
  under the MIT licence are used in the smoke's shaders; the names of the game's tyre effects are from it too.
- **Volumetriks** (ztaxEvador, MIT licence, with parts by robin00795, `licenses/Volumetriks-MIT.txt`): much of the 3D smoke since 0.60.0 (the fine grid with a wide trail, whirls at the tyres,
  transport and pressure steps, curls and their light, the shadow on the road, cars that push it), since 0.61.0 the dust and the bits that fly, and how a ground is known by its name, where the game keeps the direction of its light, and how its own tyre smoke is left out.
- **Kerosene** (ACDevkit, MIT licence), once more: how an effect of the game's is started and made bigger.
- **ikt**: the force feedback model. Our force feedback is a fresh GTA VI implementation of the FFB v3 formula and
  research from his Manual Transmission mod for GTA V, based on his published notes, his settings' descriptions and
  defaults, and telemetry from his mod. None of his code is used; the model's design is his work. If you drive GTA V
  with a wheel, use his mod.
- **ikt**, once more: the idea of a gear going in without the clutch at matched revs, from his Manual Transmission, by way of wheel-bridge. None of his code is used.
- **kipavy** (gta6-wheel, GPL-3.0): where the game turns the steering into front wheel angles, where it turns the steering wheel
  inside the car, how to tell that the game drives the car itself, and where a wheel says it is in a puddle or in water. Their findings; our own code.
- **VISE** (MIT licence), **gta6-vr** (vilaherba-design, GPL-3.0) and **VIper** (GPL-3.0-or-later): how the game poses a person and how
  a skeleton lies in memory, for the hands on the wheel inside the car. Their findings; our own code.
- **kipavy** and **gorys4121** (WheelFFB, GPL-3.0): the ideas of a guard on the forces and of a gradual clutch through the game's own
  slipping clutch. The rules and the code are our own.
- **gorys4121** (WheelFFB) and **reqlay** (fp-drivecam, MIT licence, `licenses/fp-drivecam-MIT.txt`): the ideas of a drift camera and of a first person that moves
  with the drive, and where the game finishes its camera. Where the follow camera keeps its heading, and how to switch to first
  person: **jaxe** and WheelFFB. Our own code.
- **maruyamajin** (wheel-bridge, GPL-3.0-or-later): where the game keeps a car's turbo pressure, torque and extra power, how to tell
  a turbo from them, and the ideas of a thump on landing and a kick from the nitrous; how fast front wheels move up on a road and at a
  kerb, from their recorded drives; the left/right tug, where to
  look for a tyre's lengthwise force, and a force that goes on between the game's readings; the steps of the game's
  gear change, its times and its timer (quick shifts), and a gear without the clutch when the revs fit. Their findings; our own code.
- **MirachWhale**: the H-shifter setup (teach each gear, no gear = neutral, a shift mode button), from how their own
  mod does it, and testing on a Logitech RS50.
- **DriveLab** (MIT licence, `licenses/DriveLab-MIT.txt`, codefloe.com/eswrg1243124srg/DriveLab): the speed limiter and cruise control (0.6.3's
  road table reader and controller, ported to Rust), the car map, the game's component registry and the wheel, engine and transmission offsets the mod reads through it, the car names, the pause flag, the lock-up / wheelspin classifier, and where a wheel's own grip can be lowered for one physics step (0.7.6), which hot tyres use (their research and data, reimplemented in Rust).

GPL-3.0-or-later (see LICENSE), like the work it builds on. Whoever passes the DLL on passes the source with it:
`make-release.ps1` puts it in the zip.

