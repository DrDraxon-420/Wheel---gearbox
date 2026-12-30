A stand-in wheel for the test the_force_goes_past_sdl_on_a_wheel_sdl_holds_and_does_not_end (src/native/dinput.rs).
Not part of the mod. For Wine only: on a real Windows it would replace DirectInput for every program.

fakedi.c is a DirectInput 8 with one wheel: one exclusive owner, a 16-bit millisecond timer, a status that always says
"playing". The test runs the real SDL3.dll and the mod's own code on it.

1. x86_64-w64-mingw32-gcc -shared -O1 -o fakedi.dll fakedi.c
2. In a fresh Wine prefix (see NOTES.md, "Wine in a cloud container"):
   reg add HKLM\Software\Classes\CLSID\{25E609E4-B259-11CF-BFC7-444553540000}\InprocServer32 /ve /d Z:\path\fakedi.dll /f
3. cargo test --lib --target x86_64-pc-windows-gnu --no-run
4. WHEEL_SDL=Z:\folder\with\SDL3.dll wine64 <test exe> native::dinput --include-ignored --test-threads 1
