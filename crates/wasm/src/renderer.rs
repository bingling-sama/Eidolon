use std::io::Cursor;
use std::time::Duration;

use eidolon_core::animation::{AnimationPreset, AnimationTimeline, LoopMode};
use eidolon_core::back_equipment::{BackEquipment, BackEquipmentKind};
use eidolon_core::background::{Background, BackgroundFit};
use eidolon_core::camera::{Camera, Projection, ViewPreset};
use eidolon_core::character::{Character, DefaultPostures, Posture, SkinType};
use eidolon_core::renderer::Renderer;
use eidolon_core::scene::Scene;
use eidolon_core::visibility::{BodyPartId, BodyVisibility};
use image::codecs::jpeg::JpegEncoder;
use image::codecs::png::{CompressionType, FilterType, PngEncoder};
use image::ImageFormat;
use wasm_bindgen::prelude::*;

/// Maximum encoded byte size accepted by the background image/panorama bindings.
///
/// Rejects oversized browser-supplied slices before any decode allocation (the decode
/// limits in core stay the backstop for smaller-but-amplifying inputs).
const MAX_BACKGROUND_BYTES: usize = 64 * 1024 * 1024;

/// Reject a background byte slice over [`MAX_BACKGROUND_BYTES`] before any decode work.
fn guard_background_bytes(bytes: &[u8], kind: &str) -> Result<(), JsValue> {
    if bytes.len() > MAX_BACKGROUND_BYTES {
        Err(JsValue::from_str(&format!("{kind} exceeds the size limit")))
    } else {
        Ok(())
    }
}

/// Real-time canvas renderer — presents directly to a `<canvas>` element at 60fps.
///
/// No readback, no PNG encode — GPU renders straight to the canvas swapchain.
#[wasm_bindgen]
pub struct CanvasRenderer {
    inner: Renderer,
    character: Option<Character>,
    scene_characters: Vec<Option<Character>>,
    scene_mode: bool,
    pending_posture: Option<Posture>,
    skin_type: SkinType,
    camera: Camera,
    timeline: AnimationTimeline,
    elytra_override: Option<(f32, f32)>,
    nametag: Option<String>,
    nametag_see_through: bool,
    pending_body_visibility: BodyVisibility,
    background: Option<Background>,
    background_fit: BackgroundFit,
}

#[wasm_bindgen]
impl CanvasRenderer {
    /// Attach to a `<canvas>` element. Call as `await CanvasRenderer.new(canvas)`.
    pub async fn new(canvas: web_sys::HtmlCanvasElement) -> Result<CanvasRenderer, JsValue> {
        let surface_target = wgpu::SurfaceTarget::Canvas(canvas);
        let inner = Renderer::new_windowed_async(surface_target)
            .await
            .map_err(|e| JsValue::from_str(&e.to_string()))?;
        log::info!("Canvas renderer created");
        Ok(CanvasRenderer {
            inner,
            character: None,
            scene_characters: Vec::new(),
            scene_mode: false,
            pending_posture: Some(DefaultPostures::STAND),
            skin_type: SkinType::Classic,
            camera: Camera::default(),
            timeline: AnimationTimeline::new(AnimationPreset::Idle),
            elytra_override: None,
            nametag: None,
            nametag_see_through: true,
            pending_body_visibility: BodyVisibility::default(),
            background: None,
            background_fit: BackgroundFit::default(),
        })
    }

    /// Load a skin from PNG bytes. Must be called before `render_frame`.
    pub fn load_skin(&mut self, bytes: &[u8]) -> Result<(), JsValue> {
        let body = self
            .inner
            .load_body_from_memory(bytes, self.skin_type)
            .map_err(|e| JsValue::from_str(&e.to_string()))?;
        if let Some(character) = &mut self.character {
            character.attach_body(body);
        } else {
            let mut character = Character::from_body(body);
            character.posture = self
                .pending_posture
                .take()
                .unwrap_or(DefaultPostures::STAND);
            character.nametag = self.nametag.clone();
            character.nametag_see_through = self.nametag_see_through;
            character.body_visibility = self.pending_body_visibility;
            self.character = Some(character);
        }
        log::info!("Skin loaded");
        Ok(())
    }

    /// Load a cape from PNG bytes and enable cape rendering.
    pub fn load_cape(&mut self, bytes: &[u8]) -> Result<(), JsValue> {
        let atlas = self
            .inner
            .load_back_equipment_atlas_from_memory(bytes)
            .map_err(|e| JsValue::from_str(&e.to_string()))?;
        let equipment = BackEquipment::new(atlas, BackEquipmentKind::Cape);
        if let Some(character) = &mut self.character {
            character.equip(equipment);
        } else {
            let mut character = Character::from_back_equipment(equipment);
            character.posture = self
                .pending_posture
                .take()
                .unwrap_or(DefaultPostures::STAND);
            character.nametag = self.nametag.clone();
            character.nametag_see_through = self.nametag_see_through;
            character.body_visibility = self.pending_body_visibility;
            self.character = Some(character);
        }
        log::info!("Cape loaded");
        Ok(())
    }

    /// Disable cape rendering.
    pub fn clear_cape(&mut self) {
        self.clear_back_equipment(BackEquipmentKind::Cape);
        log::info!("Cape cleared");
    }

    /// Disable skin/body rendering.
    pub fn clear_skin(&mut self) {
        let only_body = self
            .character
            .as_ref()
            .is_some_and(|c| c.back_equipment().is_none());
        if only_body {
            self.pending_posture = self.character.as_ref().map(|c| c.posture);
            self.pending_body_visibility = self
                .character
                .as_ref()
                .map(|c| c.body_visibility)
                .unwrap_or_default();
            self.character = None;
        } else if let Some(character) = &mut self.character {
            let _ = character.remove_body();
        }
        log::info!("Skin cleared");
    }

    /// Load a Back equipment atlas from PNG bytes and select Elytra presentation.
    pub fn load_elytra(&mut self, bytes: &[u8]) -> Result<(), JsValue> {
        let atlas = self
            .inner
            .load_back_equipment_atlas_from_memory(bytes)
            .map_err(|e| JsValue::from_str(&e.to_string()))?;
        let equipment = BackEquipment::new(atlas, BackEquipmentKind::Elytra);
        if let Some(character) = &mut self.character {
            character.equip(equipment);
        } else {
            let mut character = Character::from_back_equipment(equipment);
            character.posture = self
                .pending_posture
                .take()
                .unwrap_or(DefaultPostures::STAND);
            character.nametag = self.nametag.clone();
            character.nametag_see_through = self.nametag_see_through;
            character.body_visibility = self.pending_body_visibility;
            self.character = Some(character);
        }
        log::info!("Elytra loaded");
        Ok(())
    }

    /// Disable elytra rendering.
    pub fn clear_elytra(&mut self) {
        self.clear_back_equipment(BackEquipmentKind::Elytra);
        log::info!("Elytra cleared");
    }

    /// Set posture by preset. `"stand"`, `"wave"`, `"walking"`, `"running"`, `"flying"`.
    pub fn set_posture(&mut self, preset: &str) -> Result<(), JsValue> {
        let posture = match preset {
            "stand" => DefaultPostures::STAND,
            "wave" => DefaultPostures::WAVE,
            "walking" => DefaultPostures::WALKING,
            "running" => DefaultPostures::RUNNING,
            "flying" => DefaultPostures::FLYING,
            other => return Err(JsValue::from_str(&format!("unknown posture: '{other}'"))),
        };
        if let Some(character) = &mut self.character {
            character.posture = posture;
        } else {
            self.pending_posture = Some(posture);
        }
        Ok(())
    }

    /// Select a procedural animation and reset it to phase zero.
    pub fn set_animation(&mut self, preset: &str) -> Result<(), JsValue> {
        self.timeline.set_preset(parse_animation(preset)?);
        self.apply_animation_sample();
        Ok(())
    }

    /// Seek the selected animation to an explicit position in seconds.
    ///
    /// Kept for compatibility with older browser clients; new clients should
    /// use `advance_animation` and the playback controls below.
    pub fn sample_animation(&mut self, time_seconds: f64) -> Result<(), JsValue> {
        self.timeline.seek_to(duration_from_seconds(
            time_seconds,
            "animation time must be finite, non-negative, and representable",
        )?);
        self.apply_animation_sample();
        Ok(())
    }

    /// Natural cycle duration of the selected animation, in seconds.
    pub fn animation_duration(&self) -> f64 {
        self.timeline.duration().as_secs_f64()
    }

    /// Advance playback by a browser-provided frame delta in seconds.
    pub fn advance_animation(&mut self, delta_seconds: f64) -> Result<(), JsValue> {
        self.timeline.advance(duration_from_seconds(
            delta_seconds,
            "animation delta must be finite, non-negative, and representable",
        )?);
        self.apply_animation_sample();
        Ok(())
    }

    /// Start or pause playback.
    pub fn set_animation_playing(&mut self, playing: bool) {
        if playing {
            self.timeline.play();
        } else {
            self.timeline.pause();
        }
    }

    /// Set playback speed; values are clamped to the core timeline range.
    pub fn set_animation_speed(&mut self, speed: f32) {
        self.timeline.set_speed(speed);
    }

    /// Select looping (`true`) or one-shot (`false`) playback.
    pub fn set_animation_loop(&mut self, looping: bool) {
        self.timeline.set_loop_mode(if looping {
            LoopMode::Loop
        } else {
            LoopMode::Once
        });
        self.apply_animation_sample();
    }

    /// Current playback position in seconds.
    pub fn animation_time(&self) -> f64 {
        self.timeline.position().as_secs_f64()
    }

    /// Whether the timeline is currently playing.
    pub fn animation_playing(&self) -> bool {
        self.timeline.is_playing()
    }

    /// Whether a one-shot timeline has reached its final pose.
    pub fn animation_finished(&self) -> bool {
        self.timeline.is_finished()
    }

    /// Override elytra pitch and opening angle in degrees.
    pub fn set_elytra_angles(&mut self, pitch: f32, spread: f32) {
        self.elytra_override = Some((pitch, spread));
        self.apply_animation_sample();
    }

    /// Remove the manual elytra override and return control to the animation.
    pub fn reset_elytra_angles(&mut self) {
        self.elytra_override = None;
        self.apply_animation_sample();
    }

    /// Current elytra pitch in degrees.
    pub fn elytra_pitch(&self) -> f32 {
        self.character
            .as_ref()
            .map(|character| character.posture.elytra_pitch)
            .or_else(|| self.pending_posture.map(|posture| posture.elytra_pitch))
            .unwrap_or(DefaultPostures::STAND.elytra_pitch)
    }

    /// Current elytra opening angle in degrees.
    pub fn elytra_spread(&self) -> f32 {
        self.character
            .as_ref()
            .map(|character| character.posture.elytra_roll)
            .or_else(|| self.pending_posture.map(|posture| posture.elytra_roll))
            .unwrap_or(DefaultPostures::STAND.elytra_roll)
    }

    /// Set arm width. `"classic"` (4px) or `"slim"` (3px).
    pub fn set_skin_type(&mut self, skin_type: &str) -> Result<(), JsValue> {
        self.skin_type = match skin_type {
            "classic" => SkinType::Classic,
            "slim" => SkinType::Slim,
            other => return Err(JsValue::from_str(&format!("unknown skin type: '{other}'"))),
        };
        if let Some(body) = self.character.as_mut().and_then(Character::body_mut) {
            body.set_skin_type(self.skin_type);
        }
        Ok(())
    }

    /// Set one body's inner and outer visibility. Can be called before loading a skin.
    pub fn set_part_visibility(
        &mut self,
        part: &str,
        inner: bool,
        outer: bool,
    ) -> Result<(), JsValue> {
        let part = parse_body_part(part)?;
        if let Some(character) = &mut self.character {
            character.body_visibility.set_part(part, inner, outer);
        } else {
            self.pending_body_visibility.set_part(part, inner, outer);
        }
        Ok(())
    }

    /// Set visibility for all inner/base body meshes.
    pub fn set_inner_layers_visible(&mut self, visible: bool) {
        if let Some(character) = &mut self.character {
            character.body_visibility.set_inner_layers(visible);
        } else {
            self.pending_body_visibility.set_inner_layers(visible);
        }
    }

    /// Set visibility for all outer/overlay body meshes.
    pub fn set_outer_layers_visible(&mut self, visible: bool) {
        if let Some(character) = &mut self.character {
            character.body_visibility.set_outer_layers(visible);
        } else {
            self.pending_body_visibility.set_outer_layers(visible);
        }
    }

    /// Set visibility for every body mesh.
    pub fn set_all_parts_visible(&mut self, visible: bool) {
        if let Some(character) = &mut self.character {
            character.body_visibility.set_all(visible);
        } else {
            self.pending_body_visibility.set_all(visible);
        }
    }

    /// Set or clear the player nametag. An empty string or whitespace removes the nametag.
    pub fn set_nametag(&mut self, text: &str) {
        let nametag = if text.trim().is_empty() {
            None
        } else {
            Some(text.to_owned())
        };
        self.nametag = nametag.clone();
        if let Some(character) = &mut self.character {
            character.nametag = nametag;
        }
    }

    /// Remove the player nametag.
    pub fn clear_nametag(&mut self) {
        self.nametag = None;
        if let Some(character) = &mut self.character {
            character.nametag = None;
        }
    }

    /// Set whether occluded nametag pixels remain visible at reduced opacity.
    pub fn set_nametag_see_through(&mut self, see_through: bool) {
        self.nametag_see_through = see_through;
        if let Some(character) = &mut self.character {
            character.nametag_see_through = see_through;
        }
    }

    /// Current nametag text, or `None` if hidden.
    pub fn nametag(&self) -> Option<String> {
        self.character
            .as_ref()
            .and_then(|character| character.nametag.clone())
            .or_else(|| self.nametag.clone())
    }

    /// Whether nametag see-through occlusion is enabled.
    pub fn nametag_see_through(&self) -> bool {
        self.character
            .as_ref()
            .map(|character| character.nametag_see_through)
            .unwrap_or(self.nametag_see_through)
    }

    /// Switch to a named orthographic camera view, preserving zoom and target.
    pub fn set_view_preset(&mut self, preset: &str) -> Result<(), JsValue> {
        let preset = preset
            .parse::<ViewPreset>()
            .map_err(|err| JsValue::from_str(&format!("unknown view preset '{preset}': {err}")))?;
        self.camera.set_view_preset(preset);
        Ok(())
    }

    /// Use orthographic projection with the current orbit, zoom and target.
    pub fn set_orthographic_view(&mut self) {
        self.camera.projection = Projection::Orthographic;
    }

    /// Re-enable the perspective lens without changing camera angles, zoom or target.
    pub fn set_perspective_view(&mut self) {
        self.camera.projection = Projection::Perspective;
    }

    /// Current camera yaw and pitch, in degrees.
    pub fn camera_angles(&self) -> Vec<f32> {
        vec![self.camera.yaw, self.camera.pitch]
    }

    /// Set camera orbit without changing its projection. `yaw`/`pitch` in degrees, `scale` > 0 (higher = closer).
    pub fn set_camera(&mut self, yaw: f32, pitch: f32, scale: f32) {
        self.camera.yaw = yaw;
        self.camera.pitch = pitch;
        self.camera.scale = scale;
    }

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
    pub fn set_background_image(&mut self, bytes: &[u8]) -> Result<(), JsValue> {
        guard_background_bytes(bytes, "background image")?;
        let background = self
            .inner
            .load_background_image_from_memory(bytes)
            .map_err(|e| JsValue::from_str(&e.to_string()))?;
        self.background = Some(background.with_fit(self.background_fit));
        log::info!("Background image loaded");
        Ok(())
    }

    /// Load an equirectangular panorama/skybox that follows the camera rotation.
    ///
    /// The byte slice is capped at [`MAX_BACKGROUND_BYTES`] before any decode work.
    pub fn set_panorama(&mut self, bytes: &[u8]) -> Result<(), JsValue> {
        guard_background_bytes(bytes, "panorama")?;
        self.background = Some(
            self.inner
                .load_panorama_from_memory(bytes)
                .map_err(|e| JsValue::from_str(&e.to_string()))?,
        );
        log::info!("Panorama loaded");
        Ok(())
    }

    /// Remove any background image/panorama, leaving the current backdrop color.
    pub fn clear_background(&mut self) {
        self.background = None;
        log::info!("Background cleared");
    }

    /// Set how the background image fills the viewport: "cover", "contain", or "stretch".
    pub fn set_background_fit(&mut self, fit: &str) -> Result<(), JsValue> {
        let fit: BackgroundFit = fit
            .parse()
            .map_err(|_| JsValue::from_str("invalid background fit"))?;
        self.background_fit = fit;
        if let Some(background) = &self.background {
            self.background = Some(background.clone().with_fit(fit));
        }
        Ok(())
    }

    /// Update surface size after canvas resize. Call from ResizeObserver.
    pub fn resize(&mut self, width: u32, height: u32) {
        self.inner.resize(width, height);
    }

    /// Offscreen render at high resolution, return encoded image bytes for download.
    /// Renders at the given size independently of the canvas.
    /// Supports "png" (default), "webp", and "jpeg"/"jpg".
    pub async fn capture_frame(
        &self,
        width: u32,
        height: u32,
        format: Option<String>,
    ) -> Result<Vec<u8>, JsValue> {
        let image_buffer = if self.scene_mode || !self.scene_characters.is_empty() {
            let active_scene_chars: Vec<Character> = self
                .scene_characters
                .iter()
                .filter_map(|c| c.clone())
                .collect();
            let scene = Scene::with_characters_and_background(
                active_scene_chars,
                self.camera,
                self.background.clone(),
            );
            self.inner
                .render_scene_async(&scene, width, height)
                .await
                .map_err(|e| JsValue::from_str(&e.to_string()))?
        } else {
            let character = self
                .character
                .as_ref()
                .ok_or_else(|| JsValue::from_str("no character resources loaded"))?;
            let scene = Scene::with_characters_and_background(
                vec![character.clone()],
                self.camera,
                self.background.clone(),
            );
            self.inner
                .render_scene_async(&scene, width, height)
                .await
                .map_err(|e| JsValue::from_str(&e.to_string()))?
        };
        let format_str = format.as_deref().unwrap_or("png");
        let mut encoded_bytes = Vec::new();
        match format_str.to_ascii_lowercase().as_str() {
            "png" => {
                let encoder = PngEncoder::new_with_quality(
                    &mut encoded_bytes,
                    CompressionType::Fast,
                    FilterType::Sub,
                );
                image_buffer
                    .write_with_encoder(encoder)
                    .map_err(|e| JsValue::from_str(&e.to_string()))?;
            }
            "webp" => {
                image_buffer
                    .write_to(&mut Cursor::new(&mut encoded_bytes), ImageFormat::WebP)
                    .map_err(|e| JsValue::from_str(&e.to_string()))?;
            }
            "jpeg" | "jpg" => {
                let rgb = image::DynamicImage::ImageRgba8(image_buffer).to_rgb8();
                let encoder = JpegEncoder::new_with_quality(&mut encoded_bytes, 80);
                rgb.write_with_encoder(encoder)
                    .map_err(|e| JsValue::from_str(&e.to_string()))?;
            }
            other => return Err(JsValue::from_str(&format!("unsupported format: '{other}'"))),
        }
        log::info!(
            "Captured {}×{} ({}) → {} bytes",
            width,
            height,
            format_str,
            encoded_bytes.len()
        );
        Ok(encoded_bytes)
    }

    /// Present one frame to the canvas. Call in a rAF loop at 60fps.
    pub fn render_frame(&self) -> Result<(), JsValue> {
        let characters: Vec<Character> = if self.scene_mode || !self.scene_characters.is_empty() {
            self.scene_characters
                .iter()
                .filter_map(|c| c.clone())
                .collect()
        } else {
            let character = self
                .character
                .as_ref()
                .ok_or_else(|| JsValue::from_str("no character resources loaded"))?;
            vec![character.clone()]
        };
        let scene =
            Scene::with_characters_and_background(characters, self.camera, self.background.clone());
        self.inner
            .render_scene_frame(&scene)
            .map_err(|e| JsValue::from_str(&format!("{e:?}")))?;
        Ok(())
    }

    // ── Multi-Character / Multi-Model Scene API ──

    /// Add a new character entity to the scene with given skin bytes and model type.
    /// Returns an integer entity ID.
    pub fn add_character(&mut self, skin_bytes: &[u8], skin_type: &str) -> Result<u32, JsValue> {
        self.scene_mode = true;
        let st = parse_skin_type_str(skin_type)?;
        let body = self
            .inner
            .load_body_from_memory(skin_bytes, st)
            .map_err(|e| JsValue::from_str(&e.to_string()))?;
        let character = Character::from_body(body);
        let id = self.scene_characters.len() as u32;
        self.scene_characters.push(Some(character));
        log::info!("Added character entity {}", id);
        Ok(id)
    }

    /// Remove a character entity by ID.
    pub fn remove_character(&mut self, id: u32) -> Result<(), JsValue> {
        let idx = id as usize;
        if idx < self.scene_characters.len() && self.scene_characters[idx].is_some() {
            self.scene_characters[idx] = None;
            log::info!("Removed character entity {}", id);
            Ok(())
        } else {
            Err(JsValue::from_str(&format!(
                "invalid character entity ID: {id}"
            )))
        }
    }

    /// Remove all character entities from the scene.
    pub fn clear_characters(&mut self) {
        self.scene_characters.clear();
        log::info!("Cleared all character entities");
    }

    /// Number of active character entities in the scene.
    pub fn get_character_count(&self) -> u32 {
        self.scene_characters.iter().filter(|c| c.is_some()).count() as u32
    }

    /// Set skin for an existing character entity.
    pub fn set_character_skin(
        &mut self,
        id: u32,
        skin_bytes: &[u8],
        skin_type: &str,
    ) -> Result<(), JsValue> {
        let st = parse_skin_type_str(skin_type)?;
        let body = self
            .inner
            .load_body_from_memory(skin_bytes, st)
            .map_err(|e| JsValue::from_str(&e.to_string()))?;
        let char_ref = self.get_character_mut(id)?;
        char_ref.attach_body(body);
        Ok(())
    }

    /// Set cape for an existing character entity.
    pub fn set_character_cape(&mut self, id: u32, cape_bytes: &[u8]) -> Result<(), JsValue> {
        let atlas = self
            .inner
            .load_back_equipment_atlas_from_memory(cape_bytes)
            .map_err(|e| JsValue::from_str(&e.to_string()))?;
        let equipment = BackEquipment::new(atlas, BackEquipmentKind::Cape);
        let char_ref = self.get_character_mut(id)?;
        char_ref.equip(equipment);
        Ok(())
    }

    /// Clear cape/back equipment for an existing character entity.
    pub fn clear_character_cape(&mut self, id: u32) -> Result<(), JsValue> {
        let char_ref = self.get_character_mut(id)?;
        let _ = char_ref.unequip();
        Ok(())
    }

    /// Set elytra for an existing character entity.
    pub fn set_character_elytra(&mut self, id: u32, elytra_bytes: &[u8]) -> Result<(), JsValue> {
        let atlas = self
            .inner
            .load_back_equipment_atlas_from_memory(elytra_bytes)
            .map_err(|e| JsValue::from_str(&e.to_string()))?;
        let equipment = BackEquipment::new(atlas, BackEquipmentKind::Elytra);
        let char_ref = self.get_character_mut(id)?;
        char_ref.equip(equipment);
        Ok(())
    }

    /// Clear elytra/back equipment for an existing character entity.
    pub fn clear_character_elytra(&mut self, id: u32) -> Result<(), JsValue> {
        self.clear_character_cape(id)
    }

    /// Set posture for an existing character entity by name.
    pub fn set_character_posture(&mut self, id: u32, posture_name: &str) -> Result<(), JsValue> {
        let posture = parse_posture_str(posture_name)?;
        let char_ref = self.get_character_mut(id)?;
        char_ref.posture = posture;
        Ok(())
    }

    /// Set one body's inner and outer visibility for a scene character.
    pub fn set_character_part_visibility(
        &mut self,
        id: u32,
        part: &str,
        inner: bool,
        outer: bool,
    ) -> Result<(), JsValue> {
        let part = parse_body_part(part)?;
        let character = self.get_character_mut(id)?;
        character.body_visibility.set_part(part, inner, outer);
        Ok(())
    }

    /// Set visibility for all inner/base meshes of a scene character.
    pub fn set_character_inner_layers_visible(
        &mut self,
        id: u32,
        visible: bool,
    ) -> Result<(), JsValue> {
        self.get_character_mut(id)?
            .body_visibility
            .set_inner_layers(visible);
        Ok(())
    }

    /// Set visibility for all outer/overlay meshes of a scene character.
    pub fn set_character_outer_layers_visible(
        &mut self,
        id: u32,
        visible: bool,
    ) -> Result<(), JsValue> {
        self.get_character_mut(id)?
            .body_visibility
            .set_outer_layers(visible);
        Ok(())
    }

    /// Set visibility for every body mesh of a scene character.
    pub fn set_character_all_parts_visible(
        &mut self,
        id: u32,
        visible: bool,
    ) -> Result<(), JsValue> {
        self.get_character_mut(id)?.body_visibility.set_all(visible);
        Ok(())
    }

    /// Set world position for an existing character entity.
    pub fn set_character_position(
        &mut self,
        id: u32,
        x: f32,
        y: f32,
        z: f32,
    ) -> Result<(), JsValue> {
        let char_ref = self.get_character_mut(id)?;
        char_ref.position = cgmath::Vector3::new(x, y, z);
        Ok(())
    }

    /// Set world rotation (degrees) for an existing character entity.
    pub fn set_character_rotation(
        &mut self,
        id: u32,
        rx: f32,
        ry: f32,
        rz: f32,
    ) -> Result<(), JsValue> {
        let char_ref = self.get_character_mut(id)?;
        char_ref.rotation = cgmath::Vector3::new(rx, ry, rz);
        Ok(())
    }

    /// Set nametag and see-through toggle for an existing character entity.
    pub fn set_character_nametag(
        &mut self,
        id: u32,
        name: Option<String>,
        see_through: bool,
    ) -> Result<(), JsValue> {
        let char_ref = self.get_character_mut(id)?;
        let nametag = name.filter(|s| !s.trim().is_empty());
        char_ref.nametag = nametag;
        char_ref.nametag_see_through = see_through;
        Ok(())
    }
}

impl CanvasRenderer {
    fn get_character_mut(&mut self, id: u32) -> Result<&mut Character, JsValue> {
        let idx = id as usize;
        if idx < self.scene_characters.len() {
            if let Some(character) = &mut self.scene_characters[idx] {
                return Ok(character);
            }
        }
        Err(JsValue::from_str(&format!(
            "character entity {id} not found"
        )))
    }

    fn apply_animation_sample(&mut self) {
        let mut posture = self.timeline.sample();
        if let Some((pitch, spread)) = self.elytra_override {
            posture.elytra_pitch = pitch;
            posture.elytra_roll = spread;
        }
        if let Some(character) = &mut self.character {
            character.posture = posture;
        } else {
            self.pending_posture = Some(posture);
        }
    }

    fn clear_back_equipment(&mut self, kind: BackEquipmentKind) {
        let should_clear = self
            .character
            .as_ref()
            .and_then(Character::back_equipment)
            .is_some_and(|equipment| equipment.kind() == kind);
        if !should_clear {
            return;
        }

        let only_back_equipment = self
            .character
            .as_ref()
            .is_some_and(|character| character.body().is_none());
        if only_back_equipment {
            self.pending_posture = self.character.as_ref().map(|character| character.posture);
            self.pending_body_visibility = self
                .character
                .as_ref()
                .map(|character| character.body_visibility)
                .unwrap_or_default();
            self.character = None;
        } else if let Some(character) = &mut self.character {
            character
                .unequip()
                .expect("body-backed character can remove back equipment");
        }
    }
}

fn parse_body_part(part: &str) -> Result<BodyPartId, JsValue> {
    match part {
        "head" => Ok(BodyPartId::Head),
        "body" => Ok(BodyPartId::Body),
        "rightArm" => Ok(BodyPartId::RightArm),
        "leftArm" => Ok(BodyPartId::LeftArm),
        "rightLeg" => Ok(BodyPartId::RightLeg),
        "leftLeg" => Ok(BodyPartId::LeftLeg),
        other => Err(JsValue::from_str(&format!(
            "unknown body part: '{other}' (expected head, body, rightArm, leftArm, rightLeg, or leftLeg)"
        ))),
    }
}

fn parse_animation(preset: &str) -> Result<AnimationPreset, JsValue> {
    match preset {
        "idle" => Ok(AnimationPreset::Idle),
        "walk" => Ok(AnimationPreset::Walk),
        "run" => Ok(AnimationPreset::Run),
        "wave" => Ok(AnimationPreset::Wave),
        "fly" => Ok(AnimationPreset::Fly),
        other => Err(JsValue::from_str(&format!("unknown animation: '{other}'"))),
    }
}

fn parse_skin_type_str(skin_type: &str) -> Result<SkinType, JsValue> {
    match skin_type.to_lowercase().as_str() {
        "classic" => Ok(SkinType::Classic),
        "slim" => Ok(SkinType::Slim),
        other => Err(JsValue::from_str(&format!("unknown skin type: '{other}'"))),
    }
}

fn parse_posture_str(preset: &str) -> Result<Posture, JsValue> {
    match preset.to_lowercase().as_str() {
        "stand" | "idle" => Ok(DefaultPostures::STAND),
        "wave" => Ok(DefaultPostures::WAVE),
        "walking" | "walk" => Ok(DefaultPostures::WALKING),
        "running" | "run" => Ok(DefaultPostures::RUNNING),
        "flying" | "fly" => Ok(DefaultPostures::FLYING),
        other => Err(JsValue::from_str(&format!("unknown posture: '{other}'"))),
    }
}

fn duration_from_seconds(seconds: f64, message: &str) -> Result<Duration, JsValue> {
    Duration::try_from_secs_f64(seconds).map_err(|_| JsValue::from_str(message))
}
