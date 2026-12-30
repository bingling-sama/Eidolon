/*!
Eidolon: Minecraft skin rendering library.

Provides:
- Loading and rendering Minecraft skins (PNG; single-layer skins are expanded to double-layer when needed)
- Configurable character posture and camera
- Minecraft-style player nametags
- Headless image output (PNG / WebP / GIF / Animated WebP) and windowed preview
*/

#![cfg_attr(target_arch = "wasm32", allow(clippy::arc_with_non_send_sync))]

pub mod animation;
pub(crate) mod assets;
pub use assets::{RawBackEquipmentAtlas, RawSkin};
pub mod back_equipment;
pub mod background;
pub mod body;
pub mod camera;
pub mod character;
pub mod check;
pub mod classifier;
pub(crate) mod constants;
pub mod controller;
pub mod error;
pub mod limits;
pub(crate) mod model;
pub mod output;
mod output_avif;
pub mod renderer;
pub mod scene;
#[cfg(feature = "serde")]
pub mod spec;
#[cfg(test)]
mod test_support;
mod texture;
pub mod visibility;
