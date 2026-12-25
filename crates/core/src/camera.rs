use std::str::FromStr;

use cgmath::{ortho, perspective, Deg, Matrix4, Point3, Vector3};

/// Lens mode. Free-orbit cameras are perspective by default.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Projection {
    #[default]
    Perspective,
    Orthographic,
}

/// Named, orthographic views of a character.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ViewPreset {
    Front,
    Back,
    Left,
    Right,
    Top,
    Isometric,
}

impl ViewPreset {
    /// Yaw and pitch, in degrees, in the camera's orbit convention.
    pub fn angles(self) -> (f32, f32) {
        match self {
            Self::Front => (180.0, 90.0),
            Self::Back => (0.0, 90.0),
            Self::Left => (270.0, 90.0),
            Self::Right => (90.0, 90.0),
            Self::Top => (180.0, 180.0),
            // Tilt 35.264° above the horizon so the three world axes are
            // equally foreshortened (pitch is elevation + 90°).
            Self::Isometric => (225.0, 90.0 + (1.0_f32 / 3.0_f32.sqrt()).asin().to_degrees()),
        }
    }
}

/// A string did not match one of the six canonical preset names.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct InvalidViewPreset;

impl std::fmt::Display for InvalidViewPreset {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("expected front, back, left, right, top, or isometric")
    }
}

impl std::error::Error for InvalidViewPreset {}

impl FromStr for ViewPreset {
    type Err = InvalidViewPreset;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        match value {
            "front" => Ok(Self::Front),
            "back" => Ok(Self::Back),
            "left" => Ok(Self::Left),
            "right" => Ok(Self::Right),
            "top" => Ok(Self::Top),
            "isometric" => Ok(Self::Isometric),
            _ => Err(InvalidViewPreset),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Camera {
    /// Orbit yaw around the look-at target (degrees). Used in [`Camera::get_view_matrix`].
    pub yaw: f32,
    /// Orbit pitch (degrees). [`Camera::get_view_matrix`] uses `(pitch - 90°)` as polar angle from horizontal.
    pub pitch: f32,
    /// Magnification at the target plane. The orbit radius stays fixed.
    pub scale: f32,
    /// Look-at target center in world coordinates. Defaults to (0.0, 1.0, 0.0).
    pub target: [f32; 3],
    /// Lens mode. Existing manual orbit cameras use the default Perspective.
    pub projection: Projection,
}

impl Default for Camera {
    fn default() -> Self {
        Self {
            yaw: 180.0,
            pitch: 90.0,
            scale: 1.0,
            target: [0.0, 1.0, 0.0],
            projection: Projection::Perspective,
        }
    }
}

/// Orbit radius used by every view. Zoom is a lens zoom, not a dolly.
const ORBIT_RADIUS: f32 = 4.0;
/// Field of view at `scale == 1.0` (degrees).
const DEFAULT_FOVY_DEG: f32 = 60.0;
/// Field of view stays within [MIN_FOVY, MAX_FOVY] so extreme zooms cannot produce a
/// degenerate (or mirroring) projection.
const MIN_FOVY_DEG: f32 = 1.0;
const MAX_FOVY_DEG: f32 = 120.0;

impl Camera {
    pub fn new() -> Self {
        Self::default()
    }

    /// Apply a named orthographic view without reframing or changing magnification.
    pub fn set_view_preset(&mut self, preset: ViewPreset) {
        (self.yaw, self.pitch) = preset.angles();
        self.projection = Projection::Orthographic;
    }

    /// The screen-right and screen-up directions, including at the orbit poles.
    pub fn screen_axes(&self) -> (Vector3<f32>, Vector3<f32>) {
        let (sin_yaw, cos_yaw) = self.yaw.to_radians().sin_cos();
        let (sin_pitch, cos_pitch) = (self.pitch - 90.0).to_radians().sin_cos();
        // At the poles, continue the orientation of the orbit on [0°, 180°].
        let sign = if cos_pitch < -1.0e-5 { -1.0 } else { 1.0 };
        let right = Vector3::new(cos_yaw, 0.0, -sin_yaw) * sign;
        let up = Vector3::new(-sin_yaw * sin_pitch, cos_pitch, -cos_yaw * sin_pitch) * sign;
        (right, up)
    }

    /// Move the look-at target by a world-space offset expressed in the camera's
    /// local screen axes: `+dx` along screen-right and `+dy` along screen-up.
    ///
    /// Orbit angles, magnification and projection are untouched; only the target
    /// (and therefore the eye position) shifts. Callers translate device-space
    /// input (pixels × sensitivity ÷ scale) into world units.
    pub fn pan(&mut self, dx: f32, dy: f32) {
        let (right, up) = self.screen_axes();
        self.target[0] += right.x * dx + up.x * dy;
        self.target[1] += right.y * dx + up.y * dy;
        self.target[2] += right.z * dx + up.z * dy;
    }

    /// Computes the view matrix from camera parameters.
    pub fn get_view_matrix(&self) -> [[f32; 4]; 4] {
        let distance = ORBIT_RADIUS;
        let yaw_rad = self.yaw.to_radians();
        let pitch_rad = (self.pitch - 90.0).to_radians();

        let eye_x = self.target[0] + distance * yaw_rad.sin() * pitch_rad.cos();
        let eye_y = self.target[1] + distance * pitch_rad.sin();
        let eye_z = self.target[2] + distance * yaw_rad.cos() * pitch_rad.cos();

        let eye = Point3::new(eye_x, eye_y, eye_z);
        if pitch_rad.cos().abs() < 1.0e-5 {
            // World-up is parallel to the sightline at a pole. Derive the
            // sightline from the orbit angles, not from a rounded eye-target
            // subtraction (which loses its horizontal components after panning).
            let forward = -Vector3::new(
                yaw_rad.sin() * pitch_rad.cos(),
                pitch_rad.sin(),
                yaw_rad.cos() * pitch_rad.cos(),
            );
            return Matrix4::look_to_rh(eye, forward, self.screen_axes().1).into();
        }
        let center = Point3::new(self.target[0], self.target[1], self.target[2]);
        let up = Vector3::new(0.0, 1.0, 0.0);

        Matrix4::look_at_rh(eye, center, up).into()
    }

    /// Computes the projection matrix from camera parameters.
    pub fn get_projection_matrix(&self, width: u32, height: u32) -> [[f32; 4]; 4] {
        let aspect_ratio = width as f32 / height as f32;
        // Lens zoom: keep the orbit radius and narrow the field of view instead.
        let half_angle = ((DEFAULT_FOVY_DEG * 0.5).to_radians().tan() / self.scale).atan();
        let half_angle = half_angle.clamp(
            (MIN_FOVY_DEG * 0.5).to_radians(),
            (MAX_FOVY_DEG * 0.5).to_radians(),
        );
        let znear = 0.1;
        let zfar = 1024.0;
        match self.projection {
            Projection::Perspective => {
                let fovy = Deg(2.0 * half_angle.to_degrees());
                perspective(fovy, aspect_ratio, znear, zfar).into()
            }
            Projection::Orthographic => {
                let half_height = ORBIT_RADIUS * half_angle.tan();
                let half_width = half_height * aspect_ratio;
                // cgmath's ortho uses OpenGL's [-1, 1] depth. wgpu clips
                // directly to [0, 1]; without this conversion nearby objects
                // would be clipped away.
                let mut projection = ortho(
                    -half_width,
                    half_width,
                    -half_height,
                    half_height,
                    znear,
                    zfar,
                );
                projection.z.z *= 0.5;
                projection.w.z = projection.w.z * 0.5 + 0.5;
                projection.into()
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn presets_apply_expected_angles_without_moving_target_or_changing_zoom() {
        let cases = [
            ("front", ViewPreset::Front, 180.0, 90.0),
            ("back", ViewPreset::Back, 0.0, 90.0),
            ("left", ViewPreset::Left, 270.0, 90.0),
            ("right", ViewPreset::Right, 90.0, 90.0),
            ("top", ViewPreset::Top, 180.0, 180.0),
            ("isometric", ViewPreset::Isometric, 225.0, 125.26439),
        ];
        for (name, preset, yaw, pitch) in cases {
            assert_eq!(name.parse(), Ok(preset));
            let mut camera = Camera {
                target: [8.0, 1.0, 8.0],
                scale: 1.75,
                ..Camera::default()
            };
            camera.set_view_preset(preset);
            assert_eq!(camera.target, [8.0, 1.0, 8.0]);
            assert_eq!(camera.scale, 1.75);
            assert_eq!(camera.yaw, yaw);
            assert!((camera.pitch - pitch).abs() < 1.0e-4);
            assert_eq!(camera.projection, Projection::Orthographic);
            let view = camera.get_view_matrix();
            assert!(view.iter().flatten().all(|value| value.is_finite()));
            assert!(view[3][2].is_finite());
        }
        assert!("bottom".parse::<ViewPreset>().is_err());
        assert!("TOP".parse::<ViewPreset>().is_err());
    }

    #[test]
    fn top_preserves_screen_axes_after_panning_and_leaves_the_pole_without_roll() {
        let mut camera = Camera::default();
        camera.set_view_preset(ViewPreset::Top);
        let reference = camera.get_view_matrix();
        assert!(reference[0][0] < -0.9999, "screen right points west");
        assert!(reference[2][1] > 0.9999, "screen up follows +Z");
        for target in [[8.0, 1.0, 8.0], [-8.0, -2.0, 3.0]] {
            camera.target = target;
            let view = camera.get_view_matrix();
            assert!(view.iter().flatten().all(|value| value.is_finite()));
            assert_eq!(view[..3], reference[..3]);
            let (right, up) = camera.screen_axes();
            assert!((view[0][0] - right.x).abs() < 1.0e-5);
            assert!((view[2][1] - up.z).abs() < 1.0e-5);
        }
        camera.pitch = 179.0;
        let near = camera.get_view_matrix();
        assert!(near[0][0] < -0.9999);
        assert!(near[2][1] > 0.9998);
    }

    #[test]
    fn pan_moves_target_along_screen_axes_without_changing_orbit_or_projection() {
        let mut camera = Camera::default();
        // Default yaw=180°, pitch=90°: screen-right is world -X, screen-up is world +Y.
        let before_view = camera.get_view_matrix();
        let before_projection = camera.get_projection_matrix(800, 600);

        camera.pan(0.5, -0.25);

        assert_eq!(camera.target[0], -0.5);
        assert_eq!(camera.target[1], 0.75);
        assert!(camera.target[2].abs() < 1.0e-6);
        assert_eq!(camera.yaw, 180.0);
        assert_eq!(camera.pitch, 90.0);
        assert_eq!(camera.scale, 1.0);
        let after_view = camera.get_view_matrix();
        // Only the translation column moves; the rotation rows stay the same
        // up to the floating-point rounding of `eye - center` at the new target.
        for (before_row, after_row) in before_view[..3].iter().zip(&after_view[..3]) {
            for (before, after) in before_row.iter().zip(after_row) {
                assert!((after - before).abs() < 1.0e-6);
            }
        }
        assert_ne!(after_view, before_view);
        assert_eq!(camera.get_projection_matrix(800, 600), before_projection);
    }

    #[test]
    fn pan_at_top_view_moves_target_along_screen_up_and_stays_finite() {
        let mut camera = Camera {
            target: [8.0, 1.0, 8.0],
            ..Camera::default()
        };
        camera.set_view_preset(ViewPreset::Top);
        // Top preset (yaw 180°, pitch 180°): screen-right is world -X, screen-up is world +Z.
        camera.pan(0.3, 0.5);

        assert!((camera.target[0] - 7.7).abs() < 1.0e-6);
        assert!((camera.target[1] - 1.0).abs() < 1.0e-6);
        assert!((camera.target[2] - 8.5).abs() < 1.0e-6);
        let view = camera.get_view_matrix();
        assert!(view.iter().flatten().all(|value| value.is_finite()));
    }

    #[test]
    fn isometric_projection_foreshortens_all_three_world_axes_equally() {
        let mut camera = Camera::default();
        camera.set_view_preset(ViewPreset::Isometric);
        let projection: Matrix4<f32> = camera.get_projection_matrix(512, 512).into();
        let view: Matrix4<f32> = camera.get_view_matrix().into();
        let near = projection * cgmath::Vector4::new(0.0, 0.0, -0.1, 1.0);
        let far = projection * cgmath::Vector4::new(0.0, 0.0, -1024.0, 1.0);
        assert!(near.z.abs() < 1.0e-6);
        assert!((far.z - 1.0).abs() < 1.0e-6);
        let matrix = projection * view;
        let axes = [matrix.x, matrix.y, matrix.z];
        let squared_screen_length = |v: cgmath::Vector4<f32>| v.x * v.x + v.y * v.y;
        for axis in axes {
            assert_eq!(axis.w, 0.0, "projected size does not depend on depth");
            assert!((squared_screen_length(axis) - squared_screen_length(axes[0])).abs() < 1.0e-6);
        }
        let mut zoomed = camera;
        zoomed.scale = 2.0;
        let wide = camera.get_projection_matrix(800, 600);
        let narrow = zoomed.get_projection_matrix(800, 600);
        assert!((narrow[1][1] / wide[1][1] - 2.0).abs() < 1.0e-5);
        assert!((wide[1][1] / wide[0][0] - 4.0 / 3.0).abs() < 1.0e-5);
    }

    #[test]
    fn view_matrix_default_looks_at_center() {
        // yaw=180, pitch=90, scale=1.0 — default render view
        let camera = Camera {
            yaw: 180.0,
            pitch: 90.0,
            scale: 1.0,
            target: [0.0, 1.0, 0.0],
            projection: Default::default(),
        };
        let view = camera.get_view_matrix();
        // view matrix should be non-identity and finite
        for row in &view {
            for &val in row {
                assert!(val.is_finite(), "view matrix contains non-finite value");
            }
        }
    }

    #[test]
    fn zoom_keeps_the_field_of_view_within_bounds() {
        let fovy = |scale: f32| {
            let proj = Camera {
                yaw: 0.0,
                pitch: 90.0,
                scale,
                target: [0.0, 1.0, 0.0],
                projection: Default::default(),
            }
            .get_projection_matrix(800, 600);
            2.0 * (1.0 / proj[1][1]).atan().to_degrees()
        };

        assert!(
            (fovy(1.0) - 60.0).abs() < 0.01,
            "default fovy: {}",
            fovy(1.0)
        );
        assert!(fovy(2.0) < fovy(1.0));
        assert!(
            (fovy(10_000.0) - 1.0).abs() < 0.01,
            "max zoom: {}",
            fovy(10_000.0)
        );
        assert!(
            (fovy(0.0001) - 120.0).abs() < 0.01,
            "min zoom: {}",
            fovy(0.0001)
        );
    }

    #[test]
    fn zoom_narrows_the_lens_without_moving_the_camera() {
        let zoomed = Camera {
            yaw: 0.0,
            pitch: 90.0,
            scale: 2.0,
            target: [0.0, 1.0, 0.0],
            projection: Default::default(),
        };
        let wide = Camera {
            yaw: 0.0,
            pitch: 90.0,
            scale: 1.0,
            target: [0.0, 1.0, 0.0],
            projection: Default::default(),
        };
        // A lens zoom keeps the orbit radius fixed, so the view matrix is unchanged...
        assert_eq!(zoomed.get_view_matrix(), wide.get_view_matrix());
        // ...and only the projection narrows.
        assert_ne!(
            zoomed.get_projection_matrix(800, 600),
            wide.get_projection_matrix(800, 600)
        );
    }

    #[test]
    fn projection_matrix_valid_aspect() {
        let camera = Camera::new();
        let proj = camera.get_projection_matrix(800, 600);
        // projection matrix should be finite
        for row in &proj {
            for &val in row {
                assert!(
                    val.is_finite(),
                    "projection matrix contains non-finite value"
                );
            }
        }
        // last row should be [0, 0, -1, 0] for perspective projection
        assert!(
            proj[3][2] < 0.0,
            "expected negative z-component in projection"
        );
    }

    #[test]
    fn projection_matrix_square_aspect() {
        let camera = Camera::new();
        let proj_square = camera.get_projection_matrix(600, 600);
        let proj_wide = camera.get_projection_matrix(800, 600);
        // different aspect ratios produce different matrices
        assert_ne!(proj_square, proj_wide);
    }
}
