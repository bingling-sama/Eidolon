use std::fmt;
use std::str::FromStr;
use std::sync::Arc;

use crate::texture::Texture;

/// GPU-backed visual atlas shared by cape and elytra rendering.
#[derive(Clone)]
pub struct BackEquipmentAtlas {
    pub(crate) texture: Arc<Texture>,
    pub(crate) context_id: u64,
}

impl BackEquipmentAtlas {
    pub(crate) fn new(texture: Texture, context_id: u64) -> Self {
        Self {
            texture: Arc::new(texture),
            context_id,
        }
    }
}

impl fmt::Debug for BackEquipmentAtlas {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("BackEquipmentAtlas").finish_non_exhaustive()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(
    feature = "serde",
    derive(serde::Serialize, serde::Deserialize, schemars::JsonSchema)
)]
#[cfg_attr(feature = "serde", serde(rename_all = "kebab-case"))]
pub enum BackEquipmentKind {
    Cape,
    Elytra,
}

impl BackEquipmentKind {
    /// Both back-equipment kinds, in a stable order.
    pub const ALL: &'static [Self] = &[Self::Cape, Self::Elytra];

    /// The canonical lower-case name, shared by `FromStr`, `Display`, and serde.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Cape => "cape",
            Self::Elytra => "elytra",
        }
    }
}

impl fmt::Display for BackEquipmentKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// A string did not name a [`BackEquipmentKind`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct InvalidBackEquipmentKind;

impl fmt::Display for InvalidBackEquipmentKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("expected cape or elytra")
    }
}

impl std::error::Error for InvalidBackEquipmentKind {}

impl FromStr for BackEquipmentKind {
    type Err = InvalidBackEquipmentKind;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        match value.to_ascii_lowercase().as_str() {
            "cape" => Ok(Self::Cape),
            "elytra" => Ok(Self::Elytra),
            _ => Err(InvalidBackEquipmentKind),
        }
    }
}

/// One back-equipment atlas and the geometry used to present it.
#[derive(Clone, Debug)]
pub struct BackEquipment {
    atlas: BackEquipmentAtlas,
    kind: BackEquipmentKind,
}

impl BackEquipment {
    pub fn new(atlas: BackEquipmentAtlas, kind: BackEquipmentKind) -> Self {
        Self { atlas, kind }
    }

    pub fn kind(&self) -> BackEquipmentKind {
        self.kind
    }

    pub fn set_kind(&mut self, kind: BackEquipmentKind) {
        self.kind = kind;
    }

    pub fn atlas(&self) -> &BackEquipmentAtlas {
        &self.atlas
    }
}
