use std::io::Cursor;
use std::time::Duration;

use eidolon_core::animation::LoopMode;
use eidolon_core::back_equipment::{BackEquipment, BackEquipmentKind};
use eidolon_core::background::BackgroundFit;
use eidolon_core::camera::{Projection, ViewPreset};
use eidolon_core::character::Character;
use eidolon_core::error::EidolonError;
use eidolon_core::renderer::Renderer;
use image::codecs::jpeg::JpegEncoder;
use image::codecs::png::{CompressionType, FilterType, PngEncoder};
use image::{DynamicImage, ImageFormat, RgbaImage};
use wasm_bindgen::prelude::*;

use crate::error::WasmError;
use crate::scene::{parse_body_part, parse_preset, parse_seconds, parse_skin_type, CanvasScene};

/// Maximum encoded byte size accepted by the background image/panorama bindings.
///
/// Rejects oversized browser-supplied slices before any decode allocation (the decode
/// limits in core stay the backstop for smaller-but-amplifying inputs).
const MAX_BACKGROUND_BYTES: usize = 64 * 1024 * 1024;

/// Reject a background byte slice over [`MAX_BACKGROUND_BYTES`] before any decode work.
fn guard_background_bytes(bytes: &[u8], kind: &str) -> Result<(), EidolonError> {
    if bytes.len() > MAX_BACKGROUND_BYTES {
        return Err(EidolonError::invalid_value(format!(
            "{kind} exceeds the size limit"
        )));
    }
    Ok(())
}

/// Real-time canvas renderer — presents directly to a `<canvas>` element at 60fps.
///
/// No readback, no PNG encode — GPU renders straight to the canvas swapchain.
///
/// The scene starts without characters; add at least one with `add_character` before rendering.
/// Methods named `set_character_*` and `clear_character_*` take the ID that `add_character`
/// returned.
#[wasm_bindgen]
pub struct CanvasRenderer {
    inner: Renderer,
    scene: CanvasScene,
}

#[wasm_bindgen]
impl CanvasRenderer {
    /// Attach to a `<canvas>` element. Call as `await CanvasRenderer.new(canvas)`.
    pub async fn new(canvas: web_sys::HtmlCanvasElement) -> Result<CanvasRenderer, WasmError> {
        let canvas_size = (canvas.width(), canvas.height());
        let surface_target = wgpu::SurfaceTarget::Canvas(canvas);
        let inner = Renderer::new_windowed_async(surface_target).await?;
        log::info!("Canvas renderer created");
        Ok(CanvasRenderer {
            inner,
            scene: CanvasScene::new(canvas_size),
        })
    }

    // ── Characters ──

    /// Add a character from skin PNG bytes and return its ID. `skin_type` is `"classic"` (4px
    /// arms) or `"slim"` (3px arms). The character starts with the `"idle"` posture.
    ///
    /// Until a camera method (`set_camera`, `set_view_preset`, `set_orthographic_view` or
    /// `set_perspective_view`) is called, this also fits all characters into the canvas.
    pub fn add_character(&mut self, skin_bytes: &[u8], skin_type: &str) -> Result<u32, WasmError> {
        let skin_type = parse_skin_type(skin_type)?;
        let body = self.inner.load_body_from_memory(skin_bytes, skin_type)?;
        let id = self.scene.add(Character::from_body(body));
        log::info!("Added character {id}");
        Ok(id)
    }

    /// Remove a character. The camera stays as it is.
    pub fn remove_character(&mut self, id: u32) -> Result<(), WasmError> {
        self.scene.remove(id)?;
        log::info!("Removed character {id}");
        Ok(())
    }

    /// Remove all characters. IDs start over, and the next `add_character` fits the camera again.
    pub fn clear_characters(&mut self) {
        self.scene.clear();
        log::info!("Cleared all characters");
    }

    /// Number of characters in the scene.
    pub fn get_character_count(&self) -> u32 {
        self.scene.len() as u32
    }

    /// Replace a character's skin and arm width.
    pub fn set_character_skin(
        &mut self,
        id: u32,
        skin_bytes: &[u8],
        skin_type: &str,
    ) -> Result<(), WasmError> {
        let skin_type = parse_skin_type(skin_type)?;
        let body = self.inner.load_body_from_memory(skin_bytes, skin_type)?;
        self.scene.character_mut(id)?.attach_body(body);
        Ok(())
    }

    /// Give a character a cape from PNG bytes, replacing any cape or elytra.
    pub fn set_character_cape(&mut self, id: u32, cape_bytes: &[u8]) -> Result<(), WasmError> {
        self.equip(id, cape_bytes, BackEquipmentKind::Cape)
    }

    /// Remove a character's cape or elytra.
    pub fn clear_character_cape(&mut self, id: u32) -> Result<(), WasmError> {
        let _ = self.scene.character_mut(id)?.unequip();
        Ok(())
    }

    /// Give a character elytra from PNG bytes, replacing any cape or elytra.
    pub fn set_character_elytra(&mut self, id: u32, elytra_bytes: &[u8]) -> Result<(), WasmError> {
        self.equip(id, elytra_bytes, BackEquipmentKind::Elytra)
    }

    /// Remove a character's cape or elytra.
    pub fn clear_character_elytra(&mut self, id: u32) -> Result<(), WasmError> {
        self.clear_character_cape(id)
    }

    /// Set one body part's inner and outer visibility. `part` is `"head"`, `"body"`,
    /// `"rightArm"`, `"leftArm"`, `"rightLeg"` or `"leftLeg"`.
    pub fn set_character_part_visibility(
        &mut self,
        id: u32,
        part: &str,
        inner: bool,
        outer: bool,
    ) -> Result<(), WasmError> {
        let character = self.scene.character_mut(id)?;
        let part = parse_body_part(part)?;
        character.body_visibility.set_part(part, inner, outer);
        Ok(())
    }

    /// Set visibility for all inner/base meshes of a character.
    pub fn set_character_inner_layers_visible(
        &mut self,
        id: u32,
        visible: bool,
    ) -> Result<(), WasmError> {
        let character = self.scene.character_mut(id)?;
        character.body_visibility.set_inner_layers(visible);
        Ok(())
    }

    /// Set visibility for all outer/overlay meshes of a character.
    pub fn set_character_outer_layers_visible(
        &mut self,
        id: u32,
        visible: bool,
    ) -> Result<(), WasmError> {
        let character = self.scene.character_mut(id)?;
        character.body_visibility.set_outer_layers(visible);
        Ok(())
    }

    /// Set visibility for every body mesh of a character.
    pub fn set_character_all_parts_visible(
        &mut self,
        id: u32,
        visible: bool,
    ) -> Result<(), WasmError> {
        let character = self.scene.character_mut(id)?;
        character.body_visibility.set_all(visible);
        Ok(())
    }

    /// Set a character's world position. The camera stays as it is. Non-finite coordinates
    /// (`NaN`, `±Infinity`) are rejected with an error.
    pub fn set_character_position(
        &mut self,
        id: u32,
        x: f32,
        y: f32,
        z: f32,
    ) -> Result<(), WasmError> {
        Ok(self
            .scene
            .set_character_position(id, cgmath::Vector3::new(x, y, z))?)
    }

    /// Set a character's world rotation in degrees. Non-finite angles are rejected with an error.
    pub fn set_character_rotation(
        &mut self,
        id: u32,
        rx: f32,
        ry: f32,
        rz: f32,
    ) -> Result<(), WasmError> {
        Ok(self
            .scene
            .set_character_rotation(id, cgmath::Vector3::new(rx, ry, rz))?)
    }

    /// A character's current world position as a 3-element array `[x, y, z]`.
    pub fn character_position(&self, id: u32) -> Result<Vec<f32>, WasmError> {
        let position = self.scene.character_position(id)?;
        Ok(vec![position.x, position.y, position.z])
    }

    /// A character's current world rotation in degrees as a 3-element array `[x, y, z]`.
    pub fn character_rotation(&self, id: u32) -> Result<Vec<f32>, WasmError> {
        let rotation = self.scene.character_rotation(id)?;
        Ok(vec![rotation.x, rotation.y, rotation.z])
    }

    /// Move a character back to the world origin `(0, 0, 0)`.
    pub fn reset_character_position(&mut self, id: u32) -> Result<(), WasmError> {
        Ok(self
            .scene
            .set_character_position(id, cgmath::Vector3::new(0.0, 0.0, 0.0))?)
    }

    /// Return a character to zero world rotation `(0, 0, 0)`.
    pub fn reset_character_rotation(&mut self, id: u32) -> Result<(), WasmError> {
        Ok(self
            .scene
            .set_character_rotation(id, cgmath::Vector3::new(0.0, 0.0, 0.0))?)
    }

    /// Pan a character along the camera's view plane so it follows the cursor. `dx`/`dy` are
    /// viewport pixels (right, down), and `viewport_height` is the canvas height those pixels
    /// are measured against — CSS pixels in and CSS height out (or physical in both).
    pub fn pan_character(
        &mut self,
        id: u32,
        dx: f32,
        dy: f32,
        viewport_height: u32,
    ) -> Result<(), WasmError> {
        Ok(self.scene.pan_character(id, dx, dy, viewport_height)?)
    }

    /// Set a character's nametag. A missing or blank `name` removes it; `see_through` keeps its
    /// occluded pixels visible at reduced opacity.
    pub fn set_character_nametag(
        &mut self,
        id: u32,
        name: Option<String>,
        see_through: bool,
    ) -> Result<(), WasmError> {
        let character = self.scene.character_mut(id)?;
        character.nametag = name.filter(|name| !name.trim().is_empty());
        character.nametag_see_through = see_through;
        Ok(())
    }

    // ── Animation ──

    /// Give a character the posture `"idle"`, `"walk"`, `"run"`, `"wave"` or `"fly"`: its
    /// animation continues from the frame that represents this action in a still image.
    ///
    /// This does not pause playback. The shared clock and the other characters are unaffected.
    pub fn set_character_posture(&mut self, id: u32, posture: &str) -> Result<(), WasmError> {
        let preset = parse_preset(posture)?;
        Ok(self
            .scene
            .animate(id, preset, preset.representative_time())?)
    }

    /// Give a character the animation `"idle"`, `"walk"`, `"run"`, `"wave"` or `"fly"` from the
    /// start of its cycle.
    ///
    /// The shared clock and the other characters are unaffected.
    pub fn set_character_animation(&mut self, id: u32, animation: &str) -> Result<(), WasmError> {
        let preset = parse_preset(animation)?;
        Ok(self.scene.animate(id, preset, Duration::ZERO)?)
    }

    /// Repeat a character's animation (`true`, the default), or play it once and hold its last
    /// pose (`false`). A repeating animation then ends with its current repetition, and a
    /// finished one that repeats again starts over.
    pub fn set_character_animation_loop(
        &mut self,
        id: u32,
        looping: bool,
    ) -> Result<(), WasmError> {
        let loop_mode = if looping {
            LoopMode::Loop
        } else {
            LoopMode::Once
        };
        Ok(self.scene.set_loop_mode(id, loop_mode)?)
    }

    /// Advance the shared clock by a browser-provided frame delta in seconds.
    pub fn advance_animation(&mut self, delta_seconds: f64) -> Result<(), WasmError> {
        let delta = parse_seconds(delta_seconds)?;
        self.scene.update_clock(|clock| clock.advance(delta));
        Ok(())
    }

    /// Move the shared clock to a position in seconds.
    pub fn seek_animation(&mut self, time_seconds: f64) -> Result<(), WasmError> {
        let time = parse_seconds(time_seconds)?;
        self.scene.update_clock(|clock| clock.seek_to(time));
        Ok(())
    }

    /// Start or pause playback of all characters.
    pub fn set_animation_playing(&mut self, playing: bool) {
        self.scene.update_clock(|clock| {
            if playing {
                clock.play();
            } else {
                clock.pause();
            }
        });
    }

    /// Set playback speed; values are clamped to the core clock's range.
    pub fn set_animation_speed(&mut self, speed: f32) {
        self.scene.update_clock(|clock| clock.set_speed(speed));
    }

    /// Current position of the shared clock in seconds. It grows without wrapping.
    pub fn animation_time(&self) -> f64 {
        self.scene.clock().position().as_secs_f64()
    }

    /// Seconds after which every looping character is back at its starting pose. With one
    /// character, this is the length of its animation.
    pub fn animation_duration(&self) -> f64 {
        self.scene.cycle_duration().as_secs_f64()
    }

    /// Whether the shared clock is running.
    pub fn animation_playing(&self) -> bool {
        self.scene.clock().is_playing()
    }

    /// Whether every character has played its animation once and holds its last pose. Never true
    /// while a character repeats its animation. The clock keeps running until it is paused.
    pub fn animation_finished(&self) -> bool {
        self.scene.is_finished()
    }

    /// Override a character's elytra pitch and opening angle in degrees.
    pub fn set_character_elytra_angles(
        &mut self,
        id: u32,
        pitch: f32,
        spread: f32,
    ) -> Result<(), WasmError> {
        Ok(self.scene.set_elytra_override(id, Some((pitch, spread)))?)
    }

    /// Remove a character's elytra override and return control to its animation.
    pub fn reset_character_elytra_angles(&mut self, id: u32) -> Result<(), WasmError> {
        Ok(self.scene.set_elytra_override(id, None)?)
    }

    /// Current elytra pitch of a character in degrees.
    pub fn elytra_pitch(&self, id: u32) -> Result<f32, WasmError> {
        Ok(self.scene.elytra_angles(id)?.0)
    }

    /// Current elytra opening angle of a character in degrees.
    pub fn elytra_spread(&self, id: u32) -> Result<f32, WasmError> {
        Ok(self.scene.elytra_angles(id)?.1)
    }

    // ── Camera ──

    /// Switch to a named orthographic camera view, preserving zoom and target.
    pub fn set_view_preset(&mut self, preset: &str) -> Result<(), WasmError> {
        let view = preset.parse::<ViewPreset>().map_err(|error| {
            EidolonError::invalid_value(format!("unknown view preset: '{preset}' ({error})"))
        })?;
        self.scene.choose_camera().set_view_preset(view);
        Ok(())
    }

    /// Use orthographic projection with the current orbit, zoom and target.
    pub fn set_orthographic_view(&mut self) {
        self.scene.choose_camera().projection = Projection::Orthographic;
    }

    /// Re-enable the perspective lens without changing camera angles, zoom or target.
    pub fn set_perspective_view(&mut self) {
        self.scene.choose_camera().projection = Projection::Perspective;
    }

    /// Current camera yaw and pitch, in degrees.
    pub fn camera_angles(&self) -> Vec<f32> {
        let camera = self.scene.camera();
        vec![camera.yaw, camera.pitch]
    }

    /// Current camera zoom. After automatic framing, this is the zoom that fits all characters.
    pub fn camera_scale(&self) -> f32 {
        self.scene.camera().scale
    }

    /// Set camera orbit without changing its projection or target. `yaw`/`pitch` in degrees, `scale` > 0 (higher = closer).
    pub fn set_camera(&mut self, yaw: f32, pitch: f32, scale: f32) {
        let camera = self.scene.choose_camera();
        camera.yaw = yaw;
        camera.pitch = pitch;
        camera.scale = scale;
    }

    // ── Background ──

    /// Set background clear color. `r`,`g`,`b`,`a` in 0.0-1.0 range.
    /// Default is transparent black `(0,0,0,0)`.
    ///
    /// This sets the backdrop only; a background image/panorama set via
    /// [`CanvasRenderer::set_background_image`] / [`CanvasRenderer::set_panorama`] stays and
    /// composites over the backdrop. The studio UI clears the image explicitly on color picks.
    pub fn set_background(&mut self, r: f64, g: f64, b: f64, a: f64) {
        self.inner.set_clear_color(r, g, b, a);
    }

    /// Load a 2D background image (PNG/JPEG/WebP/…) composited behind the scene.
    ///
    /// The byte slice is capped at [`MAX_BACKGROUND_BYTES`] before any decode work, matching
    /// the threat model's binding-boundary limit for browser-supplied data.
    pub fn set_background_image(&mut self, bytes: &[u8]) -> Result<(), WasmError> {
        guard_background_bytes(bytes, "background image")?;
        let background = self.inner.load_background_image_from_memory(bytes)?;
        self.scene.set_background(Some(background));
        log::info!("Background image loaded");
        Ok(())
    }

    /// Load an equirectangular panorama/skybox that follows the camera rotation.
    ///
    /// The byte slice is capped at [`MAX_BACKGROUND_BYTES`] before any decode work.
    pub fn set_panorama(&mut self, bytes: &[u8]) -> Result<(), WasmError> {
        guard_background_bytes(bytes, "panorama")?;
        let background = self.inner.load_panorama_from_memory(bytes)?;
        self.scene.set_background(Some(background));
        log::info!("Panorama loaded");
        Ok(())
    }

    /// Remove any background image/panorama, leaving the current backdrop color.
    pub fn clear_background(&mut self) {
        self.scene.set_background(None);
        log::info!("Background cleared");
    }

    /// Set how the background image fills the viewport: "cover", "contain", or "stretch".
    pub fn set_background_fit(&mut self, fit: &str) -> Result<(), WasmError> {
        let fit: BackgroundFit = fit.parse().map_err(|_| {
            EidolonError::invalid_value(format!(
                "unknown background fit: '{fit}' (expected cover, contain, or stretch)"
            ))
        })?;
        self.scene.set_background_fit(fit);
        Ok(())
    }

    // ── Output ──

    /// Update surface size after canvas resize. Call from ResizeObserver. The camera stays as it
    /// is.
    pub fn resize(&mut self, width: u32, height: u32) {
        self.inner.resize(width, height);
        self.scene.set_canvas_size(width, height);
    }

    /// Offscreen render at high resolution, return encoded image bytes for download.
    /// Renders at the given size independently of the canvas.
    /// Supports "png" (default), "webp", and "jpeg"/"jpg".
    pub async fn capture_frame(
        &self,
        width: u32,
        height: u32,
        format: Option<String>,
    ) -> Result<Vec<u8>, WasmError> {
        let format = format.as_deref().unwrap_or("png");
        let encode = match format.to_ascii_lowercase().as_str() {
            "png" => encode_png,
            "webp" => encode_webp,
            "jpeg" | "jpg" => encode_jpeg,
            _ => {
                return Err(EidolonError::invalid_value(format!(
                    "unsupported format: '{format}' (expected png, webp, or jpeg)"
                ))
                .into())
            }
        };
        let scene = self.scene.renderable()?;
        let image = self.inner.render_scene_async(scene, width, height).await?;
        let bytes = encode(image)?;
        log::info!(
            "Captured {width}×{height} ({format}) → {} bytes",
            bytes.len()
        );
        Ok(bytes)
    }

    /// Present one frame to the canvas. Call in a rAF loop at 60fps.
    pub fn render_frame(&self) -> Result<(), WasmError> {
        Ok(self.inner.render_scene_frame(self.scene.renderable()?)?)
    }
}

impl CanvasRenderer {
    fn equip(&mut self, id: u32, bytes: &[u8], kind: BackEquipmentKind) -> Result<(), WasmError> {
        let atlas = self.inner.load_back_equipment_atlas_from_memory(bytes)?;
        let character = self.scene.character_mut(id)?;
        character.equip(BackEquipment::new(atlas, kind));
        Ok(())
    }
}

fn encode_png(image: RgbaImage) -> Result<Vec<u8>, EidolonError> {
    let mut bytes = Vec::new();
    let encoder = PngEncoder::new_with_quality(&mut bytes, CompressionType::Fast, FilterType::Sub);
    image.write_with_encoder(encoder)?;
    Ok(bytes)
}

fn encode_webp(image: RgbaImage) -> Result<Vec<u8>, EidolonError> {
    let mut bytes = Cursor::new(Vec::new());
    image.write_to(&mut bytes, ImageFormat::WebP)?;
    Ok(bytes.into_inner())
}

fn encode_jpeg(image: RgbaImage) -> Result<Vec<u8>, EidolonError> {
    let mut bytes = Vec::new();
    let rgb = DynamicImage::ImageRgba8(image).to_rgb8();
    rgb.write_with_encoder(JpegEncoder::new_with_quality(&mut bytes, 80))?;
    Ok(bytes)
}
