use std::path::{Path, PathBuf};

use eidolon_core::check::{self, CheckKind, CheckOptions, Report, Severity};
use eidolon_core::error::{EidolonError, ErrorKind};
use eidolon_core::{
    output::{write_output, AnimationFormat, OutputIntent},
    renderer::Renderer,
};
use log::info;
use winit::dpi::PhysicalSize;
use winit::event_loop::EventLoop;

use crate::args::{resolve_render_output, RenderAnimationArgs, SceneArgs, ViewportArgs};
use crate::preview::PreviewApp;
use crate::scene::load_scene;

/// Translate an [`EidolonError`] into the CLI process exit code, from the single error-mapping
/// table shared by every entry point.
pub fn exit_code(error: &EidolonError) -> u8 {
    exit_code_kind(error.kind())
}

fn exit_code_kind(kind: ErrorKind) -> u8 {
    match kind {
        ErrorKind::InvalidValue
        | ErrorKind::Texture
        | ErrorKind::Conversion
        | ErrorKind::NotFound
        | ErrorKind::Image => 2,
        ErrorKind::InvalidState => 1,
        ErrorKind::Io | ErrorKind::InvalidPath => 3,
        ErrorKind::Gpu | ErrorKind::Surface | ErrorKind::Model => 4,
        ErrorKind::Output => 5,
    }
}

pub fn run_render(
    skin: Option<String>,
    scene_config: Option<PathBuf>,
    output: Option<String>,
    viewport: ViewportArgs,
    scene: SceneArgs,
    animation: RenderAnimationArgs,
) -> Result<(), EidolonError> {
    // The positional `skin` is never reused as the output path, even when `--scene-config` is
    // given: only `-o/--output` (or the documented default) names the output. This stops
    // `render --scene-config cfg.toml skin.png` from overwriting the source skin.
    let output = resolve_render_output(output, &viewport, &animation)?;

    // Reject output paths that attempt directory traversal.
    if Path::new(&output)
        .components()
        .any(|c| matches!(c, std::path::Component::ParentDir))
    {
        return Err(EidolonError::invalid_path(
            "output path must not contain '..' (directory traversal)",
        ));
    }

    let output_path = PathBuf::from(&output);
    if animation.animate {
        // Reject an unsupported extension before doing any work.
        AnimationFormat::from_path(&output_path)?;
    }

    let size = viewport.size();
    info!("Minecraft skin renderer");

    info!("Creating renderer...");
    let renderer = Renderer::new()?;
    info!("Renderer ready");

    info!("Loading scene...");
    let mut loaded = load_scene(
        &renderer,
        skin.as_deref(),
        scene_config.as_deref(),
        &scene,
        size,
        viewport.explicit(),
    )?;
    info!("Scene loaded with {} characters", loaded.scene.len());

    // The merged viewport (scene-config size with any single-sided --width/--height override) is
    // the authoritative output size; `viewport.size()` above only supplied the default/skin case.
    let size = loaded.viewport;
    info!("Output: {} ({}x{})", output, size.0, size.1);

    let output_intent = if animation.animate {
        OutputIntent::animation_from_path(
            &output_path,
            loaded.scene.cycle_duration(),
            animation.fps,
            animation.speed,
            animation.loop_count,
            size,
        )?
    } else {
        OutputIntent::static_from_path(&output_path, size)
    };

    info!("Rendering...");
    let written = write_output(&output_path, output_intent, |time| {
        loaded.pose_at(time);
        renderer.render_scene(&loaded.scene, size.0, size.1)
    })?;
    info!("Done. Saved: {}", written.display());
    Ok(())
}

pub fn run_preview(
    skin: Option<String>,
    scene_config: Option<PathBuf>,
    viewport: ViewportArgs,
    scene: SceneArgs,
    transparent: bool,
) -> Result<(), EidolonError> {
    let event_loop = EventLoop::new()
        .map_err(|e| EidolonError::gpu(format!("failed to create event loop: {e}")))?;
    let size = crate::scene::preview_initial_size(scene_config.as_deref(), &viewport)?;
    let initial_size = PhysicalSize::new(size.0, size.1);
    let mut app = PreviewApp::new(
        skin,
        scene_config,
        scene,
        initial_size,
        viewport.explicit(),
        transparent,
    );
    event_loop
        .run_app(&mut app)
        .map_err(|e| EidolonError::gpu(format!("failed to run preview event loop: {e}")))?;
    app.finish()
}

pub fn run_convert(input: PathBuf, output: PathBuf) -> Result<(), EidolonError> {
    eidolon_core::classifier::convert_skin_file(&input, &output)?;
    info!("Conversion OK. Double-layer skin saved to: {:?}", output);
    Ok(())
}

pub fn run_identify(texture: PathBuf, json: bool) -> Result<(), EidolonError> {
    let bytes = std::fs::read(&texture).map_err(|e| {
        EidolonError::Io(std::io::Error::new(
            e.kind(),
            format!("failed to read '{}': {}", texture.display(), e),
        ))
    })?;
    let report = eidolon_core::classifier::inspect_texture(&bytes)?;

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
            log::error!("Failed to read '{}': {}", texture.display(), e);
            return 2;
        }
    };

    let report = match check::check_bytes(&bytes, kind, &opts) {
        Ok(report) => report,
        Err(e) => {
            log::error!("Failed to decode '{}': {}", texture.display(), e);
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
    use clap::Parser;
    use eidolon_core::check::{CheckOptions, PixelRef, Severity as CheckSeverity};
    use eidolon_core::error::SurfaceError;

    fn sample_path(name: &str) -> PathBuf {
        PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/../../resources/")).join(name)
    }

    // ── exit code mapping ──

    #[test]
    fn exit_codes_follow_the_shared_mapping_table() {
        // `EidolonError::Image` also maps to 2, but the `image` crate is not a direct CLI
        // dependency, so that variant is exercised through `ErrorKind::Image` below.
        let cases: [(EidolonError, u8); 11] = [
            (EidolonError::invalid_value("bad"), 2),
            (EidolonError::texture("decode failed"), 2),
            (EidolonError::conversion("bad aspect"), 2),
            (EidolonError::not_found("character 3"), 2),
            (EidolonError::invalid_state("no characters"), 1),
            (EidolonError::Io(std::io::Error::other("io")), 3),
            (EidolonError::invalid_path("nul byte"), 3),
            (EidolonError::gpu("no adapter"), 4),
            (EidolonError::Surface(SurfaceError::Lost), 4),
            (EidolonError::model("missing part"), 4),
            (EidolonError::output("write failed"), 5),
        ];
        for (error, expected) in cases {
            assert_eq!(exit_code(&error), expected, "{error}");
        }
        // The image kind (decode failures) is an input error, like texture/conversion.
        assert_eq!(exit_code_kind(ErrorKind::Image), 2);
    }

    #[test]
    fn exit_codes_match_the_contract_fixture() {
        let text = std::fs::read_to_string(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../tests/contract/errors.json"
        ))
        .expect("read errors.json");
        let table: serde_json::Value = serde_json::from_str(&text).expect("parse errors.json");
        for kind in ErrorKind::ALL {
            let expected = table[kind.as_str()]["cli_exit_code"].as_u64().unwrap() as u8;
            assert_eq!(
                exit_code_kind(kind),
                expected,
                "{}: cli_exit_code drifted",
                kind.as_str()
            );
        }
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

    // ── render uses the merged viewport for output size ──

    /// Parse the `render` subcommand flags and return the pieces `run_render` consumes.
    fn render_args(
        flags: &[&str],
    ) -> (
        Option<String>,
        Option<PathBuf>,
        Option<String>,
        ViewportArgs,
        SceneArgs,
        RenderAnimationArgs,
    ) {
        let argv = std::iter::once("eidolon")
            .chain(std::iter::once("render"))
            .chain(flags.iter().copied());
        let args = crate::args::Args::try_parse_from(argv).expect("render flags should parse");
        match args.command {
            crate::args::Command::Render {
                skin,
                scene_config,
                output,
                output_flag,
                viewport,
                scene,
                animation,
            } => (
                skin,
                scene_config,
                output.or(output_flag),
                viewport,
                scene,
                animation,
            ),
            _ => panic!("Expected Render"),
        }
    }

    /// Write a scene config with `viewport` and one character using the bundled skin, then render
    /// it and return the written PNG's pixel dimensions.
    fn render_config_dimensions(viewport: (u32, u32), flags: &[&str]) -> (u32, u32) {
        let texture = sample_path("bingling_sama.png");
        let config = serde_json::json!({
            "viewport": { "width": viewport.0, "height": viewport.1 },
            "characters": [{
                "texture": texture.to_string_lossy(),
                "skinType": "classic",
                "animation": "idle",
                "loopMode": "loop",
                "visibility": {
                    "head": { "inner": true, "outer": true },
                    "body": { "inner": true, "outer": true },
                    "rightArm": { "inner": true, "outer": true },
                    "leftArm": { "inner": true, "outer": true },
                    "rightLeg": { "inner": true, "outer": true },
                    "leftLeg": { "inner": true, "outer": true }
                },
                "position": [0.0, 0.0, 0.0],
                "rotation": [0.0, 0.0, 0.0]
            }]
        });
        let config_path = std::env::temp_dir().join(format!(
            "eidolon-render-{}-{:?}.json",
            std::process::id(),
            std::thread::current().id()
        ));
        let output_path = std::env::temp_dir().join(format!(
            "eidolon-render-{}-{:?}.png",
            std::process::id(),
            std::thread::current().id()
        ));
        std::fs::write(&config_path, config.to_string()).expect("write config");

        let mut argv = vec!["--scene-config"];
        argv.push(config_path.to_str().unwrap());
        argv.push("-o");
        argv.push(output_path.to_str().unwrap());
        argv.extend(flags);
        let (skin, scene_config, output, viewport, scene, animation) = render_args(&argv[..]);

        let result = run_render(skin, scene_config, output, viewport, scene, animation);

        let _ = std::fs::remove_file(&config_path);
        let dims = image::open(&output_path)
            .unwrap_or_else(|e| panic!("read output {}: {e}", output_path.display()))
            .into_rgba8()
            .dimensions();
        let _ = std::fs::remove_file(&output_path);
        result.expect("render should succeed");
        dims
    }

    #[test]
    fn render_output_matches_merged_viewport() {
        // No size flags: the config's own size wins (previously written as the 800×600 default).
        assert_eq!(render_config_dimensions((300, 200), &[]), (300, 200));
        // Single-sided overrides keep the other config side.
        assert_eq!(
            render_config_dimensions((300, 200), &["--width", "400"]),
            (400, 200)
        );
        assert_eq!(
            render_config_dimensions((300, 200), &["--height", "240"]),
            (300, 240)
        );
    }

    #[test]
    fn render_static_allows_config_over_animation_dimension() {
        // A static image is not bound by the 2048 animation limit: a 2049-wide config renders at
        // its own size.
        assert_eq!(render_config_dimensions((2049, 200), &[]), (2049, 200));
    }

    #[test]
    fn render_animation_rejects_config_over_animation_dimension() {
        // The same 2049-wide config must be rejected for an animated render, and rejected before
        // any frame is produced (the merged size, not the 800×600 default, is what trips it).
        let texture = sample_path("bingling_sama.png");
        let config = serde_json::json!({
            "viewport": { "width": 2049, "height": 200 },
            "characters": [{
                "texture": texture.to_string_lossy(),
                "skinType": "classic",
                "animation": "walk",
                "loopMode": "loop",
                "visibility": {
                    "head": { "inner": true, "outer": true },
                    "body": { "inner": true, "outer": true },
                    "rightArm": { "inner": true, "outer": true },
                    "leftArm": { "inner": true, "outer": true },
                    "rightLeg": { "inner": true, "outer": true },
                    "leftLeg": { "inner": true, "outer": true }
                },
                "position": [0.0, 0.0, 0.0],
                "rotation": [0.0, 0.0, 0.0]
            }]
        });
        let config_path = std::env::temp_dir().join(format!(
            "eidolon-render-anim-{}-{:?}.json",
            std::process::id(),
            std::thread::current().id()
        ));
        let output_path = std::env::temp_dir().join(format!(
            "eidolon-render-anim-{}-{:?}.webp",
            std::process::id(),
            std::thread::current().id()
        ));
        std::fs::write(&config_path, config.to_string()).expect("write config");

        let (skin, scene_config, output, viewport, scene, animation) = render_args(&[
            "--scene-config",
            config_path.to_str().unwrap(),
            "-o",
            output_path.to_str().unwrap(),
            "--animate",
        ]);

        let result = run_render(skin, scene_config, output, viewport, scene, animation);

        let _ = std::fs::remove_file(&config_path);
        let _ = std::fs::remove_file(&output_path);
        let error = result.expect_err("animated 2049-wide render must be rejected");
        assert!(
            error.to_string().contains("2048"),
            "error should mention the animation limit, got: {error}"
        );
    }
}
