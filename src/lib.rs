//! wheel-gearbox: force feedback for sim wheels, a manual gearbox (Manual 6's) and a gauge for GTA VI, as a
//! standalone mod DLL for jaxe's `mods` folder. Works with a wheel and pedals, or with a gamepad alone.
//!
//! The pure parts (profile, mapping, force model, menu, wizard) are plain Rust and unit-tested; `sdl` reads devices
//! through a run-time loaded SDL3; `native` is the part inside the game (Windows only).

pub mod actions;
pub mod beat;
pub mod board;
pub mod cabin_logic;
pub mod cars;
pub mod clutch;
pub mod ffb;
pub mod away;
pub mod ffb3;
pub mod force_rec;
pub mod gauge_place;
pub mod grip;
pub mod guard;
pub mod hands;
pub mod haptic;
pub mod holes;
pub mod hshifter;
pub mod cruise;
pub mod dash;
pub mod engine_feel;
pub mod drift;
pub mod drive_cam;
pub mod extras;
pub mod jolts;
pub mod lead;
pub mod locked;
pub mod make;
pub mod paddles;
pub mod mapper;
pub mod pad;
pub mod profile;
pub mod redrive;
pub mod meter;
pub mod road_feel;
pub mod surface;
pub mod tug;
pub mod rumble;
pub mod score;
pub mod sdl;
pub mod shift;
pub mod seats;
pub mod ground;
pub mod smoke;
#[cfg(test)]
mod smoke_scenes;
pub mod smoke_vk;
pub mod tandem;
pub mod theme;
pub mod trail;
pub mod tune;
pub mod turbo;
pub mod tyre_heat;
pub mod unstuck;
pub mod wing_smoke;
pub mod wizard;

#[cfg(any(windows, feature = "wincheck"))]
pub mod native;
