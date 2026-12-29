//! Shared camera interaction and playback control for a [`Scene`].
//!
//! The CLI preview and the WASM canvas both orbit, zoom, pan, select and drive playback; this
//! controller keeps the clamping and finite-value validation in one place so every entry point
//! behaves the same.

use std::time::Duration;

use cgmath::Vector3;

use crate::error::EidolonError;
use crate::limits::{CHARACTER_CENTER_Y, PITCH_RANGE, SPEED_RANGE, ZOOM_RANGE};
use crate::scene::{CharacterId, Scene};

/// Camera interaction and playback control over an owned [`Scene`].
pub struct SceneController {
    scene: Scene,
    selected: Option<CharacterId>,
}

impl SceneController {
    /// Wrap a scene. The camera and characters stay exactly as they are.
    pub fn new(scene: Scene) -> Self {
        Self {
            scene,
            selected: None,
        }
    }

    /// The scene being controlled.
    pub fn scene(&self) -> &Scene {
        &self.scene
    }

    /// Mutable access to the scene, for setup that the controller does not mediate.
    pub fn scene_mut(&mut self) -> &mut Scene {
        &mut self.scene
    }

    /// Unwrap the scene, dropping the controller's selection and playback bookkeeping.
    pub fn into_scene(self) -> Scene {
        self.scene
    }

    /// Select the character `id`. Fails with [`EidolonError::NotFound`] if no character has that
    /// ID, leaving the current selection untouched.
    pub fn select(&mut self, id: CharacterId) -> Result<(), EidolonError> {
        self.scene.get(id)?;
        self.selected = Some(id);
        Ok(())
    }

    /// The currently selected character, if any.
    pub fn selected(&self) -> Option<CharacterId> {
        self.selected
    }

    /// Orbit the camera by a pointer drag `(dx right, dy down)` in pixels.
    ///
    /// Yaw decreases with `dx` and pitch increases with `dy`, with pitch clamped to
    /// [`PITCH_RANGE`]. Non-finite input is rejected with [`EidolonError::InvalidValue`].
    pub fn orbit(&mut self, dx: f32, dy: f32) -> Result<(), EidolonError> {
        if !dx.is_finite() || !dy.is_finite() {
            return Err(EidolonError::invalid_value("orbit delta must be finite"));
        }
        let camera = &mut self.scene.camera;
        camera.yaw -= dx * 0.4;
        camera.pitch = (camera.pitch + dy * 0.4).clamp(*PITCH_RANGE.start(), *PITCH_RANGE.end());
        Ok(())
    }

    /// Multiply the camera's lens scale by `factor`, clamping the result to [`ZOOM_RANGE`].
    ///
    /// Non-finite `factor` is rejected with [`EidolonError::InvalidValue`].
    pub fn zoom(&mut self, factor: f32) -> Result<(), EidolonError> {
        if !factor.is_finite() {
            return Err(EidolonError::invalid_value_in(
                "zoom",
                "factor must be finite",
            ));
        }
        let scale = self.scene.camera.scale * factor;
        self.scene.camera.scale = scale.clamp(*ZOOM_RANGE.start(), *ZOOM_RANGE.end());
        Ok(())
    }

    /// Pan the camera target by a pointer drag `(dx right, dy down)` in pixels, keeping the scene
    /// glued to the cursor via [`crate::camera::Camera::pan_offset`].
    pub fn pan_camera(
        &mut self,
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
        let point = self.scene.camera.target;
        let moved = Vector3::from(point)
            - Vector3::from(self.scene.camera.pan_offset(dx, dy, viewport_height, point));
        if !moved.x.is_finite() || !moved.y.is_finite() || !moved.z.is_finite() {
            return Err(EidolonError::invalid_state(
                "camera state is not finite; cannot pan",
            ));
        }
        self.scene.camera.target = [moved.x, moved.y, moved.z];
        Ok(())
    }

    /// Pan the character `id` along the camera's view plane so it follows the cursor: `(dx, dy)`
    /// are viewport pixels (right, down) and `viewport_height` matches the canvas the pointer
    /// moves across. The offset is measured at the silhouette centre, like the auto-framer.
    pub fn pan_character(
        &mut self,
        id: CharacterId,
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
        let position = self.scene.get(id)?.position;
        let center = Vector3::new(position[0], position[1] + CHARACTER_CENTER_Y, position[2]);
        let offset = Vector3::from(self.scene.camera.pan_offset(
            dx,
            dy,
            viewport_height,
            [center.x, center.y, center.z],
        ));
        let moved = Vector3::from(position) + offset;
        if !moved.x.is_finite() || !moved.y.is_finite() || !moved.z.is_finite() {
            return Err(EidolonError::invalid_state(
                "camera state is not finite; cannot pan the character",
            ));
        }
        self.scene.get_mut(id)?.position = [moved.x, moved.y, moved.z];
        Ok(())
    }

    /// Start or resume playback.
    pub fn play(&mut self) {
        self.scene.clock_mut().play();
    }

    /// Pause playback.
    pub fn pause(&mut self) {
        self.scene.clock_mut().pause();
    }

    /// Move the shared clock to `time`.
    pub fn seek(&mut self, time: Duration) {
        self.scene.clock_mut().seek_to(time);
    }

    /// Set playback speed, rejecting non-finite input and clamping to [`SPEED_RANGE`].
    pub fn set_speed(&mut self, speed: f32) -> Result<(), EidolonError> {
        if !speed.is_finite() {
            return Err(EidolonError::invalid_value_in(
                "speed",
                "speed must be finite",
            ));
        }
        let speed = speed.clamp(*SPEED_RANGE.start(), *SPEED_RANGE.end());
        self.scene.clock_mut().set_speed(speed);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::character::Character;

    fn controller() -> SceneController {
        SceneController::new(Scene::default())
    }

    #[test]
    fn orbit_clamps_pitch_and_rejects_non_finite() {
        let mut c = controller();
        c.orbit(0.0, 1_000_000.0).unwrap();
        assert_eq!(c.scene().camera.pitch, 179.0);
        c.orbit(0.0, -1_000_000.0).unwrap();
        assert_eq!(c.scene().camera.pitch, 1.0);

        let yaw = c.scene().camera.yaw;
        for (dx, dy) in [
            (f32::NAN, 0.0),
            (0.0, f32::INFINITY),
            (f32::NEG_INFINITY, 1.0),
        ] {
            assert!(matches!(
                c.orbit(dx, dy),
                Err(EidolonError::InvalidValue { .. })
            ));
        }
        assert_eq!(c.scene().camera.yaw, yaw);
    }

    #[test]
    fn zoom_clamps_to_range_and_rejects_non_finite() {
        let mut c = controller();
        c.zoom(2.0).unwrap();
        assert_eq!(c.scene().camera.scale, 2.0);
        c.zoom(1_000_000.0).unwrap();
        assert_eq!(c.scene().camera.scale, 10.0);
        c.zoom(0.0).unwrap();
        assert_eq!(c.scene().camera.scale, 0.1);

        for factor in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
            assert!(matches!(
                c.zoom(factor),
                Err(EidolonError::InvalidValue { .. })
            ));
        }
    }

    #[test]
    fn speed_clamps_and_rejects_non_finite() {
        let mut c = controller();
        c.set_speed(2.0).unwrap();
        assert_eq!(c.scene().clock().speed(), 2.0);
        c.set_speed(100.0).unwrap();
        assert_eq!(c.scene().clock().speed(), 4.0);
        c.set_speed(-100.0).unwrap();
        assert_eq!(c.scene().clock().speed(), 0.25);

        for speed in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
            assert!(matches!(
                c.set_speed(speed),
                Err(EidolonError::InvalidValue { .. })
            ));
        }
    }

    #[test]
    fn play_pause_seek_control_the_clock() {
        let mut c = controller();
        assert!(!c.scene().clock().is_playing());
        c.play();
        assert!(c.scene().clock().is_playing());
        c.seek(Duration::from_millis(500));
        assert_eq!(c.scene().clock().position(), Duration::from_millis(500));
        c.pause();
        assert!(!c.scene().clock().is_playing());
    }

    #[test]
    fn select_rejects_unknown_ids_without_changing_the_selection() {
        let mut c = controller();
        let id = c.scene_mut().add_character(Character::empty_for_test());
        c.select(id).unwrap();
        assert_eq!(c.selected(), Some(id));

        assert!(matches!(
            c.select(CharacterId::from_raw(7)),
            Err(EidolonError::NotFound(_))
        ));
        assert_eq!(c.selected(), Some(id));
    }

    #[test]
    fn pan_camera_moves_the_target_and_rejects_bad_input() {
        let mut c = controller();
        let before = c.scene().camera.target;
        c.pan_camera(20.0, 0.0, 600).unwrap();
        assert_ne!(c.scene().camera.target, before);

        assert!(matches!(
            c.pan_camera(1.0, 0.0, 0),
            Err(EidolonError::InvalidValue { .. })
        ));
        assert!(matches!(
            c.pan_camera(f32::NAN, 0.0, 600),
            Err(EidolonError::InvalidValue { .. })
        ));
    }

    #[test]
    fn pan_character_moves_the_character_and_rejects_unknown_ids_and_non_finite() {
        let mut c = controller();
        let id = c.scene_mut().add_character(Character::empty_for_test());
        let before = c.scene().get(id).unwrap().position;
        c.pan_character(id, 20.0, 0.0, 600).unwrap();
        assert_ne!(c.scene().get(id).unwrap().position, before);

        assert!(matches!(
            c.pan_character(CharacterId::from_raw(7), 1.0, 0.0, 600),
            Err(EidolonError::NotFound(_))
        ));
        assert!(matches!(
            c.pan_character(id, f32::INFINITY, 0.0, 600),
            Err(EidolonError::InvalidValue { .. })
        ));
        assert!(matches!(
            c.pan_character(id, 1.0, 0.0, 0),
            Err(EidolonError::InvalidValue { .. })
        ));
    }
}
