//! Golden render of one fixed [`eidolon_core::spec::SceneSpec`] fixture.
//!
//! The fixture `tests/contract/scene-specs/golden.json` is rendered by a core direct
//! call (the same `SceneSpec` the CLI, server, and WASM entry points consume). The
//! render is compared against a committed RGBA PNG reference:
//!
//! - On any GPU, a tolerant per-pixel comparison accepts the small rasterizer
//!   differences between backends (same policy as `camera_presets.rs`).
//! - With `EIDOLON_EXACT_GOLDEN=1` (the pinned Lavapipe CI job), the PNG bytes must
//!   match the checked-in insta binary snapshot exactly.
//!
//! CLI/server cross-process comparison against the same reference lives in
//! `scripts/contract-golden.sh` and is run on the host / in CI.

#![cfg(not(target_arch = "wasm32"))]

mod common;

use std::path::Path;

use eidolon_core::animation::LoopMode;
use eidolon_core::background::Background;
use eidolon_core::camera::Camera;
use eidolon_core::character::Character;
use eidolon_core::renderer::Renderer;
use eidolon_core::scene::Scene;
use eidolon_core::spec::{CameraSpec, CharacterSpec, SceneSpec};
use eidolon_core::visibility::{BodyPartId, BodyVisibility};

const CONTRACT_DIR: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../tests/contract");

fn golden_spec() -> SceneSpec {
    let path = format!("{CONTRACT_DIR}/scene-specs/golden.json");
    let text = std::fs::read_to_string(&path)
        .unwrap_or_else(|error| panic!("failed to read {path}: {error}"));
    serde_json::from_str(&text).unwrap_or_else(|error| panic!("failed to parse {path}: {error}"))
}

/// Convert a [`CameraSpec`] to a core [`Camera`], mirroring the entry-point `build_scene`.
fn camera_from_spec(spec: &CameraSpec) -> Camera {
    let mut camera = Camera::default();
    if let Some(preset) = spec.view_preset {
        camera.set_view_preset(preset);
    }
    camera.yaw = spec.yaw;
    camera.pitch = spec.pitch;
    camera.scale = spec.zoom;
    camera.target = spec.target;
    camera.projection = spec.projection;
    camera
}

fn body_visibility_from_spec(character: &CharacterSpec) -> BodyVisibility {
    let mut visibility = BodyVisibility::default();
    for (part, value) in [
        (BodyPartId::Head, &character.visibility.head),
        (BodyPartId::Body, &character.visibility.body),
        (BodyPartId::RightArm, &character.visibility.right_arm),
        (BodyPartId::LeftArm, &character.visibility.left_arm),
        (BodyPartId::RightLeg, &character.visibility.right_leg),
        (BodyPartId::LeftLeg, &character.visibility.left_leg),
    ] {
        visibility.set_part(part, value.inner, value.outer);
    }
    visibility
}

/// Build a [`Scene`] from a [`SceneSpec`] by core direct calls. This is the reference
/// path the CLI/server/WASM entry points must stay pixel-identical to.
fn build_scene(renderer: &Renderer, spec: &SceneSpec) -> Scene {
    let camera = spec
        .camera
        .as_ref()
        .map(camera_from_spec)
        .unwrap_or_default();
    let mut scene = Scene::new(camera);

    for character in &spec.characters {
        // The golden fixture resolves its `TextureRef` to a repo resource.
        let skin_path = common::resource_str(&character.texture);
        let mut built = Character::from_body(
            renderer
                .load_body(&skin_path, character.skin_type)
                .expect("load golden skin"),
        );
        built.nametag = character.nametag.clone();
        built.position = cgmath::Vector3::new(
            character.position[0],
            character.position[1],
            character.position[2],
        );
        built.rotation = cgmath::Vector3::new(
            character.rotation[0],
            character.rotation[1],
            character.rotation[2],
        );
        built.body_visibility = body_visibility_from_spec(character);

        let time = character.posture.representative_time();
        let id = scene.add_character(built);
        scene
            .switch(id, character.posture, time)
            .expect("switch preset");
        if character.loop_mode == LoopMode::Once {
            scene
                .set_loop_mode(id, LoopMode::Once)
                .expect("set loop mode");
        }
    }

    if let Some(background) = &spec.background {
        // The golden fixture uses a solid color; the other forms are validated but not
        // rendered here.
        scene.background = Some(Background::Color(
            background.color.expect("golden background is a color"),
        ));
    }

    scene
}

#[test]
fn golden_scene_spec_renders_pixel_identically() {
    let spec = golden_spec();
    spec.validate().expect("golden.json must validate");

    let renderer = Renderer::new().expect("create headless renderer");
    let scene = build_scene(&renderer, &spec);

    let (width, height) = (spec.viewport.width, spec.viewport.height);
    let image = renderer
        .render_scene(&scene, width, height)
        .expect("golden render failed");

    assert!(
        image.pixels().filter(|pixel| pixel[3] > 0).count() > 100,
        "golden render is blank"
    );

    if std::env::var_os("EIDOLON_EXACT_GOLDEN").is_some() {
        let mut png = std::io::Cursor::new(Vec::new());
        image
            .write_to(&mut png, image::ImageFormat::Png)
            .expect("encode golden PNG");
        let bytes = png.into_inner();
        insta::with_settings!({
            snapshot_path => "snapshots/contract",
            prepend_module_to_snapshot => false
        }, {
            insta::assert_binary_snapshot!("golden.png", bytes);
        });
    } else {
        assert!(
            matches_reference(&image, &reference()),
            "golden render differs from the committed reference"
        );
    }
}

fn reference() -> image::RgbaImage {
    image::open(
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/snapshots/contract")
            .join("golden.snap.png"),
    )
    .expect("load golden reference PNG")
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
