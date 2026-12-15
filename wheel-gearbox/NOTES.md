# Open items (to do after the next test report)

## Gearbox finder must never switch to another car

Seen in 0.5.1's log: "gearbox: your car found" with 4, 7, 9 or 10 gears in between the player's 6-gear car. The
finder (Manual 6's: the car whose throttle follows the pedal / trigger) briefly scores an AI car higher and moves to
it, then back. A paddle shift landing then could go to the wrong car.

Wanted: once the player's car is found, lock to it alone until the player really leaves it.

Plan (nothing changed yet):
- Lock on first find. Release only when the frame tick says the player left the vehicle or the vehicle handle changed
  (`GET_VEHICLE_PED_IS_USING` result), never on throttle mismatch.
- Fingerprint the locked gearbox (a "checksum"): its address plus fields that stay fixed for one car, e.g. the
  handling pointer (+0x08), gear count (+0xd4), first/reverse indices (+0xe8/+0xe4) and the ratio table (+0x28)
  values. A gearbox that does not match is never the player's while the lock holds.
- Cross-check while locked: the gearbox's road speed (revs / ratio) should agree with the car's speed from
  GET_ENTITY_SPEED_VECTOR; log any mismatch.
- Log lock / release with the reason, so a report shows exactly when and why.
