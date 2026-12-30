# Tuning the FFB for YOU (yes you have to, sorry)

ok so. out of the box the force feedback is at HALF strength and Sim steering is OFF. that's on purpose, I don't know
what wheel you have and I'm not breaking your thumbs. but if you drive it like that and go "meh"... you skipped the good part.

below is MY setup. Moza R3, 3.9 Nm, little guy. it used to shake itself silly just sitting still, that's gone now, and it
feels like a sim. YOU CAN GET THERE TOO!!!!

press **F5**. everything saves by itself. change ONE thing, drive, then change the next one.

## 1. Do these two first or nothing else makes sense

- **Wheelbase maximum torque** (Force feedback page): what's on the box of your wheelbase. R3 is 3.9, R5 5.5, R9 9, CSL DD 8.
- **Wheel rotation** (Steering page): same number as in your wheel's own software. I use 900.

wheel runs AWAY from center instead of back to it? **Reverse force direction**, Wheel & pedals page. mine needs it on.

## 2. Copy my numbers

**Force feedback page**

| Setting | Mine | Fresh install | What it does |
| --- | --- | --- | --- |
| Overall strength | 100% | 50% | everything, up or down |
| Cornering for full force | 15 | 15 | THE weight knob. lower = heavier, higher = lighter |
| Sim steering | ON | off | this is the whole point. steady pull into the countersteer, eases off right before the front lets go |
| Caster | 5 | 5 | higher = heavier, pulls harder in a slide. lower = lighter, warns you sooner |
| Damping | off | 0.005 | slows the wheel down. too much is like stirring oil |
| Steering friction | off | 0.20 Nm | a constant drag. didn't miss it |
| Parked weight | 100% | 100% | see the next table, that's where the magic is |

Weight transfer, Weight left in a slide and Goes light after do nothing while Sim steering is on. ignore them. I know. ignore them.

**Force details page**

| Setting | Mine | Fresh install | What it does |
| --- | --- | --- | --- |
| Force smoothing | off | 20 ms | rounds off grainy steps, but softer and a bit later |
| Parked: builds up | 0.15 Nm/deg | 0.50 | how fast it gets heavy when you turn it standing still |
| Parked: at most | 0.50 Nm | 1.00 | how heavy it gets before the tyres give |

^^^ those two Parked ones are for the shaking at a standstill. softer = the wheel stops fighting itself.

**Road & car effects page**

| Setting | Mine | Fresh install |
| --- | --- | --- |
| Kerbs and bumps | 100% | off |
| Puddles | 100% | off |
| Rough ground | 100% | 50% |
| Collisions | 50% | 50% |
| Gear shifts | 70% | 50% |
| Landings | 50% | off |
| Rear slide | off | 50% |

## 3. Not on 3.9 Nm? Read this, it matters

cornering force goes by a SHARE of your base. so 15 on an 8 Nm base is about TWICE as heavy as mine. to get about the same weight
in your hands as I have, set your real torque and then:

| Your base | Cornering for full force | Overall strength |
| --- | --- | --- |
| 5.5 Nm | 21 | 100% |
| 8 Nm | 31 | 100% |
| 9 Nm | 34.5 | 100% |
| 12 Nm | 40 | 85% |
| 15 Nm | 40 | 70% |
| 20 Nm | 40 | 50% |

**that's math, not testing.** I only have the R3. it's where you START. then bring Cornering for full force down bit by bit until
it's as heavy as you like it. bought a big base, want big arms, go for it.

big bases: Collisions, Gear shifts and Landings are a share of your base too, so start those LOW (like 20%). and thumbs OUT of the spokes. please.

weaker than 3.9 (gear and belt wheels): leave it at 15 and 100%, go lower for more weight. it can't push harder than it can push.

## 4. Something's off?

| It does this | Do this |
| --- | --- |
| shakes standing still | lower Parked: builds up, then Parked: at most |
| swings side to side on a straight | Damping up to 0.005, a hair more if it needs it. or Caster down |
| grainy, notchy | Force smoothing 20 ms, 40 at most. low fps makes it worse: mine was smooth at about 48 fps, grainy around 30 |
| too heavy | raise Cornering for full force |
| too light | lower Cornering for full force |
| bar at the bottom of the menu keeps going red | you're out of torque and losing detail. raise Cornering for full force |
| only one car is weird | This car page, it has its own force |

also check your wheel's OWN software. damping, friction and inertia in there get stacked on top of all this.

got a different base and found numbers that work? open an issue and tell me the wheel and the numbers. I will actually read it. eventually.
