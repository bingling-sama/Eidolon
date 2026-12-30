//! Serializable scene specification: the single source of truth for how a scene
//! is described across every entry point (CLI, WASM, server).
//!
//! `SceneSpec` carries viewport, camera, background, and characters. Textures are
//! referenced by an opaque [`TextureRef`] key; the entry point resolves the key to
//! bytes through [`TextureResolver`], and core handles decode/classify/upload.
//!
//! The whole module is gated behind the `serde` feature so pure-render consumers
//! do not pay for `serde`/`schemars`. Serialization uses camelCase field names and
//! kebab-case enum values (the external protocol), and every level rejects unknown
//! fields.

use std::collections::HashSet;

use serde::{Deserialize, Serialize};

use crate::animation::{AnimationPreset, LoopMode};
use crate::back_equipment::{BackEquipment, BackEquipmentKind};
use crate::background::{Background, BackgroundFit};
use crate::body::SkinType;
use crate::camera::{Camera, Projection, ViewPreset};
use crate::character::Character;
use crate::error::EidolonError;
use crate::limits::{DEFAULT_FOV_DEG, MAX_IMAGE_DIMENSION, MAX_SCENE_CHARACTERS, ZOOM_RANGE};
use crate::renderer::Renderer;
use crate::scene::Scene;
use crate::visibility::BodyVisibility;

/// An opaque reference to a texture. The entry point resolves it to bytes via
/// [`TextureResolver`]; core never interprets the key itself.
pub type TextureRef = String;

/// Resolves a [`TextureRef`] into raw image bytes.
///
/// Each entry point provides its own implementation: the CLI maps keys to file
/// paths, the server maps them to texture targets (URL/upload), and WASM maps them
/// to an in-memory bytes table. Resolution failures return [`EidolonError`].
pub trait TextureResolver {
    fn resolve(&self, key: &TextureRef) -> Result<Vec<u8>, EidolonError>;
}

/// Output image dimensions, in pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
#[non_exhaustive]
pub struct Viewport {
    pub width: u32,
    pub height: u32,
}

impl Viewport {
    pub fn new(width: u32, height: u32) -> Self {
        Self { width, height }
    }
}

impl Default for Viewport {
    fn default() -> Self {
        Self {
            width: 800,
            height: 600,
        }
    }
}

/// Partial [`Viewport`] override: a `Some` side replaces the corresponding viewport side, `None`
/// leaves it unchanged. Lets a caller name only `--width` or only `--height` without clobbering the
/// other side from a scene config.
#[derive(Debug, Clone, Default, PartialEq)]
#[non_exhaustive]
pub struct ViewportOverrides {
    pub width: Option<u32>,
    pub height: Option<u32>,
}

impl ViewportOverrides {
    /// Build a partial viewport override from optionally-set sides.
    pub fn new(width: Option<u32>, height: Option<u32>) -> Self {
        Self { width, height }
    }
}

/// The camera framing a scene. `None` on [`SceneSpec`] means "auto-frame".
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
#[non_exhaustive]
pub struct CameraSpec {
    /// Look-at target center in world coordinates.
    #[serde(default)]
    pub target: Option<[f32; 3]>,
    /// Orbit yaw around the look-at target (degrees).
    #[serde(default)]
    pub yaw: Option<f32>,
    /// Orbit pitch (degrees).
    #[serde(default)]
    pub pitch: Option<f32>,
    /// Lens zoom / magnification at the target plane.
    #[serde(default)]
    pub zoom: Option<f32>,
    /// Lens mode.
    #[serde(default)]
    pub projection: Option<Projection>,
    /// A named orthographic view; applied before any explicit `yaw`/`pitch`.
    #[serde(default)]
    pub view_preset: Option<ViewPreset>,
}

impl CameraSpec {
    fn validate(&self) -> Result<(), EidolonError> {
        if let Some(target) = &self.target {
            if !target.iter().all(|value| value.is_finite()) {
                return Err(EidolonError::invalid_value_in(
                    "camera.target",
                    "target must be finite",
                ));
            }
        }
        if let Some(yaw) = self.yaw {
            if !yaw.is_finite() {
                return Err(EidolonError::invalid_value_in(
                    "camera.yaw",
                    "yaw must be finite",
                ));
            }
        }
        if let Some(pitch) = self.pitch {
            if !pitch.is_finite() {
                return Err(EidolonError::invalid_value_in(
                    "camera.pitch",
                    "pitch must be finite",
                ));
            }
        }
        if let Some(zoom) = self.zoom {
            if !zoom.is_finite() || !ZOOM_RANGE.contains(&zoom) {
                return Err(EidolonError::invalid_value_in(
                    "camera.zoom",
                    format!("zoom must be within {ZOOM_RANGE:?}"),
                ));
            }
        }
        Ok(())
    }
}

/// The scene background. Exactly one of `color`, `image`, or `panorama` must be
/// present; [`BackgroundSpec::validate`] enforces this.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
#[non_exhaustive]
pub struct BackgroundSpec {
    /// Solid clear color (RGBA, 0.0–1.0).
    #[serde(default)]
    pub color: Option<[f64; 4]>,
    /// A 2D image composited over the backdrop with a fit mode.
    #[serde(default)]
    pub image: Option<BackgroundImageSpec>,
    /// An equirectangular panorama.
    #[serde(default)]
    pub panorama: Option<TextureRef>,
}

impl BackgroundSpec {
    fn validate(&self) -> Result<(), EidolonError> {
        let present = [
            self.color.is_some(),
            self.image.is_some(),
            self.panorama.is_some(),
        ]
        .into_iter()
        .filter(|present| *present)
        .count();
        if present != 1 {
            return Err(EidolonError::invalid_value_in(
                "background",
                "exactly one of color, image, or panorama must be set",
            ));
        }
        if let Some(color) = &self.color {
            if !color
                .iter()
                .all(|value| value.is_finite() && (0.0..=1.0).contains(value))
            {
                return Err(EidolonError::invalid_value_in(
                    "background.color",
                    "color components must be finite and within 0.0..=1.0",
                ));
            }
        }
        if let Some(image) = &self.image {
            image.validate()?;
        }
        if let Some(panorama) = &self.panorama {
            if panorama.is_empty() {
                return Err(EidolonError::invalid_value_in(
                    "background.panorama",
                    "panorama texture reference must not be empty",
                ));
            }
        }
        Ok(())
    }
}

/// A 2D background image and how it fills the viewport.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
#[non_exhaustive]
pub struct BackgroundImageSpec {
    pub texture: TextureRef,
    pub fit: BackgroundFit,
}

impl BackgroundImageSpec {
    fn validate(&self) -> Result<(), EidolonError> {
        if self.texture.is_empty() {
            return Err(EidolonError::invalid_value_in(
                "background.image.texture",
                "texture reference must not be empty",
            ));
        }
        Ok(())
    }
}

/// A back-equipment atlas and the geometry used to present it (cape or elytra).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
#[non_exhaustive]
pub struct BackEquipmentSpec {
    pub texture: TextureRef,
    pub kind: BackEquipmentKind,
}

impl BackEquipmentSpec {
    fn validate(&self) -> Result<(), EidolonError> {
        if self.texture.is_empty() {
            return Err(EidolonError::invalid_value_in(
                "backEquipment.texture",
                "texture reference must not be empty",
            ));
        }
        Ok(())
    }
}

/// One character's appearance and scene state.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
#[non_exhaustive]
pub struct CharacterSpec {
    /// Stable, caller-chosen identifier. Must be unique within a scene when set.
    #[serde(default)]
    pub id: Option<String>,
    /// The skin atlas.
    pub texture: TextureRef,
    /// Arm geometry selection.
    #[serde(default)]
    pub skin_type: SkinType,
    /// The procedural animation to play.
    #[serde(default)]
    pub animation: AnimationPreset,
    /// Whether the animation repeats or holds its last pose.
    #[serde(default)]
    pub loop_mode: LoopMode,
    /// Per-part inner/outer mesh visibility.
    #[serde(default)]
    pub visibility: BodyVisibility,
    /// Optional cape or elytra atlas.
    #[serde(default)]
    pub back_equipment: Option<BackEquipmentSpec>,
    /// Optional player name rendered above the character.
    #[serde(default)]
    pub nametag: Option<String>,
    /// Hide nametag pixels that are behind scene geometry.
    #[serde(default)]
    pub nametag_see_through: bool,
    /// World-space translation.
    #[serde(default)]
    pub position: [f32; 3],
    /// World-space rotation in degrees (Euler X, then Y, then Z).
    #[serde(default)]
    pub rotation: [f32; 3],
}

impl CharacterSpec {
    /// A character with all-defaults except its skin, ready to be refined.
    pub fn new(texture: impl Into<TextureRef>) -> Self {
        Self {
            id: None,
            texture: texture.into(),
            skin_type: SkinType::Classic,
            animation: AnimationPreset::Idle,
            loop_mode: LoopMode::Loop,
            visibility: BodyVisibility::default(),
            back_equipment: None,
            nametag: None,
            nametag_see_through: false,
            position: [0.0, 0.0, 0.0],
            rotation: [0.0, 0.0, 0.0],
        }
    }

    fn apply_overrides(&mut self, overrides: CharacterSpecOverrides) {
        if let Some(texture) = overrides.texture {
            self.texture = texture;
        }
        if let Some(skin_type) = overrides.skin_type {
            self.skin_type = skin_type;
        }
        if let Some(animation) = overrides.animation {
            self.animation = animation;
        }
        if let Some(loop_mode) = overrides.loop_mode {
            self.loop_mode = loop_mode;
        }
        if let Some(visibility) = overrides.visibility {
            self.visibility = visibility;
        }
        if let Some(back_equipment) = overrides.back_equipment {
            self.back_equipment = Some(back_equipment);
        }
        if let Some(nametag) = overrides.nametag {
            self.nametag = Some(nametag);
        }
        if let Some(see_through) = overrides.nametag_see_through {
            self.nametag_see_through = see_through;
        }
        if let Some(position) = overrides.position {
            self.position = position;
        }
        if let Some(rotation) = overrides.rotation {
            self.rotation = rotation;
        }
    }

    fn validate(&self) -> Result<(), EidolonError> {
        if self.texture.is_empty() {
            return Err(EidolonError::invalid_value_in(
                "characters.texture",
                "texture reference must not be empty",
            ));
        }
        if let Some(id) = &self.id {
            if id.is_empty() {
                return Err(EidolonError::invalid_value_in(
                    "characters.id",
                    "character id must not be empty",
                ));
            }
        }
        if !self.position.iter().all(|value| value.is_finite()) {
            return Err(EidolonError::invalid_value_in(
                "characters.position",
                "position must be finite",
            ));
        }
        if !self.rotation.iter().all(|value| value.is_finite()) {
            return Err(EidolonError::invalid_value_in(
                "characters.rotation",
                "rotation must be finite",
            ));
        }
        if let Some(back_equipment) = &self.back_equipment {
            back_equipment.validate()?;
        }
        Ok(())
    }
}

/// The single serializable scene description shared by every entry point.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
#[non_exhaustive]
pub struct SceneSpec {
    /// Output image dimensions.
    #[serde(default)]
    pub viewport: Viewport,
    /// Camera framing. `None` means auto-frame from the characters.
    #[serde(default)]
    pub camera: Option<CameraSpec>,
    /// Optional background.
    #[serde(default)]
    pub background: Option<BackgroundSpec>,
    /// The characters to render, in draw order.
    pub characters: Vec<CharacterSpec>,
}

impl SceneSpec {
    /// A single-character scene with default framing, background, and character state.
    pub fn single_skin(texture: impl Into<TextureRef>, viewport: Viewport) -> Self {
        Self {
            viewport,
            camera: None,
            background: None,
            characters: vec![CharacterSpec::new(texture)],
        }
    }

    /// Validate ranges, finiteness, mutual exclusions, and referential integrity.
    ///
    /// Texture bytes themselves are not resolved here (that needs a
    /// [`TextureResolver`]); this only checks the description is well-formed.
    pub fn validate(&self) -> Result<(), EidolonError> {
        let viewport = &self.viewport;
        if viewport.width == 0 || viewport.height == 0 {
            return Err(EidolonError::invalid_value_in(
                "viewport",
                "width and height must be greater than zero",
            ));
        }
        if viewport.width > MAX_IMAGE_DIMENSION || viewport.height > MAX_IMAGE_DIMENSION {
            return Err(EidolonError::invalid_value_in(
                "viewport",
                format!("dimensions must not exceed {MAX_IMAGE_DIMENSION}px"),
            ));
        }
        if self.characters.is_empty() {
            return Err(EidolonError::invalid_value(
                "a scene must contain at least one character",
            ));
        }
        if self.characters.len() > MAX_SCENE_CHARACTERS {
            return Err(EidolonError::invalid_value_in(
                "characters",
                format!("a scene may contain at most {MAX_SCENE_CHARACTERS} characters"),
            ));
        }
        if let Some(camera) = &self.camera {
            camera.validate()?;
        }
        if let Some(background) = &self.background {
            background.validate()?;
        }
        let mut seen_ids = HashSet::new();
        for character in &self.characters {
            character.validate()?;
            if let Some(id) = &character.id {
                if !seen_ids.insert(id.clone()) {
                    return Err(EidolonError::invalid_value_in(
                        "characters.id",
                        format!("duplicate character id '{id}'"),
                    ));
                }
            }
        }
        Ok(())
    }

    /// Merge entry-point overrides (CLI flags, HTTP query parameters) into this
    /// spec. This is the single merge rule: a `Some` field overwrites the spec,
    /// `None` leaves it unchanged.
    ///
    /// Character-level overrides apply to the first character (the entry layer
    /// describes a single character and rejects character flags combined with a
    /// multi-character config). Camera overrides create a default camera when the
    /// spec has none; a background override replaces the background entirely.
    pub fn with_overrides(mut self, overrides: SpecOverrides) -> Self {
        if let Some(viewport) = overrides.viewport {
            if let Some(width) = viewport.width {
                self.viewport.width = width;
            }
            if let Some(height) = viewport.height {
                self.viewport.height = height;
            }
        }
        self.camera = apply_camera_overrides(self.camera, overrides.camera);
        if let Some(background) = overrides.background {
            self.background = Some(background);
        }
        if let Some(first) = self.characters.first_mut() {
            first.apply_overrides(overrides.character);
        }
        self
    }
}

/// A [`Scene`] built from a [`SceneSpec`], retaining its source so it can be
/// exported back via [`LoadedScene::to_spec`].
pub struct LoadedScene {
    pub scene: Scene,
    source: SceneSpec,
}

impl LoadedScene {
    /// Build a [`Scene`] from `spec`, resolving texture references through
    /// `resolver` and uploading them through `renderer`. This is the single
    /// spec→scene path shared by every entry point.
    pub fn from_spec(
        spec: SceneSpec,
        renderer: &Renderer,
        resolver: &dyn TextureResolver,
    ) -> Result<Self, EidolonError> {
        let scene = build_scene(&spec, renderer, resolver)?;
        Ok(Self {
            scene,
            source: spec,
        })
    }

    /// Export the loaded scene back to a [`SceneSpec`], reflecting the current runtime state.
    ///
    /// Camera fields the source spec left unset stay unset (so a `None` camera still means
    /// "auto-frame"), while fields the source *did* set are refreshed from the runtime camera.
    /// Characters are re-emitted in runtime order with their current position, rotation,
    /// visibility, and nametag; characters removed from the scene no longer appear.
    pub fn to_spec(&self) -> SceneSpec {
        let mut spec = self.source.clone();
        spec.camera = self
            .source
            .camera
            .as_ref()
            .map(|source| camera_to_spec(&self.scene.camera, source));
        spec.characters = self.runtime_characters();
        spec
    }

    /// Rebuild the character list from the runtime scene. Each character keeps its source
    /// texture/skin/id, while position, rotation, visibility, nametag, animation, loop mode, and
    /// back equipment are taken from the live scene. A character added beyond the source list has
    /// no texture key to export, so it is skipped rather than producing a dangling reference.
    fn runtime_characters(&self) -> Vec<CharacterSpec> {
        self.scene
            .iter()
            .filter_map(|entry| {
                let mut spec = self
                    .source
                    .characters
                    .get(entry.id().raw() as usize)?
                    .clone();
                let character = entry.character();
                spec.position = character.position;
                spec.rotation = character.rotation;
                spec.visibility = character.body_visibility;
                spec.nametag = character.nametag.clone();
                spec.nametag_see_through = character.nametag_see_through;
                spec.animation = self.scene.preset(entry.id()).ok()?;
                spec.loop_mode = self.scene.loop_mode(entry.id()).ok()?;
                // If the runtime character has been unequipped, drop the exported back equipment
                // so re-loading doesn't resurrect the cape/elytra.
                spec.back_equipment = if character.back_equipment().is_some() {
                    spec.back_equipment
                } else {
                    None
                };
                Some(spec)
            })
            .collect()
    }
}

/// Build a single [`Character`] from a [`CharacterSpec`]: resolve and upload its skin, set its
/// placement/visibility/nametag, equip any back equipment, and pose it at the representative
/// frame. Shared by [`build_scene_with`] and the WASM bindings.
pub fn build_character(
    spec: &CharacterSpec,
    renderer: &Renderer,
    resolver: &dyn TextureResolver,
) -> Result<Character, EidolonError> {
    let skin = resolver.resolve(&spec.texture)?;
    let mut built = Character::from_body(renderer.load_body_from_memory(&skin, spec.skin_type)?);
    built.nametag = spec.nametag.clone();
    built.nametag_see_through = spec.nametag_see_through;
    built.position = spec.position;
    built.rotation = spec.rotation;
    built.body_visibility = spec.visibility;
    if let Some(back_equipment) = &spec.back_equipment {
        let atlas = resolver.resolve(&back_equipment.texture)?;
        let atlas = renderer.load_back_equipment_atlas_from_memory(&atlas)?;
        built.equip(BackEquipment::new(atlas, back_equipment.kind));
    }
    built.posture = spec.animation.sample(spec.animation.representative_time());
    Ok(built)
}

/// Materialize a [`SceneSpec`] into a [`Scene`], always auto-framing the camera first. Textures
/// are resolved through `resolver` to raw bytes and uploaded through `renderer`.
pub fn build_scene(
    spec: &SceneSpec,
    renderer: &Renderer,
    resolver: &dyn TextureResolver,
) -> Result<Scene, EidolonError> {
    build_scene_with(spec, renderer, resolver, true)
}

/// Materialize a [`SceneSpec`] into a [`Scene`]. When `auto_frame` is set, the camera is
/// auto-framed to the characters before [`apply_camera_spec`] is applied; otherwise it starts from
/// the default camera. This is the single spec→scene path every entry point shares.
pub fn build_scene_with(
    spec: &SceneSpec,
    renderer: &Renderer,
    resolver: &dyn TextureResolver,
    auto_frame: bool,
) -> Result<Scene, EidolonError> {
    let mut scene = Scene::new(Camera::default());

    for character in &spec.characters {
        let built = build_character(character, renderer, resolver)?;
        let representative = character.animation.representative_time();
        let id = scene.add_character(built);
        scene.switch(id, character.animation, representative)?;
        if character.loop_mode == LoopMode::Once {
            scene.set_loop_mode(id, LoopMode::Once)?;
        }
    }

    if let Some(background) = &spec.background {
        scene.background = Some(background_from_spec(background, renderer, resolver)?);
    }

    if auto_frame {
        let (width, height) = (spec.viewport.width, spec.viewport.height);
        let aspect = if width > 0 && height > 0 {
            width as f32 / height as f32
        } else {
            16.0 / 9.0
        };
        scene.auto_frame_camera(DEFAULT_FOV_DEG, aspect);
    }
    if let Some(camera_spec) = &spec.camera {
        apply_camera_spec(&mut scene.camera, camera_spec);
    }

    Ok(scene)
}

/// Apply a [`CameraSpec`] onto a base camera. The base is usually the auto-framed camera; a named
/// view preset is applied first, then each explicit field wins — matching `--view` before `--cam-*`.
pub fn apply_camera_spec(camera: &mut Camera, spec: &CameraSpec) {
    if let Some(preset) = spec.view_preset {
        camera.set_view_preset(preset);
    }
    if let Some(target) = spec.target {
        camera.target = target;
    }
    if let Some(yaw) = spec.yaw {
        camera.yaw = yaw;
    }
    if let Some(pitch) = spec.pitch {
        camera.pitch = pitch;
    }
    if let Some(zoom) = spec.zoom {
        camera.zoom = zoom;
    }
    if let Some(projection) = spec.projection {
        camera.projection = projection;
    }
}

/// Build a [`CameraSpec`] for the runtime camera, keeping the source spec's field shape: a field
/// the source left `None` stays `None` (so re-loading still auto-frames it), while a field the
/// source set is refreshed from the runtime camera.
fn camera_to_spec(camera: &Camera, source: &CameraSpec) -> CameraSpec {
    CameraSpec {
        target: source.target.map(|_| camera.target),
        yaw: source.yaw.map(|_| camera.yaw),
        pitch: source.pitch.map(|_| camera.pitch),
        zoom: source.zoom.map(|_| camera.zoom),
        projection: source.projection.map(|_| camera.projection),
        view_preset: source.view_preset,
    }
}

pub fn background_from_spec(
    spec: &BackgroundSpec,
    renderer: &Renderer,
    resolver: &dyn TextureResolver,
) -> Result<Background, EidolonError> {
    if let Some(color) = spec.color {
        return Ok(Background::Color(color));
    }
    if let Some(image) = &spec.image {
        let bytes = resolver.resolve(&image.texture)?;
        return Ok(renderer
            .load_background_image_from_memory(&bytes)?
            .with_fit(image.fit));
    }
    if let Some(panorama) = &spec.panorama {
        let bytes = resolver.resolve(panorama)?;
        return renderer.load_panorama_from_memory(&bytes);
    }
    Err(EidolonError::invalid_value(
        "background must have exactly one of color, image, or panorama",
    ))
}

fn apply_camera_overrides(
    base: Option<CameraSpec>,
    overrides: CameraSpecOverrides,
) -> Option<CameraSpec> {
    if overrides.is_empty() {
        return base;
    }
    let mut camera = base.unwrap_or_default();
    if let Some(target) = overrides.target {
        camera.target = Some(target);
    }
    if let Some(yaw) = overrides.yaw {
        camera.yaw = Some(yaw);
    }
    if let Some(pitch) = overrides.pitch {
        camera.pitch = Some(pitch);
    }
    if let Some(zoom) = overrides.zoom {
        camera.zoom = Some(zoom);
    }
    if let Some(projection) = overrides.projection {
        camera.projection = Some(projection);
    }
    if let Some(view_preset) = overrides.view_preset {
        camera.view_preset = Some(view_preset);
    }
    Some(camera)
}

/// Entry-point (CLI flag / HTTP query) overrides for a [`SceneSpec`].
///
/// Every field is `Option`; `Some` overwrites the corresponding spec field, `None`
/// leaves it unchanged. This is the only place the merge rule lives.
#[derive(Debug, Clone, Default, PartialEq)]
#[non_exhaustive]
pub struct SpecOverrides {
    pub viewport: Option<ViewportOverrides>,
    pub camera: CameraSpecOverrides,
    pub background: Option<BackgroundSpec>,
    pub character: CharacterSpecOverrides,
}

/// Camera override fields, mirroring [`CameraSpec`].
#[derive(Debug, Clone, Default, PartialEq)]
#[non_exhaustive]
pub struct CameraSpecOverrides {
    pub target: Option<[f32; 3]>,
    pub yaw: Option<f32>,
    pub pitch: Option<f32>,
    pub zoom: Option<f32>,
    pub projection: Option<Projection>,
    pub view_preset: Option<ViewPreset>,
}

impl CameraSpecOverrides {
    fn is_empty(&self) -> bool {
        self.target.is_none()
            && self.yaw.is_none()
            && self.pitch.is_none()
            && self.zoom.is_none()
            && self.projection.is_none()
            && self.view_preset.is_none()
    }
}

/// Character override fields, mirroring [`CharacterSpec`].
#[derive(Debug, Clone, Default, PartialEq)]
#[non_exhaustive]
pub struct CharacterSpecOverrides {
    pub texture: Option<TextureRef>,
    pub skin_type: Option<SkinType>,
    pub animation: Option<AnimationPreset>,
    pub loop_mode: Option<LoopMode>,
    pub visibility: Option<BodyVisibility>,
    pub back_equipment: Option<BackEquipmentSpec>,
    pub nametag: Option<String>,
    pub nametag_see_through: Option<bool>,
    pub position: Option<[f32; 3]>,
    pub rotation: Option<[f32; 3]>,
}

/// The JSON Schema for [`SceneSpec`], as generated by `schemars`.
pub fn scene_schema() -> schemars::schema::RootSchema {
    schemars::schema_for!(SceneSpec)
}

/// The JSON Schema for [`SceneSpec`], serialized to pretty JSON (no trailing
/// newline). Shared by the schema-generation example and the drift-check test so
/// both produce byte-identical output.
pub fn scene_schema_json() -> String {
    serde_json::to_string_pretty(&scene_schema()).expect("SceneSpec schema serializes to JSON")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::check::{CheckKind, Severity};
    use crate::output::{AnimationFormat, StaticFormat};
    use crate::visibility::{BodyPartId, PartVisibility};

    #[test]
    fn apply_camera_spec_applies_view_preset_then_explicit_fields() {
        // A view preset sets yaw/pitch, then explicit fields override only what they name.
        let mut camera = Camera::default();
        apply_camera_spec(
            &mut camera,
            &CameraSpec {
                view_preset: Some(ViewPreset::Left),
                yaw: Some(42.0),
                ..CameraSpec::default()
            },
        );
        // viewPreset(Left) sets yaw=270, pitch=90; explicit yaw=42 overrides only yaw.
        assert_eq!(camera.yaw, 42.0);
        assert_eq!(camera.pitch, 90.0);
        // Unset fields keep the base camera's defaults.
        assert_eq!(camera.zoom, Camera::default().zoom);
    }

    #[test]
    fn apply_camera_spec_with_only_yaw_leaves_other_fields() {
        let mut camera = Camera::default();
        apply_camera_spec(
            &mut camera,
            &CameraSpec {
                yaw: Some(200.0),
                ..CameraSpec::default()
            },
        );
        assert_eq!(camera.yaw, 200.0);
        assert_eq!(camera.pitch, Camera::default().pitch);
        assert_eq!(camera.zoom, Camera::default().zoom);
        assert_eq!(camera.target, Camera::default().target);
    }

    fn character(texture: &str) -> CharacterSpec {
        CharacterSpec {
            id: None,
            texture: texture.to_owned(),
            skin_type: SkinType::Classic,
            animation: AnimationPreset::Idle,
            loop_mode: LoopMode::Loop,
            visibility: BodyVisibility::default(),
            back_equipment: None,
            nametag: None,
            nametag_see_through: false,
            position: [0.0, 0.0, 0.0],
            rotation: [0.0, 0.0, 0.0],
        }
    }

    fn scene() -> SceneSpec {
        SceneSpec {
            viewport: Viewport {
                width: 800,
                height: 600,
            },
            camera: None,
            background: None,
            characters: vec![character("skin:a")],
        }
    }

    // ── Roundtrip ──

    #[test]
    fn roundtrip_minimal_scene() {
        let spec = scene();
        let json = serde_json::to_string(&spec).unwrap();
        let parsed: SceneSpec = serde_json::from_str(&json).unwrap();
        assert_eq!(parsed, spec);
    }

    #[test]
    fn roundtrip_full_scene_preserves_enums_zero_false_none_and_arrays() {
        let spec = SceneSpec {
            viewport: Viewport {
                width: 1920,
                height: 1080,
            },
            camera: Some(CameraSpec {
                target: Some([1.0, 2.0, 3.0]),
                yaw: Some(45.0),
                pitch: Some(30.0),
                zoom: Some(0.0),
                projection: Some(Projection::Orthographic),
                view_preset: Some(ViewPreset::Isometric),
            }),
            background: Some(BackgroundSpec {
                color: Some([0.0, 0.5, 1.0, 1.0]),
                image: None,
                panorama: None,
            }),
            characters: vec![
                CharacterSpec {
                    id: Some("steve".to_owned()),
                    texture: "skin:steve".to_owned(),
                    skin_type: SkinType::Slim,
                    animation: AnimationPreset::Fly,
                    loop_mode: LoopMode::Once,
                    visibility: BodyVisibility {
                        head: PartVisibility {
                            inner: false,
                            outer: true,
                        },
                        ..BodyVisibility::default()
                    },
                    back_equipment: Some(BackEquipmentSpec {
                        texture: "cape:turtle".to_owned(),
                        kind: BackEquipmentKind::Elytra,
                    }),
                    nametag: Some("Steve".to_owned()),
                    nametag_see_through: false,
                    position: [-1.5, 0.0, 2.5],
                    rotation: [0.0, 90.0, 0.0],
                },
                character("skin:alex"),
            ],
        };
        let json = serde_json::to_string(&spec).unwrap();
        let parsed: SceneSpec = serde_json::from_str(&json).unwrap();
        assert_eq!(parsed, spec);
    }

    #[test]
    fn enums_serialize_to_canonical_kebab_case() {
        assert_eq!(serde_json::to_string(&SkinType::Slim).unwrap(), "\"slim\"");
        assert_eq!(
            serde_json::to_string(&AnimationPreset::Walk).unwrap(),
            "\"walk\""
        );
        assert_eq!(serde_json::to_string(&LoopMode::Once).unwrap(), "\"once\"");
        assert_eq!(
            serde_json::to_string(&BodyPartId::RightArm).unwrap(),
            "\"right-arm\""
        );
        assert_eq!(
            serde_json::to_string(&Projection::Orthographic).unwrap(),
            "\"orthographic\""
        );
        assert_eq!(
            serde_json::to_string(&ViewPreset::Isometric).unwrap(),
            "\"isometric\""
        );
        assert_eq!(
            serde_json::to_string(&BackgroundFit::Contain).unwrap(),
            "\"contain\""
        );
        assert_eq!(
            serde_json::to_string(&BackEquipmentKind::Elytra).unwrap(),
            "\"elytra\""
        );
        assert_eq!(serde_json::to_string(&CheckKind::Cape).unwrap(), "\"cape\"");
        assert_eq!(serde_json::to_string(&Severity::Warn).unwrap(), "\"warn\"");
        // "webp" must stay one word, not kebab-case "web-p".
        assert_eq!(
            serde_json::to_string(&StaticFormat::WebP).unwrap(),
            "\"webp\""
        );
        assert_eq!(
            serde_json::to_string(&AnimationFormat::WebP).unwrap(),
            "\"webp\""
        );
    }

    #[test]
    fn enums_reject_non_canonical_names() {
        assert!(serde_json::from_str::<SkinType>("\"SLIM\"").is_err());
        assert!(serde_json::from_str::<BodyPartId>("\"right_arm\"").is_err());
        assert!(serde_json::from_str::<BodyPartId>("\"rightArm\"").is_err());
        assert!(serde_json::from_str::<StaticFormat>("\"web-p\"").is_err());
        assert!(serde_json::from_str::<StaticFormat>("\"webp\"").is_ok());
    }

    #[test]
    fn unknown_fields_are_rejected() {
        let json = r#"{
            "viewport": { "width": 800, "height": 600 },
            "characters": [{
                "texture": "skin:a",
                "skinType": "classic",
                "animation": "idle",
                "loopMode": "loop",
                "visibility": { "head": { "inner": true, "outer": true } },
                "position": [0.0, 0.0, 0.0],
                "rotation": [0.0, 0.0, 0.0],
                "bogus": true
            }]
        }"#;
        assert!(serde_json::from_str::<SceneSpec>(json).is_err());
    }

    // ── Validate ──

    #[test]
    fn valid_scene_passes_validation() {
        assert!(scene().validate().is_ok());
    }

    #[test]
    fn validate_rejects_invalid_viewport() {
        let mut spec = scene();
        spec.viewport.width = 0;
        assert!(spec.validate().is_err());

        let mut spec = scene();
        spec.viewport.height = MAX_IMAGE_DIMENSION + 1;
        assert!(spec.validate().is_err());
    }

    #[test]
    fn validate_rejects_empty_characters() {
        let mut spec = scene();
        spec.characters.clear();
        assert!(spec.validate().is_err());
    }

    #[test]
    fn validate_rejects_non_finite_position_and_rotation() {
        let mut spec = scene();
        spec.characters[0].position = [f32::NAN, 0.0, 0.0];
        assert!(spec.validate().is_err());

        let mut spec = scene();
        spec.characters[0].rotation = [0.0, f32::INFINITY, 0.0];
        assert!(spec.validate().is_err());
    }

    #[test]
    fn validate_rejects_empty_texture_reference() {
        let mut spec = scene();
        spec.characters[0].texture = String::new();
        assert!(spec.validate().is_err());
    }

    #[test]
    fn validate_rejects_invalid_camera() {
        let mut spec = scene();
        spec.camera = Some(CameraSpec {
            zoom: Some(0.0),
            ..CameraSpec::default()
        });
        assert!(spec.validate().is_err());

        let mut spec = scene();
        spec.camera = Some(CameraSpec {
            zoom: Some(1.0),
            target: Some([0.0, f32::INFINITY, 0.0]),
            ..CameraSpec::default()
        });
        assert!(spec.validate().is_err());
    }

    #[test]
    fn validate_rejects_invalid_background() {
        let mut spec = scene();
        spec.background = Some(BackgroundSpec {
            color: None,
            image: None,
            panorama: None,
        });
        assert!(spec.validate().is_err());

        let mut spec = scene();
        spec.background = Some(BackgroundSpec {
            color: Some([0.0, 1.5, 0.0, 1.0]),
            image: None,
            panorama: None,
        });
        assert!(spec.validate().is_err());

        let mut spec = scene();
        spec.background = Some(BackgroundSpec {
            color: Some([0.0, 0.0, 0.0, 1.0]),
            image: Some(BackgroundImageSpec {
                texture: "bg:image".to_owned(),
                fit: BackgroundFit::Cover,
            }),
            panorama: None,
        });
        assert!(spec.validate().is_err());
    }

    #[test]
    fn validate_rejects_duplicate_character_ids() {
        let mut spec = scene();
        spec.characters.push(character("skin:b"));
        spec.characters[0].id = Some("dup".to_owned());
        spec.characters[1].id = Some("dup".to_owned());
        assert!(spec.validate().is_err());
    }

    // ── with_overrides ──

    #[test]
    fn with_overrides_applies_viewport_camera_background_and_character() {
        let spec = scene();
        let overrides = SpecOverrides {
            viewport: Some(ViewportOverrides {
                width: Some(640),
                height: Some(480),
            }),
            camera: CameraSpecOverrides {
                yaw: Some(42.0),
                pitch: Some(10.0),
                ..CameraSpecOverrides::default()
            },
            background: Some(BackgroundSpec {
                color: Some([1.0, 0.0, 0.0, 1.0]),
                image: None,
                panorama: None,
            }),
            character: CharacterSpecOverrides {
                animation: Some(AnimationPreset::Wave),
                nametag: Some("Steve".to_owned()),
                ..CharacterSpecOverrides::default()
            },
        };
        let merged = spec.with_overrides(overrides);

        assert_eq!(merged.viewport.width, 640);
        assert_eq!(merged.viewport.height, 480);
        let camera = merged.camera.unwrap();
        assert_eq!(camera.yaw, Some(42.0));
        assert_eq!(camera.pitch, Some(10.0));
        assert_eq!(camera.zoom, None);
        assert_eq!(
            merged.background,
            Some(BackgroundSpec {
                color: Some([1.0, 0.0, 0.0, 1.0]),
                image: None,
                panorama: None,
            })
        );
        assert_eq!(merged.characters[0].animation, AnimationPreset::Wave);
        assert_eq!(merged.characters[0].nametag.as_deref(), Some("Steve"));
        // Unspecified overrides leave the original values untouched.
        assert_eq!(merged.characters[0].skin_type, SkinType::Classic);
    }

    #[test]
    fn with_overrides_single_sided_viewport_leaves_other_side() {
        let spec = scene();
        // Only width is named: the config's height stays 600.
        let merged = spec.with_overrides(SpecOverrides {
            viewport: Some(ViewportOverrides {
                width: Some(400),
                height: None,
            }),
            ..SpecOverrides::default()
        });
        assert_eq!(merged.viewport.width, 400);
        assert_eq!(merged.viewport.height, 600);
    }

    #[test]
    fn with_overrides_creates_default_camera_when_spec_has_none() {
        let spec = scene();
        let merged = spec.with_overrides(SpecOverrides {
            camera: CameraSpecOverrides {
                zoom: Some(2.0),
                ..CameraSpecOverrides::default()
            },
            ..SpecOverrides::default()
        });
        let camera = merged.camera.unwrap();
        assert_eq!(camera.zoom, Some(2.0));
        assert_eq!(camera.yaw, None);
    }

    #[test]
    fn with_overrides_with_empty_overrides_is_identity() {
        let spec = scene();
        let merged = spec.clone().with_overrides(SpecOverrides::default());
        assert_eq!(merged, spec);
    }

    // ── Schema generation / drift ──

    #[test]
    fn schema_matches_committed() {
        let generated = format!("{}\n", scene_schema_json());
        let committed_path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../schemas/scene.json");
        let committed = std::fs::read_to_string(committed_path)
            .expect("schemas/scene.json must exist; run the generate_scene_schema example");
        assert_eq!(
            generated, committed,
            "schemas/scene.json drifted from SceneSpec; regenerate it with \
             `cargo run -p eidolon-core --features serde --example generate_scene_schema`"
        );
    }
}
