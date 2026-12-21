# Wheel Gearbox 0.27.22 – logical gear for Enhanced Motion / SimHub

The separate Motion/SimHub code must not infer the effective gear solely from the physical transmission ratio. H-neutral in Wheel Gearbox leaves that ratio in place and forces the clutch open. As of 0.27.22 H transitions are committed at physical clutch release; the same committed, valid logical H gear is published to the HUD and export. The game may still temporarily keep an earlier physical ratio.

Read the signed effective gear from the loaded Wheel Gearbox DLL, in-game, using this new versioned export:

```cpp
using EffectiveGear = int32_t (WINAPI*)();
HMODULE wheel = GetModuleHandleW(L"wheel_gearbox.dll");
auto getGear = wheel ? reinterpret_cast<EffectiveGear>(
    GetProcAddress(wheel, "wg_effective_gear_v1")) : nullptr;
int32_t gear = getGear ? getGear() : INT32_MIN;
if (gear != INT32_MIN) {
    // Replace ONLY the gear value of this fresh vehicle sample.
    // Use the ORIGINAL Enhanced Motion frame encoding:
    if (gear == 0) frame.engine.gear = UINT32_MAX; // N
    else if (gear == -1) frame.engine.gear = 0;    // R
    else if (gear >= 1 && gear <= 16) frame.engine.gear = uint32_t(gear);
    // Existing simhub_packet.hpp already decodes these values into N/R/1...
    // No change to UDP packet format, SimHub plugin, or SimHub decoder.
}
```

- ABI: Windows x64, no arguments, signed int32_t return, read-only.
- No verified current vehicle sample / sample older than 300 ms / no DLL: INT32_MIN. Do not feed this sentinel to SimHub. Use the existing fallback.
- Logical H Neutral is 0 (reported on the next verified gearbox update); going from forward or reverse to neutral never requires pressing the clutch pedal. While a clutch cycle is held, the previous committed gear stays reported even while the shifter crosses N. On release the final position commits, including N if left in neutral. A 1→2 shift now reports only 1→2, not 1→N→1→2. No consumer-side filtering or changes required.
- Preserve all RPM, motion, speed, protocol and FFB data. Wheel does not send UDP itself.
- The existing bridge uses UINT32_MAX for N, 0 for R and unchanged positive forward gears. Convert signed wheel values only at the frame boundary. Run this only for an already valid engine/driver sample; preserve the existing fallback on an invalid export.
- App UI should display R, N, or positive gear based on that signed effective value.
- Avoid duplicate radio, window, indicator and ignition command bindings in Enhanced Motion. Wheel Gearbox owns the new control route; Motion should only own telemetry/SimHub.

Runtime validation: in both H modes 1 -> clutch down -> lever N -> lever 2 -> clutch release reports 1 -> 2 only; 2 -> N with no clutch reports N; R -> N; exact final N after releasing pedal; clutch-required blocked shift -> N; gear beyond the vehicle's gear count -> N; automatic 1/R. Verify Wheel overlay and SimHub agree. Check invalid/off-foot sample fallback. No SimHub plugin or bridge was modified in this package.
