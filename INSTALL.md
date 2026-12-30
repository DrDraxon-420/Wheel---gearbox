# Installing, and what it runs on

For GTA VI, Xbox Series build 1.0.2.1, on a PC loader.

| Loader | 0.59.1 |
| --- | --- |
| jaxe | works; the one it is made and tested on |
| VODKA | works |
| larp-more-better | older versions ran, this one is untested |
| LarpCity | untested |

## Where it goes

Copy `wheel_gearbox.dll` into the loader's `mods` folder: `bin\mods\` for jaxe, the `mods` folder beside the program for the others.
Use a stock jaxe: no script extender, no patched jaxe, the gearbox is built in. The mod makes its own folder
`mods\wheel_gearbox\` for settings and `wheel-gearbox.log`.

## Good to know per loader

- **Shifting with a controller** works on jaxe. On VODKA and larp-more-better the loader reads controllers its own way, so only the wheel shifts there.
- **3D tyre smoke** needs jaxe with **FSR as the upscaler** in the launcher.
- **The camera does not follow the car** without the wheel (controller, or keyboard and mouse): newer jaxe versions
  switch it off themselves. **F8** switches jaxe's camera follow on and off.
- **"SDL3.dll missing" on screen:** put jaxe's `SDL3.dll` in `mods\wheel_gearbox\` (not loose in `mods`).
