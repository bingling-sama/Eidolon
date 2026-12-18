//! Render each canonical view and compare against an inspectable RGBA PNG reference.
//! The pinned Lavapipe job also compares exact PNG bytes via insta.

#![cfg(not(target_arch = "wasm32"))]

mod common;

use common::resource_str;
use eidolon_core::camera::{Camera, ViewPreset};
use eidolon_core::character::{Character, SkinType};
use eidolon_core::renderer::Renderer;
use std::path::Path;

#[test]
fn render_six_camera_presets() {
    let renderer = Renderer::new().expect("create headless renderer");
    let body = renderer
        .load_body(&resource_str("bingling_sama.png"), SkinType::Classic)
        .expect("load asymmetric skin");
    let mut character = Character::from_body(body);
    let mut snapshots = Vec::new();
    for name in ["front", "back", "left", "right", "top", "isometric"] {
        let preset = name.parse::<ViewPreset>().unwrap();
        let mut camera = Camera::default();
        let offset = if preset == ViewPreset::Top { 8.0 } else { 0.0 };
        // Keep the model in frame, but test the vertical pole at a panned
        // coordinate where a rounded eye-target difference would be zero.
        camera.target = [offset, 1.0, offset];
        character.position = cgmath::Vector3::new(offset, 0.0, offset);
        camera.set_view_preset(preset);
        let actual = renderer
            .render(&character, &camera, 256, 256)
            .unwrap_or_else(|error| panic!("{name}: {error}"));
        assert!(
            actual.pixels().filter(|pixel| pixel[3] > 0).count() > 100,
            "{name}: blank render"
        );
        if std::env::var_os("EIDOLON_EXACT_PRESETS").is_some() {
            let mut png = std::io::Cursor::new(Vec::new());
            actual.write_to(&mut png, image::ImageFormat::Png).unwrap();
            let bytes = png.into_inner();
            if let Some(dir) = std::env::var_os("EIDOLON_PRESET_OUTPUT") {
                std::fs::create_dir_all(&dir).unwrap();
                std::fs::write(Path::new(&dir).join(format!("{name}.snap.png")), &bytes).unwrap();
            }
            snapshots.push((name, bytes));
        } else {
            assert!(
                matches_reference(&actual, &reference(name)),
                "{name}: preset differs"
            );
        }
    }
    // Finish generating every candidate before the first assertion can fail.
    insta::with_settings!({
        snapshot_path => "snapshots/camera_presets",
        prepend_module_to_snapshot => false
    }, {
        for (name, bytes) in snapshots {
            insta::assert_binary_snapshot!(&format!("{name}.png"), bytes);
        }
    });
}

fn reference(name: &str) -> image::RgbaImage {
    image::open(
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/snapshots/camera_presets")
            .join(format!("{name}.snap.png")),
    )
    .expect("load golden camera preset")
    .into_rgba8()
}

fn matches_reference(actual: &image::RgbaImage, golden: &image::RgbaImage) -> bool {
    if actual.dimensions() != golden.dimensions() {
        return false;
    }
    let mut foreground = 0;
    let mut different = 0;
    for (pixel, reference) in actual.pixels().zip(golden.pixels()) {
        if pixel[3] == 0 && reference[3] == 0 {
            continue;
        }
        foreground += 1;
        if pixel
            .0
            .iter()
            .zip(reference.0)
            .any(|(a, b)| a.abs_diff(b) > 2)
        {
            different += 1;
        }
    }
    // Allow rasterization differences on hardware outside the pinned CI job.
    foreground > 100 && different * 100 <= foreground * 5
}

#[test]
fn portable_comparison_rejects_bad_renders() {
    let golden = reference("isometric");
    assert!(matches_reference(&golden, &golden));
    for shade in [0, 255] {
        let mut flat = golden.clone();
        for pixel in flat.pixels_mut() {
            pixel.0[..3].fill(shade);
        }
        assert!(!matches_reference(&flat, &golden), "accepted shade {shade}");
    }
    assert!(!matches_reference(
        &image::imageops::flip_horizontal(&golden),
        &golden
    ));
}
