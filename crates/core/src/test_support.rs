//! Path resolution for the repository assets used by tests.
//!
//! `cargo test` runs the test binary with the *crate* directory as its working directory, so
//! relative paths like `resources/skin.png` do not resolve. Resolve them against the manifest
//! directory instead, which works for any working directory.

use std::path::PathBuf;

use image::{DynamicImage, ImageFormat};

/// Path to a file inside the repository's `resources/` directory.
pub(crate) fn resource(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("resources")
        .join(name)
}

/// Same as [`resource`], for APIs that take `&str`.
pub(crate) fn resource_str(name: &str) -> String {
    resource(name).to_string_lossy().into_owned()
}

/// Encode an image as PNG bytes for tests.
pub(crate) fn encode_png(img: &DynamicImage) -> Vec<u8> {
    let mut buf = Vec::new();
    img.write_to(&mut std::io::Cursor::new(&mut buf), ImageFormat::Png)
        .expect("failed to encode PNG fixture");
    buf
}

/// Wrap PNG bytes in a minimal ICO container: ICONDIR (6 bytes) +
/// ICONDIRENTRY (16 bytes) + the embedded PNG at offset 22. The `image` ICO
/// decoder accepts it and ignores external allocation limits, so it must be
/// rejected up front.
pub(crate) fn wrap_ico(png: &[u8]) -> Vec<u8> {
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
