# Installing, and what it runs on

For GTA VI, Xbox Series build 1.0.2.1, on a PC loader.

| Loader | 0.66.1 |
| --- | --- |
| jaxe | works; the one it is made and tested on |
| WingVIn (0.1.19 and later) | works |
| VODKA | 0.59.1 and older ran, this one is untested |
| larp-more-better | older versions ran, this one is untested |
| LarpCity | untested |

## Where it goes

Copy `wheel_gearbox.dll` into the loader's `mods` folder: `bin\mods\` for jaxe, the `mods` folder beside the program for the others.
Use a stock jaxe: no script extender, no patched jaxe, the gearbox is built in. The mod makes its own folder
`mods\wheel_gearbox\` for settings and `wheel-gearbox.log`.

## WingVIn

Copy the folder `WingVIn\wheel_gearbox` from the zip into WingVIn's mods folder, switch **Wheel + Gearbox** on in the launcher's **Mods** tab and start the game anew. The settings from jaxe: copy what is
in jaxe's `bin\mods\wheel_gearbox\` into `mods\wheel_gearbox\wheel_gearbox\`. Keep only one copy of the DLL in the mods folder.
With a controller, tap View + Start for the menu: WingVIn closes the game when they are held for two seconds.

## Good to know per loader

- **Shifting with a controller** works on jaxe and is meant to in WingVIn. On VODKA and larp-more-better the loader reads controllers its own way, so only the wheel shifts there.
- **3D tyre smoke, dust and spray** need **FSR as the upscaler** in jaxe's launcher, **FSR or DLSS** in WingVIn. The other loaders do not have it. The game's own, fuller smoke needs none of that.
- **The camera does not follow the car, or will not stay where you turn it:** the mod leaves that to the loader, with the wheel too. On jaxe **F8** switches the follow on and off,
  in WingVIn it is the setting **Vehicle Camera Auto-Center**. If the view still turns by itself, switch off **Drift camera** in the mod's menu (Camera & slow-mo).
- **"SDL3.dll missing" on screen:** put jaxe's `SDL3.dll` in `mods\wheel_gearbox\` (not loose in `mods`).
