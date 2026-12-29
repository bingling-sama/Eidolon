//! Visibility controls for the six body parts and their two skin layers.

use std::fmt;
use std::str::FromStr;

/// One of the six drawable body parts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(
    feature = "serde",
    derive(serde::Serialize, serde::Deserialize, schemars::JsonSchema)
)]
#[cfg_attr(feature = "serde", serde(rename_all = "kebab-case"))]
pub enum BodyPartId {
    Head,
    Body,
    RightArm,
    LeftArm,
    RightLeg,
    LeftLeg,
}

impl BodyPartId {
    /// Every drawable body part, in a stable order.
    pub const ALL: &'static [Self] = &[
        Self::Head,
        Self::Body,
        Self::RightArm,
        Self::LeftArm,
        Self::RightLeg,
        Self::LeftLeg,
    ];

    /// The canonical kebab-case name, shared by `FromStr`, `Display`, and serde.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Head => "head",
            Self::Body => "body",
            Self::RightArm => "right-arm",
            Self::LeftArm => "left-arm",
            Self::RightLeg => "right-leg",
            Self::LeftLeg => "left-leg",
        }
    }
}

impl fmt::Display for BodyPartId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// A string did not name a [`BodyPartId`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct InvalidBodyPart;

impl fmt::Display for InvalidBodyPart {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("expected head, body, right-arm, left-arm, right-leg, or left-leg")
    }
}

impl std::error::Error for InvalidBodyPart {}

impl FromStr for BodyPartId {
    type Err = InvalidBodyPart;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        match value.to_ascii_lowercase().as_str() {
            "head" => Ok(Self::Head),
            "body" => Ok(Self::Body),
            "right-arm" => Ok(Self::RightArm),
            "left-arm" => Ok(Self::LeftArm),
            "right-leg" => Ok(Self::RightLeg),
            "left-leg" => Ok(Self::LeftLeg),
            _ => Err(InvalidBodyPart),
        }
    }
}

/// Visibility of a body's inner and outer mesh.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(
    feature = "serde",
    derive(serde::Serialize, serde::Deserialize, schemars::JsonSchema)
)]
#[cfg_attr(feature = "serde", serde(deny_unknown_fields))]
pub struct PartVisibility {
    pub inner: bool,
    pub outer: bool,
}

impl Default for PartVisibility {
    fn default() -> Self {
        Self {
            inner: true,
            outer: true,
        }
    }
}

/// Visibility state for all six body parts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(
    feature = "serde",
    derive(serde::Serialize, serde::Deserialize, schemars::JsonSchema)
)]
#[cfg_attr(
    feature = "serde",
    serde(deny_unknown_fields, rename_all = "camelCase")
)]
pub struct BodyVisibility {
    pub head: PartVisibility,
    pub body: PartVisibility,
    pub right_arm: PartVisibility,
    pub left_arm: PartVisibility,
    pub right_leg: PartVisibility,
    pub left_leg: PartVisibility,
}

impl Default for BodyVisibility {
    fn default() -> Self {
        let visible = PartVisibility::default();
        Self {
            head: visible,
            body: visible,
            right_arm: visible,
            left_arm: visible,
            right_leg: visible,
            left_leg: visible,
        }
    }
}

impl BodyVisibility {
    pub fn get(&self, part: BodyPartId) -> &PartVisibility {
        match part {
            BodyPartId::Head => &self.head,
            BodyPartId::Body => &self.body,
            BodyPartId::RightArm => &self.right_arm,
            BodyPartId::LeftArm => &self.left_arm,
            BodyPartId::RightLeg => &self.right_leg,
            BodyPartId::LeftLeg => &self.left_leg,
        }
    }

    pub fn get_mut(&mut self, part: BodyPartId) -> &mut PartVisibility {
        match part {
            BodyPartId::Head => &mut self.head,
            BodyPartId::Body => &mut self.body,
            BodyPartId::RightArm => &mut self.right_arm,
            BodyPartId::LeftArm => &mut self.left_arm,
            BodyPartId::RightLeg => &mut self.right_leg,
            BodyPartId::LeftLeg => &mut self.left_leg,
        }
    }

    pub fn set_part(&mut self, part: BodyPartId, inner: bool, outer: bool) {
        *self.get_mut(part) = PartVisibility { inner, outer };
    }

    pub fn set_inner_layers(&mut self, visible: bool) {
        for part in [
            BodyPartId::Head,
            BodyPartId::Body,
            BodyPartId::RightArm,
            BodyPartId::LeftArm,
            BodyPartId::RightLeg,
            BodyPartId::LeftLeg,
        ] {
            self.get_mut(part).inner = visible;
        }
    }

    pub fn set_outer_layers(&mut self, visible: bool) {
        for part in [
            BodyPartId::Head,
            BodyPartId::Body,
            BodyPartId::RightArm,
            BodyPartId::LeftArm,
            BodyPartId::RightLeg,
            BodyPartId::LeftLeg,
        ] {
            self.get_mut(part).outer = visible;
        }
    }

    pub fn set_all(&mut self, visible: bool) {
        self.set_inner_layers(visible);
        self.set_outer_layers(visible);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PARTS: [BodyPartId; 6] = [
        BodyPartId::Head,
        BodyPartId::Body,
        BodyPartId::RightArm,
        BodyPartId::LeftArm,
        BodyPartId::RightLeg,
        BodyPartId::LeftLeg,
    ];

    #[test]
    fn body_parts_parse_case_insensitively_and_display_kebab_case() {
        for (name, part) in [
            ("head", BodyPartId::Head),
            ("body", BodyPartId::Body),
            ("right-arm", BodyPartId::RightArm),
            ("left-arm", BodyPartId::LeftArm),
            ("right-leg", BodyPartId::RightLeg),
            ("left-leg", BodyPartId::LeftLeg),
        ] {
            assert_eq!(name.parse(), Ok(part));
            assert_eq!(part.to_string(), name);
            // Case-insensitive canonical names.
            assert_eq!(name.to_ascii_uppercase().parse(), Ok(part));
        }
        assert_eq!(BodyPartId::ALL.len(), 6);
        assert!("torso".parse::<BodyPartId>().is_err());
        assert!("right_arm".parse::<BodyPartId>().is_err());
    }

    #[test]
    fn defaults_show_every_layer() {
        let visibility = BodyVisibility::default();
        for part in PARTS {
            assert_eq!(*visibility.get(part), PartVisibility::default());
        }
    }

    #[test]
    fn setting_one_part_does_not_change_other_parts() {
        let mut visibility = BodyVisibility::default();
        visibility.set_part(BodyPartId::Head, false, true);

        assert_eq!(
            visibility.get(BodyPartId::Head),
            &PartVisibility {
                inner: false,
                outer: true
            }
        );
        for part in PARTS.into_iter().filter(|part| *part != BodyPartId::Head) {
            assert_eq!(*visibility.get(part), PartVisibility::default());
        }
    }

    #[test]
    fn batch_operations_only_change_their_target_layer() {
        let mut visibility = BodyVisibility::default();
        visibility.set_outer_layers(false);
        assert!(PARTS.into_iter().all(|part| {
            let value = visibility.get(part);
            value.inner && !value.outer
        }));

        visibility.set_inner_layers(false);
        assert!(PARTS.into_iter().all(|part| {
            let value = visibility.get(part);
            !value.inner && !value.outer
        }));
    }

    #[test]
    fn set_all_is_idempotent() {
        let mut visibility = BodyVisibility::default();
        visibility.set_all(false);
        visibility.set_all(false);
        assert!(PARTS.into_iter().all(|part| {
            let value = visibility.get(part);
            !value.inner && !value.outer
        }));
    }

    #[test]
    fn every_part_supports_all_four_layer_combinations() {
        for part in PARTS {
            for (inner, outer) in [(false, false), (false, true), (true, false), (true, true)] {
                let mut visibility = BodyVisibility::default();
                visibility.set_part(part, inner, outer);
                assert_eq!(visibility.get(part), &PartVisibility { inner, outer });
            }
        }
    }
}
