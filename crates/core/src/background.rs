//! Scene background model: solid color, viewport-fit 2D image, or equirectangular panorama.
//!
//! Backgrounds are scene data (`Scene::background`). Textures are GPU resources bound to a
//! single renderer context; [`BackgroundTexture`] carries the owning renderer's context id so
//! [`crate::renderer::Renderer`] can reject resources from a different device/context.
//!
//! The `Color` variant overrides the renderer-wide backdrop clear color for that scene.
//! `Image` and `Panorama` composite over the backdrop (see the renderer's background pass).

use std::fmt;
use std::sync::Arc;

use crate::texture::Texture;

/// How a 2D background image fills the viewport.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[cfg_attr(
    feature = "serde",
    derive(serde::Serialize, serde::Deserialize, schemars::JsonSchema)
)]
#[cfg_attr(feature = "serde", serde(rename_all = "kebab-case"))]
pub enum BackgroundFit {
    /// Scale to cover the viewport, cropping overflow. Default.
    #[default]
    Cover,
    /// Scale to fit entirely inside the viewport; uncovered areas show the backdrop.
    Contain,
    /// Stretch to the viewport, ignoring the image aspect ratio.
    Stretch,
}

impl std::str::FromStr for BackgroundFit {
    type Err = InvalidBackgroundFit;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.to_ascii_lowercase().as_str() {
            "cover" => Ok(Self::Cover),
            "contain" => Ok(Self::Contain),
            "stretch" => Ok(Self::Stretch),
            other => Err(InvalidBackgroundFit(other.to_owned())),
        }
    }
}

impl BackgroundFit {
    /// Every fit mode, in a stable order.
    pub const ALL: &'static [Self] = &[Self::Cover, Self::Contain, Self::Stretch];

    /// The canonical lower-case name, shared by `FromStr`, serde, and CLI value parsing.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Cover => "cover",
            Self::Contain => "contain",
            Self::Stretch => "stretch",
        }
    }
}

impl fmt::Display for BackgroundFit {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// A string did not name one of `cover`, `contain`, or `stretch`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InvalidBackgroundFit(pub String);

impl fmt::Display for InvalidBackgroundFit {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "expected cover, contain, or stretch, got '{}'", self.0)
    }
}

impl std::error::Error for InvalidBackgroundFit {}

/// GPU-backed background texture bound to one renderer context.
///
/// Constructed only by [`crate::renderer::Renderer`] loaders, so a [`Background`] can never
/// carry a texture from a different renderer.
#[derive(Clone)]
pub struct BackgroundTexture {
    pub(crate) texture: Arc<Texture>,
    pub(crate) context_id: u64,
}

impl BackgroundTexture {
    pub(crate) fn new(texture: Texture, context_id: u64) -> Self {
        Self {
            texture: Arc::new(texture),
            context_id,
        }
    }

    /// The bind group for the background pass (`texture` + sampler at bindings 0/1).
    pub(crate) fn bind_group(&self) -> &wgpu::BindGroup {
        &self.texture.bind_group
    }
}

impl fmt::Debug for BackgroundTexture {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("BackgroundTexture").finish_non_exhaustive()
    }
}

/// Scene background: solid color, viewport-fit image, or panorama. The three forms are
/// mutually exclusive.
#[derive(Clone, Debug)]
pub enum Background {
    /// Solid clear color (RGBA, 0.0–1.0); overrides the renderer backdrop for this scene.
    Color([f64; 4]),
    /// A 2D image composited over the backdrop with the given fit mode.
    Image {
        texture: BackgroundTexture,
        fit: BackgroundFit,
    },
    /// An equirectangular panorama sampled by the camera view rotation (translation ignored).
    Panorama(BackgroundTexture),
}

impl Background {
    /// Replace the fit mode, keeping everything else. Non-image variants are returned as-is.
    pub fn with_fit(self, fit: BackgroundFit) -> Self {
        match self {
            Self::Image { texture, .. } => Self::Image { texture, fit },
            other => other,
        }
    }

    pub(crate) fn context_id(&self) -> Option<u64> {
        match self {
            Self::Color(_) => None,
            Self::Image { texture, .. } | Self::Panorama(texture) => Some(texture.context_id),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fit_parses_case_insensitively() {
        assert_eq!("cover".parse(), Ok(BackgroundFit::Cover));
        assert_eq!("Contain".parse(), Ok(BackgroundFit::Contain));
        assert_eq!("STRETCH".parse(), Ok(BackgroundFit::Stretch));
        assert!("fit".parse::<BackgroundFit>().is_err());
    }

    #[test]
    fn fit_default_is_cover() {
        assert_eq!(BackgroundFit::default(), BackgroundFit::Cover);
    }
}
