use std::any::Any;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::thread;
use std::time::Duration;

use base64::Engine;
use crossbeam_channel::{bounded, Receiver, Sender, TrySendError};
use eidolon_core::{
    animation::AnimationPreset,
    back_equipment::{BackEquipment, BackEquipmentKind},
    camera::Camera,
    character::{Character, Posture, SkinType},
    error::EidolonError,
    output::{encode_static_image, StaticFormat},
    renderer::Renderer,
};
use serde_json::json;
use tokio::sync::oneshot;
use tracing::{error, info};

use crate::error::AppError;
use crate::model::{apply_visibility, RenderQuery, SceneCharacterQuery, SceneRenderQuery};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RenderMode {
    Single,
    Front,
    Back,
    Both,
    JsonAll,
}

pub struct SceneCharacterTextures {
    pub skin_bytes: Vec<u8>,
    pub cape_bytes: Option<Vec<u8>>,
    pub elytra_bytes: Option<Vec<u8>>,
    pub query: SceneCharacterQuery,
}

pub enum JobPayload {
    Single {
        skin_bytes: Vec<u8>,
        cape_bytes: Option<Vec<u8>>,
        elytra_bytes: Option<Vec<u8>>,
        query: Box<RenderQuery>,
        mode: RenderMode,
    },
    Scene {
        characters: Vec<SceneCharacterTextures>,
        query: Box<SceneRenderQuery>,
    },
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
            // A live worker keeps a receiver open even while rendering, so the
            // channel only disconnects when every worker has exited (e.g. all
            // Renderer initializations failed). That is not "queue full".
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
        // The payload is consumed and the renderer is never rendered with again after a panic, so
        // nothing a panicking job left half-done is used again.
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
        // The message may expose internals, so it only goes to the log.
        let _ = responder.send(Err(AppError::Internal(
            "Rendering failed unexpectedly".to_string(),
        )));

        // Dropping a renderer in an unknown state may panic as well.
        if let Err(panic) = catch_unwind(AssertUnwindSafe(|| drop(renderer))) {
            error!(
                "Worker {worker_id} panicked while dropping its Renderer: {}",
                panic_message(&*panic)
            );
        }
        renderer = match create_renderer() {
            Ok(r) => r,
            // Exit like after a failed initialization, so that `/health` reports the loss.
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
        JobPayload::Single {
            skin_bytes,
            cape_bytes,
            elytra_bytes,
            query,
            mode,
        } => match mode {
            RenderMode::Single => {
                execute_render(renderer, skin_bytes, cape_bytes, elytra_bytes, &query)
            }
            RenderMode::Front | RenderMode::Back => execute_render_single_view(
                renderer,
                skin_bytes,
                cape_bytes,
                elytra_bytes,
                &query,
                mode == RenderMode::Back,
            ),
            RenderMode::Both => {
                execute_render_both(renderer, skin_bytes, cape_bytes, elytra_bytes, &query)
            }
            RenderMode::JsonAll => {
                execute_render_json_all(renderer, skin_bytes, cape_bytes, elytra_bytes, &query)
            }
        },
        JobPayload::Scene { characters, query } => {
            execute_render_scene(renderer, characters, &query)
        }
    }
}

fn resolve_preset_and_time(preset_str: Option<&str>) -> (AnimationPreset, Duration) {
    match preset_str.map(|s| s.to_ascii_lowercase()).as_deref() {
        Some("walk") => (
            AnimationPreset::Walk,
            AnimationPreset::Walk.cycle_duration() / 4,
        ),
        Some("run") => (
            AnimationPreset::Run,
            AnimationPreset::Run.cycle_duration() / 4,
        ),
        Some("wave") => (AnimationPreset::Wave, Duration::ZERO),
        Some("fly") => (AnimationPreset::Fly, Duration::ZERO),
        _ => (AnimationPreset::Idle, Duration::ZERO),
    }
}

fn apply_overrides(mut posture: Posture, query: &RenderQuery) -> Posture {
    if let Some(v) = query.cape_pitch {
        posture.cape_pitch = v;
    }
    if let Some(v) = query.elytra_pitch {
        posture.elytra_pitch = v;
    }
    if let Some(v) = query.elytra_spread {
        posture.elytra_roll = v;
    }
    if let Some(v) = query.head_yaw {
        posture.head_yaw = v;
    }
    if let Some(v) = query.head_pitch {
        posture.head_pitch = v;
    }
    if let Some(v) = query.left_arm_roll {
        posture.left_arm_roll = v;
    }
    if let Some(v) = query.left_arm_pitch {
        posture.left_arm_pitch = v;
    }
    if let Some(v) = query.right_arm_roll {
        posture.right_arm_roll = v;
    }
    if let Some(v) = query.right_arm_pitch {
        posture.right_arm_pitch = v;
    }
    if let Some(v) = query.left_leg_pitch {
        posture.left_leg_pitch = v;
    }
    if let Some(v) = query.right_leg_pitch {
        posture.right_leg_pitch = v;
    }
    posture
}

fn build_character_with_posture(
    renderer: &Renderer,
    skin_bytes: &[u8],
    cape_bytes: Option<&[u8]>,
    elytra_bytes: Option<&[u8]>,
    query: &RenderQuery,
    posture: Posture,
) -> Result<Character, AppError> {
    let skin_type = if query.is_slim(skin_bytes) {
        SkinType::Slim
    } else {
        SkinType::Classic
    };

    let body = renderer
        .load_body_from_memory(skin_bytes, skin_type)
        .map_err(|e| AppError::RenderError(format!("Failed to load skin image: {e}")))?;
    let mut character = Character::from_body(body);

    if let Some(bytes) = cape_bytes {
        let atlas = renderer
            .load_back_equipment_atlas_from_memory(bytes)
            .map_err(|e| AppError::RenderError(format!("Failed to load cape: {e}")))?;
        character.equip(BackEquipment::new(atlas, BackEquipmentKind::Cape));
    } else if let Some(bytes) = elytra_bytes {
        let atlas = renderer
            .load_back_equipment_atlas_from_memory(bytes)
            .map_err(|e| AppError::RenderError(format!("Failed to load elytra: {e}")))?;
        character.equip(BackEquipment::new(atlas, BackEquipmentKind::Elytra));
    }

    character.posture = apply_overrides(posture, query);

    character.nametag = query.resolved_nametag().map(|s| s.to_string());
    character.nametag_see_through = !query.disable_nametag_see_through.unwrap_or(false);
    apply_visibility(
        &mut character.body_visibility,
        query.hide_inner,
        query.hide_outer,
        query.hide_parts.as_deref(),
    );

    character.position = cgmath::Vector3::new(
        query.pos_x.unwrap_or(0.0),
        query.pos_y.unwrap_or(0.0),
        query.pos_z.unwrap_or(0.0),
    );
    character.rotation = cgmath::Vector3::new(
        query.rot_x.unwrap_or(0.0),
        query.rot_y.unwrap_or(0.0),
        query.rot_z.unwrap_or(0.0),
    );

    Ok(character)
}

fn build_character(
    renderer: &Renderer,
    skin_bytes: &[u8],
    cape_bytes: Option<&[u8]>,
    elytra_bytes: Option<&[u8]>,
    query: &RenderQuery,
) -> Result<Character, AppError> {
    let (preset, sample_time) = resolve_preset_and_time(query.posture.as_deref());
    let base_posture = preset.sample(sample_time);
    build_character_with_posture(
        renderer,
        skin_bytes,
        cape_bytes,
        elytra_bytes,
        query,
        base_posture,
    )
}

fn apply_scene_overrides(mut posture: Posture, query: &SceneCharacterQuery) -> Posture {
    if let Some(v) = query.cape_pitch {
        posture.cape_pitch = v;
    }
    if let Some(v) = query.elytra_pitch {
        posture.elytra_pitch = v;
    }
    if let Some(v) = query.elytra_spread {
        posture.elytra_roll = v;
    }
    if let Some(v) = query.head_yaw {
        posture.head_yaw = v;
    }
    if let Some(v) = query.head_pitch {
        posture.head_pitch = v;
    }
    if let Some(v) = query.left_arm_roll {
        posture.left_arm_roll = v;
    }
    if let Some(v) = query.left_arm_pitch {
        posture.left_arm_pitch = v;
    }
    if let Some(v) = query.right_arm_roll {
        posture.right_arm_roll = v;
    }
    if let Some(v) = query.right_arm_pitch {
        posture.right_arm_pitch = v;
    }
    if let Some(v) = query.left_leg_pitch {
        posture.left_leg_pitch = v;
    }
    if let Some(v) = query.right_leg_pitch {
        posture.right_leg_pitch = v;
    }
    posture
}

fn build_scene_character(
    renderer: &Renderer,
    skin_bytes: &[u8],
    cape_bytes: Option<&[u8]>,
    elytra_bytes: Option<&[u8]>,
    char_q: &SceneCharacterQuery,
) -> Result<Character, AppError> {
    let skin_type = if char_q.is_slim(skin_bytes) {
        SkinType::Slim
    } else {
        SkinType::Classic
    };

    let body = renderer
        .load_body_from_memory(skin_bytes, skin_type)
        .map_err(|e| AppError::RenderError(format!("Failed to load skin image: {e}")))?;
    let mut character = Character::from_body(body);

    if let Some(bytes) = cape_bytes {
        let atlas = renderer
            .load_back_equipment_atlas_from_memory(bytes)
            .map_err(|e| AppError::RenderError(format!("Failed to load cape: {e}")))?;
        character.equip(BackEquipment::new(atlas, BackEquipmentKind::Cape));
    } else if let Some(bytes) = elytra_bytes {
        let atlas = renderer
            .load_back_equipment_atlas_from_memory(bytes)
            .map_err(|e| AppError::RenderError(format!("Failed to load elytra: {e}")))?;
        character.equip(BackEquipment::new(atlas, BackEquipmentKind::Elytra));
    }

    let (preset, sample_time) = resolve_preset_and_time(char_q.posture.as_deref());
    let base_posture = preset.sample(sample_time);
    character.posture = apply_scene_overrides(base_posture, char_q);

    character.nametag = char_q.resolved_nametag().map(|s| s.to_string());
    character.nametag_see_through = char_q.resolved_nametag_see_through();
    apply_visibility(
        &mut character.body_visibility,
        char_q.hide_inner,
        char_q.hide_outer,
        char_q.hide_parts.as_deref(),
    );

    let pos = char_q.resolved_position();
    character.position = cgmath::Vector3::new(pos[0], pos[1], pos[2]);

    let rot = char_q.resolved_rotation();
    character.rotation = cgmath::Vector3::new(rot[0], rot[1], rot[2]);

    Ok(character)
}

fn execute_render_scene(
    renderer: &Renderer,
    characters: Vec<SceneCharacterTextures>,
    query: &SceneRenderQuery,
) -> RenderResult {
    let (width, height) = query.dimensions();

    let (camera, auto_frame) = if let Some(ref cam_cfg) = query.camera {
        (
            Camera {
                yaw: cam_cfg.yaw.unwrap_or(180.0),
                pitch: cam_cfg.pitch.unwrap_or(90.0),
                scale: cam_cfg.scale.unwrap_or(1.0).max(0.01),
                target: cam_cfg.target.unwrap_or([0.0, 1.0, 0.0]),
                projection: Default::default(),
            },
            false,
        )
    } else {
        (Camera::default(), true)
    };

    let mut scene = eidolon_core::scene::Scene::new(camera);

    for char_tex in &characters {
        let character = build_scene_character(
            renderer,
            &char_tex.skin_bytes,
            char_tex.cape_bytes.as_deref(),
            char_tex.elytra_bytes.as_deref(),
            &char_tex.query,
        )?;
        scene.add_character(character);
    }

    if auto_frame && !scene.characters.is_empty() {
        let aspect = width as f32 / height.max(1) as f32;
        scene.auto_frame_camera(60.0, aspect);
    }

    let mut frame = renderer
        .render_scene(&scene, width, height)
        .map_err(|e| AppError::RenderError(format!("Scene rendering failed: {e}")))?;

    if query.transparent == Some(false) {
        apply_opaque_background(&mut frame);
    }

    let (format, content_type) = if query.is_webp() {
        (StaticFormat::WebP, "image/webp")
    } else {
        (StaticFormat::Png, "image/png")
    };

    let encoded = encode_static_image(&frame, format)
        .map_err(|e| AppError::Internal(format!("Failed to encode image: {e}")))?;

    Ok((encoded, content_type))
}

fn execute_render(
    renderer: &Renderer,
    skin_bytes: Vec<u8>,
    cape_bytes: Option<Vec<u8>>,
    elytra_bytes: Option<Vec<u8>>,
    query: &RenderQuery,
) -> RenderResult {
    let character = build_character(
        renderer,
        &skin_bytes,
        cape_bytes.as_deref(),
        elytra_bytes.as_deref(),
        query,
    )?;

    let camera = Camera {
        yaw: query.cam_yaw.unwrap_or(180.0),
        pitch: query.cam_pitch.unwrap_or(90.0),
        scale: query.cam_zoom.unwrap_or(1.0).max(0.01),
        target: [0.0, 1.0, 0.0],
        projection: Default::default(),
    };

    let (width, height) = query.dimensions();
    let frame = renderer
        .render(&character, &camera, width, height)
        .map_err(|e| AppError::RenderError(format!("Rendering failed: {e}")))?;

    let (format, content_type) = if query.is_webp() {
        (StaticFormat::WebP, "image/webp")
    } else {
        (StaticFormat::Png, "image/png")
    };

    let encoded = encode_static_image(&frame, format)
        .map_err(|e| AppError::Internal(format!("Failed to encode image: {e}")))?;

    Ok((encoded, content_type))
}

/// SkinRenderMC fakeAnimation formula matching skinview3d:
/// t=10 for front view, t=12 for back view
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

fn execute_render_single_view(
    renderer: &Renderer,
    skin_bytes: Vec<u8>,
    cape_bytes: Option<Vec<u8>>,
    elytra_bytes: Option<Vec<u8>>,
    query: &RenderQuery,
    is_back: bool,
) -> RenderResult {
    let posture = if query.posture.is_some() {
        let (preset, sample_time) = resolve_preset_and_time(query.posture.as_deref());
        preset.sample(sample_time)
    } else if is_back {
        skinrendermc_fake_animation(12.0, 0.0)
    } else {
        skinrendermc_fake_animation(10.0, -11.46)
    };

    let character = build_character_with_posture(
        renderer,
        &skin_bytes,
        cape_bytes.as_deref(),
        elytra_bytes.as_deref(),
        query,
        posture,
    )?;

    let (width, height) = query.skinrendermc_single_dimensions();
    let camera = if is_back {
        Camera {
            yaw: query.cam_yaw.unwrap_or(26.65),
            pitch: query.cam_pitch.unwrap_or(89.8),
            scale: query.cam_zoom.unwrap_or(1.0).max(0.01),
            target: [0.0, 1.0, 0.0],
            projection: Default::default(),
        }
    } else {
        Camera {
            yaw: query.cam_yaw.unwrap_or(205.54),
            pitch: query.cam_pitch.unwrap_or(91.62),
            scale: query.cam_zoom.unwrap_or(1.0).max(0.01),
            target: [0.0, 1.0, 0.0],
            projection: Default::default(),
        }
    };

    let mut frame = renderer
        .render(&character, &camera, width, height)
        .map_err(|e| AppError::RenderError(format!("Rendering view failed: {e}")))?;

    if query.transparent == Some(false) {
        apply_opaque_background(&mut frame);
    }

    let encoded = encode_static_image(&frame, StaticFormat::Png)
        .map_err(|e| AppError::Internal(format!("Failed to encode image: {e}")))?;

    Ok((encoded, "image/png"))
}

fn execute_render_both(
    renderer: &Renderer,
    skin_bytes: Vec<u8>,
    cape_bytes: Option<Vec<u8>>,
    elytra_bytes: Option<Vec<u8>>,
    query: &RenderQuery,
) -> RenderResult {
    let (front_posture, back_posture) = if query.posture.is_some() {
        let (preset, sample_time) = resolve_preset_and_time(query.posture.as_deref());
        let p = preset.sample(sample_time);
        (p, p)
    } else {
        (
            skinrendermc_fake_animation(10.0, -11.46),
            skinrendermc_fake_animation(12.0, 0.0),
        )
    };

    let front_character = build_character_with_posture(
        renderer,
        &skin_bytes,
        cape_bytes.as_deref(),
        elytra_bytes.as_deref(),
        query,
        front_posture,
    )?;

    let back_character = build_character_with_posture(
        renderer,
        &skin_bytes,
        cape_bytes.as_deref(),
        elytra_bytes.as_deref(),
        query,
        back_posture,
    )?;

    let (total_width, total_height) = query.skinrendermc_both_dimensions();
    let half_width = total_width / 2;

    let front_camera = Camera {
        yaw: query.cam_yaw.unwrap_or(205.54),
        pitch: query.cam_pitch.unwrap_or(91.62),
        scale: query.cam_zoom.unwrap_or(1.0).max(0.01),
        target: [0.0, 1.0, 0.0],
        projection: Default::default(),
    };

    let mut front_frame = renderer
        .render(&front_character, &front_camera, half_width, total_height)
        .map_err(|e| AppError::RenderError(format!("Rendering front view failed: {e}")))?;

    let back_camera = Camera {
        yaw: query
            .cam_yaw
            .map(|y| (y - 180.0).rem_euclid(360.0))
            .unwrap_or(26.65),
        pitch: query.cam_pitch.unwrap_or(89.8),
        scale: query.cam_zoom.unwrap_or(1.0).max(0.01),
        target: [0.0, 1.0, 0.0],
        projection: Default::default(),
    };

    let mut back_frame = renderer
        .render(
            &back_character,
            &back_camera,
            total_width - half_width,
            total_height,
        )
        .map_err(|e| AppError::RenderError(format!("Rendering back view failed: {e}")))?;

    let mut combined = image::RgbaImage::new(total_width, total_height);
    if query.transparent == Some(false) {
        apply_opaque_background(&mut front_frame);
        apply_opaque_background(&mut back_frame);
    }

    image::imageops::overlay(&mut combined, &front_frame, 0, 0);
    image::imageops::overlay(&mut combined, &back_frame, half_width as i64, 0);

    let encoded = encode_static_image(&combined, StaticFormat::Png)
        .map_err(|e| AppError::Internal(format!("Failed to encode image: {e}")))?;

    Ok((encoded, "image/png"))
}

fn execute_render_json_all(
    renderer: &Renderer,
    skin_bytes: Vec<u8>,
    cape_bytes: Option<Vec<u8>>,
    elytra_bytes: Option<Vec<u8>>,
    query: &RenderQuery,
) -> RenderResult {
    let (front_posture, back_posture) = if query.posture.is_some() {
        let (preset, sample_time) = resolve_preset_and_time(query.posture.as_deref());
        let p = preset.sample(sample_time);
        (p, p)
    } else {
        (
            skinrendermc_fake_animation(10.0, -11.46),
            skinrendermc_fake_animation(12.0, 0.0),
        )
    };

    let front_character = build_character_with_posture(
        renderer,
        &skin_bytes,
        cape_bytes.as_deref(),
        elytra_bytes.as_deref(),
        query,
        front_posture,
    )?;

    let back_character = build_character_with_posture(
        renderer,
        &skin_bytes,
        cape_bytes.as_deref(),
        elytra_bytes.as_deref(),
        query,
        back_posture,
    )?;

    let is_slim = query.is_slim(&skin_bytes);
    let (total_width, total_height) = query.skinrendermc_both_dimensions();
    let half_width = total_width / 2;

    let front_camera = Camera {
        yaw: query.cam_yaw.unwrap_or(205.54),
        pitch: query.cam_pitch.unwrap_or(91.62),
        scale: query.cam_zoom.unwrap_or(1.0).max(0.01),
        target: [0.0, 1.0, 0.0],
        projection: Default::default(),
    };

    let mut front_frame = renderer
        .render(&front_character, &front_camera, half_width, total_height)
        .map_err(|e| AppError::RenderError(format!("Rendering front view failed: {e}")))?;

    let back_camera = Camera {
        yaw: query
            .cam_yaw
            .map(|y| (y - 180.0).rem_euclid(360.0))
            .unwrap_or(26.65),
        pitch: query.cam_pitch.unwrap_or(89.8),
        scale: query.cam_zoom.unwrap_or(1.0).max(0.01),
        target: [0.0, 1.0, 0.0],
        projection: Default::default(),
    };

    let mut back_frame = renderer
        .render(
            &back_character,
            &back_camera,
            total_width - half_width,
            total_height,
        )
        .map_err(|e| AppError::RenderError(format!("Rendering back view failed: {e}")))?;

    let mut combined = image::RgbaImage::new(total_width, total_height);
    if query.transparent == Some(false) {
        apply_opaque_background(&mut front_frame);
        apply_opaque_background(&mut back_frame);
    }

    image::imageops::overlay(&mut combined, &front_frame, 0, 0);
    image::imageops::overlay(&mut combined, &back_frame, half_width as i64, 0);

    let front_bytes = encode_static_image(&front_frame, StaticFormat::Png)
        .map_err(|e| AppError::Internal(format!("Failed to encode front image: {e}")))?;
    let back_bytes = encode_static_image(&back_frame, StaticFormat::Png)
        .map_err(|e| AppError::Internal(format!("Failed to encode back image: {e}")))?;
    let both_bytes = encode_static_image(&combined, StaticFormat::Png)
        .map_err(|e| AppError::Internal(format!("Failed to encode both image: {e}")))?;

    let b64 = &base64::engine::general_purpose::STANDARD;
    let now = js_date_string();

    let json_val = json!({
        "front_b64": b64.encode(&front_bytes),
        "back_b64": b64.encode(&back_bytes),
        "both_b64": b64.encode(&both_bytes),
        "backendInfo": {
            "slim": is_slim,
            "serverTimeJs": now,
        }
    });

    let json_bytes = serde_json::to_vec(&json_val)
        .map_err(|e| AppError::Internal(format!("Failed to serialize JSON: {e}")))?;

    Ok((json_bytes, "application/json"))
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

fn apply_opaque_background(img: &mut image::RgbaImage) {
    for pixel in img.pixels_mut() {
        if pixel[3] < 255 {
            let alpha = pixel[3] as f32 / 255.0;
            // SkinRenderMC default background: pure white #FFFFFF
            let bg = 255.0;
            pixel[0] = (pixel[0] as f32 * alpha + bg * (1.0 - alpha)).round() as u8;
            pixel[1] = (pixel[1] as f32 * alpha + bg * (1.0 - alpha)).round() as u8;
            pixel[2] = (pixel[2] as f32 * alpha + bg * (1.0 - alpha)).round() as u8;
            pixel[3] = 255;
        }
    }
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
        // 2026-11-02 is day 20759 since 1970-01-01
        let (y, m, d) = civil_from_days(20759);
        assert_eq!((y, m, d), (2026, 11, 2));

        let formatted = js_date_string();
        assert!(formatted.contains("GMT+0000 (Coordinated Universal Time)"));
    }

    #[test]
    fn test_apply_opaque_background() {
        let mut img = image::RgbaImage::new(2, 2);
        // Fully transparent pixel
        img.put_pixel(0, 0, image::Rgba([0, 0, 0, 0]));
        // Fully opaque red pixel
        img.put_pixel(1, 0, image::Rgba([255, 0, 0, 255]));
        // Semi-transparent pixel
        img.put_pixel(0, 1, image::Rgba([0, 255, 0, 128]));

        apply_opaque_background(&mut img);

        // Fully transparent becomes #FFFFFF (255, 255, 255, 255)
        assert_eq!(img.get_pixel(0, 0), &image::Rgba([255, 255, 255, 255]));
        // Fully opaque unchanged
        assert_eq!(img.get_pixel(1, 0), &image::Rgba([255, 0, 0, 255]));
        // Semi-transparent blended onto 255
        let p = img.get_pixel(0, 1);
        assert_eq!(p[3], 255);
        assert!(p[1] > 100);
    }

    #[test]
    fn test_render_both_preview() {
        let renderer = match Renderer::new() {
            Ok(r) => r,
            Err(_) => return,
        };
        let manifest_path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../resources/bingling_sama.png");
        let skin_bytes = std::fs::read(&manifest_path)
            .or_else(|_| std::fs::read("resources/bingling_sama.png"))
            .expect("Skin file should exist");
        let query = RenderQuery {
            definition: Some(2.0),
            transparent: Some(false),
            nametag: Some("SkinRenderMC".to_string()),
            ..Default::default()
        };
        let (bytes, content_type) =
            execute_render_both(&renderer, skin_bytes, None, None, &query).unwrap();
        assert_eq!(content_type, "image/png");
        assert!(!bytes.is_empty());
    }

    #[test]
    fn test_execute_render_scene() {
        let renderer = match Renderer::new() {
            Ok(r) => r,
            Err(_) => return,
        };
        let manifest_path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../resources/bingling_sama.png");
        let skin_bytes = std::fs::read(&manifest_path)
            .or_else(|_| std::fs::read("resources/bingling_sama.png"))
            .expect("Skin file should exist");

        let char1 = SceneCharacterTextures {
            skin_bytes: skin_bytes.clone(),
            cape_bytes: None,
            elytra_bytes: None,
            query: SceneCharacterQuery {
                nametag: Some("Player1".to_string()),
                pos_x: Some(-0.8),
                posture: Some("wave".to_string()),
                ..Default::default()
            },
        };
        let char2 = SceneCharacterTextures {
            skin_bytes,
            cape_bytes: None,
            elytra_bytes: None,
            query: SceneCharacterQuery {
                nametag: Some("Player2".to_string()),
                pos_x: Some(0.8),
                posture: Some("walk".to_string()),
                ..Default::default()
            },
        };

        let scene_query = SceneRenderQuery {
            width: Some(400),
            height: Some(300),
            transparent: Some(true),
            ..Default::default()
        };

        let (bytes, content_type) =
            execute_render_scene(&renderer, vec![char1, char2], &scene_query).unwrap();
        assert_eq!(content_type, "image/png");
        assert!(!bytes.is_empty());
    }

    fn dummy_render_job() -> RenderJob {
        let (responder, _) = oneshot::channel();
        RenderJob {
            payload: JobPayload::Single {
                skin_bytes: Vec::new(),
                cape_bytes: None,
                elytra_bytes: None,
                query: Box::new(RenderQuery::default()),
                mode: RenderMode::Single,
            },
            responder,
        }
    }

    /// With zero workers the channel has no receiver, so submit must report
    /// "workers unavailable" instead of blaming a full queue (issue #50).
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
    /// set `PANIC_ON_NAMETAG_UPLOAD`. At that point the renderer holds its nametag cache lock.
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
            let payload = JobPayload::Single {
                skin_bytes: encode_png(&image::DynamicImage::new_rgba8(64, 64)),
                cape_bytes: None,
                elytra_bytes: None,
                query: Box::new(RenderQuery {
                    nametag: Some(nametag.to_string()),
                    ..Default::default()
                }),
                mode: RenderMode::Single,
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
        let [panicked, after] = run_worker_with_panicking_job(Renderer::new);

        // The panicking request is answered instead of being dropped, without internal details.
        match panicked.unwrap() {
            Err(AppError::Internal(message)) => {
                assert_eq!(message, "Rendering failed unexpectedly")
            }
            other => panic!("expected an internal error, got {other:?}"),
        }
        // With the old renderer, the poisoned nametag cache would make this one panic too.
        let (image, content_type) = after.unwrap().unwrap();
        assert_eq!(content_type, "image/png");
        assert!(!image.is_empty());
    }

    #[test]
    fn test_worker_exits_if_its_renderer_cannot_be_replaced() {
        let created = Cell::new(false);
        let [panicked, after] = run_worker_with_panicking_job(|| {
            if created.replace(true) {
                return Err(EidolonError::Gpu("no renderer for a test".to_string()));
            }
            Renderer::new()
        });

        assert!(matches!(panicked, Ok(Err(AppError::Internal(_)))));
        // The remaining job is released instead of being left hanging.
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
}
