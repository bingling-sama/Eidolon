//! Shared numeric ranges and dimension ceilings for the public API.
//!
//! Every entry point (CLI, WASM, server) references these instead of hard-coding
//! the same magic numbers, so a range change stays consistent across inputs and
//! render paths.

use std::ops::RangeInclusive;

/// Largest animated output dimension in pixels, per side.
pub const MAX_ANIMATION_DIMENSION: u32 = 2_048;

/// Largest static output dimension in pixels, per side.
pub const MAX_IMAGE_DIMENSION: u32 = 8_192;

/// Maximum number of characters a single scene may contain.
pub const MAX_SCENE_CHARACTERS: usize = 64;

/// Supported animation frames-per-second range.
pub const FPS_RANGE: RangeInclusive<u32> = 1..=60;

/// Supported animation playback-speed range.
pub const SPEED_RANGE: RangeInclusive<f32> = 0.25..=4.0;

/// Supported camera zoom (lens scale) range.
pub const ZOOM_RANGE: RangeInclusive<f32> = 0.1..=10.0;

/// Supported camera orbit pitch range, in degrees. Kept off the exact poles so the
/// orbit orientation stays well-defined while the user looks straight up or down.
pub const PITCH_RANGE: RangeInclusive<f32> = 1.0..=179.0;

/// Default vertical field of view, in degrees.
pub const DEFAULT_FOV_DEG: f32 = 60.0;

/// Vertical offset from the character feet origin to the middle of the rendered
/// silhouette. Matches the 2.2-unit framing box in core's auto-frame.
pub const CHARACTER_CENTER_Y: f32 = 1.1;
