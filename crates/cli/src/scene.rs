//! Scene loading for `render` and `preview`.
//!
//! The CLI is a thin protocol translator: it deserializes the scene config into core's
//! [`SceneSpec`] (JSON or TOML), merges CLI flags through [`SceneSpec::with_overrides`], and
//! materializes the spec into a [`Scene`] with stable [`CharacterId`]s. There are no local DTOs
//! mirroring the spec.

use std::path::Path;
use std::time::Duration;

use eidolon_core::{
    animation::{AnimationPreset, LoopMode},
    back_equipment::{BackEquipment, BackEquipmentKind},
    background::Background,
    camera::{Camera, Projection},
    character::{Character, Posture, SkinType},
    error::EidolonError,
    limits::DEFAULT_FOV_DEG,
    renderer::Renderer,
    scene::Scene,
    spec::{
        BackEquipmentSpec, BackgroundSpec, BodyVisibilitySpec, CameraSpec, CameraSpecOverrides,
        CharacterSpec, CharacterSpecOverrides, SceneSpec, SpecOverrides, Viewport,
    },
    visibility::{BodyPartId, BodyVisibility},
};

use crate::args::SceneArgs;

/// A scene ready for `render` and `preview`.
pub struct LoadedScene {
    pub scene: Scene,
    /// Joint angles that stay fixed while the characters are animated.
    pub posture_overrides: PostureOverrides,
}

impl LoadedScene {
    /// Pose every character as animated at the clock's current position, then apply the fixed
    /// joint-angle overrides.
    pub fn pose(&mut self) {
        self.scene.apply_animation();
        let ids: Vec<_> = self.scene.ids().collect();
        for id in ids {
            if let Ok(character) = self.scene.get_mut(id) {
                character.posture = self.posture_overrides.apply(character.posture);
            }
        }
    }

    /// Pose every character as animated at an explicit clock position.
    pub fn pose_at(&mut self, time: Duration) {
        self.scene.clock_mut().seek_to(time);
        self.pose();
    }
}

/// Load the scene that `render` and `preview` show: a scene config, or a single skin.
///
/// `output_size` is the requested viewport, used for validation and the aspect ratio of the
/// initial auto-framing.
pub fn load_scene(
    renderer: &Renderer,
    skin: Option<&str>,
    scene_config: Option<&Path>,
    args: &SceneArgs,
    output_size: (u32, u32),
) -> Result<LoadedScene, EidolonError> {
    let mut overrides = SpecOverrides::default();
    overrides.viewport = Some(viewport(output_size.0, output_size.1));
    overrides.camera = camera_overrides_from_args(args);
    overrides.background = background_spec_from_args(args);

    if let Some(config_path) = scene_config {
        let base_dir = config_path.parent().unwrap_or_else(|| Path::new("."));
        // Character flags are rejected by clap when combined with `--scene-config`, so the
        // character override stays empty and the config's characters are kept as-is.
        let spec = load_scene_spec(config_path)?.with_overrides(overrides);
        spec.validate()?;
        let scene = build_scene(&spec, renderer, base_dir)?;
        Ok(LoadedScene {
            scene,
            posture_overrides: PostureOverrides::default(),
        })
    } else if let Some(skin) = skin {
        overrides.character = character_overrides_from_args(args);
        let spec = single_skin_spec(skin, output_size).with_overrides(overrides);
        spec.validate()?;
        let mut scene = build_scene(&spec, renderer, Path::new("."))?;
        // The SceneSpec does not model nametag see-through, so apply it directly.
        let first = scene.ids().next();
        if let Some(id) = first {
            scene.get_mut(id)?.nametag_see_through = !args.disable_nametag_see_through;
        }
        Ok(LoadedScene {
            scene,
            posture_overrides: PostureOverrides::from(args),
        })
    } else {
        Err(EidolonError::invalid_value(
            "skin path or --scene-config must be provided",
        ))
    }
}

/// Deserialize a scene config file into a [`SceneSpec`]. `.toml` is parsed as TOML, everything
/// else as JSON.
fn load_scene_spec(path: &Path) -> Result<SceneSpec, EidolonError> {
    let content = std::fs::read_to_string(path).map_err(|e| {
        EidolonError::Io(std::io::Error::new(
            e.kind(),
            format!("failed to read scene config '{}': {e}", path.display()),
        ))
    })?;
    let is_toml = path
        .extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| extension.eq_ignore_ascii_case("toml"));
    if is_toml {
        toml::from_str(&content)
            .map_err(|e| EidolonError::invalid_value(format!("scene config TOML parse error: {e}")))
    } else {
        serde_json::from_str(&content)
            .map_err(|e| EidolonError::invalid_value(format!("scene config JSON parse error: {e}")))
    }
}

/// Build a [`Scene`] from a validated [`SceneSpec`], resolving texture references relative to
/// `base_dir` (the config file's directory, or the current directory for a single skin).
fn build_scene(
    spec: &SceneSpec,
    renderer: &Renderer,
    base_dir: &Path,
) -> Result<Scene, EidolonError> {
    let camera = spec.camera.as_ref().map(camera_from_spec).unwrap_or_default();
    let mut scene = Scene::new(camera);

    for character in &spec.characters {
        let mut built = character_from_spec(character, renderer, base_dir)?;
        built.posture = character
            .posture
            .sample(character.posture.representative_time());
        let id = scene.add_character(built);
        scene.switch(id, character.posture, character.posture.representative_time())?;
        if character.loop_mode == LoopMode::Once {
            scene.set_loop_mode(id, LoopMode::Once)?;
        }
    }

    if let Some(background) = &spec.background {
        scene.background = Some(background_from_spec(background, renderer, base_dir)?);
    }

    if spec.camera.is_none() {
        auto_frame(&mut scene, (spec.viewport.width, spec.viewport.height));
    }

    Ok(scene)
}

/// Convert a [`CameraSpec`] into a core [`Camera`]. A named view preset is applied first, then the
/// explicit yaw/pitch/zoom/target/projection win, matching the spec's documented order.
fn camera_from_spec(spec: &CameraSpec) -> Camera {
    let mut camera = Camera::default();
    if let Some(preset) = spec.view_preset {
        camera.set_view_preset(preset);
    }
    camera.yaw = spec.yaw;
    camera.pitch = spec.pitch;
    camera.scale = spec.zoom;
    camera.target = spec.target;
    camera.projection = spec.projection;
    camera
}

fn character_from_spec(
    spec: &CharacterSpec,
    renderer: &Renderer,
    base_dir: &Path,
) -> Result<Character, EidolonError> {
    let skin_path = resolve_texture_path(base_dir, &spec.texture)?;
    let mut character = Character::from_body(renderer.load_body(&skin_path, spec.skin_type)?);
    character.nametag = spec.nametag.clone();
    character.position = cgmath::Vector3::new(spec.position[0], spec.position[1], spec.position[2]);
    character.rotation =
        cgmath::Vector3::new(spec.rotation[0], spec.rotation[1], spec.rotation[2]);
    character.body_visibility = body_visibility_from_spec(&spec.visibility);
    if let Some(back_equipment) = &spec.back_equipment {
        let atlas_path = resolve_texture_path(base_dir, &back_equipment.texture)?;
        let atlas = renderer.load_back_equipment_atlas(&atlas_path)?;
        character.equip(BackEquipment::new(atlas, back_equipment.kind));
    }
    Ok(character)
}

fn background_from_spec(
    spec: &BackgroundSpec,
    renderer: &Renderer,
    base_dir: &Path,
) -> Result<Background, EidolonError> {
    if let Some(color) = spec.color {
        return Ok(Background::Color(color));
    }
    if let Some(image) = &spec.image {
        let path = resolve_texture_path(base_dir, &image.texture)?;
        return Ok(renderer.load_background_image(&path)?.with_fit(image.fit));
    }
    if let Some(panorama) = &spec.panorama {
        let path = resolve_texture_path(base_dir, panorama)?;
        return Ok(renderer.load_panorama(&path)?);
    }
    Err(EidolonError::invalid_value(
        "background must have exactly one of color, image, or panorama",
    ))
}

fn body_visibility_from_spec(spec: &BodyVisibilitySpec) -> BodyVisibility {
    let mut visibility = BodyVisibility::default();
    for (part, value) in [
        (BodyPartId::Head, &spec.head),
        (BodyPartId::Body, &spec.body),
        (BodyPartId::RightArm, &spec.right_arm),
        (BodyPartId::LeftArm, &spec.left_arm),
        (BodyPartId::RightLeg, &spec.right_leg),
        (BodyPartId::LeftLeg, &spec.left_leg),
    ] {
        visibility.set_part(part, value.inner, value.outer);
    }
    visibility
}

/// Resolve a [`eidolon_core::spec::TextureRef`] to a file path. Flag-provided textures are
/// already absolute (so joining keeps them), and config-provided textures are relative to the
/// config file.
fn resolve_texture_path(base_dir: &Path, texture: &str) -> Result<String, EidolonError> {
    let path = base_dir.join(texture);
    path.to_str().map(str::to_owned).ok_or_else(|| {
        EidolonError::invalid_path(format!("invalid unicode in path: {}", path.display()))
    })
}

/// Resolve a CLI-provided texture path to an absolute path, so the merged spec never re-resolves
/// it relative to the config directory.
fn absolute_path(path: &str) -> String {
    std::path::absolute(path)
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or_else(|_| path.to_owned())
}

fn auto_frame(scene: &mut Scene, (width, height): (u32, u32)) {
    let aspect = if width > 0 && height > 0 {
        width as f32 / height as f32
    } else {
        16.0 / 9.0
    };
    scene.auto_frame_camera(DEFAULT_FOV_DEG, aspect);
}

// ── Flag → SceneSpec overrides ──

/// Deserialize a hand-written scene-spec fragment from a JSON literal.
///
/// These literals are fixed by this code and never vary with user input, so a deserialization
/// failure here is a programming error rather than a user error. The spec types are
/// `#[non_exhaustive]` with no public constructors, so serde is the construction path.
fn spec<T: serde::de::DeserializeOwned>(value: serde_json::Value) -> T {
    serde_json::from_value(value).expect("hand-written SceneSpec JSON literal must deserialize")
}

fn viewport(width: u32, height: u32) -> Viewport {
    spec(serde_json::json!({ "width": width, "height": height }))
}

fn single_skin_spec(skin: &str, output_size: (u32, u32)) -> SceneSpec {
    spec(serde_json::json!({
        "viewport": { "width": output_size.0, "height": output_size.1 },
        "characters": [{
            "texture": skin,
            "skinType": SkinType::Classic,
            "posture": AnimationPreset::Idle,
            "loopMode": LoopMode::Loop,
            "visibility": BodyVisibilitySpec::default(),
            "position": [0.0, 0.0, 0.0],
            "rotation": [0.0, 0.0, 0.0]
        }]
    }))
}

fn camera_overrides_from_args(args: &SceneArgs) -> CameraSpecOverrides {
    let mut overrides = CameraSpecOverrides::default();
    overrides.yaw = args
        .cam_yaw
        .or_else(|| args.view.map(|preset| preset.angles().0));
    overrides.pitch = args
        .cam_pitch
        .or_else(|| args.view.map(|preset| preset.angles().1));
    overrides.zoom = args.cam_zoom;
    overrides.projection = args.view.map(|_| Projection::Orthographic);
    overrides
}

fn background_spec_from_args(args: &SceneArgs) -> Option<BackgroundSpec> {
    if let Some(path) = &args.background_image {
        Some(spec(serde_json::json!({
            "image": { "texture": absolute_path(path), "fit": args.background_fit.as_str() }
        })))
    } else if let Some(path) = &args.panorama {
        Some(spec(serde_json::json!({
            "panorama": absolute_path(path)
        })))
    } else {
        None
    }
}

fn character_overrides_from_args(args: &SceneArgs) -> CharacterSpecOverrides {
    let mut overrides = CharacterSpecOverrides::default();
    overrides.skin_type = args.slim.then_some(SkinType::Slim);
    overrides.posture = Some(args.posture);
    overrides.visibility = Some(body_visibility_spec_from_args(args));
    overrides.back_equipment = back_equipment_spec_from_args(args);
    overrides.nametag = args.nametag.clone();
    overrides.position = Some([args.pos_x, args.pos_y, args.pos_z]);
    overrides.rotation = Some([args.rot_x, args.rot_y, args.rot_z]);
    overrides
}

fn back_equipment_spec_from_args(args: &SceneArgs) -> Option<BackEquipmentSpec> {
    let (path, kind) = match (&args.cape, &args.elytra) {
        (Some(path), None) => (path, BackEquipmentKind::Cape),
        (None, Some(path)) => (path, BackEquipmentKind::Elytra),
        _ => return None,
    };
    Some(spec(serde_json::json!({
        "texture": absolute_path(path),
        "kind": kind.as_str()
    })))
}

fn body_visibility_spec_from_args(args: &SceneArgs) -> BodyVisibilitySpec {
    let mut spec = BodyVisibilitySpec::default();
    for (field, part) in [
        (&mut spec.head, BodyPartId::Head),
        (&mut spec.body, BodyPartId::Body),
        (&mut spec.right_arm, BodyPartId::RightArm),
        (&mut spec.left_arm, BodyPartId::LeftArm),
        (&mut spec.right_leg, BodyPartId::RightLeg),
        (&mut spec.left_leg, BodyPartId::LeftLeg),
    ] {
        field.inner = !args.hide_inner && !args.hide_parts.contains(&part);
        field.outer = !args.hide_outer && !args.hide_parts.contains(&part);
    }
    spec
}

// ── Fixed joint-angle overrides (not representable in SceneSpec) ──

#[derive(Clone, Copy, Default)]
pub struct PostureOverrides {
    pub cape_pitch: Option<f32>,
    pub elytra_pitch: Option<f32>,
    pub elytra_spread: Option<f32>,
    pub head_yaw: Option<f32>,
    pub head_pitch: Option<f32>,
    pub left_arm_roll: Option<f32>,
    pub left_arm_pitch: Option<f32>,
    pub right_arm_roll: Option<f32>,
    pub right_arm_pitch: Option<f32>,
    pub left_leg_pitch: Option<f32>,
    pub right_leg_pitch: Option<f32>,
}

impl From<&SceneArgs> for PostureOverrides {
    fn from(scene: &SceneArgs) -> Self {
        Self {
            cape_pitch: scene.cape_pitch,
            elytra_pitch: scene.elytra_pitch,
            elytra_spread: scene.elytra_spread,
            head_yaw: scene.head_yaw,
            head_pitch: scene.head_pitch,
            left_arm_roll: scene.left_arm_roll,
            left_arm_pitch: scene.left_arm_pitch,
            right_arm_roll: scene.right_arm_roll,
            right_arm_pitch: scene.right_arm_pitch,
            left_leg_pitch: scene.left_leg_pitch,
            right_leg_pitch: scene.right_leg_pitch,
        }
    }
}

impl PostureOverrides {
    pub fn apply(self, base: Posture) -> Posture {
        Posture {
            cape_pitch: self.cape_pitch.unwrap_or(base.cape_pitch),
            body_pitch: base.body_pitch,
            elytra_pitch: self.elytra_pitch.unwrap_or(base.elytra_pitch),
            elytra_yaw: base.elytra_yaw,
            elytra_roll: self.elytra_spread.unwrap_or(base.elytra_roll),
            head_yaw: self.head_yaw.unwrap_or(base.head_yaw),
            head_pitch: self.head_pitch.unwrap_or(base.head_pitch),
            left_arm_roll: self.left_arm_roll.unwrap_or(base.left_arm_roll),
            left_arm_pitch: self.left_arm_pitch.unwrap_or(base.left_arm_pitch),
            right_arm_roll: self.right_arm_roll.unwrap_or(base.right_arm_roll),
            right_arm_pitch: self.right_arm_pitch.unwrap_or(base.right_arm_pitch),
            left_leg_pitch: self.left_leg_pitch.unwrap_or(base.left_leg_pitch),
            right_leg_pitch: self.right_leg_pitch.unwrap_or(base.right_leg_pitch),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use clap::Parser;

    fn scene_args(flags: &[&str]) -> SceneArgs {
        let mut argv = vec!["eidolon", "render", "skin.png"];
        argv.extend_from_slice(flags);
        let args = crate::args::Args::try_parse_from(argv).expect("flags should parse");
        match args.command {
            crate::args::Command::Render { scene, .. } => scene,
            _ => panic!("Expected Render"),
        }
    }

    // ── config deserialization ──

    #[test]
    fn json_config_parses_into_scene_spec() {
        let spec = serde_json::from_str::<SceneSpec>(
            r#"{
                "viewport": { "width": 800, "height": 600 },
                "characters": [{
                    "texture": "steve.png",
                    "skinType": "slim",
                    "posture": "walk",
                    "loopMode": "once",
                    "visibility": {
                        "head": { "inner": true, "outer": false },
                        "body": { "inner": true, "outer": true },
                        "rightArm": { "inner": true, "outer": true },
                        "leftArm": { "inner": true, "outer": true },
                        "rightLeg": { "inner": true, "outer": true },
                        "leftLeg": { "inner": true, "outer": true }
                    },
                    "backEquipment": { "texture": "cape.png", "kind": "cape" },
                    "nametag": "Steve",
                    "position": [1.0, 0.0, 2.0],
                    "rotation": [0.0, 90.0, 0.0]
                }]
            }"#,
        )
        .expect("valid JSON config");
        assert_eq!(spec.viewport, viewport(800, 600));
        let character = &spec.characters[0];
        assert_eq!(character.texture, "steve.png");
        assert_eq!(character.skin_type, SkinType::Slim);
        assert_eq!(character.posture, AnimationPreset::Walk);
        assert_eq!(character.loop_mode, LoopMode::Once);
        assert!(!character.visibility.head.outer);
        assert_eq!(
            character.back_equipment.as_ref().map(|b| b.kind),
            Some(BackEquipmentKind::Cape)
        );
        assert!(spec.validate().is_ok());
    }

    #[test]
    fn toml_config_parses_into_scene_spec() {
        let spec = toml::from_str::<SceneSpec>(
            r#"
viewport = { width = 800, height = 600 }

[[characters]]
texture = "alex.png"
skinType = "slim"
posture = "idle"
loopMode = "loop"
position = [0.0, 0.0, 0.0]
rotation = [0.0, 0.0, 0.0]

[characters.visibility]
head = { inner = true, outer = true }
body = { inner = true, outer = true }
rightArm = { inner = true, outer = true }
leftArm = { inner = true, outer = true }
rightLeg = { inner = true, outer = true }
leftLeg = { inner = true, outer = true }
"#,
        )
        .expect("valid TOML config");
        assert_eq!(spec.characters[0].skin_type, SkinType::Slim);
        assert!(spec.validate().is_ok());
    }

    #[test]
    fn config_with_empty_characters_is_rejected_by_validate() {
        let spec: SceneSpec = serde_json::from_str(
            r#"{"viewport": {"width": 800, "height": 600}, "characters": []}"#,
        )
        .expect("empty characters parse");
        let error = spec.validate().unwrap_err();
        assert!(error.to_string().contains("at least one character"));
    }

    #[test]
    fn config_rejects_unknown_fields() {
        assert!(serde_json::from_str::<SceneSpec>(
            r#"{
                "viewport": { "width": 800, "height": 600 },
                "characters": [{
                    "texture": "s.png",
                    "skinType": "classic",
                    "posture": "idle",
                    "loopMode": "loop",
                    "visibility": {
                        "head": { "inner": true, "outer": true },
                        "body": { "inner": true, "outer": true },
                        "rightArm": { "inner": true, "outer": true },
                        "leftArm": { "inner": true, "outer": true },
                        "rightLeg": { "inner": true, "outer": true },
                        "leftLeg": { "inner": true, "outer": true }
                    },
                    "position": [0, 0, 0],
                    "rotation": [0, 0, 0],
                    "bogus": true
                }]
            }"#
        )
        .is_err());
    }

    // ── flag → override expansion ──

    #[test]
    fn camera_overrides_expand_view_preset_into_angles() {
        let args = scene_args(&["--view", "top"]);
        let overrides = camera_overrides_from_args(&args);
        assert_eq!(overrides.yaw, Some(180.0));
        assert_eq!(overrides.pitch, Some(180.0));
        assert_eq!(overrides.projection, Some(Projection::Orthographic));

        // Explicit yaw wins over the preset.
        let args = scene_args(&["--view", "top", "--cam-yaw", "0"]);
        let overrides = camera_overrides_from_args(&args);
        assert_eq!(overrides.yaw, Some(0.0));
        assert_eq!(overrides.pitch, Some(180.0));

        // No view, no camera flags: empty camera overrides.
        let args = scene_args(&[]);
        assert!(camera_overrides_from_args(&args).yaw.is_none());
    }

    #[test]
    fn body_visibility_overrides_reflect_batch_and_part_hides() {
        let args = scene_args(&["--hide-outer", "--hide-parts", "head"]);
        let spec = body_visibility_spec_from_args(&args);
        assert!(!spec.head.inner);
        assert!(!spec.head.outer);
        assert!(spec.body.inner);
        assert!(!spec.body.outer);
        assert!(spec.right_leg.inner);
        assert!(!spec.right_leg.outer);
    }

    #[test]
    fn single_skin_spec_merges_character_overrides() {
        let args = scene_args(&[
            "--slim",
            "--nametag",
            "Steve",
            "--posture",
            "wave",
            "--pos-x",
            "1",
            "--rot-y",
            "90",
        ]);
        let mut overrides = SpecOverrides::default();
        overrides.character = character_overrides_from_args(&args);
        let spec = single_skin_spec("skin.png", (800, 600)).with_overrides(overrides);
        let character = &spec.characters[0];
        assert_eq!(character.skin_type, SkinType::Slim);
        assert_eq!(character.nametag.as_deref(), Some("Steve"));
        assert_eq!(character.posture, AnimationPreset::Wave);
        assert_eq!(character.position, [1.0, 0.0, 0.0]);
        assert_eq!(character.rotation, [0.0, 90.0, 0.0]);
    }

    #[test]
    fn camera_flags_apply_over_a_config_camera() {
        let spec: SceneSpec = serde_json::from_str(
            r#"{
                "viewport": { "width": 800, "height": 600 },
                "camera": { "target": [7.0, 8.0, 9.0], "yaw": 12.0, "pitch": 34.0, "zoom": 1.75, "projection": "perspective" },
                "characters": [{
                    "texture": "s.png",
                    "skinType": "classic",
                    "posture": "idle",
                    "loopMode": "loop",
                    "visibility": {
                        "head": { "inner": true, "outer": true },
                        "body": { "inner": true, "outer": true },
                        "rightArm": { "inner": true, "outer": true },
                        "leftArm": { "inner": true, "outer": true },
                        "rightLeg": { "inner": true, "outer": true },
                        "leftLeg": { "inner": true, "outer": true }
                    },
                    "position": [0, 0, 0],
                    "rotation": [0, 0, 0]
                }]
            }"#,
        )
        .expect("camera config");
        let args = scene_args(&["--cam-yaw", "0", "--cam-pitch", "22", "--cam-zoom", "2"]);
        let mut overrides = SpecOverrides::default();
        overrides.camera = camera_overrides_from_args(&args);
        let merged = spec.with_overrides(overrides);
        let camera = merged.camera.expect("camera present");
        assert_eq!(camera.target, [7.0, 8.0, 9.0]);
        assert_eq!(camera.yaw, 0.0);
        assert_eq!(camera.pitch, 22.0);
        assert_eq!(camera.zoom, 2.0);
        assert_eq!(camera.projection, Projection::Perspective);
    }

    #[test]
    fn zoom_range_is_validated_by_the_spec() {
        let spec: SceneSpec = serde_json::from_str(
            r#"{
                "viewport": { "width": 800, "height": 600 },
                "camera": { "target": [0, 1, 0], "yaw": 180.0, "pitch": 90.0, "zoom": 0.0, "projection": "perspective" },
                "characters": [{
                    "texture": "s.png",
                    "skinType": "classic",
                    "posture": "idle",
                    "loopMode": "loop",
                    "visibility": {
                        "head": { "inner": true, "outer": true },
                        "body": { "inner": true, "outer": true },
                        "rightArm": { "inner": true, "outer": true },
                        "leftArm": { "inner": true, "outer": true },
                        "rightLeg": { "inner": true, "outer": true },
                        "leftLeg": { "inner": true, "outer": true }
                    },
                    "position": [0, 0, 0],
                    "rotation": [0, 0, 0]
                }]
            }"#,
        )
        .expect("camera config parses");
        assert!(spec.validate().is_err());
    }

    #[test]
    fn posture_overrides_only_change_explicit_angles() {
        let args = scene_args(&["--posture", "run", "--head-yaw", "42", "--cape-pitch", "25"]);
        let overrides = PostureOverrides::from(&args);
        let base = AnimationPreset::Run.sample(Duration::ZERO);
        let applied = overrides.apply(base);
        assert_eq!(applied.head_yaw, 42.0);
        assert_eq!(applied.cape_pitch, 25.0);
        assert_eq!(applied.left_leg_pitch, base.left_leg_pitch);
    }

    #[test]
    fn missing_scene_config_reports_a_clear_io_error() {
        let error = load_scene_spec(Path::new("no/such/scene.json")).unwrap_err();
        assert_eq!(error.kind(), eidolon_core::error::ErrorKind::Io);
        assert!(error.to_string().contains("no/such/scene.json"));
    }
}
