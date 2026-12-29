use std::collections::HashMap;
use std::io::Cursor;
use std::time::Duration;

use eidolon_core::animation::LoopMode;
use eidolon_core::back_equipment::{BackEquipment, BackEquipmentKind};
use eidolon_core::background::{Background, BackgroundFit};
use eidolon_core::camera::{Camera, Projection, ViewPreset};
use eidolon_core::character::Character;
use eidolon_core::error::EidolonError;
use eidolon_core::renderer::Renderer;
use eidolon_core::scene::CharacterId;
use eidolon_core::spec::{BackgroundSpec, BodyVisibilitySpec, SceneSpec, TextureRef};
use eidolon_core::visibility::{BodyPartId, BodyVisibility, PartVisibility};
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

/// How the scene background was last described, so `toSceneSpec` can emit resolvable texture keys.
enum BackgroundRecord {
    Color([f64; 4]),
    Image { key: String, fit: BackgroundFit },
    Panorama { key: String },
}

/// The in-memory texture table backing [`crate::spec::TextureResolver`] for the WASM entry point.
type TextureTable = HashMap<TextureRef, Vec<u8>>;

/// Reconstruct a [`CharacterId`] from the `u32` the bindings return to JavaScript.
fn character_id(id: u32) -> CharacterId {
    CharacterId::from_raw(id as u64)
}

fn part_visibility_json(part: PartVisibility) -> serde_json::Value {
    serde_json::json!({ "inner": part.inner, "outer": part.outer })
}

fn body_visibility_json(visibility: &BodyVisibility) -> serde_json::Value {
    serde_json::json!({
        "head": part_visibility_json(visibility.head),
        "body": part_visibility_json(visibility.body),
        "rightArm": part_visibility_json(visibility.right_arm),
        "leftArm": part_visibility_json(visibility.left_arm),
        "rightLeg": part_visibility_json(visibility.right_leg),
        "leftLeg": part_visibility_json(visibility.left_leg),
    })
}

fn body_visibility_from_spec(spec: &BodyVisibilitySpec) -> BodyVisibility {
    let mut visibility = BodyVisibility::default();
    visibility.set_part(BodyPartId::Head, spec.head.inner, spec.head.outer);
    visibility.set_part(BodyPartId::Body, spec.body.inner, spec.body.outer);
    visibility.set_part(
        BodyPartId::RightArm,
        spec.right_arm.inner,
        spec.right_arm.outer,
    );
    visibility.set_part(
        BodyPartId::LeftArm,
        spec.left_arm.inner,
        spec.left_arm.outer,
    );
    visibility.set_part(
        BodyPartId::RightLeg,
        spec.right_leg.inner,
        spec.right_leg.outer,
    );
    visibility.set_part(
        BodyPartId::LeftLeg,
        spec.left_leg.inner,
        spec.left_leg.outer,
    );
    visibility
}

/// Deserialize a [`SceneSpec`] from a JavaScript string of JSON or a plain object.
fn parse_scene_spec(spec: &JsValue) -> Result<SceneSpec, EidolonError> {
    let json = if spec.is_string() {
        spec.as_string()
            .ok_or_else(|| EidolonError::invalid_value("scene spec string is not valid UTF-8"))?
    } else {
        js_sys::JSON::stringify(spec)
            .map_err(|_| EidolonError::invalid_value("scene spec must be a JSON object or string"))?
            .as_string()
            .ok_or_else(|| {
                EidolonError::invalid_value("scene spec must be a JSON object or string")
            })?
    };
    serde_json::from_str(&json)
        .map_err(|error| EidolonError::invalid_value(format!("invalid scene spec: {error}")))
}

/// Real-time canvas renderer — presents directly to a `<canvas>` element at 60fps.
///
/// No readback, no PNG encode — GPU renders straight to the canvas swapchain.
///
/// The scene starts without characters; add at least one with `addCharacter` before rendering.
/// Methods named `setCharacter*` and `clearCharacter*` take the ID that `addCharacter`
/// returned. Textures can be staged with `registerTexture` and loaded as a whole scene with
/// `loadScene`; `toSceneSpec` serializes the current scene back out.
#[wasm_bindgen]
pub struct CanvasRenderer {
    inner: Renderer,
    scene: CanvasScene,
    textures: TextureTable,
    next_texture: u64,
    skin_keys: HashMap<CharacterId, String>,
    equipment_keys: HashMap<CharacterId, (String, BackEquipmentKind)>,
    background: Option<BackgroundRecord>,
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
            textures: HashMap::new(),
            next_texture: 0,
            skin_keys: HashMap::new(),
            equipment_keys: HashMap::new(),
            background: None,
        })
    }

    // ── Textures and scene loading ──

    /// Stage raw texture bytes under `key` so `loadScene` can resolve a spec's texture
    /// references. Returns the key.
    pub fn register_texture(&mut self, key: String, bytes: &[u8]) -> Result<(), WasmError> {
        if key.trim().is_empty() {
            return Err(EidolonError::invalid_value("texture key must not be empty").into());
        }
        self.textures.insert(key, bytes.to_vec());
        Ok(())
    }

    /// Replace the whole scene from a `SceneSpec` given as a JSON string or a plain object.
    ///
    /// Every `texture` reference must already be staged with `registerTexture`. The camera,
    /// background and characters are rebuilt; the current canvas size and background fit are
    /// kept.
    pub fn load_scene(&mut self, spec: JsValue) -> Result<(), WasmError> {
        let spec = parse_scene_spec(&spec)?;
        spec.validate()?;

        let canvas_size = self.scene.canvas_size();
        let mut next = CanvasScene::new(canvas_size);

        if let Some(camera) = &spec.camera {
            let mut cam = Camera {
                yaw: camera.yaw,
                pitch: camera.pitch,
                scale: camera.zoom,
                target: camera.target,
                projection: camera.projection,
            };
            if let Some(view) = camera.view_preset {
                cam.set_view_preset(view);
            }
            next.scene_mut().camera = cam;
            next.choose_camera();
        }

        let mut background = None;
        if let Some(spec_background) = &spec.background {
            background = Some(background_record_from_spec(spec_background));
            let loaded = self.load_background_from_spec(spec_background)?;
            next.set_background(Some(loaded));
        }

        let mut skin_keys = HashMap::new();
        let mut equipment_keys = HashMap::new();
        for spec_character in &spec.characters {
            let bytes = self.resolve_texture(&spec_character.texture)?;
            let body = self
                .inner
                .load_body_from_memory(bytes, spec_character.skin_type)?;
            let mut character = Character::from_body(body);
            character.position = spec_character.position;
            character.rotation = spec_character.rotation;
            character.nametag = spec_character.nametag.clone();
            character.body_visibility = body_visibility_from_spec(&spec_character.visibility);

            if let Some(equipment) = &spec_character.back_equipment {
                let equipment_bytes = self.resolve_texture(&equipment.texture)?;
                let atlas = self
                    .inner
                    .load_back_equipment_atlas_from_memory(equipment_bytes)?;
                character.equip(BackEquipment::new(atlas, equipment.kind));
            }

            let id = next.add(character);
            next.animate(
                id,
                spec_character.posture,
                spec_character.posture.representative_time(),
            )?;
            next.set_loop_mode(id, spec_character.loop_mode)?;

            skin_keys.insert(id, spec_character.texture.clone());
            if let Some(equipment) = &spec_character.back_equipment {
                equipment_keys.insert(id, (equipment.texture.clone(), equipment.kind));
            }
        }

        self.scene = next;
        self.skin_keys = skin_keys;
        self.equipment_keys = equipment_keys;
        self.background = background;
        Ok(())
    }

    /// Serialize the current scene to a `SceneSpec` JSON string.
    ///
    /// Texture references are the keys staged via `registerTexture` (or the auto-generated keys
    /// used by `addCharacter`), so the result round-trips through `loadScene` as long as the
    /// texture table is unchanged.
    pub fn to_scene_spec(&self) -> Result<String, WasmError> {
        let scene = self.scene.scene();
        let camera = &scene.camera;
        let (width, height) = self.scene.canvas_size();

        let mut characters = Vec::new();
        for entry in scene.iter() {
            let id = entry.id();
            let character = entry.character();
            let skin_key = self.skin_keys.get(&id).cloned().ok_or_else(|| {
                EidolonError::invalid_state("character has no registered skin texture")
            })?;
            let body = character
                .body()
                .ok_or_else(|| EidolonError::invalid_state("character has no body"))?;
            let posture = scene.preset(id)?;
            let loop_mode = self.scene.loop_mode(id)?;
            let back_equipment = self
                .equipment_keys
                .get(&id)
                .map(|(key, kind)| serde_json::json!({ "texture": key, "kind": kind.as_str() }));
            characters.push(serde_json::json!({
                "id": id.to_string(),
                "texture": skin_key,
                "skinType": body.skin_type().as_str(),
                "posture": posture.as_str(),
                "loopMode": loop_mode.as_str(),
                "visibility": body_visibility_json(&character.body_visibility),
                "backEquipment": back_equipment,
                "nametag": character.nametag,
                "position": [character.position[0], character.position[1], character.position[2]],
                "rotation": [character.rotation[0], character.rotation[1], character.rotation[2]],
            }));
        }

        let background = match &self.background {
            None => serde_json::Value::Null,
            Some(BackgroundRecord::Color(color)) => serde_json::json!({ "color": color }),
            Some(BackgroundRecord::Image { key, fit }) => {
                serde_json::json!({ "image": { "texture": key, "fit": fit.as_str() } })
            }
            Some(BackgroundRecord::Panorama { key }) => serde_json::json!({ "panorama": key }),
        };

        let spec = serde_json::json!({
            "viewport": { "width": width, "height": height },
            "camera": {
                "target": camera.target,
                "yaw": camera.yaw,
                "pitch": camera.pitch,
                "zoom": camera.scale,
                "projection": camera.projection.as_str(),
            },
            "background": background,
            "characters": characters,
        });

        Ok(serde_json::to_string(&spec).expect("scene spec serializes to JSON"))
    }

    // ── Characters ──

    /// Add a character from skin PNG bytes and return its ID. `skinType` is `"classic"` (4px
    /// arms) or `"slim"` (3px arms). The character starts with the `"idle"` posture.
    ///
    /// Until a camera method (`setCamera`, `setViewPreset`, `setOrthographicView` or
    /// `setPerspectiveView`) is called, this also fits all characters into the canvas.
    #[wasm_bindgen(js_name = addCharacter)]
    pub fn add_character(&mut self, skin_bytes: &[u8], skin_type: &str) -> Result<u32, WasmError> {
        let skin_type = parse_skin_type(skin_type)?;
        let body = self.inner.load_body_from_memory(skin_bytes, skin_type)?;
        let key = self.stage_texture("skin", skin_bytes);
        let id = self.scene.add(Character::from_body(body));
        self.skin_keys.insert(id, key);
        log::info!("Added character {id}");
        Ok(id.raw() as u32)
    }

    /// Remove a character. The camera stays as it is.
    #[wasm_bindgen(js_name = removeCharacter)]
    pub fn remove_character(&mut self, id: u32) -> Result<(), WasmError> {
        let id = character_id(id);
        self.scene.remove(id)?;
        self.skin_keys.remove(&id);
        self.equipment_keys.remove(&id);
        log::info!("Removed character {id}");
        Ok(())
    }

    /// Remove all characters. IDs start over, and the next `addCharacter` fits the camera again.
    #[wasm_bindgen(js_name = clearCharacters)]
    pub fn clear_characters(&mut self) {
        self.scene.clear();
        self.skin_keys.clear();
        self.equipment_keys.clear();
        log::info!("Cleared all characters");
    }

    /// Number of characters in the scene.
    #[wasm_bindgen(js_name = getCharacterCount)]
    pub fn get_character_count(&self) -> u32 {
        self.scene.len() as u32
    }

    /// Replace a character's skin and arm width.
    #[wasm_bindgen(js_name = setCharacterSkin)]
    pub fn set_character_skin(
        &mut self,
        id: u32,
        skin_bytes: &[u8],
        skin_type: &str,
    ) -> Result<(), WasmError> {
        let skin_type = parse_skin_type(skin_type)?;
        let body = self.inner.load_body_from_memory(skin_bytes, skin_type)?;
        let key = self.stage_texture("skin", skin_bytes);
        self.scene
            .character_mut(character_id(id))?
            .attach_body(body);
        self.skin_keys.insert(character_id(id), key);
        Ok(())
    }

    /// Give a character a cape from PNG bytes, replacing any cape or elytra.
    #[wasm_bindgen(js_name = setCharacterCape)]
    pub fn set_character_cape(&mut self, id: u32, cape_bytes: &[u8]) -> Result<(), WasmError> {
        self.equip(id, cape_bytes, BackEquipmentKind::Cape)
    }

    /// Remove a character's cape or elytra.
    #[wasm_bindgen(js_name = clearCharacterCape)]
    pub fn clear_character_cape(&mut self, id: u32) -> Result<(), WasmError> {
        let _ = self.scene.character_mut(character_id(id))?.unequip();
        self.equipment_keys.remove(&character_id(id));
        Ok(())
    }

    /// Give a character elytra from PNG bytes, replacing any cape or elytra.
    #[wasm_bindgen(js_name = setCharacterElytra)]
    pub fn set_character_elytra(&mut self, id: u32, elytra_bytes: &[u8]) -> Result<(), WasmError> {
        self.equip(id, elytra_bytes, BackEquipmentKind::Elytra)
    }

    /// Remove a character's cape or elytra.
    #[wasm_bindgen(js_name = clearCharacterElytra)]
    pub fn clear_character_elytra(&mut self, id: u32) -> Result<(), WasmError> {
        self.clear_character_cape(id)
    }

    /// Set one body part's inner and outer visibility. `part` is `"head"`, `"body"`,
    /// `"right-arm"`, `"left-arm"`, `"right-leg"` or `"left-leg"`.
    #[wasm_bindgen(js_name = setCharacterPartVisibility)]
    pub fn set_character_part_visibility(
        &mut self,
        id: u32,
        part: &str,
        inner: bool,
        outer: bool,
    ) -> Result<(), WasmError> {
        let character = self.scene.character_mut(character_id(id))?;
        let part = parse_body_part(part)?;
        character.body_visibility.set_part(part, inner, outer);
        Ok(())
    }

    /// The full body-part visibility of a character, as a plain object
    /// `{ head: { inner, outer }, ... }`.
    #[wasm_bindgen(js_name = characterVisibility)]
    pub fn character_visibility(&self, id: u32) -> Result<JsValue, WasmError> {
        let character = self.scene.scene().get(character_id(id))?;
        let json = body_visibility_json(&character.body_visibility);
        js_sys::JSON::parse(&serde_json::to_string(&json).expect("visibility serializes"))
            .map_err(|_| EidolonError::invalid_state("failed to serialize visibility").into())
    }

    /// Set visibility for all inner/base meshes of a character.
    #[wasm_bindgen(js_name = setCharacterInnerLayersVisible)]
    pub fn set_character_inner_layers_visible(
        &mut self,
        id: u32,
        visible: bool,
    ) -> Result<(), WasmError> {
        let character = self.scene.character_mut(character_id(id))?;
        character.body_visibility.set_inner_layers(visible);
        Ok(())
    }

    /// Set visibility for all outer/overlay meshes of a character.
    #[wasm_bindgen(js_name = setCharacterOuterLayersVisible)]
    pub fn set_character_outer_layers_visible(
        &mut self,
        id: u32,
        visible: bool,
    ) -> Result<(), WasmError> {
        let character = self.scene.character_mut(character_id(id))?;
        character.body_visibility.set_outer_layers(visible);
        Ok(())
    }

    /// Set visibility for every body mesh of a character.
    #[wasm_bindgen(js_name = setCharacterAllPartsVisible)]
    pub fn set_character_all_parts_visible(
        &mut self,
        id: u32,
        visible: bool,
    ) -> Result<(), WasmError> {
        let character = self.scene.character_mut(character_id(id))?;
        character.body_visibility.set_all(visible);
        Ok(())
    }

    /// Set a character's world position. The camera stays as it is. Non-finite coordinates
    /// (`NaN`, `±Infinity`) are rejected with an error.
    #[wasm_bindgen(js_name = setCharacterPosition)]
    pub fn set_character_position(
        &mut self,
        id: u32,
        x: f32,
        y: f32,
        z: f32,
    ) -> Result<(), WasmError> {
        Ok(self
            .scene
            .set_character_position(character_id(id), [x, y, z])?)
    }

    /// Set a character's world rotation in degrees. Non-finite angles are rejected with an error.
    #[wasm_bindgen(js_name = setCharacterRotation)]
    pub fn set_character_rotation(
        &mut self,
        id: u32,
        rx: f32,
        ry: f32,
        rz: f32,
    ) -> Result<(), WasmError> {
        Ok(self
            .scene
            .set_character_rotation(character_id(id), [rx, ry, rz])?)
    }

    /// A character's current world position as a 3-element array `[x, y, z]`.
    #[wasm_bindgen(js_name = characterPosition)]
    pub fn character_position(&self, id: u32) -> Result<Vec<f32>, WasmError> {
        let position = self.scene.character_position(character_id(id))?;
        Ok(position.to_vec())
    }

    /// A character's current world rotation in degrees as a 3-element array `[x, y, z]`.
    #[wasm_bindgen(js_name = characterRotation)]
    pub fn character_rotation(&self, id: u32) -> Result<Vec<f32>, WasmError> {
        let rotation = self.scene.character_rotation(character_id(id))?;
        Ok(rotation.to_vec())
    }

    /// Move a character back to the world origin `(0, 0, 0)`.
    #[wasm_bindgen(js_name = resetCharacterPosition)]
    pub fn reset_character_position(&mut self, id: u32) -> Result<(), WasmError> {
        Ok(self
            .scene
            .set_character_position(character_id(id), [0.0, 0.0, 0.0])?)
    }

    /// Return a character to zero world rotation `(0, 0, 0)`.
    #[wasm_bindgen(js_name = resetCharacterRotation)]
    pub fn reset_character_rotation(&mut self, id: u32) -> Result<(), WasmError> {
        Ok(self
            .scene
            .set_character_rotation(character_id(id), [0.0, 0.0, 0.0])?)
    }

    /// Pan a character along the camera's view plane so it follows the cursor. `dx`/`dy` are
    /// viewport pixels (right, down), and `viewportHeight` is the canvas height those pixels
    /// are measured against — CSS pixels in and CSS height out (or physical in both).
    #[wasm_bindgen(js_name = panCharacter)]
    pub fn pan_character(
        &mut self,
        id: u32,
        dx: f32,
        dy: f32,
        viewport_height: u32,
    ) -> Result<(), WasmError> {
        Ok(self
            .scene
            .pan_character(character_id(id), dx, dy, viewport_height)?)
    }

    /// Set a character's nametag. A missing or blank `name` removes it; `seeThrough` keeps its
    /// occluded pixels visible at reduced opacity.
    #[wasm_bindgen(js_name = setCharacterNametag)]
    pub fn set_character_nametag(
        &mut self,
        id: u32,
        name: Option<String>,
        see_through: bool,
    ) -> Result<(), WasmError> {
        let character = self.scene.character_mut(character_id(id))?;
        character.nametag = name.filter(|name| !name.trim().is_empty());
        character.nametag_see_through = see_through;
        Ok(())
    }

    /// A character's current nametag, or `null` when it has none.
    #[wasm_bindgen(js_name = nametag)]
    pub fn nametag(&self, id: u32) -> Result<Option<String>, WasmError> {
        Ok(self.scene.scene().get(character_id(id))?.nametag.clone())
    }

    // ── Animation ──

    /// Give a character the posture `"idle"`, `"walk"`, `"run"`, `"wave"` or `"fly"`: its
    /// animation continues from the frame that represents this action in a still image.
    ///
    /// This does not pause playback. The shared clock and the other characters are unaffected.
    #[wasm_bindgen(js_name = setCharacterPosture)]
    pub fn set_character_posture(&mut self, id: u32, posture: &str) -> Result<(), WasmError> {
        let preset = parse_preset(posture)?;
        Ok(self
            .scene
            .animate(character_id(id), preset, preset.representative_time())?)
    }

    /// Give a character the animation `"idle"`, `"walk"`, `"run"`, `"wave"` or `"fly"` from the
    /// start of its cycle.
    ///
    /// The shared clock and the other characters are unaffected.
    #[wasm_bindgen(js_name = setCharacterAnimation)]
    pub fn set_character_animation(&mut self, id: u32, animation: &str) -> Result<(), WasmError> {
        let preset = parse_preset(animation)?;
        Ok(self
            .scene
            .animate(character_id(id), preset, Duration::ZERO)?)
    }

    /// Repeat a character's animation (`true`, the default), or play it once and hold its last
    /// pose (`false`).
    #[wasm_bindgen(js_name = setCharacterAnimationLoop)]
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
        Ok(self.scene.set_loop_mode(character_id(id), loop_mode)?)
    }

    /// The loop mode of a character: `"loop"` or `"once"`.
    #[wasm_bindgen(js_name = loopMode)]
    pub fn loop_mode(&self, id: u32) -> Result<String, WasmError> {
        Ok(self.scene.loop_mode(character_id(id))?.as_str().to_string())
    }

    /// Advance the shared clock by a browser-provided frame delta in seconds.
    #[wasm_bindgen(js_name = advanceAnimation)]
    pub fn advance_animation(&mut self, delta_seconds: f64) -> Result<(), WasmError> {
        let delta = parse_seconds(delta_seconds)?;
        self.scene.update_clock(|clock| clock.advance(delta));
        Ok(())
    }

    /// Move the shared clock to a position in seconds.
    #[wasm_bindgen(js_name = seekAnimation)]
    pub fn seek_animation(&mut self, time_seconds: f64) -> Result<(), WasmError> {
        let time = parse_seconds(time_seconds)?;
        self.scene.update_clock(|clock| clock.seek_to(time));
        Ok(())
    }

    /// Start or pause playback of all characters.
    #[wasm_bindgen(js_name = setAnimationPlaying)]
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
    #[wasm_bindgen(js_name = setAnimationSpeed)]
    pub fn set_animation_speed(&mut self, speed: f32) {
        self.scene.update_clock(|clock| clock.set_speed(speed));
    }

    /// Current position of the shared clock in seconds. It grows without wrapping.
    #[wasm_bindgen(js_name = animationTime)]
    pub fn animation_time(&self) -> f64 {
        self.scene.clock().position().as_secs_f64()
    }

    /// Seconds after which every looping character is back at its starting pose. With one
    /// character, this is the length of its animation.
    #[wasm_bindgen(js_name = animationDuration)]
    pub fn animation_duration(&self) -> f64 {
        self.scene.cycle_duration().as_secs_f64()
    }

    /// Whether the shared clock is running.
    #[wasm_bindgen(js_name = animationPlaying)]
    pub fn animation_playing(&self) -> bool {
        self.scene.clock().is_playing()
    }

    /// Whether every character has played its animation once and holds its last pose. Never true
    /// while a character repeats its animation. The clock keeps running until it is paused.
    #[wasm_bindgen(js_name = animationFinished)]
    pub fn animation_finished(&self) -> bool {
        self.scene.is_finished()
    }

    /// Override a character's elytra pitch and opening angle in degrees.
    #[wasm_bindgen(js_name = setCharacterElytraAngles)]
    pub fn set_character_elytra_angles(
        &mut self,
        id: u32,
        pitch: f32,
        spread: f32,
    ) -> Result<(), WasmError> {
        Ok(self
            .scene
            .set_elytra_override(character_id(id), Some((pitch, spread)))?)
    }

    /// Remove a character's elytra override and return control to its animation.
    #[wasm_bindgen(js_name = resetCharacterElytraAngles)]
    pub fn reset_character_elytra_angles(&mut self, id: u32) -> Result<(), WasmError> {
        Ok(self.scene.set_elytra_override(character_id(id), None)?)
    }

    /// Current elytra pitch of a character in degrees.
    #[wasm_bindgen(js_name = elytraPitch)]
    pub fn elytra_pitch(&self, id: u32) -> Result<f32, WasmError> {
        Ok(self.scene.elytra_angles(character_id(id))?.0)
    }

    /// Current elytra opening angle of a character in degrees.
    #[wasm_bindgen(js_name = elytraSpread)]
    pub fn elytra_spread(&self, id: u32) -> Result<f32, WasmError> {
        Ok(self.scene.elytra_angles(character_id(id))?.1)
    }

    // ── Camera ──

    /// Switch to a named orthographic camera view, preserving zoom and target.
    #[wasm_bindgen(js_name = setViewPreset)]
    pub fn set_view_preset(&mut self, preset: &str) -> Result<(), WasmError> {
        let view = preset.parse::<ViewPreset>().map_err(|error| {
            EidolonError::invalid_value(format!("unknown view preset: '{preset}' ({error})"))
        })?;
        self.scene.choose_camera().set_view_preset(view);
        Ok(())
    }

    /// Use orthographic projection with the current orbit, zoom and target.
    #[wasm_bindgen(js_name = setOrthographicView)]
    pub fn set_orthographic_view(&mut self) {
        self.scene.choose_camera().projection = Projection::Orthographic;
    }

    /// Re-enable the perspective lens without changing camera angles, zoom or target.
    #[wasm_bindgen(js_name = setPerspectiveView)]
    pub fn set_perspective_view(&mut self) {
        self.scene.choose_camera().projection = Projection::Perspective;
    }

    /// Current camera yaw and pitch, in degrees.
    #[wasm_bindgen(js_name = cameraAngles)]
    pub fn camera_angles(&self) -> Vec<f32> {
        let camera = self.scene.camera();
        vec![camera.yaw, camera.pitch]
    }

    /// Current camera zoom. After automatic framing, this is the zoom that fits all characters.
    #[wasm_bindgen(js_name = cameraScale)]
    pub fn camera_scale(&self) -> f32 {
        self.scene.camera().scale
    }

    /// The camera's lens mode: `"perspective"` or `"orthographic"`.
    #[wasm_bindgen(js_name = projection)]
    pub fn projection(&self) -> String {
        self.scene.camera().projection.as_str().to_string()
    }

    /// Re-frame all characters with the current canvas aspect ratio, restoring the auto-framed
    /// zoom and target.
    #[wasm_bindgen(js_name = frameCamera)]
    pub fn frame_camera(&mut self) {
        self.scene.frame_camera();
    }

    /// Set camera orbit without changing its projection or target. `yaw`/`pitch` in degrees, `scale` > 0 (higher = closer).
    #[wasm_bindgen(js_name = setCamera)]
    pub fn set_camera(&mut self, yaw: f32, pitch: f32, scale: f32) {
        let camera = self.scene.choose_camera();
        camera.yaw = yaw;
        camera.pitch = pitch;
        camera.scale = scale;
    }

    /// Orbit the camera by a pointer drag `(dx right, dy down)` in pixels, clamped by core.
    #[wasm_bindgen(js_name = orbit)]
    pub fn orbit(&mut self, dx: f32, dy: f32) -> Result<(), WasmError> {
        Ok(self.scene.orbit(dx, dy)?)
    }

    /// Multiply the camera's lens zoom by `factor`, clamped to the core zoom range.
    #[wasm_bindgen(js_name = zoom)]
    pub fn zoom(&mut self, factor: f32) -> Result<(), WasmError> {
        Ok(self.scene.zoom(factor)?)
    }

    /// Pan the camera target by a pointer drag `(dx right, dy down)` in pixels.
    #[wasm_bindgen(js_name = panCamera)]
    pub fn pan_camera(&mut self, dx: f32, dy: f32, viewport_height: u32) -> Result<(), WasmError> {
        Ok(self.scene.pan_camera(dx, dy, viewport_height)?)
    }

    // ── Background ──

    /// Set background clear color. `r`,`g`,`b`,`a` in 0.0-1.0 range.
    /// Default is transparent black `(0,0,0,0)`.
    #[wasm_bindgen(js_name = setBackground)]
    pub fn set_background(&mut self, r: f64, g: f64, b: f64, a: f64) {
        self.inner.set_clear_color(r, g, b, a);
    }

    /// Load a 2D background image (PNG/JPEG/WebP/…) composited behind the scene.
    #[wasm_bindgen(js_name = setBackgroundImage)]
    pub fn set_background_image(&mut self, bytes: &[u8]) -> Result<(), WasmError> {
        guard_background_bytes(bytes, "background image")?;
        let key = self.stage_texture("background", bytes);
        let background = self.inner.load_background_image_from_memory(bytes)?;
        let fit = self.scene.background_fit();
        self.scene.set_background(Some(background));
        self.background = Some(BackgroundRecord::Image { key, fit });
        log::info!("Background image loaded");
        Ok(())
    }

    /// Load an equirectangular panorama/skybox that follows the camera rotation.
    #[wasm_bindgen(js_name = setPanorama)]
    pub fn set_panorama(&mut self, bytes: &[u8]) -> Result<(), WasmError> {
        guard_background_bytes(bytes, "panorama")?;
        let key = self.stage_texture("background", bytes);
        let background = self.inner.load_panorama_from_memory(bytes)?;
        self.scene.set_background(Some(background));
        self.background = Some(BackgroundRecord::Panorama { key });
        log::info!("Panorama loaded");
        Ok(())
    }

    /// Remove any background image/panorama, leaving the current backdrop color.
    #[wasm_bindgen(js_name = clearBackground)]
    pub fn clear_background(&mut self) {
        self.scene.set_background(None);
        self.background = None;
        log::info!("Background cleared");
    }

    /// Set how the background image fills the viewport: "cover", "contain", or "stretch".
    #[wasm_bindgen(js_name = setBackgroundFit)]
    pub fn set_background_fit(&mut self, fit: &str) -> Result<(), WasmError> {
        let fit: BackgroundFit = fit.parse().map_err(|_| {
            EidolonError::invalid_value(format!(
                "unknown background fit: '{fit}' (expected cover, contain, or stretch)"
            ))
        })?;
        self.scene.set_background_fit(fit);
        if let Some(BackgroundRecord::Image { fit: image_fit, .. }) = &mut self.background {
            *image_fit = fit;
        }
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
    #[wasm_bindgen(js_name = captureFrame)]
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
    #[wasm_bindgen(js_name = renderFrame)]
    pub fn render_frame(&self) -> Result<(), WasmError> {
        Ok(self.inner.render_scene_frame(self.scene.renderable()?)?)
    }
}

impl CanvasRenderer {
    fn stage_texture(&mut self, prefix: &str, bytes: &[u8]) -> String {
        let key = format!("{prefix}:{}", self.next_texture);
        self.next_texture += 1;
        self.textures.insert(key.clone(), bytes.to_vec());
        key
    }

    fn resolve_texture(&self, key: &TextureRef) -> Result<&[u8], EidolonError> {
        self.textures.get(key).map(Vec::as_slice).ok_or_else(|| {
            EidolonError::not_found(format!(
                "texture '{key}' is not registered; call registerTexture first"
            ))
        })
    }

    fn equip(&mut self, id: u32, bytes: &[u8], kind: BackEquipmentKind) -> Result<(), WasmError> {
        let key = self.stage_texture("equipment", bytes);
        let atlas = self.inner.load_back_equipment_atlas_from_memory(bytes)?;
        let character = self.scene.character_mut(character_id(id))?;
        character.equip(BackEquipment::new(atlas, kind));
        self.equipment_keys.insert(character_id(id), (key, kind));
        Ok(())
    }

    fn load_background_from_spec(&self, spec: &BackgroundSpec) -> Result<Background, EidolonError> {
        if let Some(color) = spec.color {
            return Ok(Background::Color(color));
        }
        if let Some(image) = &spec.image {
            let bytes = self.resolve_texture(&image.texture)?;
            return Ok(self
                .inner
                .load_background_image_from_memory(bytes)?
                .with_fit(image.fit));
        }
        if let Some(panorama) = &spec.panorama {
            let bytes = self.resolve_texture(panorama)?;
            return Ok(self.inner.load_panorama_from_memory(bytes)?);
        }
        Err(EidolonError::invalid_value(
            "background must specify color, image, or panorama",
        ))
    }
}

fn background_record_from_spec(spec: &BackgroundSpec) -> BackgroundRecord {
    if let Some(color) = spec.color {
        BackgroundRecord::Color(color)
    } else if let Some(image) = &spec.image {
        BackgroundRecord::Image {
            key: image.texture.clone(),
            fit: image.fit,
        }
    } else {
        BackgroundRecord::Panorama {
            key: spec
                .panorama
                .clone()
                .expect("background presence validated"),
        }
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
