//! Eidolon library usage example.
//!
//! Renders a skin with posture/format/skin-type/back-equipment combinations to show
//! the public API.  Run with `cargo run` from this directory, or from the
//! repo root with `cargo run -p eidolon-example`.
//!
//! Output lands in `examples/rust/out/`.

use std::path::Path;

use eidolon_core::{
    back_equipment::{BackEquipment, BackEquipmentKind},
    camera::Camera,
    character::{Character, DefaultPostures, SkinType},
    error::EidolonError,
    output::{write_output, OutputIntent, StaticFormat},
    renderer::Renderer,
    visibility::BodyPartId,
};

/// A camera built from the default and a few explicit framing fields, without
/// constructing a `Camera` literal.
fn camera(yaw: f32, pitch: f32, scale: f32) -> Camera {
    let mut camera = Camera::default();
    camera.yaw = yaw;
    camera.pitch = pitch;
    camera.scale = scale;
    camera
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    env_logger::init();

    let out_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("out");
    std::fs::create_dir_all(&out_dir)?;

    // ── one-time setup: create renderer + load skin ──────────────────
    let renderer = Renderer::new()?;
    let body = renderer.load_body_from_memory(
        include_bytes!("../../../resources/bingling_sama.png"),
        SkinType::Classic,
    )?;
    let back_equipment_atlas = renderer.load_back_equipment_atlas_from_memory(
        include_bytes!("../../../resources/Turtle_Cape.png"),
    )?;

    // ── helper: render + save ────────────────────────────────────────
    let save = |name: &str, character: &Character, camera: &Camera, format: StaticFormat| {
        let path = out_dir.join(name);
        let written = write_output(
            &path,
            OutputIntent::Static {
                format,
                size: (800, 600),
            },
            |_: std::time::Duration| renderer.render(character, camera, 800, 600),
        )?;
        println!("  -> {}", written.display());
        Ok::<(), EidolonError>(())
    };

    // ── default camera ───────────────────────────────────────────────
    let default_cam = Camera::default();

    // ── 1. classic + stand (PNG) ─────────────────────────────────────
    println!("classic-stand");
    let mut character = Character::from_body(body);
    character.posture = DefaultPostures::STAND;
    save(
        "classic-stand.png",
        &character,
        &default_cam,
        StaticFormat::Png,
    )?;

    // ── visibility controls ───────────────────────────────────────────
    println!("classic-no-outer");
    character.body_visibility.set_outer_layers(false);
    save(
        "classic-no-outer.png",
        &character,
        &default_cam,
        StaticFormat::Png,
    )?;

    println!("head-only");
    character.body_visibility.set_all(false);
    character
        .body_visibility
        .set_part(BodyPartId::Head, true, true);
    save("head-only.png", &character, &default_cam, StaticFormat::Png)?;
    character.body_visibility.set_all(true);

    // ── 2. classic + wave (WebP) ─────────────────────────────────────
    println!("classic-wave");
    character.posture = DefaultPostures::WAVE;
    save(
        "classic-wave.webp",
        &character,
        &default_cam,
        StaticFormat::WebP,
    )?;

    // ── 3. slim + walking, angled camera ─────────────────────────────
    println!("slim-walking");
    character
        .body_mut()
        .expect("character has a body")
        .set_skin_type(SkinType::Slim);
    character.posture = DefaultPostures::WALKING;
    save(
        "slim-walking.png",
        &character,
        &camera(200.0, 95.0, 1.2),
        StaticFormat::Png,
    )?;

    // ── 4. slim + running, zoomed out ────────────────────────────────
    println!("slim-running");
    character.posture = DefaultPostures::RUNNING;
    save(
        "slim-running.png",
        &character,
        &camera(160.0, 85.0, 0.8),
        StaticFormat::Png,
    )?;

    // ── 5. slim + running + cape, rear camera ────────────────────────
    println!("slim-running-cape");
    character.equip(BackEquipment::new(
        back_equipment_atlas,
        BackEquipmentKind::Cape,
    ));
    save(
        "slim-running-cape.png",
        &character,
        &camera(0.0, 90.0, 0.9),
        StaticFormat::Png,
    )?;

    // ── 6. custom posture (per-joint, set on a Default posture) ──────
    println!("custom-posture");
    character.posture = DefaultPostures::STAND;
    character.posture.head_yaw = 30.0;
    character.posture.head_pitch = -10.0;
    character.posture.left_arm_roll = 45.0;
    character.posture.left_arm_pitch = -90.0;
    character.posture.right_arm_roll = -45.0;
    character.posture.right_arm_pitch = 90.0;
    character.posture.left_leg_pitch = 20.0;
    character.posture.right_leg_pitch = -20.0;
    save(
        "custom-posture.png",
        &character,
        &camera(180.0, 90.0, 1.0),
        StaticFormat::Png,
    )?;

    // -- 7. elytra, rear camera ---------------------------------------
    println!("slim-elytra");
    character
        .back_equipment_mut()
        .expect("character has back equipment")
        .set_kind(BackEquipmentKind::Elytra);
    character.posture = DefaultPostures::FLYING;
    save(
        "slim-elytra.png",
        &character,
        &camera(0.0, 90.0, 1.0),
        StaticFormat::Png,
    )?;

    println!("\nDone — {} images in {}", 9, out_dir.display());
    Ok(())
}
