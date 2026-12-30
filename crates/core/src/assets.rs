//! CPU-side asset representations for skins and back equipment (capes/elytra).
//!
//! Separates file I/O, image decoding, validation, and layout transformations
//! from GPU resource allocation.

use crate::error::EidolonError;
use image::{imageops, DynamicImage, GenericImageView, ImageBuffer, ImageFormat, Rgba, RgbaImage};
use std::io::Cursor;
#[cfg(not(target_arch = "wasm32"))]
use std::path::Path;

// 64×32 right leg: source rects on the upper half (OFIB face order) in pixel coords (x0, y0, x1, y1).
const RIGHT_LEG_OUTSIDE_RANGE: (u32, u32, u32, u32) = (0, 20, 4, 32);
const RIGHT_LEG_TOP_FRONT_RANGE: (u32, u32, u32, u32) = (4, 16, 8, 32);
const RIGHT_LEG_BUTTOM_RANGE: (u32, u32, u32, u32) = (8, 16, 12, 20);
const RIGHT_LEG_INSIDE_RANGE: (u32, u32, u32, u32) = (8, 20, 12, 32);
const RIGHT_LEG_BACK_RANGE: (u32, u32, u32, u32) = (12, 20, 16, 32);

// 64×64 double-layer layout: left leg destination rects on the lower half (mirrored layout).
const LEFT_LEG_OUTSIDE_RANGE: (u32, u32, u32, u32) = (24, 52, 28, 64);
const LEFT_LEG_TOP_FRONT_RANGE: (u32, u32, u32, u32) = (20, 48, 24, 64);
const LEFT_LEG_BUTTOM_RANGE: (u32, u32, u32, u32) = (24, 48, 28, 52);
const LEFT_LEG_INSIDE_RANGE: (u32, u32, u32, u32) = (16, 52, 20, 64);
const LEFT_LEG_BACK_RANGE: (u32, u32, u32, u32) = (28, 52, 32, 64);

// Right arm source rects on the upper half.
const RIGHT_ARM_OUTSIDE_RANGE: (u32, u32, u32, u32) = (40, 20, 44, 32);
const RIGHT_ARM_TOP_RANGE: (u32, u32, u32, u32) = (44, 16, 48, 20);
const RIGHT_ARM_FRONT_RANGE: (u32, u32, u32, u32) = (44, 20, 48, 32);
const RIGHT_ARM_BUTTOM_RANGE: (u32, u32, u32, u32) = (48, 16, 52, 20);
const RIGHT_ARM_INSIDE_RANGE: (u32, u32, u32, u32) = (48, 20, 52, 32);
const RIGHT_ARM_BACK_RANGE: (u32, u32, u32, u32) = (52, 20, 56, 32);

// Left arm destination rects on the lower half.
const LEFT_ARM_INSIDE_RANGE: (u32, u32, u32, u32) = (32, 52, 36, 64);
const LEFT_ARM_TOP_RANGE: (u32, u32, u32, u32) = (36, 48, 40, 52);
const LEFT_ARM_FRONT_RANGE: (u32, u32, u32, u32) = (36, 52, 40, 64);
const LEFT_ARM_BUTTOM_RANGE: (u32, u32, u32, u32) = (40, 48, 44, 52);
const LEFT_ARM_OUTSIDE_RANGE: (u32, u32, u32, u32) = (40, 52, 44, 64);
const LEFT_ARM_BACK_RANGE: (u32, u32, u32, u32) = (44, 52, 48, 64);

// PNG magic bytes: the only accepted texture container. Any other container (ICO, CUR, JPEG,
// WebP, ...) is rejected before decoding.
pub(crate) const PNG_SIGNATURE: [u8; 8] = [0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A];
// ICO ICONDIR magic (little-endian). The `image` ICO decoder does not honor external
// allocation limits for embedded PNGs, so ICO containers are rejected outright.
pub(crate) const ICO_SIGNATURE: [u8; 4] = [0x00, 0x00, 0x01, 0x00];
// Maximum integer HD multiplier over the 64x64 (skin) / 64x32 (cape) base atlas.
pub(crate) const MAX_HD_SCALE: u32 = 16;
// Strict per-dimension ceiling for texture decoding (64 * MAX_HD_SCALE).
pub(crate) const MAX_TEXTURE_DIMENSION: u32 = 64 * MAX_HD_SCALE;
// Decode-time allocation budget. 1024x1024 RGBA is 4 MiB; this headroom covers
// intermediate decoder buffers without allowing amplification.
pub(crate) const MAX_DECODE_ALLOC: u64 = 16 * 1024 * 1024;
// Per-dimension ceiling for background images/panoramas. Much larger than the skin atlas
// ceiling (backgrounds are arbitrary photos), but far below the 8192px ceiling that lets a
// single image allocate ~256 MiB of RGBA in the embedding process: 4096x4096 is 64 MiB.
pub(crate) const MAX_BACKGROUND_DIMENSION: u32 = 4096;
// Decode-time allocation budget for backgrounds (2x the 4096x4096 RGBA worst case plus
// decoder intermediates). Bounds the synchronous allocation on the WASM/CLI load paths.
pub(crate) const MAX_BACKGROUND_ALLOC: u64 = 128 * 1024 * 1024;

fn scale_rect(rect: (u32, u32, u32, u32), hd_ratio: f32) -> (u32, u32, u32, u32) {
    (
        (rect.0 as f32 * hd_ratio) as u32,
        (rect.1 as f32 * hd_ratio) as u32,
        (rect.2 as f32 * hd_ratio) as u32,
        (rect.3 as f32 * hd_ratio) as u32,
    )
}

/// Expand a legacy single-layer skin (`width == 2 * height`) to a square double-layer atlas by
/// copying the top half and synthesizing mirrored left limbs in the bottom half.
pub fn single2double(img: &DynamicImage) -> Result<DynamicImage, EidolonError> {
    if img.width() != img.height() * 2 {
        return Err(EidolonError::conversion(
            "Input image is not a single-layer skin (width must be twice the height)",
        ));
    }

    let hd_ratio = img.width() as f32 / 64.0;
    let scale = |rect: (u32, u32, u32, u32)| scale_rect(rect, hd_ratio);

    let mut output_img = ImageBuffer::new(img.width(), img.width());

    for y in 0..img.height() {
        for x in 0..img.width() {
            let pixel = img.get_pixel(x, y);
            output_img.put_pixel(x, y, pixel);
        }
    }

    type Region = (u32, u32, u32, u32);
    type RegionPair = (Region, Region);

    const REGION_PAIRS: &[RegionPair] = &[
        // Right leg parts → left leg positions
        (RIGHT_LEG_OUTSIDE_RANGE, LEFT_LEG_OUTSIDE_RANGE),
        (RIGHT_LEG_TOP_FRONT_RANGE, LEFT_LEG_TOP_FRONT_RANGE),
        (RIGHT_LEG_BUTTOM_RANGE, LEFT_LEG_BUTTOM_RANGE),
        (RIGHT_LEG_INSIDE_RANGE, LEFT_LEG_INSIDE_RANGE),
        (RIGHT_LEG_BACK_RANGE, LEFT_LEG_BACK_RANGE),
        // Right arm parts → left arm positions
        (RIGHT_ARM_OUTSIDE_RANGE, LEFT_ARM_OUTSIDE_RANGE),
        (RIGHT_ARM_TOP_RANGE, LEFT_ARM_TOP_RANGE),
        (RIGHT_ARM_FRONT_RANGE, LEFT_ARM_FRONT_RANGE),
        (RIGHT_ARM_BUTTOM_RANGE, LEFT_ARM_BUTTOM_RANGE),
        (RIGHT_ARM_INSIDE_RANGE, LEFT_ARM_INSIDE_RANGE),
        (RIGHT_ARM_BACK_RANGE, LEFT_ARM_BACK_RANGE),
    ];

    for (src_rect, dst_rect) in REGION_PAIRS {
        let src = scale(*src_rect);
        let dst = scale(*dst_rect);
        let cropped = img
            .view(src.0, src.1, src.2 - src.0, src.3 - src.1)
            .to_image();
        let flipped = imageops::flip_horizontal(&cropped);
        imageops::overlay(&mut output_img, &flipped, dst.0 as i64, dst.1 as i64);
    }

    Ok(DynamicImage::ImageRgba8(output_img))
}

/// Validate skin atlas dimensions: width must be a multiple of 64, square or 2:1
/// (single layer), with an HD scale of at most `MAX_HD_SCALE` (<= 1024x1024).
fn validate_skin_dimensions(width: u32, height: u32) -> Result<(), EidolonError> {
    let valid_shape = width >= 64
        && width.is_multiple_of(64)
        && (width == height || width == height.saturating_mul(2));
    if !valid_shape {
        return Err(EidolonError::texture(format!(
            "skin must be 64x64 or 64x32 (or an integer HD multiple), got {width}x{height}"
        )));
    }
    let scale = width / 64;
    if scale > MAX_HD_SCALE {
        return Err(EidolonError::texture(format!(
            "skin dimensions {width}x{height} exceed the maximum supported HD scale of {MAX_HD_SCALE}x"
        )));
    }
    Ok(())
}

/// Decode texture bytes as a strict, bounded PNG.
///
/// Every check runs before any pixel buffer is allocated: ICO containers are rejected
/// by magic bytes (the `image` ICO decoder does not honor external allocation limits),
/// the IHDR dimensions are read with zero allocation and passed to `validate`, and the
/// decoder itself runs under strict per-dimension ceilings plus a decode allocation
/// budget (depth-in-defense; semantic limits and decoder limits share the same value).
fn decode_png_limited(
    bytes: &[u8],
    validate: impl Fn(u32, u32) -> Result<(), EidolonError>,
) -> Result<DynamicImage, EidolonError> {
    if bytes.starts_with(&ICO_SIGNATURE) {
        return Err(EidolonError::texture(
            "ICO containers are not accepted: textures must be standalone PNG images",
        ));
    }
    if bytes.len() < PNG_SIGNATURE.len() {
        return Err(EidolonError::texture(
            "texture data is too short to be a PNG image",
        ));
    }
    if !bytes.starts_with(&PNG_SIGNATURE) {
        return Err(EidolonError::texture("texture must be a PNG image"));
    }

    let (width, height) = image::ImageReader::with_format(Cursor::new(bytes), ImageFormat::Png)
        .into_dimensions()
        .map_err(|e| EidolonError::texture(format!("failed to read texture dimensions: {e}")))?;
    validate(width, height)?;

    let mut limits = image::Limits::default();
    limits.max_image_width = Some(MAX_TEXTURE_DIMENSION);
    limits.max_image_height = Some(MAX_TEXTURE_DIMENSION);
    limits.max_alloc = Some(MAX_DECODE_ALLOC);

    let mut reader = image::ImageReader::with_format(Cursor::new(bytes), ImageFormat::Png);
    reader.limits(limits);
    reader
        .decode()
        .map_err(|e| EidolonError::texture(format!("failed to decode texture: {e}")))
}

/// Decode skin bytes under the skin dimension contract (PNG-only, bounded HD scale).
pub fn decode_skin_image(bytes: &[u8]) -> Result<DynamicImage, EidolonError> {
    decode_png_limited(bytes, validate_skin_dimensions)
}

/// Validate that both texture dimensions fit under the decode ceiling.
///
/// Unlike [`validate_skin_dimensions`] this imposes no shape contract: diagnostic
/// entry points (`inspect_texture`, `check_bytes`) still need to classify or
/// report arbitrary images that fit within the ceiling.
fn validate_bounded_dimensions(width: u32, height: u32) -> Result<(), EidolonError> {
    if width > MAX_TEXTURE_DIMENSION || height > MAX_TEXTURE_DIMENSION {
        return Err(EidolonError::texture(format!(
            "texture dimensions {width}x{height} exceed the maximum supported dimension of {MAX_TEXTURE_DIMENSION}px"
        )));
    }
    Ok(())
}

/// Decode PNG bytes under the per-dimension ceiling only (no skin/cape shape
/// contract), for inspection and classification entry points.
pub(crate) fn decode_texture_bounded(bytes: &[u8]) -> Result<DynamicImage, EidolonError> {
    decode_png_limited(bytes, validate_bounded_dimensions)
}

/// Decode an arbitrary background image or panorama (PNG/JPEG/WebP/…) into raw RGBA.
///
/// No shape contract is imposed — backgrounds have no fixed aspect ratio. Decoding runs
/// under per-dimension and allocation ceilings to bound decompression bombs.
pub(crate) fn decode_background_image(bytes: &[u8]) -> Result<(Vec<u8>, u32, u32), EidolonError> {
    // The ICO decoder does not honor the reader allocation limits for embedded payloads
    // (the same reason the skin/cape paths reject ICO before decode).
    if bytes.starts_with(&ICO_SIGNATURE) {
        return Err(EidolonError::texture(
            "ICO containers are not accepted as background images",
        ));
    }

    let mut limits = image::Limits::default();
    limits.max_image_width = Some(MAX_BACKGROUND_DIMENSION);
    limits.max_image_height = Some(MAX_BACKGROUND_DIMENSION);
    limits.max_alloc = Some(MAX_BACKGROUND_ALLOC);

    let mut reader = image::ImageReader::new(Cursor::new(bytes));
    reader.limits(limits);
    let decoded = reader
        .with_guessed_format()
        .map_err(|e| {
            EidolonError::texture(format!("failed to detect background image format: {e}"))
        })?
        .decode()
        .map_err(|e| EidolonError::texture(format!("failed to decode background image: {e}")))?;

    let (width, height) = decoded.dimensions();
    // Belt-and-braces: some container decoders (e.g. ICO) do not honor the reader limits for
    // embedded payloads, so re-check the dimensions before allocating the RGBA buffer.
    if width > MAX_BACKGROUND_DIMENSION || height > MAX_BACKGROUND_DIMENSION {
        return Err(EidolonError::texture(format!(
            "background image dimensions {width}x{height} exceed the maximum of {MAX_BACKGROUND_DIMENSION}px"
        )));
    }

    Ok((decoded.to_rgba8().into_raw(), width, height))
}

/// Read a texture file with null-byte rejection and canonical path resolution.
///
/// Shared by every `from_file` loader (skin, cape atlas, background image): the null-byte
/// check and canonicalization belong together so each loader only supplies its noun.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn read_texture_file(
    path: impl AsRef<Path>,
    kind: &str,
) -> Result<Vec<u8>, EidolonError> {
    let path = path.as_ref();
    let path_str = path.to_str().unwrap_or_default();
    if path_str.contains('\0') {
        return Err(EidolonError::invalid_path(format!(
            "{kind} path contains null bytes"
        )));
    }
    let canonical = path.canonicalize().map_err(|e| {
        EidolonError::invalid_path(format!("failed to resolve '{}': {}", path.display(), e))
    })?;
    std::fs::read(&canonical).map_err(EidolonError::from)
}

/// CPU-side validated skin image data ready for GPU upload.
#[derive(Clone, Debug, PartialEq)]
pub struct RawSkin {
    pub(crate) image: RgbaImage,
}

impl RawSkin {
    /// Create a RawSkin from an RGBA image buffer.
    ///
    /// If the image is single-layer (width == 2 * height), it is automatically
    /// converted to double-layer (square).
    pub fn from_image(image: &DynamicImage) -> Result<Self, EidolonError> {
        let (width, height) = image.dimensions();
        validate_skin_dimensions(width, height)?;
        let converted = if width == height * 2 {
            single2double(image)?
        } else {
            image.clone()
        };
        Ok(Self {
            image: converted.to_rgba8(),
        })
    }

    /// Load and decode a skin from memory bytes.
    ///
    /// Only PNG input is accepted, dimensions are validated before any pixel
    /// allocation, and decoding runs under strict size and allocation limits.
    pub fn from_memory(bytes: &[u8]) -> Result<Self, EidolonError> {
        let img = decode_skin_image(bytes)?;
        Self::from_image(&img)
    }

    /// Load and decode a skin from a file path.
    ///
    /// The same PNG-only, pre-validated, bounded decode as [`RawSkin::from_memory`]
    /// is applied to the file contents.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn from_file(path: impl AsRef<Path>) -> Result<Self, EidolonError> {
        let bytes = read_texture_file(path, "skin")?;
        let img = decode_skin_image(&bytes)?;
        Self::from_image(&img)
    }

    /// Convert a single-layer skin image to a double-layer image.
    ///
    /// If the input image is single-layer (width == 2 * height), returns a new
    /// double-layer square image with mirrored left limbs.
    pub fn convert_single_to_double_layer(
        image: &DynamicImage,
    ) -> Result<DynamicImage, EidolonError> {
        single2double(image)
    }

    /// Convert a single-layer skin file on disk to a double-layer skin and write it to `output`.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn convert_file(
        input: impl AsRef<Path>,
        output: impl AsRef<Path>,
    ) -> Result<(), EidolonError> {
        let skin = Self::from_file(input)?;
        skin.save_to_file(output)
    }

    /// Save this skin as an image to disk.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn save_to_file(&self, path: impl AsRef<Path>) -> Result<(), EidolonError> {
        let path = path.as_ref();
        self.image.save(path).map_err(|e| {
            EidolonError::output(format!(
                "failed to save skin to '{}': {}",
                path.display(),
                e
            ))
        })
    }

    pub fn dimensions(&self) -> (u32, u32) {
        self.image.dimensions()
    }

    pub fn width(&self) -> u32 {
        self.image.width()
    }

    pub fn height(&self) -> u32 {
        self.image.height()
    }

    pub fn as_raw(&self) -> &[u8] {
        self.image.as_raw()
    }

    pub fn into_inner(self) -> ImageBuffer<Rgba<u8>, Vec<u8>> {
        self.image
    }
}

/// CPU-side validated back equipment atlas (cape / elytra) ready for GPU upload.
#[derive(Clone, Debug, PartialEq)]
pub struct RawBackEquipmentAtlas {
    pub(crate) image: RgbaImage,
}

impl RawBackEquipmentAtlas {
    /// Create a RawBackEquipmentAtlas from an image, validating that dimensions are 64x32 or an integer HD multiple.
    pub fn from_image(image: &DynamicImage) -> Result<Self, EidolonError> {
        let (width, height) = image.dimensions();
        validate_cape_atlas_dimensions(width, height)?;
        Ok(Self {
            image: image.to_rgba8(),
        })
    }

    /// Load and decode a cape atlas from memory bytes.
    ///
    /// Only PNG input is accepted, dimensions are validated before any pixel
    /// allocation, and decoding runs under strict size and allocation limits.
    pub fn from_memory(bytes: &[u8]) -> Result<Self, EidolonError> {
        let img = decode_png_limited(bytes, validate_cape_atlas_dimensions)?;
        Self::from_image(&img)
    }

    /// Load and decode a cape atlas from a file path.
    ///
    /// The same PNG-only, pre-validated, bounded decode as [`RawBackEquipmentAtlas::from_memory`]
    /// is applied to the file contents.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn from_file(path: impl AsRef<Path>) -> Result<Self, EidolonError> {
        let bytes = read_texture_file(path, "cape")?;
        let img = decode_png_limited(&bytes, validate_cape_atlas_dimensions)?;
        Self::from_image(&img)
    }

    pub fn dimensions(&self) -> (u32, u32) {
        self.image.dimensions()
    }

    pub fn width(&self) -> u32 {
        self.image.width()
    }

    pub fn height(&self) -> u32 {
        self.image.height()
    }

    pub fn as_raw(&self) -> &[u8] {
        self.image.as_raw()
    }

    pub fn into_inner(self) -> ImageBuffer<Rgba<u8>, Vec<u8>> {
        self.image
    }
}

pub(crate) fn validate_cape_atlas_dimensions(width: u32, height: u32) -> Result<(), EidolonError> {
    let width_scale = width / 64;
    let height_scale = height / 32;
    let is_integer_hd_atlas = width >= 64
        && height >= 32
        && width.is_multiple_of(64)
        && height.is_multiple_of(32)
        && width_scale == height_scale;
    if !is_integer_hd_atlas {
        return Err(EidolonError::texture(format!(
            "cape atlas must be 64x32 or an integer HD multiple, got {width}x{height}"
        )));
    }
    if width_scale > MAX_HD_SCALE {
        return Err(EidolonError::texture(format!(
            "cape atlas dimensions {width}x{height} exceed the maximum HD scale of {MAX_HD_SCALE}x ({}x{})",
            64 * MAX_HD_SCALE,
            32 * MAX_HD_SCALE
        )));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{encode_png, wrap_ico};

    #[test]
    fn background_decode_rejects_oversized_dimension() {
        // One pixel over the per-dimension ceiling must be rejected before any allocation.
        let png = encode_png(&DynamicImage::new_luma8(MAX_BACKGROUND_DIMENSION + 1, 1));
        let err = decode_background_image(&png).expect_err("4097px must be rejected");
        assert!(
            matches!(err, EidolonError::Texture(_)),
            "unexpected error: {err}"
        );

        // The largest allowed dimension still decodes.
        let max_png = encode_png(&DynamicImage::new_luma8(MAX_BACKGROUND_DIMENSION, 1));
        assert!(decode_background_image(&max_png).is_ok());
    }

    #[test]
    fn background_decode_rejects_ico_container() {
        let ico = wrap_ico(&encode_png(&DynamicImage::new_rgba8(64, 64)));
        let err = decode_background_image(&ico).expect_err("ICO must be rejected before decode");
        assert!(
            matches!(err, EidolonError::Texture(_)),
            "unexpected error: {err}"
        );
    }

    #[test]
    fn validate_skin_dimensions_matrix() {
        for &(w, h) in &[(64, 64), (64, 32), (128, 64), (1024, 1024), (1024, 512)] {
            assert!(
                validate_skin_dimensions(w, h).is_ok(),
                "{w}x{h} should be valid"
            );
        }
        for &(w, h) in &[
            (8, 8192),
            (1088, 1088),
            (100, 100),
            (64, 63),
            (0, 0),
            (2048, 1024),
        ] {
            assert!(
                validate_skin_dimensions(w, h).is_err(),
                "{w}x{h} should be invalid"
            );
        }
    }

    #[test]
    fn validate_cape_atlas_dimensions_matrix() {
        for &(w, h) in &[(64, 32), (128, 64), (1024, 512)] {
            assert!(
                validate_cape_atlas_dimensions(w, h).is_ok(),
                "{w}x{h} should be valid"
            );
        }
        for &(w, h) in &[(64, 64), (1088, 544), (64000, 32000)] {
            assert!(
                validate_cape_atlas_dimensions(w, h).is_err(),
                "{w}x{h} should be invalid"
            );
        }
    }

    #[test]
    fn from_memory_rejects_ico_container() {
        let png = encode_png(&DynamicImage::new_rgba8(64, 64));
        let ico = wrap_ico(&png);
        let err = RawSkin::from_memory(&ico).unwrap_err();
        assert!(err.to_string().contains("ICO"), "unexpected error: {err}");
        assert!(RawBackEquipmentAtlas::from_memory(&ico).is_err());
        // The embedded PNG itself is valid — the ICO container is the problem.
        assert!(RawSkin::from_memory(&png).is_ok());
    }

    #[test]
    fn from_memory_rejects_amplification_png() {
        let img = DynamicImage::new_luma8(8, 8192);
        let png = encode_png(&img);
        assert!(RawSkin::from_memory(&png).is_err());
        assert!(RawBackEquipmentAtlas::from_memory(&png).is_err());
    }

    #[test]
    fn from_memory_rejects_over_hd_scale() {
        // 17x HD skin (1088x1088) and cape (1088x544) pass the shape rules but
        // exceed the 16x ceiling.
        let skin_png = encode_png(&DynamicImage::new_rgba8(1088, 1088));
        assert!(RawSkin::from_memory(&skin_png).is_err());
        let cape_png = encode_png(&DynamicImage::new_rgba8(1088, 544));
        assert!(RawBackEquipmentAtlas::from_memory(&cape_png).is_err());
    }

    #[test]
    fn from_memory_accepts_standard_png() {
        let skin_png = encode_png(&DynamicImage::new_rgba8(64, 64));
        let skin = RawSkin::from_memory(&skin_png).expect("should accept 64x64 skin");
        assert_eq!(skin.dimensions(), (64, 64));

        let cape_png = encode_png(&DynamicImage::new_rgba8(128, 64));
        let cape =
            RawBackEquipmentAtlas::from_memory(&cape_png).expect("should accept 128x64 cape");
        assert_eq!(cape.dimensions(), (128, 64));
    }

    #[test]
    fn from_memory_rejects_non_png() {
        let mut buf = Vec::new();
        DynamicImage::new_rgb8(64, 64)
            .write_to(&mut Cursor::new(&mut buf), ImageFormat::Jpeg)
            .unwrap();
        let err = RawSkin::from_memory(&buf).unwrap_err();
        assert!(err.to_string().contains("PNG"), "unexpected error: {err}");
    }

    #[test]
    fn from_memory_rejects_truncated_input() {
        assert!(RawSkin::from_memory(&[]).is_err());
        assert!(RawSkin::from_memory(&[0x89, 0x50, 0x4E]).is_err());
        // A bare 4-byte ICO signature still gets the ICO-specific rejection.
        let err = RawSkin::from_memory(&ICO_SIGNATURE).unwrap_err();
        assert!(err.to_string().contains("ICO"), "unexpected error: {err}");
    }

    #[test]
    fn decode_texture_bounded_rejects_ico_and_amplification() {
        let ico = wrap_ico(&encode_png(&DynamicImage::new_rgba8(64, 64)));
        let err = decode_texture_bounded(&ico).unwrap_err();
        assert!(err.to_string().contains("ICO"), "unexpected error: {err}");

        let amp = encode_png(&DynamicImage::new_luma8(8, 8192));
        assert!(decode_texture_bounded(&amp).is_err());

        let non_png = {
            let mut buf = Vec::new();
            DynamicImage::new_rgb8(64, 64)
                .write_to(&mut Cursor::new(&mut buf), ImageFormat::Jpeg)
                .unwrap();
            buf
        };
        assert!(decode_texture_bounded(&non_png).is_err());
    }

    #[test]
    fn decode_texture_bounded_accepts_arbitrary_shapes_within_ceiling() {
        // No shape contract: arbitrary-but-bounded PNGs still decode.
        let small = encode_png(&DynamicImage::new_rgba8(32, 32));
        assert!(decode_texture_bounded(&small).is_ok());
        let at_ceiling = encode_png(&DynamicImage::new_rgba8(1024, 1024));
        assert!(decode_texture_bounded(&at_ceiling).is_ok());
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn from_file_applies_decode_limits() {
        let path = std::env::temp_dir().join(format!("eidolon-amp-{}.png", std::process::id()));
        std::fs::write(&path, encode_png(&DynamicImage::new_luma8(8, 8192)))
            .expect("write amplification fixture");
        let result = RawSkin::from_file(&path);
        let _ = std::fs::remove_file(&path);
        assert!(
            result.is_err(),
            "8x8192 file must be rejected before decode"
        );

        let path = std::env::temp_dir().join(format!("eidolon-ok-{}.png", std::process::id()));
        std::fs::write(&path, encode_png(&DynamicImage::new_rgba8(64, 64)))
            .expect("write standard fixture");
        let result = RawSkin::from_file(&path);
        let _ = std::fs::remove_file(&path);
        assert!(result.is_ok(), "64x64 file must load");
    }

    #[test]
    fn raw_skin_auto_converts_single_layer() {
        let img = DynamicImage::new_rgba8(64, 32);
        let skin = RawSkin::from_image(&img).expect("should convert single-layer");
        assert_eq!(skin.dimensions(), (64, 64));
    }

    #[test]
    fn raw_skin_preserves_double_layer() {
        let img = DynamicImage::new_rgba8(64, 64);
        let skin = RawSkin::from_image(&img).expect("should accept double-layer");
        assert_eq!(skin.dimensions(), (64, 64));
    }

    #[test]
    fn test_single2double_success_synthetic() {
        let img = DynamicImage::ImageRgba8(image::ImageBuffer::from_pixel(
            64,
            32,
            Rgba([255, 0, 0, 255]),
        ));
        let result = single2double(&img);
        assert!(result.is_ok());
        let out = result.unwrap();
        assert_eq!(out.width(), 64);
        assert_eq!(out.height(), 64);
    }

    #[test]
    fn test_single2double_invalid_aspect_ratio() {
        let img =
            DynamicImage::ImageRgba8(image::ImageBuffer::from_pixel(64, 31, Rgba([0, 0, 0, 255])));
        assert!(single2double(&img).is_err());

        let img2 =
            DynamicImage::ImageRgba8(image::ImageBuffer::from_pixel(64, 64, Rgba([0, 0, 0, 255])));
        assert!(single2double(&img2).is_err());
    }

    #[test]
    fn raw_cape_validates_dimensions() {
        let img = DynamicImage::new_rgba8(64, 32);
        assert!(RawBackEquipmentAtlas::from_image(&img).is_ok());

        let bad_img = DynamicImage::new_rgba8(64, 64);
        assert!(RawBackEquipmentAtlas::from_image(&bad_img).is_err());
    }
}
