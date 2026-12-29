//! Shared translation helpers that turn entry-point input into core's [`SceneSpec`].
//!
//! The spec types are `#[non_exhaustive]` with no public constructors, so serde is the
//! only construction path; these helpers deserialize hand-written JSON literals that never
//! vary with user input.

use eidolon_core::{
    animation::{AnimationPreset, LoopMode},
    body::SkinType,
    spec::{BodyVisibilitySpec, SceneSpec, Viewport},
    visibility::BodyPartId,
};
use serde::de::DeserializeOwned;
use serde_json::{json, Value};

use crate::error::AppError;

/// Deserialize a hand-written scene-spec fragment from a JSON literal. These literals are fixed by
/// this code, so a deserialization failure here is a programming error rather than a user error.
pub(crate) fn spec<T: DeserializeOwned>(value: Value) -> T {
    serde_json::from_value(value).expect("hand-written SceneSpec JSON literal must deserialize")
}

pub(crate) fn viewport(width: u32, height: u32) -> Viewport {
    spec(json!({ "width": width, "height": height }))
}

/// A single-character scene with all-default pose/visibility, used as the base that flat query
/// overrides are merged into via [`SceneSpec::with_overrides`].
pub(crate) fn single_skin_spec(texture: &str, viewport: Viewport) -> SceneSpec {
    spec(json!({
        "viewport": viewport,
        "characters": [{
            "texture": texture,
            "skinType": SkinType::Classic,
            "posture": AnimationPreset::Idle,
            "loopMode": LoopMode::Loop,
            "visibility": BodyVisibilitySpec::default(),
            "position": [0.0, 0.0, 0.0],
            "rotation": [0.0, 0.0, 0.0]
        }]
    }))
}

/// Build a [`BodyVisibilitySpec`] from SkinRenderMC-style `hideInner`/`hideOuter`/`hideParts`
/// parameters. Parts are parsed with core's [`BodyPartId`] vocabulary; `_` is normalized to `-` so
/// the historical underscore spellings keep working, but everything else is validated by core.
pub(crate) fn body_visibility_spec(
    hide_inner: Option<bool>,
    hide_outer: Option<bool>,
    hide_parts: Option<&str>,
) -> Result<BodyVisibilitySpec, AppError> {
    let mut visibility = BodyVisibilitySpec::default();

    if hide_inner.unwrap_or(false) {
        for part in [
            &mut visibility.head,
            &mut visibility.body,
            &mut visibility.right_arm,
            &mut visibility.left_arm,
            &mut visibility.right_leg,
            &mut visibility.left_leg,
        ] {
            part.inner = false;
        }
    }
    if hide_outer.unwrap_or(false) {
        for part in [
            &mut visibility.head,
            &mut visibility.body,
            &mut visibility.right_arm,
            &mut visibility.left_arm,
            &mut visibility.right_leg,
            &mut visibility.left_leg,
        ] {
            part.outer = false;
        }
    }

    for raw in hide_parts.unwrap_or_default().split(',') {
        let part = raw.trim();
        if part.is_empty() {
            continue;
        }
        let normalized = part.replace('_', "-");
        let part_id: BodyPartId = normalized
            .parse()
            .map_err(|_| AppError::BadRequest(format!("Unknown hideParts value '{part}'")))?;
        match part_id {
            BodyPartId::Head => visibility.head = spec(json!({ "inner": false, "outer": false })),
            BodyPartId::Body => visibility.body = spec(json!({ "inner": false, "outer": false })),
            BodyPartId::RightArm => {
                visibility.right_arm = spec(json!({ "inner": false, "outer": false }))
            }
            BodyPartId::LeftArm => {
                visibility.left_arm = spec(json!({ "inner": false, "outer": false }))
            }
            BodyPartId::RightLeg => {
                visibility.right_leg = spec(json!({ "inner": false, "outer": false }))
            }
            BodyPartId::LeftLeg => {
                visibility.left_leg = spec(json!({ "inner": false, "outer": false }))
            }
        }
    }

    Ok(visibility)
}
