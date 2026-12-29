use std::fmt;
use std::str::FromStr;
use std::sync::Arc;

use crate::texture::Texture;

/// Arm width variant used by a visible body.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
#[cfg_attr(
    feature = "serde",
    derive(serde::Serialize, serde::Deserialize, schemars::JsonSchema)
)]
#[cfg_attr(feature = "serde", serde(rename_all = "kebab-case"))]
pub enum SkinType {
    /// Steve-style wide arms (`classic.obj`).
    #[default]
    Classic,
    /// Alex-style slim arms (`slim.obj`).
    Slim,
}

impl SkinType {
    /// Both skin types, in a stable order.
    pub const ALL: &'static [Self] = &[Self::Classic, Self::Slim];

    /// The canonical lower-case name, shared by `FromStr`, `Display`, and serde.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Classic => "classic",
            Self::Slim => "slim",
        }
    }
}

impl fmt::Display for SkinType {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for SkinType {
    type Err = InvalidSkinType;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        match value.to_ascii_lowercase().as_str() {
            "classic" => Ok(Self::Classic),
            "slim" => Ok(Self::Slim),
            _ => Err(InvalidSkinType(value.to_owned())),
        }
    }
}

/// A string did not name a [`SkinType`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InvalidSkinType(pub String);

impl fmt::Display for InvalidSkinType {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "unknown skin type: '{}' (expected classic or slim)",
            self.0
        )
    }
}

impl std::error::Error for InvalidSkinType {}

/// A visible player body: one skin atlas and its arm geometry selection.
#[derive(Clone)]
pub struct Body {
    pub(crate) skin: Arc<Texture>,
    skin_type: SkinType,
    pub(crate) context_id: u64,
}

impl Body {
    pub(crate) fn new(texture: Texture, skin_type: SkinType, context_id: u64) -> Self {
        Self {
            skin: Arc::new(texture),
            skin_type,
            context_id,
        }
    }

    pub fn skin_type(&self) -> SkinType {
        self.skin_type
    }

    pub fn set_skin_type(&mut self, skin_type: SkinType) {
        self.skin_type = skin_type;
    }
}

impl fmt::Debug for Body {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Body")
            .field("skin_type", &self.skin_type)
            .finish_non_exhaustive()
    }
}
