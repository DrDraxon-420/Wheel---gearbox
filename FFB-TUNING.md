# Tuning the FFB for YOU (yes you have to, sorry)

ok so. out of the box it's at HALF strength, Sim steering is OFF, and there's damping and friction on top. if you drive it like
that and go "meh"... you skipped the good part.

here's what I did, Moza R3, 3.9 Nm, little guy:

damping OFF. friction OFF. let the tyres do what they want. THEN tune the force around that.

that's it, that's the trick. you get the feel of grip IMMEDIATELY, which you should, it's a car. but the first time I did it there was
this grain in it. ever drive a car with no power steering? standing still, you feel the tyres scrub and you need BIG arms LMFAO.
what I imagine 20 Nm feels like with damper and friction at 100% :'D

so I kept tuning, weight, caster, parked, all of it together, until the grain was gone and it just drove right. don't go looking for
the one magic setting, there isn't one, it's the whole set. YOU CAN GET THERE TOO!!!!

press **F5** for the menu. everything saves by itself.

## 1. Do these two first or nothing else makes sense

- **Wheelbase maximum torque** (Force feedback page): what's on the box of your wheelbase. R3 is 3.9, R5 5.5, R9 9, CSL DD 8.
- **Wheel rotation** (Steering page): same number as in your wheel's own software. I use 900.

wheel runs AWAY from center instead of back to it? **Reverse force direction**, Wheel & pedals page. mine needs it on.

## 2. Let the tyres talk

these go off first, all of them. they sit on top of what the tyres are telling you.

| Setting | Page | Mine | Fresh install |
| --- | --- | --- | --- |
| Damping | Force feedback | off | 0.005 |
| Steering friction | Force feedback | off | 0.20 Nm |
| Force smoothing | Force details | off | 20 ms |

and this one goes ON, it's the whole point:

| Setting | Page | Mine | Fresh install |
| --- | --- | --- | --- |
| Sim steering | Sim feel | ON | off |

Weight transfer, Weight left in a slide and Goes light after do nothing while Sim steering is on. ignore them. I know. ignore them.

## 3. Now tune the force

put ALL of mine in, then drive, then judge it. they work together.

| Setting | Page | Mine | Fresh install | Which way is which |
| --- | --- | --- | --- | --- |
| Overall strength | Force feedback | 100% | 50% | everything, up or down |
| Cornering for full force | Force feedback | 15 | 15 | THE weight knob. lower = heavier, higher = lighter |
| Caster | Sim feel | 5 | 5 | higher = heavier and pulls harder in a slide, lower = lighter |
| Parked weight | Sim feel | 100% | 100% | how heavy it is standing still |
| Parked: builds up | Force details | 0.15 Nm/deg | 0.50 | how fast that weight comes in |
| Parked: at most | Force details | 0.50 Nm | 1.00 | how much of it there is. big arms or no big arms |

then the road, Sim feel page:

| Setting | Mine | Fresh install |
| --- | --- | --- |
| Road feel | 100% | 50% |
| Rear slide | off | 50% |

and the extras, Effects page:

| Setting | Mine | Fresh install |
| --- | --- | --- |
| Collisions | 50% | 50% |
| Gear shifts | 70% | 50% |
| Landings | 50% | off |
| Engine | 70% | off |

(Road feel and Rear slide were made new in 0.72.0. my numbers there are from before, so start at 100% and judge for yourself.)

## 4. Not on 3.9 Nm? Read this, it matters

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

## 5. Make it yours

now drive. corner, slide it, park it, turn the wheel standing still. you should feel the grip right away.

| It feels like this | Go this way |
| --- | --- |
| too heavy | Cornering for full force up |
| too light | Cornering for full force down |
| too heavy or too light in a slide | Caster |
| still big arms or shaking when parked | Parked: builds up and Parked: at most down, together |
| still grainy | check that damping and friction are really off (your wheel's own software has them too!!), then weight, caster and parked again |
| swings side to side on a straight, hands off | Caster down. if it won't quit, a tiny bit of Damping, 0.005 |
| force meter under the gauge (or the bar at the bottom of the menu) keeps going red | you're out of torque and losing detail. Cornering for full force up |
| only one car is weird | This car page, it has its own force |

fps matters. the tyres only talk as fast as your game runs, mine's at about 48 fps like this. if yours is a lot lower and it's
notchy no matter what, Force smoothing 20 ms is there. I don't use it.

got a different base and found numbers that work? open an issue and tell me the wheel and the numbers.
