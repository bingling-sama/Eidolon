use std::path::{Path, PathBuf};

use eidolon_core::check::{self, CheckKind, CheckOptions, Report, Severity};
use eidolon_core::{
    assets::RawSkin,
    output::{write_output, OutputIntent},
    renderer::Renderer,
};
use log::{error, info};
use winit::dpi::PhysicalSize;
use winit::event_loop::EventLoop;

use crate::args::{resolve_render_output, RenderAnimationArgs, SceneArgs, ViewportArgs};
use crate::preview::{PreviewApp, PreviewInteraction, PreviewPlayback};
use crate::scene::{
    apply_posture_overrides, background_from_scene_args, load_character, load_scene_from_config,
    scene_state_and_camera_from_scene, CameraOverrides, PostureOverrides,
};

pub fn run_render(
    skin: Option<String>,
    scene_config: Option<PathBuf>,
    output: Option<String>,
    viewport: ViewportArgs,
    scene: SceneArgs,
    animation: RenderAnimationArgs,
) -> Result<(), Box<dyn std::error::Error>> {
    let effective_output = if scene_config.is_some() && output.is_none() && skin.is_some() {
        skin.clone()
    } else {
        output
    };

    let output = match resolve_render_output(effective_output, &viewport, &animation) {
        Ok(resolved) => resolved,
        Err(message) => {
            error!("{message}");
            return Err(message.into());
        }
    };

    // Reject output paths that attempt directory traversal.
    if Path::new(&output)
        .components()
        .any(|c| matches!(c, std::path::Component::ParentDir))
    {
        error!("Output path must not contain '..' components");
        return Err(Box::from(
            "output path must not contain '..' (directory traversal)",
        ));
    }

    let output_path = PathBuf::from(&output);
    let output_intent = if animation.animate {
        OutputIntent::animation_from_path(
            &output_path,
            scene.posture.animation_preset(),
            animation.fps,
            animation.speed,
            animation.loop_count,
            (viewport.width, viewport.height),
        )?
    } else {
        OutputIntent::static_from_path(&output_path, (viewport.width, viewport.height))
    };

    info!("Minecraft skin renderer");
    info!(
        "Output: {} ({}x{})",
        output, viewport.width, viewport.height
    );

    info!("Creating renderer...");
    let renderer = Renderer::new()?;
    info!("Renderer ready");

    if let Some(config_path) = scene_config {
        if animation.animate {
            return Err(Box::from(
                "--animate is currently only supported for single-character skin rendering",
            ));
        }

        info!("Loading scene from config: {}", config_path.display());
        let mut loaded_scene = load_scene_from_config(
            &renderer,
            config_path,
            CameraOverrides::from(&scene),
            (viewport.width, viewport.height),
        )?;
        info!(
            "Scene loaded with {} characters",
            loaded_scene.characters.len()
        );

        // Explicit CLI background flags override the config's background (camera-flags
        // precedence is applied the same way inside `load_scene_from_config`).
        if scene.background_image.is_some() || scene.panorama.is_some() {
            loaded_scene.background = background_from_scene_args(&renderer, &scene)?;
        }

        info!("Rendering scene...");
        let mut frame_producer =
            |_time| renderer.render_scene(&loaded_scene, viewport.width, viewport.height);
        let written = write_output(&output_path, output_intent, &mut frame_producer)?;
        info!("Done. Saved: {}", written.display());
        return Ok(());
    }

    let skin = skin.ok_or_else(|| {
        error!("Skin path or --scene-config must be provided");
        "skin path or --scene-config must be provided"
    })?;

    info!("Skin: {}", skin);
    info!("Loading character resources");
    let (mut character, camera) = load_character(&renderer, &skin, &scene)?;
    info!("Character resources loaded");

    info!("Loading background resources");
    let background = background_from_scene_args(&renderer, &scene)?;

    info!("Rendering...");
    let mut frame_producer = |time| {
        if animation.animate {
            let sampled = scene.posture.animation_preset().sample(time);
            character.posture = apply_posture_overrides(sampled, &scene);
        }
        let frame_scene = eidolon_core::scene::Scene::with_characters_and_background(
            vec![character.clone()],
            camera,
            background.clone(),
        );
        renderer.render_scene(&frame_scene, viewport.width, viewport.height)
    };
    let written = write_output(&output_path, output_intent, &mut frame_producer)?;
    info!("Done. Saved: {}", written.display());
    Ok(())
}

pub fn run_preview(
    skin: Option<String>,
    scene_config: Option<PathBuf>,
    viewport: ViewportArgs,
    scene: SceneArgs,
    transparent: bool,
) -> Result<(), Box<dyn std::error::Error>> {
    let (scene_state, camera) = scene_state_and_camera_from_scene(&scene);
    let posture_overrides = PostureOverrides::from(&scene);
    let playback = PreviewPlayback::from_posture(scene.posture);

    let event_loop = EventLoop::new()?;
    let mut app = PreviewApp {
        renderer: None,
        window: None,
        character: None,
        scene: None,
        scene_config_path: scene_config,
        camera_overrides: CameraOverrides::from(&scene),
        scene_state,
        camera,
        texture_path: skin,
        cape_atlas_path: scene.cape,
        elytra_atlas_path: scene.elytra,
        background_image_path: scene.background_image,
        panorama_path: scene.panorama,
        background_fit: scene.background_fit.into(),
        background: None,
        initial_size: PhysicalSize::new(viewport.width, viewport.height),
        transparent,
        #[cfg(windows)]
        composition: None,
        interaction: PreviewInteraction::default(),
        playback,
        posture_overrides,
    };
    event_loop.run_app(&mut app)?;

    Ok(())
}

pub fn run_convert(input: PathBuf, output: PathBuf) -> Result<(), Box<dyn std::error::Error>> {
    match RawSkin::convert_file(&input, &output) {
        Ok(()) => {
            info!("Conversion OK. Double-layer skin saved to: {:?}", output);
            Ok(())
        }
        Err(e) => {
            error!("Conversion failed: {}", e);
            Err(Box::new(std::io::Error::other(e.to_string())))
        }
    }
}

pub fn run_identify(texture: PathBuf, json: bool) -> Result<(), Box<dyn std::error::Error>> {
    let bytes = std::fs::read(&texture).map_err(|e| {
        Box::new(std::io::Error::new(
            std::io::ErrorKind::NotFound,
            format!("failed to read '{}': {}", texture.display(), e),
        )) as Box<dyn std::error::Error>
    })?;
    let report = eidolon_core::classifier::inspect_texture(&bytes).map_err(|e| {
        Box::new(std::io::Error::other(e.to_string())) as Box<dyn std::error::Error>
    })?;

    if json {
        println!(
            "{{\n  \"kind\": \"{}\",\n  \"width\": {},\n  \"height\": {},\n  \"hd_scale\": {},\n  \"is_hd\": {},\n  \"can_auto_upgrade\": {},\n  \"description\": \"{}\"\n}}",
            report.kind.as_str(),
            report.width,
            report.height,
            report.hd_scale,
            report.is_hd,
            report.can_auto_upgrade,
            report.description
        );
    } else {
        println!("File: {}", texture.display());
        println!("Kind: {}", report.kind.as_str());
        println!("Dimensions: {}x{}", report.width, report.height);
        println!("HD: {} (scale {}x)", report.is_hd, report.hd_scale);
        println!("Auto-upgradeable: {}", report.can_auto_upgrade);
        println!("Description: {}", report.description);
    }
    Ok(())
}

/// Run the `check` subcommand and return its process exit code:
/// `0` clean, `1` findings (errors, or warnings with `--strict`),
/// `2` argument/read/decode failures.
pub fn run_check(
    texture: PathBuf,
    kind: CheckKind,
    json: bool,
    strict: bool,
    ignore: Vec<String>,
    level: Option<Severity>,
) -> u8 {
    let opts = CheckOptions {
        min_level: level.unwrap_or(Severity::Info),
        ignore,
    };

    let bytes = match std::fs::read(&texture) {
        Ok(bytes) => bytes,
        Err(e) => {
            error!("Failed to read '{}': {}", texture.display(), e);
            return 2;
        }
    };

    let report = match check::check_bytes(&bytes, kind, &opts) {
        Ok(report) => report,
        Err(e) => {
            error!("Failed to decode '{}': {}", texture.display(), e);
            return 2;
        }
    };

    if json {
        println!("{}", report_to_json(&report));
    } else {
        print!("{}", report_to_text(&texture, &report, strict));
    }

    if report.is_clean(strict) {
        0
    } else {
        1
    }
}

/// Render a `check` report as the human-readable text format.
///
/// The `Result` line always reflects the complete judgment: `FAIL` when
/// errors are found, or when warnings are found under `strict`.
pub(crate) fn report_to_text(path: &Path, report: &Report, strict: bool) -> String {
    let mut out = String::new();
    out.push_str(&format!("File: {}\n", path.display()));
    out.push_str(&format!("Kind: {}\n", report.kind.as_str()));
    out.push_str(&format!("Dimensions: {}x{}\n", report.width, report.height));
    out.push_str(&format!("Scale: {}\n", report.scale));
    let verdict = if report.is_clean(strict) {
        "OK"
    } else {
        "FAIL"
    };
    out.push_str(&format!(
        "Result: {} ({} error, {} warn, {} info)\n",
        verdict, report.summary.error, report.summary.warn, report.summary.info
    ));
    for finding in &report.findings {
        out.push_str(&format!(
            "[{}] {}: {}\n",
            finding.severity.as_str(),
            finding.id,
            finding.message
        ));
    }
    out
}

/// Render a `check` report as the JSON output format.
pub(crate) fn report_to_json(report: &Report) -> String {
    let findings: Vec<serde_json::Value> = report
        .findings
        .iter()
        .map(|f| {
            serde_json::json!({
                "id": f.id,
                "severity": f.severity.as_str(),
                "region": f.region,
                "count": f.count,
                "first_pixel": f.first_pixel.map(|p| serde_json::json!({
                    "x": p.x, "y": p.y, "alpha": p.alpha,
                })),
                "message": f.message,
            })
        })
        .collect();
    let output = serde_json::json!({
        "kind": report.kind.as_str(),
        "width": report.width,
        "height": report.height,
        "scale": report.scale,
        "findings": findings,
        "summary": {
            "error": report.summary.error,
            "warn": report.summary.warn,
            "info": report.summary.info,
        },
    });
    serde_json::to_string_pretty(&output).expect("report serializes to JSON")
}

#[cfg(test)]
mod tests {
    use super::*;
    use eidolon_core::check::{CheckOptions, PixelRef, Severity as CheckSeverity};

    fn sample_path(name: &str) -> PathBuf {
        PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/../../resources/")).join(name)
    }

    // ── run_check exit codes against the acceptance-matrix samples ──

    #[test]
    fn check_exit_codes_match_the_acceptance_matrix() {
        // bingling_sama: only an info statement -> 0 (also with --strict).
        assert_eq!(
            run_check(
                sample_path("bingling_sama.png"),
                CheckKind::Classic,
                false,
                false,
                vec![],
                None
            ),
            0
        );
        assert_eq!(
            run_check(
                sample_path("bingling_sama.png"),
                CheckKind::Classic,
                false,
                true,
                vec![],
                None
            ),
            0
        );
        // undefinedR2: warnings only -> 0, but 1 with --strict.
        assert_eq!(
            run_check(
                sample_path("undefinedR2.png"),
                CheckKind::Classic,
                false,
                false,
                vec![],
                None
            ),
            0
        );
        assert_eq!(
            run_check(
                sample_path("undefinedR2.png"),
                CheckKind::Classic,
                false,
                true,
                vec![],
                None
            ),
            1
        );
        // SSSSSteven: error -> 1.
        assert_eq!(
            run_check(
                sample_path("SSSSSteven.png"),
                CheckKind::Classic,
                false,
                false,
                vec![],
                None
            ),
            1
        );
        // Turtle_Cape: only an info statement -> 0.
        assert_eq!(
            run_check(
                sample_path("Turtle_Cape.png"),
                CheckKind::Cape,
                false,
                false,
                vec![],
                None
            ),
            0
        );
        assert_eq!(
            run_check(
                sample_path("Turtle_Cape.png"),
                CheckKind::Cape,
                false,
                true,
                vec![],
                None
            ),
            0
        );
    }

    #[test]
    fn check_missing_file_exits_2() {
        assert_eq!(
            run_check(
                PathBuf::from("no/such/file.png"),
                CheckKind::Classic,
                false,
                false,
                vec![],
                None
            ),
            2
        );
    }

    #[test]
    fn check_undecodable_file_exits_2() {
        let dir = std::env::temp_dir().join("eidolon-cli-check-tests");
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("not-an-image.png");
        std::fs::write(&path, b"definitely not an image").unwrap();
        assert_eq!(
            run_check(path, CheckKind::Classic, false, false, vec![], None),
            2
        );
    }

    #[test]
    fn check_ignore_removes_the_offending_rule() {
        // Ignoring the only error makes SSSSSteven clean (non-strict).
        assert_eq!(
            run_check(
                sample_path("SSSSSteven.png"),
                CheckKind::Classic,
                false,
                false,
                vec!["skin.base_alpha_not_opaque".to_owned()],
                None,
            ),
            0
        );
        // Ignoring the warning additionally makes --strict pass.
        assert_eq!(
            run_check(
                sample_path("SSSSSteven.png"),
                CheckKind::Classic,
                false,
                true,
                vec![
                    "skin.base_alpha_not_opaque".to_owned(),
                    "skin.unused_uv_nontransparent".to_owned(),
                ],
                None,
            ),
            0
        );
    }

    // ── report formatting ──

    #[test]
    fn report_to_text_lists_header_result_and_findings() {
        let bytes = std::fs::read(sample_path("SSSSSteven.png")).unwrap();
        let report =
            check::check_bytes(&bytes, CheckKind::Classic, &CheckOptions::default()).unwrap();
        let text = report_to_text(Path::new("skin.png"), &report, false);
        assert!(text.starts_with("File: skin.png\nKind: classic\nDimensions: 64x32\nScale: 1\n"));
        assert!(text.contains("Result: FAIL (1 error, 1 warn, 1 info)\n"));
        assert!(text.contains("[error] skin.base_alpha_not_opaque: 3 pixel(s)"));
        assert!(text.contains("[warn] skin.unused_uv_nontransparent: 1 pixel(s)"));
        assert!(text.contains("[info] mc.base_alpha_rewritten: 355 pixel(s)"));
    }

    #[test]
    fn report_to_text_reflects_strict_warnings_in_the_verdict() {
        let bytes = std::fs::read(sample_path("undefinedR2.png")).unwrap();
        let report =
            check::check_bytes(&bytes, CheckKind::Classic, &CheckOptions::default()).unwrap();

        // Warnings only: OK without --strict, FAIL with --strict.
        let text = report_to_text(Path::new("skin.png"), &report, false);
        assert!(text.contains("Result: OK (0 error, 1 warn, 1 info)\n"));
        let text = report_to_text(Path::new("skin.png"), &report, true);
        assert!(text.contains("Result: FAIL (0 error, 1 warn, 1 info)\n"));
    }

    #[test]
    fn report_to_json_matches_the_contract_shape() {
        let bytes = std::fs::read(sample_path("Turtle_Cape.png")).unwrap();
        let report = check::check_bytes(&bytes, CheckKind::Cape, &CheckOptions::default()).unwrap();
        let json: serde_json::Value = serde_json::from_str(&report_to_json(&report)).unwrap();
        assert_eq!(json["kind"], "cape");
        assert_eq!(json["width"], 64);
        assert_eq!(json["height"], 32);
        assert_eq!(json["scale"], 1);
        assert_eq!(
            json["summary"],
            serde_json::json!({"error": 0, "warn": 0, "info": 1})
        );
        let finding = &json["findings"][0];
        assert_eq!(finding["id"], "atlas.elytra_region_present");
        assert_eq!(finding["severity"], "info");
        assert_eq!(finding["region"], "elytra");
        assert_eq!(finding["count"], 205);
        assert_eq!(
            finding["first_pixel"],
            serde_json::json!({"x": 34, "y": 2, "alpha": 255})
        );
    }

    #[test]
    fn report_to_json_first_pixel_is_null_when_absent() {
        // The region-empty finding has no matching pixel, so first_pixel is null.
        let report = Report {
            kind: CheckKind::Cape,
            width: 64,
            height: 32,
            scale: 1,
            findings: vec![eidolon_core::check::Finding {
                id: "cape.region_empty".to_owned(),
                severity: Severity::Warn,
                region: "cape".to_owned(),
                count: 0,
                first_pixel: None,
                message: "the cape region is entirely transparent".to_owned(),
            }],
            summary: eidolon_core::check::Summary {
                error: 0,
                warn: 1,
                info: 0,
            },
        };
        let json: serde_json::Value = serde_json::from_str(&report_to_json(&report)).unwrap();
        let finding = json["findings"]
            .as_array()
            .unwrap()
            .iter()
            .find(|f| f["id"] == "cape.region_empty")
            .expect("cape.region_empty finding");
        assert_eq!(finding["first_pixel"], serde_json::Value::Null);
    }

    #[test]
    fn level_filter_hides_findings_but_summary_stays_complete() {
        let bytes = std::fs::read(sample_path("SSSSSteven.png")).unwrap();
        let opts = CheckOptions::default().with_min_level(Severity::Warn);
        let report = check::check_bytes(&bytes, CheckKind::Classic, &opts).unwrap();
        assert_eq!(
            report.summary,
            eidolon_core::check::Summary {
                error: 1,
                warn: 1,
                info: 1
            }
        );
        let text = report_to_text(Path::new("skin.png"), &report, false);
        assert!(text.contains("Result: FAIL (1 error, 1 warn, 1 info)\n"));
        assert!(!text.contains("[info]"));
        let json: serde_json::Value = serde_json::from_str(&report_to_json(&report)).unwrap();
        assert_eq!(
            json["summary"],
            serde_json::json!({"error": 1, "warn": 1, "info": 1})
        );
        assert_eq!(json["findings"].as_array().unwrap().len(), 2);
    }

    #[test]
    fn first_pixel_round_trips_through_text_output() {
        let report = check::check_bytes(
            &std::fs::read(sample_path("undefinedR2.png")).unwrap(),
            CheckKind::Classic,
            &CheckOptions::default(),
        )
        .unwrap();
        let unused = report
            .findings
            .iter()
            .find(|f| f.id == "skin.unused_uv_nontransparent")
            .unwrap();
        assert_eq!(
            unused.first_pixel,
            Some(PixelRef {
                x: 56,
                y: 16,
                alpha: 255
            })
        );
        assert_eq!(unused.severity, CheckSeverity::Warn);
    }
}
