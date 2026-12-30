//! Shared translation helpers that turn entry-point input into core's [`SceneSpec`].

use eidolon_core::visibility::{BodyPartId, BodyVisibility};
use serde::de::DeserializeOwned;
use serde_json::Value;

use crate::error::AppError;

/// Deserialize a hand-written scene-spec fragment from a JSON literal. These literals are fixed by
/// this code, so a deserialization failure here is a programming error rather than a user error.
pub(crate) fn spec<T: DeserializeOwned>(value: Value) -> T {
    serde_json::from_value(value).expect("hand-written SceneSpec JSON literal must deserialize")
}

/// Build a [`BodyVisibility`] from SkinRenderMC-style `hideInner`/`hideOuter`/`hideParts`
/// parameters. Parts are parsed with core's [`BodyPartId`] vocabulary; `_` is normalized to `-` so
/// the historical underscore spellings keep working, but everything else is validated by core.
pub(crate) fn body_visibility_spec(
    hide_inner: Option<bool>,
    hide_outer: Option<bool>,
    hide_parts: Option<&str>,
) -> Result<BodyVisibility, AppError> {
    let mut visibility = BodyVisibility::default();

    if hide_inner.unwrap_or(false) {
        visibility.set_inner_layers(false);
    }
    if hide_outer.unwrap_or(false) {
        visibility.set_outer_layers(false);
    }

    for raw in hide_parts.unwrap_or_default().split(',') {
        let part = raw.trim();
        if part.is_empty() {
            continue;
        }
        let part_id: BodyPartId = part
            .replace('_', "-")
            .parse()
            .map_err(|_| AppError::BadRequest(format!("Unknown hideParts value '{part}'")))?;
        visibility.set_part(part_id, false, false);
    }

    Ok(visibility)
}
