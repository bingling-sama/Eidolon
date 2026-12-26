use criterion::{criterion_group, criterion_main, BenchmarkId, Criterion};
use eidolon_core::{
    animation::AnimationPreset,
    back_equipment::{BackEquipment, BackEquipmentKind},
    camera::{Camera, Projection},
    character::{Character, SkinType},
    classifier::{inspect_image, inspect_texture},
    converter::single2double,
    output::{encode_static_image, write_output, AnimationFormat, OutputIntent, StaticFormat},
    renderer::Renderer,
};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::Duration;

// Duplicates `crates/core/tests/common/mod.rs` because benchmarks cannot import test-only helpers.
fn resource(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("resources")
        .join(name)
}

fn resource_str(name: &str) -> String {
    resource(name).to_string_lossy().into_owned()
}

static SHARED_RENDERER: OnceLock<Renderer> = OnceLock::new();

fn shared_renderer() -> &'static Renderer {
    SHARED_RENDERER.get_or_init(|| Renderer::new().expect("Failed to create renderer"))
}

/// RAII guard ensuring scratch directories are deleted on normal completion or on panic.
struct TempDirGuard {
    path: PathBuf,
}

impl TempDirGuard {
    fn new(prefix: &str) -> Self {
        let path = std::env::temp_dir().join(format!("{prefix}_{}", std::process::id()));
        fs::create_dir_all(&path).expect("Failed to create temporary benchmark directory");
        Self { path }
    }

    fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for TempDirGuard {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

/// Measures end-to-end `renderer.render()` latency across standard resolutions.
/// Note: includes GPU execution, synchronous readback, and output buffer allocation.
fn bench_render_resolutions(c: &mut Criterion) {
    let renderer = shared_renderer();
    let body = renderer
        .load_body(&resource_str("bingling_sama.png"), SkinType::Classic)
        .expect("Failed to load body");
    let character = Character::from_body(body);
    let camera = Camera {
        yaw: 180.0,
        pitch: 80.0,
        scale: 1.0,
        target: [0.0, 1.0, 0.0],
        projection: Default::default(),
    };

    let resolutions = [(128, 128), (400, 300), (800, 600), (1920, 1080)];

    let mut group = c.benchmark_group("render_resolution");
    // Reduce sample size to 20 so 1080p finishes reliably on software rasterizers (e.g. llvmpipe).
    group.sample_size(20);
    for &(w, h) in &resolutions {
        group.bench_with_input(
            BenchmarkId::new("render", format!("{w}x{h}")),
            &(w, h),
            |b, &(width, height)| {
                b.iter(|| {
                    renderer
                        .render(&character, &camera, width, height)
                        .expect("Render failed")
                });
            },
        );
    }
    group.finish();
}

fn bench_render_scenes(c: &mut Criterion) {
    let renderer = shared_renderer();
    let classic_body = renderer
        .load_body(&resource_str("bingling_sama.png"), SkinType::Classic)
        .expect("Failed to load classic body");
    let slim_body = renderer
        .load_body(&resource_str("undefinedR2.png"), SkinType::Slim)
        .expect("Failed to load slim body");
    let atlas = renderer
        .load_back_equipment_atlas(&resource_str("Turtle_Cape.png"))
        .expect("Failed to load cape atlas");

    let camera = Camera {
        yaw: 180.0,
        pitch: 80.0,
        scale: 1.0,
        target: [0.0, 1.0, 0.0],
        projection: Default::default(),
    };

    let char_classic = Character::from_body(classic_body.clone());
    let char_slim = Character::from_body(slim_body);

    let mut char_cape = Character::from_body(classic_body.clone());
    char_cape.equip(BackEquipment::new(atlas.clone(), BackEquipmentKind::Cape));

    let mut char_elytra = Character::from_body(classic_body.clone());
    char_elytra.equip(BackEquipment::new(atlas.clone(), BackEquipmentKind::Elytra));

    let mut char_nametag = Character::from_body(classic_body);
    char_nametag.nametag = Some("Steve".to_string());

    let char_standalone_cape =
        Character::from_back_equipment(BackEquipment::new(atlas.clone(), BackEquipmentKind::Cape));
    let char_standalone_elytra =
        Character::from_back_equipment(BackEquipment::new(atlas, BackEquipmentKind::Elytra));

    let scenes = [
        ("classic_body", &char_classic),
        ("slim_body", &char_slim),
        ("with_cape", &char_cape),
        ("with_elytra", &char_elytra),
        ("with_nametag", &char_nametag),
        ("standalone_cape", &char_standalone_cape),
        ("standalone_elytra", &char_standalone_elytra),
    ];

    let mut group = c.benchmark_group("render_scenes_800x600");
    for (name, ch) in scenes {
        group.bench_function(name, |b| {
            b.iter(|| {
                renderer
                    .render(ch, &camera, 800, 600)
                    .expect("Render failed")
            });
        });
    }
    group.finish();
}

fn bench_render_visibility_modes(c: &mut Criterion) {
    let renderer = shared_renderer();
    let body = renderer
        .load_body(&resource_str("bingling_sama.png"), SkinType::Classic)
        .expect("Failed to load body");
    let camera = Camera {
        yaw: 180.0,
        pitch: 80.0,
        scale: 1.0,
        target: [0.0, 1.0, 0.0],
        projection: Default::default(),
    };

    let mut outer_hidden = Character::from_body(body.clone());
    outer_hidden.body_visibility.set_outer_layers(false);
    let mut head_only = Character::from_body(body.clone());
    head_only.body_visibility.set_all(false);
    head_only.body_visibility.head.inner = true;
    head_only.body_visibility.head.outer = true;
    let mut all_hidden = Character::from_body(body);
    all_hidden.body_visibility.set_all(false);

    let cases = [
        (
            "all_visible",
            Character::from_body(
                renderer
                    .load_body(&resource_str("bingling_sama.png"), SkinType::Classic)
                    .expect("Failed to load baseline body"),
            ),
        ),
        ("outer_hidden", outer_hidden),
        ("head_only", head_only),
        ("all_hidden", all_hidden),
    ];
    let mut group = c.benchmark_group("render_visibility_800x600");
    for (name, character) in cases {
        group.bench_function(name, |b| {
            b.iter(|| {
                renderer
                    .render(&character, &camera, 800, 600)
                    .expect("Render failed")
            });
        });
    }
    group.finish();
}

fn bench_asset_loading(c: &mut Criterion) {
    let renderer = Renderer::new().expect("Failed to create renderer");
    let skin_bytes = fs::read(resource("bingling_sama.png")).expect("Failed to read skin");
    let slim_bytes = fs::read(resource("undefinedR2.png")).expect("Failed to read slim skin");
    let cape_bytes = fs::read(resource("Turtle_Cape.png")).expect("Failed to read cape");

    let mut group = c.benchmark_group("asset_loading");
    group.sample_size(10);
    group.warm_up_time(Duration::from_millis(500));
    group.measurement_time(Duration::from_secs(1));
    group.bench_function("load_body_classic", |b| {
        b.iter(|| {
            renderer
                .load_body_from_memory(&skin_bytes, SkinType::Classic)
                .expect("Failed to load classic body")
        });
    });
    group.bench_function("load_body_slim", |b| {
        b.iter(|| {
            renderer
                .load_body_from_memory(&slim_bytes, SkinType::Slim)
                .expect("Failed to load slim body")
        });
    });
    group.bench_function("load_cape_atlas", |b| {
        b.iter(|| {
            renderer
                .load_back_equipment_atlas_from_memory(&cape_bytes)
                .expect("Failed to load cape atlas")
        });
    });
    group.finish();
}

fn bench_image_processing(c: &mut Criterion) {
    let skin_bytes = fs::read(resource("bingling_sama.png")).expect("Failed to read skin");
    let skin_dyn_image =
        image::load_from_memory(&skin_bytes).expect("Failed to decode skin dynamic image");

    let legacy_bytes = fs::read(resource("SSSSSteven.png")).expect("Failed to read legacy skin");
    let legacy_dyn_image =
        image::load_from_memory(&legacy_bytes).expect("Failed to decode legacy dynamic image");

    let mut group = c.benchmark_group("image_processing");
    group.bench_function("inspect_texture_bytes", |b| {
        b.iter(|| inspect_texture(&skin_bytes).expect("Failed to inspect texture"));
    });
    group.bench_function("inspect_image_dynamic", |b| {
        b.iter(|| inspect_image(&skin_dyn_image));
    });
    group.bench_function("single2double_conversion", |b| {
        b.iter(|| single2double(&legacy_dyn_image).expect("Failed to convert legacy skin"));
    });
    group.finish();
}

fn bench_animation_and_pose(c: &mut Criterion) {
    let duration = Duration::from_millis(500);

    let mut group = c.benchmark_group("animation_sampling");
    group.bench_function("walk_preset", |b| {
        b.iter(|| AnimationPreset::Walk.sample(duration));
    });
    group.bench_function("run_preset", |b| {
        b.iter(|| AnimationPreset::Run.sample(duration));
    });
    group.bench_function("wave_preset", |b| {
        b.iter(|| AnimationPreset::Wave.sample(duration));
    });
    group.bench_function("fly_preset", |b| {
        b.iter(|| AnimationPreset::Fly.sample(duration));
    });
    group.finish();
}

fn bench_encoding_static(c: &mut Criterion) {
    let renderer = shared_renderer();
    let body = renderer
        .load_body(&resource_str("bingling_sama.png"), SkinType::Classic)
        .expect("Failed to load body");
    let character = Character::from_body(body);
    let camera = Camera {
        yaw: 180.0,
        pitch: 80.0,
        scale: 1.0,
        target: [0.0, 1.0, 0.0],
        projection: Default::default(),
    };
    let frame = renderer
        .render(&character, &camera, 800, 600)
        .expect("Render failed");

    let mut group = c.benchmark_group("encoding_static_800x600");
    group.bench_function("png", |b| {
        b.iter(|| encode_static_image(&frame, StaticFormat::Png).expect("Encode PNG failed"));
    });
    group.bench_function("webp", |b| {
        b.iter(|| encode_static_image(&frame, StaticFormat::WebP).expect("Encode WebP failed"));
    });
    group.finish();
}

fn bench_animation_export(c: &mut Criterion) {
    let renderer = shared_renderer();
    let body = renderer
        .load_body(&resource_str("bingling_sama.png"), SkinType::Classic)
        .expect("Failed to load body");
    let character = Character::from_body(body);
    let camera = Camera {
        yaw: 180.0,
        pitch: 80.0,
        scale: 1.0,
        target: [0.0, 1.0, 0.0],
        projection: Default::default(),
    };

    let temp_dir = TempDirGuard::new("eidolon_bench");

    let formats = [
        (
            "gif",
            AnimationFormat::Gif,
            temp_dir.path().join("walk.gif"),
        ),
        (
            "apng",
            AnimationFormat::Apng,
            temp_dir.path().join("walk.apng"),
        ),
        (
            "webp",
            AnimationFormat::WebP,
            temp_dir.path().join("walk.webp"),
        ),
        (
            "avif",
            AnimationFormat::Avif,
            temp_dir.path().join("walk.avif"),
        ),
    ];

    let mut group = c.benchmark_group("export_animation_walk_400x300_15fps");
    group.sample_size(10);

    for (name, format, path) in formats {
        let mut char_export = character.clone();
        group.bench_function(name, |b| {
            b.iter(|| {
                write_output(
                    &path,
                    OutputIntent::Animation {
                        format,
                        cycle: AnimationPreset::Walk.cycle_duration(),
                        fps: 15,
                        speed: 1.0,
                        loop_count: 0,
                        size: (400, 300),
                    },
                    |time| {
                        char_export.posture = AnimationPreset::Walk.sample(time);
                        renderer.render(&char_export, &camera, 400, 300)
                    },
                )
                .expect("Failed to export walk animation");
            });
        });
    }

    group.finish();
}

fn legacy_raw_to_rgba_vec(raw: &[u8]) -> Vec<zenravif::RGBA8> {
    raw.as_chunks::<4>()
        .0
        .iter()
        .map(|chunk| zenravif::RGBA8::new(chunk[0], chunk[1], chunk[2], chunk[3]))
        .collect()
}

/// Micro-benchmark and end-to-end comparison for AVIF export (Issue #24).
/// (Note: Precise heap allocation quantification assertions are isolated in `tests/memory_allocation.rs`).
///
/// 1. Micro-benchmark (`avif_frame_prep_800x600`):
///    Measures isolated per-frame buffer preparation overhead. Zero-copy slice borrowing
///    (`as_rgba`) eliminates the scalar chunk loop and redundant allocations.
///
/// 2. End-to-end export comparison (`export_walk_avif_comparison_400x300_15fps`):
///    Measures end-to-end animation export pipeline (render + prep + encode).
///    Both pipelines use strictly identical frame durations via cumulative rounding
///    (`((boundary * 1000 + fps / 2) / fps)`) for fair A/B comparison.
///    Demonstrates that while buffer preparation is nearly instant, overall export
///    duration is dominated by the underlying AV1 video encoder (zenrav1e).
fn bench_avif_export(c: &mut Criterion) {
    let renderer = shared_renderer();
    let body = renderer
        .load_body(&resource_str("bingling_sama.png"), SkinType::Classic)
        .expect("Failed to load body");
    let character = Character::from_body(body);
    let camera = Camera {
        yaw: 180.0,
        pitch: 80.0,
        scale: 1.0,
        target: [0.0, 1.0, 0.0],
        projection: Default::default(),
    };

    // 1. Isolated single-frame buffer preparation micro-benchmark (800x600)
    let sample_img = renderer.render(&character, &camera, 800, 600).unwrap();
    let sample_raw = sample_img.into_raw();

    let mut prep_group = c.benchmark_group("avif_frame_prep_800x600");
    prep_group.sample_size(10);

    prep_group.bench_function("zerocopy_slice_borrow", |b| {
        use rgb::FromSlice;
        b.iter(|| {
            let rgba_slice: &[zenravif::RGBA8] = sample_raw.as_slice().as_rgba();
            std::hint::black_box(rgba_slice);
        });
    });

    prep_group.bench_function("legacy_chunk_alloc_vec", |b| {
        b.iter(|| {
            let rgba_vec = legacy_raw_to_rgba_vec(&sample_raw);
            std::hint::black_box(rgba_vec);
        });
    });

    prep_group.finish();

    // 2. End-to-end comparison (400x300, 15fps)
    let temp_dir = TempDirGuard::new("eidolon_bench_avif");
    let path_zerocopy = temp_dir.path().join("walk_zerocopy.avif");
    let path_legacy = temp_dir.path().join("walk_legacy.avif");

    let mut e2e_group = c.benchmark_group("export_walk_avif_comparison_400x300_15fps");
    e2e_group.sample_size(10);

    let mut char_zerocopy = character.clone();
    e2e_group.bench_function("zerocopy_pipeline", |b| {
        b.iter(|| {
            write_output(
                &path_zerocopy,
                OutputIntent::Animation {
                    format: AnimationFormat::Avif,
                    cycle: AnimationPreset::Walk.cycle_duration(),
                    fps: 15,
                    speed: 1.0,
                    loop_count: 0,
                    size: (400, 300),
                },
                |time| {
                    char_zerocopy.posture = AnimationPreset::Walk.sample(time);
                    renderer.render(&char_zerocopy, &camera, 400, 300)
                },
            )
            .expect("Failed to export walk AVIF animation (zerocopy)");
        });
    });

    let mut char_legacy = character.clone();
    e2e_group.bench_function("legacy_allocation_pipeline", |b| {
        use eidolon_core::animation::AnimationSchedule;
        use zenravif::{AnimFrameRgba, Encoder as AvifEncoder, Img, RGBA8};

        let schedule = AnimationSchedule::new(AnimationPreset::Walk, 15, 1.0).unwrap();
        b.iter(|| {
            let frame_count = schedule.frame_count() as usize;
            let mut frames_data: Vec<Vec<RGBA8>> = Vec::with_capacity(frame_count);
            let mut frame_durations: Vec<u32> = Vec::with_capacity(frame_count);

            for frame_index in 0..schedule.frame_count() {
                char_legacy.posture =
                    AnimationPreset::Walk.sample(schedule.sample_time(frame_index));
                let img = renderer.render(&char_legacy, &camera, 400, 300).unwrap();
                // Mirrors internal `output_avif::frame_timestamp_ms` without adding public helper APIs.
                let fps = schedule.fps();
                let duration_ms = ((frame_index + 1) * 1_000 + fps / 2) / fps
                    - (frame_index * 1_000 + fps / 2) / fps;
                frame_durations.push(duration_ms);

                let raw = img.into_raw();
                frames_data.push(legacy_raw_to_rgba_vec(&raw));
            }

            let anim_frames: Vec<AnimFrameRgba> = frames_data
                .iter()
                .zip(frame_durations.iter())
                .map(|(data, &duration_ms)| AnimFrameRgba {
                    rgba: Img::new(data.as_slice(), 400, 300),
                    duration_ms,
                })
                .collect();

            let encoder = AvifEncoder::new().with_speed(6);
            let encoded = encoder.encode_animation_rgba(&anim_frames).unwrap();
            std::fs::write(&path_legacy, &encoded.avif_file).unwrap();
        });
    });

    e2e_group.finish();
}

/// End-to-end walk GIF export at 800x600 30fps (Issue #26 acceptance criterion).
///
/// Covers render + quantize + LZW write. Requires a working wgpu device (real GPU or
/// a software stack such as Mesa llvmpipe in CI). The isolated quantization kernel is
/// measured separately by the headless `gif_quantize_benchmark` bench target.
fn bench_gif_export(c: &mut Criterion) {
    let mut e2e_group = c.benchmark_group("export_walk_gif_800x600_30fps");
    e2e_group.sample_size(10);

    // Renderer setup lives inside `bench_function` so this group only touches the
    // GPU when it is selected by the benchmark filter.
    e2e_group.bench_function("gif", |b| {
        let renderer = shared_renderer();
        let body = renderer
            .load_body(&resource_str("bingling_sama.png"), SkinType::Classic)
            .expect("Failed to load body");
        let character = Character::from_body(body);
        let camera = Camera {
            yaw: 180.0,
            pitch: 80.0,
            scale: 1.0,
            target: [0.0, 1.0, 0.0],
            projection: Default::default(),
        };
        let temp_dir = TempDirGuard::new("eidolon_bench_gif");
        let path = temp_dir.path().join("walk_800x600_30fps.gif");
        let mut char_export = character.clone();
        b.iter(|| {
            write_output(
                &path,
                OutputIntent::Animation {
                    format: AnimationFormat::Gif,
                    cycle: AnimationPreset::Walk.cycle_duration(),
                    fps: 30,
                    speed: 1.0,
                    loop_count: 0,
                    size: (800, 600),
                },
                |time| {
                    char_export.posture = AnimationPreset::Walk.sample(time);
                    renderer.render(&char_export, &camera, 800, 600)
                },
            )
            .expect("Failed to export walk GIF");
        });
    });

    e2e_group.finish();
}

fn bench_camera_projection(c: &mut Criterion) {
    let mut group = c.benchmark_group("camera_projection");
    for projection in [Projection::Perspective, Projection::Orthographic] {
        let camera = Camera {
            projection,
            ..Camera::default()
        };
        group.bench_function(format!("{projection:?}"), |b| {
            b.iter(|| std::hint::black_box(&camera).get_projection_matrix(1920, 1080))
        });
    }
    group.finish();
}

criterion_group!(
    benches,
    bench_camera_projection,
    bench_render_resolutions,
    bench_render_scenes,
    bench_render_visibility_modes,
    bench_asset_loading,
    bench_image_processing,
    bench_animation_and_pose,
    bench_encoding_static,
    bench_animation_export,
    bench_avif_export,
    bench_gif_export,
);
criterion_main!(benches);
