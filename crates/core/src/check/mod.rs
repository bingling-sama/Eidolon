//! Tiered texture-specification validation for Minecraft skins and cape/elytra atlases.
//!
//! Implements the rule set finalized in `.trellis/research/check-texture-rules.md`:
//! judgments use only UV layout and alpha channel — RGB content is never read,
//! images are never rewritten, and legacy skins are checked as-is (no
//! `single2double` conversion).
//!
//! The semantic baseline is "was the asset authored per the Minecraft
//! specification", not "will the Minecraft client fall back to accepting it".

mod regions;
mod rules;

use crate::error::EidolonError;
use image::DynamicImage;
use std::fmt;
use std::str::FromStr;

/// Texture kind a check is run against.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(
    feature = "serde",
    derive(serde::Serialize, serde::Deserialize, schemars::JsonSchema)
)]
#[cfg_attr(feature = "serde", serde(rename_all = "kebab-case"))]
pub enum CheckKind {
    /// Classic (Steve, 4px arms) skin.
    Classic,
    /// Slim (Alex, 3px arms) skin.
    Slim,
    /// Cape / elytra atlas (same file layout and rule set for both).
    Cape,
}

impl CheckKind {
    /// Every texture kind, in a stable order.
    pub const ALL: &'static [Self] = &[Self::Classic, Self::Slim, Self::Cape];

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Classic => "classic",
            Self::Slim => "slim",
            Self::Cape => "cape",
        }
    }
}

impl fmt::Display for CheckKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// A string did not name a [`CheckKind`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct InvalidCheckKind;

impl fmt::Display for InvalidCheckKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("expected classic, slim, or cape")
    }
}

impl std::error::Error for InvalidCheckKind {}

impl FromStr for CheckKind {
    type Err = InvalidCheckKind;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        match value.to_ascii_lowercase().as_str() {
            "classic" => Ok(Self::Classic),
            "slim" => Ok(Self::Slim),
            "cape" => Ok(Self::Cape),
            _ => Err(InvalidCheckKind),
        }
    }
}

/// Finding severity, ordered `Error > Warn > Info`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
#[cfg_attr(
    feature = "serde",
    derive(serde::Serialize, serde::Deserialize, schemars::JsonSchema)
)]
#[cfg_attr(feature = "serde", serde(rename_all = "kebab-case"))]
pub enum Severity {
    Error,
    Warn,
    Info,
}

impl Severity {
    /// Every severity, ordered `Error > Warn > Info`.
    pub const ALL: &'static [Self] = &[Self::Error, Self::Warn, Self::Info];

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Error => "error",
            Self::Warn => "warn",
            Self::Info => "info",
        }
    }

    /// Numeric rank for filtering: `Error = 0`, `Warn = 1`, `Info = 2`.
    pub const fn rank(self) -> u8 {
        match self {
            Self::Error => 0,
            Self::Warn => 1,
            Self::Info => 2,
        }
    }
}

impl fmt::Display for Severity {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// A string did not name a [`Severity`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct InvalidSeverity;

impl fmt::Display for InvalidSeverity {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("expected error, warn, or info")
    }
}

impl std::error::Error for InvalidSeverity {}

impl FromStr for Severity {
    type Err = InvalidSeverity;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        match value.to_ascii_lowercase().as_str() {
            "error" => Ok(Self::Error),
            "warn" => Ok(Self::Warn),
            "info" => Ok(Self::Info),
            _ => Err(InvalidSeverity),
        }
    }
}

/// Half-open axis-aligned rectangle in physical pixel coordinates
/// (right and bottom edges are exclusive).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rect {
    pub x0: u32,
    pub y0: u32,
    pub x1: u32,
    pub y1: u32,
}

impl Rect {
    pub const fn new(x0: u32, y0: u32, x1: u32, y1: u32) -> Self {
        Self { x0, y0, x1, y1 }
    }

    pub const fn contains(self, x: u32, y: u32) -> bool {
        x >= self.x0 && x < self.x1 && y >= self.y0 && y < self.y1
    }

    pub const fn scaled(self, scale: u32) -> Self {
        Self {
            x0: self.x0 * scale,
            y0: self.y0 * scale,
            x1: self.x1 * scale,
            y1: self.y1 * scale,
        }
    }

    /// Intersection with the image bounds; empty when fully outside.
    pub fn clamped_to(self, width: u32, height: u32) -> Self {
        Self {
            x0: self.x0.min(width),
            y0: self.y0.min(height),
            x1: self.x1.min(width),
            y1: self.y1.min(height),
        }
    }

    pub fn is_empty(self) -> bool {
        self.x0 >= self.x1 || self.y0 >= self.y1
    }
}

/// First pixel matched by a finding, in physical coordinates with its alpha.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PixelRef {
    pub x: u32,
    pub y: u32,
    pub alpha: u8,
}

/// One rule violation or factual statement.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Finding {
    /// Rule ID (e.g. `skin.base_alpha_not_opaque`).
    pub id: String,
    pub severity: Severity,
    /// Which region set the rule scanned (e.g. `base`, `overlay`, `global`).
    pub region: String,
    /// Pixels matching the rule's criterion (semantics are per rule; see `message`).
    pub count: u64,
    /// First matching pixel, if any.
    pub first_pixel: Option<PixelRef>,
    /// Factual statement describing the finding.
    pub message: String,
}

/// Per-severity finding counts over the complete (post-`ignore`) judgment.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Summary {
    pub error: usize,
    pub warn: usize,
    pub info: usize,
}

/// Full validation report.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Report {
    pub kind: CheckKind,
    pub width: u32,
    pub height: u32,
    /// HD scale (`width / 64`); `0` when dimensions did not match any layout.
    pub scale: u32,
    /// Findings visible at the requested level; `summary` always counts everything.
    pub findings: Vec<Finding>,
    pub summary: Summary,
}

impl Report {
    /// True when the texture passes: no errors, and no warnings when `strict`.
    /// Info-level findings never affect the outcome.
    pub fn is_clean(&self, strict: bool) -> bool {
        self.summary.error == 0 && (!strict || self.summary.warn == 0)
    }

    /// Error-only gate reserved for render/preview pre-validation (#32).
    pub fn has_errors(&self) -> bool {
        self.summary.error > 0
    }
}

/// Scan options.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CheckOptions {
    /// Minimum severity included in [`Report::findings`]; the `summary` always
    /// reflects the full judgment regardless of this filter.
    pub min_level: Severity,
    /// Rule IDs excluded from scanning, judgment, and exit codes entirely.
    pub ignore: Vec<String>,
}

impl Default for CheckOptions {
    fn default() -> Self {
        Self {
            min_level: Severity::Info,
            ignore: Vec::new(),
        }
    }
}

impl CheckOptions {
    /// Show findings of the given level and above; `summary` stays complete.
    pub fn with_min_level(mut self, level: Severity) -> Self {
        self.min_level = level;
        self
    }

    /// Remove rules by ID from scanning and judgment.
    pub fn with_ignore(mut self, ids: impl IntoIterator<Item = impl Into<String>>) -> Self {
        self.ignore.extend(ids.into_iter().map(Into::into));
        self
    }
}

/// Validate already-decoded image data against `kind`.
///
/// No format gate is applied here (the caller has already decoded the image);
/// use [`check_bytes`] when the PNG-only gate matters.
pub fn check_image(image: &DynamicImage, kind: CheckKind, opts: &CheckOptions) -> Report {
    rules::scan(image, kind, None, opts)
}

/// Validate raw image bytes against `kind`, enforcing the PNG-only front gate
/// by file header (not by file extension).
///
/// Returns [`EidolonError`] when the bytes cannot be decoded at all (CLI exit
/// code 2); a decodable non-PNG yields a `texture.format` error finding
/// instead (exit code 1). Decoding runs under the same per-dimension ceiling
/// and allocation budget as the render paths, and ICO containers are rejected
/// outright (the `image` ICO decoder ignores external allocation limits).
pub fn check_bytes(
    bytes: &[u8],
    kind: CheckKind,
    opts: &CheckOptions,
) -> Result<Report, EidolonError> {
    let is_png = matches!(image::guess_format(bytes), Ok(image::ImageFormat::Png));
    let image = decode_bounded(bytes, is_png)?;
    Ok(rules::scan(&image, kind, Some(is_png), opts))
}

/// Decode `bytes` under the shared decode ceiling without a shape contract, so
/// invalid-but-bounded textures still reach the rule engine as findings.
fn decode_bounded(bytes: &[u8], is_png: bool) -> Result<DynamicImage, EidolonError> {
    if bytes.starts_with(&crate::assets::ICO_SIGNATURE) {
        return Err(EidolonError::texture(
            "ICO containers are not accepted: textures must be standalone images",
        ));
    }

    let make_reader = || -> Result<image::ImageReader<std::io::Cursor<&[u8]>>, EidolonError> {
        if is_png {
            Ok(image::ImageReader::with_format(
                std::io::Cursor::new(bytes),
                image::ImageFormat::Png,
            ))
        } else {
            image::ImageReader::new(std::io::Cursor::new(bytes))
                .with_guessed_format()
                .map_err(|e| EidolonError::texture(format!("failed to detect image format: {e}")))
        }
    };

    let (width, height) = make_reader()?
        .into_dimensions()
        .map_err(|e| EidolonError::texture(format!("failed to read texture dimensions: {e}")))?;
    let max = crate::assets::MAX_TEXTURE_DIMENSION;
    if width > max || height > max {
        return Err(EidolonError::texture(format!(
            "texture dimensions {width}x{height} exceed the maximum supported dimension of {max}px"
        )));
    }

    let mut limits = image::Limits::default();
    limits.max_image_width = Some(max);
    limits.max_image_height = Some(max);
    limits.max_alloc = Some(crate::assets::MAX_DECODE_ALLOC);

    let mut reader = make_reader()?;
    reader.limits(limits);
    reader
        .decode()
        .map_err(|e| EidolonError::texture(format!("failed to decode texture: {e}")))
}

#[cfg(test)]
mod tests {
    use super::regions::{build_atlas, Atlas, Dims, Layout};
    use super::*;
    use image::{ImageBuffer, Rgba, RgbaImage};

    fn blank(width: u32, height: u32) -> RgbaImage {
        ImageBuffer::new(width, height)
    }

    fn fill_rect(img: &mut RgbaImage, rect: Rect, alpha: u8) {
        for y in rect.y0..rect.y1 {
            for x in rect.x0..rect.x1 {
                img.put_pixel(x, y, Rgba([0, 0, 0, alpha]));
            }
        }
    }

    fn fill_faces(img: &mut RgbaImage, atlas: &Atlas, alpha: u8) {
        match atlas {
            Atlas::Skin { base, overlay } => {
                for box_faces in base.iter().chain(overlay) {
                    for face in &box_faces.faces {
                        fill_rect(img, *face, alpha);
                    }
                }
            }
            Atlas::Cape { cape, elytra } => {
                for face in cape.iter().chain(elytra) {
                    fill_rect(img, *face, alpha);
                }
            }
        }
    }

    fn report_for(img: &DynamicImage, kind: CheckKind, opts: &CheckOptions) -> Report {
        check_image(img, kind, opts)
    }

    fn finding<'a>(report: &'a Report, id: &str) -> &'a Finding {
        report
            .findings
            .iter()
            .find(|f| f.id == id)
            .unwrap_or_else(|| panic!("expected finding '{id}' in {report:?}"))
    }

    // ── Front gates ──

    #[test]
    fn non_png_bytes_produce_format_error() {
        let img = image::DynamicImage::new_rgb8(64, 64);
        let mut buf = std::io::Cursor::new(Vec::new());
        img.write_to(&mut buf, image::ImageFormat::Jpeg).unwrap();
        let report = check_bytes(
            &buf.into_inner(),
            CheckKind::Classic,
            &CheckOptions::default(),
        )
        .unwrap();
        let f = finding(&report, "texture.format");
        assert_eq!(f.severity, Severity::Error);
        assert_eq!(report.summary.error, 1);
        // Region matching is skipped after a failed gate: no region findings.
        assert_eq!(report.findings.len(), 1);
        assert!(!report.is_clean(false));
    }

    #[test]
    fn undecodable_bytes_return_error() {
        assert!(check_bytes(
            b"not an image",
            CheckKind::Classic,
            &CheckOptions::default()
        )
        .is_err());
    }

    #[test]
    fn ico_containers_and_oversized_bytes_return_error() {
        let opts = CheckOptions::default();

        let ico = crate::test_support::wrap_ico(&crate::test_support::encode_png(
            &image::DynamicImage::new_rgba8(64, 64),
        ));
        assert!(check_bytes(&ico, CheckKind::Classic, &opts).is_err());

        let oversized = crate::test_support::encode_png(&image::DynamicImage::new_luma8(8, 8192));
        assert!(check_bytes(&oversized, CheckKind::Classic, &opts).is_err());
    }

    #[test]
    fn non_png_bounded_decode_still_produces_format_error() {
        // A bounded non-PNG still decodes and yields the format finding.
        let img = image::DynamicImage::new_rgb8(64, 64);
        let mut buf = std::io::Cursor::new(Vec::new());
        img.write_to(&mut buf, image::ImageFormat::Jpeg).unwrap();
        let report = check_bytes(
            &buf.into_inner(),
            CheckKind::Classic,
            &CheckOptions::default(),
        )
        .unwrap();
        assert_eq!(finding(&report, "texture.format").severity, Severity::Error);
    }

    #[test]
    fn invalid_dimensions_produce_dimensions_error() {
        let opts = CheckOptions::default();
        let img = image::DynamicImage::ImageRgba8(blank(100, 50));
        let report = report_for(&img, CheckKind::Classic, &opts);
        assert_eq!(
            finding(&report, "texture.dimensions").severity,
            Severity::Error
        );
        assert_eq!(report.scale, 0);

        // slim rejects legacy 2:1 layouts.
        let img = image::DynamicImage::ImageRgba8(blank(64, 32));
        let report = report_for(&img, CheckKind::Slim, &opts);
        assert_eq!(
            finding(&report, "texture.dimensions").severity,
            Severity::Error
        );

        // cape only accepts 64x32 integer multiples.
        let img = image::DynamicImage::ImageRgba8(blank(64, 64));
        let report = report_for(&img, CheckKind::Cape, &opts);
        assert_eq!(
            finding(&report, "texture.dimensions").severity,
            Severity::Error
        );
    }

    #[test]
    fn ignoring_a_gate_removes_it_but_not_region_matching() {
        let opts = CheckOptions::default().with_ignore(["texture.dimensions"]);
        let img = image::DynamicImage::ImageRgba8(blank(64, 32));
        let report = report_for(&img, CheckKind::Slim, &opts);
        assert!(report.findings.iter().all(|f| f.id != "texture.dimensions"));
        assert_eq!(report.summary.error, 0);
        // No layout table exists for slim+64x32, so no region findings either.
        assert!(report.findings.is_empty());
        assert!(report.is_clean(false));
    }

    // ── Skin rules on synthetic images ──

    #[test]
    fn blank_square_skin_counts_base_and_set_no_alpha_pixels() {
        let opts = CheckOptions::default();
        let img = image::DynamicImage::ImageRgba8(blank(64, 64));
        let report = report_for(&img, CheckKind::Classic, &opts);

        let base = finding(&report, "skin.base_alpha_not_opaque");
        assert_eq!(base.severity, Severity::Error);
        assert_eq!(base.count, 1632); // six boxes, 2x4^2 + 2x8^2 face areas each

        let info = finding(&report, "mc.base_alpha_rewritten");
        assert_eq!(info.severity, Severity::Info);
        assert_eq!(info.count, 2048); // 512 + 1024 + 512

        assert!(report
            .findings
            .iter()
            .all(|f| f.id != "skin.overlay_fully_opaque"));
        assert!(report
            .findings
            .iter()
            .all(|f| f.id != "skin.unused_uv_nontransparent"));
        assert!(!report.is_clean(false));
    }

    #[test]
    fn blank_legacy_skin_counts_base_and_clamped_set_no_alpha() {
        let opts = CheckOptions::default();
        let img = image::DynamicImage::ImageRgba8(blank(64, 32));
        let report = report_for(&img, CheckKind::Classic, &opts);

        let base = finding(&report, "skin.base_alpha_not_opaque");
        assert_eq!(base.count, 1184); // head + torso + right_arm + right_leg

        let info = finding(&report, "mc.base_alpha_rewritten");
        assert_eq!(info.count, 1536); // 512 + 1024; third rect clamped away

        assert!(report
            .findings
            .iter()
            .all(|f| f.id != "skin.legacy_hat_hack"));
    }

    #[test]
    fn first_pixel_follows_scan_order() {
        let atlas = build_atlas(
            CheckKind::Classic,
            Dims {
                layout: Layout::Square,
                scale: 1,
            },
        );
        let mut img = blank(64, 64);
        fill_faces(&mut img, &atlas, 255);
        img.put_pixel(8, 0, Rgba([0, 0, 0, 200])); // head down, first face
        let report = report_for(
            &image::DynamicImage::ImageRgba8(img),
            CheckKind::Classic,
            &CheckOptions::default(),
        );
        let base = finding(&report, "skin.base_alpha_not_opaque");
        assert_eq!(base.count, 1);
        assert_eq!(
            base.first_pixel,
            Some(PixelRef {
                x: 8,
                y: 0,
                alpha: 200
            })
        );
    }

    #[test]
    fn fully_opaque_overlay_triggers_the_strict_warning() {
        let atlas = build_atlas(
            CheckKind::Classic,
            Dims {
                layout: Layout::Square,
                scale: 1,
            },
        );
        let mut img = blank(64, 64);
        fill_faces(&mut img, &atlas, 255);
        let report = report_for(
            &image::DynamicImage::ImageRgba8(img),
            CheckKind::Classic,
            &CheckOptions::default(),
        );

        assert!(report
            .findings
            .iter()
            .all(|f| f.id != "skin.base_alpha_not_opaque"));
        assert!(report
            .findings
            .iter()
            .all(|f| f.id != "skin.unused_uv_nontransparent"));
        let overlay = finding(&report, "skin.overlay_fully_opaque");
        assert_eq!(overlay.severity, Severity::Warn);
        assert_eq!(overlay.count, 1632); // hat 384 + torso 352 + four limbs 224 each
    }

    #[test]
    fn unused_uv_ignores_hack_region_for_legacy_but_not_square() {
        let opts = CheckOptions::default();
        // Legacy (64x32): (32,0) sits inside the hack region -> excluded.
        let mut legacy = blank(64, 32);
        fill_rect(&mut legacy, Rect::new(32, 0, 33, 1), 255);
        let report = report_for(
            &image::DynamicImage::ImageRgba8(legacy),
            CheckKind::Classic,
            &opts,
        );
        assert!(report
            .findings
            .iter()
            .all(|f| f.id != "skin.unused_uv_nontransparent"));

        // Square (64x64): the same coordinates are unused UV -> reported.
        let mut square = blank(64, 64);
        fill_rect(&mut square, Rect::new(0, 0, 1, 1), 255);
        let report = report_for(
            &image::DynamicImage::ImageRgba8(square),
            CheckKind::Classic,
            &opts,
        );
        let unused = finding(&report, "skin.unused_uv_nontransparent");
        assert_eq!(unused.count, 1);
        assert_eq!(
            unused.first_pixel,
            Some(PixelRef {
                x: 0,
                y: 0,
                alpha: 255
            })
        );
    }

    #[test]
    fn legacy_hat_hack_triggers_when_fully_opaque() {
        let opts = CheckOptions::default();
        let mut img = blank(64, 32);
        fill_rect(&mut img, Rect::new(32, 0, 64, 32), 200);
        let report = report_for(
            &image::DynamicImage::ImageRgba8(img),
            CheckKind::Classic,
            &opts,
        );
        let hack = finding(&report, "skin.legacy_hat_hack");
        assert_eq!(hack.severity, Severity::Warn);
        assert_eq!(hack.count, 1024); // 32x32 region
    }

    #[test]
    fn hd_scale_warns_and_promotes_base_alpha_statement() {
        let opts = CheckOptions::default();
        let img = image::DynamicImage::ImageRgba8(blank(128, 128));
        let report = report_for(&img, CheckKind::Classic, &opts);

        let hd = finding(&report, "texture.hd_scale");
        assert_eq!(hd.severity, Severity::Warn);
        assert_eq!(hd.count, 2);

        // Promoted to warn and hit-based: all pixels are non-opaque, so it fires.
        let base = finding(&report, "mc.base_alpha_rewritten");
        assert_eq!(base.severity, Severity::Warn);
        assert_eq!(base.count, 8192); // 2048 + 4096 + 2048 scaled rectangles
    }

    // ── Cape rules ──

    #[test]
    fn blank_cape_reports_empty_region_and_empty_elytra() {
        let opts = CheckOptions::default();
        let img = image::DynamicImage::ImageRgba8(blank(64, 32));
        let report = report_for(&img, CheckKind::Cape, &opts);

        let empty = finding(&report, "cape.region_empty");
        assert_eq!(empty.severity, Severity::Warn);
        assert_eq!(empty.count, 0);
        assert_eq!(empty.first_pixel, None);

        let elytra = finding(&report, "atlas.elytra_region_present");
        assert_eq!(elytra.severity, Severity::Info);
        assert_eq!(elytra.count, 0);

        assert_eq!(report.summary.error, 0);
        assert!(report.is_clean(false));
        assert!(!report.is_clean(true)); // cape.region_empty is a warning
    }

    #[test]
    fn cape_partial_alpha_counts_and_locates_the_first_pixel() {
        let opts = CheckOptions::default();
        let mut img = blank(64, 32);
        fill_rect(&mut img, Rect::new(19, 16, 20, 17), 6);
        let report = report_for(
            &image::DynamicImage::ImageRgba8(img),
            CheckKind::Cape,
            &opts,
        );
        let partial = finding(&report, "cape.partial_alpha");
        assert_eq!(partial.severity, Severity::Warn);
        assert_eq!(partial.count, 1);
        assert_eq!(
            partial.first_pixel,
            Some(PixelRef {
                x: 19,
                y: 16,
                alpha: 6
            })
        );
    }

    // ── Option semantics ──

    #[test]
    fn min_level_filters_findings_but_not_the_summary() {
        let img = image::DynamicImage::ImageRgba8(blank(64, 64));
        let report = report_for(&img, CheckKind::Classic, &CheckOptions::default());
        assert_eq!(report.summary.info, 1);

        let filtered = report_for(
            &img,
            CheckKind::Classic,
            &CheckOptions::default().with_min_level(Severity::Warn),
        );
        assert!(filtered
            .findings
            .iter()
            .all(|f| f.severity != Severity::Info));
        assert_eq!(filtered.summary.info, 1); // summary unaffected
    }

    #[test]
    fn ignore_removes_rules_from_judgment_and_summary() {
        let img = image::DynamicImage::ImageRgba8(blank(64, 64));
        let report = report_for(
            &img,
            CheckKind::Classic,
            &CheckOptions::default().with_ignore(["skin.base_alpha_not_opaque"]),
        );
        assert_eq!(report.summary.error, 0);
        assert!(report.is_clean(false));
    }

    // ── Acceptance matrix on the repository samples ──

    fn sample_report(name: &str, kind: CheckKind) -> Report {
        let bytes = std::fs::read(crate::test_support::resource(name)).unwrap();
        check_bytes(&bytes, kind, &CheckOptions::default()).unwrap()
    }

    #[test]
    fn acceptance_matrix_matches_the_spec() {
        // bingling_sama.png (classic): one info statement, clean.
        let r = sample_report("bingling_sama.png", CheckKind::Classic);
        assert_eq!(
            r.summary,
            Summary {
                error: 0,
                warn: 0,
                info: 1
            }
        );
        assert_eq!(finding(&r, "mc.base_alpha_rewritten").count, 416);
        assert_eq!(
            finding(&r, "mc.base_alpha_rewritten").severity,
            Severity::Info
        );
        assert!(r.is_clean(false));
        assert!(r.is_clean(true));

        // undefinedR2.png (classic, 64x64): one warn + one info.
        let r = sample_report("undefinedR2.png", CheckKind::Classic);
        assert_eq!(
            r.summary,
            Summary {
                error: 0,
                warn: 1,
                info: 1
            }
        );
        let unused = finding(&r, "skin.unused_uv_nontransparent");
        assert_eq!(unused.count, 256);
        assert_eq!(
            unused.first_pixel,
            Some(PixelRef {
                x: 56,
                y: 16,
                alpha: 255
            })
        );
        assert_eq!(finding(&r, "mc.base_alpha_rewritten").count, 288);
        assert!(r.is_clean(false));
        assert!(!r.is_clean(true));

        // SSSSSteven.png (classic, 64x32): one error + one warn + one info.
        let r = sample_report("SSSSSteven.png", CheckKind::Classic);
        assert_eq!(
            r.summary,
            Summary {
                error: 1,
                warn: 1,
                info: 1
            }
        );
        let base = finding(&r, "skin.base_alpha_not_opaque");
        assert_eq!(base.count, 3);
        assert_eq!(
            base.first_pixel,
            Some(PixelRef {
                x: 10,
                y: 17,
                alpha: 253
            })
        );
        assert_eq!(finding(&r, "skin.unused_uv_nontransparent").count, 1);
        assert_eq!(finding(&r, "mc.base_alpha_rewritten").count, 355);
        assert!(!r.is_clean(false));
        assert!(!r.is_clean(true));

        // Turtle_Cape.png (cape): one info statement, clean.
        let r = sample_report("Turtle_Cape.png", CheckKind::Cape);
        assert_eq!(
            r.summary,
            Summary {
                error: 0,
                warn: 0,
                info: 1
            }
        );
        let elytra = finding(&r, "atlas.elytra_region_present");
        assert_eq!(elytra.count, 205);
        assert_eq!(elytra.severity, Severity::Info);
        assert!(r.is_clean(false));
        assert!(r.is_clean(true));
    }
}
