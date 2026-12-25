//! Background pass uniforms and the CPU-side mirrors of the shader math.
//!
//! [`fit_uv`] and [`panorama_uv`] mirror `BACKGROUND_SHADER` exactly; GPU snapshot tests
//! verify the shader against these mirrors, and the pure functions are unit-tested cheaply.

use cgmath::{Matrix4, SquareMatrix, Vector4};

use crate::background::BackgroundFit;
use crate::camera::Camera;

/// Uniform buffer shared by the background image and panorama pipelines.
///
/// Layout must match `BackgroundUniforms` in `BACKGROUND_SHADER`: `vec2` viewport, one `u32`
/// fit code, 4 bytes padding, then `mat4x4` inverse view-projection.
#[repr(C)]
#[derive(Copy, Clone, Debug, bytemuck::Pod, bytemuck::Zeroable)]
pub(crate) struct BackgroundUniforms {
    pub viewport: [f32; 2],
    pub fit: u32,
    pub _padding: u32,
    pub inv_view_proj: [[f32; 4]; 4],
}

/// Fit codes used by the shader (`BackgroundUniforms.fit`).
const FIT_COVER: u32 = 0;
const FIT_CONTAIN: u32 = 1;
const FIT_STRETCH: u32 = 2;

/// Compute the inverse view-projection for panorama sampling.
///
/// The view matrix's translation is zeroed before inversion, so camera pan (orbit target
/// changes) never moves the panorama — only yaw/pitch rotation and the lens (FOV/zoom) do.
pub(crate) fn inverse_view_projection(camera: &Camera, width: u32, height: u32) -> [[f32; 4]; 4] {
    let projection: Matrix4<f32> = camera.get_projection_matrix(width, height).into();
    let mut view: Matrix4<f32> = camera.get_view_matrix().into();
    view.w = Vector4::new(0.0, 0.0, 0.0, 1.0);

    (projection * view)
        .invert()
        .unwrap_or_else(Matrix4::identity)
        .into()
}

/// Uniforms for the 2D background image pass (`inv_view_proj` unused by the shader).
pub(crate) fn image_uniforms(width: u32, height: u32, fit: BackgroundFit) -> BackgroundUniforms {
    BackgroundUniforms {
        viewport: [width as f32, height as f32],
        fit: fit_code(fit),
        _padding: 0,
        inv_view_proj: Matrix4::identity().into(),
    }
}

/// Uniforms for the panorama pass.
pub(crate) fn panorama_uniforms(camera: &Camera, width: u32, height: u32) -> BackgroundUniforms {
    BackgroundUniforms {
        viewport: [width as f32, height as f32],
        fit: 0,
        _padding: 0,
        inv_view_proj: inverse_view_projection(camera, width, height),
    }
}

fn fit_code(fit: BackgroundFit) -> u32 {
    match fit {
        BackgroundFit::Cover => FIT_COVER,
        BackgroundFit::Contain => FIT_CONTAIN,
        BackgroundFit::Stretch => FIT_STRETCH,
    }
}

/// Map a screen-space UV (0..1, origin top-left) to an image UV under the given fit.
///
/// Returns `None` when the point lies in the letterbox/pillarbox region (`Contain` only).
/// Mirrors `fs_image` in `BACKGROUND_SHADER`; exercised by unit tests and kept as the
/// CPU-side reference for the GPU fit-mode tests.
#[cfg(test)]
pub(crate) fn fit_uv(
    fit: BackgroundFit,
    uv: [f32; 2],
    viewport: [f32; 2],
    image: [f32; 2],
) -> Option<[f32; 2]> {
    let screen_aspect = viewport[0] / viewport[1];
    let image_aspect = image[0] / image[1];
    let mapped = match fit {
        BackgroundFit::Stretch => uv,
        BackgroundFit::Cover => {
            if screen_aspect > image_aspect {
                [uv[0], (uv[1] - 0.5) * (image_aspect / screen_aspect) + 0.5]
            } else {
                [(uv[0] - 0.5) * (screen_aspect / image_aspect) + 0.5, uv[1]]
            }
        }
        BackgroundFit::Contain => {
            if screen_aspect > image_aspect {
                [(uv[0] - 0.5) * (screen_aspect / image_aspect) + 0.5, uv[1]]
            } else {
                [uv[0], (uv[1] - 0.5) * (image_aspect / screen_aspect) + 0.5]
            }
        }
    };
    match fit {
        BackgroundFit::Contain
            if mapped[0] < 0.0 || mapped[0] > 1.0 || mapped[1] < 0.0 || mapped[1] > 1.0 =>
        {
            None
        }
        _ => Some(mapped),
    }
}

/// Equirectangular UV for a world-space direction. Mirrors `fs_panorama`.
#[cfg(test)]
pub(crate) fn panorama_uv(direction: [f32; 3]) -> [f32; 2] {
    let u = direction[2].atan2(direction[0]) / (2.0 * std::f32::consts::PI) + 0.5;
    let v = direction[1].clamp(-1.0, 1.0).asin() / std::f32::consts::PI + 0.5;
    [u, v]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stretch_is_identity() {
        for uv in [[0.0, 0.0], [0.5, 0.5], [1.0, 1.0]] {
            assert_eq!(
                fit_uv(BackgroundFit::Stretch, uv, [800.0, 600.0], [64.0, 32.0]),
                Some(uv)
            );
        }
    }

    #[test]
    fn contain_letterboxes_a_wider_viewport() {
        // 2:1 image in a 4:1 viewport: image fills height, horizontal pillarbox.
        assert_eq!(
            fit_uv(
                BackgroundFit::Contain,
                [0.0, 0.5],
                [400.0, 100.0],
                [200.0, 100.0]
            ),
            None
        );
        assert_eq!(
            fit_uv(
                BackgroundFit::Contain,
                [0.5, 0.5],
                [400.0, 100.0],
                [200.0, 100.0]
            ),
            Some([0.5, 0.5])
        );
        // Image center stays centered and covers half the screen width.
        assert_eq!(
            fit_uv(
                BackgroundFit::Contain,
                [0.75, 0.5],
                [400.0, 100.0],
                [200.0, 100.0]
            ),
            Some([1.0, 0.5])
        );
    }

    #[test]
    fn contain_letterboxes_a_taller_viewport() {
        // 4:1 image in a 2:1 viewport: image fills width, vertical letterbox.
        assert_eq!(
            fit_uv(
                BackgroundFit::Contain,
                [0.5, 0.0],
                [200.0, 100.0],
                [400.0, 100.0]
            ),
            None
        );
        assert_eq!(
            fit_uv(
                BackgroundFit::Contain,
                [0.5, 0.25],
                [200.0, 100.0],
                [400.0, 100.0]
            ),
            Some([0.5, 0.0])
        );
        assert_eq!(
            fit_uv(
                BackgroundFit::Contain,
                [0.5, 0.5],
                [200.0, 100.0],
                [400.0, 100.0]
            ),
            Some([0.5, 0.5])
        );
    }

    #[test]
    fn cover_crops_without_leaving_the_image() {
        // Screen wider than image: vertical crop, x identity. Result stays in range.
        let mapped = fit_uv(
            BackgroundFit::Cover,
            [0.5, 0.0],
            [400.0, 100.0],
            [200.0, 100.0],
        );
        assert_eq!(mapped, Some([0.5, 0.25]));
        // Screen taller than image: horizontal crop, y identity.
        assert_eq!(
            fit_uv(
                BackgroundFit::Cover,
                [0.0, 0.5],
                [200.0, 100.0],
                [400.0, 100.0]
            ),
            Some([0.25, 0.5])
        );
    }

    #[test]
    fn panorama_uv_matches_the_issue_formula() {
        // Sight direction -z (the default camera at yaw=180 looks toward +z, so this is
        // its back): u = atan2(-1, 0)/(2π) + 0.5 = 0.25.
        let back = panorama_uv([0.0, 0.0, -1.0]);
        assert!((back[0] - 0.25).abs() < 1e-6, "{back:?}");
        assert!((back[1] - 0.5).abs() < 1e-6);
        // Sight direction +z (the default camera's forward): u = atan2(1, 0)/(2π) + 0.5 = 0.75.
        let front = panorama_uv([0.0, 0.0, 1.0]);
        assert!((front[0] - 0.75).abs() < 1e-6, "{front:?}");
        // Straight up maps to the top pole.
        let up = panorama_uv([0.0, 1.0, 0.0]);
        assert!((up[1] - 1.0).abs() < 1e-6);
        // Straight down maps to the bottom pole.
        let down = panorama_uv([0.0, -1.0, 0.0]);
        assert!((down[1] - 0.0).abs() < 1e-6);
        // +x is u = 0.5.
        assert!((panorama_uv([1.0, 0.0, 0.0])[0] - 0.5).abs() < 1e-6);
    }

    #[test]
    fn inverse_view_projection_ignores_camera_translation() {
        let base = Camera::default();
        let panned = Camera {
            target: [8.0, -2.0, 3.0],
            ..Camera::default()
        };
        let a = inverse_view_projection(&base, 800, 600);
        let b = inverse_view_projection(&panned, 800, 600);
        // Rotation-only matrices: pan may leave float noise in the zeroed column, but the
        // rotation/lens part must be unchanged within epsilon.
        for (ra, rb) in a.iter().flatten().zip(b.iter().flatten()) {
            assert!(
                (ra - rb).abs() < 1e-6,
                "pan (target change) must not move the panorama: {a:?} vs {b:?}"
            );
        }
        // Zoom (lens FOV) must change it.
        let zoomed = Camera {
            scale: 2.0,
            ..Camera::default()
        };
        assert_ne!(inverse_view_projection(&zoomed, 800, 600), a);
    }
}
