//! Render each canonical view and compare against an inspectable RGBA PNG reference.
//! Set EIDOLON_RECORD_PRESETS to a directory to record new references intentionally.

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
        if let Some(record_dir) = std::env::var_os("EIDOLON_RECORD_PRESETS") {
            let directory = Path::new(&record_dir);
            std::fs::create_dir_all(directory).unwrap();
            actual.save(directory.join(format!("{name}.png"))).unwrap();
            continue;
        }
        let golden = image::open(
            Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("tests/snapshots/camera_presets")
                .join(format!("{name}.png")),
        )
        .expect("load golden camera preset")
        .into_rgba8();
        assert_eq!(actual.dimensions(), golden.dimensions());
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
        assert!(foreground > 100, "{name}: blank render");
        // Ignore tiny rounding differences and a small number of edge pixels
        // that software and hardware rasterizers cover differently.
        assert!(
            different * 100 <= foreground * 5,
            "{name}: {different}/{foreground} foreground pixels differ"
        );
    }
}
