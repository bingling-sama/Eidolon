//! Shared fixtures for server tests.

use image::{DynamicImage, ImageFormat};

/// Requested definition and expected single-view width and height, including the 3.5 cap.
pub const SKINRENDERMC_DIMENSIONS: &[(f32, u32, u32)] = &[
    (0.8, 280, 536),
    (2.0, 700, 1340),
    (3.2, 1120, 2144),
    (3.5, 1225, 2345),
    (10.0, 1225, 2345),
];

/// Encode an image as PNG bytes for tests.
pub fn encode_png(img: &DynamicImage) -> Vec<u8> {
    let mut buf = Vec::new();
    img.write_to(&mut std::io::Cursor::new(&mut buf), ImageFormat::Png)
        .expect("failed to encode PNG fixture");
    buf
}

/// Wrap PNG bytes in a minimal ICO container: ICONDIR (6 bytes) +
/// ICONDIRENTRY (16 bytes) + the embedded PNG at offset 22. The `image` ICO
/// decoder accepts it and ignores external allocation limits, so it must be
/// rejected up front.
pub fn wrap_ico(png: &[u8]) -> Vec<u8> {
    let mut ico = Vec::with_capacity(6 + 16 + png.len());
    ico.extend_from_slice(&[0x00, 0x00, 0x01, 0x00, 0x01, 0x00]); // reserved, type=icon, count=1
    ico.push(64); // width
    ico.push(64); // height
    ico.push(0); // color count
    ico.push(0); // reserved
    ico.extend_from_slice(&1u16.to_le_bytes()); // planes
    ico.extend_from_slice(&32u16.to_le_bytes()); // bit count
    ico.extend_from_slice(&(png.len() as u32).to_le_bytes()); // bytes in resource
    ico.extend_from_slice(&22u32.to_le_bytes()); // image offset
    ico.extend_from_slice(png);
    ico
}
