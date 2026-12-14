//! UV region tables for Minecraft skin and cape/elytra atlases.
//!
//! Rectangles are half-open (right/bottom exclusive) in physical pixel
//! coordinates. All tables are transcribed from
//! `.trellis/research/check-texture-rules.md`, which derives them from the
//! `ModelPart.Cube` six-face formula (`down`, `up`, `west`, `north`, `east`,
//! `south`) and the `bs-community/skinview3d` (MIT) model/UV layouts.

use super::{CheckKind, Rect};

const fn rect(x0: u32, y0: u32, x1: u32, y1: u32) -> Rect {
    Rect::new(x0, y0, x1, y1)
}

/// Six box faces in table order: down, up, west, north, east, south.
pub(crate) type Faces = [Rect; 6];

const fn faces(down: Rect, up: Rect, west: Rect, north: Rect, east: Rect, south: Rect) -> Faces {
    [down, up, west, north, east, south]
}

/// One body-part box: a name plus its six UV face rectangles.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct BoxFaces {
    pub name: &'static str,
    pub faces: Faces,
}

/// Classic 64x64 base layer (six boxes).
pub(crate) const CLASSIC_BASE: [BoxFaces; 6] = [
    BoxFaces {
        name: "head",
        faces: faces(
            rect(8, 0, 16, 8),
            rect(16, 0, 24, 8),
            rect(0, 8, 8, 16),
            rect(8, 8, 16, 16),
            rect(16, 8, 24, 16),
            rect(24, 8, 32, 16),
        ),
    },
    BoxFaces {
        name: "torso",
        faces: faces(
            rect(20, 16, 28, 20),
            rect(28, 16, 36, 20),
            rect(16, 20, 20, 32),
            rect(20, 20, 28, 32),
            rect(28, 20, 32, 32),
            rect(32, 20, 40, 32),
        ),
    },
    BoxFaces {
        name: "right_arm",
        faces: faces(
            rect(44, 16, 48, 20),
            rect(48, 16, 52, 20),
            rect(40, 20, 44, 32),
            rect(44, 20, 48, 32),
            rect(48, 20, 52, 32),
            rect(52, 20, 56, 32),
        ),
    },
    BoxFaces {
        name: "right_leg",
        faces: faces(
            rect(4, 16, 8, 20),
            rect(8, 16, 12, 20),
            rect(0, 20, 4, 32),
            rect(4, 20, 8, 32),
            rect(8, 20, 12, 32),
            rect(12, 20, 16, 32),
        ),
    },
    BoxFaces {
        name: "left_arm",
        faces: faces(
            rect(36, 48, 40, 52),
            rect(40, 48, 44, 52),
            rect(32, 52, 36, 64),
            rect(36, 52, 40, 64),
            rect(40, 52, 44, 64),
            rect(44, 52, 48, 64),
        ),
    },
    BoxFaces {
        name: "left_leg",
        faces: faces(
            rect(20, 48, 24, 52),
            rect(24, 48, 28, 52),
            rect(16, 52, 20, 64),
            rect(20, 52, 24, 64),
            rect(24, 52, 28, 64),
            rect(28, 52, 32, 64),
        ),
    },
];

/// Classic 64x64 overlay layer (six boxes).
pub(crate) const CLASSIC_OVERLAY: [BoxFaces; 6] = [
    BoxFaces {
        name: "hat",
        faces: faces(
            rect(40, 0, 48, 8),
            rect(48, 0, 56, 8),
            rect(32, 8, 40, 16),
            rect(40, 8, 48, 16),
            rect(48, 8, 56, 16),
            rect(56, 8, 64, 16),
        ),
    },
    BoxFaces {
        name: "torso",
        faces: faces(
            rect(20, 32, 28, 36),
            rect(28, 32, 36, 36),
            rect(16, 36, 20, 48),
            rect(20, 36, 28, 48),
            rect(28, 36, 32, 48),
            rect(32, 36, 40, 48),
        ),
    },
    BoxFaces {
        name: "right_arm",
        faces: faces(
            rect(44, 32, 48, 36),
            rect(48, 32, 52, 36),
            rect(40, 36, 44, 48),
            rect(44, 36, 48, 48),
            rect(48, 36, 52, 48),
            rect(52, 36, 56, 48),
        ),
    },
    BoxFaces {
        name: "right_leg",
        faces: faces(
            rect(4, 32, 8, 36),
            rect(8, 32, 12, 36),
            rect(0, 36, 4, 48),
            rect(4, 36, 8, 48),
            rect(8, 36, 12, 48),
            rect(12, 36, 16, 48),
        ),
    },
    BoxFaces {
        name: "left_arm",
        faces: faces(
            rect(52, 48, 56, 52),
            rect(56, 48, 60, 52),
            rect(48, 52, 52, 64),
            rect(52, 52, 56, 64),
            rect(56, 52, 60, 64),
            rect(60, 52, 64, 64),
        ),
    },
    BoxFaces {
        name: "left_leg",
        faces: faces(
            rect(4, 48, 8, 52),
            rect(8, 48, 12, 52),
            rect(0, 52, 4, 64),
            rect(4, 52, 8, 64),
            rect(8, 52, 12, 64),
            rect(12, 52, 16, 64),
        ),
    },
];

/// Slim base-layer right arm (w = 3, texOffs unchanged).
pub(crate) const SLIM_RIGHT_ARM: BoxFaces = BoxFaces {
    name: "right_arm",
    faces: faces(
        rect(44, 16, 47, 20),
        rect(47, 16, 50, 20),
        rect(40, 20, 44, 32),
        rect(44, 20, 47, 32),
        rect(47, 20, 51, 32),
        rect(51, 20, 54, 32),
    ),
};

/// Slim base-layer left arm (w = 3, texOffs unchanged).
pub(crate) const SLIM_LEFT_ARM: BoxFaces = BoxFaces {
    name: "left_arm",
    faces: faces(
        rect(36, 48, 39, 52),
        rect(39, 48, 42, 52),
        rect(32, 52, 36, 64),
        rect(36, 52, 39, 64),
        rect(39, 52, 43, 64),
        rect(43, 52, 46, 64),
    ),
};

/// Slim overlay right sleeve (w = 3, texOffs unchanged).
pub(crate) const SLIM_RIGHT_SLEEVE: BoxFaces = BoxFaces {
    name: "right_arm",
    faces: faces(
        rect(44, 32, 47, 36),
        rect(47, 32, 50, 36),
        rect(40, 36, 44, 48),
        rect(44, 36, 47, 48),
        rect(47, 36, 51, 48),
        rect(51, 36, 54, 48),
    ),
};

/// Slim overlay left sleeve (w = 3, texOffs unchanged).
pub(crate) const SLIM_LEFT_SLEEVE: BoxFaces = BoxFaces {
    name: "left_arm",
    faces: faces(
        rect(52, 48, 55, 52),
        rect(55, 48, 58, 52),
        rect(48, 52, 52, 64),
        rect(52, 52, 55, 64),
        rect(55, 52, 59, 64),
        rect(59, 52, 62, 64),
    ),
};

/// Legacy 64x32 base layer: classic base `head`, `torso`, `right_arm`,
/// `right_leg`; no overlay face set.
pub(crate) const LEGACY_BASE: [BoxFaces; 4] = [
    CLASSIC_BASE[0],
    CLASSIC_BASE[1],
    CLASSIC_BASE[2],
    CLASSIC_BASE[3],
];

/// Cape 64x32 six faces (`10x16x1` box, texOffs `(0,0)`, UV scale `(1, 0.5)`).
pub(crate) const CAPE_FACES: Faces = faces(
    rect(1, 0, 11, 1),
    rect(11, 0, 21, 1),
    rect(0, 1, 1, 17),
    rect(1, 1, 11, 17),
    rect(11, 1, 12, 17),
    rect(12, 1, 22, 17),
);

/// Elytra 64x32 six faces (+X, -X, top, bottom, +Z exterior, -Z interior).
pub(crate) const ELYTRA_FACES: Faces = faces(
    rect(34, 2, 36, 22),
    rect(22, 2, 24, 22),
    rect(24, 0, 34, 2),
    rect(34, 0, 44, 1),
    rect(36, 2, 46, 22),
    rect(24, 2, 34, 22),
);

/// `setNoAlpha` rectangles the MC client force-writes to alpha 255
/// (informational `mc.base_alpha_rewritten`).
pub(crate) const SET_NO_ALPHA: [Rect; 3] = [
    rect(0, 0, 32, 16),
    rect(0, 16, 64, 32),
    rect(16, 48, 48, 64),
];

/// Legacy transparency-hack region `(32,0)-(64,32)`; only excluded from the
/// unused-UV rule for 2:1 layouts.
pub(crate) const HACK_REGION: Rect = rect(32, 0, 64, 32);

/// Skin atlas layout selected by the dimensions gate.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Layout {
    /// Square double-layer (64x64 base).
    Square,
    /// 2:1 single-layer (64x32 base).
    Legacy,
}

/// Layout and HD scale resolved from image dimensions.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Dims {
    pub layout: Layout,
    pub scale: u32,
}

/// Validate dimensions against the kind's accepted layouts and return the
/// resolved layout + HD scale; `None` when no layout matches.
pub(crate) fn classify_dims(kind: CheckKind, width: u32, height: u32) -> Option<Dims> {
    if width < 64 || height < 32 {
        return None;
    }
    match kind {
        CheckKind::Cape => {
            // 64x32 or an integer HD multiple of it.
            let width_scale = width / 64;
            let height_scale = height / 32;
            (width.is_multiple_of(64) && height.is_multiple_of(32) && width_scale == height_scale)
                .then_some(Dims {
                    layout: Layout::Legacy,
                    scale: width_scale,
                })
        }
        CheckKind::Classic => {
            if width == height {
                width.is_multiple_of(64).then_some(Dims {
                    layout: Layout::Square,
                    scale: width / 64,
                })
            } else if width == height * 2 {
                let width_scale = width / 64;
                let height_scale = height / 32;
                (width.is_multiple_of(64)
                    && height.is_multiple_of(32)
                    && width_scale == height_scale)
                    .then_some(Dims {
                        layout: Layout::Legacy,
                        scale: width_scale,
                    })
            } else {
                None
            }
        }
        CheckKind::Slim => {
            // Square double-layer only; legacy 2:1 is a spec violation for slim.
            (width == height && width.is_multiple_of(64)).then_some(Dims {
                layout: Layout::Square,
                scale: width / 64,
            })
        }
    }
}

/// Scaled region sets for one atlas.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Atlas {
    Skin {
        base: Vec<BoxFaces>,
        overlay: Vec<BoxFaces>,
    },
    Cape {
        cape: [Rect; 6],
        elytra: [Rect; 6],
    },
}

fn scaled_box(box_faces: &BoxFaces, scale: u32) -> BoxFaces {
    BoxFaces {
        name: box_faces.name,
        faces: box_faces.faces.map(|face| face.scaled(scale)),
    }
}

/// Build the region table for `kind` at the resolved layout and HD scale.
pub(crate) fn build_atlas(kind: CheckKind, dims: Dims) -> Atlas {
    let scale = dims.scale;
    match kind {
        CheckKind::Cape => Atlas::Cape {
            cape: CAPE_FACES.map(|face| face.scaled(scale)),
            elytra: ELYTRA_FACES.map(|face| face.scaled(scale)),
        },
        CheckKind::Classic | CheckKind::Slim => match dims.layout {
            Layout::Legacy => Atlas::Skin {
                base: LEGACY_BASE.iter().map(|b| scaled_box(b, scale)).collect(),
                overlay: Vec::new(),
            },
            Layout::Square => {
                let base = CLASSIC_BASE.iter().map(|b| scaled_box(b, scale)).collect();
                let overlay = CLASSIC_OVERLAY
                    .iter()
                    .map(|b| scaled_box(b, scale))
                    .collect();
                match kind {
                    CheckKind::Classic => Atlas::Skin { base, overlay },
                    CheckKind::Slim => Atlas::Skin {
                        base: with_slim_arms(
                            base,
                            &scaled_box(&SLIM_RIGHT_ARM, scale),
                            &scaled_box(&SLIM_LEFT_ARM, scale),
                        ),
                        overlay: with_slim_arms(
                            overlay,
                            &scaled_box(&SLIM_RIGHT_SLEEVE, scale),
                            &scaled_box(&SLIM_LEFT_SLEEVE, scale),
                        ),
                    },
                    CheckKind::Cape => unreachable!(),
                }
            }
        },
    }
}

fn with_slim_arms(
    boxes: Vec<BoxFaces>,
    right_arm: &BoxFaces,
    left_arm: &BoxFaces,
) -> Vec<BoxFaces> {
    boxes
        .into_iter()
        .map(|b| match b.name {
            "right_arm" => *right_arm,
            "left_arm" => *left_arm,
            _ => b,
        })
        .collect()
}

/// Auxiliary regions scaled to the image and clamped to its bounds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct AuxRegions {
    pub set_no_alpha: Vec<Rect>,
    pub hack: Rect,
}

pub(crate) fn build_aux(scale: u32, width: u32, height: u32) -> AuxRegions {
    AuxRegions {
        set_no_alpha: SET_NO_ALPHA
            .iter()
            .map(|rect| rect.scaled(scale).clamped_to(width, height))
            .filter(|rect| !rect.is_empty())
            .collect(),
        hack: HACK_REGION.scaled(scale).clamped_to(width, height),
    }
}

/// Boolean mask marking pixels that are sampled by faces; when
/// `exclude_hack` is `Some`, its rectangle is additionally marked so the
/// unused-UV rule skips it (2:1 layouts only).
pub(crate) fn sampled_mask(
    atlas: &Atlas,
    width: u32,
    height: u32,
    exclude_hack: Option<Rect>,
) -> Vec<bool> {
    let mut mask = vec![false; width as usize * height as usize];
    let mut mark = |rect: &Rect| {
        for y in rect.y0..rect.y1.min(height) {
            for x in rect.x0..rect.x1.min(width) {
                mask[(y * width + x) as usize] = true;
            }
        }
    };
    if let Atlas::Skin { base, overlay } = atlas {
        for box_faces in base.iter().chain(overlay) {
            for face in &box_faces.faces {
                mark(face);
            }
        }
    }
    if let Some(hack) = exclude_hack {
        if !hack.is_empty() {
            mark(&hack);
        }
    }
    mask
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn head_faces_match_the_rule_set_table() {
        let head = &CLASSIC_BASE[0].faces;
        assert_eq!(head[0], rect(8, 0, 16, 8));
        assert_eq!(head[1], rect(16, 0, 24, 8));
        assert_eq!(head[2], rect(0, 8, 8, 16));
        assert_eq!(head[3], rect(8, 8, 16, 16));
        assert_eq!(head[4], rect(16, 8, 24, 16));
        assert_eq!(head[5], rect(24, 8, 32, 16));
    }

    #[test]
    fn cape_and_elytra_faces_match_the_rule_set_table() {
        assert_eq!(
            CAPE_FACES,
            faces(
                rect(1, 0, 11, 1),
                rect(11, 0, 21, 1),
                rect(0, 1, 1, 17),
                rect(1, 1, 11, 17),
                rect(11, 1, 12, 17),
                rect(12, 1, 22, 17),
            )
        );
        assert_eq!(
            ELYTRA_FACES,
            faces(
                rect(34, 2, 36, 22),
                rect(22, 2, 24, 22),
                rect(24, 0, 34, 2),
                rect(34, 0, 44, 1),
                rect(36, 2, 46, 22),
                rect(24, 2, 34, 22),
            )
        );
    }

    #[test]
    fn slim_arm_boxes_are_three_pixels_wide() {
        let atlas = build_atlas(
            CheckKind::Slim,
            Dims {
                layout: Layout::Square,
                scale: 1,
            },
        );
        let Atlas::Skin { base, overlay } = atlas else {
            panic!("slim square atlas expected");
        };
        let right_arm = base.iter().find(|b| b.name == "right_arm").unwrap();
        let left_arm = base.iter().find(|b| b.name == "left_arm").unwrap();
        let right_sleeve = overlay.iter().find(|b| b.name == "right_arm").unwrap();
        let left_sleeve = overlay.iter().find(|b| b.name == "left_arm").unwrap();
        for box_faces in [right_arm, left_arm, right_sleeve, left_sleeve] {
            // down/up/north/south faces are w=3 wide; west/east are d=4 wide.
            for (index, face) in box_faces.faces.iter().enumerate() {
                let expected = if matches!(index, 2 | 4) { 4 } else { 3 };
                assert_eq!(face.x1 - face.x0, expected, "{box_faces:?} face {face:?}");
            }
        }
    }

    #[test]
    fn classify_dims_accepts_valid_layouts() {
        assert_eq!(
            classify_dims(CheckKind::Classic, 64, 64),
            Some(Dims {
                layout: Layout::Square,
                scale: 1
            })
        );
        assert_eq!(
            classify_dims(CheckKind::Classic, 64, 32),
            Some(Dims {
                layout: Layout::Legacy,
                scale: 1
            })
        );
        assert_eq!(
            classify_dims(CheckKind::Classic, 128, 128),
            Some(Dims {
                layout: Layout::Square,
                scale: 2
            })
        );
        assert_eq!(
            classify_dims(CheckKind::Classic, 128, 64),
            Some(Dims {
                layout: Layout::Legacy,
                scale: 2
            })
        );
        assert_eq!(
            classify_dims(CheckKind::Slim, 64, 64),
            Some(Dims {
                layout: Layout::Square,
                scale: 1
            })
        );
        assert_eq!(
            classify_dims(CheckKind::Slim, 128, 128),
            Some(Dims {
                layout: Layout::Square,
                scale: 2
            })
        );
        assert_eq!(
            classify_dims(CheckKind::Cape, 64, 32),
            Some(Dims {
                layout: Layout::Legacy,
                scale: 1
            })
        );
        assert_eq!(
            classify_dims(CheckKind::Cape, 128, 64),
            Some(Dims {
                layout: Layout::Legacy,
                scale: 2
            })
        );
    }

    #[test]
    fn classify_dims_rejects_invalid_layouts() {
        assert_eq!(classify_dims(CheckKind::Slim, 64, 32), None);
        assert_eq!(classify_dims(CheckKind::Slim, 128, 64), None);
        assert_eq!(classify_dims(CheckKind::Classic, 64, 48), None);
        assert_eq!(classify_dims(CheckKind::Classic, 96, 96), None);
        assert_eq!(classify_dims(CheckKind::Classic, 100, 50), None);
        assert_eq!(classify_dims(CheckKind::Cape, 64, 64), None);
        assert_eq!(classify_dims(CheckKind::Cape, 128, 128), None);
        assert_eq!(classify_dims(CheckKind::Cape, 32, 16), None);
        assert_eq!(classify_dims(CheckKind::Classic, 32, 32), None);
    }

    #[test]
    fn hd_scaling_multiplies_all_rects() {
        let atlas = build_atlas(
            CheckKind::Classic,
            Dims {
                layout: Layout::Square,
                scale: 2,
            },
        );
        let Atlas::Skin { base, .. } = atlas else {
            panic!("skin atlas expected");
        };
        assert_eq!(base[0].faces[0], rect(16, 0, 32, 16));
        assert_eq!(base[0].faces[2], rect(0, 16, 16, 32));

        let cape = build_atlas(
            CheckKind::Cape,
            Dims {
                layout: Layout::Legacy,
                scale: 2,
            },
        );
        let Atlas::Cape { cape, elytra } = cape else {
            panic!("cape atlas expected");
        };
        assert_eq!(cape[0], rect(2, 0, 22, 2));
        assert_eq!(elytra[0], rect(68, 4, 72, 44));
    }

    #[test]
    fn aux_set_no_alpha_is_clamped_for_legacy_images() {
        let aux = build_aux(1, 64, 32);
        assert_eq!(
            aux.set_no_alpha,
            vec![rect(0, 0, 32, 16), rect(0, 16, 64, 32)]
        );
        assert_eq!(aux.hack, rect(32, 0, 64, 32));

        let aux = build_aux(1, 64, 64);
        assert_eq!(
            aux.set_no_alpha,
            vec![
                rect(0, 0, 32, 16),
                rect(0, 16, 64, 32),
                rect(16, 48, 48, 64)
            ]
        );
    }

    #[test]
    fn sampled_mask_excludes_the_hack_region_only_when_requested() {
        let atlas = build_atlas(
            CheckKind::Classic,
            Dims {
                layout: Layout::Legacy,
                scale: 1,
            },
        );
        let with_hack = sampled_mask(&atlas, 64, 32, Some(HACK_REGION));
        let without_hack = sampled_mask(&atlas, 64, 32, None);
        // (32,0) sits in the hack region but outside all legacy base faces.
        let index = 32usize; // y * width + x = 0 * 64 + 32
        assert!(with_hack[index]);
        assert!(!without_hack[index]);
    }
}
