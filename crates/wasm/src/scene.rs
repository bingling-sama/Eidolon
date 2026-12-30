//! The scene behind a canvas, independent of browser types so that it can be tested natively.
//!
//! This is a thin wrapper over core's [`Scene`] and [`SceneController`]: every character is
//! addressed by its stable [`CharacterId`], the shared clock, camera and background live in the
//! core scene, and camera/playback interaction is delegated to the controller. The only state
//! that stays here is what the browser adds on top of core: the elytra override (which the Studio
//! can fix while the animation plays) and the loop mode the caller last requested.

// The renderer-facing accessors are only exercised from `renderer.rs`, which is compiled for the
// wasm32 target; the native build keeps this module around purely for its unit tests.
#![cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]

use std::collections::HashMap;
use std::time::Duration;

use eidolon_core::animation::{AnimationClock, AnimationPreset, LoopMode};
use eidolon_core::background::{Background, BackgroundFit};
use eidolon_core::camera::Camera;
use eidolon_core::character::{Character, SkinType};
use eidolon_core::controller::SceneController;
use eidolon_core::error::EidolonError;
use eidolon_core::limits::DEFAULT_FOV_DEG;
use eidolon_core::scene::{CharacterId, Scene};
use eidolon_core::visibility::BodyPartId;

/// The scene behind a canvas: core's [`Scene`] wrapped by a [`SceneController`], plus the
/// browser-only extras that core does not model.
pub struct CanvasScene {
    controller: SceneController,
    /// Elytra pitch and spread that replace the animated values, keyed by character.
    elytra_overrides: HashMap<CharacterId, (f32, f32)>,
    /// The loop mode the caller last requested for each character (default [`LoopMode::Loop`]).
    loop_modes: HashMap<CharacterId, LoopMode>,
    /// Whether the caller has chosen a camera, which stops new characters from reframing it.
    camera_chosen: bool,
    canvas_size: (u32, u32),
    background_fit: BackgroundFit,
}

impl CanvasScene {
    pub fn new(canvas_size: (u32, u32)) -> Self {
        Self {
            controller: SceneController::new(Scene::new(Camera::default())),
            elytra_overrides: HashMap::new(),
            loop_modes: HashMap::new(),
            camera_chosen: false,
            canvas_size,
            background_fit: BackgroundFit::default(),
        }
    }

    /// The scene to draw, or an error while it has no characters.
    pub fn renderable(&self) -> Result<&Scene, EidolonError> {
        let scene = self.controller.scene();
        if scene.is_empty() {
            return Err(EidolonError::invalid_state(
                "the scene has no characters; call add_character first",
            ));
        }
        Ok(scene)
    }

    /// The underlying core scene, for read-only inspection (`toSceneSpec`).
    pub fn scene(&self) -> &Scene {
        self.controller.scene()
    }

    /// Mutable access to the underlying core scene, for setup that the controller does not
    /// mediate (`loadScene`).
    pub fn scene_mut(&mut self) -> &mut Scene {
        self.controller.scene_mut()
    }

    // ── Characters ──

    /// Add an idle character and, unless the caller has chosen a camera, frame all characters.
    pub fn add(&mut self, character: Character) -> CharacterId {
        let id = self.controller.scene_mut().add_character(character);
        self.loop_modes.insert(id, LoopMode::Loop);
        self.pose();
        if !self.camera_chosen {
            let (width, height) = self.canvas_size;
            let aspect = width.max(1) as f32 / height.max(1) as f32;
            self.controller
                .scene_mut()
                .auto_frame_camera(DEFAULT_FOV_DEG, aspect);
        }
        id
    }

    pub fn remove(&mut self, id: CharacterId) -> Result<(), EidolonError> {
        self.controller.scene_mut().remove_character(id)?;
        self.elytra_overrides.remove(&id);
        self.loop_modes.remove(&id);
        Ok(())
    }

    /// Remove every character and let the next one frame the camera again. The camera,
    /// background, and animation clock stay as they are; IDs start over because the underlying
    /// scene is replaced.
    pub fn clear(&mut self) {
        let camera = self.controller.scene().camera;
        let background = self.controller.scene_mut().background.take();
        let clock = *self.controller.scene().clock();
        self.controller = SceneController::new(Scene::new(camera));
        self.controller.scene_mut().background = background;
        *self.controller.scene_mut().clock_mut() = clock;
        self.elytra_overrides.clear();
        self.loop_modes.clear();
        self.camera_chosen = false;
    }

    pub fn len(&self) -> usize {
        self.controller.scene().len()
    }

    pub fn character_mut(&mut self, id: CharacterId) -> Result<&mut Character, EidolonError> {
        self.controller.scene_mut().get_mut(id)
    }

    /// Set a character's world position, rejecting non-finite coordinates.
    pub fn set_character_position(
        &mut self,
        id: CharacterId,
        position: [f32; 3],
    ) -> Result<(), EidolonError> {
        if !position.iter().all(|value| value.is_finite()) {
            return Err(EidolonError::invalid_value(
                "character position must be finite",
            ));
        }
        self.character_mut(id)?.position = position;
        Ok(())
    }

    /// Set a character's world rotation in degrees, rejecting non-finite angles.
    pub fn set_character_rotation(
        &mut self,
        id: CharacterId,
        rotation: [f32; 3],
    ) -> Result<(), EidolonError> {
        if !rotation.iter().all(|value| value.is_finite()) {
            return Err(EidolonError::invalid_value(
                "character rotation must be finite",
            ));
        }
        self.character_mut(id)?.rotation = rotation;
        Ok(())
    }

    /// A character's current world position.
    pub fn character_position(&self, id: CharacterId) -> Result<[f32; 3], EidolonError> {
        Ok(self.controller.scene().get(id)?.position)
    }

    /// A character's current world rotation in degrees.
    pub fn character_rotation(&self, id: CharacterId) -> Result<[f32; 3], EidolonError> {
        Ok(self.controller.scene().get(id)?.rotation)
    }

    /// Pan a character along the camera's view plane so it follows the cursor: `(dx, dy)` are
    /// viewport pixels (right, down) and `viewport_height` matches the canvas the pointer moves
    /// across.
    pub fn pan_character(
        &mut self,
        id: CharacterId,
        dx: f32,
        dy: f32,
        viewport_height: u32,
    ) -> Result<(), EidolonError> {
        self.controller.pan_character(id, dx, dy, viewport_height)
    }

    // ── Animation ──

    pub fn clock(&self) -> &AnimationClock {
        self.controller.scene().clock()
    }

    /// Change the shared clock, then pose the characters accordingly.
    pub fn update_clock(&mut self, change: impl FnOnce(&mut AnimationClock)) {
        change(self.controller.scene_mut().clock_mut());
        self.pose();
    }

    /// The time after which every looping character is back at its starting pose.
    pub fn cycle_duration(&self) -> Duration {
        self.controller.scene().cycle_duration()
    }

    /// Whether every character has played its animation once and holds its last pose.
    pub fn is_finished(&self) -> bool {
        self.controller.scene().is_finished()
    }

    /// Animate a character with `preset`, starting at `phase` of its cycle now.
    pub fn animate(
        &mut self,
        id: CharacterId,
        preset: AnimationPreset,
        phase: Duration,
    ) -> Result<(), EidolonError> {
        self.controller.scene_mut().switch(id, preset, phase)?;
        self.pose();
        Ok(())
    }

    /// Choose whether a character repeats its animation or holds the last pose.
    pub fn set_loop_mode(
        &mut self,
        id: CharacterId,
        loop_mode: LoopMode,
    ) -> Result<(), EidolonError> {
        self.controller.scene_mut().set_loop_mode(id, loop_mode)?;
        self.loop_modes.insert(id, loop_mode);
        self.pose();
        Ok(())
    }

    /// The loop mode a character currently uses.
    pub fn loop_mode(&self, id: CharacterId) -> Result<LoopMode, EidolonError> {
        self.controller.scene().get(id)?;
        Ok(self.loop_modes.get(&id).copied().unwrap_or(LoopMode::Loop))
    }

    /// Fix a character's elytra pitch and spread, or return them to its animation.
    pub fn set_elytra_override(
        &mut self,
        id: CharacterId,
        angles: Option<(f32, f32)>,
    ) -> Result<(), EidolonError> {
        self.controller.scene().get(id)?;
        match angles {
            Some(angles) => {
                self.elytra_overrides.insert(id, angles);
            }
            None => {
                self.elytra_overrides.remove(&id);
            }
        }
        self.pose();
        Ok(())
    }

    /// A character's current elytra pitch and spread.
    pub fn elytra_angles(&self, id: CharacterId) -> Result<(f32, f32), EidolonError> {
        let posture = self.controller.scene().get(id)?.posture;
        Ok((posture.elytra_pitch, posture.elytra_roll))
    }

    fn pose(&mut self) {
        self.controller.scene_mut().apply_animation();
        let overrides: Vec<(CharacterId, (f32, f32))> = self
            .elytra_overrides
            .iter()
            .map(|(&id, &angles)| (id, angles))
            .collect();
        for (id, (pitch, spread)) in overrides {
            if let Ok(character) = self.controller.scene_mut().get_mut(id) {
                character.posture.elytra_pitch = pitch;
                character.posture.elytra_roll = spread;
            }
        }
    }

    // ── Camera interaction (delegated to the controller) ──

    /// Orbit the camera by a pointer drag `(dx right, dy down)` in pixels.
    pub fn orbit(&mut self, dx: f32, dy: f32) -> Result<(), EidolonError> {
        self.camera_chosen = true;
        self.controller.orbit(dx, dy)
    }

    /// Multiply the camera's lens zoom by `factor`, clamping to the core zoom range.
    pub fn zoom(&mut self, factor: f32) -> Result<(), EidolonError> {
        self.camera_chosen = true;
        self.controller.zoom(factor)
    }

    /// Pan the camera target by a pointer drag, keeping the scene glued to the cursor.
    pub fn pan_camera(
        &mut self,
        dx: f32,
        dy: f32,
        viewport_height: u32,
    ) -> Result<(), EidolonError> {
        self.camera_chosen = true;
        self.controller.pan_camera(dx, dy, viewport_height)
    }

    pub fn canvas_size(&self) -> (u32, u32) {
        self.canvas_size
    }

    pub fn background_fit(&self) -> BackgroundFit {
        self.background_fit
    }

    // ── Camera and background ──

    pub fn camera(&self) -> &Camera {
        &self.controller.scene().camera
    }

    /// The camera, for a change that the caller asked for. New characters no longer reframe it.
    pub fn choose_camera(&mut self) -> &mut Camera {
        self.camera_chosen = true;
        &mut self.controller.scene_mut().camera
    }

    /// Re-frame all characters with the current canvas aspect ratio, and let the next added
    /// character frame the camera again.
    pub fn frame_camera(&mut self) {
        let (width, height) = self.canvas_size;
        let aspect = width.max(1) as f32 / height.max(1) as f32;
        self.controller
            .scene_mut()
            .auto_frame_camera(DEFAULT_FOV_DEG, aspect);
        self.camera_chosen = false;
    }

    /// Record the canvas size used to frame the next character. The camera stays as it is.
    pub fn set_canvas_size(&mut self, width: u32, height: u32) {
        self.canvas_size = (width, height);
    }

    pub fn set_background(&mut self, background: Option<Background>) {
        self.controller.scene_mut().background =
            background.map(|background| background.with_fit(self.background_fit));
    }

    pub fn set_background_fit(&mut self, fit: BackgroundFit) {
        self.background_fit = fit;
        let background = self.controller.scene_mut().background.take();
        self.set_background(background);
    }
}

/// Parse a posture or animation name: `idle`, `walk`, `run`, `wave`, or `fly`.
pub fn parse_preset(name: &str) -> Result<AnimationPreset, EidolonError> {
    name.parse()
        .map_err(|error: eidolon_core::animation::InvalidAnimationPreset| {
            EidolonError::invalid_value(error.to_string())
        })
}

/// Parse a skin type: `classic` or `slim`.
pub fn parse_skin_type(name: &str) -> Result<SkinType, EidolonError> {
    name.parse()
        .map_err(|error: eidolon_core::character::InvalidSkinType| {
            EidolonError::invalid_value(error.to_string())
        })
}

/// Parse a body part from its canonical kebab-case name (case-insensitive).
pub fn parse_body_part(name: &str) -> Result<BodyPartId, EidolonError> {
    name.parse::<BodyPartId>().map_err(|_| {
        EidolonError::invalid_value(format!(
            "unknown body part: '{name}' \
             (expected head, body, right-arm, left-arm, right-leg, or left-leg)"
        ))
    })
}

/// Convert a JavaScript number of seconds, which may be negative, infinite, or NaN.
pub fn parse_seconds(seconds: f64) -> Result<Duration, EidolonError> {
    Duration::try_from_secs_f64(seconds).map_err(|_| {
        EidolonError::invalid_value(format!(
            "time in seconds must be finite, non-negative, and representable: {seconds}"
        ))
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use cgmath::InnerSpace;
    use eidolon_core::camera::ViewPreset;
    use eidolon_core::character::Posture;
    use eidolon_core::renderer::Renderer;

    const SKIN: &[u8] = include_bytes!("../../../resources/bingling_sama.png");
    const CANVAS: (u32, u32) = (400, 300);

    fn character(renderer: &Renderer) -> Character {
        let body = renderer
            .load_body_from_memory(SKIN, SkinType::Classic)
            .expect("load skin");
        Character::from_body(body)
    }

    fn renderer() -> Renderer {
        Renderer::new().expect("create headless renderer")
    }

    fn millis(millis: u64) -> Duration {
        Duration::from_millis(millis)
    }

    fn postures(scene: &CanvasScene) -> Vec<Posture> {
        scene
            .controller
            .scene()
            .characters()
            .map(|c| c.posture)
            .collect()
    }

    #[test]
    fn rendering_needs_a_character() {
        let renderer = renderer();
        let mut scene = CanvasScene::new(CANVAS);
        let error = scene.renderable().expect_err("empty scene");
        assert!(matches!(error, EidolonError::InvalidState(_)));

        let id = scene.add(character(&renderer));
        let image = renderer
            .render_scene(scene.renderable().expect("one character"), 80, 60)
            .expect("render");
        assert!(image.pixels().any(|pixel| pixel[3] > 0));

        scene.remove(id).expect("remove character");
        assert!(scene.renderable().is_err());
    }

    #[test]
    fn ids_stay_with_their_character_until_the_scene_is_cleared() {
        let renderer = renderer();
        let mut scene = CanvasScene::new(CANVAS);
        let ids: Vec<_> = (0..3).map(|_| scene.add(character(&renderer))).collect();
        assert_eq!(ids, [0, 1, 2].map(CharacterId::from_raw));
        scene
            .character_mut(CharacterId::from_raw(2))
            .unwrap()
            .nametag = Some("third".into());
        scene
            .animate(CharacterId::from_raw(2), AnimationPreset::Walk, millis(250))
            .unwrap();

        scene.remove(CharacterId::from_raw(1)).unwrap();
        assert_eq!(scene.len(), 2);
        assert_eq!(
            scene
                .character_mut(CharacterId::from_raw(2))
                .unwrap()
                .nametag
                .as_deref(),
            Some("third")
        );
        assert_eq!(
            scene
                .character_mut(CharacterId::from_raw(2))
                .unwrap()
                .posture,
            AnimationPreset::Walk.sample(millis(250))
        );
        for result in [
            scene.remove(CharacterId::from_raw(1)),
            scene.character_mut(CharacterId::from_raw(1)).map(|_| ()),
            scene.animate(
                CharacterId::from_raw(1),
                AnimationPreset::Run,
                Duration::ZERO,
            ),
        ] {
            assert!(matches!(result, Err(EidolonError::NotFound(_))));
        }
        // A removed ID is never reused within a scene.
        assert_eq!(scene.add(character(&renderer)), CharacterId::from_raw(3));

        scene.clear();
        assert_eq!(scene.len(), 0);
        assert_eq!(scene.add(character(&renderer)), CharacterId::from_raw(0));
    }

    #[test]
    fn characters_animate_independently_on_one_clock() {
        let renderer = renderer();
        let mut scene = CanvasScene::new(CANVAS);
        let first = scene.add(character(&renderer));
        let second = scene.add(character(&renderer));
        let (idle, walk) = (AnimationPreset::Idle, AnimationPreset::Walk);
        assert_eq!(postures(&scene), [idle.sample(Duration::ZERO); 2]);

        scene.animate(second, walk, Duration::ZERO).unwrap();
        scene.update_clock(AnimationClock::play);
        scene.update_clock(|clock| clock.advance(millis(100)));
        assert_eq!(
            postures(&scene),
            [idle.sample(millis(100)), walk.sample(millis(100))]
        );

        // Switching one character leaves the clock and the other character alone.
        let fly = AnimationPreset::Fly;
        scene
            .animate(first, fly, fly.representative_time())
            .unwrap();
        assert_eq!(scene.clock().position(), millis(100));
        assert_eq!(
            postures(&scene),
            [fly.sample(Duration::ZERO), walk.sample(millis(100))]
        );
    }

    #[test]
    fn transport_works_without_characters() {
        let mut scene = CanvasScene::new(CANVAS);
        scene.update_clock(|clock| {
            clock.play();
            clock.set_speed(2.0);
            clock.advance(millis(100));
        });
        assert_eq!(scene.clock().position(), millis(200));
        assert_eq!(
            scene.cycle_duration(),
            AnimationPreset::Idle.cycle_duration()
        );
        assert!(!scene.is_finished());
    }

    #[test]
    fn playback_is_finished_once_no_character_has_anything_left_to_play() {
        let renderer = renderer();
        let mut scene = CanvasScene::new(CANVAS);
        let once = scene.add(character(&renderer));
        let looping = scene.add(character(&renderer));
        scene
            .animate(once, AnimationPreset::Walk, Duration::ZERO)
            .unwrap();
        scene.set_loop_mode(once, LoopMode::Once).unwrap();

        scene.update_clock(|clock| clock.seek_to(millis(2_000)));
        assert_eq!(
            postures(&scene),
            [
                AnimationPreset::Walk.sample(millis(999)),
                AnimationPreset::Idle.sample(millis(2_000)),
            ]
        );
        assert!(!scene.is_finished());

        scene.remove(looping).unwrap();
        assert!(scene.is_finished());
        scene.set_loop_mode(once, LoopMode::Loop).unwrap();
        assert!(!scene.is_finished());
        assert_eq!(scene.loop_mode(once).unwrap(), LoopMode::Loop);
    }

    #[test]
    fn elytra_override_belongs_to_one_character_and_holds_while_animating() {
        let renderer = renderer();
        let mut scene = CanvasScene::new(CANVAS);
        let ids = [0; 2].map(|_| scene.add(character(&renderer)));
        for id in ids {
            scene
                .animate(id, AnimationPreset::Fly, millis(300))
                .unwrap();
        }
        let fly = AnimationPreset::Fly.sample(millis(300));
        let animated = (fly.elytra_pitch, fly.elytra_roll);

        scene
            .set_elytra_override(ids[0], Some((12.0, 34.0)))
            .unwrap();
        scene.update_clock(|clock| clock.seek_to(millis(1_500)));
        assert_eq!(scene.elytra_angles(ids[0]).unwrap(), (12.0, 34.0));
        assert_eq!(scene.elytra_angles(ids[1]).unwrap(), animated);

        scene.set_elytra_override(ids[0], None).unwrap();
        assert_eq!(scene.elytra_angles(ids[0]).unwrap(), animated);

        scene.remove(ids[0]).unwrap();
        for result in [
            scene.set_elytra_override(ids[0], None),
            scene.elytra_angles(ids[0]).map(|_| ()),
            scene.set_loop_mode(ids[0], LoopMode::Once),
        ] {
            assert!(matches!(result, Err(EidolonError::NotFound(_))));
        }
    }

    #[test]
    fn new_characters_are_framed_until_a_camera_is_chosen() {
        let renderer = renderer();
        let mut scene = CanvasScene::new(CANVAS);
        let first = scene.add(character(&renderer));
        let framed = *scene.camera();
        assert_ne!(framed, Camera::default());

        // Moving a character or resizing the canvas does not reframe.
        scene.character_mut(first).unwrap().position[0] = 6.0;
        scene.set_canvas_size(300, 600);
        assert_eq!(*scene.camera(), framed);

        // The next character does, for the current canvas.
        let second = scene.add(character(&renderer));
        let mut expected = scene.controller.scene().clone();
        expected.auto_frame_camera(DEFAULT_FOV_DEG, 0.5);
        assert_eq!(*scene.camera(), expected.camera);
        assert_eq!(scene.camera().target[0], 3.0);
        scene.remove(second).unwrap();
        assert_eq!(*scene.camera(), expected.camera);

        // A chosen camera stays, even after removing the last character one by one.
        scene.choose_camera().set_view_preset(ViewPreset::Top);
        let chosen = *scene.camera();
        scene.add(character(&renderer));
        assert_eq!(*scene.camera(), chosen);
        for id in [first, CharacterId::from_raw(2)] {
            scene.remove(id).unwrap();
        }
        scene.add(character(&renderer));
        assert_eq!(*scene.camera(), chosen);

        // Clearing the scene allows framing again.
        scene.clear();
        scene.add(character(&renderer));
        assert_eq!(scene.camera().target[0], 0.0);
        assert_ne!(*scene.camera(), chosen);
    }

    #[test]
    fn background_fit_applies_to_present_and_future_images() {
        let renderer = renderer();
        let image = || renderer.load_background_image_from_memory(SKIN).unwrap();
        let fit = |scene: &CanvasScene| match &scene.controller.scene().background {
            Some(Background::Image { fit, .. }) => *fit,
            _ => panic!("expected a background image"),
        };
        let mut scene = CanvasScene::new(CANVAS);
        scene.set_background(Some(image()));
        scene.set_background_fit(BackgroundFit::Contain);
        assert_eq!(fit(&scene), BackgroundFit::Contain);
        scene.set_background(Some(image()));
        assert_eq!(fit(&scene), BackgroundFit::Contain);
        scene.set_background(None);
        assert!(scene.controller.scene().background.is_none());
    }

    #[test]
    fn character_position_and_rotation_roundtrip_and_reject_non_finite() {
        let renderer = renderer();
        let mut scene = CanvasScene::new(CANVAS);
        let id = scene.add(character(&renderer));

        scene.set_character_position(id, [1.0, 2.0, 3.0]).unwrap();
        assert_eq!(scene.character_position(id).unwrap(), [1.0, 2.0, 3.0]);

        scene
            .set_character_rotation(id, [10.0, 20.0, 30.0])
            .unwrap();
        assert_eq!(scene.character_rotation(id).unwrap(), [10.0, 20.0, 30.0]);

        for invalid in [
            [f32::NAN, 0.0, 0.0],
            [0.0, f32::INFINITY, 0.0],
            [0.0, 0.0, f32::NEG_INFINITY],
        ] {
            assert!(matches!(
                scene.set_character_position(id, invalid),
                Err(EidolonError::InvalidValue { .. })
            ));
            assert!(matches!(
                scene.set_character_rotation(id, invalid),
                Err(EidolonError::InvalidValue { .. })
            ));
        }
        assert_eq!(scene.character_position(id).unwrap(), [1.0, 2.0, 3.0]);
        assert_eq!(scene.character_rotation(id).unwrap(), [10.0, 20.0, 30.0]);
    }

    #[test]
    fn pan_character_follows_the_camera_view_plane() {
        let renderer = renderer();
        let mut scene = CanvasScene::new(CANVAS);
        let id = scene.add(character(&renderer));
        let camera = scene.choose_camera();
        camera.yaw = 180.0;
        camera.pitch = 90.0;
        camera.zoom = 1.0;

        let before = scene.character_position(id).unwrap();
        let center = cgmath::Vector3::new(before[0], before[1] + 1.1, before[2]);
        let expected = cgmath::Vector3::from(scene.camera().pan_offset(
            20.0,
            10.0,
            CANVAS.1,
            center.into(),
        ));
        scene.pan_character(id, 20.0, 10.0, CANVAS.1).unwrap();
        let after = scene.character_position(id).unwrap();
        assert!(
            (cgmath::Vector3::from(after) - cgmath::Vector3::from(before) - expected).magnitude()
                < 1.0e-6
        );

        // Depth is measured at the silhouette centre, so a pitched camera gives a
        // different scale than the feet origin would.
        let pitched = scene.choose_camera();
        pitched.pitch = 45.0;
        let center_after = cgmath::Vector3::new(after[0], after[1] + 1.1, after[2]);
        let expected_pitched = cgmath::Vector3::from(scene.camera().pan_offset(
            20.0,
            0.0,
            CANVAS.1,
            center_after.into(),
        ));
        let feet_expected =
            cgmath::Vector3::from(scene.camera().pan_offset(20.0, 0.0, CANVAS.1, after));
        assert!((expected_pitched.x - feet_expected.x).abs() > 1.0e-4);
        scene.pan_character(id, 20.0, 0.0, CANVAS.1).unwrap();
        let after_pitched = scene.character_position(id).unwrap();
        assert!(
            (cgmath::Vector3::from(after_pitched)
                - cgmath::Vector3::from(after)
                - expected_pitched)
                .magnitude()
                < 1.0e-6
        );

        // Non-finite deltas and a zero viewport are rejected without moving the character.
        for call in [
            scene.pan_character(id, f32::NAN, 0.0, CANVAS.1),
            scene.pan_character(id, 0.0, f32::INFINITY, CANVAS.1),
            scene.pan_character(id, 1.0, 0.0, 0),
        ] {
            assert!(matches!(call, Err(EidolonError::InvalidValue { .. })));
        }
        assert_eq!(scene.character_position(id).unwrap(), after_pitched);

        // A non-finite camera cannot leak NaN into the character position.
        scene.choose_camera().yaw = f32::NAN;
        assert!(matches!(
            scene.pan_character(id, 1.0, 0.0, CANVAS.1),
            Err(EidolonError::InvalidState(_))
        ));
        assert_eq!(scene.character_position(id).unwrap(), after_pitched);
        scene.choose_camera().yaw = 0.0;

        // Unknown IDs report NotFound on every new entry point.
        assert!(matches!(
            scene.character_position(CharacterId::from_raw(id.raw() + 1)),
            Err(EidolonError::NotFound(_))
        ));
        assert!(matches!(
            scene.pan_character(CharacterId::from_raw(id.raw() + 1), 1.0, 0.0, CANVAS.1),
            Err(EidolonError::NotFound(_))
        ));
    }

    #[test]
    fn names_and_times_are_validated() {
        assert_eq!(parse_preset("fly").unwrap(), AnimationPreset::Fly);
        assert_eq!(parse_skin_type("Slim").unwrap(), SkinType::Slim);
        assert_eq!(parse_body_part("left-leg").unwrap(), BodyPartId::LeftLeg);
        assert_eq!(parse_body_part("RIGHT-ARM").unwrap(), BodyPartId::RightArm);
        assert_eq!(parse_seconds(0.25).unwrap(), millis(250));

        let errors = [
            parse_preset("walking").err(),
            parse_preset("stand").err(),
            parse_skin_type("wide").err(),
            parse_body_part("right_arm").err(),
            parse_body_part("rightArm").err(),
            parse_seconds(-1.0).err(),
            parse_seconds(f64::NAN).err(),
            parse_seconds(f64::INFINITY).err(),
        ];
        for error in errors {
            assert!(matches!(error, Some(EidolonError::InvalidValue { .. })));
        }
    }
}
