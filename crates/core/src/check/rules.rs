//! Rule definitions and the scanning engine.
//!
//! Rule set summary (from `.trellis/research/check-texture-rules.md`):
//!
//! Front gates (all kinds; failing either skips region matching):
//! - `texture.format`     error  decoded format is not PNG (file header)
//! - `texture.dimensions` error  dimensions do not match the kind's layouts
//!
//! Skin rule set (`classic` / `slim`):
//! - `skin.base_alpha_not_opaque`    error  any base-face pixel alpha != 255
//! - `skin.overlay_fully_opaque`     warn   every overlay pixel alpha == 255 (strict)
//! - `skin.unused_uv_nontransparent` warn   any unsampled pixel alpha != 0
//!   (hack region excluded for 2:1 only)
//! - `skin.legacy_hat_hack`          warn   hack region fully alpha >= 128
//! - `mc.base_alpha_rewritten`       info   statement: pixels with alpha != 255
//!   inside setNoAlpha rects (warn + hit-based under HD)
//! - `texture.hd_scale`              warn   scale > 1
//!
//! Cape / elytra rule set (`cape`):
//! - `cape.partial_alpha`            warn   any cape/elytra pixel 0 < alpha < 255
//! - `cape.region_empty`             warn   cape faces entirely alpha == 0
//! - `atlas.elytra_region_present`   info   statement: non-transparent pixel count
//! - `texture.hd_scale`              warn   scale > 1
//!
//! info rules are declarative: when visible they always emit a statement
//! (with `count == 0` when nothing matched); `mc.base_alpha_rewritten` reverts
//! to hit-based when promoted to warn under HD.

use super::regions::{self, Atlas, Aux, Dims, Layout};
use super::{CheckKind, CheckOptions, Finding, PixelRef, Rect, Report, Severity, Summary};
use image::{DynamicImage, GenericImageView};

pub(crate) fn scan(
    image: &DynamicImage,
    kind: CheckKind,
    is_png: Option<bool>,
    opts: &CheckOptions,
) -> Report {
    let (width, height) = image.dimensions();
    let ignored = |id: &str| opts.ignore.iter().any(|i| i == id);

    let mut all: Vec<Finding> = Vec::new();

    // ── Front gates ──
    let format_ok = is_png.unwrap_or(true);
    if !format_ok && !ignored("texture.format") {
        all.push(Finding {
            id: "texture.format".to_owned(),
            severity: Severity::Error,
            region: "global".to_owned(),
            count: 0,
            first_pixel: None,
            message:
                "decoded image format is not PNG (detected from the file header, not the extension)"
                    .to_owned(),
        });
    }

    let dims = regions::classify_dims(kind, width, height);
    if dims.is_none() && !ignored("texture.dimensions") {
        all.push(Finding {
            id: "texture.dimensions".to_owned(),
            severity: Severity::Error,
            region: "global".to_owned(),
            count: 0,
            first_pixel: None,
            message: format!(
                "{width}x{height} does not match the {}-kind texture dimensions",
                kind.as_str()
            ),
        });
    }

    // Region matching only runs when both gates actually pass; ignoring a
    // gate removes its judgment but does not restore region matching (no
    // layout table exists without valid dimensions).
    if format_ok {
        if let Some(dims) = dims {
            let atlas = regions::build_atlas(kind, dims);
            let aux = regions::build_aux(dims.scale, width, height);
            match kind {
                CheckKind::Cape => check_cape(image, dims, &atlas, &mut all, &ignored),
                CheckKind::Classic | CheckKind::Slim => {
                    check_skin(image, dims, &atlas, &aux, &mut all, &ignored);
                }
            }
        }
    }

    // ── Summary over the complete (post-ignore) judgment ──
    let summary = Summary {
        error: all.iter().filter(|f| f.severity == Severity::Error).count(),
        warn: all.iter().filter(|f| f.severity == Severity::Warn).count(),
        info: all.iter().filter(|f| f.severity == Severity::Info).count(),
    };

    // ── Display filter: only levels at or above `min_level` ──
    let min_rank = opts.min_level.rank();
    let findings = all
        .into_iter()
        .filter(|f| f.severity.rank() <= min_rank)
        .collect();

    Report {
        kind,
        width,
        height,
        scale: dims.map(|d| d.scale).unwrap_or(0),
        findings,
        summary,
    }
}

/// Human-readable suffix describing the first matching pixel.
fn first_suffix(first: Option<PixelRef>) -> String {
    match first {
        Some(p) => format!(" (first at ({},{}) alpha={})", p.x, p.y, p.alpha),
        None => String::new(),
    }
}

/// Count pixels matching `pred` across `rects`; returns the count and the
/// first match in scan order (table order, row-major within each rect).
fn scan_rects<F>(image: &DynamicImage, rects: &[Rect], pred: F) -> (u64, Option<PixelRef>)
where
    F: Fn(u8) -> bool,
{
    let mut count = 0u64;
    let mut first = None;
    for rect in rects {
        for y in rect.y0..rect.y1.min(image.height()) {
            for x in rect.x0..rect.x1.min(image.width()) {
                let alpha = image.get_pixel(x, y)[3];
                if pred(alpha) {
                    count += 1;
                    if first.is_none() {
                        first = Some(PixelRef { x, y, alpha });
                    }
                }
            }
        }
    }
    (count, first)
}

/// Count non-sampled pixels (per `mask`) with non-zero alpha.
fn scan_unused(image: &DynamicImage, mask: &[bool]) -> (u64, Option<PixelRef>) {
    let (width, height) = image.dimensions();
    let mut count = 0u64;
    let mut first = None;
    for y in 0..height {
        for x in 0..width {
            if !mask[(y * width + x) as usize] {
                let alpha = image.get_pixel(x, y)[3];
                if alpha != 0 {
                    count += 1;
                    if first.is_none() {
                        first = Some(PixelRef { x, y, alpha });
                    }
                }
            }
        }
    }
    (count, first)
}

fn push(
    out: &mut Vec<Finding>,
    id: &str,
    severity: Severity,
    region: &str,
    count: u64,
    first: Option<PixelRef>,
    message: String,
) {
    out.push(Finding {
        id: id.to_owned(),
        severity,
        region: region.to_owned(),
        count,
        first_pixel: first,
        message,
    });
}

fn check_skin(
    image: &DynamicImage,
    dims: Dims,
    atlas: &Atlas,
    aux: &Aux,
    out: &mut Vec<Finding>,
    ignored: &impl Fn(&str) -> bool,
) {
    let Atlas::Skin { base, overlay } = atlas else {
        unreachable!("skin atlas expected for skin kinds");
    };
    let base_rects: Vec<Rect> = base.iter().flat_map(|b| b.faces).collect();
    let overlay_rects: Vec<Rect> = overlay.iter().flat_map(|b| b.faces).collect();
    let square = dims.layout == Layout::Square;

    // E skin.base_alpha_not_opaque
    if !ignored("skin.base_alpha_not_opaque") {
        let (count, first) = scan_rects(image, &base_rects, |a| a != 255);
        if count > 0 {
            push(
                out,
                "skin.base_alpha_not_opaque",
                Severity::Error,
                "base",
                count,
                first,
                format!(
                    "{count} pixel(s) in the base layer have alpha != 255{}",
                    first_suffix(first)
                ),
            );
        }
    }

    // W skin.overlay_fully_opaque (square layouts only)
    if square && !ignored("skin.overlay_fully_opaque") {
        let (non_opaque, _) = scan_rects(image, &overlay_rects, |a| a != 255);
        if non_opaque == 0 && !overlay_rects.is_empty() {
            let (area, first) = scan_rects(image, &overlay_rects, |_| true);
            push(
                out,
                "skin.overlay_fully_opaque",
                Severity::Warn,
                "overlay",
                area,
                first,
                "the entire overlay layer is fully opaque (alpha == 255 everywhere)".to_owned(),
            );
        }
    }

    // W skin.unused_uv_nontransparent
    if !ignored("skin.unused_uv_nontransparent") {
        // Hack region exclusion applies to 2:1 layouts only.
        let exclude = (!square).then_some(aux.hack);
        let mask = regions::sampled_mask(atlas, image.width(), image.height(), exclude);
        let (count, first) = scan_unused(image, &mask);
        if count > 0 {
            push(
                out,
                "skin.unused_uv_nontransparent",
                Severity::Warn,
                "unused_uv",
                count,
                first,
                format!(
                    "{count} pixel(s) outside the sampled UV faces{} have alpha != 0{}",
                    if square {
                        ""
                    } else {
                        " (legacy hat hack region excluded)"
                    },
                    first_suffix(first)
                ),
            );
        }
    }

    // W skin.legacy_hat_hack (2:1 layouts only)
    if !square && !ignored("skin.legacy_hat_hack") && !aux.hack.is_empty() {
        let (below_threshold, _) = scan_rects(image, &[aux.hack], |a| a < 128);
        if below_threshold == 0 {
            let (area, first) = scan_rects(image, &[aux.hack], |_| true);
            push(
                out,
                "skin.legacy_hat_hack",
                Severity::Warn,
                "hat_hack",
                area,
                first,
                "the legacy hat hack region is fully opaque (alpha >= 128); the client's doNotchTransparencyHack will clear it"
                    .to_owned(),
            );
        }
    }

    // I/W mc.base_alpha_rewritten (declarative; warn + hit-based under HD)
    if !ignored("mc.base_alpha_rewritten") {
        let hd = dims.scale > 1;
        let (count, first) = scan_rects(image, &aux.set_no_alpha, |a| a != 255);
        let severity = if hd { Severity::Warn } else { Severity::Info };
        if severity == Severity::Info || count > 0 {
            let message = if hd {
                format!(
                    "{count} pixel(s) in the setNoAlpha rectangles (converted to base scale) have alpha != 255{}",
                    first_suffix(first)
                )
            } else {
                format!(
                    "{count} pixel(s) in the setNoAlpha rectangles have alpha != 255{}",
                    first_suffix(first)
                )
            };
            push(
                out,
                "mc.base_alpha_rewritten",
                severity,
                "set_no_alpha",
                count,
                first,
                message,
            );
        }
    }

    // W texture.hd_scale
    if dims.scale > 1 && !ignored("texture.hd_scale") {
        push(
            out,
            "texture.hd_scale",
            Severity::Warn,
            "global",
            u64::from(dims.scale),
            None,
            format!(
                "HD texture at scale {}x (the MC client only loads 64x32/64x64 natively)",
                dims.scale
            ),
        );
    }
}

fn check_cape(
    image: &DynamicImage,
    dims: Dims,
    atlas: &Atlas,
    out: &mut Vec<Finding>,
    ignored: &impl Fn(&str) -> bool,
) {
    let Atlas::Cape { cape, elytra } = atlas else {
        unreachable!("cape atlas expected for cape kind");
    };
    let cape_rects: Vec<Rect> = cape.to_vec();
    let elytra_rects: Vec<Rect> = elytra.to_vec();
    let mut both = cape_rects.clone();
    both.extend_from_slice(&elytra_rects);

    // W cape.partial_alpha (cape + elytra faces)
    if !ignored("cape.partial_alpha") {
        let (count, first) = scan_rects(image, &both, |a| a > 0 && a < 255);
        if count > 0 {
            push(
                out,
                "cape.partial_alpha",
                Severity::Warn,
                "cape+elytra",
                count,
                first,
                format!(
                    "{count} pixel(s) have partial alpha (0 < alpha < 255){}",
                    first_suffix(first)
                ),
            );
        }
    }

    // W cape.region_empty (cape faces only)
    if !ignored("cape.region_empty") {
        let (non_transparent, _) = scan_rects(image, &cape_rects, |a| a != 0);
        if non_transparent == 0 {
            push(
                out,
                "cape.region_empty",
                Severity::Warn,
                "cape",
                0,
                None,
                "the cape region is entirely transparent".to_owned(),
            );
        }
    }

    // I atlas.elytra_region_present (declarative)
    if !ignored("atlas.elytra_region_present") {
        let (count, first) = scan_rects(image, &elytra_rects, |a| a != 0);
        let message = if count > 0 {
            format!(
                "elytra region contains {count} non-transparent pixel(s){}",
                first_suffix(first)
            )
        } else {
            "elytra region is empty (pure cape atlas)".to_owned()
        };
        push(
            out,
            "atlas.elytra_region_present",
            Severity::Info,
            "elytra",
            count,
            first,
            message,
        );
    }

    // W texture.hd_scale
    if dims.scale > 1 && !ignored("texture.hd_scale") {
        push(
            out,
            "texture.hd_scale",
            Severity::Warn,
            "global",
            u64::from(dims.scale),
            None,
            format!(
                "HD texture at scale {}x (the MC client only loads 64x32/64x64 natively)",
                dims.scale
            ),
        );
    }
}
