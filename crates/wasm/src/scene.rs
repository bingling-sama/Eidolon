//! The scene behind a canvas, independent of browser types so that it can be tested natively.

use std::time::Duration;

use eidolon_core::animation::{AnimationClock, AnimationPreset, SceneAnimation};
use eidolon_core::background::{Background, BackgroundFit};
use eidolon_core::camera::Camera;
use eidolon_core::character::{Character, Posture, SkinType};
use eidolon_core::error::EidolonError;
use eidolon_core::scene::Scene;
use eidolon_core::visibility::BodyPartId;

/// Characters addressed by ID, with their shared animation clock, camera and background.
pub struct CanvasScene {
    scene: Scene,
    /// The IDs of the scene's characters, in the same order.
    ids: Vec<u32>,
    next_id: u32,
    animation: SceneAnimation,
    /// Elytra pitch and spread that replace the animated values.
    elytra_override: Option<(f32, f32)>,
    /// Whether the caller has chosen a camera, which stops new characters from reframing it.
    camera_chosen: bool,
    canvas_size: (u32, u32),
    background_fit: BackgroundFit,
}

impl CanvasScene {
    pub fn new(canvas_size: (u32, u32)) -> Self {
        Self {
            scene: Scene::new(Camera::default()),
            ids: Vec::new(),
            next_id: 0,
            animation: SceneAnimation::new([]),
            elytra_override: None,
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
        self.ids.push(id);
        self.scene.add_character(character);
        self.animation.push(AnimationPreset::Idle);
        self.pose();
        if !self.camera_chosen {
            let (width, height) = self.canvas_size;
            let aspect = width.max(1) as f32 / height.max(1) as f32;
            self.scene.auto_frame_camera(60.0, aspect);
        }
        id
    }

    pub fn remove(&mut self, id: u32) -> Result<(), EidolonError> {
        let index = self.index(id)?;
        self.ids.remove(index);
        self.scene.characters.remove(index);
        self.animation.remove(index);
        Ok(())
    }

    /// Remove every character and let the next one frame the camera again.
    pub fn clear(&mut self) {
        self.ids.clear();
        self.next_id = 0;
        self.scene.characters.clear();
        self.animation.clear();
        self.camera_chosen = false;
    }

    pub fn len(&self) -> usize {
        self.ids.len()
    }

    pub fn character_mut(&mut self, id: u32) -> Result<&mut Character, EidolonError> {
        let index = self.index(id)?;
        Ok(&mut self.scene.characters[index])
    }

    fn index(&self, id: u32) -> Result<usize, EidolonError> {
        self.ids
            .iter()
            .position(|&known| known == id)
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

    /// Animate a character with `preset`, starting at `phase` of its cycle.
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

    /// Fix every character's elytra pitch and spread, or return them to the animation.
    pub fn set_elytra_override(&mut self, angles: Option<(f32, f32)>) {
        self.elytra_override = angles;
        self.pose();
    }

    /// The first character's elytra pitch and spread, or those a new character would have.
    pub fn elytra_angles(&self) -> (f32, f32) {
        let posture = match self.scene.characters.first() {
            Some(character) => character.posture,
            None => self.override_elytra(AnimationPreset::Idle.sample(Duration::ZERO)),
        };
        (posture.elytra_pitch, posture.elytra_roll)
    }

    fn pose(&mut self) {
        let postures: Vec<_> = self
            .animation
            .postures()
            .map(|posture| self.override_elytra(posture))
            .collect();
        for (character, posture) in self.scene.characters.iter_mut().zip(postures) {
            character.posture = posture;
        }
    }

    fn override_elytra(&self, mut posture: Posture) -> Posture {
        if let Some((pitch, spread)) = self.elytra_override {
            posture.elytra_pitch = pitch;
            posture.elytra_roll = spread;
        }
        posture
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

pub fn parse_skin_type(name: &str) -> Result<SkinType, EidolonError> {
    match name.to_ascii_lowercase().as_str() {
        "classic" => Ok(SkinType::Classic),
        "slim" => Ok(SkinType::Slim),
        _ => Err(EidolonError::invalid_value(format!(
            "unknown skin type: '{name}' (expected classic or slim)"
        ))),
    }
}

pub fn parse_body_part(name: &str) -> Result<BodyPartId, EidolonError> {
    match name {
        "head" => Ok(BodyPartId::Head),
        "body" => Ok(BodyPartId::Body),
        "rightArm" => Ok(BodyPartId::RightArm),
        "leftArm" => Ok(BodyPartId::LeftArm),
        "rightLeg" => Ok(BodyPartId::RightLeg),
        "leftLeg" => Ok(BodyPartId::LeftLeg),
        _ => Err(EidolonError::invalid_value(format!(
            "unknown body part: '{name}' \
             (expected head, body, rightArm, leftArm, rightLeg, or leftLeg)"
        ))),
    }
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
    use eidolon_core::animation::LoopMode;
    use eidolon_core::camera::ViewPreset;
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
        scene.update_clock(|clock| {
            clock.advance(millis(100));
        });
        assert_eq!(
            postures(&scene),
            [idle.sample(millis(100)), walk.sample(millis(100))]
        );

        // Switching one character leaves the pose of the other alone.
        let fly = AnimationPreset::Fly;
        scene
            .animate(first, fly, fly.representative_time())
            .unwrap();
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
            clock.set_loop_mode(LoopMode::Once);
            clock.advance(millis(100));
        });
        assert_eq!(scene.clock().position(), millis(200));
        assert_eq!(
            scene.clock().duration(),
            AnimationPreset::Idle.cycle_duration()
        );
    }

    #[test]
    fn elytra_override_holds_while_animating_and_for_new_characters() {
        let renderer = renderer();
        let mut scene = CanvasScene::new(CANVAS);
        scene.set_elytra_override(Some((12.0, 34.0)));
        assert_eq!(scene.elytra_angles(), (12.0, 34.0));

        let id = scene.add(character(&renderer));
        scene
            .animate(id, AnimationPreset::Fly, millis(300))
            .unwrap();
        assert_eq!(scene.elytra_angles(), (12.0, 34.0));

        scene.set_elytra_override(None);
        let fly = AnimationPreset::Fly.sample(millis(300));
        assert_eq!(scene.elytra_angles(), (fly.elytra_pitch, fly.elytra_roll));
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
        expected.auto_frame_camera(60.0, 0.5);
        assert_eq!(*scene.camera(), expected.camera);
        assert_eq!(scene.camera().target[0], 3.0);
        scene.remove(second).unwrap();
        assert_eq!(*scene.camera(), expected.camera);

        // A chosen camera stays, even after removing the last character one by one.
        scene.choose_camera().set_view_preset(ViewPreset::Top);
        let chosen = *scene.camera();
        scene.add(character(&renderer));
        assert_eq!(*scene.camera(), chosen);
        for id in scene.ids.clone() {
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
            assert!(matches!(error, Some(EidolonError::InvalidValue(_))));
        }
    }
}
