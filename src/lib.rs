//! wheel-gearbox: force feedback for sim wheels, a manual gearbox (Manual 6's) and a gauge for GTA VI, as a
//! standalone mod DLL for jaxe's `mods` folder. Works with a wheel and pedals, or with a gamepad alone.
//!
//! The pure parts (profile, mapping, force model, menu, wizard) are plain Rust and unit-tested; `sdl` reads devices
//! through a run-time loaded SDL3; `native` is the part inside the game (Windows only).

pub mod actions;
pub mod cabin_logic;
pub mod cars;
pub mod ffb;
pub mod ffb3;
pub mod haptic;
pub mod hshifter;
pub mod cruise;
pub mod lead;
pub mod paddles;
pub mod mapper;
pub mod pad;
pub mod profile;
pub mod sdl;
pub mod tune;
pub mod wizard;

#[cfg(any(windows, feature = "wincheck"))]
pub mod native;
