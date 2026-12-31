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
//! `scripts/contract-golden.sh` and is run on the host.

#![cfg(all(not(target_arch = "wasm32"), feature = "serde"))]

mod common;

use std::path::Path;

use eidolon_core::animation::LoopMode;
use eidolon_core::error::EidolonError;
use eidolon_core::renderer::Renderer;
use eidolon_core::spec::{CameraSpec, LoadedScene, SceneSpec, TextureResolver};

const CONTRACT_DIR: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../tests/contract");

fn golden_spec() -> SceneSpec {
    let path = format!("{CONTRACT_DIR}/scene-specs/golden.json");
    let text = std::fs::read_to_string(&path)
        .unwrap_or_else(|error| panic!("failed to read {path}: {error}"));
    serde_json::from_str(&text).unwrap_or_else(|error| panic!("failed to parse {path}: {error}"))
}

/// Resolves a golden fixture `TextureRef` to the bundled repo resource.
struct ResourceResolver;

impl TextureResolver for ResourceResolver {
    fn resolve(&self, key: &eidolon_core::spec::TextureRef) -> Result<Vec<u8>, EidolonError> {
        std::fs::read(common::resource_str(key)).map_err(EidolonError::Io)
    }
}

#[test]
fn golden_scene_spec_renders_pixel_identically() {
    let spec = golden_spec();
    spec.validate().expect("golden.json must validate");

    let renderer = Renderer::new().expect("create headless renderer");
    let scene = eidolon_core::spec::build_scene(&spec, &renderer, &ResourceResolver)
        .expect("build golden scene");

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

#[test]
fn partial_camera_spec_auto_frames_then_applies_yaw() {
    let mut spec = golden_spec();
    let mut camera = CameraSpec::default();
    camera.yaw = Some(200.0);
    spec.camera = Some(camera);

    let renderer = Renderer::new().expect("create headless renderer");
    let scene =
        eidolon_core::spec::build_scene(&spec, &renderer, &ResourceResolver).expect("build scene");

    // A partial camera spec must still auto-frame (zoom changes from the default), then apply the
    // explicit yaw.
    assert_ne!(scene.camera.zoom, 1.0, "camera should be auto-framed");
    assert_eq!(scene.camera.yaw, 200.0);
}

#[test]
fn loaded_scene_to_spec_keeps_unset_camera_fields_and_reflects_runtime_state() {
    let renderer = Renderer::new().expect("create headless renderer");

    // A minimal spec (no camera, no back equipment) round-trips with its camera still unset, so
    // re-loading it keeps auto-framing.
    let minimal: SceneSpec = serde_json::from_str(&format!(
        r#"{{
            "viewport": {{ "width": 256, "height": 256 }},
            "characters": [{{
                "texture": "{}",
                "skinType": "classic",
                "animation": "idle",
                "loopMode": "loop",
                "visibility": {{
                    "head": {{ "inner": true, "outer": true }},
                    "body": {{ "inner": true, "outer": true }},
                    "rightArm": {{ "inner": true, "outer": true }},
                    "leftArm": {{ "inner": true, "outer": true }},
                    "rightLeg": {{ "inner": true, "outer": true }},
                    "leftLeg": {{ "inner": true, "outer": true }}
                }},
                "position": [0.0, 0.0, 0.0],
                "rotation": [0.0, 0.0, 0.0]
            }}]
        }}"#,
        common::resource_str("bingling_sama.png")
    ))
    .unwrap();
    let loaded = LoadedScene::from_spec(minimal, &renderer, &ResourceResolver).unwrap();
    assert!(loaded.to_spec().camera.is_none());

    // A two-character scene: move one character and remove the other, then export. The exported
    // spec reflects the move and the removal, and keeps the source's external ids.
    let two: SceneSpec = serde_json::from_str(&format!(
        r#"{{
            "viewport": {{ "width": 256, "height": 256 }},
            "camera": {{ "yaw": 200.0 }},
            "characters": [
                {{
                    "id": "steve",
                    "texture": "{}",
                    "skinType": "classic",
                    "animation": "idle",
                    "loopMode": "loop",
                    "visibility": {{
                        "head": {{ "inner": true, "outer": true }},
                        "body": {{ "inner": true, "outer": true }},
                        "rightArm": {{ "inner": true, "outer": true }},
                        "leftArm": {{ "inner": true, "outer": true }},
                        "rightLeg": {{ "inner": true, "outer": true }},
                        "leftLeg": {{ "inner": true, "outer": true }}
                    }},
                    "position": [0.0, 0.0, 0.0],
                    "rotation": [0.0, 0.0, 0.0]
                }},
                {{
                    "id": "alex",
                    "texture": "{}",
                    "skinType": "slim",
                    "animation": "wave",
                    "loopMode": "loop",
                    "visibility": {{
                        "head": {{ "inner": true, "outer": true }},
                        "body": {{ "inner": true, "outer": true }},
                        "rightArm": {{ "inner": true, "outer": true }},
                        "leftArm": {{ "inner": true, "outer": true }},
                        "rightLeg": {{ "inner": true, "outer": true }},
                        "leftLeg": {{ "inner": true, "outer": true }}
                    }},
                    "position": [1.0, 0.0, 0.0],
                    "rotation": [0.0, 0.0, 0.0]
                }}
            ]
        }}"#,
        common::resource_str("bingling_sama.png"),
        common::resource_str("bingling_sama.png")
    ))
    .unwrap();
    let mut loaded = LoadedScene::from_spec(two, &renderer, &ResourceResolver).unwrap();

    // Move the first character (id 0) and remove the second (id 1).
    loaded
        .scene
        .get_mut(eidolon_core::scene::CharacterId::from_raw(0))
        .unwrap()
        .position = [5.0, 1.0, 2.0];
    loaded
        .scene
        .remove_character(eidolon_core::scene::CharacterId::from_raw(1))
        .unwrap();

    let exported = loaded.to_spec();
    assert_eq!(exported.characters.len(), 1);
    assert_eq!(exported.characters[0].id.as_deref(), Some("steve"));
    assert_eq!(exported.characters[0].position, [5.0, 1.0, 2.0]);

    // The source named only yaw, so the exported camera keeps the other fields unset; yaw is the
    // runtime value.
    let camera = exported.camera.unwrap();
    assert_eq!(camera.yaw, Some(200.0));
    assert!(camera.pitch.is_none());
    assert!(camera.zoom.is_none());
    assert!(camera.projection.is_none());
    assert!(camera.target.is_none());
}

#[test]
fn loaded_scene_to_spec_reflects_loop_mode_and_unequip() {
    let renderer = Renderer::new().expect("create headless renderer");
    let spec: SceneSpec = serde_json::from_str(&format!(
        r#"{{
            "viewport": {{ "width": 256, "height": 256 }},
            "characters": [{{
                "texture": "{}",
                "skinType": "classic",
                "animation": "idle",
                "loopMode": "loop",
                "backEquipment": {{ "texture": "{}", "kind": "cape" }},
                "visibility": {{
                    "head": {{ "inner": true, "outer": true }},
                    "body": {{ "inner": true, "outer": true }},
                    "rightArm": {{ "inner": true, "outer": true }},
                    "leftArm": {{ "inner": true, "outer": true }},
                    "rightLeg": {{ "inner": true, "outer": true }},
                    "leftLeg": {{ "inner": true, "outer": true }}
                }},
                "position": [0.0, 0.0, 0.0],
                "rotation": [0.0, 0.0, 0.0]
            }}]
        }}"#,
        common::resource_str("bingling_sama.png"),
        common::resource_str("Turtle_Cape.png")
    ))
    .unwrap();

    // loop → once, and unequip the cape. The export must keep both edits, and re-loading must
    // not resurrect the cape or revert to looping.
    let mut loaded = LoadedScene::from_spec(spec.clone(), &renderer, &ResourceResolver).unwrap();
    let id = loaded.scene.ids().next().unwrap();
    loaded.scene.set_loop_mode(id, LoopMode::Once).unwrap();
    loaded.scene.get_mut(id).unwrap().unequip().unwrap();

    let saved = loaded.to_spec();
    assert_eq!(saved.characters[0].loop_mode, LoopMode::Once);
    assert!(saved.characters[0].back_equipment.is_none());

    // A rebuild that silently falls back to the default Loop would never finish.
    let mut rebuilt = LoadedScene::from_spec(saved, &renderer, &ResourceResolver).unwrap();
    let id = rebuilt.scene.ids().next().unwrap();
    assert!(rebuilt.scene.get(id).unwrap().back_equipment().is_none());
    let cycle = rebuilt.scene.cycle_duration();
    rebuilt.scene.clock_mut().seek_to(cycle);
    assert!(rebuilt.scene.is_finished());

    // Switching in the other direction must also survive a reload, including the retained cape.
    let mut once = spec.clone();
    once.characters[0].loop_mode = LoopMode::Once;
    let mut from_once = LoadedScene::from_spec(once, &renderer, &ResourceResolver).unwrap();
    let id = from_once.scene.ids().next().unwrap();
    assert_eq!(from_once.scene.loop_mode(id).unwrap(), LoopMode::Once);
    from_once.scene.set_loop_mode(id, LoopMode::Loop).unwrap();
    let exported = from_once.to_spec();
    assert_eq!(exported.characters[0].loop_mode, LoopMode::Loop);
    assert_eq!(
        exported.characters[0].back_equipment,
        spec.characters[0].back_equipment
    );
    let mut reloaded = LoadedScene::from_spec(exported, &renderer, &ResourceResolver).unwrap();
    let id = reloaded.scene.ids().next().unwrap();
    reloaded.scene.clock_mut().seek_to(cycle);
    assert!(!reloaded.scene.is_finished());
    assert!(reloaded.scene.get(id).unwrap().back_equipment().is_some());
    assert!(reloaded.to_spec().camera.is_none());

    // An untouched scene keeps its source loop mode and equipment.
    let untouched = LoadedScene::from_spec(spec, &renderer, &ResourceResolver).unwrap();
    let untouched_spec = untouched.to_spec();
    assert_eq!(untouched_spec.characters[0].loop_mode, LoopMode::Loop);
    assert!(untouched_spec.characters[0].back_equipment.is_some());
    assert!(untouched_spec.camera.is_none());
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
