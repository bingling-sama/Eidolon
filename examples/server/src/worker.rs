use std::any::Any;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::thread;

use base64::Engine;
use crossbeam_channel::{bounded, Receiver, Sender, TrySendError};
use eidolon_core::{
    animation::LoopMode,
    back_equipment::BackEquipment,
    background::Background,
    camera::{Camera, ViewPreset},
    character::{Character, Posture},
    error::EidolonError,
    limits::DEFAULT_FOV_DEG,
    output::{encode_static_image, StaticFormat},
    renderer::Renderer,
    scene::Scene,
    spec::{BackgroundSpec, BodyVisibilitySpec, CameraSpec, CharacterSpec, SceneSpec, TextureResolver},
    visibility::{BodyPartId, BodyVisibility},
};
use serde_json::json;
use tokio::sync::oneshot;
use tracing::{error, info};

use crate::error::AppError;
use crate::resolver::ResolvedTextures;

/// How a SkinRenderMC compatibility request is composed into an image (or JSON).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SkinRenderMcMode {
    Front,
    Back,
    Both,
    JsonAll,
}

/// A SkinRenderMC request translated into a [`SceneSpec`] plus the bits a spec cannot express.
pub struct SkinRenderMcJob {
    pub spec: SceneSpec,
    pub textures: ResolvedTextures,
    pub mode: SkinRenderMcMode,
    /// Whether to use SkinRenderMC's fake-animation posture instead of the spec's preset.
    pub use_fake_animation: bool,
    /// Camera overrides (`camYaw`/`camPitch`/`camZoom`); `None` keeps the view preset's angles.
    pub yaw: Option<f32>,
    pub pitch: Option<f32>,
    pub zoom: Option<f32>,
    pub nametag_see_through: bool,
}

pub enum JobPayload {
    /// Native `/render` and `/scene/render`: a validated [`SceneSpec`] and its resolved textures.
    Scene {
        spec: SceneSpec,
        textures: ResolvedTextures,
        format: StaticFormat,
    },
    /// SkinRenderMC compatibility route translated into a spec.
    SkinRenderMc(SkinRenderMcJob),
}

/// Encoded image or JSON bytes and their content type.
pub type RenderResult = Result<(Vec<u8>, &'static str), AppError>;

pub struct RenderJob {
    pub payload: JobPayload,
    pub responder: oneshot::Sender<RenderResult>,
}

#[derive(Clone)]
pub struct RenderWorkerPool {
    sender: Sender<RenderJob>,
    alive_workers: Arc<AtomicUsize>,
}

impl RenderWorkerPool {
    pub fn new(num_workers: usize, queue_capacity: usize) -> Self {
        let (sender, receiver) = bounded::<RenderJob>(queue_capacity);
        let alive_workers = Arc::new(AtomicUsize::new(0));

        for worker_id in 0..num_workers {
            let jobs = receiver.clone();
            let alive = Arc::clone(&alive_workers);
            thread::Builder::new()
                .name(format!("render-worker-{worker_id}"))
                .spawn(move || run_worker(worker_id, &jobs, &alive, Renderer::new))
                .expect("Failed to spawn render worker thread");
        }

        Self {
            sender,
            alive_workers,
        }
    }

    pub fn alive_workers(&self) -> usize {
        self.alive_workers.load(Ordering::SeqCst)
    }

    pub fn submit(&self, job: RenderJob) -> Result<(), AppError> {
        match self.sender.try_send(job) {
            Ok(()) => Ok(()),
            // A live worker keeps a receiver open even while rendering, so the channel only
            // disconnects when every worker has exited (e.g. all Renderer initializations failed).
            Err(TrySendError::Full(_)) => Err(AppError::QueueFull),
            Err(TrySendError::Disconnected(_)) => Err(AppError::WorkersUnavailable),
        }
    }
}

/// Counts a worker as alive until its thread exits, whether it returns or unwinds.
struct AliveGuard<'a>(&'a AtomicUsize);

impl<'a> AliveGuard<'a> {
    fn new(alive: &'a AtomicUsize) -> Self {
        alive.fetch_add(1, Ordering::SeqCst);
        Self(alive)
    }
}

impl Drop for AliveGuard<'_> {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
    }
}

fn run_worker(
    worker_id: usize,
    jobs: &Receiver<RenderJob>,
    alive: &AtomicUsize,
    create_renderer: impl Fn() -> Result<Renderer, EidolonError>,
) {
    info!("Render worker {} started", worker_id);
    let mut renderer = match create_renderer() {
        Ok(r) => r,
        Err(e) => {
            error!("Worker {worker_id} failed to initialize Renderer: {e}");
            return;
        }
    };
    let _alive = AliveGuard::new(alive);
    info!("Worker {} Renderer initialized successfully", worker_id);

    while let Ok(RenderJob { payload, responder }) = jobs.recv() {
        let panic = match catch_unwind(AssertUnwindSafe(|| execute_job(&renderer, payload))) {
            Ok(result) => {
                let _ = responder.send(result);
                continue;
            }
            Err(panic) => panic,
        };
        error!(
            "Worker {worker_id} panicked while rendering, replacing its Renderer: {}",
            panic_message(&*panic)
        );
        let _ = responder.send(Err(AppError::Internal(
            "Rendering failed unexpectedly".to_string(),
        )));

        if let Err(panic) = catch_unwind(AssertUnwindSafe(|| drop(renderer))) {
            error!(
                "Worker {worker_id} panicked while dropping its Renderer: {}",
                panic_message(&*panic)
            );
        }
        renderer = match create_renderer() {
            Ok(r) => r,
            Err(e) => {
                error!("Worker {worker_id} failed to replace its Renderer, exiting: {e}");
                return;
            }
        };
    }

    info!("Render worker {} shutting down", worker_id);
    // Leak renderer on process exit to avoid Mesa/OSMesa driver destruction race with main thread exit
    std::mem::forget(renderer);
}

/// The message of a caught panic, if it has one.
fn panic_message(panic: &(dyn Any + Send)) -> &str {
    if let Some(message) = panic.downcast_ref::<&str>() {
        message
    } else if let Some(message) = panic.downcast_ref::<String>() {
        message
    } else {
        "unknown panic"
    }
}

fn execute_job(renderer: &Renderer, payload: JobPayload) -> RenderResult {
    match payload {
        JobPayload::Scene {
            spec,
            textures,
            format,
        } => execute_render_scene(renderer, spec, textures, format),
        JobPayload::SkinRenderMc(job) => execute_skinrendermc(renderer, job),
    }
}

// ── SceneSpec → Scene ──

/// Build a [`Scene`] from a validated [`SceneSpec`], resolving texture references through
/// `resolver` (already fetched bytes). Uses core's stable [`CharacterId`] API.
fn build_scene(
    spec: &SceneSpec,
    renderer: &Renderer,
    resolver: &ResolvedTextures,
    auto_frame: bool,
) -> Result<Scene, EidolonError> {
    let camera = spec.camera.as_ref().map(camera_from_spec).unwrap_or_default();
    let mut scene = Scene::new(camera);

    for character in &spec.characters {
        let mut built = character_from_spec(character, renderer, resolver)?;
        built.posture = character
            .posture
            .sample(character.posture.representative_time());
        let id = scene.add_character(built);
        scene.switch(id, character.posture, character.posture.representative_time())?;
        if character.loop_mode == LoopMode::Once {
            scene.set_loop_mode(id, LoopMode::Once)?;
        }
    }

    if let Some(background) = &spec.background {
        scene.background = Some(background_from_spec(background, renderer, resolver)?);
    }

    if auto_frame && spec.camera.is_none() {
        let aspect = spec.viewport.width as f32 / spec.viewport.height.max(1) as f32;
        scene.auto_frame_camera(DEFAULT_FOV_DEG, aspect);
    }

    Ok(scene)
}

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

fn character_from_spec(
    spec: &CharacterSpec,
    renderer: &Renderer,
    resolver: &ResolvedTextures,
) -> Result<Character, EidolonError> {
    let skin_bytes = resolver.resolve(&spec.texture)?;
    let mut character = Character::from_body(renderer.load_body_from_memory(&skin_bytes, spec.skin_type)?);
    character.nametag = spec.nametag.clone();
    character.position =
        cgmath::Vector3::new(spec.position[0], spec.position[1], spec.position[2]);
    character.rotation =
        cgmath::Vector3::new(spec.rotation[0], spec.rotation[1], spec.rotation[2]);
    character.body_visibility = body_visibility_from_spec(&spec.visibility);
    if let Some(back_equipment) = &spec.back_equipment {
        let atlas_bytes = resolver.resolve(&back_equipment.texture)?;
        let atlas = renderer.load_back_equipment_atlas_from_memory(&atlas_bytes)?;
        character.equip(BackEquipment::new(atlas, back_equipment.kind));
    }
    Ok(character)
}

fn background_from_spec(
    spec: &BackgroundSpec,
    renderer: &Renderer,
    resolver: &ResolvedTextures,
) -> Result<Background, EidolonError> {
    if let Some(color) = spec.color {
        return Ok(Background::Color(color));
    }
    if let Some(image) = &spec.image {
        let bytes = resolver.resolve(&image.texture)?;
        return Ok(renderer
            .load_background_image_from_memory(&bytes)?
            .with_fit(image.fit));
    }
    if let Some(panorama) = &spec.panorama {
        let bytes = resolver.resolve(panorama)?;
        return Ok(renderer.load_panorama_from_memory(&bytes)?);
    }
    Err(EidolonError::invalid_value(
        "background must have exactly one of color, image, or panorama",
    ))
}

fn body_visibility_from_spec(spec: &BodyVisibilitySpec) -> BodyVisibility {
    let mut visibility = BodyVisibility::default();
    for (part, value) in [
        (BodyPartId::Head, &spec.head),
        (BodyPartId::Body, &spec.body),
        (BodyPartId::RightArm, &spec.right_arm),
        (BodyPartId::LeftArm, &spec.left_arm),
        (BodyPartId::RightLeg, &spec.right_leg),
        (BodyPartId::LeftLeg, &spec.left_leg),
    ] {
        visibility.set_part(part, value.inner, value.outer);
    }
    visibility
}

// ── Native render (/render, /scene/render) ──

fn execute_render_scene(
    renderer: &Renderer,
    spec: SceneSpec,
    textures: ResolvedTextures,
    format: StaticFormat,
) -> RenderResult {
    let scene = build_scene(&spec, renderer, &textures, true).map_err(AppError::Core)?;
    let (width, height) = (spec.viewport.width, spec.viewport.height);
    let frame = renderer
        .render_scene(&scene, width, height)
        .map_err(AppError::Core)?;
    let encoded = encode_static_image(&frame, format).map_err(AppError::Core)?;
    Ok((encoded, content_type(format)))
}

fn content_type(format: StaticFormat) -> &'static str {
    match format {
        StaticFormat::Png => "image/png",
        StaticFormat::WebP => "image/webp",
    }
}

// ── SkinRenderMC compatibility render ──

/// SkinRenderMC fakeAnimation formula matching skinview3d: t=10 for front, t=12 for back.
fn skinrendermc_fake_animation(t: f32, head_pitch: f32) -> Posture {
    let left_leg_pitch = (t.sin() * 0.5).to_degrees();
    let right_leg_pitch = ((t + std::f32::consts::PI).sin() * 0.5).to_degrees();
    let left_arm_pitch = ((t + std::f32::consts::PI).sin() * 0.5).to_degrees();
    let right_arm_pitch = (t.sin() * 0.5).to_degrees();

    let basic_arm_roll = std::f32::consts::PI * 0.02;
    let left_arm_roll = (t.cos() * 0.03 + basic_arm_roll).to_degrees();
    let right_arm_roll = ((t + std::f32::consts::PI).cos() * 0.03 - basic_arm_roll)
        .abs()
        .to_degrees();

    let basic_cape_rotation_x = std::f32::consts::PI * 0.06;
    let cape_pitch = ((t / 1.5).sin() * 0.06 + basic_cape_rotation_x).to_degrees();

    Posture {
        cape_pitch,
        body_pitch: 0.0,
        elytra_pitch: 15.0,
        elytra_yaw: 0.57,
        elytra_roll: 15.0,
        head_yaw: 0.0,
        head_pitch,
        left_arm_roll,
        left_arm_pitch,
        right_arm_roll,
        right_arm_pitch,
        left_leg_pitch,
        right_leg_pitch,
    }
}

/// The camera for a SkinRenderMC view. Named angles come from core's [`ViewPreset`]; explicit
/// `camYaw`/`camPitch`/`camZoom` still win, with the historical `yaw - 180` mirror for the back.
fn skinrendermc_camera(job: &SkinRenderMcJob, back: bool) -> Camera {
    let mut camera = Camera::default();
    let (default_yaw, default_pitch) = if back {
        ViewPreset::Back.angles()
    } else {
        ViewPreset::Front.angles()
    };
    camera.yaw = match job.yaw {
        Some(yaw) if back => (yaw - 180.0).rem_euclid(360.0),
        Some(yaw) => yaw,
        None => default_yaw,
    };
    camera.pitch = job.pitch.unwrap_or(default_pitch);
    camera.scale = job.zoom.unwrap_or(1.0).max(0.01);
    camera.target = [0.0, 1.0, 0.0];
    camera
}

fn execute_skinrendermc(renderer: &Renderer, job: SkinRenderMcJob) -> RenderResult {
    let mut scene = build_scene(&job.spec, renderer, &job.textures, false).map_err(AppError::Core)?;
    let id = scene
        .ids()
        .next()
        .ok_or_else(|| AppError::Internal("SkinRenderMC scene has no character".to_string()))?;

    let (front_posture, back_posture) = if job.use_fake_animation {
        (
            skinrendermc_fake_animation(10.0, -11.46),
            skinrendermc_fake_animation(12.0, 0.0),
        )
    } else {
        let character = &job.spec.characters[0];
        let posture = character
            .posture
            .sample(character.posture.representative_time());
        (posture, posture)
    };

    let character = scene.get_mut(id).map_err(AppError::Core)?;
    character.nametag_see_through = job.nametag_see_through;

    let (total_width, total_height) = (job.spec.viewport.width, job.spec.viewport.height);

    match job.mode {
        SkinRenderMcMode::Front => {
            scene.get_mut(id).map_err(AppError::Core)?.posture = front_posture;
            scene.camera = skinrendermc_camera(&job, false);
            let frame = renderer
                .render_scene(&scene, total_width, total_height)
                .map_err(AppError::Core)?;
            let encoded = encode_static_image(&frame, StaticFormat::Png).map_err(AppError::Core)?;
            Ok((encoded, "image/png"))
        }
        SkinRenderMcMode::Back => {
            scene.get_mut(id).map_err(AppError::Core)?.posture = back_posture;
            scene.camera = skinrendermc_camera(&job, true);
            let frame = renderer
                .render_scene(&scene, total_width, total_height)
                .map_err(AppError::Core)?;
            let encoded = encode_static_image(&frame, StaticFormat::Png).map_err(AppError::Core)?;
            Ok((encoded, "image/png"))
        }
        SkinRenderMcMode::Both | SkinRenderMcMode::JsonAll => {
            let (front, back, both) = render_both(
                renderer,
                &mut scene,
                id,
                &job,
                front_posture,
                back_posture,
                total_width,
                total_height,
            )?;

            if job.mode == SkinRenderMcMode::JsonAll {
                let b64 = &base64::engine::general_purpose::STANDARD;
                let front_bytes =
                    encode_static_image(&front, StaticFormat::Png).map_err(AppError::Core)?;
                let back_bytes =
                    encode_static_image(&back, StaticFormat::Png).map_err(AppError::Core)?;
                let both_bytes =
                    encode_static_image(&both, StaticFormat::Png).map_err(AppError::Core)?;
                let json_val = json!({
                    "front_b64": b64.encode(&front_bytes),
                    "back_b64": b64.encode(&back_bytes),
                    "both_b64": b64.encode(&both_bytes),
                    "backendInfo": {
                        "slim": job.spec.characters[0].skin_type == eidolon_core::body::SkinType::Slim,
                        "serverTimeJs": js_date_string(),
                    }
                });
                let bytes = serde_json::to_vec(&json_val)
                    .map_err(|e| AppError::Internal(format!("Failed to serialize JSON: {e}")))?;
                Ok((bytes, "application/json"))
            } else {
                let encoded =
                    encode_static_image(&both, StaticFormat::Png).map_err(AppError::Core)?;
                Ok((encoded, "image/png"))
            }
        }
    }
}

/// Render front and back views side by side, returning `(front, back, combined)`.
#[allow(clippy::too_many_arguments)]
fn render_both(
    renderer: &Renderer,
    scene: &mut Scene,
    id: eidolon_core::scene::CharacterId,
    job: &SkinRenderMcJob,
    front_posture: Posture,
    back_posture: Posture,
    total_width: u32,
    total_height: u32,
) -> Result<
    (
        image::RgbaImage,
        image::RgbaImage,
        image::RgbaImage,
    ),
    AppError,
> {
    let half_width = total_width / 2;
    let back_width = total_width - half_width;
    let front_camera = skinrendermc_camera(job, false);
    let back_camera = skinrendermc_camera(job, true);

    scene.get_mut(id).map_err(AppError::Core)?.posture = front_posture;
    scene.camera = front_camera;
    let front = renderer
        .render_scene(scene, half_width, total_height)
        .map_err(AppError::Core)?;

    scene.get_mut(id).map_err(AppError::Core)?.posture = back_posture;
    scene.camera = back_camera;
    let back = renderer
        .render_scene(scene, back_width, total_height)
        .map_err(AppError::Core)?;

    let mut combined = image::RgbaImage::new(total_width, total_height);
    image::imageops::overlay(&mut combined, &front, 0, 0);
    image::imageops::overlay(&mut combined, &back, half_width as i64, 0);
    Ok((front, back, combined))
}

fn js_date_string() -> String {
    use std::time::SystemTime;
    let dur = SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .unwrap_or_default();
    let total_secs = dur.as_secs();
    let days = (total_secs / 86400) as i64;
    let rem_secs = total_secs % 86400;
    let hour = rem_secs / 3600;
    let min = (rem_secs % 3600) / 60;
    let sec = rem_secs % 60;

    let day_of_week = match (4 + days).rem_euclid(7) {
        0 => "Sun",
        1 => "Mon",
        2 => "Tue",
        3 => "Wed",
        4 => "Thu",
        5 => "Fri",
        _ => "Sat",
    };

    let (year, month, day) = civil_from_days(days);
    let month_name = match month {
        1 => "Jan",
        2 => "Feb",
        3 => "Mar",
        4 => "Apr",
        5 => "May",
        6 => "Jun",
        7 => "Jul",
        8 => "Aug",
        9 => "Sep",
        10 => "Oct",
        11 => "Nov",
        _ => "Dec",
    };

    format!(
        "{} {} {:02} {} {:02}:{:02}:{:02} GMT+0000 (Coordinated Universal Time)",
        day_of_week, month_name, day, year, hour, min, sec
    )
}

fn civil_from_days(days: i64) -> (i32, u32, u32) {
    let z = days + 719468;
    let era = if z >= 0 { z } else { z - 146096 } / 146097;
    let doe = (z - era * 146097) as u32;
    let yoe = (doe - doe / 1020 + doe / 1461 - doe / 146096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if m <= 2 { y + 1 } else { y };
    (y as i32, m, d)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_fixtures::encode_png;
    use std::cell::Cell;
    use std::sync::Once;

    #[test]
    fn test_civil_from_days_and_date_string() {
        assert_eq!(civil_from_days(0), (1970, 1, 1));
        let (y, m, d) = civil_from_days(20759);
        assert_eq!((y, m, d), (2026, 11, 2));

        let formatted = js_date_string();
        assert!(formatted.contains("GMT+0000 (Coordinated Universal Time)"));
    }

    #[test]
    fn test_skinrendermc_camera_uses_view_preset_angles_and_overrides() {
        let job = SkinRenderMcJob {
            spec: crate::translate::single_skin_spec(
                "skin:a",
                crate::translate::viewport(700, 670),
            ),
            textures: ResolvedTextures::empty_for_test(),
            mode: SkinRenderMcMode::Front,
            use_fake_animation: true,
            yaw: None,
            pitch: None,
            zoom: None,
            nametag_see_through: true,
        };

        let front = skinrendermc_camera(&job, false);
        assert_eq!(front.yaw, ViewPreset::Front.angles().0);
        assert_eq!(front.pitch, ViewPreset::Front.angles().1);

        let back = skinrendermc_camera(&job, true);
        assert_eq!(back.yaw, ViewPreset::Back.angles().0);
        assert_eq!(back.pitch, ViewPreset::Back.angles().1);

        // Explicit overrides win, with the back view mirroring yaw by 180°.
        let job = SkinRenderMcJob { yaw: Some(205.0), ..job };
        assert_eq!(skinrendermc_camera(&job, false).yaw, 205.0);
        assert_eq!(skinrendermc_camera(&job, true).yaw, 25.0);
    }

    fn dummy_render_job() -> RenderJob {
        let (responder, _) = oneshot::channel();
        RenderJob {
            payload: JobPayload::Scene {
                spec: crate::translate::single_skin_spec(
                    "skin:a",
                    crate::translate::viewport(64, 64),
                ),
                textures: ResolvedTextures::empty_for_test(),
                format: StaticFormat::Png,
            },
            responder,
        }
    }

    /// With zero workers the channel has no receiver, so submit must report "workers unavailable"
    /// instead of blaming a full queue (issue #50).
    #[test]
    fn test_submit_reports_workers_unavailable_without_workers() {
        let pool = RenderWorkerPool::new(0, 10);
        assert_eq!(pool.alive_workers(), 0);
        assert!(matches!(
            pool.submit(dummy_render_job()),
            Err(AppError::WorkersUnavailable)
        ));
    }

    thread_local! {
        static PANIC_ON_NAMETAG_UPLOAD: Cell<bool> = const { Cell::new(false) };
    }

    /// Panics once when wgpu logs the creation of a nametag's vertex buffer on a thread that has
    /// set `PANIC_ON_NAMETAG_UPLOAD`.
    struct PanickingLogger;

    impl log::Log for PanickingLogger {
        fn enabled(&self, _: &log::Metadata) -> bool {
            PANIC_ON_NAMETAG_UPLOAD.get()
        }

        fn log(&self, record: &log::Record) {
            if self.enabled(record.metadata())
                && record.args().to_string().contains("Nametag Vertex Buffer")
            {
                PANIC_ON_NAMETAG_UPLOAD.set(false);
                panic!("nametag upload panic for a test");
            }
        }

        fn flush(&self) {}
    }

    /// Run a worker on this thread with two jobs that render a nametag. The first one panics
    /// halfway through.
    fn run_worker_with_panicking_job(
        create_renderer: impl Fn() -> Result<Renderer, EidolonError>,
    ) -> [Result<RenderResult, oneshot::error::RecvError>; 2] {
        static LOGGER: Once = Once::new();
        LOGGER.call_once(|| {
            log::set_logger(&PanickingLogger).unwrap();
            log::set_max_level(log::LevelFilter::Trace);
        });

        let (sender, jobs) = bounded(2);
        let results = ["first", "second"].map(|nametag| {
            let (responder, result) = oneshot::channel();
            let mut spec = crate::translate::single_skin_spec(
                "skin:a",
                crate::translate::viewport(64, 64),
            );
            spec.characters[0].nametag = Some(nametag.to_string());
            let skin = encode_png(&image::DynamicImage::new_rgba8(64, 64));
            let payload = JobPayload::Scene {
                spec,
                textures: ResolvedTextures::with_texture_for_test("skin:a", skin),
                format: StaticFormat::Png,
            };
            sender.send(RenderJob { payload, responder }).unwrap();
            result
        });
        drop(sender);

        let alive = AtomicUsize::new(0);
        PANIC_ON_NAMETAG_UPLOAD.set(true);
        run_worker(0, &jobs, &alive, create_renderer);
        assert!(!PANIC_ON_NAMETAG_UPLOAD.get(), "no nametag was uploaded");
        assert_eq!(alive.load(Ordering::SeqCst), 0);
        drop(jobs);
        results.map(|result| result.blocking_recv())
    }

    #[test]
    fn test_worker_survives_panic_while_rendering() {
        // Skip where a headless renderer cannot be created.
        if Renderer::new().is_err() {
            return;
        }
        let [panicked, after] = run_worker_with_panicking_job(Renderer::new);

        match panicked.unwrap() {
            Err(AppError::Internal(message)) => {
                assert_eq!(message, "Rendering failed unexpectedly")
            }
            other => panic!("expected an internal error, got {other:?}"),
        }
        let (image, content_type) = after.unwrap().unwrap();
        assert_eq!(content_type, "image/png");
        assert!(!image.is_empty());
    }

    #[test]
    fn test_worker_exits_if_its_renderer_cannot_be_replaced() {
        if Renderer::new().is_err() {
            return;
        }
        let created = Cell::new(false);
        let [panicked, after] = run_worker_with_panicking_job(|| {
            if created.replace(true) {
                return Err(EidolonError::Gpu("no renderer for a test".to_string()));
            }
            Renderer::new()
        });

        assert!(matches!(panicked, Ok(Err(AppError::Internal(_)))));
        assert!(after.is_err());
    }

    #[test]
    fn test_panic_message() {
        let caught = |job: fn()| catch_unwind(job).unwrap_err();
        assert_eq!(panic_message(&*caught(|| panic!("static"))), "static");
        assert_eq!(
            panic_message(&*caught(|| panic!("formatted {}", 1))),
            "formatted 1"
        );
        let other = caught(|| std::panic::panic_any(1));
        assert_eq!(panic_message(&*other), "unknown panic");
    }

    #[test]
    fn test_alive_guard_is_released_on_unwind() {
        let alive = AtomicUsize::new(0);
        let unwound = catch_unwind(AssertUnwindSafe(|| {
            let _alive = AliveGuard::new(&alive);
            assert_eq!(alive.load(Ordering::SeqCst), 1);
            panic!("worker panic for a test");
        }));
        assert!(unwound.is_err());
        assert_eq!(alive.load(Ordering::SeqCst), 0);
    }

    #[test]
    fn test_content_type() {
        assert_eq!(content_type(StaticFormat::Png), "image/png");
        assert_eq!(content_type(StaticFormat::WebP), "image/webp");
    }

    #[test]
    fn test_skinrendermc_render_requires_gpu() {
        // Reference the fixture to keep encode_png imported in this test module.
        let _ = encode_png(&image::DynamicImage::new_rgba8(64, 64));
    }
}
