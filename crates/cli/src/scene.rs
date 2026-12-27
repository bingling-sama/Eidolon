use std::path::Path;
use std::time::Duration;

use eidolon_core::{
    animation::{AnimationPreset, LoopMode, SceneAnimation},
    back_equipment::{BackEquipment, BackEquipmentKind},
    background::{Background, BackgroundFit},
    camera::{Camera, ViewPreset},
    character::{Character, Posture, SkinType},
    error::EidolonError,
    renderer::Renderer,
    scene::Scene,
    visibility::{BodyPartId, BodyVisibility},
};
use serde::{Deserialize, Serialize};

use crate::args::SceneArgs;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SceneConfigFile {
    #[serde(default)]
    pub camera: Option<CameraConfig>,
    pub characters: Vec<CharacterConfig>,
    #[serde(default)]
    pub background: Option<BackgroundConfig>,
}

/// Background section of a scene config. Exactly one of `color`, `image`, or `panorama`
/// must be present; the loader validates this.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BackgroundConfig {
    #[serde(default)]
    pub color: Option<[f64; 4]>,
    #[serde(default)]
    pub image: Option<BackgroundImageConfig>,
    #[serde(default)]
    pub panorama: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BackgroundImageConfig {
    pub path: String,
    #[serde(default = "default_background_fit", with = "background_fit_serde")]
    pub fit: BackgroundFit,
}

fn default_background_fit() -> BackgroundFit {
    BackgroundFit::Cover
}

/// Serde bridge for [`BackgroundFit`]: an invalid `fit` string fails at parse time instead of
/// surfacing only when the scene is loaded.
mod background_fit_serde {
    use eidolon_core::background::BackgroundFit;
    use serde::{Deserialize, Deserializer, Serializer};

    pub fn serialize<S: Serializer>(fit: &BackgroundFit, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(fit.as_str())
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(
        deserializer: D,
    ) -> Result<BackgroundFit, D::Error> {
        let raw = String::deserialize(deserializer)?;
        raw.parse().map_err(serde::de::Error::custom)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CameraConfig {
    #[serde(default = "default_cam_yaw")]
    pub yaw: f32,
    #[serde(default = "default_cam_pitch")]
    pub pitch: f32,
    #[serde(default = "default_cam_scale")]
    pub scale: f32,
    #[serde(default)]
    pub target: Option<[f32; 3]>,
}

fn default_cam_yaw() -> f32 {
    180.0
}
fn default_cam_pitch() -> f32 {
    90.0
}
fn default_cam_scale() -> f32 {
    1.0
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CharacterConfig {
    pub skin: String,
    #[serde(default = "default_skin_type")]
    pub skin_type: String,
    #[serde(default)]
    pub position: [f32; 3],
    #[serde(default)]
    pub rotation: [f32; 3],
    #[serde(default = "default_posture")]
    pub posture: String,
    /// Whether the animation of `posture` repeats, instead of holding its last pose.
    #[serde(default = "default_true", rename = "loop")]
    pub looping: bool,
    #[serde(default)]
    pub nametag: Option<String>,
    #[serde(default = "default_true")]
    pub nametag_see_through: bool,
    #[serde(default)]
    pub cape: Option<String>,
    #[serde(default)]
    pub elytra: Option<String>,
    #[serde(default)]
    pub body_visibility: BodyVisibilityConfig,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PartVisibilityConfig {
    #[serde(default = "default_true")]
    pub inner: bool,
    #[serde(default = "default_true")]
    pub outer: bool,
}

impl Default for PartVisibilityConfig {
    fn default() -> Self {
        Self {
            inner: true,
            outer: true,
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BodyVisibilityConfig {
    #[serde(default)]
    pub head: PartVisibilityConfig,
    #[serde(default)]
    pub body: PartVisibilityConfig,
    #[serde(default)]
    pub right_arm: PartVisibilityConfig,
    #[serde(default)]
    pub left_arm: PartVisibilityConfig,
    #[serde(default)]
    pub right_leg: PartVisibilityConfig,
    #[serde(default)]
    pub left_leg: PartVisibilityConfig,
}

impl From<&BodyVisibilityConfig> for BodyVisibility {
    fn from(config: &BodyVisibilityConfig) -> Self {
        let mut visibility = Self::default();
        for (part, value) in [
            (BodyPartId::Head, &config.head),
            (BodyPartId::Body, &config.body),
            (BodyPartId::RightArm, &config.right_arm),
            (BodyPartId::LeftArm, &config.left_arm),
            (BodyPartId::RightLeg, &config.right_leg),
            (BodyPartId::LeftLeg, &config.left_leg),
        ] {
            visibility.set_part(part, value.inner, value.outer);
        }
        visibility
    }
}

fn default_skin_type() -> String {
    "classic".to_string()
}
fn default_posture() -> String {
    "idle".to_string()
}
fn default_true() -> bool {
    true
}

#[derive(Debug)]
pub enum SceneConfigError {
    Io(std::io::Error),
    Json(serde_json::Error),
    Toml(toml::de::Error),
    InvalidSkinType(String),
    InvalidPosture(String),
    InvalidPath(String),
    InvalidBackground(String),
    NoCharacters,
    Core(EidolonError),
}

impl std::fmt::Display for SceneConfigError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Io(e) => write!(f, "scene config I/O error: {e}"),
            Self::Json(e) => write!(f, "scene config JSON parse error: {e}"),
            Self::Toml(e) => write!(f, "scene config TOML parse error: {e}"),
            Self::InvalidSkinType(s) => write!(f, "invalid skin_type: {s}"),
            Self::InvalidPosture(s) => write!(f, "invalid posture: {s}"),
            Self::InvalidPath(s) => write!(f, "invalid path in scene config: {s}"),
            Self::InvalidBackground(s) => write!(f, "invalid background in scene config: {s}"),
            Self::NoCharacters => write!(f, "scene config must contain at least one character"),
            Self::Core(e) => write!(f, "core renderer error in scene config: {e}"),
        }
    }
}

impl std::error::Error for SceneConfigError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Io(e) => Some(e),
            Self::Json(e) => Some(e),
            Self::Toml(e) => Some(e),
            Self::Core(e) => Some(e),
            _ => None,
        }
    }
}

impl From<std::io::Error> for SceneConfigError {
    fn from(e: std::io::Error) -> Self {
        Self::Io(e)
    }
}

impl From<serde_json::Error> for SceneConfigError {
    fn from(e: serde_json::Error) -> Self {
        Self::Json(e)
    }
}

impl From<toml::de::Error> for SceneConfigError {
    fn from(e: toml::de::Error) -> Self {
        Self::Toml(e)
    }
}

impl From<EidolonError> for SceneConfigError {
    fn from(e: EidolonError) -> Self {
        Self::Core(e)
    }
}

impl CharacterConfig {
    pub fn parse_skin_type(&self) -> Result<SkinType, SceneConfigError> {
        match self.skin_type.to_lowercase().as_str() {
            "classic" => Ok(SkinType::Classic),
            "slim" => Ok(SkinType::Slim),
            other => Err(SceneConfigError::InvalidSkinType(other.to_string())),
        }
    }

    pub fn parse_posture(&self) -> Result<AnimationPreset, SceneConfigError> {
        self.posture
            .parse()
            .map_err(|_| SceneConfigError::InvalidPosture(self.posture.clone()))
    }
}

pub fn parse_scene_config_str(
    content: &str,
    is_toml: bool,
) -> Result<SceneConfigFile, SceneConfigError> {
    if is_toml {
        toml::from_str(content).map_err(SceneConfigError::Toml)
    } else {
        serde_json::from_str(content).map_err(SceneConfigError::Json)
    }
}

/// A scene ready for `render` and `preview`, with the animation that poses its characters.
pub struct LoadedScene {
    pub scene: Scene,
    pub animation: SceneAnimation,
    /// Joint angles that stay fixed while the characters are animated.
    pub posture_overrides: PostureOverrides,
}

impl LoadedScene {
    /// Pose every character as animated at the clock's current position.
    pub fn pose(&mut self) {
        for (character, posture) in self
            .scene
            .characters
            .iter_mut()
            .zip(self.animation.postures())
        {
            character.posture = self.posture_overrides.apply(posture);
        }
    }

    /// Pose every character as animated at an explicit clock position.
    pub fn pose_at(&mut self, time: Duration) {
        self.animation.clock_mut().seek_to(time);
        self.pose();
    }
}

/// Load the scene that `render` and `preview` show: a scene config, or a single skin.
///
/// `output_size` is only used for the aspect ratio of the initial framing.
pub fn load_scene(
    renderer: &Renderer,
    skin: Option<&str>,
    scene_config: Option<&Path>,
    args: &SceneArgs,
    output_size: (u32, u32),
) -> Result<LoadedScene, Box<dyn std::error::Error>> {
    let mut loaded = if let Some(config_path) = scene_config {
        load_scene_from_config(renderer, config_path, args.into(), output_size)?
    } else if let Some(skin) = skin {
        load_scene_from_skin(renderer, skin, args, output_size)?
    } else {
        return Err("skin path or --scene-config must be provided".into());
    };
    // Explicit background flags override the config's background.
    if let Some(background) = background_from_scene_args(renderer, args)? {
        loaded.scene.background = Some(background);
    }
    loaded.pose();
    Ok(loaded)
}

fn load_scene_from_skin(
    renderer: &Renderer,
    skin: &str,
    args: &SceneArgs,
    output_size: (u32, u32),
) -> Result<LoadedScene, EidolonError> {
    let state = SceneState::from(args);
    let mut character = Character::from_body(renderer.load_body(skin, state.skin_type)?);
    state.apply_to(&mut character);
    let atlas_path = args.cape.as_deref().or(args.elytra.as_deref());
    if let (Some(path), Some(kind)) = (atlas_path, state.back_equipment_kind) {
        let atlas = renderer.load_back_equipment_atlas(path)?;
        character.equip(BackEquipment::new(atlas, kind));
    }

    let mut scene = Scene::with_characters(vec![character], Camera::default());
    auto_frame(&mut scene, output_size);
    CameraOverrides::from(args).apply(&mut scene.camera);
    Ok(LoadedScene {
        scene,
        animation: SceneAnimation::new([args.posture.animation_preset()]),
        posture_overrides: args.into(),
    })
}

fn auto_frame(scene: &mut Scene, (width, height): (u32, u32)) {
    let aspect = if width > 0 && height > 0 {
        width as f32 / height as f32
    } else {
        16.0 / 9.0
    };
    scene.auto_frame_camera(60.0, aspect);
}

fn load_scene_from_config(
    renderer: &Renderer,
    config_path: &Path,
    camera_overrides: CameraOverrides,
    output_size: (u32, u32),
) -> Result<LoadedScene, SceneConfigError> {
    let content = std::fs::read_to_string(config_path)?;
    let is_toml = config_path
        .extension()
        .and_then(|s| s.to_str())
        .is_some_and(|ext| ext.eq_ignore_ascii_case("toml"));
    let config = parse_scene_config_str(&content, is_toml)?;
    if config.characters.is_empty() {
        return Err(SceneConfigError::NoCharacters);
    }
    let base_dir = config_path.parent().unwrap_or_else(|| Path::new("."));

    let (camera, explicit_camera) = if let Some(cam) = config.camera {
        (
            Camera {
                yaw: cam.yaw,
                pitch: cam.pitch,
                scale: cam.scale,
                target: cam.target.unwrap_or([0.0, 1.0, 0.0]),
                projection: Default::default(),
            },
            true,
        )
    } else {
        (Camera::default(), false)
    };

    let mut scene = Scene::new(camera);
    let mut animation = SceneAnimation::new([]);

    for char_cfg in config.characters {
        let skin_type = char_cfg.parse_skin_type()?;
        let skin_path = base_dir.join(&char_cfg.skin);
        let skin_path_str = skin_path.to_str().ok_or_else(|| {
            SceneConfigError::InvalidPath(format!(
                "invalid unicode in skin path: {}",
                skin_path.display()
            ))
        })?;

        let body = renderer.load_body(skin_path_str, skin_type)?;
        let mut character = Character::from_body(body);
        character.position = cgmath::Vector3::new(
            char_cfg.position[0],
            char_cfg.position[1],
            char_cfg.position[2],
        );
        character.rotation = cgmath::Vector3::new(
            char_cfg.rotation[0],
            char_cfg.rotation[1],
            char_cfg.rotation[2],
        );
        animation.push(char_cfg.parse_posture()?);
        if !char_cfg.looping {
            animation.set_loop_mode(scene.characters.len(), LoopMode::Once);
        }
        character.nametag = char_cfg.nametag;
        character.nametag_see_through = char_cfg.nametag_see_through;
        character.body_visibility = (&char_cfg.body_visibility).into();

        if let Some(cape_rel) = char_cfg.cape {
            let cape_path = base_dir.join(cape_rel);
            let cape_path_str = cape_path.to_str().ok_or_else(|| {
                SceneConfigError::InvalidPath(format!(
                    "invalid unicode in cape path: {}",
                    cape_path.display()
                ))
            })?;
            let atlas = renderer.load_back_equipment_atlas(cape_path_str)?;
            character.equip(BackEquipment::new(atlas, BackEquipmentKind::Cape));
        } else if let Some(elytra_rel) = char_cfg.elytra {
            let elytra_path = base_dir.join(elytra_rel);
            let elytra_path_str = elytra_path.to_str().ok_or_else(|| {
                SceneConfigError::InvalidPath(format!(
                    "invalid unicode in elytra path: {}",
                    elytra_path.display()
                ))
            })?;
            let atlas = renderer.load_back_equipment_atlas(elytra_path_str)?;
            character.equip(BackEquipment::new(atlas, BackEquipmentKind::Elytra));
        }

        scene.add_character(character);
    }

    if !explicit_camera {
        auto_frame(&mut scene, output_size);
    }

    if let Some(bg_config) = &config.background {
        scene.background = Some(load_background_from_config(renderer, base_dir, bg_config)?);
    }

    camera_overrides.apply(&mut scene.camera);
    Ok(LoadedScene {
        scene,
        animation,
        posture_overrides: PostureOverrides::default(),
    })
}

/// Resolved selection from a background config section (pure, renderer-free).
#[derive(Debug)]
enum BackgroundSelection {
    Color([f64; 4]),
    Image { path: String, fit: BackgroundFit },
    Panorama(String),
}

/// Validate a background config section: exactly one of `color`/`image`/`panorama`.
fn select_background_config(
    config: &BackgroundConfig,
) -> Result<BackgroundSelection, SceneConfigError> {
    let present = [
        config.color.is_some(),
        config.image.is_some(),
        config.panorama.is_some(),
    ]
    .into_iter()
    .filter(|p| *p)
    .count();
    if present != 1 {
        return Err(SceneConfigError::InvalidBackground(
            "exactly one of 'color', 'image', or 'panorama' must be set".to_string(),
        ));
    }

    if let Some(color) = config.color {
        return Ok(BackgroundSelection::Color(color));
    }

    if let Some(image) = &config.image {
        return Ok(BackgroundSelection::Image {
            path: image.path.clone(),
            fit: image.fit,
        });
    }

    Ok(BackgroundSelection::Panorama(
        config.panorama.clone().expect("presence validated above"),
    ))
}

/// Load the scene background described by a config section. Exactly one of `color`, `image`,
/// or `panorama` must be present; image/panorama paths resolve relative to the config file.
fn load_background_from_config(
    renderer: &Renderer,
    base_dir: &Path,
    config: &BackgroundConfig,
) -> Result<Background, SceneConfigError> {
    let join = |rel: &str| -> Result<String, SceneConfigError> {
        let path = base_dir.join(rel);
        path.to_str().map(str::to_owned).ok_or_else(|| {
            SceneConfigError::InvalidPath(format!(
                "invalid unicode in background path: {}",
                path.display()
            ))
        })
    };

    match select_background_config(config)? {
        BackgroundSelection::Color(color) => Ok(Background::Color(color)),
        BackgroundSelection::Image { path, fit } => {
            Ok(renderer.load_background_image(&join(&path)?)?.with_fit(fit))
        }
        BackgroundSelection::Panorama(path) => Ok(renderer.load_panorama(&join(&path)?)?),
    }
}

/// Load the background from CLI flags (`--background-image` / `--panorama`).
/// Returns `None` when neither flag is given.
fn background_from_scene_args(
    renderer: &Renderer,
    args: &SceneArgs,
) -> Result<Option<Background>, EidolonError> {
    if let Some(path) = &args.background_image {
        let background = renderer.load_background_image(path)?;
        Ok(Some(background.with_fit(args.background_fit.into())))
    } else if let Some(path) = &args.panorama {
        Ok(Some(renderer.load_panorama(path)?))
    } else {
        Ok(None)
    }
}

/// The same flag precedence applies to single skins, configured scenes and preview.
#[derive(Clone, Copy, Debug)]
struct CameraOverrides {
    preset: Option<ViewPreset>,
    yaw: Option<f32>,
    pitch: Option<f32>,
    zoom: Option<f32>,
}

impl From<&SceneArgs> for CameraOverrides {
    fn from(scene: &SceneArgs) -> Self {
        Self {
            preset: scene.view.map(Into::into),
            yaw: scene.cam_yaw,
            pitch: scene.cam_pitch,
            zoom: scene.cam_zoom,
        }
    }
}

impl CameraOverrides {
    fn apply(self, camera: &mut Camera) {
        if let Some(preset) = self.preset {
            camera.set_view_preset(preset);
        }
        if let Some(yaw) = self.yaw {
            camera.yaw = yaw;
        }
        if let Some(pitch) = self.pitch {
            camera.pitch = pitch;
        }
        if let Some(zoom) = self.zoom {
            camera.scale = zoom;
        }
    }
}

/// The single character described by CLI flags, apart from its textures and animation.
#[derive(Debug)]
struct SceneState {
    skin_type: SkinType,
    nametag: Option<String>,
    nametag_see_through: bool,
    back_equipment_kind: Option<BackEquipmentKind>,
    position: cgmath::Vector3<f32>,
    rotation: cgmath::Vector3<f32>,
    body_visibility: BodyVisibility,
}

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

impl From<&SceneArgs> for SceneState {
    fn from(scene: &SceneArgs) -> Self {
        Self {
            skin_type: if scene.slim {
                SkinType::Slim
            } else {
                SkinType::Classic
            },
            nametag: scene.nametag.clone(),
            nametag_see_through: !scene.disable_nametag_see_through,
            back_equipment_kind: scene
                .cape
                .as_ref()
                .map(|_| BackEquipmentKind::Cape)
                .or_else(|| scene.elytra.as_ref().map(|_| BackEquipmentKind::Elytra)),
            position: cgmath::Vector3::new(scene.pos_x, scene.pos_y, scene.pos_z),
            rotation: cgmath::Vector3::new(scene.rot_x, scene.rot_y, scene.rot_z),
            body_visibility: body_visibility_from_args(scene),
        }
    }
}

impl SceneState {
    fn apply_to(&self, character: &mut Character) {
        character.nametag = self.nametag.clone();
        character.nametag_see_through = self.nametag_see_through;
        character.position = self.position;
        character.rotation = self.rotation;
        character.body_visibility = self.body_visibility;
    }
}

fn body_visibility_from_args(scene: &SceneArgs) -> BodyVisibility {
    let mut visibility = BodyVisibility::default();
    if scene.hide_inner {
        visibility.set_inner_layers(false);
    }
    if scene.hide_outer {
        visibility.set_outer_layers(false);
    }
    for part in &scene.hide_parts {
        visibility.set_part((*part).into(), false, false);
    }
    visibility
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::args::PostureCli;

    fn default_scene() -> SceneArgs {
        SceneArgs {
            slim: false,
            nametag: None,
            disable_nametag_see_through: false,
            cape: None,
            elytra: None,
            hide_inner: false,
            hide_outer: false,
            hide_parts: Vec::new(),
            cape_pitch: None,
            elytra_pitch: None,
            elytra_spread: None,
            view: None,
            cam_yaw: None,
            cam_pitch: None,
            cam_zoom: None,
            background_image: None,
            panorama: None,
            background_fit: crate::args::BackgroundFitCli::Cover,
            posture: PostureCli::Idle,
            head_yaw: None,
            head_pitch: None,
            left_arm_roll: None,
            left_arm_pitch: None,
            right_arm_roll: None,
            right_arm_pitch: None,
            left_leg_pitch: None,
            right_leg_pitch: None,
            pos_x: 0.0,
            pos_y: 0.0,
            pos_z: 0.0,
            rot_x: 0.0,
            rot_y: 0.0,
            rot_z: 0.0,
        }
    }

    /// The posture that the CLI flags give a character before playback starts.
    fn initial_posture(args: &SceneArgs) -> Posture {
        let preset = args.posture.animation_preset();
        PostureOverrides::from(args).apply(preset.sample(preset.representative_time()))
    }

    fn resource(name: &str) -> String {
        format!("{}/../../resources/{name}", env!("CARGO_MANIFEST_DIR"))
    }

    fn temp_dir(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("eidolon-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("create temp dir");
        dir
    }

    fn load_skin(renderer: &Renderer, args: &SceneArgs) -> LoadedScene {
        let skin = resource("bingling_sama.png");
        load_scene(renderer, Some(&skin), None, args, (300, 200)).expect("load skin scene")
    }

    #[test]
    fn camera_flags_apply_to_render_and_preview_with_scene_config() {
        use crate::args::{Args, Command};
        use clap::{error::ErrorKind, Parser};
        use eidolon_core::camera::Projection;

        for command in ["render", "preview"] {
            let parse = |flags: &[&str]| {
                let mut argv = vec!["eidolon", command, "--scene-config", "scene.json"];
                argv.extend_from_slice(flags);
                Args::try_parse_from(argv).map(|args| match args.command {
                    Command::Render { scene, .. } | Command::Preview { scene, .. } => scene,
                    _ => unreachable!(),
                })
            };
            let base = Camera {
                yaw: 12.0,
                pitch: 34.0,
                target: [7.0, 8.0, 9.0],
                scale: 1.75,
                ..Camera::default()
            };
            let apply = |flags| {
                let mut camera = base;
                CameraOverrides::from(&parse(flags).unwrap()).apply(&mut camera);
                camera
            };
            assert_eq!(apply(&[]), base);
            let top = apply(&["--view", "top", "--cam-yaw", "0"]);
            assert_eq!((top.yaw, top.pitch, top.scale), (0.0, 180.0, 1.75));
            assert_eq!(top.target, base.target);
            assert_eq!(top.projection, Projection::Orthographic);
            let back = apply(&["--view", "back", "--cam-yaw", "180"]);
            assert_eq!(back.yaw, 180.0, "explicit old default still overrides");
            let left = apply(&["--view", "left", "--cam-pitch", "22", "--cam-zoom", "2"]);
            assert_eq!((left.yaw, left.pitch, left.scale), (270.0, 22.0, 2.0));
            assert_eq!(
                apply(&["--cam-pitch", "90"]).projection,
                Projection::Perspective
            );
            assert_eq!(
                parse(&["--view", "bottom"]).unwrap_err().kind(),
                ErrorKind::InvalidValue
            );
        }
    }

    #[test]
    fn scene_auto_frame_uses_output_size_and_keeps_explicit_camera() {
        let renderer = Renderer::new().expect("create headless renderer");
        let skin = resource("bingling_sama.png");

        let dir = std::env::temp_dir().join(format!("eidolon-scene-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("create temp dir");

        let overrides = CameraOverrides {
            preset: None,
            yaw: None,
            pitch: None,
            zoom: None,
        };

        // Horizontally spread characters without an explicit camera: the
        // initial auto-frame must use the requested output aspect ratio.
        let auto = serde_json::json!({
            "characters": [
                { "skin": skin, "position": [-4.0, 0.0, 0.0] },
                { "skin": skin, "position": [4.0, 0.0, 0.0] },
            ],
        });
        let auto_path = dir.join("auto.json");
        std::fs::write(&auto_path, serde_json::to_vec(&auto).expect("serialize"))
            .expect("write auto config");

        let landscape = load_scene_from_config(&renderer, &auto_path, overrides, (1920, 1080))
            .expect("load landscape scene")
            .scene;
        let portrait = load_scene_from_config(&renderer, &auto_path, overrides, (600, 1200))
            .expect("load portrait scene")
            .scene;

        assert!(
            portrait.camera.scale < landscape.camera.scale,
            "portrait output must zoom out further than landscape \
             ({} >= {})",
            portrait.camera.scale,
            landscape.camera.scale
        );
        assert_eq!(landscape.camera.target[0], 0.0);
        assert_eq!(portrait.camera.target[0], 0.0);

        // An explicit camera must win over auto-framing at every output size.
        let explicit = serde_json::json!({
            "camera": { "yaw": 45.0, "pitch": 30.0, "scale": 2.5, "target": [1.0, 2.0, 3.0] },
            "characters": [
                { "skin": skin, "position": [-4.0, 0.0, 0.0] },
                { "skin": skin, "position": [4.0, 0.0, 0.0] },
            ],
        });
        let explicit_path = dir.join("explicit.json");
        std::fs::write(
            &explicit_path,
            serde_json::to_vec(&explicit).expect("serialize"),
        )
        .expect("write explicit config");

        for size in [(1920, 1080), (600, 1200)] {
            let scene = load_scene_from_config(&renderer, &explicit_path, overrides, size)
                .expect("load explicit-camera scene")
                .scene;
            assert_eq!(scene.camera.yaw, 45.0);
            assert_eq!(scene.camera.pitch, 30.0);
            assert_eq!(scene.camera.scale, 2.5);
            assert_eq!(scene.camera.target, [1.0, 2.0, 3.0]);
        }

        std::fs::remove_dir_all(&dir).expect("clean temp dir");
    }

    #[test]
    fn background_config_requires_exactly_one_variant() {
        let empty = BackgroundConfig::default();
        assert!(select_background_config(&empty).is_err());

        let color = BackgroundConfig {
            color: Some([1.0, 1.0, 1.0, 1.0]),
            ..Default::default()
        };
        assert!(matches!(
            select_background_config(&color),
            Ok(BackgroundSelection::Color([1.0, 1.0, 1.0, 1.0]))
        ));

        let image = BackgroundConfig {
            image: Some(BackgroundImageConfig {
                path: "bg.png".to_string(),
                fit: BackgroundFit::Stretch,
            }),
            ..Default::default()
        };
        match select_background_config(&image) {
            Ok(BackgroundSelection::Image { path, fit }) => {
                assert_eq!(path, "bg.png");
                assert_eq!(fit, BackgroundFit::Stretch);
            }
            other => panic!("unexpected {other:?}"),
        }

        let panorama = BackgroundConfig {
            panorama: Some("sky.jpg".to_string()),
            ..Default::default()
        };
        assert!(matches!(
            select_background_config(&panorama),
            Ok(BackgroundSelection::Panorama(ref p)) if p == "sky.jpg"
        ));

        let both = BackgroundConfig {
            color: Some([0.0, 0.0, 0.0, 1.0]),
            image: Some(BackgroundImageConfig {
                path: "bg.png".to_string(),
                fit: BackgroundFit::Cover,
            }),
            ..Default::default()
        };
        assert!(select_background_config(&both).is_err());

        // An invalid fit string is rejected at parse time, not at load time.
        let bad_fit_json = r#"{
            "characters": [],
            "background": { "image": { "path": "bg.png", "fit": "fill" } }
        }"#;
        assert!(parse_scene_config_str(bad_fit_json, false).is_err());
    }

    #[test]
    fn scene_defaults_to_classic() {
        let state = SceneState::from(&default_scene());
        assert_eq!(state.skin_type, SkinType::Classic);
    }

    #[test]
    fn scene_slim_skin_type() {
        let mut scene = default_scene();
        scene.slim = true;
        let state = SceneState::from(&scene);
        assert_eq!(state.skin_type, SkinType::Slim);
    }

    #[test]
    fn scene_nametag_is_passed_to_character() {
        let mut scene = default_scene();
        scene.nametag = Some("Steve".to_owned());
        let state = SceneState::from(&scene);

        assert_eq!(state.nametag.as_deref(), Some("Steve"));
    }

    #[test]
    fn scene_can_disable_nametag_see_through() {
        let default_state = SceneState::from(&default_scene());
        assert!(default_state.nametag_see_through);

        let mut scene = default_scene();
        scene.disable_nametag_see_through = true;
        let state = SceneState::from(&scene);
        assert!(!state.nametag_see_through);
    }

    #[test]
    fn scene_cape_path_enables_cape_rendering() {
        let mut scene = default_scene();
        scene.cape = Some("cape.png".to_owned());
        let state = SceneState::from(&scene);
        assert_eq!(state.back_equipment_kind, Some(BackEquipmentKind::Cape));
    }

    #[test]
    fn scene_elytra_path_enables_elytra_rendering() {
        let mut scene = default_scene();
        scene.elytra = Some("elytra.png".to_owned());
        let state = SceneState::from(&scene);
        assert_eq!(state.back_equipment_kind, Some(BackEquipmentKind::Elytra));
    }

    #[test]
    fn scene_visibility_defaults_to_all_visible() {
        let state = SceneState::from(&default_scene());
        assert_eq!(state.body_visibility, BodyVisibility::default());
    }

    #[test]
    fn scene_visibility_applies_batch_and_part_hides() {
        let mut scene = default_scene();
        scene.hide_outer = true;
        scene.hide_parts = vec![crate::args::BodyPartCli::Head];
        let state = SceneState::from(&scene);

        assert!(!state.body_visibility.head.inner);
        assert!(!state.body_visibility.head.outer);
        assert!(state.body_visibility.body.inner);
        assert!(!state.body_visibility.body.outer);
    }

    #[test]
    fn partial_scene_visibility_config_defaults_omitted_layers_to_visible() {
        let config = parse_scene_config_str(
            r#"{"characters":[{"skin":"skin.png","body_visibility":{"head":{"outer":false}}}]}"#,
            false,
        )
        .unwrap();
        let visibility: BodyVisibility = (&config.characters[0].body_visibility).into();

        assert!(visibility.head.inner);
        assert!(!visibility.head.outer);
        assert_eq!(
            visibility.body,
            eidolon_core::visibility::PartVisibility::default()
        );
    }

    #[test]
    fn scene_visibility_config_rejects_unknown_fields_and_invalid_types() {
        assert!(parse_scene_config_str(
            r#"{"characters":[{"skin":"skin.png","body_visibility":{"head":{"visible":false}}}]}"#,
            false,
        )
        .is_err());
        assert!(parse_scene_config_str(
            r#"{"characters":[{"skin":"skin.png","body_visibility":{"head":{"inner":"false"}}}]}"#,
            false,
        )
        .is_err());
    }

    #[test]
    fn toml_visibility_config_matches_json_defaults_and_values() {
        let config = parse_scene_config_str(
            r#"
                [[characters]]
                skin = "skin.png"

                [characters.body_visibility.head]
                outer = false
            "#,
            true,
        )
        .unwrap();
        let visibility: BodyVisibility = (&config.characters[0].body_visibility).into();

        assert!(visibility.head.inner);
        assert!(!visibility.head.outer);
        assert_eq!(
            visibility.right_leg,
            eidolon_core::visibility::PartVisibility::default()
        );
    }

    #[test]
    fn visibility_config_round_trips_through_json_and_toml() {
        let config = parse_scene_config_str(
            r#"{"characters":[{"skin":"skin.png","body_visibility":{"head":{"inner":false,"outer":true},"left_leg":{"outer":false}}}]}"#,
            false,
        )
        .unwrap();
        let json = serde_json::to_string(&config).expect("serialize JSON config");
        let json_round_trip = parse_scene_config_str(&json, false).unwrap();
        assert_eq!(
            BodyVisibility::from(&json_round_trip.characters[0].body_visibility),
            BodyVisibility::from(&config.characters[0].body_visibility)
        );

        let toml = toml::to_string(&config).expect("serialize TOML config");
        let toml_round_trip = parse_scene_config_str(&toml, true).unwrap();
        assert_eq!(
            BodyVisibility::from(&toml_round_trip.characters[0].body_visibility),
            BodyVisibility::from(&config.characters[0].body_visibility)
        );
    }

    #[test]
    fn scene_cape_pitch_overrides_posture() {
        let mut scene = default_scene();
        scene.posture = PostureCli::Run;
        scene.cape_pitch = Some(25.0);
        assert_eq!(initial_posture(&scene).cape_pitch, 25.0);
    }

    #[test]
    fn scene_joint_override_overrides_posture() {
        let mut scene = default_scene();
        scene.posture = PostureCli::Idle;
        scene.head_yaw = Some(42.0);
        scene.left_leg_pitch = Some(-15.0);
        let posture = initial_posture(&scene);
        assert_eq!(posture.head_yaw, 42.0);
        assert_eq!(posture.left_leg_pitch, -15.0);
        assert_eq!(posture.head_pitch, 0.0); // not overridden
    }

    #[test]
    fn animation_sample_is_modified_only_by_explicit_overrides() {
        let mut scene = default_scene();
        scene.head_yaw = Some(42.0);
        scene.elytra_spread = Some(33.0);
        let sampled = AnimationPreset::Walk.sample(AnimationPreset::Walk.cycle_duration() / 4);

        let posture = PostureOverrides::from(&scene).apply(sampled);

        assert_eq!(posture.head_yaw, 42.0);
        assert_eq!(posture.elytra_roll, 33.0);
        assert_eq!(posture.left_leg_pitch, sampled.left_leg_pitch);
        assert_eq!(posture.right_arm_pitch, sampled.right_arm_pitch);
    }

    #[test]
    fn scene_world_position_and_rotation() {
        let mut scene = default_scene();
        scene.pos_x = 1.0;
        scene.pos_y = 2.0;
        scene.pos_z = 3.0;
        scene.rot_x = 10.0;
        scene.rot_y = 20.0;
        scene.rot_z = 30.0;
        let state = SceneState::from(&scene);
        assert_eq!(state.position.x, 1.0);
        assert_eq!(state.position.y, 2.0);
        assert_eq!(state.position.z, 3.0);
        assert_eq!(state.rotation.x, 10.0);
        assert_eq!(state.rotation.y, 20.0);
        assert_eq!(state.rotation.z, 30.0);
    }

    #[test]
    fn parse_scene_config_json_and_toml() {
        let json_data = r#"{
            "camera": {
                "yaw": 195.0,
                "pitch": 80.0,
                "scale": 1.5
            },
            "characters": [
                {
                    "skin": "steve.png",
                    "skin_type": "classic",
                    "position": [-1.0, 0.0, 0.5],
                    "posture": "walk",
                    "nametag": "Steve"
                },
                {
                    "skin": "alex.png",
                    "skin_type": "slim",
                    "posture": "wave"
                }
            ]
        }"#;

        let parsed_json = parse_scene_config_str(json_data, false).unwrap();
        assert_eq!(parsed_json.characters.len(), 2);
        let cam = parsed_json.camera.unwrap();
        assert_eq!(cam.yaw, 195.0);
        assert_eq!(cam.scale, 1.5);
        assert_eq!(parsed_json.characters[0].skin, "steve.png");
        assert_eq!(
            parsed_json.characters[0].parse_skin_type().unwrap(),
            SkinType::Classic
        );
        assert_eq!(
            parsed_json.characters[1].parse_skin_type().unwrap(),
            SkinType::Slim
        );

        let toml_data = r#"
            [camera]
            yaw = 200.0
            pitch = 85.0
            scale = 2.0

            [[characters]]
            skin = "steve.png"
            posture = "idle"
        "#;
        let parsed_toml = parse_scene_config_str(toml_data, true).unwrap();
        assert_eq!(parsed_toml.characters.len(), 1);
        assert_eq!(parsed_toml.camera.unwrap().yaw, 200.0);
    }

    #[test]
    fn skin_scene_is_framed_like_a_scene_config_with_the_same_character() {
        let renderer = Renderer::new().expect("create headless renderer");
        let dir = temp_dir("skin-scene");
        let config = serde_json::json!({
            "characters": [{
                "skin": resource("bingling_sama.png"),
                "position": [8.0, 3.0, -5.0],
                "posture": "walk",
            }],
        });
        let config_path = dir.join("scene.json");
        std::fs::write(&config_path, config.to_string()).expect("write config");
        let mut args = default_scene();
        (args.pos_x, args.pos_y, args.pos_z) = (8.0, 3.0, -5.0);
        args.posture = PostureCli::Walk;

        let from_skin = load_skin(&renderer, &args);
        let from_config = load_scene(
            &renderer,
            None,
            Some(&config_path),
            &default_scene(),
            (300, 200),
        )
        .expect("load configured scene");

        assert_eq!(from_skin.scene.camera, from_config.scene.camera);
        assert_eq!(from_skin.animation, from_config.animation);
        assert_eq!(
            from_skin.scene.characters[0].posture,
            from_config.scene.characters[0].posture
        );
        std::fs::remove_dir_all(&dir).expect("clean temp dir");
    }

    #[test]
    fn distant_skin_is_visible_unless_the_camera_is_overridden() {
        let renderer = Renderer::new().expect("create headless renderer");
        let mut args = default_scene();
        args.pos_x = 100.0;
        let framed = load_skin(&renderer, &args).scene;
        assert_eq!(framed.camera.target[0], 100.0);
        let image = renderer
            .render_scene(&framed, 120, 80)
            .expect("render distant skin");
        assert!(image.pixels().any(|pixel| pixel[3] > 0));

        args.cam_yaw = Some(45.0);
        args.cam_pitch = Some(30.0);
        args.cam_zoom = Some(2.5);
        let camera = load_skin(&renderer, &args).scene.camera;
        assert_eq!((camera.yaw, camera.pitch, camera.scale), (45.0, 30.0, 2.5));
    }

    #[test]
    fn configured_characters_are_seeded_and_animated_independently() {
        let renderer = Renderer::new().expect("create headless renderer");
        let dir = temp_dir("animated-scene");
        let skin = resource("bingling_sama.png");
        let config = serde_json::json!({
            "characters": [
                { "skin": skin, "posture": "walk" },
                { "skin": skin, "posture": "wave", "position": [2.0, 0.0, 0.0] },
            ],
        });
        let config_path = dir.join("scene.json");
        std::fs::write(&config_path, config.to_string()).expect("write config");

        let mut loaded = load_scene(
            &renderer,
            None,
            Some(&config_path),
            &default_scene(),
            (300, 200),
        )
        .expect("load configured scene");
        let postures = |loaded: &LoadedScene| {
            loaded
                .scene
                .characters
                .iter()
                .map(|character| character.posture)
                .collect::<Vec<_>>()
        };
        let (walk, wave) = (AnimationPreset::Walk, AnimationPreset::Wave);
        assert_eq!(
            postures(&loaded),
            [
                walk.sample(walk.representative_time()),
                wave.sample(wave.representative_time()),
            ]
        );

        loaded.pose_at(Duration::from_millis(300));
        assert_eq!(
            postures(&loaded),
            [
                walk.sample(Duration::from_millis(550)),
                wave.sample(Duration::from_millis(300)),
            ]
        );
        std::fs::remove_dir_all(&dir).expect("clean temp dir");
    }

    #[test]
    fn configured_character_without_loop_holds_its_last_pose() {
        let renderer = Renderer::new().expect("create headless renderer");
        let dir = temp_dir("once-scene");
        let skin = resource("bingling_sama.png");
        let config = serde_json::json!({
            "characters": [
                { "skin": skin, "posture": "wave", "loop": false },
                { "skin": skin, "posture": "walk" },
            ],
        });
        let config_path = dir.join("scene.json");
        std::fs::write(&config_path, config.to_string()).expect("write config");
        let mut loaded = load_scene(
            &renderer,
            None,
            Some(&config_path),
            &default_scene(),
            (300, 200),
        )
        .expect("load configured scene");

        // An animated render still lasts for the common cycle.
        assert_eq!(loaded.animation.cycle_duration(), Duration::from_secs(6));
        let last = AnimationPreset::Wave.sample(Duration::from_millis(1_199));
        for millis in [1_200, 1_700, 5_900] {
            loaded.pose_at(Duration::from_millis(millis));
            assert_eq!(loaded.scene.characters[0].posture, last);
            assert_eq!(
                loaded.scene.characters[1].posture,
                AnimationPreset::Walk.sample(Duration::from_millis(250 + millis))
            );
        }
        std::fs::remove_dir_all(&dir).expect("clean temp dir");
    }

    #[test]
    fn scene_config_without_characters_is_rejected() {
        let renderer = Renderer::new().expect("create headless renderer");
        let dir = temp_dir("empty-scene");
        for (name, content) in [
            ("scene.json", r#"{"characters": []}"#),
            ("scene.toml", "characters = []"),
        ] {
            let config_path = dir.join(name);
            std::fs::write(&config_path, content).expect("write config");
            let error = load_scene(
                &renderer,
                None,
                Some(&config_path),
                &default_scene(),
                (300, 200),
            )
            .err()
            .expect("empty scene must be rejected");
            assert!(error.to_string().contains("at least one character"));
        }
        std::fs::remove_dir_all(&dir).expect("clean temp dir");
    }

    #[test]
    fn posture_overrides_and_visibility_hold_on_every_animated_frame() {
        let renderer = Renderer::new().expect("create headless renderer");
        let mut args = default_scene();
        args.posture = PostureCli::Walk;
        args.head_yaw = Some(42.0);
        args.hide_outer = true;
        let mut loaded = load_skin(&renderer, &args);

        for millis in [0, 200, 700] {
            loaded.pose_at(Duration::from_millis(millis));
            let character = &loaded.scene.characters[0];
            let sampled = AnimationPreset::Walk.sample(Duration::from_millis(250 + millis));
            assert_eq!(character.posture.head_yaw, 42.0);
            assert_eq!(character.posture.left_leg_pitch, sampled.left_leg_pitch);
            assert!(character.body_visibility.head.inner);
            assert!(!character.body_visibility.head.outer);
        }
    }
}
