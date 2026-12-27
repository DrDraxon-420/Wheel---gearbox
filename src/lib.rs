//! wheel-gearbox: force feedback for sim wheels, a manual gearbox (Manual 6's) and a gauge for GTA VI, as a
//! standalone mod DLL for jaxe's `mods` folder. Works with a wheel and pedals, or with a gamepad alone.
//!
//! The pure parts (profile, mapping, force model, menu, wizard) are plain Rust and unit-tested; `sdl` reads devices
//! through a run-time loaded SDL3; `native` is the part inside the game (Windows only).

pub mod actions;
pub mod board;
pub mod cabin_logic;
pub mod cars;
pub mod clutch;
pub mod ffb;
pub mod ffb3;
pub mod guard;
pub mod hands;
pub mod haptic;
pub mod hshifter;
pub mod cruise;
pub mod dash;
pub mod drift;
pub mod drive_cam;
pub mod extras;
pub mod lead;
pub mod paddles;
pub mod mapper;
pub mod pad;
pub mod profile;
pub mod score;
pub mod sdl;
pub mod smoke;
pub mod theme;
pub mod tune;
pub mod wizard;

#[cfg(any(windows, feature = "wincheck"))]
pub mod native;
