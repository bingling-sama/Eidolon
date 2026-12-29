//! The scene behind a canvas, independent of browser types so that it can be tested natively.

use std::time::Duration;

use eidolon_core::animation::{AnimationClock, AnimationPreset, LoopMode, SceneAnimation};
use eidolon_core::background::{Background, BackgroundFit};
use eidolon_core::camera::Camera;
use eidolon_core::character::{Character, SkinType};
use eidolon_core::error::EidolonError;
use eidolon_core::limits::{CHARACTER_CENTER_Y, DEFAULT_FOV_DEG};
use eidolon_core::scene::Scene;
use eidolon_core::visibility::BodyPartId;

/// Characters addressed by ID, with their shared animation clock, camera and background.
pub struct CanvasScene {
    scene: Scene,
    /// What this module adds to each of the scene's characters, in the same order.
    entities: Vec<Entity>,
    next_id: u32,
    animation: SceneAnimation,
    /// Whether the caller has chosen a camera, which stops new characters from reframing it.
    camera_chosen: bool,
    canvas_size: (u32, u32),
    background_fit: BackgroundFit,
}

struct Entity {
    id: u32,
    /// Elytra pitch and spread that replace the animated values.
    elytra_override: Option<(f32, f32)>,
}

impl CanvasScene {
    pub fn new(canvas_size: (u32, u32)) -> Self {
        Self {
            scene: Scene::new(Camera::default()),
            entities: Vec::new(),
            next_id: 0,
            animation: SceneAnimation::new([]),
            camera_chosen: false,
            canvas_size,
            background_fit: BackgroundFit::default(),
        }
    }

    /// The scene to draw, or an error while it has no characters.
    pub fn renderable(&self) -> Result<&Scene, EidolonError> {
        if self.scene.characters.is_empty() {
            return Err(EidolonError::invalid_state(
                "the scene has no characters; call add_character first",
            ));
        }
        Ok(&self.scene)
    }

    // ── Characters ──

    /// Add an idle character and, unless the caller has chosen a camera, frame all characters.
    pub fn add(&mut self, character: Character) -> u32 {
        let id = self.next_id;
        self.next_id += 1;
        self.entities.push(Entity {
            id,
            elytra_override: None,
        });
        self.scene.add_character(character);
        self.animation.push(AnimationPreset::Idle, LoopMode::Loop);
        self.pose();
        if !self.camera_chosen {
            let (width, height) = self.canvas_size;
            let aspect = width.max(1) as f32 / height.max(1) as f32;
            self.scene.auto_frame_camera(DEFAULT_FOV_DEG, aspect);
        }
        id
    }

    pub fn remove(&mut self, id: u32) -> Result<(), EidolonError> {
        let index = self.index(id)?;
        self.entities.remove(index);
        self.scene.characters.remove(index);
        self.animation.remove(index);
        Ok(())
    }

    /// Remove every character and let the next one frame the camera again.
    pub fn clear(&mut self) {
        self.entities.clear();
        self.next_id = 0;
        self.scene.characters.clear();
        self.animation.clear();
        self.camera_chosen = false;
    }

    pub fn len(&self) -> usize {
        self.entities.len()
    }

    pub fn character_mut(&mut self, id: u32) -> Result<&mut Character, EidolonError> {
        let index = self.index(id)?;
        Ok(&mut self.scene.characters[index])
    }

    /// Set a character's world position, rejecting non-finite coordinates.
    pub fn set_character_position(
        &mut self,
        id: u32,
        position: cgmath::Vector3<f32>,
    ) -> Result<(), EidolonError> {
        if !position.x.is_finite() || !position.y.is_finite() || !position.z.is_finite() {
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
        id: u32,
        rotation: cgmath::Vector3<f32>,
    ) -> Result<(), EidolonError> {
        if !rotation.x.is_finite() || !rotation.y.is_finite() || !rotation.z.is_finite() {
            return Err(EidolonError::invalid_value(
                "character rotation must be finite",
            ));
        }
        self.character_mut(id)?.rotation = rotation;
        Ok(())
    }

    /// A character's current world position.
    pub fn character_position(&self, id: u32) -> Result<cgmath::Vector3<f32>, EidolonError> {
        Ok(self.scene.characters[self.index(id)?].position)
    }

    /// A character's current world rotation in degrees.
    pub fn character_rotation(&self, id: u32) -> Result<cgmath::Vector3<f32>, EidolonError> {
        Ok(self.scene.characters[self.index(id)?].rotation)
    }

    /// Pan a character along the camera's view plane so it follows the cursor: `(dx, dy)` are
    /// viewport pixels (right, down) and `viewport_height` matches the canvas the pointer moves
    /// across.
    pub fn pan_character(
        &mut self,
        id: u32,
        dx: f32,
        dy: f32,
        viewport_height: u32,
    ) -> Result<(), EidolonError> {
        if !dx.is_finite() || !dy.is_finite() {
            return Err(EidolonError::invalid_value("pan delta must be finite"));
        }
        if viewport_height == 0 {
            return Err(EidolonError::invalid_value(
                "viewport height must be positive",
            ));
        }
        let index = self.index(id)?;
        let position = self.scene.characters[index].position;
        // Scale the pixel→world offset from the character's centre, not its feet origin:
        // the silhouette centre (position.y + 1.1) is what the auto-framer centres on and
        // what the cursor is perceived to grab.
        let center = cgmath::Vector3::new(position.x, position.y + CHARACTER_CENTER_Y, position.z);
        let offset = self
            .scene
            .camera
            .pan_offset(dx, dy, viewport_height, center);
        let moved = position + offset;
        if !moved.x.is_finite() || !moved.y.is_finite() || !moved.z.is_finite() {
            return Err(EidolonError::invalid_state(
                "camera state is not finite; cannot pan the character",
            ));
        }
        self.scene.characters[index].position = moved;
        Ok(())
    }

    fn index(&self, id: u32) -> Result<usize, EidolonError> {
        self.entities
            .iter()
            .position(|entity| entity.id == id)
            .ok_or_else(|| EidolonError::not_found(format!("character {id}")))
    }

    // ── Animation ──

    pub fn clock(&self) -> &AnimationClock {
        self.animation.clock()
    }

    /// Change the shared clock, then pose the characters accordingly.
    pub fn update_clock(&mut self, change: impl FnOnce(&mut AnimationClock)) {
        change(self.animation.clock_mut());
        self.pose();
    }

    /// The time after which every looping character is back at its starting pose.
    pub fn cycle_duration(&self) -> Duration {
        self.animation.cycle_duration()
    }

    /// Whether every character has played its animation once and holds its last pose.
    pub fn is_finished(&self) -> bool {
        self.animation.is_finished()
    }

    /// Animate a character with `preset`, starting at `phase` of its cycle now.
    pub fn animate(
        &mut self,
        id: u32,
        preset: AnimationPreset,
        phase: Duration,
    ) -> Result<(), EidolonError> {
        let index = self.index(id)?;
        self.animation.switch(index, preset, phase);
        self.pose();
        Ok(())
    }

    /// Choose whether a character repeats its animation or holds the last pose.
    pub fn set_loop_mode(&mut self, id: u32, loop_mode: LoopMode) -> Result<(), EidolonError> {
        let index = self.index(id)?;
        self.animation.set_loop_mode(index, loop_mode);
        self.pose();
        Ok(())
    }

    /// Fix a character's elytra pitch and spread, or return them to its animation.
    pub fn set_elytra_override(
        &mut self,
        id: u32,
        angles: Option<(f32, f32)>,
    ) -> Result<(), EidolonError> {
        let index = self.index(id)?;
        self.entities[index].elytra_override = angles;
        self.pose();
        Ok(())
    }

    /// A character's current elytra pitch and spread.
    pub fn elytra_angles(&self, id: u32) -> Result<(f32, f32), EidolonError> {
        let posture = self.scene.characters[self.index(id)?].posture;
        Ok((posture.elytra_pitch, posture.elytra_roll))
    }

    fn pose(&mut self) {
        let postures = self.animation.postures();
        let characters = self.scene.characters.iter_mut().zip(&self.entities);
        for ((character, entity), mut posture) in characters.zip(postures) {
            if let Some((pitch, spread)) = entity.elytra_override {
                posture.elytra_pitch = pitch;
                posture.elytra_roll = spread;
            }
            character.posture = posture;
        }
    }

    // ── Camera and background ──

    pub fn camera(&self) -> &Camera {
        &self.scene.camera
    }

    /// The camera, for a change that the caller asked for. New characters no longer reframe it.
    pub fn choose_camera(&mut self) -> &mut Camera {
        self.camera_chosen = true;
        &mut self.scene.camera
    }

    /// Record the canvas size used to frame the next character. The camera stays as it is.
    pub fn set_canvas_size(&mut self, width: u32, height: u32) {
        self.canvas_size = (width, height);
    }

    pub fn set_background(&mut self, background: Option<Background>) {
        self.scene.background =
            background.map(|background| background.with_fit(self.background_fit));
    }

    pub fn set_background_fit(&mut self, fit: BackgroundFit) {
        self.background_fit = fit;
        let background = self.scene.background.take();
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

pub fn parse_body_part(name: &str) -> Result<BodyPartId, EidolonError> {
    // Canonical kebab-case names resolve through core's case-insensitive vocabulary.
    // The Web Studio still sends the legacy camelCase aliases, so keep those working.
    let canonical = match name {
        "rightArm" => "right-arm",
        "leftArm" => "left-arm",
        "rightLeg" => "right-leg",
        "leftLeg" => "left-leg",
        other => other,
    };
    canonical.parse::<BodyPartId>().map_err(|_| {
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
        let characters = &scene.scene.characters;
        characters.iter().map(|c| c.posture).collect()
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
        assert_eq!(ids, [0, 1, 2]);
        scene.character_mut(2).unwrap().nametag = Some("third".into());
        scene
            .animate(2, AnimationPreset::Walk, millis(250))
            .unwrap();

        scene.remove(1).unwrap();
        assert_eq!(scene.len(), 2);
        assert_eq!(
            scene.character_mut(2).unwrap().nametag.as_deref(),
            Some("third")
        );
        assert_eq!(
            scene.character_mut(2).unwrap().posture,
            AnimationPreset::Walk.sample(millis(250))
        );
        for result in [
            scene.remove(1),
            scene.character_mut(1).map(|_| ()),
            scene.animate(1, AnimationPreset::Run, Duration::ZERO),
        ] {
            assert!(matches!(result, Err(EidolonError::NotFound(_))));
        }
        assert_eq!(scene.add(character(&renderer)), 3);

        scene.clear();
        assert_eq!(scene.len(), 0);
        assert_eq!(scene.add(character(&renderer)), 0);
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
        scene.character_mut(first).unwrap().position.x = 6.0;
        scene.set_canvas_size(300, 600);
        assert_eq!(*scene.camera(), framed);

        // The next character does, for the current canvas.
        let second = scene.add(character(&renderer));
        let mut expected = scene.scene.clone();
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
        for id in [first, 2] {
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
        let fit = |scene: &CanvasScene| match &scene.scene.background {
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
        assert!(scene.scene.background.is_none());
    }

    #[test]
    fn character_position_and_rotation_roundtrip_and_reject_non_finite() {
        let renderer = renderer();
        let mut scene = CanvasScene::new(CANVAS);
        let id = scene.add(character(&renderer));

        scene
            .set_character_position(id, cgmath::Vector3::new(1.0, 2.0, 3.0))
            .unwrap();
        assert_eq!(
            scene.character_position(id).unwrap(),
            cgmath::Vector3::new(1.0, 2.0, 3.0)
        );

        scene
            .set_character_rotation(id, cgmath::Vector3::new(10.0, 20.0, 30.0))
            .unwrap();
        assert_eq!(
            scene.character_rotation(id).unwrap(),
            cgmath::Vector3::new(10.0, 20.0, 30.0)
        );

        for invalid in [
            cgmath::Vector3::new(f32::NAN, 0.0, 0.0),
            cgmath::Vector3::new(0.0, f32::INFINITY, 0.0),
            cgmath::Vector3::new(0.0, 0.0, f32::NEG_INFINITY),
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
        assert_eq!(
            scene.character_position(id).unwrap(),
            cgmath::Vector3::new(1.0, 2.0, 3.0)
        );
        assert_eq!(
            scene.character_rotation(id).unwrap(),
            cgmath::Vector3::new(10.0, 20.0, 30.0)
        );
    }

    #[test]
    fn pan_character_follows_the_camera_view_plane() {
        let renderer = renderer();
        let mut scene = CanvasScene::new(CANVAS);
        let id = scene.add(character(&renderer));
        let camera = scene.choose_camera();
        camera.yaw = 180.0;
        camera.pitch = 90.0;
        camera.scale = 1.0;

        let before = scene.character_position(id).unwrap();
        let center = cgmath::Vector3::new(before.x, before.y + CHARACTER_CENTER_Y, before.z);
        let expected = scene.camera().pan_offset(20.0, 10.0, CANVAS.1, center);
        scene.pan_character(id, 20.0, 10.0, CANVAS.1).unwrap();
        let after = scene.character_position(id).unwrap();
        assert!((after - before - expected).magnitude() < 1.0e-6);

        // Depth is measured at the silhouette centre, so a pitched camera gives a
        // different scale than the feet origin would.
        let pitched = scene.choose_camera();
        pitched.pitch = 45.0;
        let center_after = cgmath::Vector3::new(after.x, after.y + CHARACTER_CENTER_Y, after.z);
        let expected_pitched = scene.camera().pan_offset(20.0, 0.0, CANVAS.1, center_after);
        let feet_expected = scene.camera().pan_offset(20.0, 0.0, CANVAS.1, after);
        assert!((expected_pitched.x - feet_expected.x).abs() > 1.0e-4);
        scene.pan_character(id, 20.0, 0.0, CANVAS.1).unwrap();
        let after_pitched = scene.character_position(id).unwrap();
        assert!((after_pitched - after - expected_pitched).magnitude() < 1.0e-6);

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
            scene.character_position(id + 1),
            Err(EidolonError::NotFound(_))
        ));
        assert!(matches!(
            scene.pan_character(id + 1, 1.0, 0.0, CANVAS.1),
            Err(EidolonError::NotFound(_))
        ));
    }

    #[test]
    fn names_and_times_are_validated() {
        assert_eq!(parse_preset("fly").unwrap(), AnimationPreset::Fly);
        assert_eq!(parse_skin_type("Slim").unwrap(), SkinType::Slim);
        assert_eq!(parse_body_part("leftLeg").unwrap(), BodyPartId::LeftLeg);
        assert_eq!(parse_seconds(0.25).unwrap(), millis(250));

        let errors = [
            parse_preset("walking").err(),
            parse_preset("stand").err(),
            parse_skin_type("wide").err(),
            parse_body_part("right_arm").err(),
            parse_seconds(-1.0).err(),
            parse_seconds(f64::NAN).err(),
            parse_seconds(f64::INFINITY).err(),
        ];
        for error in errors {
            assert!(matches!(error, Some(EidolonError::InvalidValue { .. })));
        }
    }
}
