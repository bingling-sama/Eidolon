//! Integration tests for the eidolon renderer.
//!
//! Exercise the full public API: Character → Renderer → ImageBuffer → file.
//! Headless via OSMesa — no GPU required.

#![cfg(not(target_arch = "wasm32"))]

mod common;

use std::io::Cursor;

use common::{resource, resource_str};
use eidolon_core::back_equipment::{BackEquipment, BackEquipmentKind};
use eidolon_core::camera::Camera;
use eidolon_core::character::{Character, CharacterError, DefaultPostures, Posture, SkinType};
use eidolon_core::model::Model;
use eidolon_core::output::{write_output, OutputIntent, StaticFormat};
use eidolon_core::renderer::Renderer;
use eidolon_core::scene::{CharacterId, Scene};
use image::{DynamicImage, ImageFormat, Rgba};

fn make_renderer() -> Renderer {
    Renderer::new().expect("Failed to create Renderer")
}

fn character_with_skin(renderer: &Renderer) -> Character {
    let body = renderer
        .load_body(&resource_str("bingling_sama.png"), SkinType::Classic)
        .expect("Failed to load body");
    let mut c = Character::from_body(body);
    c.posture = Posture {
        cape_pitch: 10.8,
        body_pitch: 0.0,
        elytra_pitch: 15.0,
        elytra_yaw: 0.5729578,
        elytra_roll: 15.0,
        head_yaw: 0.0,
        head_pitch: 0.0,
        left_arm_roll: 90.0,
        left_arm_pitch: 0.0,
        right_arm_roll: 90.0,
        right_arm_pitch: 0.0,
        left_leg_pitch: 0.0,
        right_leg_pitch: 0.0,
    };
    c
}

fn camera_default() -> Camera {
    Camera {
        yaw: 180.0,
        pitch: 90.0,
        scale: 1.0,
        target: [0.0, 1.0, 0.0],
        projection: Default::default(),
    }
}

fn skin_with_transparent_outer_atlas() -> Vec<u8> {
    let bytes = std::fs::read(resource("bingling_sama.png")).expect("read skin");
    let mut image = image::load_from_memory(&bytes)
        .expect("decode skin")
        .to_rgba8();
    // 64x64 classic/Alex double-layer atlas regions used by the OBJ layer meshes.
    for (x0, y0, x1, y1) in [
        (32, 0, 64, 16),  // hat
        (16, 32, 40, 48), // jacket
        (40, 32, 56, 48), // right sleeve
        (48, 48, 64, 64), // left sleeve
        (0, 32, 16, 48),  // right pants
        (0, 48, 16, 64),  // left pants
    ] {
        for y in y0..y1 {
            for x in x0..x1 {
                image.put_pixel(x, y, Rgba([0, 0, 0, 0]));
            }
        }
    }
    let mut output = Cursor::new(Vec::new());
    DynamicImage::ImageRgba8(image)
        .write_to(&mut output, ImageFormat::Png)
        .expect("encode transparent outer skin");
    output.into_inner()
}

#[test]
fn cape_can_render_without_body() {
    let renderer = make_renderer();
    let atlas = renderer
        .load_back_equipment_atlas(&resource_str("Turtle_Cape.png"))
        .expect("load back equipment atlas failed");
    let character =
        Character::from_back_equipment(BackEquipment::new(atlas, BackEquipmentKind::Cape));

    let image = renderer
        .render(&character, &camera_default(), 200, 150)
        .expect("standalone cape render failed");

    assert!(
        image.pixels().any(|pixel| pixel[3] > 0),
        "standalone cape should produce visible pixels"
    );
}

#[test]
fn elytra_can_render_without_body() {
    let renderer = make_renderer();
    let atlas = renderer
        .load_back_equipment_atlas(&resource_str("Turtle_Cape.png"))
        .expect("load back equipment atlas failed");
    let character =
        Character::from_back_equipment(BackEquipment::new(atlas, BackEquipmentKind::Elytra));

    let image = renderer
        .render(&character, &camera_default(), 200, 150)
        .expect("standalone elytra render failed");

    assert!(
        image.pixels().any(|pixel| pixel[3] > 0),
        "standalone elytra should produce visible pixels"
    );
}

#[test]
fn removing_the_only_visible_resource_is_rejected() {
    let renderer = make_renderer();
    let atlas = renderer
        .load_back_equipment_atlas(&resource_str("Turtle_Cape.png"))
        .expect("load back equipment atlas failed");
    let mut character =
        Character::from_back_equipment(BackEquipment::new(atlas, BackEquipmentKind::Cape));

    assert!(matches!(
        character.unequip(),
        Err(CharacterError::WouldBecomeEmpty)
    ));
    assert!(character.back_equipment().is_some());
}

#[test]
fn removing_a_missing_resource_is_idempotent() {
    let renderer = make_renderer();
    let atlas = renderer
        .load_back_equipment_atlas(&resource_str("Turtle_Cape.png"))
        .expect("load back equipment atlas failed");
    let mut equipment_only =
        Character::from_back_equipment(BackEquipment::new(atlas, BackEquipmentKind::Cape));
    assert!(equipment_only
        .remove_body()
        .expect("remove body failed")
        .is_none());

    let body = renderer
        .load_body(&resource_str("bingling_sama.png"), SkinType::Classic)
        .expect("load body failed");
    let mut body_only = Character::from_body(body);
    assert!(body_only.unequip().expect("unequip failed").is_none());
}

#[test]
fn removing_the_only_body_is_rejected() {
    let renderer = make_renderer();
    let body = renderer
        .load_body(&resource_str("bingling_sama.png"), SkinType::Classic)
        .expect("load body failed");
    let mut character = Character::from_body(body);

    assert!(matches!(
        character.remove_body(),
        Err(CharacterError::WouldBecomeEmpty)
    ));
    assert!(character.body().is_some());
}

#[test]
fn body_is_owned_by_character_and_renders() {
    let renderer = make_renderer();
    let body = renderer
        .load_body(&resource_str("bingling_sama.png"), SkinType::Classic)
        .expect("load body failed");
    let character = Character::from_body(body);

    let image = renderer
        .render(&character, &camera_default(), 200, 150)
        .expect("body render failed");

    assert!(image.pixels().any(|pixel| pixel[3] > 0));
}

#[test]
fn hidden_body_layers_produce_no_body_pixels() {
    let renderer = make_renderer();
    let mut character = character_with_skin(&renderer);
    character.body_visibility.set_all(false);

    let image = renderer
        .render(&character, &camera_default(), 200, 150)
        .expect("hidden body render failed");

    assert!(
        image.pixels().all(|pixel| pixel[3] == 0),
        "hidden body should not produce non-transparent pixels"
    );
}

#[test]
fn hiding_outer_layers_matches_a_transparent_outer_atlas() {
    let renderer = make_renderer();
    let body = renderer
        .load_body(&resource_str("bingling_sama.png"), SkinType::Classic)
        .expect("load body");
    let transparent_outer_body = renderer
        .load_body_from_memory(&skin_with_transparent_outer_atlas(), SkinType::Classic)
        .expect("load transparent outer body");
    let mut hidden = Character::from_body(body);
    hidden.body_visibility.set_outer_layers(false);
    let transparent = Character::from_body(transparent_outer_body);

    let hidden_image = renderer
        .render(&hidden, &camera_default(), 200, 150)
        .expect("hidden outer render");
    let transparent_image = renderer
        .render(&transparent, &camera_default(), 200, 150)
        .expect("transparent outer render");
    assert_eq!(hidden_image, transparent_image);
}

#[test]
fn body_draw_count_matches_inner_and_outer_visibility() {
    let renderer = make_renderer();
    let mut character = character_with_skin(&renderer);

    renderer
        .render(&character, &camera_default(), 200, 150)
        .expect("all-visible render");
    assert_eq!(renderer.body_draw_count(), 12);

    character.body_visibility.set_outer_layers(false);
    renderer
        .render(&character, &camera_default(), 200, 150)
        .expect("inner-only render");
    assert_eq!(renderer.body_draw_count(), 6);

    character.body_visibility.set_all(false);
    character.body_visibility.head.outer = true;
    renderer
        .render(&character, &camera_default(), 200, 150)
        .expect("outer-only render");
    assert_eq!(renderer.body_draw_count(), 1);

    character.body_visibility.set_all(false);
    renderer
        .render(&character, &camera_default(), 200, 150)
        .expect("all-hidden render");
    assert_eq!(renderer.body_draw_count(), 0);
}

#[test]
fn visibility_changes_do_not_upload_gpu_resources() {
    let renderer = make_renderer();
    let body = renderer
        .load_body(&resource_str("bingling_sama.png"), SkinType::Classic)
        .expect("load body");
    let mut character = Character::from_body(body);
    let before = renderer.resource_upload_count();

    character.body_visibility.set_outer_layers(false);
    character.body_visibility.set_all(false);
    character.body_visibility.head.inner = true;
    renderer
        .render(&character, &camera_default(), 200, 150)
        .expect("visibility render");

    assert_eq!(renderer.resource_upload_count(), before);
}

#[test]
fn explicit_default_visibility_matches_implicit_default() {
    let renderer = make_renderer();
    let character = character_with_skin(&renderer);
    let mut explicit = character.clone();
    explicit.body_visibility.set_all(true);

    let implicit_image = renderer
        .render(&character, &camera_default(), 200, 150)
        .expect("implicit default render failed");
    let explicit_image = renderer
        .render(&explicit, &camera_default(), 200, 150)
        .expect("explicit default render failed");

    assert_eq!(implicit_image, explicit_image);
}

#[test]
fn each_body_part_can_be_rendered_independently() {
    use eidolon_core::visibility::BodyPartId;

    let renderer = make_renderer();
    let parts = [
        BodyPartId::Head,
        BodyPartId::Body,
        BodyPartId::RightArm,
        BodyPartId::LeftArm,
        BodyPartId::RightLeg,
        BodyPartId::LeftLeg,
    ];

    for part in parts {
        let mut character = character_with_skin(&renderer);
        character.body_visibility.set_all(false);
        character.body_visibility.set_part(part, true, true);
        let image = renderer
            .render(&character, &camera_default(), 200, 150)
            .expect("part-only render failed");
        assert!(
            image.pixels().any(|pixel| pixel[3] > 0),
            "part {part:?} should produce visible pixels"
        );
    }
}

#[test]
fn head_only_render_is_confined_to_the_head_region() {
    let renderer = make_renderer();
    let mut character = character_with_skin(&renderer);
    character.body_visibility.set_all(false);
    character
        .body_visibility
        .set_part(eidolon_core::visibility::BodyPartId::Head, true, true);
    let image = renderer
        .render(&character, &camera_default(), 200, 150)
        .expect("head-only render failed");
    let pixels: Vec<(u32, u32)> = image
        .enumerate_pixels()
        .filter_map(|(x, y, pixel)| (pixel[3] > 0).then_some((x, y)))
        .collect();
    assert!(!pixels.is_empty(), "head should remain visible");
    let max_y = pixels.iter().map(|(_, y)| *y).max().unwrap();
    assert!(
        max_y < 100,
        "head-only pixels reached body region at y={max_y}"
    );
}

#[test]
fn layer_and_part_switches_change_only_the_requested_render_state() {
    let renderer = make_renderer();
    let baseline = character_with_skin(&renderer);

    let mut outer_hidden = baseline.clone();
    outer_hidden.body_visibility.set_outer_layers(false);
    let mut inner_hidden = baseline.clone();
    inner_hidden.body_visibility.set_inner_layers(false);
    let mut head_only = baseline.clone();
    head_only.body_visibility.set_all(false);
    head_only.body_visibility.head.inner = true;
    head_only.body_visibility.head.outer = true;

    let baseline_image = renderer
        .render(&baseline, &camera_default(), 200, 150)
        .expect("baseline render failed");
    let outer_hidden_image = renderer
        .render(&outer_hidden, &camera_default(), 200, 150)
        .expect("outer-hidden render failed");
    let inner_hidden_image = renderer
        .render(&inner_hidden, &camera_default(), 200, 150)
        .expect("inner-hidden render failed");
    let head_only_image = renderer
        .render(&head_only, &camera_default(), 200, 150)
        .expect("head-only render failed");

    assert_ne!(baseline_image, outer_hidden_image);
    assert_ne!(baseline_image, inner_hidden_image);
    assert_ne!(baseline_image, head_only_image);
    assert!(head_only_image.pixels().any(|pixel| pixel[3] > 0));
}

#[test]
fn visibility_is_independent_across_scene_chunks() {
    let renderer = make_renderer();
    let body = renderer
        .load_body(&resource_str("bingling_sama.png"), SkinType::Classic)
        .expect("load body failed");
    let mut visible_scene = Scene::new(camera_default());
    let mut hidden_scene = Scene::new(camera_default());
    for index in 0..18 {
        let mut visible = Character::from_body(body.clone());
        visible.position.x = index as f32 * 1.2;
        let mut hidden = visible.clone();
        if index == 0 {
            hidden.body_visibility.set_all(false);
        }
        visible_scene.add_character(visible);
        hidden_scene.add_character(hidden);
    }

    let visible_image = renderer
        .render_scene(&visible_scene, 800, 600)
        .expect("visible scene render failed");
    let hidden_image = renderer
        .render_scene(&hidden_scene, 800, 600)
        .expect("hidden scene render failed");
    assert_ne!(visible_image, hidden_image);
}

#[test]
fn visibility_survives_clone_body_replacement_and_current_posture() {
    let renderer = make_renderer();
    let body = renderer
        .load_body(&resource_str("bingling_sama.png"), SkinType::Classic)
        .expect("load body failed");
    let replacement = renderer
        .load_body(&resource_str("undefinedR2.png"), SkinType::Slim)
        .expect("load replacement body failed");
    let mut character = Character::from_body(body);
    character.body_visibility.set_all(false);
    character.body_visibility.head.inner = true;
    character.posture = DefaultPostures::WAVE;

    let mut clone = character.clone();
    clone.body_visibility.set_all(true);
    assert!(!character.body_visibility.head.outer);
    assert!(clone.body_visibility.head.outer);

    character.attach_body(replacement);
    assert!(!character.body_visibility.body.inner);
    assert!(character.body_visibility.head.inner);
    assert_eq!(character.posture, DefaultPostures::WAVE);
}

#[test]
fn hidden_body_does_not_hide_back_equipment() {
    let renderer = make_renderer();
    let body = renderer
        .load_body(&resource_str("bingling_sama.png"), SkinType::Classic)
        .expect("load body failed");
    let atlas = renderer
        .load_back_equipment_atlas(&resource_str("Turtle_Cape.png"))
        .expect("load cape failed");
    let mut character = Character::from_body(body);
    character.body_visibility.set_all(false);
    character.equip(BackEquipment::new(atlas, BackEquipmentKind::Cape));

    let image = renderer
        .render(&character, &camera_default(), 200, 150)
        .expect("cape render failed");
    assert!(image.pixels().any(|pixel| pixel[3] > 0));
}

#[test]
fn hidden_body_does_not_hide_nametag() {
    let renderer = make_renderer();
    let mut without_tag = character_with_skin(&renderer);
    without_tag.body_visibility.set_all(false);
    let mut with_tag = without_tag.clone();
    with_tag.nametag = Some("HiddenBody".to_owned());

    let body_only = renderer
        .render(&without_tag, &camera_default(), 400, 300)
        .expect("hidden body render");
    let tagged = renderer
        .render(&with_tag, &camera_default(), 400, 300)
        .expect("hidden body nametag render");
    assert!(
        body_only
            .enumerate_pixels()
            .zip(tagged.enumerate_pixels())
            .any(|((_, _, before), (_, _, after))| before != after),
        "nametag should remain visible when body meshes are hidden"
    );
}

#[test]
fn hide_show_preserves_render_state_and_scene_camera() {
    let renderer = make_renderer();
    let mut character = character_with_skin(&renderer);
    let camera = camera_default();
    let mut scene = Scene::with_characters(vec![character.clone()], camera);
    let before_bounds = scene.compute_bounding_box();
    let before_camera = scene.camera;

    let baseline = renderer
        .render(&character, &camera, 200, 150)
        .expect("baseline render");
    character.body_visibility.set_all(false);
    character.body_visibility.set_all(true);
    let restored = renderer
        .render(&character, &camera, 200, 150)
        .expect("restored render");

    scene
        .get_mut(CharacterId::from_raw(0))
        .unwrap()
        .body_visibility
        .set_all(false);
    scene
        .get_mut(CharacterId::from_raw(0))
        .unwrap()
        .body_visibility
        .set_all(true);
    assert_eq!(before_bounds, scene.compute_bounding_box());
    assert_eq!(before_camera, scene.camera);
    assert_eq!(baseline, restored);
}

#[test]
fn cloned_character_reuses_resources_with_the_same_renderer() {
    let renderer = make_renderer();
    let character = character_with_skin(&renderer);
    let cloned = character.clone();

    renderer
        .render(&cloned, &camera_default(), 200, 150)
        .expect("cloned character should render in its resource context");
}

#[test]
fn character_resources_cannot_cross_renderer_contexts() {
    let source_renderer = make_renderer();
    let target_renderer = make_renderer();
    let body = source_renderer
        .load_body(&resource_str("bingling_sama.png"), SkinType::Classic)
        .expect("load body failed");
    let character = Character::from_body(body);

    let error = target_renderer
        .render(&character, &camera_default(), 200, 150)
        .expect_err("cross-context render should fail");

    assert!(error.to_string().contains("different renderer context"));
}

#[test]
fn render_produces_correct_dimensions() {
    let renderer = make_renderer();
    let character = character_with_skin(&renderer);
    let image = renderer
        .render(&character, &camera_default(), 800, 600)
        .expect("Render failed");
    assert_eq!(image.width(), 800);
    assert_eq!(image.height(), 600);
}

#[test]
fn render_output_not_blank() {
    let renderer = make_renderer();
    let character = character_with_skin(&renderer);
    let image = renderer
        .render(&character, &camera_default(), 800, 600)
        .expect("Render failed");

    let non_bg: usize = image
        .pixels()
        .filter(|p| p[0] > 60 || p[1] > 60 || p[2] > 110)
        .count();
    assert!(
        non_bg > 100,
        "Only {} non-background pixels — render appears blank",
        non_bg
    );
}

#[test]
fn highlight_tints_only_the_highlighted_character() {
    let renderer = make_renderer();
    let mut left = character_with_skin(&renderer);
    let mut right = left.clone();
    // The camera looks from behind the world's Z axis, so positive X is on the left.
    left.position.x = 1.0;
    right.position.x = -1.0;
    let render = |left: &Character, right: &Character| {
        let scene = Scene::with_characters(vec![left.clone(), right.clone()], camera_default());
        renderer.render_scene(&scene, 400, 300).expect("render")
    };

    let plain = render(&left, &right);
    left.highlighted = true;
    let highlighted = render(&left, &right);

    let mut tinted = 0;
    for ((x, _, before), after) in plain.enumerate_pixels().zip(highlighted.pixels()) {
        assert_eq!(before[3], after[3], "highlighting must not change coverage");
        if before != after {
            assert!(x < 200, "the other character must keep its colors");
            tinted += 1;
        }
    }
    let covered = plain
        .enumerate_pixels()
        .filter(|(x, _, pixel)| *x < 200 && pixel[3] > 0)
        .count();
    assert!(tinted > covered / 2, "{tinted} of {covered} pixels tinted");
}

#[test]
fn nametag_renders_above_the_player() {
    let renderer = make_renderer();
    let mut character = character_with_skin(&renderer);
    let without_nametag = renderer
        .render(&character, &camera_default(), 400, 300)
        .expect("render without nametag failed");

    character.nametag = Some("Steve".to_owned());
    let with_nametag = renderer
        .render(&character, &camera_default(), 400, 300)
        .expect("render with nametag failed");

    let changed_pixels: Vec<(u32, u32)> = without_nametag
        .enumerate_pixels()
        .zip(with_nametag.enumerate_pixels())
        .filter_map(|((x, y, before), (_, _, after))| (before != after).then_some((x, y)))
        .collect();
    assert!(
        changed_pixels.len() > 20,
        "nametag should change visible pixels"
    );
    assert!(
        changed_pixels.iter().all(|(_, y)| *y < 150),
        "nametag changes should stay above the player's midpoint"
    );
}

#[test]
fn nametag_see_through_only_reveals_occluded_pixels() {
    let renderer = make_renderer();
    let mut character = character_with_skin(&renderer);
    character.posture = DefaultPostures::FLYING;
    let back_camera = Camera {
        yaw: 0.0,
        pitch: 30.0,
        scale: 1.0,
        target: [0.0, 1.0, 0.0],
        projection: Default::default(),
    };
    let without_nametag = renderer
        .render(&character, &back_camera, 400, 300)
        .expect("render without nametag failed");

    character.nametag = Some("BinglingTX".to_owned());
    character.nametag_see_through = false;
    let fully_occluded = renderer
        .render(&character, &back_camera, 400, 300)
        .expect("render with full nametag occlusion failed");

    character.nametag_see_through = true;
    let translucent_occlusion = renderer
        .render(&character, &back_camera, 400, 300)
        .expect("render with translucent nametag occlusion failed");

    let revealed_pixels = without_nametag
        .pixels()
        .zip(fully_occluded.pixels())
        .zip(translucent_occlusion.pixels())
        .filter(|((without, hidden), translucent)| without == hidden && without != translucent)
        .count();
    assert!(
        revealed_pixels > 10,
        "see-through pass should reveal nametag pixels hidden by the player model"
    );
}

#[test]
fn different_camera_angle_produces_different_output() {
    let renderer = make_renderer();
    let character = character_with_skin(&renderer);

    let front = renderer
        .render(
            &character,
            &Camera {
                yaw: 90.0,
                pitch: 90.0,
                scale: 1.0,
                target: [0.0, 1.0, 0.0],
                projection: Default::default(),
            },
            200,
            150,
        )
        .expect("Front render failed");
    let back = renderer
        .render(
            &character,
            &Camera {
                yaw: 270.0,
                pitch: 90.0,
                scale: 1.0,
                target: [0.0, 1.0, 0.0],
                projection: Default::default(),
            },
            200,
            150,
        )
        .expect("Back render failed");

    let px_front: Vec<u8> = front.pixels().flat_map(|p| p.0.to_vec()).collect();
    let px_back: Vec<u8> = back.pixels().flat_map(|p| p.0.to_vec()).collect();
    assert_ne!(px_front, px_back, "Front and back renders must differ");
}

#[test]
fn enabling_elytra_changes_the_back_view() {
    let renderer = make_renderer();
    let mut character = character_with_skin(&renderer);
    let back_camera = Camera {
        yaw: 0.0,
        pitch: 90.0,
        scale: 1.0,
        target: [0.0, 1.0, 0.0],
        projection: Default::default(),
    };

    let without_elytra = renderer
        .render(&character, &back_camera, 200, 150)
        .expect("render without elytra failed");

    let atlas = renderer
        .load_back_equipment_atlas(&resource_str("Turtle_Cape.png"))
        .expect("load back equipment atlas failed");
    character.equip(BackEquipment::new(atlas, BackEquipmentKind::Elytra));
    let with_elytra = renderer
        .render(&character, &back_camera, 200, 150)
        .expect("render with elytra failed");

    assert_ne!(without_elytra.as_raw(), with_elytra.as_raw());
}

#[test]
fn flying_posture_changes_the_elytra_back_view() {
    let renderer = make_renderer();
    let mut character = character_with_skin(&renderer);
    let back_camera = Camera {
        yaw: 0.0,
        pitch: 90.0,
        scale: 1.0,
        target: [0.0, 1.0, 0.0],
        projection: Default::default(),
    };
    let atlas = renderer
        .load_back_equipment_atlas(&resource_str("Turtle_Cape.png"))
        .expect("load back equipment atlas failed");
    character.equip(BackEquipment::new(atlas, BackEquipmentKind::Elytra));

    character.posture = DefaultPostures::STAND;
    let folded = renderer
        .render(&character, &back_camera, 200, 150)
        .expect("render folded elytra failed");
    character.posture = DefaultPostures::FLYING;
    let flying = renderer
        .render(&character, &back_camera, 200, 150)
        .expect("render flying elytra failed");

    assert_ne!(folded.as_raw(), flying.as_raw());
}

#[test]
fn elytra_rejects_non_cape_atlas_dimensions() {
    let renderer = make_renderer();
    let error = renderer
        .load_back_equipment_atlas(&resource_str("bingling_sama.png"))
        .expect_err("square skin must not be accepted as an elytra atlas");

    assert!(error.to_string().contains("64x32"));
}

#[test]
fn output_saves_static_png_to_disk() {
    let renderer = make_renderer();
    let character = character_with_skin(&renderer);

    let tmp = std::env::temp_dir().join("eidolon_test_output.png");
    let resolved = write_output(
        &tmp,
        OutputIntent::Static {
            format: StaticFormat::Png,
            size: (200, 150),
        },
        |_: std::time::Duration| renderer.render(&character, &camera_default(), 200, 150),
    )
    .expect("output failed");

    assert_eq!(resolved, tmp);
    assert!(resolved.exists(), "Output file not created: {:?}", resolved);
    assert!(
        std::fs::metadata(&resolved).unwrap().len() > 0,
        "Output file empty"
    );
    std::fs::remove_file(&resolved).ok();
}

#[test]
fn output_writes_static_webp() {
    let renderer = make_renderer();
    let character = character_with_skin(&renderer);

    let tmp = std::env::temp_dir().join("eidolon_test_output.webp");
    let resolved = write_output(
        &tmp,
        OutputIntent::Static {
            format: StaticFormat::WebP,
            size: (200, 150),
        },
        |_: std::time::Duration| renderer.render(&character, &camera_default(), 200, 150),
    )
    .expect("output failed");

    assert_eq!(resolved, tmp);
    assert!(resolved.exists(), "WebP output file not created");
    assert!(
        std::fs::metadata(&resolved).unwrap().len() > 0,
        "WebP output empty"
    );
    std::fs::remove_file(&resolved).ok();
}

#[test]
fn load_body_invalid_path_returns_error() {
    let renderer = make_renderer();
    let result = renderer.load_body("nonexistent_skin_xyz.png", SkinType::Classic);
    match result {
        Ok(_) => panic!("Expected error for nonexistent path"),
        Err(e) => {
            let msg = e.to_string();
            assert!(
                msg.contains("failed to resolve"),
                "Expected path resolution error, got: {}",
                msg
            );
        }
    }
}

#[test]
fn load_model_from_bytes_matches_from_file() {
    let slim_bytes = std::fs::read(resource("slim.obj")).expect("Failed to read slim.obj");
    let classic_bytes = std::fs::read(resource("classic.obj")).expect("Failed to read classic.obj");

    let instance = wgpu::Instance::default();
    let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
        power_preference: wgpu::PowerPreference::HighPerformance,
        compatible_surface: None,
        force_fallback_adapter: false,
        ..Default::default()
    }))
    .expect("No wgpu adapter");
    let (device, _queue) =
        pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor::default()))
            .expect("No wgpu device");

    let from_file = Model::load_from_obj(&device, &resource_str("slim.obj"))
        .expect("load_from_obj slim failed");
    let from_bytes = Model::load_from_obj_bytes(&device, &slim_bytes, "slim.obj")
        .expect("load_from_obj_bytes slim failed");

    // Both should have all parts.
    assert!(from_file.head.main.vertex_count > 0);
    assert!(from_bytes.head.main.vertex_count > 0);
    assert!(from_file.body.main.vertex_count > 0);
    assert!(from_bytes.body.main.vertex_count > 0);

    // Classic from bytes.
    Model::load_from_obj_bytes(&device, &classic_bytes, "classic.obj")
        .expect("load_from_obj_bytes classic failed");
}

#[test]
fn load_model_from_bytes_invalid_data_errors() {
    let instance = wgpu::Instance::default();
    let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
        power_preference: wgpu::PowerPreference::HighPerformance,
        compatible_surface: None,
        force_fallback_adapter: false,
        ..Default::default()
    }))
    .expect("No wgpu adapter");
    let (device, _queue) =
        pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor::default()))
            .expect("No wgpu device");

    let result = Model::load_from_obj_bytes(&device, b"not an obj file", "bad.obj");
    assert!(result.is_err());
    let msg = result.err().unwrap().to_string();
    assert!(
        msg.contains("Model error"),
        "expected Model error, got: {msg}"
    );
}

#[test]
fn output_extension_adjustment_preserves_parent_directory() {
    let renderer = make_renderer();
    let character = character_with_skin(&renderer);
    let tmp = std::env::temp_dir().join("eidolon_auto_ext_noext");
    let resolved = write_output(
        &tmp,
        OutputIntent::Static {
            format: StaticFormat::WebP,
            size: (100, 75),
        },
        |_: std::time::Duration| renderer.render(&character, &camera_default(), 100, 75),
    )
    .expect("output extension adjustment failed");
    assert_eq!(resolved, tmp.with_extension("webp"));
    assert!(resolved.exists(), "expected {resolved:?} to exist");
    assert!(std::fs::metadata(&resolved).unwrap().len() > 0);
    std::fs::remove_file(resolved).ok();
}

#[test]
fn camera_extreme_values_produce_finite_matrices() {
    let test_cases = [
        Camera {
            yaw: 0.0,
            pitch: 0.0,
            scale: 0.1,
            target: [0.0, 1.0, 0.0],
            projection: Default::default(),
        },
        Camera {
            yaw: 720.0,
            pitch: -180.0,
            scale: 10.0,
            target: [0.0, 1.0, 0.0],
            projection: Default::default(),
        },
        Camera {
            yaw: 360.0,
            pitch: 180.0,
            scale: 0.5,
            target: [0.0, 1.0, 0.0],
            projection: Default::default(),
        },
        Camera {
            yaw: -90.0,
            pitch: 45.0,
            scale: 2.0,
            target: [0.0, 1.0, 0.0],
            projection: Default::default(),
        },
    ];
    for cam in &test_cases {
        let view = cam.get_view_matrix();
        for row in &view {
            for &val in row {
                assert!(
                    val.is_finite(),
                    "non-finite view value at yaw={} pitch={} scale={}",
                    cam.yaw,
                    cam.pitch,
                    cam.scale
                );
            }
        }
        let proj = cam.get_projection_matrix(800, 600);
        for row in &proj {
            for &val in row {
                assert!(
                    val.is_finite(),
                    "non-finite proj value at yaw={} pitch={} scale={}",
                    cam.yaw,
                    cam.pitch,
                    cam.scale
                );
            }
        }
    }
}

#[test]
fn load_body_auto_converts_single_layer_skin() {
    // SSSSSteven.png is 64×32 (single-layer, width == 2×height).
    // load_body must detect this and auto-convert to 64×64 via single2double.
    let renderer = make_renderer();
    let body = renderer
        .load_body(&resource_str("SSSSSteven.png"), SkinType::Classic)
        .expect("Failed to load single-layer skin");
    let character = Character::from_body(body);
    let image = renderer
        .render(&character, &camera_default(), 200, 150)
        .expect("Render with auto-converted skin failed");
    assert!(image.width() > 0);
}

#[test]
fn load_body_corrupted_png_errors() {
    let renderer = make_renderer();
    let tmp = std::env::temp_dir().join("eidolon_corrupt_test.png");
    std::fs::write(&tmp, b"this is not a valid PNG image").expect("write temp file");
    let tmp_str = tmp.to_str().expect("temp path not UTF-8");
    let result = renderer.load_body(tmp_str, SkinType::Classic);
    std::fs::remove_file(&tmp).ok();
    match result {
        Ok(_) => panic!("Expected error for corrupted PNG in load_body"),
        Err(e) => {
            let msg = e.to_string();
            assert!(
                msg.contains("Image error") || msg.contains("Texture error"),
                "Expected Image error or Texture error, got: {msg}"
            );
        }
    }
}

#[test]
fn load_model_from_bytes_missing_required_part_errors() {
    let instance = wgpu::Instance::default();
    let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
        power_preference: wgpu::PowerPreference::HighPerformance,
        compatible_surface: None,
        force_fallback_adapter: false,
        ..Default::default()
    }))
    .expect("No wgpu adapter");
    let (device, _queue) =
        pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor::default()))
            .expect("No wgpu device");

    // OBJ with "Head" but missing "Hat Layer" — triggers extract_part error
    let obj_data = b"o Head\nv 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 3\n";
    let result = Model::load_from_obj_bytes(&device, obj_data, "partial.obj");
    match result {
        Ok(_) => panic!("Expected missing-part error"),
        Err(e) => {
            let msg = e.to_string();
            assert!(
                msg.contains("Missing model part"),
                "Expected 'Missing model part' in error, got: {msg}"
            );
        }
    }
}

#[test]
fn output_reports_static_save_error() {
    let renderer = make_renderer();
    let character = character_with_skin(&renderer);
    let result = write_output(
        "/nonexistent_dir_xyz_eidolon_test/output.png",
        OutputIntent::Static {
            format: StaticFormat::Png,
            size: (100, 75),
        },
        |_: std::time::Duration| renderer.render(&character, &camera_default(), 100, 75),
    );
    match result {
        Ok(_) => panic!("Expected error when writing to nonexistent directory"),
        Err(e) => {
            let msg = e.to_string();
            assert!(
                msg.contains("failed to save image"),
                "Expected save error, got: {msg}"
            );
        }
    }
}

#[test]
fn depth_texture_cache_hit_on_repeated_same_dimensions() {
    // First render allocates depth texture. Second render with same
    // dimensions must reuse the cached depth texture (cache hit path).
    let renderer = make_renderer();
    let character = character_with_skin(&renderer);
    let size = (200, 150);
    let cam = camera_default();

    let img1 = renderer
        .render(&character, &cam, size.0, size.1)
        .expect("First render failed");
    let img2 = renderer
        .render(&character, &cam, size.0, size.1)
        .expect("Second render (cache-hit) failed");

    assert_eq!(img1.width(), size.0);
    assert_eq!(img2.width(), size.0);
    assert_eq!(img1.height(), size.1);
    assert_eq!(img2.height(), size.1);
}

#[test]
fn model_switching_slim_and_classic_in_same_renderer() {
    let renderer = make_renderer();
    let body = renderer
        .load_body(&resource_str("bingling_sama.png"), SkinType::Classic)
        .expect("Failed to load body");
    let cam = camera_default();
    let mut character = Character::from_body(body);

    // Slim
    character
        .body_mut()
        .expect("character should have a body")
        .set_skin_type(SkinType::Slim);
    renderer
        .render(&character, &cam, 200, 150)
        .expect("Slim render failed");

    // Classic
    character
        .body_mut()
        .expect("character should have a body")
        .set_skin_type(SkinType::Classic);
    renderer
        .render(&character, &cam, 200, 150)
        .expect("Classic render failed");

    // Back to Slim
    character
        .body_mut()
        .expect("character should have a body")
        .set_skin_type(SkinType::Slim);
    renderer
        .render(&character, &cam, 200, 150)
        .expect("Slim re-render failed");
}

#[test]
fn render_all_posture_presets_with_both_skin_types() {
    let renderer = make_renderer();
    let body = renderer
        .load_body(&resource_str("bingling_sama.png"), SkinType::Classic)
        .expect("Failed to load body");
    let cam = camera_default();
    let postures = [
        DefaultPostures::STAND,
        DefaultPostures::WAVE,
        DefaultPostures::WALKING,
        DefaultPostures::RUNNING,
    ];

    for skin_type in [SkinType::Classic, SkinType::Slim] {
        for (i, posture) in postures.iter().enumerate() {
            let mut character = Character::from_body(body.clone());
            character
                .body_mut()
                .expect("character should have a body")
                .set_skin_type(skin_type);
            character.posture = *posture;
            let img = renderer
                .render(&character, &cam, 160, 120)
                .unwrap_or_else(|e| panic!("render failed for {:?} posture {}: {e}", skin_type, i));
            assert!(
                img.width() > 0,
                "blank render for {:?} posture {}",
                skin_type,
                i
            );
        }
    }
}

#[test]
fn scene_multi_character_render_and_depth_occlusion() {
    let renderer = make_renderer();
    let steve_body = renderer
        .load_body(&resource_str("SSSSSteven.png"), SkinType::Classic)
        .expect("load Steve failed");
    let mut steve = Character::from_body(steve_body);
    // Camera eye is at z = -4 looking toward z = 0.
    // Smaller z is closer to the camera.
    steve.position = cgmath::Vector3::new(0.0, 0.0, -0.5);

    let alex_body = renderer
        .load_body(&resource_str("undefinedR2.png"), SkinType::Slim)
        .expect("load Alex failed");
    let mut alex = Character::from_body(alex_body);
    // Alex placed behind Steve (further along +Z axis from camera at -4)
    alex.position = cgmath::Vector3::new(0.0, 0.0, 0.5);

    let camera = camera_default();

    // Render Steve alone
    let steve_alone = renderer
        .render(&steve, &camera, 200, 200)
        .expect("render Steve alone failed");

    // Render Scene with Steve in front and Alex behind
    let scene = Scene::with_characters(vec![alex, steve.clone()], camera);
    let scene_image = renderer
        .render_scene(&scene, 200, 200)
        .expect("render scene failed");

    // Where Steve has opaque pixels in steve_alone, scene_image must match Steve's pixels exactly
    // because Steve in front occludes Alex behind him.
    let mut matching_steve_pixels = 0;
    for (p_alone, p_scene) in steve_alone.pixels().zip(scene_image.pixels()) {
        if p_alone[3] == 255 {
            assert_eq!(
                p_alone, p_scene,
                "Steve's front pixels should not be altered by Alex behind him"
            );
            matching_steve_pixels += 1;
        }
    }
    assert!(
        matching_steve_pixels > 500,
        "Expected hundreds of opaque Steve pixels to verify occlusion"
    );
}

#[test]
fn scene_auto_frame_keeps_spread_characters_inside_both_orientations() {
    let renderer = make_renderer();
    let mut left = Character::from_body(
        renderer
            .load_body(&resource_str("bingling_sama.png"), SkinType::Classic)
            .expect("load left body"),
    );
    left.position = cgmath::Vector3::new(-1.0, 0.0, 0.0);
    let mut right = Character::from_body(
        renderer
            .load_body(&resource_str("bingling_sama.png"), SkinType::Classic)
            .expect("load right body"),
    );
    right.position = cgmath::Vector3::new(1.0, 0.0, 0.0);

    let mut scene = Scene::with_characters(vec![left, right], Camera::default());

    // Frame with the actual output aspect and render at that size: both
    // orientations must keep every character strictly inside the canvas.
    scene.auto_frame_camera(60.0, 16.0 / 9.0);
    let landscape = renderer
        .render_scene(&scene, 1280, 720)
        .expect("landscape render");

    scene.auto_frame_camera(60.0, 600.0 / 1200.0);
    let portrait = renderer
        .render_scene(&scene, 600, 1200)
        .expect("portrait render");

    for (name, image) in [("landscape", landscape), ("portrait", portrait)] {
        assert!(
            image.pixels().filter(|pixel| pixel[3] > 32).count() > 2000,
            "{name}: expected visible character pixels"
        );
        assert!(
            !opaque_touches_border(&image),
            "{name}: characters are clipped by the image border"
        );
    }
}

fn opaque_touches_border(image: &image::RgbaImage) -> bool {
    let (width, height) = image.dimensions();
    let rows = [0, height - 1];
    let cols = [0, width - 1];
    image
        .enumerate_pixels()
        .filter(|(_, _, pixel)| pixel[3] > 32)
        .any(|(x, y, _)| rows.contains(&y) || cols.contains(&x))
}

#[test]
fn scene_model_hybrid_classic_and_slim() {
    let renderer = make_renderer();
    let classic_body = renderer
        .load_body(&resource_str("SSSSSteven.png"), SkinType::Classic)
        .expect("load classic body failed");
    let mut classic_char = Character::from_body(classic_body);
    classic_char.position = cgmath::Vector3::new(-0.8, 0.0, 0.0);

    let slim_body = renderer
        .load_body(&resource_str("undefinedR2.png"), SkinType::Slim)
        .expect("load slim body failed");
    let mut slim_char = Character::from_body(slim_body);
    slim_char.position = cgmath::Vector3::new(0.8, 0.0, 0.0);

    let camera = Camera {
        yaw: 180.0,
        pitch: 90.0,
        scale: 0.8,
        target: [0.0, 1.0, 0.0],
        projection: Default::default(),
    };
    let scene = Scene::with_characters(vec![classic_char, slim_char], camera);
    let image = renderer
        .render_scene(&scene, 400, 300)
        .expect("render hybrid scene failed");

    assert_eq!(image.width(), 400);
    assert_eq!(image.height(), 300);
    let non_blank = image.pixels().any(|p| p[3] > 0);
    assert!(non_blank, "Render output should not be blank");
}

#[test]
fn scene_equipment_diversity() {
    let renderer = make_renderer();
    let b1 = renderer
        .load_body(&resource_str("SSSSSteven.png"), SkinType::Classic)
        .unwrap();
    let mut c1 = Character::from_body(b1);
    c1.position = cgmath::Vector3::new(-1.2, 0.0, 0.0);
    let cape_atlas = renderer
        .load_back_equipment_atlas(&resource_str("Turtle_Cape.png"))
        .unwrap();
    c1.equip(BackEquipment::new(cape_atlas, BackEquipmentKind::Cape));

    let b2 = renderer
        .load_body(&resource_str("undefinedR2.png"), SkinType::Slim)
        .unwrap();
    let mut c2 = Character::from_body(b2);
    c2.position = cgmath::Vector3::new(0.0, 0.0, 0.0);
    let elytra_atlas = renderer
        .load_back_equipment_atlas(&resource_str("Turtle_Cape.png"))
        .unwrap();
    c2.equip(BackEquipment::new(elytra_atlas, BackEquipmentKind::Elytra));

    let b3 = renderer
        .load_body(&resource_str("bingling_sama.png"), SkinType::Classic)
        .unwrap();
    let mut c3 = Character::from_body(b3);
    c3.position = cgmath::Vector3::new(1.2, 0.0, 0.0);

    let scene = Scene::with_characters(
        vec![c1, c2, c3],
        Camera {
            yaw: 180.0,
            pitch: 90.0,
            scale: 0.6,
            target: [0.0, 1.0, 0.0],
            projection: Default::default(),
        },
    );
    let image = renderer
        .render_scene(&scene, 400, 300)
        .expect("render diverse equipment scene failed");
    assert!(image.pixels().any(|p| p[3] > 0));
}

#[test]
fn scene_buffer_scaling_and_chunking() {
    let renderer = make_renderer();
    let body = renderer
        .load_body(&resource_str("bingling_sama.png"), SkinType::Classic)
        .unwrap();

    for count in [1, 2, 8, 16, 17] {
        let mut characters = Vec::with_capacity(count);
        for i in 0..count {
            let mut c = Character::from_body(body.clone());
            c.position = cgmath::Vector3::new((i as f32) * 0.2, 0.0, 0.0);
            characters.push(c);
        }
        let scene = Scene::with_characters(
            characters,
            Camera {
                yaw: 180.0,
                pitch: 90.0,
                scale: 0.5,
                target: [0.0, 1.0, 0.0],
                projection: Default::default(),
            },
        );
        let image = renderer
            .render_scene(&scene, 200, 150)
            .unwrap_or_else(|e| panic!("failed to render scene with {count} characters: {e}"));
        assert!(image.pixels().any(|p| p[3] > 0));
    }
}

#[test]
fn scene_multi_nametag_rendering() {
    let renderer = make_renderer();
    // Character in front (smaller z in this coordinate system)
    let b1 = renderer
        .load_body(&resource_str("SSSSSteven.png"), SkinType::Classic)
        .unwrap();
    let mut c1 = Character::from_body(b1);
    c1.position = cgmath::Vector3::new(0.0, 0.0, -1.0);
    c1.nametag = Some("Front".to_owned());
    c1.nametag_see_through = true;

    // Character behind with nametag occluded by front character's body
    let b2 = renderer
        .load_body(&resource_str("undefinedR2.png"), SkinType::Slim)
        .unwrap();
    let mut c2 = Character::from_body(b2);
    // Positioned behind c1 such that c2's nametag is occluded by c1's head/nametag
    c2.position = cgmath::Vector3::new(0.0, -0.5, 0.5);
    c2.nametag = Some("Behind".to_owned());
    c2.nametag_see_through = true;

    let scene_with_see_through = Scene::with_characters(
        vec![c1.clone(), c2.clone()],
        Camera {
            yaw: 180.0,
            pitch: 90.0,
            scale: 1.0,
            target: [0.0, 1.0, 0.0],
            projection: Default::default(),
        },
    );
    let img_see_through = renderer
        .render_scene(&scene_with_see_through, 400, 300)
        .expect("render see-through nametag scene failed");

    // Now turn off see-through on the behind character
    c2.nametag_see_through = false;
    let scene_no_see_through = Scene::with_characters(
        vec![c1, c2],
        Camera {
            yaw: 180.0,
            pitch: 90.0,
            scale: 1.0,
            target: [0.0, 1.0, 0.0],
            projection: Default::default(),
        },
    );
    let img_no_see_through = renderer
        .render_scene(&scene_no_see_through, 400, 300)
        .expect("render no see-through nametag scene failed");

    // With see-through enabled, the occluded pixels should render at reduced alpha,
    // producing different composite pixel values than when see-through is disabled.
    let diff_count = img_see_through
        .pixels()
        .zip(img_no_see_through.pixels())
        .filter(|(p1, p2)| p1 != p2)
        .count();
    assert!(
        diff_count > 0,
        "occluded nametag with see-through enabled must render differently than with see-through disabled"
    );
}
