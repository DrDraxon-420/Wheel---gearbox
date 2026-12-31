# Changelog

## 0.73.0 – Automatic off the wheel, and a reset for every page

Both asked for by Biqjunior (2026-12-31): driving in manual with a clutch and grabbing the keyboard to shoot, "would changed it back to automatic?", and "a option to reset the settings in each panel to default". DrDraxon: "lets get his request going".

- **Automatic off the wheel** (Gearbox page, off by default; src/away.rs). When a controller or the keyboard takes over, or the wheel is switched off, manual becomes automatic. Manual comes back when the wheel drives again.
  Only if the wheel was in manual before; manual or automatic picked by hand in between stays. It comes back as it was left: paddles in the lead, or the lever's gear in without a new clutch press.
- **Reset this page**, at the foot of every page with settings, also with the arrow keys below the last row. The first press asks, the second resets; anything else is a no. Left alone: Wheel rotation, Wheelbase maximum torque, H-shifter, the controller's buttons. Controls and Wheel & pedals have none. This car: only the car you are in.
- The first section title on the Gearbox page is gone, to make room.
- CREDITS.md: Manual 6 is GPL-3.0, by DrDraxon's word.
- Log lines: "gearbox: automatic, because something else drives now", "gearbox: manual again", "menu: ... put back to default, N settings changed".
- Not tried in the game yet.

## 0.72.4 – Doge's credit

- CREDITS.md names what OnePunchDoge made: radio controls, radio volume, ignition, neutral and clutch-release shifting on the H-shifter. Asked for by OnePunchDoge.
- No change to the mod's code.

## 0.72.3 – Licence texts

DrDraxon: "sure, cover bases".

- **Added to `licenses`**: the MIT texts of VISE, Kerosene and fp-drivecam, and one file for the Rust libraries that are compiled into the DLL. CREDITS.md points to them.
- No change to the mod's code.

## 0.72.2 – No made-up shudder

DrDraxon on 0.72.1: dirt and kerbs "fine", the wet shudder "still unfelt or it is but for a hair, then it goes away so is it worth?"

- **The wet shudder is gone**, code and all. It was the only made-up part of the road. The wheel going light in the wet, dirt and kerbs are as in 0.72.1.
- The "wet road:" log line and force-data.csv no longer have it (column `shudder_nm`).
- Not tried in the game yet.

## 0.72.1 – Dirt without the stairs

DrDraxon on 0.72.0: "felt real good that i forgot i was testing for a minute"; on dirt "you right was notchy"; on the wet shudder "0.2 Nm didnt feel it lol".

- **Road feel is rounded off while the ground shakes all the time** (src/surface.rs, `ROUND`). It follows how fast the front suspension moves, which turns round several times a second on dirt. On his recording: 90 jumps of the whole force over 0.2 Nm in 20 s instead of 419 (56 without Road feel), the bumps at 0.18 Nm instead of 0.31.
  A kerb from a quiet road stays sharp; one hit while already on dirt is softer.
- **Wet shudder** 0.50 Nm instead of 0.25 at most at 100%, and no longer halved with the rear out.
- The log's "road feel:" line says how far the bumps were rounded off.
- Not tried in the game yet.

## 0.72.0 – One road, and a force meter

DrDraxon on 0.71.1: "layering everything doesnt feel right ... its like being close to a screen door", then "Sim game it. effects can stay but in its own space."

- **Road feel** takes the place of Road and ground and of Kerbs and bumps (src/surface.rs). One movement, the front suspension's own, on one curve from a ripple to a kerb. The bump pattern of our own on loose ground is gone. A knock builds up over a game reading. A wheel dropping off again counts half, or the end of a kerb was felt harder than the kerb.
  Ground that shakes all the time is turned down to about 0.35 Nm at 100%, so the tyres stay in front. Gaps in the suspension readings are bridged, 30 ms at most.
- **Wet road, in Road feel**: from the game's own grip under each front tyre. The front goes light sooner and further the wetter it is (at most 45% lighter at 100%), a slow shudder of 0.25 Nm at most while the fronts slide, and the weight back when they grip. Straight ahead and on a dry road: nothing. The shudder is ours, the rest follows the game.
- **Rear slide** follows the slide: it builds while the rear goes out (0.70 Nm at most at 100%), 0.12 Nm in a slide that stands, gone while the rear comes back. Before: two short tugs and nothing between them.
- **Puddles removed**, setting and code. The game takes no grip in one, so the tug was made up.
- **Pages**: Road & car effects is now **Sim feel** (Sim steering, Caster, Road feel, Left/right tug, Rear slide, Parked weight) and **Effects** (All effects, Engine, Gear shifts, Landings, Collisions, Flat tyres, Nitrous kick). All effects is one switch; the values stay.
- **Force meter** (Display, on): a bar under all ten gauges, from the middle to the side the wheel pushes; two marks for the hardest push of the last 4 s; red for a second when the force was at its limit. The soft lock at the end of the wheel's travel does not count.
- Settings: the higher of Road and ground and Kerbs and bumps becomes Road feel. Everything else stays.
- Log lines: "road feel:", "wet road:", "rear slide:". New columns in force-data.csv: road, tug, rear, wet, shudder and both fronts' suspension speed.
- Not tried in the game yet.

## 0.71.1 – No more holes in the force

DrDraxon: "youre telling me its been dropping this whole time and we just never sanity checked it?!" Yes: in every version since 0.20.1, the first that took the force from the game's tyres.

- **The force no longer drops out.** His recording of 0.71.0 had 70 holes in 20 s: the tyre force read as 0 for one round (8 ms) and back, the hardest from 2.3 Nm. The mod reads the tyres on its own thread, sometimes while the game works them out anew. Each tyre keeps its last whole reading over such a hole now
  (src/holes.rs): force, load, ground and slip together, for two readings or 30 ms at most. A wheel that really leaves the ground goes light about 16 ms later than before.
- The left/right tug, the locked wheels and the rear slide use the same readings and have it too.
- **Two new log lines every 30 s**: "tyre readings:" counts the holes that were bridged, "force check:" looks at the force the wheel is sent in the end and counts every time it falls away and comes back, whatever the cause.
- Not tried in the game yet.

## 0.71.0 – Weight that stays

DrDraxon, turning the parked wheel: "grainy and had jumps where it like let loose and was back again like a stair".

- **Parked weight is steady.** Its damping came on top of the weight while you turned, up to as much again, and was gone whenever the hand slowed: 0.5 to 1.0 Nm and back at 200%. The damping works only on the way back now, when the tyre pushes the rim, which is where it is needed
  against swinging. Turned quickly it is up to half as heavy as before.
- **Record the force** (Force details): one row for every round, 125 a second, for 20 seconds, starting 5 seconds after the button: rim, the front tyres' sideways force and load, every part of the force, what the wheel was sent. `force-data.csv` beside the log; more than one recording
  in a drive goes into the same file, the next start of the game begins it anew. The log says how big the steps were.
- **Blip on downshifts works with your foot off the gas.** The gas went in at the gearbox and did not reach the engine. It goes in where the pedal's does now, only while the wheels are let go, and they come back once it is out of the engine again. 0.35 s at most.
- **Quick shifts: upshifts are quicker.** The mod opens the game's clutch at once instead of waiting for it (0.16 s in a Sultan, 0.1 s in an Elegy).
- **Fixed in the log:** stopping and backing up was told as a very slow shift into first ("the gear was in after 1761 ms").
- The blip's log line says how much gas the engine really got, when, and what your pedal did.
- **REARS LOCKED on the gauge.** While the handbrake is on and both rear wheels stand still, all ten gauge styles say so in red (ALL LOCKED when the fronts stand still too). The six drawn ones show HANDBRAKE in amber until then; it was red before. The four plain ones show it in place of mph.
  It only looks: how the handbrake brakes is unchanged.
- **Every handbrake pull in the log**, two lines: which wheels locked, how slow each of the four tyres got against the road, for how long, how fast the fronts slid sideways, the pedals and clutch; then the car's and each tyre's speed every 0.1 s for the first 2 s.
- Not tried in the game yet.

## 0.70.0 – A blip on the way down

DrDraxon: "yea add auto for paddles".

- **Blip on downshifts** (off by default): on a paddle or controller downshift the wheels are let go, the engine gets full gas until it is at 96% of the revs the lower gear needs, then the wheels are back. 0.3 s at most; given up after 0.12 s if the revs do not rise.
  Not with the clutch pressed, not in the automatic, not with the H-shifter, not at a crawl. The log says from which to which revs and what the gear needs.
- **A pause no longer costs the gearbox** (WingVIn, 2026-12-30): the mod gave the right gearbox up when the game had not updated it for 3 s, also when the game was paused. Now only time in which the game updates other cars' gearboxes counts.
- **Every shift has its log line.** Two shifts within 2 s left only the first. The line also says when the game's own clutch was open.
- Not tried in the game yet.

## 0.69.0 – Quick shifts and matched revs

DrDraxon, about the clutch in wheel-bridge: "i thought thats what we did with shifting, take it, and same with rev match".

- **We did not have it.** Paddles and the H-shifter told the game which gear to take, but the game's own wait inside the change was left as it was.
- **Quick shifts** (off by default): the game's shift timer is set past its wait in a shift to the gear you picked. Out of neutral or with the clutch in, the game's own clutch is not waited for either. Not in the automatic, not for the drift partner.
  Nothing is written if the numbers do not look as expected.
- **Rev-matched shifts** (off by default, H-shifter with Clutch needed): the mod measures, while a gear drives the wheels, how fast the engine turns for the road speed. In neutral it knows from that what each gear needs. Within 10% of the top revs the gear
  goes in without the clutch. Above 4 m/s, never reverse, never a gear that would over-rev.
- New log lines: how long each shift took, with quick shifts on or off; the revs a gear without the clutch had and needed.
- What the game does in a shift and where its timer lies: maruyamajin (wheel-bridge). The idea of matched revs: ikt. Our own code.
- Not tried in the game yet.

## 0.68.0 – A steady beat

DrDraxon on 0.67.0: "how about we fix timing, rather than smoothing, we need a solid pipeline, also as lightweight in everything".

- **Why it was uneven:** his log says 118 rounds a second at a setting of 125, and 45 to 78 forces a second at the wheel while driving. Every oversleep was added to the next round. Reading the tyres and sending the force each asked for "at least
  8 ms since the last time" inside an 8 ms round, so a round a hair early skipped one or both. And a force that built up slowly was held until it had changed by 0.3%.
- **The rounds lie on a fixed grid now** (src/beat.rs): an oversleep is not carried on, a stall is not made up for with a burst.
- **No reading and no force is skipped** because a round came early. Changes from 0.1% are sent.
- **The wheel's thread goes before the game's workers** when the processor is full.
- **Spring, damper and vibration go out one at a time**, and one effect is asked at a time whether it still plays. Before, up to four messages went with one force.
- **The disk is asked after the force is sent**, not before (whether the settings file was edited).
- **Fewer questions to Windows:** the game's window found last time is looked at first, instead of every window ten times a second. The drawn dashboards keep one picture and hand it over only when a pixel changed.
- New log line every 30 seconds, "beat:": rounds a second, late ones, where the longest round went, forces sent and held back.
- Not tried in the game yet.

## 0.67.0 – The ground in the wheel

DrDraxon on 0.66.1: "ground felt like nothing. it felt like just tyre force and how much of it".

- **Why:** rough ground came to about 0.09 Nm at 100%, next to 0.3 to 1.1 Nm from the tyres in his drive. A road gave exactly nothing, and front wheel movements smaller than a kerb were thrown away.
- **Rough ground is Road and ground now.** On a road it plays the small, quick movements of the two front wheels on their suspension, as the game has them; nothing is made up, a flat road stays quiet. On loose ground the bumps are about three times
  as strong, bigger on gravel than on grass, and each front wheel rolls over its own. Bumps too quick to be more than a buzz are left out. It never pushes to one side. The setting keeps its value.
- **Left/right tug** (off by default): the rim is pulled aside when one front tyre pushes or brakes harder than the other. Idea and where to look from wheel-bridge (maruyamajin), our own code. The mod first checks that the number it reads
  really is that force, against how the car speeds up and brakes; until then, or if it is not, there is no tug and the log says so.
- **Fill in the force** (off by default): the steering force goes from one game reading to the next as a line. It comes up to one reading (about 25 ms) later.
- **Tyre smoke thins out until it is gone**, about 1.5 to 2 s for Light, 3 to 3.5 s for Normal, 6 s for Thick. Before, it hung for 14 s and vanished at once.
- The log says every 30 seconds how strong road, ground and tug were.
- **Drift camera lets go of the view as soon as you move it**, with the mouse or a stick, in any loader. It stays where you leave it and eases back after 1.5 seconds of rest. Before, it did not notice a mouse that the loader turns the view with.
- Not tried in the game yet.

## 0.66.1 – The camera fix is gone

DrDraxon on jaxe: "it will not let me look at the car when i move the mouse, f8 changes auto center".

- **The mod no longer turns the outside camera back behind the car** while the wheel drives. It did that past the loader's own hook, so F8 on jaxe and Vehicle Camera Auto-Center in WingVIn had no say. Every call goes on to the game and the loader as it came now.
- It is not needed any more on jaxe: in 26 of DrDraxon's sessions the game itself asked for the follow in 99% of the frames.
- **Drift camera** (off by default) still turns the view, and takes it back 1.5 seconds after the mouse rests. Head movement and the camera button are as before.
- The log says every 30 seconds how often the camera was left alone, and how often the game itself held it.
- Not tried in the game yet.

## 0.66.0 – The 3D smoke in WingVIn

- **3D tyre smoke, dust, grass bits, gravel and spray are drawn in WingVIn too**, with the same look and the same menu settings as on jaxe. WingVIn draws with Vulkan, so the smoke has a second way to the graphics card; its shaders are the same.
- **It needs FSR or DLSS as WingVIn's upscaler.** With the built-in one, XeSS or none there is no step to draw in; a message and the log say so.
- The mod looks at the game's own upscaler call there to know which part of the picture is in use. The call goes on unchanged.
- The smoke is never drawn into a picture whose kind or camera is not known; the log says why.
- On jaxe nothing changes: the shaders are the same to the byte. Not tried in the game yet.

## 0.65.0 – The drift partner and controllers in WingVIn

- **The drift partner can be made in WingVIn.** WingVIn keeps the game's list of thread data in a place of its own; the mod reads that place from the game's code now, instead of giving up.
- **Controllers in WingVIn**: B / X shift, LB is the clutch, B + X together switch manual, View + Start opens the menu. WingVIn hands the mod every controller before the game gets it; the rules are the same as on jaxe.
- A controller that goes away while its clutch button is held no longer leaves the clutch in (WingVIn).
- The log says when the first controller came through, when a controller first shifted and when it opened the menu.
- On jaxe the partner and controllers go the same way as before. Not tried in the game yet.

## 0.64.1 – The hooks go in under WingVIn

DrDraxon's log of 0.64.0 in WingVIn: it loads and the menu works, but nothing reaches the game ("no free page near the image for hook thunks").

- **The hooks have a place now.** The game had taken all the memory around itself before the mod looked for room. The mod takes its room before the game starts, and WingVIn itself puts the hooks in.
- **The mod's part that runs every frame cannot get stuck** when WingVIn or another mod asks the game for the player and that goes wrong.
- The log says where the room is, how many hooks went in, and that the other hook on the car camera is most likely WingVIn's own.
- On jaxe nothing changes. Not tried in the game yet.

## 0.64.0 – Loads in WingVIn

DrDraxon: "can we add this to the mods compatibility? in its own mod folder says it is made for another mod loader and wont load/enable".

- **The DLL has WingVIn's start function** (`pengvin_mod_entry`) now. The same DLL still goes into jaxe's mods folder; there nothing changes.
- **A folder ready for WingVIn** in the zip: `WingVIn\wheel_gearbox`, with the info file its launcher shows.
- In WingVIn the mod waits for the game's first frame before it hooks anything, as WingVIn changes the game's code while it starts.
- A second copy of the DLL, or another version of the game, is refused, and WingVIn's log for the mod says why.
- The 3D smoke, dust and spray stay off there with a message: they need jaxe's FSR step.
- The log says so when a loader did not let a hook into the game's code, under any loader.
- Not tried in the game yet.

## 0.63.0 – Spray in the rain, more grass, logs that stay

DrDraxon, after a drive with 0.62.0: "only dust seems to work on dirt", "had rain on and it didnt seem to work".

- **Rain gives spray.** Up to now only the game's number for a wet road counted, which no log has ever confirmed. Now the rain level the game gives counts too, whichever says more. A road that is still wet after the rain keeps its spray.
- The rubber smoke gets less and dirt turns to mud in the rain by the same number.
- **Grass a bit stronger**: dust 0.55 of dirt's (0.40), blades a third larger and about a third more of them.
- **The last five logs are kept** as wheel-gearbox-1.log (the last start) to wheel-gearbox-5.log.
- New log line: "ground: the game's road wetness 0.00, rain 0.80; taken as 1.00 wet".
- Not tried in the game yet.

## 0.62.0 – The engine in the wheel, and a look at the game's rumble

DrDraxon, on the plan for the game's controller rumble: "no rumble?".

- **New: Engine** (Road & car effects page), off by default: a soft beat at idle, a finer one with gas at high revs, almost nothing at a steady speed, nothing in electric cars or in the air. It is made from the
  car's own revs and your gas, not from the controller's rumble. How strong it is, is our choice: at 100% and full Overall strength 0.08 Nm at idle, 0.22 Nm at most.
- **The log tells what goes to a controller's motors**: each rumble with how long, how strong, the speed and the revs, and a summary every 30 s while the wheel drives. Nothing is changed on its way.
- Not tried in the game yet.

## 0.61.0 – Dirt, grass and spray

DrDraxon, on Volumetriks' dust, clods, grass bits, gravel and spray: "yea lets use thier stuff".

- **New: Dirt, grass and spray** (Weather & smoke page), on by default, only with the 3D smoke. How much goes by Tyre smoke (Light, Normal, Thick).
- Dirt, sand, grass, gravel, mud and snow each give their own dust and their own bits: clods, grains, blades, stones that bounce. A wet road gives spray and drops, by speed. Soaked dirt flies as mud.
- **The ground is read from the game**, tyre by tyre: it gives the name of what the tyre stands on ("terrain_grass_short"). Without a known name its own rough mark counts, as dirt.
- The dust takes some of the colour the ground has in the picture. Kept lighter than in Volumetriks.
- The smoke on a dry, hard road is not changed.
- Off the road and in the wet the 3D smoke now runs all the time you drive, so it costs the same there as in a drift.
- Not tried in the game yet.

## 0.60.0 – Two kinds of tyre smoke

DrDraxon: "update the smoke with things from voumetriks and then see how we can improve on that as well, we want it to be better than vanilla but we also dont want it to be over exaggerated either".

- **New: Kind of smoke** (Weather & smoke page): "3D smoke" or "The game's own, fuller". Tyre smoke (Off, Light, Normal, Thick) counts for both and keeps its value.
- **The game's own, fuller**: the game's tyre effect is started once more at each of your tyres that slides, as big as it slides, and stopped when it grips. Needs no FSR. Whether the game starts it for us is not known; the
  log and a message say so if not.
- **3D smoke made anew**, with parts of Volumetriks (MIT): cells of 12.5 cm around the car (25 before) and a 96 m trail; whirls at the tyres; smoke that thickens in the air; curls of four sizes; light from the
  game's sun or moon; a shadow on the road; less smoke on a wet road; the six nearest cars push it.
- **Ours on top**: the smoke lies on a road that slopes, and slow motion slows it too.
- **Fixed: under 20 pictures a second the smoke ran in slow motion.** It keeps real time down to 10 now.
- **New: 3D smoke replaces the game's** (on by default). While the 3D smoke is drawn, the game leaves its own tyre smoke out, for other cars too. It comes back on foot, with the smoke off, or without FSR.
- Never drawn at more than 620 lines. On a software graphics device it takes about a third less time than the old smoke. On a real card: not measured.
- Not tried in the game yet.

## 0.59.1 – Only F5 is left, F8 no longer freezes the mod, Auto start on

DrDraxon: "auto start works and should be on by default", "take out f7, f3, f2, f8 it lives in the menu, f4 can live in the menu as a button". Biqjunior: "If i Press f8 wheel stop working and cant even open the wheel menu(F5)".

- **F2, F3, F4, F7 and F8 are gone**, also when set to another key in the settings file. New buttons in the menu: **Manual or automatic** (Gearbox page), **Wheel on or off** (Wheel & pedals page),
  **Restart force feedback** (Force feedback page). The gauge and Direct inputs were switches in the menu already. "Wheel on / off" and "Shift mode" stay on the Controls page, for a button on the wheel.
- **Fixed: switching the wheel off could freeze the mod, menu included** (0.58.0 and 0.59.0). The mod let go of the wheel, and in Biqjunior's log that never came back. Now the wheel goes limp and stays open, also when a
  controller or the keyboard takes over, and the force comes back without opening it again.
- **Letting go of the wheel asks less of its driver**, where it still has to be done (Restart force feedback, force feedback switched off, unplugged, the game closing): two calls fewer.
- **The log names the step** if the wheel's driver does not answer again: "the wheel's driver was asked to let go and has not answered".
- **Auto start is on by default.** It is switched on once for everyone who had 0.59.0; switched off after that, it stays off.
- Not tried in the game yet.

## 0.59.0 – Auto start, and the Shift mode button goes all the way round

Biqjunior: with the ignition button off "the car only turn on using the keyboard". DrDraxon: "add an auto start toggle that auto starts the car when you enter and when off defaults to pressing gas".

- **New: Auto start** (Everyday driving page, off until switched on). The engine starts when you get in.
- **New: the wheel's gas pedal starts the engine** when Auto start is off, or when the engine went off later. One press, one try. Not while the menu is open.
- **Ignition button on: neither of the two does anything.** The wheel starts the engine only with that button, standing still with the brake pressed, or the clutch in manual, as before.
- **The Shift mode button goes on to manual with paddles** after H-shifter with clutch, then back to automatic. In that step the lever does nothing. Before, it went from H-shifter with clutch straight to automatic.
- **Fixed: the message for a switched off Ignition button** named a page that is gone ("enable in Car buttons"). It says where the switch is now: Everyday driving.
- The log says who started the engine and how long it took.
- Not tried in the game yet.

## 0.58.0 – The force straight through DirectInput

DrDraxon: "do a third with the rewrite to direct input with the latest build".

- **The force goes to Windows' DirectInput directly**, no longer through SDL. It says "for ever" with the value Windows has for that, which SDL cannot send. So a wheel with a small timer (Biqjunior's Simagic, 35 seconds)
  has nothing to end, and nothing is started again every 20 to 28 seconds.
- **The same force:** strengths, direction, Reverse force direction, spring, damper and vibration go out with the same numbers as before. SDL still reads the wheel, pedals and buttons. Settings stay.
- **When it does not work on a wheel, the force goes through SDL as in 0.57.2**, with the restart on a timer. Also after the wheel stopped answering three times; F4 tries DirectInput again.
- The log says which way the force goes, and why when it is SDL.
- Not tried in the game yet, and not on a real wheel.

## 0.57.2 – The force no longer goes away after 35 seconds

- **Fixed: the force went away after about 35 seconds on a Simagic Alpha EVO Sport, until F4** (Biqjunior). The mod tells the wheel to play its forces for ever, but on Windows that arrives as a very long
  time instead. A driver with a small timer reads it as about 35 seconds, and goes on saying the forces are playing. That fits the 35 seconds to the second; the driver itself could not be looked into.
- **The forces are started again before that**: 20 seconds after the last start, as soon as the steering force is under 10%, and at 28 seconds whatever it is. On every wheel, without closing it. How strong the
  force is and how it feels is not changed.
- Each restart is a line in the log, with the seconds, the force at that moment and how many of the four effects started. A refused one says so and is tried again every second.
- Not tried in the game yet, and not on a Simagic.

## 0.57.1 – Tyre life in seconds, and drift tyres from a trainer

DrDraxon, after driving 0.57.0: "thats short as hell for a drift car", "i did do it through a trainer and in shop shows em but idk what game reads em as so we should have that setting in secs".

- **Tyre life is in seconds of drifting**: 10 to 1800, 180 to start with. Only sliding counts, a real slide counts in full whatever its angle and speed, and a second without sliding gives a third of a second back.
  Before, 100% came to about 35 seconds in his drive, and nothing said so. The old percentage is not taken over.
- **Tyres the game does not name last the whole Tyre life**, like drift tyres. So the number is right whatever the game says is on. Before, they counted as road tyres. Named others last a share of it: road 70%,
  sport 67%, track and lowrider 65%, muscle and rally 60%, off-road and drag 55%, vintage 50%.
- **Fixed: drift tyres put on by a trainer were not seen.** A trainer can add a part with the game's own command, which leaves it beside the slot the shop reads, and the slot still says none. The mod now also reads
  the list of all parts on the car, every 5 seconds while Tyre heat is on. Bulletproof tyres are found the same way.
- Heat, the colour on the gauge and the loss of grip come slowly over the life of the tyres now. The gauge blinks in the last tenth or so of it, not for most of it.
- The log says after how many seconds of sliding a tyre burst, and lists all parts of the car when none says what tyres are on.
- Not tried in the game yet.

## 0.57.0 – Tyre heat, blowouts, and a gauge you can move

DrDraxon: "id like it to damage the tire and pop like burst into pieces if possible due to the excess heat and air pressure that would build". Tyre heat is off until switched on.

- **New: Tyre heat** (Drifting page). Each of the four tyres heats up by how hard it slides or spins, and cools as it rolls. Hot, it loses up to a fifth of its grip. Kept hot, the pressure inside builds until that tyre
  really bursts, with the game's own command. Only the car you drive; the drift partner and traffic are left alone. Cars with four wheels only, no bikes.
- **The tyres that are on decide how long they last**, read from the car's own parts: drift tyres longest, then road, sport, track and lowrider, muscle and rally, off-road and drag, vintage. The Drift tyres switch counts as drift tyres.
  Worked out: a burnout on the spot bursts a road tyre after about 25 seconds, a drift tyre after about 40, a vintage one after about 16.
- **Tyre life** makes them last from a quarter to four times as long. **A burst tyre**: down to the rim, or flat.
- **New: Repair tyres**, a button on the Drifting page and one for the wheel (Controls page). Four good, cold tyres on the spot, whatever broke them. Works with Tyre heat off too.
- **New: bulletproof tyres are recognised**, from the game's own answer and from the part for it. They get hot and slip, but never burst.
- **On all ten gauges:** the four tyres go from grey over amber to red, blink shortly before they burst, and have a white edge and the word BULLETPROOF when they cannot. TYRES HOT is a new sign on the dashboards.
  With Tyre heat off the Cockpit's tyres show the sliding, as before, and the other gauges look as before.
- **New: the gauge goes anywhere.** On the Display page, pull it with the mouse, or use Gauge position "anywhere" with Gauge across and Gauge down. **Gauge grid** makes it jump to lines 2, 5 or 10% apart. The five fixed places are as they were.
  The four plain gauges now show on the Display page too, as the dashboards did.
- **No pieces flying off:** no command for that was found in this game. The tyre is gone down to the rim instead.
- Not tried in the game yet.

## 0.56.0 – Sim steering

DrDraxon: "can we try to copy assetto corsa? that one felt the best". One switch on the Force feedback page, off until switched on. Off, the force is the same as before.

- **New: Sim steering.** The front tyres' force, which was always the game's own, now pulls through the two levers it has in a real car and in Assetto Corsa:
  the suspension's (caster), which stays in a slide and turns the wheel into the countersteer, and the tyre's own, which is gone just before the front lets go.
- **New: Caster**, 0 to 12 degrees, 5 to start with. Higher = heavier and a harder pull into the countersteer. Lower = lighter, and a clearer warning before the front slides.
- **What it replaces while it is on:** Weight transfer, Weight left in a slide, Goes light after. They are dimmed and keep their values. In his drifts Weight transfer took the wheel down to half on the gas, on top of the 70% left in a slide.
- **On his own three recordings** (nothing else changed): the wheel is a fifth to a half heavier in a slide and steadier, and about as heavy as before at the hardest corner. It never reached the wheelbase's limit.
- **A firmer middle, and what keeps it calm:** the wheel is firmer around straight ahead. A little extra damping there, only while the front tyres grip, is meant to keep it from swinging with the hands off. In a slide it runs as free as before.
- The log says every 30 seconds how strong the pull was with the front tyres gripping and sliding, with Sim steering on or off, so the two can be compared.
- Assetto Corsa's own code is closed. This is written from what its makers and others say about it, and from tyre textbooks.
- Not tried in the game yet.

## 0.55.0 – steering help for the drift partner

- **Changed: the partner steers by itself, like a controller with the game's steering help.** The front wheels follow where the car slides, and go so much further that the front
  tyres push as hard as the car needs. Before, your recorded steering was the base and could be corrected by 8 degrees or so. That was too little in DrDraxon's Elegy, whose front
  wheels spin along, and it lost the car. The help reads how fast its tyres turn, so it is not made for one car.
- **Your recording is the suggestion:** angle, speed, turning, gas, brake, handbrake, clutch and gear. Your steering itself is not copied any more. Off the line, the line comes first.
- **Fixed: no drift where your gear is too high for it.** His Coquette's partner crept along in third at 1500 rpm. It takes a lower gear when it bogs, and goes back to yours.
- **Fixed: wedged in a semi trailer** it pushed for nine seconds and tried again. Now one try back and one forward, then it is put back 10 metres further on.
- It never locks its wheels on the brake in a slide.
- The log says "its driver died" instead of "its driver is gone" when that is what happened. New lines at each checkpoint: "partner's steering help" and "partner's slides", with what
  the game's own steering help wanted to add in the partner's car and in yours.
- The game's own help is not used: whether it works for a car with a driver of the game's is not known. The new line will tell.
- Not tried in the game yet. The settings of the help were searched on models of his three cars, made from his partner-data.csv.

## 0.54.0 – two more Christmas looks

Only colours. Everything of 0.53.1 is in it, and nothing drives differently.

- **Candy cane:** deep red panels, the pages in red and white stripes. On the gauge the revs go from mint to white, then red.
- **North Pole:** a blue night, the pages in the colours of the northern lights. On the gauge the revs go from green to ice blue, then red.
- Both are in Menu theme and in Gauge colours, after Christmas. Nobody gets them without picking them.
- The knob of a switch is dark where the switch is nearly white. Blade and Christmas look as before.
- Not tried in the game yet.

## 0.53.1 – the grip reading, right

- **Fixed: a car's grip peak could be read far too high.** The log said 16.5 degrees for DrDraxon's Elegy, his own recording of that drive shows about 6. When a quick slide went past
  the angles in between, the mod took the first one it had seen after the gap. Now every degree around the peak has to be read first. The fault is older than 0.53.0, but 0.53.0 kept
  the number for the next drive.
- **Fixed: grass and sand no longer count.** They grip less at every angle and bent the road's curve; two odd readings of his Sultan (3.5 and 9.5 degrees) came after driving on them.
- A reading takes longer now, and driving only on loose ground gives none. A wrong number kept by 0.53.0 goes with the next reading.
- Tried on his three recordings from hundreds of starting points: 5.5 to 8.5 degrees, nearly all 5.5 to 7.5. It was 5.5 to 20.5.
- Not tried in the game yet.

## 0.53.0 – each car's grip, remembered

- **New: the grip peak read from a car's front tyres is kept for the next drive.** The wheel goes light past it in a slide, and until it was read, nothing went light: a minute
  of driving in DrDraxon's 0.51.0 log, with the rear out over nine times, after every start. A car that has been read once now has it from the first corner.
- The car is still read again after every start, and the newest reading is kept: a car can have other tyres by then. When the two differ, the wheel goes over to the new one
  in a few seconds.
- **Changed: a car's very first reading comes in over 5 seconds.** It came in at once, in the middle of the slide that gave it.
- Kept in a small file of its own, `wheel-gearbox-grip.json`, beside the settings. The settings file is not touched. Deleting it is safe: the cars are read anew.
- No new setting. With a reading in place the force is worked out as before.
- Not tried in the game yet.

## 0.52.0 – Christmas colours

Only colours. Nothing drives differently, and every setting stays as it is: whoever wants Christmas picks it.

- **Menu theme, Christmas:** pine green panels, a red name block, snow-white text, and the pages as a string of lights (red, green, gold, ice blue, orange).
- **The gauges in it:** the revs go from green to gold, then red; the gear is gold. Red is kept for the redline, the brake, sliding tyres and warnings.
- **Gauge colours, Christmas:** the same for the six dashboards, with any menu theme.
- Blade was known to the code as "the last theme". A theme after it would have taken its page colours; it has a name of its own now. Its menu is the same as in
  0.51.0, pixel for pixel.
- Not tried in the game yet.

## 0.51.0 – a menu that explains itself

Only names, places and explanations. Every setting of 0.50.0 is there with the same steps and limits, nothing drives differently, and saved settings and buttons
stay: they are kept under names of their own, not under what the menu calls them.

- **Fifteen pages in a new order:** setting up (Controls, Wheel & pedals), how it steers and feels (Steering, Force feedback, Force details, Road & car
  effects), the car (This car, Gearbox, Everyday driving, Drifting), the extras (Turbo & cheats, Weather & smoke, Camera & slow-mo, Display), Help.
- **What belongs to the car you are in is on one page** (was on three), and so is everything that bumps, tugs or thumps (was on four).
- **Every explanation is written again:** what you notice, what lower and higher do, and where to start. No more names of other mods, formulas or old settings in them.
- **Water is Puddles, Wet road is Ground wetness,** and each says where the other one is.
- A row the car has no value of its own for says "usual" and what that is; before, the text ran into its slider.
- The chosen value on a yellow or green page is dark on light, so it can be read. Help entries no longer show arrows that did nothing.

| Before | Now | Page now |
| --- | --- | --- |
| Water | **Puddles** | Road & car effects |
| Wet road | **Ground wetness** | Weather & smoke |
| Surface | **Rough ground** | Road & car effects |
| Strength | **Overall strength** | Force feedback |
| Tyre force | **Cornering for full force** | Force feedback |
| Minimum strength | **Weight left in a slide** | Force feedback |
| Fade end | **Goes light after** | Force feedback |
| Tyre scrub | **Parked weight** | Force feedback |
| Stiffness, Breakaway torque, Relaxation length | **Parked: builds up**, **at most**, **lets go after** | Force details |
| Full-strength speed, Zero-strength speed | **Parked: full below**, **gone above** | Force details |
| Frame smoothing | **Force smoothing** | Force details |
| Damping cap | **Damping at most** | Force details |
| Friction release | **Friction lets go above** | Force details |
| Range per vehicle / Fixed ratio | **Same range / Same ratio** | Steering |
| Car, Bike, Boat | **Range: cars**, **bikes**, **boats** | Steering |
| Steering ratio | **Ratio: all cars** | Steering |
| Steering ratio in this car | **Ratio in this car** | This car |
| Steering lock in this car | **Steering angle** | This car |
| Engine power in this car | **Engine power** | This car |
| Traction loss in this car | **Wheelspin** | This car |
| Handbrake by pull | **Gradual handbrake** | Drifting |
| Anti-lag bleed-off | **Bleed-off time** | Turbo & cheats |
| Slow motion (the switch) | **Slow motion button** | Camera & slow-mo |
| Moving first person | **Head movement** | Camera & slow-mo |
| Pad: shift up, shift down, clutch | **Shift up button**, **Shift down button**, **Clutch button** | Gearbox |
| Limit offset, Cruise slows | **Over or under the limit**, **Cruise slows down** | Everyday driving |
| Gauge overlay, Dashboard colours | **Show the gauge**, **Gauge colours** | Display |
| Controls: Dashboard | **Gauge style** | Controls |

Same name, other page: Force in this car and Range in this car (This car), Rear slide, Gear shifts, Landings, Nitrous kick, Collisions and Flat tyres (Road & car
effects), Drift tyres, Drift score and the partner (Drifting), Anti-lag, Added boost, Nitrous in any car and Insane reverse (Turbo & cheats), Rain and Tyre smoke
(Weather & smoke), Drift camera (Camera & slow-mo), Ignition button, Blinkers cancel, Speed limit, Walk with pedals and Turn with wheel (Everyday driving),
the Invert lines, Reverse force direction and Force safety (Wheel & pedals), the tuning guide (Help).

- Not tried in the game yet.

## 0.50.0 – second cleanup

Everything of 0.49.0 is in it. Nothing new in the menu, and every setting that is still there keeps its value.

- **Gone from the menu: Road feel, Body roll, Quick detail and the two crossovers.** Driven without them, nothing was missing. Kerbs and bumps,
  Surface and Weight transfer do that work. With those five at 0 the force is the same as before, to the last digit.
- **Gone inside: checks whose question is answered.** What the car's steering does against the wheel (dips, flicks, the assist's share), how
  often the game reads the wheel's presses, where the camera is a frame later, whether the rim follows the force (never clear in a real
  drive; the hands-off check after a steering setup stays), which way the force swings near centre, what name and grip a puddle has, what
  number a road surface has, and the suspension data. With them nearly half of the lines in the log (197 of 433 in his 0.48.0 log).
- **Lighter on the way:** a wheel is read from the game in one go instead of eleven, the gearbox is looked up 4 times a second instead of over 100,
  the game's tyre curve is no longer gathered once its grip peak is known, and the game is no longer asked for its steering angle once the
  car's steering lock is measured.
- **Fixed: "weight transfer: from 0%" in the log.** That was no car, not a light nose.
- The tuning guide says how to make countersteering lighter: Minimum strength, on FFB tuning.
- Not tried in the game yet.

## 0.49.0 – anti-lag that spools faster and bleeds off slowly

- **Changed: with Anti-lag on the turbo builds faster,** about twice as fast as the game's at good revs. Low down, where the game hardly builds any,
  it takes about half a second to full. Gas with the clutch in builds twice as fast as before too, still only to about 9 psi.
- **Changed: the pressure bleeds off slowly** when you are not at full gas, from full to nothing in 6 seconds. Before, it was held for 5 seconds
  and then gone at once.
- **New: Anti-lag bleed-off** (Experiments page), 1 to 30 seconds.
- **Fixed: half gas in a drift dropped the pressure.** The hold ended once the gas was a third in for 0.3 seconds, and only full gas builds.
- **Changed: Added boost goes in steps of 1 psi.**
- Removed: the one try whether the engine takes more than full pressure (it does not: the game keeps 14.5 psi at most), the 30 second torque
  line and the counting of kept writes. The line about a lift is shorter: what was there, what was left, how long to full.
- Not tried in the game yet.

## 0.48.0 – cleaned up

Everything of 0.47.0 is in it. Nothing new in the menu, and every setting that is still there keeps its value.

- **Gone from the menu: Sensitivity** (it cancelled itself out, and above 100% it stopped the car short of full lock), **Full rim** as a steering
  mode (set the range to your Wheel rotation: the same thing; a profile that was on it is changed over by itself) and **Partner on drift
  tyres** (a route knows which tyres it was recorded on; one from before 0.44.2 gets normal tyres until it is recorded again).
- **Gone inside:** the old force feedback model, which the menu could not reach any more, the old suspension kick that Kerbs and bumps replaced,
  and 32 of the 140 saved settings, which did nothing. The force itself is worked out as before.
- **Fixed: the check for a reversed force direction never ran.** It sat inside the old model. The log now says every so often whether the rim moves
  with the force ("direction check").
- **Fixed: "a game reading every 35 ms" in the log was a fixed number.** It is measured now.
- **Fixed: with Direct inputs off the range did not steer.** The soft lock held the rim at the range while the car was still steered over the
  whole rim. Fixed ratio and the ranges now count there too.
- Not tried in the game yet.

## 0.47.0 – a clutch kick builds boost

- **Changed: Anti-lag builds boost with the clutch in.** Gas on the clutch fills the gauge, faster with more revs, at about half the speed of
  an engine under load and only to about 9 psi of the car's 14.5. What was there already is kept, as before. Before this a kick at walking
  pace began with an empty gauge and ended with one.
- **After the clutch comes out that boost stays for a second** and then fades, unless the car makes more itself. At the low revs of
  such a kick the game would let it go at once.
- Off the clutch nothing changes. Without Anti-lag nothing builds. In a car without a turbo it needs Added boost, as before.
- The log's line about a kick now says what the clutch built and what was left half a second later.
- The one try whether the engine takes more than full pressure never got its turn in the last drive; it now needs a shorter pull.
- Not tried in the game yet.

## 0.46.0 – kerbs, water and the weight on the nose, felt in the wheel

- **New: Kerbs and bumps** (Road & parked feel page, off until switched on). A quick knock as a front wheel is pushed up, to the side that
  hits, harder the faster it goes up. A speed bump under both wheels gives a jolt with no side. The body rolling or diving does not count.
- **New: Water** (same page, off). The game keeps what each tyre stands in. A front tyre in a puddle tugs the wheel to its side, then mostly
  lets go; under both tyres there is no pull, only uneven water. In a slide no pull stays.
- **New: Weight transfer** (Force feedback page, off). The steering gets heavier as the nose loads up under braking and lighter as it lifts on
  the gas. It never pushes by itself, and in a slide it only ever makes the wheel lighter.
- **Renamed: the old Weight transfer is Body roll** and sits on Road & parked feel (was Parked feel). It works as before and keeps its value.
- **Fixed: hard kerbs were thrown away as reading errors.** The mod took a whole frame's movement of the wheel for 8 ms of it, so a kerb read
  about four times too fast.
- One landing does not hit twice: while the landing thump plays, the knocks leave it alone.
- The log says how many knocks and puddles there were, and whether the game itself gives less grip in a puddle.
- Not tried in the game yet.

## 0.45.0 – turbo pressure, anti-lag, added boost, landings and the nitrous in the wheel

- **New: Anti-lag** (Experiments page, off until switched on). The game keeps a turbo pressure of its own. Off the gas or on the clutch the
  mod holds it where it was, for 5 seconds at most, and lets go when you are back at full gas. No more power than the car has. It does
  nothing in a car without a turbo.
- **New: Added boost** (same page, off, 5 to 45 psi). Extra engine power that follows the car's own boost gauge: it builds at full gas,
  drops when you lift and stays there with Anti-lag on. Works in every car. On top of Engine power in this car.
- **New: Landings and Nitrous kick** (Drift & handbrake page, both off). A thump when both front wheels come down, harder the higher the
  jump was, and a short shudder as the nitrous fires.
- The log says whether a car has a turbo, what every lift did to the pressure, with and without Anti-lag, whether the game keeps the
  value it is given, and how the torque goes with the pressure. In a turbo car with Added boost on it also tries once, for a quarter
  second, whether the engine takes more than the gauge's own full pressure.
- The partner's copy of your car gets the power set in the menu, not the added boost.
- Not tried in the game yet.

## 0.44.5 – the partner stays closer and gets itself unstuck

- **The partner stays closer to your line on a lap.** It was allowed 3 m to either side and met something that stood there, on both laps.
  Now it aims to stay within a metre, still a little differently every lap. It cannot see walls or posts, only your line.
- **New: stuck, it gets itself free.** Standing for over a second, it backs up 5 m with its nose turning to the line, drives over to the
  line and goes on. Three tries, 8 and 11 m the next times, then it is put back on the route as before. It does not back into your car.
- The log says each time where it was stuck, how far it backed up, and whether it got back.
- Not tried in the game yet.

## 0.44.4 – a lap that goes round at speed

- **Fixed: the partner ran wide at the start line of a lap and hit things.** A lap began with your pulling away, and the mod wrote the speed
  you came round at over it: 46 mph, straight on, at full gas, into a bend. Now the recording runs on past the start until you are as fast
  and as sideways as the first time, and the lap goes round there. Your pulling away is kept as you did it, and the partner does it once.
- **Fixed: pulling away, the partner steered on into any turn it was in** instead of for the line.
- More than 5 m wide of its line the partner comes off the gas and slows down. When it is lost, the game's driver brings it back at 22 mph at most.
- Laps from before this version still load, but keep their wrong start: record a new one. The log says so.
- Not tried in the game yet.

## 0.44.3 – the partner drives in your gear

- **Fixed: the partner's car shifted by itself in the middle of a slide.** A route now also records your gear and clutch, and the partner's
  car is held in that gear, the way manual does it in your own car, and gets your clutch. Pulling away it still shifts by itself. Routes
  from before this version know no gears: record a new one.
- Where you slide past 45 degrees the partner goes only half as far beyond that, so the drift lasts.
- After losing the car it takes over again where the route is calm for a bit, or after 2.5 seconds back on the line.
- **New: `partner-data.csv`** beside the log: your car while you record and the partner's while it drives, twenty times a second (speeds,
  angles, pedals, gears, the tyres' loads and forces). Rewritten at every start, 8 MB at most. It only reads.
- The log says how long the partner was in your gear, and what it was doing when it lost the car.
- Not tried in the game yet.

## 0.44.2 – the partner catches its slides

- **Fixed: the partner kept spinning.** Where you hold the front wheels nearly straight in a deep slide, it did the same but could only
  correct them by about 8 degrees, too little to catch the car. Now it can countersteer all the way from there.
- **The partner gets the tyres you recorded on.** A route now knows whether you were on drift tyres. The menu's switch only counts for
  routes recorded before this version.
- **Changed: the Slow motion button** switches on with one press and off with the next, so there is nothing to hold while you drive.
  Getting out of the car ends it too.
- The log no longer says "the WRONG way round" about a driver who hardly countersteers, and says per checkpoint how far the partner's
  front wheels were corrected.
- Not tried in the game yet.

## 0.44.1 – left is left, and first person on the camera button

- **Fixed: the partner did not drive like the recording.** The mod did steer the partner's car, but read its front wheels with left and
  right swapped, took that for a no and left the driving to the game. The recorded front wheels were swapped the same way. A route
  recorded with 0.42.0 to 0.44.0 is put right when it is loaded: no need to record it again.
- Which side the game counts as left is now measured on your own car, and the log says it. While the mod drives the partner it also
  checks once that the car turns the way it is steered; if not, the game's driver takes over instead of steering the wrong way.
- The log also says once per run what the partner's foot brake did, as it does for the handbrake.
- **Fixed: the Change camera button left first person out** when you drove from outside. The mod only knew the view while first person was
  already on. If it still has to leave it out, the log says why.
- Not tried in the game yet.

## 0.44.0 – cameras

- **New: Drift camera** (Drift & handbrake page, off until picked). The outside camera looks where the car is really going, and a
  little into the corner, instead of where the nose points. Drift camera angle sets how much of the slide it turns with. It goes back
  behind the car in reverse, at walking pace and in a spin. The mouse has the camera first, until it rests for 1.5 seconds.
- **New: Moving first person** (same page, off until switched on). The driver's head turns into corners and slides, leans with the turn
  and moves a little under braking and gas. It rests while you look around, look back or aim. The number is how strong it is.
- **New: Change camera button** (Controls page). Normal, drift camera, first person, and round again. jaxe's own V key keeps working.
  First person that you went into with the button ends when you get out of the car.
- The drift camera writes five numbers into the game's camera each frame. The moving first person writes the camera's direction and
  place. Switched off, neither writes anything.
- The log says every 30 seconds whether the game takes the drift camera's direction, and which view the game is in.
- The ideas are from WheelFFB (gorys4121) and fp-drivecam (reqlay); the code is our own.
- Not tried in the game yet.

## 0.43.0 – the driver's hands on the wheel

- **New: Hands slide on the wheel** (Steering page, under Wheel in the car; off until switched on; needs Wheel in the car). The
  driver's hands go along with the wheel inside the car for a quarter turn to each side, then stay there while the rim slides through
  them, so the arms do not cross on big turns. Coming back, they take hold again.
- Within a quarter turn the arms are the game's own, untouched. Aiming or shooting from the car, getting out, and the game driving by
  itself give them back as well.
- Before the first change the mod works the arms out for a moment and compares them with the game's. If the two do not agree, it never
  changes them, and the log says how far off it was.
- Known: a long sleeve may not follow the arm all the way. The hands do not let go and grab again (hand over hand).
- How the game poses a person was found by VISE, gta6-vr (vilaherba-design) and VIper; the code is our own.
- Not tried in the game yet.

## 0.42.0 – the partner drives like your recording

- **The partner copies how you drove.** Recording a route now also keeps your steering, gas, brake, handbrake and the angle of the
  car, every 2 m. The mod drives the partner's car with that and corrects it all the time, so it should slide where you slid.
- **A lap is driven freely**: up to 3 m off your line and a little different every time. A route from one place to another is
  driven close to the line.
- Before each run it checks, with a short turn of the front wheels during the count of four, whether its steering reaches that car. If
  not, it tries once more while rolling, and else the game's own driver follows the line as before. The log says which.
- When it spins or slides 12 m off, the game's driver brings it back to the line, and the mod takes over again.
- A route recorded before this version still works, but only for the line and the speed. Record it again.
- **Fixed: the partner crept round at 14 mph.** It was sent to a point too close ahead and slowed down for it.
- **Fixed: the partner's car appeared far away.** The copy is now made 10 m in front of your car, and the screen says where it is and
  how far, again when it is put on the start line.
- **Fixed: a Sultan was scored as rear drive** when its wheels were read just after getting in.
- **Steering at the last step is built in.** The switch is gone; it is part of Raw steering now.
- Partner speed only counts between 85 and 110% while it drives like your recording.
- Not tried in the game yet. In a simulated car (not the game's physics) it got through every one of 75 tries.

## 0.41.0 – gradual clutch

- **New: Gradual clutch** (Gearbox & cruise page, off until switched on). The clutch pedal lets the engine's drive in bit by bit over
  part of its travel, instead of all at once at the bite point. The number is how much of the travel that takes: 30% is a good start.
  Clutch bite point is the middle of it.
- Manual only, with a clutch pedal. The engine never stalls. The controller's clutch button stays on or off.
- With the H-shifter set to Clutch needed, press the pedal right through the bite to change gear. The new gear is in before the wheels
  get anything.
- It uses the game's own state for a slipping clutch and gives the game's own values back before every gearbox update.
- The log has one line for every release: how long the bite took, and what the revs and the speed did.
- The idea is from gta6-wheel (kipavy) and WheelFFB (gorys4121); the code is our own.
- Not tried in the game yet.

## 0.40.0 – the steering wheel inside the car

- **New: Wheel in the car** (Steering page, off until switched on). The steering wheel inside the car turns as far as yours, degree for
  degree. The game's own stops at about 135 degrees. Asked for by tizx07.
- The driver's hands stay the game's: past about 135 degrees the arms look wrong. That is a separate job.
- It stands aside while the game drives the car itself, while a controller drives, and where another mod already turns that wheel.
- The log says whether it works in the car you are in, with the game's angle and yours.
- Where the game turns that wheel was found by kipavy for gta6-wheel; the code is our own.
- Not tried in the game yet.

## 0.39.0 – force safety

- **New: Force safety** (Devices page, under Reverse force direction; off until switched on). One switch for two things.
- After half a second or more without forces (a pause, a menu, getting in, taking over from a controller) they come back over a
  second instead of at once. The soft lock is there straight away.
- When the forces drive the wheel to the end of its travel, they are cut for 1.5 seconds and come back over a second; 4 seconds if it
  happens again within a minute. If the rim is still at the end, they wait until you bring it back. When it looks like the force
  direction is set wrong, the screen and the log say which way to set Reverse force direction.
- A wheel that spins to the countersteer in a drift is left alone, and so are quick hands: tried on a simulated wheel with six
  kinds of base and rim. Not tried on a real wheel yet.
- The idea is from gta6-wheel (kipavy) and WheelFFB (gorys4121); the rules are our own.

## 0.38.0 – steering at the game's last step

- **New: Steering at the last step** (Steering page, off until switched on). The wheel's steering goes in right where the game turns
  the front wheels, not one step earlier. What the game's own steering help still added in slides (0.02 of full lock on average, up
  to 0.05) no longer reaches the wheels, and the steering no longer waits for the next frame.
- Switched off, or where it cannot work (another mod is there, a bike, no fresh value from the wheel), the car steers as in 0.37.0.
- It stands aside while the game drives the car itself (the cinematic camera's auto-drive).
- The log says when it works in a car, how often it is used, how old the wheel's value was, and how far off the game's own value
  would have been.
- Found by kipavy for gta6-wheel; the code is our own.

## 0.37.1 – the partner's own driver, in a copy of your car

- **Copy of your car** (on; a switch on the Score & partner page). The partner gets the car you drive, or drove last: same model,
  paint, parts and dirt, and the engine power this mod adds. Power from a trainer is not copied. Switched off, it takes a car
  that stands there, as in 0.37.0.
- **Its own driver.** The mod has the game make one, a character the game's files call a racer, so nobody has to walk nearby any
  more. If the game will not make one, someone from the street is taken as before, and the log says why.
- **Let the partner go** removes the driver and then the copy. A car someone sits in is never deleted, it is left to the game.
- Partner drives can be pressed while the partner is still on its way; it goes once it is there.
- A wrong value in these game calls crashes the game. The mod reads what they need from the game each time and does not call when
  any of it is not as expected. The log's last line before such a call starts with "making a car" or "making a person".
- Not tried in the game yet.

## 0.37.0 – drift score and a first tandem partner

Made from 0.33.0. The clutch kick, boost and anti-lag of 0.34.0 to 0.36.0 are not in it.

- **New page: Score & partner.** Everything on it is in the menu; no wheel buttons.
- **Drift score** (on; a switch turns it off). Points for angle and speed while the rear tyres slide, shown at the top of the
  screen while you drift. Balanced for rear and all-wheel drive: full angle points at 40 degrees with rear drive, 38 in the '90
  Elegy, 34 in the Sultan, by how much of the drive goes to the front. Changing direction keeps a run going for 1.2 seconds; a
  spin or a crash loses it. The log has every run with and without the balance.
- **Record a route** by driving it once. Back at the start makes it a lap. Kept for the next time you play.
- **A tandem partner.** Takes the car you got out of last, or the nearest one, puts someone who walks nearby at the wheel, and
  sends it round your route, checkpoint by checkpoint, at the speed you drove (50 to 130%), on normal or drift tyres. It waits
  if you fall far behind and is put back when it gets stuck. It drives with the game's own driver, which is not expected to
  drift on purpose: this version is to see what it does.
- Once for each partner the mod pulls its handbrake for half a second and steers it for 0.4 s on a straight, and the log says whether
  that reaches the car. The next step, the mod drifting it, depends on that.
- Not tried in the game yet.

## 0.33.0 – front drive, line lock and two-step taken out

- **Removed: Front drive in this car.** The game kept putting its own split back, so it did nothing useful, and it slowed the
  game by about 11 ms an update while it was set.
- **Removed: Line lock and Two-step**, with their two buttons. Settings saved for all three are dropped when the profile loads.
- The Drift & launch page is now **Drift & handbrake**: rear slide, gear shifts, handbrake by pull and slow motion, unchanged.
- 0.32.0 is the last version that has the three.

## 0.32.0 – the drive split reaches the wheels

- **Fixed: Front drive in this car did next to nothing.** The game copies the split to the wheels only now and then, so the wheels
  kept the old one. The mod now sets it on the wheels too, and puts it back whenever the game renews it.
- **The percentage is now what the front wheels really get.** The game gives them half the number in its handling: a stock '90 Elegy
  sends 10% to the front, not 20%, and a Sultan 24%. A number set in 0.31.0 therefore means about twice as much now.
- Cars that do not drive all four wheels are left alone, and the mod says so.
- **Fixed: the rear slide feel cut out in deep drifts.** It looked at the forward speed only; now at the whole speed.
- The log says what the wheels had, when the game changes it, and how fast each tyre spins under full gas.
- Not tried in the game yet.

## 0.31.0 – front drive per car, drift and launch

- **New: Front drive in this car** (Handling page). How much of the drive goes to the front wheels, 0 to 100%, for this car only.
  Stock again when you get out. A car whose handling other cars share is left alone.
- **New page: Drift & launch.**
- **Rear slide** and **Gear shifts**, felt in the wheel (both on at 50%): a tug toward the countersteer when the rear steps out
  and one back when it grips; a thump on every gear, and a grind when a gear does not go in.
- **Handbrake by pull** (off by default): the handbrake brakes by how far you pull it.
- **Line lock, Two-step and Slow motion** (off by default): buttons that work while held. Set them on the Controls page.
- Backfires are not in: no name for the game's own backfire effect was found, and the mod does not guess one.
- None of this has been tried in the game yet.

## 0.30.1 – rain stays on jaxe

- **Fixed: rain faded in and out about every 8 seconds.** jaxe's Dynamic Weather Fix (on by default) ends a slow weather change
  unless it is asked to stay. The mod did not ask; now it does.
- That same fix lets go of any kept weather after 15 to 120 seconds. The mod looks every second and puts the rain back at once,
  before the sky has changed. Over a weather a script keeps, it still blends.
- The log says what the game kept and was blending to when the rain was let go.

## 0.30.0 – 3D tyre smoke

- **New: tyre smoke with volume**, Handling page, off by default. Off, Light, Normal or Thick, and a brightness.
- Smoke comes from the game's own tyre data: how far each tyre slides or spins, on tarmac, touching the ground.
- Drawn with plain DirectX 12 in jaxe's FSR step, so it is not tied to NVIDIA. It needs FSR as the upscaler in the launcher.
- Nothing is drawn, and FSR's call is passed on untouched, while it is off or 14 seconds after the last smoke.
- The log says when it connects, the first picture with smoke, what it costs the graphics card, and why it is not drawn.
- Not tried in the game or on a real graphics card yet. The game's own tyre smoke is still there too, other cars do not push
  the smoke, and FSR is not told how the smoke moves, so it may smear a little.

## 0.29.2 – rain works on this game

- **Fixed: "rain is not available in this game version".** The mod believed the game had at most 128 weather types and gave up
  above that. It has 168 (counted in the running game by Kerosene).
- **Rain is picked by the game's own names**: drizzle, rain or heavy rain (AM_Drizzle, AM_Rain, AM_HeavyRain). The plain RAIN is
  swapped by the game for another type, which the mod would have taken for a script changing the weather, every 8 seconds.
- The mod asks the game which weather it keeps and which it blends to before it puts rain back, and before it hands the
  weather back. A weather a script set meanwhile is left alone.
- The log says what the wet road did: the game's own road and puddle wetness before and after. When rain is refused, it says
  how many weathers the game counted.

## 0.29.1 – paddles work in the H-shifter modes

- **Fixed: the paddles did nothing in manual while an H-shifter mode was on.** Pulls were thrown away in both H modes, so a
  shifter with five gears could not get an 8-gear car past 5th. Now whichever was moved last picks the gear: a paddle pull
  takes over from the gear the car is in, and moving the shifter takes it back. The paddles never need the clutch.
- **Both paddles together no longer drop the car into neutral** when an H-shifter mode is on: it keeps its gear and the
  paddles shift.
- **It says when no clutch pedal is set up**, on screen and in the log, when "H-shifter with clutch" is picked or refuses a
  gear.
- With the lever in R, the first paddle pull goes to first.
- The log names every shift ("shift up pulled: 5 to 6 of 8") and who picks the gear.

## 0.29.0 – controls page, dashboards, weather, flat tyres

- **Controls page rebuilt** as one grid of every control in groups, each set up on its own, lit while pressed, with every held
  button on any device named below. It replaces the Controls list and the Car buttons page; the directions moved to Devices.
- **Setup waits longer**: 30 seconds for one button, 20 in a guided run. A pedal is done when it is back up, a steering end when
  it is held still. The page stays open during setup.
- **Fixed: the button that started a setup (usually A) could not be bound**, since it was already held when the step began. It
  counts again once let go, and letting it go is no longer taken for the press.
- **Skipping keeps the old button.**
- **Input kept from the game**: everything during setup; the buttons, the mouse and the camera while the menu is open (driving
  and walking go on). It ends by itself if the mod stops answering.
- **Six dashboards** and six colour sets, drawn by the mod itself with smooth edges and glow, in a window of their own.
- **Headlights and blinkers call the game directly** (they were controller taps). New: hazards, folding roof, cabin light,
  nitrous (the game's own nitrous action). Blinkers cancel after the turn.
- **Weather control**: rain through the game's weather, picked by the rain amounts in its own weather table (its
  rain function does nothing in this build, by VISE's analysis); a held wet road.
- **Flat tyres and bare rims in the force feedback**; forces rest on the car's roof.
- **Cheats**, off by default: drift tyres, nitrous in any car; by switch, wheel button or code.
- Lock, power and traction loss moved to the new Handling page, with the weather and cheats.
- Removed: the bundled hotkeys and paddles setups (each is set on its own now), the controller-tap route for the lights.

## 0.27.24 – works beside mods that hook the same spots

- **Force feedback works again with jaxe v2026.12.23.3.** That jaxe hooks the same game function the mod uses for
  its once-a-frame update (`PLAYER_PED_ID`). The mod stood down, so it read nothing from the car and force feedback
  had nothing to work with. That hook only reads, so it now goes in front of the other mod's and hands every call on
  to it: both run, and nothing the game or the other mod sees changes.
- **The rule for every hook:** a hook that only reads passes the call on (the frame update, the camera call, XInput).
  A hook that changes something (raw steering, the gearbox, the game's actions, the pad writer) checks the game's
  bytes first and stands down if anything else is there.
- **The log names who was there:** the other mod's file when its code is in one, or says it is not sure (code on a
  page outside every module).
- Car camera fix from 0.27.19 (as 0.27.23).
- Code comments: version history taken out (it lives here), empty "Research" menu header removed.

## 0.27.22 – H-shifter commit on clutch release

- Hold the previously committed H gear while a physical clutch press is held, with torque disconnected. Commit only the final lever position on release (both H modes); no intermediate neutral or raw ratio in HUD/SimHub. Clutch-required mode still rejects a pedal-free gear engagement; pedal-free neutral remains immediate.
- Atomically publish H gear and clutch-cycle latch; use one snapshot for the H limits and displayed/exported logical gear. Keep an already-open clutch open through a gearbox update if a release arrives mid-update. Existing native physical gear range caps unchanged.
- Same read-only signed gear export and SimHub encoding. Preserve automatic, paddle shift, radio, ignition settings and FFB.
- Added regression tests for exact 1→2 sequence, R/N, blocked gear, gear unavailable, raw-ratio changes and native caps. Windows build/in-game validation pending.

## 0.27.21 – radio volume and ignition persistence

- Added separate learnable Radio volume down/up buttons; 10% steps using the existing guarded game media preference from Enhanced Driving and Enhanced Motion. Fresh readback, range checks and supported-image/writable-page checks. No system or master audio write.
- Added native keep-engine-running-on-exit (`SET_VEHICLE_KEEP_ENGINE_ON_WHEN_ABANDONED`, hash `0x17C5DC7CEAB64580`, RVA `0x04A93B50`; identity verified at runtime, data source https://gta6.gg/natives/0x17C5DC7CEAB64580/). Manual ignition sets persistence only for the confirmed running vehicle, clears before stopping, does not remove on exit, and restores stock flag when manual ignition is disabled in a vehicle previously managed by this mod. No forced restart of an unattended vehicle.
- Existing bindings, radio names, H neutral, gear export, FFB and SimHub protocol unchanged.
- Static validation only; Windows build and in-game validation pending.

## 0.27.20 – radio names and neutral contract

- Embedded all 22 recovered station labels from the previous observed radio enumeration; no separate INI required. Existing user-configured name overrides still work.
- Explicit regression tests for releasing any H-shift gear or reverse into N without clutch, in both H modes; held clutch alone does not force N when a gear is engaged. Existing behavior preserved.
- Documented precise existing Enhanced Motion/SimHub encoding (N = UINT32_MAX, R = 0, forward unchanged). Signed wheel export remains compatible. No new SimHub protocol or decoder.
- Windows compilation and in-game validation pending.

## 0.27.19 – cockpit integration

- Radio on/off and previous/next station: queued direct radio commands, checked native fallback, confirmed readback and optional verified name table.
- Optional manual ignition (Yes/No, default No) and dedicated button, in automatic and manual. Physical brake/clutch interlock, verified stationary speed, engine readback, wheel drive interlock.
- Logical H Neutral published immediately; read-only signed `wg_effective_gear_v1` DLL export for a separate telemetry bridge.
- Existing lights, windows, FFB, camera and motion code unchanged beyond the scoped command/ignition integration.
- Windows build and in-game tests are pending; see README and SIMHUB-HANDOFF.md.

## 0.27.18

- **The car camera follow works next to jaxe.** jaxe already hooks the game's camera auto-center call, so 0.27.16
  refused to hook it ("another mod there?"). Now the mod hooks it on top: while the wheel drives and the mouse
  rests, the game's own follow runs; every other call goes on to jaxe's hook as before.

## 0.27.17

- **Moving the mouse while driving no longer drops the frame rate.** The pedals still went to the game's controller
  as triggers in direct mode (a leftover from when Manual 6 found the car by them; the gearbox reads the car itself
  now), so the game saw a controller in use and, with the mouse moving, switched between controller and keyboard
  every frame, reloading its button prompts each time. The pedals now only go into the car directly.
- (from 0.27.16) the car camera follows the car while the wheel drives and the mouse rests.

## 0.27.16

- **The car camera follows the car again.** Since the wheel stopped being a pretend controller (0.27.0) the game
  took the player for keyboard and mouse, and in that mode its car camera stays where it was left. While the wheel
  drives and the mouse has not moved for 1.5 s, the game's own auto-center now runs as it does on a controller
  (truekeys' find of the call). Move the mouse and the camera stays where you put it until it rests again.
- (from 0.27.15) H-shifter reverse: the pedals swap on the controller too (no front-wheel lock); renamed devices.

## 0.27.15

- **H-shifter reverse no longer locks the front wheels.** In R the throttle was backward in the direct inputs but
  still pressed the controller's "accelerate" trigger, which the game took as braking while rolling back. In R the
  pedals now swap on the controller too.
- **A device under a new driver name is still yours.** A driver update can rename a device ("G920 ..." became
  "Logitech G920 ..."), which changes its ID; the shifter stayed closed until it was set up again. Devices now match
  without the name part, and the bindings move over by themselves (the log says so).

## 0.27.14

- **The paddles are paddles; the rim's B and X are B and X.** The paddles used to be set up as the pad's B and X,
  which left a rim's own B and X buttons with nothing to do. Now the paddles have bindings of their own (they shift;
  on foot and in menus they still act as B and X), and **Set up rim buttons** asks for the rim's B and X too, so in a
  car B does the lights and X the door as on a controller. Profiles move over by themselves: your paddles stay
  paddles. Run Set up rim buttons once to give B and X their rim buttons.
- The rim's B goes back in the menu too.

## 0.27.13

- **Backspace goes back in the menu** (a controller's B too): out of a page to the page list, and from the page
  list the menu closes. Start or Back still close it at once.

## 0.27.12

- The game's controller counts as there until its pad update has been quiet 1.5 s (it flipped between the
  controller and the game actions every few seconds; the game skips its pad update now and then).
- Car buttons bound in older versions to entries that are gone are dropped from the profile.

## 0.27.11

- **Car buttons keep working when a controller takes over.** A handover rested the rim's buttons too, so the
  lights, windows and high beam went dead until the wheel took back. Now only steering, pedals and force rest.
- **No false handovers from a controller's buttons.** With the game's controller pressed, any button on a real pad
  (the menu, the map) counted as driving; now only its triggers and left stick do, and never while the mod's menu
  is open.
- **Forces stop when the game closes, even when it closes fast.** The mod watches the game's own window messages
  (close, destroy, end of session) and stops the forces before the game goes on closing (at most 150 ms). A close
  the game cancels (a "quit?" it stays from) brings the forces back after 3 s.
- Radio next / previous station removed: the game never reads those actions from a mod (0 reads in the log).

## 0.27.10

- **Car buttons, after testing:** headlights and indicators are the controller's taps again (they worked, and the
  game keeps its own state that way); front windows are the game's window native (the controller's X was the door);
  new **Radio: next station** and **previous station** press the game's radio actions without the menu; the radio /
  car menu hold stays. High beam is the game's native. Door / window and the native headlights / indicators of
  0.27.9 are gone.

## 0.27.9

- **Car buttons are the game's own vehicle functions:** headlights, high beam, indicator left and right, front
  windows. Each press toggles them through the game's natives (VISE's table and notes for this build), whatever the
  controller or loader; the log says what each press did. Horn stays the game's horn action; radio / car menu is a
  hold of the controller's D-pad left. Door / window by X is gone (the windows have their own button now).
- (from 0.27.8) H-shifter reverse drives, quick shifter teaching, soft lock at most 4 Nm.

## 0.27.8

- **H-shifter reverse drives.** With the shifter in R the throttle pedal now backs the car up (and the brake
  brakes); before, the throttle asked the game for forward and it flipped between 1st and R. In a forward gear the
  brake never reverses the car.
- **Teaching the shifter quickly works.** A gear you already moved into during the pause after its prompt counts
  now; before it was never seen and the step ran out.
- **Soft lock at most 4 Nm.** It used the base's full force (8 Nm on an RS50 pushed the rim back off the lock).
- The log names the car's gear slots when it finds the car (to see whether the game has a neutral of its own, for
  telemetry tools that show the game's gear: in H neutral they still show the last gear).

## 0.27.7

- **The wheel presses the game's own controller.** The game takes most car functions only from its controller, so
  the wheel's buttons, D-pad, pedals and sticks now go into the game's controller inside the game (truekeys' pad
  writer): B the lights, the D-pad the radio and indicators, X the door, A the handbrake, as on a pad. No XInput,
  whatever the loader. When the game has no controller (VODKA's keyboard mode may not), the wheel falls back to the
  game actions (walking, pedals, horn); the log says which.
- **Car buttons slimmed:** horn, headlights, indicator left and right, radio / car menu, door / window. They press
  the controller for you in a car (a tap, or the radio's hold), so a rim button can do them without being B or the
  D-pad. Engine, camera, phone, map and the second page are gone.
- Handover with the game's controller pressed: a real controller is told by its own input, the keyboard by W A S D.

## 0.27.6

- **The wheel lets go when the game exits.** The game closes its window first and then ends the process without
  warning, so the last force stayed on the wheel (full lock). Forces now stop the moment the game's window is gone.
- Car buttons: the 0.27.5 log shows the game resolves every action but never reads headlights, indicators, camera,
  wheel menu, engine or shoot through the value rows (and the horn is read but does not sound): those go through
  another path in the game. Next build picks that path.

## 0.27.5

- **Car buttons fire now (taps above all).** The game counts a press as "just pressed" for the one frame where an
  action's value differs from the frame before, so the wheel's values must step exactly once a frame, right after
  the game's input update (truekeys' finding). They stepped on the script tick instead: a tap could count twice
  (headlights on and straight off) or be missed. The step now hangs on the game's input update.
- **Headlights is the game's VEH_HEADLIGHT_NEXT** (a controller's B tap in a car, per truekeys); in a car the rim's
  B does it too. The other headlight action is on More car buttons. A Headlights button set in 0.27.1 to 0.27.4 is
  on the other one: set it again.
- The log says, for each car button press, whether the game's controls have it and how often the game read it
  while held.

## 0.27.4

- **Set up rim buttons asks for the D-pad too** (up, right, down, left). On rims whose D-pad is four buttons (Moza
  ES: 5 to 8) it did nothing before: not in the game's menus, not in the mod's menu. A rim with a hat skips them
  (Space).

## 0.27.3

- **The rim's D-pad can be a car button or hotkey** (indicator on D-pad left, and so on). The menu shows it as
  "D-pad left". In a car that direction does the car control instead of the D-pad's.
- **Switches that rest "on" bind now.** A car button or hotkey takes the first rim button that changes either
  way, so a radio or pit limiter switch that reports on at rest is caught when you press it.
- **More car buttons page:** handbrake on a button, shoot, aim, headlight mode, radio next and previous track, the
  exterior toggle, roof, change seat, duck, cinematic camera, pause menu.
- In a car the rim's A is the handbrake and RB shoots, as on a controller.

## 0.27.2

- **Car buttons page.** The car's own controls, each on a rim button of your choice: engine, get out, horn,
  headlights, indicators, change camera, look behind, radio (next, previous, on / off), the wheel menu, phone and map.
  Pick a row, press A, then press the rim button; Left clears it. Set only the ones you want, nothing to skip
  through. In a car the button does its car control instead of its pad button; on foot it is its pad button again
  (the horn button still jumps on foot). It leaves a wheel hotkey on the same button, those work everywhere.
- **jaxe's pads are left alone.** The mod no longer points jaxe away from its own SDL pad input (it did that so the
  wheel could be a pad, which it no longer is): PlayStation pads work alongside the wheel again. XInput is read only
  for a real controller's shift buttons in the manual gearbox.

## 0.27.0

- **The wheel is no longer a pretend controller.** Its buttons, hat, pedals and walking press the game's own
  actions (FiveNine's truekeys method and table): each button does what the same controller button does, so existing
  setups keep working, but nothing goes through XInput any more. It works the same on vodka, larp and jaxe, and next
  to a real controller or keyboard-and-mouse mods (JF PC Native). Walking is the game's analog move.
- **Controller or keyboard takes over by itself.** Drive with a controller or the keyboard and the wheel rests: no
  steering, no pedals, no force. Leave them alone for 1.5 s and turn the wheel or press a pedal: the wheel drives
  again. On foot the wheel's walking steps aside while you walk with them. The wheel on/off hotkey still works.
- The XInput hook stays only for a real controller's shift buttons and the menu's View + Start.

## 0.26.1

- **Traction loss in this car steps aside for other mods.** When the value the mod wrote changes in the same
  handling, something else writes the field (a trainer's handling menu): the mod now leaves it to that writer and
  does not put its stock back. Before, it took the other mod's value for the new stock: Nova's traction slider at
  x1.15 turned the mod's 3.0 into 3.45, and resetting then wrote 3.45 into a Sultan whose stock is 0. A new handling
  (the game rebuilt it) is still written again as before.

## 0.26.0

- **Force direction set by itself.** After Set up steering (or Set up everything), with hands off for 2 s, the wheel
  gets a gentle push one way and then the other (0.3 s each, 12%); the rim's movement says whether the force pushes
  the way it should, and Reverse force direction is set from it and saved. The log and the screen say what it found;
  if the rim did not follow (hands on it), nothing changes. The switch stays, for wheel software that flips the
  direction later.
- **Stripped what is done** (findings kept in NOTES.md):
  - Experiments: Map the wheel objects (and the field mapper), Log the road surface (the surface probe), Watch grip
    switches (the grip watch). Insane reverse stays.
  - Drift tyres in this car (no felt difference; Traction loss in this car does the job). Profiles with it load as
    before, the setting is dropped.
  - The car-entry log dump (about 25 handling-module lines each time you get in) and the search for the game's tyre
    data blocks (never found one; the grip peak comes from the game's own tyre forces).
  - The 30 s car-map report (contact patch, slip ranges, tyre load and suspension ranges): data for building the
    map, not for tuning. The ground, grip-peak and steering-lock lines stay.
- Pad emulation stays until the game-actions build replaces it (rim buttons and walking would have nothing in its
  place).

## 0.25.12

- **The safety cut-out follows the car, not the window.** Forces used to stop whenever the game window lost focus or
  the game's pause flag came on. On vodka both tripped while the game kept running (no menu, no other window on
  screen) and the wheel went slack mid-drive, with every other mod off. Now forces fade only when the car's own
  motion stops updating: moving, and every motion reading bit-for-bit the same for 0.4 s (a real pause, a menu, a
  loading screen; a stale reading still fades as before). Driving with the game behind another window works, as in
  most games. The pause flag and focus changes are still logged, marked as not stopping anything.

## 0.25.11

- When the game window loses focus, the log names what took it: the window's title and program ("in front now:
  "..." from X.exe"). A Simagic on vodka logged "game paused" then "window not in front" with no menu or window
  showing; this says which program does it.

## 0.25.10

- **The gauge shows N in neutral.** Reverse and neutral were both kept as 0 for the overlay, so neutral (and an
  H-shifter gear the car does not have) showed R. Now R is reverse only and N is neutral.
- **The log says when forces stop for the game's sake:** "game paused" / "game resumed" and "game window not in
  front" / "back in front". The mod fades the force out in both cases by design, but did it silently: a log where
  the force dropped "after about 35 s" ended with the car frozen (the same motion reading twice) and no reason.
- The "never asked XInput" note no longer assumes jaxe: other loaders (vodka) read pads through SDL3 too and can
  see the wheel as a pad of their own, a rim button then acting as the pad's Start (the pause menu).

## 0.25.9

- **H-shifter boxes stay open.** Only the devices the profile reads are polled, and that list left out the
  H-shifter's buttons and the wheel hotkeys. A shifter box with nothing else set up on it (a Thrustmaster T500 RS
  Gear Shift next to a Simagic wheel) was closed right after its setup, so in H-shifter mode the car sat in neutral
  and would not move under full throttle. A profile with only a shifter or hotkeys also counts as set up now.

## 0.25.8

- Engine power in this car is given once the setting holds still for 0.6 s (scrolling from +50% to +400% gave the
  car all 35 steps in between, a log line each). Back to stock still acts at once.
- 0.25.7 checked on the Gudsen R3: Reverse force direction by the force's sign drives the same as before (no
  runaway, centre as before); traction loss 1.5 then 5.0 and power +50% to +400% written and held on the Sultan.

## 0.25.7

- **Reverse force direction works on Simagic wheels.** It flipped the constant force's direction, which Simagic's
  driver ignores on a one-axis wheel, so the switch did nothing there and a wheel that pushed the wrong way locked
  to one side with no way out. It now flips the force's sign, which every driver follows (the same force where the
  direction already worked, so Moza, Gudsen, Logitech etc. keep their setting).
- **The force follows the steering setup.** A steering axis set up backwards (left read at the high end) turned
  the force around on the rim, so setting the wheel up again the other way round made it push away from centre.
  The force is now turned with it; Reverse force direction stays a property of the wheel only.
- Restart force feedback waits half a second before opening the wheel again (a Simagic refused an immediate
  reopen every other time), and a failed open is tried again after 1 s instead of 5.

## 0.25.6

- **Engine power in this car** (Ratio & this car): stock to +400%, through the game's own power native
  (SET_VEHICLE_CHEAT_POWER_INCREASE, the one Nova's top speed setting calls: its 1.5x is +50% here). Given when you
  get in and once a second after (the game puts its own back now and then), stock again on the car you leave.
- **Traction loss in this car**: the drive handling's low-speed traction loss (+0x108), written as a value from 0.0
  to 5.0 (stock leaves it alone). Read from Nova: its slider multiplies the stock value and skips a stock value
  below 0.01, and the Sultan's stock is 0, so on the Sultan Nova's 1.75x never wrote anything. Shared handling left
  alone, stock back when you leave, written again if the game rebuilds the handling (three times a minute at most).
- 0.25.5's log: drift tyres leave the ground grip alone (1.000 tarmac, 0.683 rough, on and off).

## 0.25.5

- Watch grip switches: the front-left ground grip (wheel +0xB00/+0xB04) is never muted now. It is logged as
  "ground grip FL" whenever it moves by 0.01 or the reduced-grip bit flips, with the bit's state on the same line.
  In 0.25.3 it was muted after 3 seconds (drying rain moved it a little every tick), so what drift tyres do to it
  was never seen.

## 0.25.4

- **Drift tyres in this car** (Ratio & this car page). The game's own reduced-grip switch for one car: on when you
  get in, off when you get out, kept per car. Found by reading Nova's drift mode (it calls the game's reduce-grip
  native, then checks bit 0x20 of the word at +0xFC of the car's slot-12 part) and confirmed with Watch grip
  switches: the bit followed Nova's switch on and off and nothing else changed with it. One write on entry, one on
  exit; only a bit this mod set is cleared; if the game clears it (a respawn or repair) it is set again, three
  times a minute at most. The force feedback follows the lower grip by itself.
- Watch grip switches also showed what Nova's other switches write: **Drivetrain swap** is the drive handling's
  front drive bias (edf48412 +0x64: 0 rear, 0.5 all, 1 front wheel drive) and **Handbrake force** its +0xCC.

## 0.25.3

- **Watch grip switches now watches every handling module** of the car you are in, so another menu's traction loss,
  power or top speed change shows as the exact field and value it writes. Fixed: its first reading could come before
  the car map was ready, so the starting values showed as "not read".

## 0.25.2

- **Experiments: Watch grip switches** (read only, off at start). Logs every change, four times a second, in the
  car's slot-12 part (where the game's reduced-grip flag sits: bit 0x20 of +0xFC, the bit Nova's drift mode checks),
  the `edf48412` handling module (Nova's drift level writes +0x64) and the front-left tyre's grip and wet fields. A
  field that keeps changing is muted after 12 changes, so switches stand out. For working out a per-car "drift
  tyres" or "wet grip" setting: flip the other menu's switch and change the weather while it runs.

## 0.25.1

- **Steering mode (Steering page)**: one choice instead of two switches. Range per vehicle: every car's full lock
  lands at the same rim range, so each car's ratio is worked out from its own lock (nothing to set per car). Fixed
  ratio (was 1:1): one ratio for every car. Full rim: the whole rim is full lock. Same settings underneath, so
  profiles carry over as they were.
- **Settings that do nothing in the current mode are dimmed**, marked "(not used)", and skipped by the keys and the
  mouse: the ranges with a fixed ratio, the ratios with ranges, the soft lock with full rim.
- The Car range's help shows the ratio it works out to in the car you are in (e.g. 720 deg on a 68 deg lock: 5.3:1).

## 0.25.0

- **Menu: no page ever scrolls.** The long pages are split so every page fits on one screen: Force feedback, FFB
  tuning, Parked feel (tyre scrub), Steering, Ratio & this car, Controls, Devices, Gearbox & cruise, Display, Tuning
  guide, Experiments. A test checks every page fits.
- **Menu: accents.** In the Blade theme each page has its own colour (sidebar dot, section bars, switches, sliders,
  chips, the force bar); section titles have an accent bar.
- **Road texture removed.** The made-up texture from 0.24.3 is gone; Surface (the game's own ground) stays.
- Reverse force direction lives on the Controls page only (it was on two pages).

## 0.24.3

- **Surface reshaped: jolts, not a buzz.** 0.24.2 played rough ground as a steady shake (a vibration at 10-30 Hz),
  which feels like a buzz. Now it is uneven torque through the steering: bumps of random size and side, eased from
  one to the next, big ones about 2.5 m apart and smaller ones about 0.9 m apart, so they come quicker with speed
  and never in a steady rhythm. How big they are is the game's own bump size for that ground: the log shows three
  kinds of rough ground (bumps 0.153 grip 0.81; 0.190 grip 0.68; 0.319 grip 0.50, likely gravel or sand), and the
  last is the strongest. Smooth road gives nothing from the game.
- **Road texture (new, Force feedback page).** Made up, not from the game, as asked: a fine grain and a slow sway on
  smooth road, so tarmac is not dead smooth. It fades out on rough ground, where Surface takes over. Off by default;
  50-100% is subtle.

## 0.24.2

- **Surface follows the real ground.** 0.24.1's surface search found it in each wheel object: a material number
  (+0x128; the same on all four tyres on one surface), a rough-ground flag (+0x13c), the grip the ground gives
  (+0xb00: 1.00 on road, 0.68 to 0.81 off it) and the size of its bumps (+0xb14: 0 on road, 0.15 to 0.19 off it).
  All changed together, at the same moments, on all four wheels. Surface now uses them: nothing on smooth road (the
  fake buzz is gone), a rumble on grass, dirt and gravel as big as the game makes that ground's bumps, quicker with
  speed. If the ground cannot be read, the old small texture stays.
- The log names each new ground under the front-left once per car (material, rough or smooth, grip, bumps), so
  the materials can be named later.

## 0.24.1

- **Menu: up and down move the sidebar.** On the sidebar, up and down go through the pages and right or A opens
  the page; up from a page's first setting goes back to the sidebar. Down stops at a page's last setting instead of
  jumping out.
- **Menu: mouse.** While the menu is open it takes the mouse: click a page in the sidebar, click a switch to flip
  it, a choice to move it on, a button twice to start it, click or drag a slider bar to set it, and the mouse wheel
  moves up and down. The game never loses focus. If the game keeps the cursor hidden or locked in the middle, the
  mouse cannot reach the menu; the wheel, pad and keys still work.
- **Experiments: Log the road surface, second try.** 0.24.0 read the surface pointer from the community header: it
  was empty on every wheel for a whole drive, though the contact word beside it worked. This version watches every
  field of the four wheel objects while all tyres are down and the car moves, and every 30 s logs the fields that sat
  on a few values and switched now and then, with when each value first showed. Drive about 10 s each on road,
  grass, dirt and sand and note the order: the field that changes with the ground is the surface.

## 0.24.0

- **New menu look (Blade).** The pages run down a sidebar under a slanted brand block, so none run off the edge any
  more. A bar at the top shows the page and the setting you are on; the settings sit on a card with thin lines
  between them; switches are violet pills, sliders have a round white knob, choices sit in chips. The help box has
  room for six lines. Steering lock moved to the foot of the sidebar. Blade is a new theme and every profile is moved
  to it once; the old themes are still under Menu theme. The design idea is from the "Blade" interface concept on
  Dribbble; no artwork from it is used.
- **Clearer force feedback names and help.** Steering weight is now **Tyre force**: it scales only what the tyres
  send (steering force and load feel), not damping or friction, which is why raising it calms the wheel. Each feel
  setting now says what you feel, when it shows and how big it is next to the steering force: Road feel is the one
  extra worth raising (150-200%); Weight transfer is small; Surface is still a plain buzz until the road surface is
  read; Tyre scrub only works under about 4 mph; Collisions only on hits.
- **Experiments: Log the road surface.** Logs what each tyre stands on, from the game's wheel data (two contact
  blocks per wheel, each with a pointer to the surface's data), with the bytes behind each new surface once. Read
  only. Drive slowly over road, grass, dirt, sand and a kerb, a few seconds each, and send the log with the order:
  that finds the road material, so Surface can follow the real ground instead of buzzing.

## 0.23.2

- **Cruise keeps its distance** (DriveLab 0.6.3's lead finder and lane prediction, MIT, ported with their tests).
  The car ahead in your own lane, found among the vehicles within 220 m (the game's vehicle table, read only) and
  along the road ahead from the road table, round bends and through junctions. Cruise slows behind it with about two
  seconds' gap, eases rather than brakes for a car at nearly your speed, stops behind a stopped car and pulls away
  with it. Oncoming cars, cars in the next lane, wide trucks beside you and cars turning off are not followed; a car
  turning into your lane is. Your gas overrides, your brake cancels. The log says when it finds a car ahead and when
  the road ahead is clear. Still no red lights or people: be ready to brake.
- **Gearbox: downshifts during wheelspin.** The over-rev check now judges a downshift at the revs the road speed
  gives, not the revs the spinning wheels raised (a Sultan sliding up a garage ramp was refused 2nd).
- The log notes each wheel hotkey press (speed limit mode, limit offset).

## 0.23.1

- **Wheel on / off (F8, or a wheel hotkey).** Off, the wheel goes limp (every force effect stopped) and sends nothing:
  no steering or pedals into the car, no pad from the wheel, so a controller drives as if the wheel were not there.
  Again, and it is back. (F7 still switches only the direct inputs.)
- **Wheel hotkeys** (Controls page: Set up wheel hotkeys): any wheel buttons for the wheel on / off, the speed limit
  (off, limiter, cruise in turn), and the limit +5 / -5 mph. No controller mapping needed; the menu's Speed limit
  stays for controllers. A button given to a hotkey leaves the pad buttons.
- **Limit offset** (Gearbox & display, and the hotkeys): run over or under the road's limit, -30 to +30 mph in 5s
  (e.g. 60 in a 70).
- **Cruise speeds up / slows** (Gearbox & display): how quickly a held speed climbs to and falls to the limit
  (DriveLab's 1.50 and 2.00 m/s² by default).
- **Fixed: the limiter let go with the menu open.** It keeps shaping the pedals while you change settings.
- **The "pad steering - F7" banner** shows for five seconds when the wheel goes to pad steering, not the whole time.
- **Force feedback: finer updates.** Changes down to 0.3% of full force are sent to the wheel (was 0.6%), so the
  smoothing's ramp reaches the rim in smaller steps; still at most 125 updates a second.

## 0.23.0

- **Speed limiter and cruise control** (DriveLab 0.6.3's, MIT; Gearbox & display: Speed limit, off by default). The
  speed limit of the road under the car, read from the game's own road table (the one traffic takes its limits from;
  70 mph on the fixed fast roads), smoothed over junctions (a new limit must hold half a second; off the roads for
  three seconds, none).
  - Limiter: the throttle stops pulling at the limit. It never presses gas for you and never brakes.
  - Cruise: above about 15 mph use the gas and let go, and the car holds the limit (eases up at 1.5 m/s², down at 2,
    a light brake downhill). Brake or handbrake cancels; gas again resumes; your gas always overrides.
  - With the wheel's pedals: it shapes the throttle and brake before they are written into the car (direct inputs),
    and the pad's pedal triggers follow it, so the cap holds.
  - Not yet: keeping distance to the car ahead (DriveLab's lead finder, next), the tall gear while cruising in
    automatic, and it does not see red lights or people.
  - The log says each limit ("speed limit: 45 mph here") and when cruise holds or lets go.
- DriveLab's cruise and lead-vehicle source (Python, MIT) kept in research/drivelab-0.6.3 for the next step.

## 0.22.2

- **Menu: every tab reachable.** Seven tabs ran off the right edge of the menu, so FFB tuning (where Frame smoothing
  is) and the pages after it could be off screen. Tabs now get smaller when they do not fit, and the strip scrolls so
  the page you are on always shows, with < and > when there are more to a side.
- **Menu: full tips.** The help under the selected row had room for three lines and long tips were cut. Now six
  lines, in slightly smaller type for the longest ones.

## 0.22.1

- **Frame smoothing (FFB tuning page, 20 ms by default).** The game sends a new tyre force once a frame (every 25-40
  ms), and held until the next one that is a staircase: a direct-drive rim plays it as a notchy, gear-like feel (a
  Moza R3 at 25-28 game readings a second). The steering (rack) and tyre-load forces are now rounded over the time set,
  about one frame, the way a direct-drive base's reconstruction filter or iRacing's old 60 Hz upsampling do it.
  Damping, steering friction, tyre scrub and the soft lock are worked out from the rim 120 times a second and stay
  instant. 0 ms gives the previous feel. Our own addition; ikt's rack is unsmoothed (GTA V gave him more frames).
- **Delay fill removed.** Its own check in the logs showed it no closer than waiting for the game (0-4% in every
  window): the game's tyre force follows the car's movement, not the steering directly.
- **Suspension force reset to ikt's default (off)** in saved profiles: it left the menu in 0.21.1, so a profile that
  had it on could not turn it off, and it added bump jitter.
- Tuning guide: new "Notchy or gear-like"; "Lively or twitchy at speed" now starts with Frame smoothing. Damping
  that sits at its cap (the log's average close to the cap) feels stiff, not calmer.

## 0.22.0

- **H-shifter.** New "Set up H-shifter" on the Controls page: put the shifter in 1st when asked, and the first button
  that comes on is 1st; then 2nd through 7th and R (Space skips a gear you do not have), then a shift mode button (or
  skip). In manual the button held is the gear and no button is neutral: the clutch stays open, so the engine revs
  freely and the car rolls. A gear the car does not have (7th in a 6-speed, R in a car without one) is neutral too.
  Reverse is held like any gear (to test: how the game drives in reverse with the throttle).
- **H-shifter** on the Gearbox page: Off (the paddles shift), No clutch needed (default), Clutch needed: a gear goes
  in only with the clutch down; moved in without it, the car stays in neutral ("clutch!") until you press it.
- **Shift mode button** (taught in the same setup): automatic, H-shifter, H-shifter with clutch, back to automatic.
  The paddles do nothing while the H-shifter has the gear.
- The gauge shows N in the shifter's neutral. The log says each H gear ("gearbox: H 3rd", "H neutral") and the mode.
- The Controls page scrolls to its end on its last row, so the connected devices show under the new row.
- Method from MirachWhale's own mod (our code); credited in the README.

## 0.21.2

- **Calmer centre (MirachWhale's RS50 report: the wheel swings past centre and back).** Every log so far shows the
  wheel crossing centre 2-5 times a second. The cause: the game's tyre force comes 25-30 times a second, a frame or
  two after the rim moved, and a spring that answers late overshoots. New **Delay fill** (FFB tuning page, 100% by
  default): between game readings the rack adds what the steering since the last reading does, from the game's own
  tyre curve (its cornering stiffness, read per car like the grip peak and logged as "cornering stiffness"). Only
  near centre (below half the grip peak), at speed, capped at 3 degrees' worth. The log now says every 30 s whether
  the fill beat waiting for the game ("delay fill: ... the fill helps"). Our own addition, not in ikt's model;
  0% gives his exactly.
- **Tyre scrub no longer bounces a parked wheel.** The parked tyre is a stiff spring (0.5 Nm per degree), and on a
  light direct-drive rim it swung back and forth after getting in (a tester's RS50; it stopped with scrub off). The
  scrub now carries its own damping, sized to its stiffness and capped at the breakaway. In a test with a light rim
  let go 20 degrees off, it settles with no swing where before it swung 26 times. Ours, not ikt's.
- The settings log line includes the delay fill.

## 0.21.1

- **A cleaner menu.** The Force feedback page has only what most people touch: on/off and reverse, wheelbase torque, strength, steering weight, this car's force, and seven feel sliders (road feel, weight transfer, damping, steering friction, surface, collisions, tyre scrub), in plain names with ikt's names in the help. The detail moved to a new **FFB tuning** page. Dropped from the menu: the model choice and the previous model's settings, SAT strength (the same as strength) and the legacy suspension effect (0 by default).
- **Tuning guide** page: pick what is happening (too heavy, too light, lively at speed, numb, buzzy, harsh kerbs, light too early in a slide, no warning before understeer, sticky when parked, steering too slow or quick, one car different, sending a log) and it says what to change, with values.
- **This car's steering moved to the Steering page**, with the same live help as the overall settings (where the soft lock lands for this car's lock and ratio, and a warning past your wheel's rotation), and a new **Range in this car**.
- **Car range 630 degrees by default** (540 to 720 drove best; profiles still on 720 get 630).
- **The log records the settings in use** whenever they change (the V3 model's were missing).

## 0.21.0: Update 2

Update 2 brings 0.18 to 0.20 together. In short:

- **New force feedback, our own GTA VI implementation of ikt's FFB v3 formula and research** (his Manual Transmission mod for GTA V; no code used, credit for the model to him): the steering force is the game's own sideways force on the front tyres (found in the wheel object, +0xB40) over the car's mass; the game's tyre loads (+0xBBC) add weight transfer and bumps; past the grip peak, read from the game's own tyre curve per car, the force fades. Small viscous damping and rack friction, tyre scrub when parked, collision knocks, all in Nm against the wheelbase's rated torque. It starts from his default values, and the Force feedback page is organised after his settings. The previous model is still selectable.
- **Steering range per vehicle** with a soft lock (car 720, bike 180, boat 360, as his).
- **Per-car steering lock** (the handling's own lock, the way the Nova menu does it), **mass** and car **names**; the steering lock measured on the front wheels.
- **Pause fade**, lock-up and wheelspin judder (previous model), five 80s synth menu themes, four gauge styles or none.
- Stability: a watchdog and crash logging; the hooks catch their own errors.
- This release: Surface and Collision default to 50% (100% was too strong in testing).

## 0.20.4

- **Fix: "it grips and whips" in drifts.** The understeer fade (force down to 25% past 1.5 times the grip peak) used a stand-in peak of 8.9 degrees, too low for GTA VI's tyres: through a drift the factor dropped to 0.25 in nearly every half minute (0.20.0's log) and jumped back to full the moment the slip came under it, a 4x snap in one step. IKT's own fade snaps the same way (his telemetry: 0.25 to 1.0 in one frame), but with his car's peak (22.5 degrees) it happened 11 times in 4 minutes.
- **The grip peak is now read from the game's own tyre curve**: per degree of front-tyre slip, the game's sideways force over the tyre's load (+0xB40 over +0xBBC), rolling above 5 m/s and not spinning or locking; the peak is where it levels off (reaches 95% of its highest), taken once the tyres have been past it. Logged once per car ("grip peak: ... read from the game's own tyre forces") with the curve every 30 s, and kept per car for the session. Until it is read there is no fade at all: the game's force already falls past its peak by itself.

## 0.20.3

- **Steering range per vehicle, as IKT's soft lock** (Steering page; on by default, outside 1:1): a car turns to full lock over 720 degrees of rim, a bike over 180, a boat (or anything without wheels) over 360, his defaults; past that the soft lock holds the rim. Set the wheel's own rotation wider (his: 900) so the wall has room. The vehicle type comes from the car map's wheel count and is logged ("vehicle: car"). Off: the whole rim is full lock, as before. 1:1 steering is unchanged.

## 0.20.2

- **IKT's own V3 defaults** (his settings_wheel.ini from MT 5.9.1) replace the five that 0.20.1 estimated from his telemetry: tyre scrub stiffness 0.5 Nm per degree (was 0.25), relaxation length 0.25 m (0.40), full strength below 0.1 m/s (0.5), gone by 2.0 m/s (3.5); rack friction motion threshold 5 degrees a second (8). Saved profiles that still had the estimates get his values.
- **His collision rule**: a knock when the car's acceleration passes 75 m/s² and the jerk passes 10^3.3 m/s³, growing to full force (his limit, 10000) by 10^5.3, over 0.1 s.
- Everything else already matched his file: 15 m/s² for full force, 4 Nm, fade end 1.5 and minimum 0.25, load bands 0.5/1/0 at 1 and 10 Hz, damping 0.005 Nm per degree a second capped at 0.1 Nm, rack friction 0.2 Nm to full at 60 degrees a second, dead zone 0.05 Nm, suspension off, breakaway 1 Nm.

## 0.20.1

- **The rack now uses the game's own tyre forces**, as IKT's does: the sideways force the game works out for each front tyre is at +0xB40 in the wheel object (0.19.1's tyre search on the Elegy: it follows each front's own slip at +0.75 on both sides, up to about 1.35 times a wheel's weight, in newtons). The two fronts' force over the car's mass is the rack, no stand-in. 0.20.0's stand-in (worked out from the car's speeds, 25 readings a second) swung the wheel around centre 2.6 to 4.8 times a second; it now only fills in when the force is not read. The log compares the two.
- **The Force feedback page is laid out like IKT's V3 menu**, with his names, units and help: Force feedback model; scaling (Wheelbase maximum torque, Force feedback strength, Lateral acceleration at full force, SAT strength); this car; Understeer (Fade end, Minimum strength); Wheel load (Lower/Middle/Upper strength, Lower/Upper crossover); Mechanical steering resistance (Resistance torque, Motion threshold, Full resistance speed, Main-force dead zone); Viscous rack damping (Damping, Maximum torque); Stationary tyre scrub (Tyre scrub, Stiffness, Breakaway torque, Relaxation length, Full- and Zero-strength speed); Suspension (Strength, off by default as his, Smoothing time); Collision and surface. The previous model's settings are under "Advanced: previous model".
- The rack friction lets go when the main force is what turns the wheel (his "releases when the main steering force is turning the wheel"; dead zone 0.05 Nm, from his telemetry).

## 0.20.0

- **New force feedback: the IKT model** (Force feedback, Model "IKT", the default; "Previous" keeps 0.19's). Built the way ikt's Manual Transmission 5.9 "FFBv3" works, from his notes, his menu text and his own telemetry of a GTA V drive (not his code), with his default numbers:
  - Rack: the front tyres' sideways force over the car's mass, full force at 15 m/s² of front sideways acceleration; past the grip peak it fades to 25% by 1.5 times the peak; a locking tyre loses its part.
  - Load: front-right against front-left tyre load (the game's, +0xBBC), in bands at 1 and 10 Hz mixed 0.5 / 1 / 0, on the rack's scale: corners load the outside tyre and add to the rack; bumps and crests come through the middle band.
  - Damping 0.005 Nm per degree a second of rim speed, capped at 0.1 Nm; rack friction 0.2 Nm, easing in from 8 to 60 degrees a second; tyre scrub when parked and slow (breaks away at 1 Nm, gone by 3.5 m/s); a knock on collisions. No spring, no damper effect: everything in Nm against the wheelbase's torque (new setting, 4.0 Nm by default as in his drive; R3 3.9).
  - GTA VI has no per-tyre sideways force found yet, so the rack uses its physical equivalent from the game's numbers: the front axle's share of the tyre loads times the front axle's sideways acceleration (the car's, plus its yaw acceleration at the axle). The grip peak for the fade is the game's when found, else 8.9 degrees (his handling pack's typical street tyre).
- The log gives the IKT model's parts every 30 s in Nm, and checks the front wheels' sides (the load part should go with the rack).

## 0.19.2

- **The game's own tyre loads drive the weight** (as IKT's model does). The load on each tyre, in newtons, is at +0xBBC in the wheel object: the 0.16/0.17 wheel maps already showed it (0 in the air, the fronts against the rears under throttle and brakes, about 7000 N at most on a Sultan) and it sits just after the slip block DriveLab traced through the game's tyre-force code. The weight now follows the fronts' share of the car's load, (front-left + front-right) / half of all four, instead of the body's pitch and roll worked out by the mod. The four are checked against the car's mass on every car (within half to one and a half of its weight, all four on the ground), else the body's movement stands in as before. The log shows the check: "tyre load (+0xBBC): the four add up to ... of the car's weight".

## 0.19.1

- **Toward IKT's force feedback model.** His current model (Manual Transmission 5.9, "uses GTA's native tyre forces for force feedback") is built on two things the game works out for every tyre: the load on it and the sideways force it makes. Load and road grip come with that force, so nothing has to be guessed. The wheel map (Experiments, "Map the wheel objects") now searches the wheel objects for both: a load field (positive on all four, adding up to the car's weight, moving forward under braking) and a sideways force field (following each front tyre's own slip, the same way on both). Candidates go in the log with their offsets and sizes. Reads only.

## 0.19.0

- **A calmer wheel.** Drifting, the rim raced into the slide on its own and swung around centre 2 to 5.6 times a second (0.18.8's log; a calm wheel is under 1): the front tyres' pull had almost nothing slowing the rim (damper 8% at speed). The damper is now 20% at speed and 25% standing, raised to at least that in older profiles.
- **No wheelspin shudder while sideways.** An AWD car's front tyres spin through a whole drift, and the shudder ran 10 to 17 seconds of every 30. It now fades out past 10 degrees of slide; pulling away still shudders.
- **The Force feedback page is slimmer:** 7 settings gone. Prediction (off), response curve (linear), anti-deadzone, smoothing, rate limit and centre spring (off), and "Tyres from the game" (always on) are fixed. "Weight from roll" follows "Weight transfer" (was "Load from dive") and "Suspension kicks" follows "Bumps and kerbs". Damper at speed is now the first setting under Wheel feel.

## 0.18.9

- **Fix: random kicks in the rim from 0.18.7's suspension detail.** The compression field is right (0.18.8's log: 0 to 0.27 against the car's 0.275 of travel, upper 0.125, lower -0.150), but it jumps when a wheel leaves the road or the game resets it ("fastest left against right 30 m/s"; a real suspension moves a few), and each jump kicked the rim: bumps rose to 1% average, ten times before, shoving the wheel on the highway. Readings faster than 3 m/s and wheels off the ground give no kick now; the log counts the dropped jumps.
- **The game's tyre data, searched deeper.** 0.18.8 found no pointer to it in the front wheel object itself. It is now searched two pointers deep from both front wheels, then from the car's handling modules, on its own thread once per car; every hit is logged with its path and values, and the path both fronts share is used.
- The steering mode and ratio are in the force feedback settings line.

## 0.18.8

- **The grip peak from the game's own tyre data, no learning.** 0.18.7's learnt grip limit is gone. The 1.0.2.1 SDK names the game's tyre type (`_0xE2D1C022`): road and off-road performance (`_0x8D26DFF3`: fPeakSlipAngle, fPeakSlipRatio, fAdhesionLimitAngle, fAdhesionLimitRatio, fPeakForceCoefficient, fSlidingForceCoefficient, friction multipliers), temperature and load figures. On getting in, the front wheel object is searched for a pointer to a block that reads as exactly that (every field checked: peak below the adhesion limit, peak force above sliding, an off-road block of the same shape, a tyre temperature); every hit is logged with its values ("tyres: wheel +0x.. -> ...: peak slip angle X deg ..."), and the one both fronts share sets where the wheel goes light ("tyres: using the game's peak slip angle"). Not found: the default, and the log says so.
- **The suspension's data** from the `c746f5ed` handling module (its array of `_0xBDAF2DC0`: compression and rebound damping, upper and lower limits), logged per car ("suspension data: ..."), to check the compression read at the wheels (+0x2c4) against the car's travel.

## 0.18.7

The two pieces IKT's force has and ours did not, from the car:

- **The grip limit per car.** Where the wheel goes light was the same for every car (6.9 deg of front slip). It is now learnt from the car as you drive: how hard it turns (speed x yaw rate) against its front slip angle, while the rear is not the one sliding; where the turning stops growing is the limit. Logged once learnt ("grip: <car>'s front tyres give most grip at X deg of slip"), kept per model for the session. Until then, the old figure.
- **Road detail from the suspension.** The front wheels' compression (+0x2c4, found by the wheel map) is read every 8 ms; one front compressing faster than the other (a kerb or a pothole under one wheel) kicks the rim, as in IKT's mod, in place of the body's movement whenever it is read. The car map's check logs the range seen ("suspension: front compression a..b, fastest left against right").

## 0.18.6

- **The force no longer lags the car.** The front tyres' slip came to the force feedback through the game's script tick, 20 to 28 times a second (0.18.5's log: "a game reading every 35 to 56 ms", readings used up to 131 ms old), although the car map reads the wheels itself. The force now takes them straight from the car map on the device thread, read every 8 ms (was 16): a reading at most about a frame old, the way IKT's mod reads the car every frame.
- With the fresh tyres, Prediction (which pushes the force ahead to hide that lag) is mostly not needed: 0 to 30% suggested.

## 0.18.5

- **Tyre build-up** (Force feedback > Tyres, 40% by default): the tyre force builds as the front loads, the way a real tyre takes a set over about a metre of rolling, instead of jumping with the slip ("an immediate force, where a sim ramps and loads it as you load the tyre"). At 100%: 3 m of rolling (0.15 s at 72 km/h), held to 0.3 s when slow; 0 = instant, as before.
- **The force feedback settings are logged** when they change (strength, reverse, tyre force, grip loss, prediction, build-up, curve, damper and the rest), so a log shows what a tester had set.
- 0.18.4's log: the direction check settled it on this wheel (Gudsen R3): "the rim moves with the force: Reverse force direction ON is right". Firmly held windows read "unclear", as they should.

## 0.18.4

- **Direction check** (in the log every 30 s): whether "Reverse force direction" is right for this wheel, measured on the wheel itself. Every change of force moves the rim within a few hundredths of a second (far faster than hands), so the force's changes are compared with the rim's speed changes 32 ms later: "direction check: the rim moves with the force (+0.xx): Reverse force direction OFF is right for this wheel", or "AGAINST the force: should be ON". Ends the guessing with the Reverse switch, for every wheel.
- **No more rim buzz in the air:** the engine vibration now fades with the wheels off the ground like the others (0.18.3's log: in the air the engine ran into the limiter and buzzed the rim like a rumble strip).
- 0.18.3's log: the lock fix holds (the Sultan measured 69.0 deg against 75.1 in its handling) and the game's tyre slip agrees with the car's movement 97 to 98% with the sign fixed.

## 0.18.3

- **Fix: the force pushed to full lock on some cars** (0.18.2's log, the Sultan rally car; also what a tester felt). The steering lock was measured right after getting in, while the game was still ignoring the steering (sent +0.65, applied +0.00): 18 degrees for a car with 64. With that lock the model's picture of the front tyres was wrong, so the check of the game's tyre slip learnt the opposite sign (+1, every other car -1), and the main force pushed away from centre. Now:
  - the lock is measured against the steering the game *applied* (read every tick), only when it matches what was sent;
  - a measured lock must agree with the car's handling (the wheels turn about 0.86 of it; between 0.6 and 1.15 is accepted), else it is measured again and logged;
  - the game's tyre slip sign is fixed at -1 (the same on all four cars checked), no longer learnt; the checks are still counted and logged ("checked against the car's movement N times, X% agree": under about 70% means something is wrong).
- Suspension: the Sultan has no slot-20 part, so that lead is out for this car. The wheel map found better ones in the wheel objects themselves: +0x2c4 (0..0.330 front, 0..0.335 rear, the same top per axle, like travel to a stop), +0x2c0, +0x200, +0x204 and +0x148 follow the bumps at each wheel.

## 0.18.2

- **Gauge styles** (Gearbox & display > Gauge style): full (as before), compact (gear and speed with a thin rev bar), speed only (one big number), rev strip (a long rev bar with the gear and speed at its ends). Each follows the theme, place and size; the gauge still turns off with its switch or F2.
- **Weight from the car's mass** (Force feedback, under Strength): the car's real mass from its body module sets the force, the square root of its mass against a 1500 kg car (a 1000 kg car 0.82, a 2500 kg one 1.29 at 100%), held to 0.6..1.5. 50% by default; 0% = every car alike. Read only.
- **Suspension lead:** the Nova menu looks up car part slot 20 just before it gathers the suspension struts. "Map the wheel objects" (Experiments) now reads that part alongside the wheels and logs its fields that move with bumps, roll and pitch ("slot 20 +0x..: range (bumps, roll, pitch, accel)"). Read only.

## 0.18.1

- **Steering lock in this car** waits until the setting has held still for 0.6 s before writing (0.18.0 wrote every menu step: 30 writes and re-measures while scrolling), and after the game rebuilds the car's handling (0.18.0's log at 173 s, with the gearbox's data changing) it writes the lock again from the new stock value, up to 3 times a minute, instead of stopping.
- Research: every handling module of the car is logged once per car with its first floats ("handling module <key>: +0x.. value, ..."), to find where front and rear grip live (where the game's front tyres lose and find grip: the CTS-V's whips it round on the catch).
- 0.18.0's log: the lock changes (V-STR: stock 43.0 deg, 150% wrote 64.5 deg in the handling, the wheels measured 55.1; the wheels turn about 0.86 of the handling's lock), goes back to stock, and 9.5 minutes with no freeze.

## 0.18.0: Update 2 (testing)

Rewritten around the car's handling modules, the way the Nova GTA VI menu reaches them (read from its binary: facts only, no code taken):

- **The car's handling, exactly.** Registry slot 23 holds each car's module set, a small table from a module's key to the module; the drive handling (key 0xEDF48412) has the steering lock, front drive bias, brake force, handbrake force and low-speed traction loss, the body (0xB4E0F8B0) the mass. All logged once per car ("drive handling at ...: steering lock ..."). The old search near the transmission (0.6 to 0.17, which missed the Coquette's) is gone, with its log lines.
- **Steering lock in this car** (Force feedback > This car): 50 to 250% of the car's stock lock in 10% steps, by Nova's rules: the stock value read and kept first and only trusted between 0.10 and 1.5 rad, the result held to 9..77 degrees, a handling other cars share left alone (checked over every car in the registry), the module found afresh before every write, a change the game makes meanwhile (it rebuilt the handling) stops it, and stock goes back when you get out or set it back. After a change the front wheels measure the lock again, so 1:1 steering and the soft lock follow, and the log shows whether it took. Kept per car model.
- The lock until the wheels measure it now comes from the drive handling (then 40 degrees if that is not found).

## 0.17.4

- **A freeze in 0.17.3** (driving to the drift pad, 2 minutes in). The log's timing says the game froze first (about 135.9 s): the gearbox line at 138.9 s was the mod noticing the game had stopped updating the gearbox for 3 s, a symptom. The mod's own threads share no locks that could deadlock each other.
- **Watchdog:** while driving, if the game's frames stop for 2 s (not paused) it logs whether the game was inside one of the mod's hooks at that moment (the frame tick, the gearbox, raw steering, the pad) or in its own code, and whether the mod's device thread still runs (and where in its loop it is if not); again every 5 s while frozen, and when the frames come back. It never waits on the log: if the log is busy, the line goes to wheel-gearbox-watchdog.log beside it.
- Any panic in the mod is now written to the log with where it happened, and the gearbox and raw steering hooks catch their own panics (they stand aside for the rest of the run, logged) instead of taking the game down: a panic leaving a hook aborts the game with nothing in the log.
- 0.17.3's log: the steering lock measured on the front wheels works (the Elegy: 63.0 degrees, the average of both fronts; its handling data says 75.1, the inner wheel's).

## 0.17.3: Update 1, ready to ship

- **Menu themes**, all 80s synth: Vice dusk (the original), Outrun, Miami nights, Laser grid, Sunset strip (Gearbox & display > Menu theme; the gauge follows).
- **Steering lock fix.** 0.17.2 never measured the lock (no "steering lock: measured" line in its log, with full lock held at walking pace). The measurement now takes the size of the front wheels' angle whatever sign the game keeps it in (both fronts must agree), and until it has measured, the car map's 30 s check says what it saw, so a log shows why.
- Update 1 in full since 0.13.5: force feedback from the game's own tyres, lock-up and wheelspin in the rim, forces off while paused, the car by name with its own force and steering ratio, the gearbox and steering lock from the car itself, a cleaner menu, the old memory hunts gone.

## 0.17.2

- **The steering lock is measured on the car.** The front wheels' own steering angle (from the car map) against the steering sent, with the wheel held still on the first turn: the median of 15 readings, logged as "steering lock: ... measured on the front wheels". It replaces the handling data's lock (0.17.1's log: the Coquette's handling had none, so it ran on the stand-in) and is remembered per model for the session.
- "Lock if unknown" is gone from the Steering page: until the first turn measures it, the handling data's lock is used, else 40 degrees.
- 0.17.1's log: pause flag found where DriveLab had it, the Elegy and Coquette named, lock-up and wheelspin played (the Elegy is AWD, so its fronts spin in a drift: up to 11 s of shudder in 30 s; lower "Lock-up and wheelspin" if that is too much).

## 0.17.1

More from DriveLab's research (MIT):

- **Lock-up and wheelspin in the rim.** A front tyre locking under braking judders the wheel (growing to a lock), a driven front tyre spinning shudders it lighter. From the game's own wheels with DriveLab's classifier: the slip is checked against the wheel's own speeds, locking counts only with the brake pedal down, and a state counts only after two readings and 80 ms, so bumps never buzz. Only the fronts: rear wheelspin in a drift stays out of the rim. Force feedback > Effects > "Lock-up and wheelspin" (100%, off at 0). The force mix line logs how long each played.
- **Forces fade out while the game is paused** (the game's pause flag), and start again when it carries on. Logged once at start whether the flag was found; the health line counts pauses.
- **The car by name, and settings per car.** The log names the car you get in ("car: Bravado Banshee"); the menu shows it at the top of the Force feedback page with its own **Force in this car** (a share of Strength) and **Steering ratio in this car** (with 1:1). Kept in the profile per model, only for cars changed from the defaults. 181 cars have names; others show by their model hash and still keep their settings.

## 0.17.0: Update 1

What changed since 0.13.5 (the first public build), in short:

- **Force feedback from the car's own tyres.** The steering force follows the front tyres' slip as the game has it, and goes light when a front wheel leaves the ground (Force feedback > Tyres > "Tyres from the game", on by default; it checks the game's data against the car's movement before using it).
- **The gearbox knows your car from the car itself** (the game's own map of its parts), so parked cars nearby can no longer be mistaken for yours.
- **Removed:** the steering lock changer (drift cars ignored it), auto clutch, the manual-reverse switch, and all the research tools that searched memory (the telemetry hunter, the wheel hunt and its scans). One research tool stays under Experiments, reading through the car map only.
- **Menu:** the Force feedback page is grouped as Tyres, Body, Response, Wheel feel, Effects; "Suspension" is now "Suspension kicks".
- **Docs:** README rewritten for players; how it works inside moved to NOTES.md.
- The car map's checks are logged once per car, then every 5 minutes (were every 30 s).
- Bikes (two wheels) keep the force worked out from the movement: the game's tyre data is used for cars with four or more wheels.

## 0.16.2

- The force feedback uses the game's own front tyres (Force feedback > "Tyres from the game", on by default): the rack force follows the front tyres' sideways slip as the game has it (both fronts averaged, only those on the ground), and a front wheel off the ground takes half the rack's grip away, both off almost all of it (ramped). The game's slip is used only after it has been checked against the car's movement (200 checks in corners, 70% agreeing in sign: that also settles which way round the game keeps it); until then, and with the switch off, the rack works from the car's movement as before. The 30 s force mix line says how often the game's slip was used, or how the check is going.
- The car map reads the wheels every 16 ms (was 50) for this.
- 0.16.1's log: the gearbox came from the car map with no guessing; the front wheels' steering angle (radians, with the inner wheel turning more: Ackermann) is at +0x12bc of each wheel object.

## 0.16.1

- The gearbox comes from the car map: the player's gearbox is the car's transmission part +0x10 (0.16.0's log: transmission at 0x26cc68208, the gearbox the old finder locked to at 0x26cc68218). No more guessing by the throttle, so no more latching onto a neighbour's car; the old finder takes over only if the game never updates that gearbox (logged).
- The wheel map knows the wheels: front-left, front-right, rear-left, rear-right (0.16.0: w0 and w1 steer, w0 and w2 roll slower turning left, and the objects' own mount positions: x -0.79/+0.74, y +1.3/-1.3). Its report sorts the fields instead of listing hundreds (0.16.0 was cut at 150 lines): steering (both fronts follow, neither rear), side to side (load transfer, sideways force), front to back, and suspension candidates (each wheel on its own), with ranges, copies left out.

## 0.16.0

- The car map holds on jaxe (0.15.6's log): the registry lookup is at game+0x50572a0, exactly where DriveLab found it, and 2,000+ readings of the drift car's wheels and drivetrain had 0 failures (4 wheels, 0.31 m, all driven: it is AWD; idle 1000, redline 7300 rpm, 7 gear slots).
- So everything search-based is gone: the wheel hunt, the label scans, the route book and the 0x70 wheel array (it moved four times in that run; the registry's wheel objects did not fail once). No more multi-gigabyte memory reads.
- New experiment, "Map the wheel objects": every field of each wheel object (0x1300 bytes) through the registry for 40 s, then what each follows (speed, steering, bumps, roll, pitch, yaw, cornering, acceleration), which wheels steer and which side each is on: to find suspension, tyre load and steering angle.
- The car map's 30 s check now compares each wheel's contact patch speed with the car's speed (wheelspin does not change it; 0.15.6 compared the spin and read 2.0 mid-drift), shows which side each wheel is on, and once per car compares the registry's transmission with the gearbox the mod hooks (to replace the gearbox guess next).

## 0.15.6

- The car map (DriveLab's research, MIT): the game keeps each car's parts in a component registry indexed by the car's handle; slot 50 is the wheels (a list of wheel objects with spin, radius, contact count, sideways and forward slip, contact-patch speeds, driven flag), 16 the transmission (gear, gear count), 18 the dynamics (engine speed, idle, redline). The registry is found by its lookup code's bytes (wherever jaxe has it), every link is checked (owner, self link, sizes, counts, bounds), and this version only reads and logs: once per car what it finds, then a 30 s summary with a check (a wheel's rolling speed against the car's speed should be 1.00). If it holds on jaxe, it replaces the wheel hunt, the scans and the gearbox guess.

## 0.15.5

- Fix for 0.15.4's hard crash (most likely cause): the memory scans read up to 16 GB of the game's ~30 GB of writable memory, most of it committed but never touched; reading such a page makes Windows give it RAM, so a few scans in a row could make the game's memory balloon by gigabytes. Every scan (the wheels' label scan and pointer check, the wheel hunt) now asks Windows which pages are already in RAM and reads only those (memory never touched holds only zeros anyway), and the live wheels' scans stay within 8 GB of the car's data. "Moved from 0x0" in the log now shows the real address.

## 0.15.4

- The mod's heavy threads (the wheels' label scan and pointer check, the wheel hunt) run in Windows' background mode (lower CPU, memory and disk priority) and yield after every megabyte read, so the game comes first on CPUs with few cores.

## 0.15.3

- Live wheels: the route book. When the label scan finds a car's wheels, the pointer check now turns what it finds into routes (vehicle object, pointers to follow, the holder's offset, the distance to the first record), checks each leads to these wheels, and keeps them in `wheel-gearbox-wheel-routes.txt` next to the profile. Getting in a car, and every time the game moves a car's wheel data (0.15.2's log: twice in a minute, each costing a 15 s scan), the book is tried first: instant. The car walk is gone (0.15.2: 40,000 objects, nothing: on that car the wheels are four pointers on and past the first 0x2000 bytes).

## 0.15.2

- Live wheels: the car walk. From the vehicle object, its gearbox and its handling, every pointer up to three on (40,000 objects at most, 0x4400 bytes read of each), looking in every object reached for the wheel labels: what it finds is tied to this car, so no speed match is needed (several: the one rolling with the car). Logs how many objects it walked and the route to the wheels, per car. The memory-wide label scan stays as the fallback.

## 0.15.1

- Live wheels: when the label scan finds a car's wheels (no known pointer route), a pointer check runs once for that car on its own thread: everything pointing at its wheel array, traced back up to two pointers to the vehicle, the gearbox and the handling, in the log. The scan picks the array by the rear wheels only (0.15.0 asked all four and, mid-drift, turned down its own car's: the steered fronts' rolling has little to do with the forward speed sideways), and starts nearest the car's handling data (the wheels sit near it; 0.15.0 started at the vehicle object, gigabytes away: 19 to 44 s). Losing the wheels now logs why (vehicle object changed, or labels gone).

## 0.15.0

- Live wheel data: the player's car's four wheel records are found by pointer routes from the vehicle object (0.14.7's log found three, all to one holder 0x3f8c before the first record) or, if those fail, by scanning for the game's labels nearest the car and keeping the array rolling with it (0.14.7: 7 arrays in memory, only this car's rolling, 10.9 s for 16 GB). Checked once a second against the labels, found again when the car changes or the game moves it. Read every input tick: per wheel free-rolling speed, spin, drive force, load transfer, forward force, resistance. Logged every 30 s (`wheels live:` per-wheel slip and load ranges, front lockups, rear wheelspin) to check it before the force feedback uses it. Reads only.

## 0.14.7

- Wheel hunt, new step 5: once the wheel array is found, one pass over memory (nearest first) lists every pointer into it (or up to 0x4000 bytes before it), traces the objects holding them back to the vehicle and the gearbox, and counts every wheel array by the game's own labels (axle/side at +0x18, the 0.884 constant), marking this car's. Either route lets a later version find the wheels without the speed scan. The field-by-field step is now step 6 and 25 s. 0.14.6's log decoded +0x20 as drive force, +0x28 as forward tyre force, +0x24 as load transfer and +0x34 as rolling resistance and braking.

## 0.14.6

- Wheel hunt: the wheel record's +0x18 is two labels, axle then side (0/0, 0/1, 1/0, 1/1), confirming the order front-left, front-right, rear-left, rear-right; the handbrake locked +0x4 on the rears only. Step 5 now measures every field per wheel against cornering force (speed x yaw rate) and acceleration, to tell sideways tyre force from forward. The search for the car's pointer to the array goes two pointers deep from the vehicle and the gearbox, and allows the array to sit up to 0x2000 bytes into a bigger object.

## 0.14.5

- Wheel hunt, step 5: also follows each wheel record's +0x18 pointer and reads the object there (0x800 bytes per wheel) field by field, listing only fields that move; looks for the car's pointer to those wheel objects. 0.14.4's run decoded the record (wheel speeds, drive share, brake and handbrake force, sideways tyre force, a load-like force, the wheel order front-left, front-right, rear-left, rear-right) but no steering or suspension, so those should be in the object. "Steering per wheel" now ranks fields where some wheels follow the steering and others do not.

## 0.14.4

- Wheel hunt: groups shaped like a wheel array (4+ records 0x40 to 0x400 apart) are read whole under the handbrake, and the field that locks is found in the record itself. 0.14.3's run floored it for a speed change, the wheels slipped, the real spin dropped out of the candidates and the array went unrecognised; now the free-rolling speed is enough to find it. The handbrake step waits for 40 to 100 km/h, and the speed changes ask for no wheelspin.

## 0.14.3

- Wheel hunt finds the wheel array: four records 0x70 apart (in every run so far), each with the free-rolling speed and, 8 bytes on, the real spin that locks under the handbrake. Step 5 then reads every record field by field, the same field on each wheel side by side (0.14.2 compared fields at different places on each wheel), and logs what each field follows (speed, steering, bumps, roll, pitch, yaw), which wheels steer, and which side each wheel is on. It also looks for the car's pointer to the array, so later versions can read the wheels without a scan.

## 0.14.2

- Wheel hunt: the rear wheels are two locked spins of the same size at least 0x100 apart, mirrored signs first (0.14.1's log: x3.928 and x-3.961); "locked" now means rolling when the handbrake went on and stopped after; fronts are rolling spins within 15% of the rears' size within 64 MB of them. 0.14.1 took the first locked number (x1.840) as the size, so its fronts and kerb step sampled the wrong memory. Every spin near the rears is logged with how it did under the handbrake.

## 0.14.1

- Wheel hunt: the handbrake is watched for 2 s (0.14.0 took one reading at 0.35 s, before the rears had locked, and found none); evenly spaced groups with the same spin are logged (0.14.0's log had four wheels-like values 0x70 apart at 3.27 x speed); with nothing locked the largest group still gets the kerb step; the first scan starts with the memory nearest the car and keeps up to 16 million candidates.

## 0.14.0

- New experiment, "Hunt the wheels": scans the game's writable memory for each wheel's spin (numbers that keep their ratio to the car's speed through three speeds), tells rear from front with the handbrake (the rears lock), then samples the memory around each wheel while you hit kerbs to find the suspension. Reads only; logs `wheels:` lines.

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

