//! Scene loading for `render` and `preview`.
//!
//! The CLI is a thin protocol translator: it deserializes the scene config into core's
//! [`SceneSpec`] (JSON or TOML), merges CLI flags through [`SceneSpec::with_overrides`], and
//! materializes the spec into a [`Scene`] with stable [`CharacterId`]s. There are no local DTOs
//! mirroring the spec.

use std::path::Path;
use std::time::Duration;

use eidolon_core::{
    back_equipment::BackEquipmentKind,
    camera::Projection,
    character::{Posture, SkinType},
    error::EidolonError,
    renderer::Renderer,
    scene::Scene,
    spec::{
        BackEquipmentSpec, BackgroundSpec, CameraSpecOverrides, CharacterSpecOverrides, SceneSpec,
        SpecOverrides, Viewport, ViewportOverrides,
    },
    visibility::{BodyPartId, BodyVisibility},
};

use crate::args::{SceneArgs, ViewportArgs};

/// A scene ready for `render` and `preview`.
pub struct LoadedScene {
    pub scene: Scene,
    /// Joint angles that stay fixed while the characters are animated.
    pub posture_overrides: PostureOverrides,
    /// The merged output size: the scene-config viewport with any `--width`/`--height` override.
    /// Callers use this for validation, output intent, and rendering so framing and encoding agree.
    pub viewport: (u32, u32),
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
    explicit_viewport: Option<(Option<u32>, Option<u32>)>,
) -> Result<LoadedScene, EidolonError> {
    let mut overrides = SpecOverrides::default();
    overrides.viewport =
        explicit_viewport.map(|(width, height)| ViewportOverrides::new(width, height));
    overrides.camera = camera_overrides_from_args(args);
    overrides.background = background_spec_from_args(args);

    if let Some(config_path) = scene_config {
        let base_dir = config_path.parent().unwrap_or_else(|| Path::new("."));
        // Character flags are rejected by clap when combined with `--scene-config`, so the
        // character override stays empty and the config's characters are kept as-is.
        let spec = load_scene_spec(config_path)?.with_overrides(overrides);
        spec.validate()?;
        let viewport = (spec.viewport.width, spec.viewport.height);
        let scene = eidolon_core::spec::build_scene(&spec, renderer, &FileResolver::new(base_dir))?;
        Ok(LoadedScene {
            scene,
            posture_overrides: PostureOverrides::default(),
            viewport,
        })
    } else if let Some(skin) = skin {
        overrides.character = character_overrides_from_args(args);
        let spec = SceneSpec::single_skin(skin, Viewport::new(output_size.0, output_size.1))
            .with_overrides(overrides);
        spec.validate()?;
        let viewport = (spec.viewport.width, spec.viewport.height);
        let scene =
            eidolon_core::spec::build_scene(&spec, renderer, &FileResolver::new(Path::new(".")))?;
        Ok(LoadedScene {
            scene,
            posture_overrides: PostureOverrides::from(args),
            viewport,
        })
    } else {
        Err(EidolonError::invalid_value(
            "skin path or --scene-config must be provided",
        ))
    }
}

/// The window size `preview` should request before creating a window: the scene-config viewport
/// with any explicitly given `--width`/`--height` merged in, or the default `800×600` for a
/// single skin. Extracted so the size logic is testable without opening a window.
pub fn preview_initial_size(
    scene_config: Option<&Path>,
    viewport: &ViewportArgs,
) -> Result<(u32, u32), EidolonError> {
    let Some(config_path) = scene_config else {
        return Ok(viewport.size());
    };
    let spec = load_scene_spec(config_path)?;
    let mut size = (spec.viewport.width, spec.viewport.height);
    if let Some((width, height)) = viewport.explicit() {
        if let Some(width) = width {
            size.0 = width;
        }
        if let Some(height) = height {
            size.1 = height;
        }
    }
    Ok(size)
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

/// Resolve a [`eidolon_core::spec::TextureRef`] to bytes, relative to the config file's
/// directory (or the current directory for a single skin). Flag-provided textures are already
/// absolute, so `Path::join` keeps them as-is.
struct FileResolver<'a> {
    base_dir: &'a Path,
}

impl<'a> FileResolver<'a> {
    fn new(base_dir: &'a Path) -> Self {
        Self { base_dir }
    }
}

impl eidolon_core::spec::TextureResolver for FileResolver<'_> {
    fn resolve(&self, key: &eidolon_core::spec::TextureRef) -> Result<Vec<u8>, EidolonError> {
        let path = self.base_dir.join(key);
        std::fs::read(&path).map_err(|e| {
            EidolonError::Io(std::io::Error::new(
                e.kind(),
                format!("failed to read texture '{}': {e}", path.display()),
            ))
        })
    }
}

/// Resolve a CLI-provided texture path to an absolute path, so the merged spec never re-resolves
/// it relative to the config directory.
fn absolute_path(path: &str) -> String {
    std::path::absolute(path)
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or_else(|_| path.to_owned())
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
    } else {
        args.panorama.as_ref().map(|path| {
            spec(serde_json::json!({
                "panorama": absolute_path(path)
            }))
        })
    }
}

fn character_overrides_from_args(args: &SceneArgs) -> CharacterSpecOverrides {
    let mut overrides = CharacterSpecOverrides::default();
    overrides.skin_type = args.slim.then_some(SkinType::Slim);
    overrides.animation = Some(args.posture);
    overrides.visibility = Some(body_visibility_spec_from_args(args));
    overrides.back_equipment = back_equipment_spec_from_args(args);
    overrides.nametag = args.nametag.clone();
    overrides.nametag_see_through = Some(!args.disable_nametag_see_through);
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

fn body_visibility_spec_from_args(args: &SceneArgs) -> BodyVisibility {
    let mut visibility = BodyVisibility::default();
    for part in BodyPartId::ALL {
        visibility.set_part(
            *part,
            !args.hide_inner && !args.hide_parts.contains(part),
            !args.hide_outer && !args.hide_parts.contains(part),
        );
    }
    visibility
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
    use eidolon_core::animation::{AnimationPreset, LoopMode};

    fn scene_args(flags: &[&str]) -> SceneArgs {
        let mut argv = vec!["eidolon", "render", "skin.png"];
        argv.extend_from_slice(flags);
        let args = crate::args::Args::try_parse_from(argv).expect("flags should parse");
        match args.command {
            crate::args::Command::Render { scene, .. } => scene,
            _ => panic!("Expected Render"),
        }
    }

    /// Parse `--width`/`--height` as a preview would, returning the [`ViewportArgs`].
    fn viewport_args(flags: &[&str]) -> ViewportArgs {
        let mut argv = vec!["eidolon", "preview", "skin.png"];
        argv.extend_from_slice(flags);
        let args = crate::args::Args::try_parse_from(argv).expect("preview flags should parse");
        match args.command {
            crate::args::Command::Preview { viewport, .. } => viewport,
            _ => panic!("Expected Preview"),
        }
    }

    /// Write a scene config with the given viewport to a temp file and return its path.
    fn write_config(viewport: (u32, u32)) -> std::path::PathBuf {
        let path = std::env::temp_dir().join(format!(
            "eidolon-size-{}-{:?}.json",
            std::process::id(),
            std::thread::current().id()
        ));
        let config = serde_json::json!({
            "viewport": { "width": viewport.0, "height": viewport.1 },
            "characters": []
        });
        std::fs::write(&path, config.to_string()).expect("write config");
        path
    }

    // ── preview initial size ──

    #[test]
    fn preview_initial_size_merges_scene_config_with_explicit_sides() {
        let path = write_config((300, 200));
        // No flags: the config's own size wins.
        assert_eq!(
            preview_initial_size(Some(&path), &viewport_args(&[])).unwrap(),
            (300, 200)
        );
        // A single side overrides only that side.
        assert_eq!(
            preview_initial_size(Some(&path), &viewport_args(&["--width", "400"])).unwrap(),
            (400, 200)
        );
        assert_eq!(
            preview_initial_size(Some(&path), &viewport_args(&["--height", "240"])).unwrap(),
            (300, 240)
        );
        assert_eq!(
            preview_initial_size(
                Some(&path),
                &viewport_args(&["--width", "400", "--height", "240"])
            )
            .unwrap(),
            (400, 240)
        );
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn preview_initial_size_defaults_to_800x600_for_a_single_skin() {
        assert_eq!(
            preview_initial_size(None, &viewport_args(&[])).unwrap(),
            (800, 600)
        );
        assert_eq!(
            preview_initial_size(None, &viewport_args(&["--width", "400"])).unwrap(),
            (400, 600)
        );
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
                    "animation": "walk",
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
        assert_eq!(spec.viewport, Viewport::new(800, 600));
        let character = &spec.characters[0];
        assert_eq!(character.texture, "steve.png");
        assert_eq!(character.skin_type, SkinType::Slim);
        assert_eq!(character.animation, AnimationPreset::Walk);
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
animation = "idle"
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
                    "animation": "idle",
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
        let spec =
            SceneSpec::single_skin("skin.png", Viewport::new(800, 600)).with_overrides(overrides);
        let character = &spec.characters[0];
        assert_eq!(character.skin_type, SkinType::Slim);
        assert_eq!(character.nametag.as_deref(), Some("Steve"));
        assert_eq!(character.animation, AnimationPreset::Wave);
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
                    "animation": "idle",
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
        assert_eq!(camera.target, Some([7.0, 8.0, 9.0]));
        assert_eq!(camera.yaw, Some(0.0));
        assert_eq!(camera.pitch, Some(22.0));
        assert_eq!(camera.zoom, Some(2.0));
        assert_eq!(camera.projection, Some(Projection::Perspective));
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
                    "animation": "idle",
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
