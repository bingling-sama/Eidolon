use std::path::PathBuf;
use std::sync::Arc;

use eidolon_core::{
    animation::{AnimationPreset, AnimationTimeline},
    back_equipment::BackEquipment,
    background::{Background, BackgroundFit},
    camera::Camera,
    character::{Character, Posture},
    error::EidolonError,
    renderer::Renderer,
    scene::Scene,
};
use winit::application::ApplicationHandler;
use winit::dpi::PhysicalSize;
use winit::event::{ElementState, MouseButton, MouseScrollDelta, WindowEvent};
use winit::event_loop::ActiveEventLoop;
use winit::keyboard::{Key, NamedKey};
use winit::window::{Window, WindowId};

use crate::args::PostureCli;
use crate::scene::{
    load_background_paths, load_scene_from_config, CameraOverrides, PostureOverrides, SceneState,
};

pub(crate) fn load_preview_character(
    renderer: &Renderer,
    texture_path: &str,
    scene_state: &SceneState,
    cape_atlas_path: Option<&str>,
    elytra_atlas_path: Option<&str>,
) -> Result<Character, EidolonError> {
    let body = renderer.load_body(texture_path, scene_state.skin_type)?;
    let mut character = Character::from_body(body);
    scene_state.apply_to(&mut character);
    let atlas_path = cape_atlas_path.or(elytra_atlas_path);
    if let (Some(path), Some(kind)) = (atlas_path, scene_state.back_equipment_kind) {
        let atlas = renderer.load_back_equipment_atlas(path)?;
        character.equip(BackEquipment::new(atlas, kind));
    }
    Ok(character)
}

pub struct PreviewApp {
    pub renderer: Option<Renderer>,
    pub window: Option<Arc<Window>>,
    pub character: Option<Character>,
    pub scene: Option<Scene>,
    pub scene_config_path: Option<PathBuf>,
    pub camera_overrides: CameraOverrides,
    pub scene_state: SceneState,
    pub camera: Camera,
    pub texture_path: Option<String>,
    pub cape_atlas_path: Option<String>,
    pub elytra_atlas_path: Option<String>,
    /// `--background-image` path; overrides the scene-config background when present.
    pub background_image_path: Option<String>,
    /// `--panorama` path; overrides the scene-config background when present.
    pub panorama_path: Option<String>,
    /// `--background-fit` for the CLI `--background-image`.
    pub background_fit: BackgroundFit,
    /// Background loaded with this renderer (single-character path, or CLI-flag override).
    pub background: Option<Background>,
    pub initial_size: PhysicalSize<u32>,
    pub transparent: bool,
    /// Keeps the DirectComposition objects alive for the surface (Windows transparency).
    #[cfg(windows)]
    pub composition: Option<crate::dcomp::CompositionVisual>,
    pub interaction: PreviewInteraction,
    pub playback: PreviewPlayback,
    pub posture_overrides: PostureOverrides,
}

pub struct PreviewPlayback {
    pub timeline: AnimationTimeline,
    pub last_tick: Option<std::time::Instant>,
}

impl PreviewPlayback {
    pub fn new(preset: AnimationPreset, playing: bool) -> Self {
        let mut timeline = AnimationTimeline::new(preset);
        if playing {
            timeline.play();
        }
        Self {
            timeline,
            last_tick: None,
        }
    }

    pub fn from_posture(posture: PostureCli) -> Self {
        let mut playback = Self::new(posture.animation_preset(), false);
        playback.timeline.seek_to(posture.sample_time());
        playback
    }

    pub fn tick(&mut self, now: std::time::Instant) {
        if let Some(previous) = self.last_tick {
            let delta = now.saturating_duration_since(previous);
            self.timeline.advance(delta);
        }
        self.last_tick = Some(now);
    }

    pub fn toggle(&mut self, now: std::time::Instant) {
        self.tick(now);
        if self.timeline.is_playing() {
            self.timeline.pause();
        } else {
            self.timeline.play();
        }
    }

    pub fn suspend(&mut self) {
        self.last_tick = None;
    }

    pub fn select(&mut self, preset: AnimationPreset, now: std::time::Instant) {
        self.timeline.set_preset(preset);
        self.last_tick = Some(now);
    }

    pub fn seek_frames(&mut self, frames: i32) {
        let delta = std::time::Duration::from_secs_f64(f64::from(frames.unsigned_abs()) / 30.0);
        if frames.is_negative() {
            self.timeline.seek_back(delta);
        } else {
            self.timeline.seek_by(delta);
        }
    }

    pub fn set_speed(&mut self, speed: f32) {
        self.timeline.set_speed(speed);
    }

    pub fn adjust_speed(&mut self, factor: f32) {
        self.set_speed(self.timeline.speed() * factor);
    }

    #[cfg(test)]
    pub fn elapsed(&self) -> std::time::Duration {
        self.timeline.position()
    }

    pub fn sample(&self) -> Posture {
        self.timeline.sample()
    }
}

#[derive(Default)]
pub struct PreviewInteraction {
    pub left_pressed: bool,
    pub right_pressed: bool,
    pub last_cursor: Option<(f64, f64)>,
    pub pan_x: f32,
    pub pan_y: f32,
    pub base_position: Option<cgmath::Vector3<f32>>,
}

impl PreviewInteraction {
    pub fn mouse_input(&mut self, button: MouseButton, pressed: bool) {
        if button == MouseButton::Left {
            self.left_pressed = pressed;
        } else if button == MouseButton::Right {
            self.right_pressed = pressed;
        }
    }

    pub fn cursor_moved(
        &mut self,
        x: f64,
        y: f64,
        position: &mut cgmath::Vector3<f32>,
        camera: &mut Camera,
    ) {
        self.base_position.get_or_insert(*position);
        if let Some((last_x, last_y)) = self.last_cursor {
            let dx = (x - last_x) as f32;
            let dy = (y - last_y) as f32;
            if self.left_pressed {
                self.pan_x += dx;
                self.pan_y -= dy;
            }
            if self.right_pressed {
                camera.yaw -= dx * 0.4;
                camera.pitch = (camera.pitch + dy * 0.4).clamp(1.0, 179.0);
            }
            self.update_pan(position, camera);
        }
        self.last_cursor = Some((x, y));
    }

    pub fn scroll(&mut self, delta: f32, position: &mut cgmath::Vector3<f32>, camera: &mut Camera) {
        self.base_position.get_or_insert(*position);
        camera.scale = (camera.scale * 1.1_f32.powf(delta)).clamp(0.1, 10.0);
        self.update_pan(position, camera);
    }

    pub fn cursor_moved_camera(&mut self, x: f64, y: f64, camera: &mut Camera) {
        let base_val = *self.base_position.get_or_insert_with(|| {
            cgmath::Vector3::new(camera.target[0], camera.target[1], camera.target[2])
        });
        if let Some((last_x, last_y)) = self.last_cursor {
            let dx = (x - last_x) as f32;
            let dy = (y - last_y) as f32;
            if self.left_pressed {
                self.pan_x += dx;
                self.pan_y -= dy;
            }
            if self.right_pressed {
                camera.yaw -= dx * 0.4;
                camera.pitch = (camera.pitch + dy * 0.4).clamp(1.0, 179.0);
            }
            self.update_camera_pan(base_val, camera);
        }
        self.last_cursor = Some((x, y));
    }

    pub fn scroll_camera(&mut self, delta: f32, camera: &mut Camera) {
        let base_val = *self.base_position.get_or_insert_with(|| {
            cgmath::Vector3::new(camera.target[0], camera.target[1], camera.target[2])
        });
        camera.scale = (camera.scale * 1.1_f32.powf(delta)).clamp(0.1, 10.0);
        self.update_camera_pan(base_val, camera);
    }

    fn update_camera_pan(&self, base: cgmath::Vector3<f32>, camera: &mut Camera) {
        let distance_per_pixel = 0.005 / camera.scale;
        // Recompute from the drag's base position and apply the accumulated
        // screen-axis offset once, so incremental cursor moves never compound
        // on top of a previously panned target (one 20px drag == two 10px drags).
        camera.target = [base.x, base.y, base.z];
        camera.pan(
            -self.pan_x * distance_per_pixel,
            -self.pan_y * distance_per_pixel,
        );
    }

    pub fn update_pan(&self, position: &mut cgmath::Vector3<f32>, camera: &Camera) {
        let Some(base) = self.base_position else {
            return;
        };
        let (right, up) = camera.screen_axes();
        let distance_per_pixel = 0.005 / camera.scale;
        *position = base + (right * self.pan_x + up * self.pan_y) * distance_per_pixel;
    }
}

/// Whether this machine can host a DirectComposition swap chain: a DX12 adapter and a
/// composition device. Checked before the window is created, because a window without a
/// redirection surface cannot be used by the plain HWND path.
#[cfg(windows)]
fn dcomp_available() -> bool {
    if !crate::dcomp::device_available() {
        return false;
    }
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor {
        backends: wgpu::Backends::DX12,
        ..wgpu::InstanceDescriptor::new_without_display_handle()
    });
    pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions::default())).is_ok()
}

impl ApplicationHandler for PreviewApp {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.window.is_some() {
            return;
        }

        // A transparent window needs the DirectComposition path, which only exists on DX12.
        #[cfg(windows)]
        let composition_enabled = self.transparent && dcomp_available();
        // Request transparency only when the composition path will actually be used, so the
        // fallback gets a regular opaque window.
        #[cfg(windows)]
        let transparent = composition_enabled;
        #[cfg(not(windows))]
        let transparent = self.transparent;

        let window_attrs = Window::default_attributes()
            .with_title("Eidolon Preview")
            .with_inner_size(self.initial_size)
            .with_transparent(transparent);
        #[cfg(windows)]
        let window_attrs = if composition_enabled {
            // DirectComposition content only shows up on a window without a redirection surface.
            use winit::platform::windows::WindowAttributesExtWindows;
            window_attrs.with_no_redirection_bitmap(true)
        } else {
            window_attrs
        };
        let window = Arc::new(event_loop.create_window(window_attrs).unwrap());

        #[cfg(windows)]
        let composition = if composition_enabled {
            Some(
                crate::dcomp::CompositionVisual::attach(window.as_ref())
                    .expect("Failed to set up DirectComposition"),
            )
        } else {
            None
        };

        #[cfg(windows)]
        let mut renderer = if let Some(composition) = &composition {
            let size = window.inner_size();
            unsafe {
                Renderer::new_windowed_composition(composition.as_ptr(), size.width, size.height)
            }
            .expect("Failed to create composition renderer")
        } else {
            if self.transparent {
                log::warn!(
                    "DX12 or DirectComposition is unavailable; using an opaque preview background"
                );
            }
            let mut renderer =
                Renderer::new_windowed(window.clone()).expect("Failed to create windowed renderer");
            renderer.set_clear_color(0.094, 0.106, 0.129, 1.0);
            renderer
        };

        #[cfg(not(windows))]
        let mut renderer = {
            let mut renderer =
                Renderer::new_windowed(window.clone()).expect("Failed to create windowed renderer");
            // The renderer clears to transparent black by default, which is what the offscreen
            // PNG path wants. An opaque window needs its own backdrop.
            if !self.transparent {
                renderer.set_clear_color(0.094, 0.106, 0.129, 1.0);
            }
            renderer
        };
        let size = window.inner_size();
        renderer.resize(size.width, size.height);
        #[cfg(windows)]
        if let Some(composition) = &composition {
            composition.commit();
        }

        if let Some(config_path) = &self.scene_config_path {
            let mut loaded_scene = load_scene_from_config(
                &renderer,
                config_path,
                self.camera_overrides,
                (size.width, size.height),
            )
            .expect("Failed to load scene from config");
            if self.background_image_path.is_some() || self.panorama_path.is_some() {
                loaded_scene.background = load_background_paths(
                    &renderer,
                    self.background_image_path.as_deref(),
                    self.background_fit,
                    self.panorama_path.as_deref(),
                )
                .expect("Failed to load background");
            }
            self.camera = loaded_scene.camera;
            self.scene = Some(loaded_scene);
        } else if let Some(texture_path) = &self.texture_path {
            let character = load_preview_character(
                &renderer,
                texture_path,
                &self.scene_state,
                self.cape_atlas_path.as_deref(),
                self.elytra_atlas_path.as_deref(),
            )
            .expect("Failed to load preview character");
            self.background = load_background_paths(
                &renderer,
                self.background_image_path.as_deref(),
                self.background_fit,
                self.panorama_path.as_deref(),
            )
            .expect("Failed to load background");
            self.character = Some(character);
        }

        self.renderer = Some(renderer);
        #[cfg(windows)]
        {
            self.composition = composition;
        }
        self.window = Some(window);
    }

    fn window_event(
        &mut self,
        event_loop: &ActiveEventLoop,
        _window_id: WindowId,
        event: WindowEvent,
    ) {
        match event {
            WindowEvent::CloseRequested => {
                event_loop.exit();
            }
            WindowEvent::Resized(physical_size) => {
                if let Some(renderer) = &mut self.renderer {
                    renderer.resize(physical_size.width, physical_size.height);
                }
                #[cfg(windows)]
                if let Some(composition) = &self.composition {
                    // A reconfigured surface may hand a new swap chain to the visual.
                    composition.commit();
                }
                if let Some(window) = &self.window {
                    window.request_redraw();
                }
            }
            WindowEvent::MouseInput { state, button, .. } => {
                self.interaction
                    .mouse_input(button, state == ElementState::Pressed);
            }
            WindowEvent::CursorMoved { position, .. } => {
                if let Some(scene) = &mut self.scene {
                    self.interaction
                        .cursor_moved_camera(position.x, position.y, &mut self.camera);
                    scene.camera = self.camera;
                } else if let Some(character) = &mut self.character {
                    self.interaction.cursor_moved(
                        position.x,
                        position.y,
                        &mut character.position,
                        &mut self.camera,
                    );
                } else {
                    let mut dummy_pos = cgmath::Vector3::new(0.0, 0.0, 0.0);
                    self.interaction.cursor_moved(
                        position.x,
                        position.y,
                        &mut dummy_pos,
                        &mut self.camera,
                    );
                }
                if let Some(window) = &self.window {
                    window.request_redraw();
                }
            }
            WindowEvent::MouseWheel { delta, .. } => {
                let lines = match delta {
                    MouseScrollDelta::LineDelta(_, y) => y,
                    MouseScrollDelta::PixelDelta(position) => position.y as f32 / 50.0,
                };
                if let Some(scene) = &mut self.scene {
                    self.interaction.scroll_camera(lines, &mut self.camera);
                    scene.camera = self.camera;
                } else if let Some(character) = &mut self.character {
                    self.interaction
                        .scroll(lines, &mut character.position, &mut self.camera);
                } else {
                    let mut dummy_pos = cgmath::Vector3::new(0.0, 0.0, 0.0);
                    self.interaction
                        .scroll(lines, &mut dummy_pos, &mut self.camera);
                }
                if let Some(window) = &self.window {
                    window.request_redraw();
                }
            }
            WindowEvent::KeyboardInput { event, .. }
                if event.state == ElementState::Pressed && !event.repeat =>
            {
                let now = std::time::Instant::now();
                match event.logical_key {
                    Key::Named(NamedKey::Space) => self.playback.toggle(now),
                    Key::Named(NamedKey::ArrowLeft) => self.playback.seek_frames(-1),
                    Key::Named(NamedKey::ArrowRight) => self.playback.seek_frames(1),
                    Key::Character(ref value) => match value.as_ref() {
                        "1" => self.playback.select(AnimationPreset::Idle, now),
                        "2" => self.playback.select(AnimationPreset::Walk, now),
                        "3" => self.playback.select(AnimationPreset::Run, now),
                        "4" => self.playback.select(AnimationPreset::Wave, now),
                        "5" => self.playback.select(AnimationPreset::Fly, now),
                        "-" => self.playback.adjust_speed(0.8),
                        "+" | "=" => self.playback.adjust_speed(1.25),
                        _ => {}
                    },
                    _ => {}
                }
                if let Some(window) = &self.window {
                    window.request_redraw();
                }
            }
            WindowEvent::Focused(_) => self.playback.suspend(),
            WindowEvent::RedrawRequested => {
                self.playback.tick(std::time::Instant::now());
                if let Some(character) = &mut self.character {
                    character.posture = self.posture_overrides.apply(self.playback.sample());
                }
                if let Some(scene) = &mut self.scene {
                    scene.camera = self.camera;
                }
                if let Some(renderer) = &self.renderer {
                    let render_result = if let Some(scene) = &self.scene {
                        renderer.render_scene_frame(scene)
                    } else if let Some(character) = &self.character {
                        let scene = Scene::with_characters_and_background(
                            vec![character.clone()],
                            self.camera,
                            self.background.clone(),
                        );
                        renderer.render_scene_frame(&scene)
                    } else {
                        Ok(())
                    };

                    match render_result {
                        Ok(()) => {}
                        Err(EidolonError::Surface(
                            eidolon_core::error::SurfaceError::Lost
                            | eidolon_core::error::SurfaceError::Outdated,
                        )) => {
                            if let Some(window) = &self.window {
                                let size = window.inner_size();
                                if let Some(r) = &mut self.renderer {
                                    r.resize(size.width, size.height);
                                }
                            }
                            #[cfg(windows)]
                            if let Some(composition) = &self.composition {
                                // The reconfigured surface may hold a new swap chain.
                                composition.commit();
                            }
                        }
                        Err(EidolonError::Surface(
                            eidolon_core::error::SurfaceError::OutOfMemory,
                        )) => {
                            event_loop.exit();
                        }
                        Err(e) => log::error!("Render error: {:?}", e),
                    }
                }
                if let Some(window) = &self.window {
                    window.request_redraw();
                }
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use clap::Parser;
    use eidolon_core::camera::ViewPreset;
    use eidolon_core::character::SkinType;
    use eidolon_core::visibility::BodyVisibility;

    #[test]
    fn preview_left_drag_pans_without_rotating() {
        let mut interaction = PreviewInteraction::default();
        let mut position = cgmath::Vector3::new(0.0, 0.0, 0.0);
        let mut camera = Camera::default();

        interaction.mouse_input(winit::event::MouseButton::Left, true);
        interaction.cursor_moved(100.0, 100.0, &mut position, &mut camera);
        interaction.cursor_moved(120.0, 110.0, &mut position, &mut camera);

        assert_ne!(position, cgmath::Vector3::new(0.0, 0.0, 0.0));
        assert_eq!(camera.yaw, 180.0);
        assert_eq!(camera.pitch, 90.0);
    }

    #[test]
    fn headless_preview_loads_character_and_renders_visibility_state() {
        let renderer = Renderer::new().expect("create headless preview renderer");
        let skin = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("..")
            .join("..")
            .join("resources")
            .join("bingling_sama.png");
        let mut body_visibility = BodyVisibility::default();
        body_visibility.set_outer_layers(false);
        let state = SceneState {
            skin_type: SkinType::Classic,
            nametag: None,
            nametag_see_through: true,
            back_equipment_kind: None,
            posture: crate::args::PostureCli::Walk.into(),
            position: cgmath::Vector3::new(0.0, 0.0, 0.0),
            rotation: cgmath::Vector3::new(0.0, 0.0, 0.0),
            body_visibility,
        };

        let character = load_preview_character(
            &renderer,
            skin.to_str().expect("skin path"),
            &state,
            None,
            None,
        )
        .expect("load headless preview character");
        let image = renderer
            .render(&character, &Camera::default(), 200, 150)
            .expect("render headless preview character");

        assert!(image.pixels().any(|pixel| pixel[3] > 0));
        assert_eq!(renderer.body_draw_count(), 6);
    }

    #[test]
    fn preview_right_drag_rotates_in_pointer_direction_and_clamps_pitch() {
        let mut interaction = PreviewInteraction::default();
        let mut position = cgmath::Vector3::new(0.0, 0.0, 0.0);
        let mut camera = Camera::default();

        interaction.mouse_input(winit::event::MouseButton::Right, true);
        interaction.cursor_moved(100.0, 100.0, &mut position, &mut camera);
        interaction.cursor_moved(120.0, -1000.0, &mut position, &mut camera);

        assert_eq!(camera.yaw, 172.0);
        assert_eq!(camera.pitch, 1.0);
        assert_eq!(position, cgmath::Vector3::new(0.0, 0.0, 0.0));
    }

    #[test]
    fn preview_scroll_zooms_with_safe_limits() {
        let mut interaction = PreviewInteraction::default();
        let mut position = cgmath::Vector3::new(0.0, 0.0, 0.0);
        let mut camera = Camera::default();

        interaction.scroll(1.0, &mut position, &mut camera);
        assert!(camera.scale > 1.0);

        interaction.scroll(-1000.0, &mut position, &mut camera);
        assert_eq!(camera.scale, 0.1);

        interaction.scroll(1000.0, &mut position, &mut camera);
        assert_eq!(camera.scale, 10.0);
    }

    #[test]
    fn preview_pan_stays_in_view_plane_after_rotation() {
        let mut interaction = PreviewInteraction::default();
        let mut position = cgmath::Vector3::new(0.0, 0.0, 0.0);
        let mut camera = Camera::default();

        interaction.mouse_input(MouseButton::Left, true);
        interaction.cursor_moved(0.0, 0.0, &mut position, &mut camera);
        interaction.cursor_moved(20.0, 10.0, &mut position, &mut camera);
        interaction.mouse_input(MouseButton::Left, false);
        let before = position;

        interaction.mouse_input(MouseButton::Right, true);
        interaction.cursor_moved(220.0, -40.0, &mut position, &mut camera);

        assert_ne!(position, before);
        assert_ne!(position.z, 0.0);
    }

    #[test]
    fn preview_pan_offset_scales_with_zoom() {
        let mut interaction = PreviewInteraction::default();
        let mut position = cgmath::Vector3::new(0.0, 0.0, 0.0);
        let mut camera = Camera::default();

        interaction.mouse_input(MouseButton::Left, true);
        interaction.cursor_moved(0.0, 0.0, &mut position, &mut camera);
        interaction.cursor_moved(20.0, 0.0, &mut position, &mut camera);
        let before = position.x.abs();

        interaction.scroll(1.0, &mut position, &mut camera);

        assert!(position.x.abs() < before);
    }

    #[test]
    fn preview_camera_pan_shifts_target() {
        let mut interaction = PreviewInteraction::default();
        let mut camera = Camera::default();
        let initial_target = camera.target;

        interaction.mouse_input(MouseButton::Left, true);
        interaction.cursor_moved_camera(100.0, 100.0, &mut camera);
        interaction.cursor_moved_camera(120.0, 110.0, &mut camera);

        assert_ne!(camera.target, initial_target);
        assert_eq!(camera.yaw, 180.0);
        assert_eq!(camera.pitch, 90.0);
    }

    #[test]
    fn preview_pan_matches_one_drag_of_twenty_pixels_and_two_drags_of_ten() {
        let mut single = PreviewInteraction::default();
        let mut single_camera = Camera::default();
        single.mouse_input(MouseButton::Left, true);
        single.cursor_moved_camera(100.0, 100.0, &mut single_camera);
        single.cursor_moved_camera(120.0, 100.0, &mut single_camera);

        let mut split = PreviewInteraction::default();
        let mut split_camera = Camera::default();
        split.mouse_input(MouseButton::Left, true);
        split.cursor_moved_camera(100.0, 100.0, &mut split_camera);
        split.cursor_moved_camera(110.0, 100.0, &mut split_camera);
        split.mouse_input(MouseButton::Left, false);
        split.mouse_input(MouseButton::Left, true);
        split.cursor_moved_camera(120.0, 100.0, &mut split_camera);

        assert_eq!(single_camera.target, split_camera.target);
    }

    #[test]
    fn preview_camera_pan_follows_screen_axes_at_default_view() {
        let mut interaction = PreviewInteraction::default();
        let mut camera = Camera::default();
        interaction.mouse_input(MouseButton::Left, true);
        interaction.cursor_moved_camera(100.0, 100.0, &mut camera);
        // Drag right 100px and up 50px. Default view (yaw 180°, pitch 90°):
        // screen-right is world -X, screen-up is world +Y, so grabbing the
        // scene moves the target along +X and -Y.
        interaction.cursor_moved_camera(200.0, 50.0, &mut camera);

        assert!((camera.target[0] - 0.5).abs() < 1.0e-5);
        assert!((camera.target[1] - 0.75).abs() < 1.0e-5);
        assert!(camera.target[2].abs() < 1.0e-5);
    }

    #[test]
    fn preview_camera_pan_keeps_screen_direction_at_top_view() {
        let mut interaction = PreviewInteraction::default();
        let mut camera = Camera {
            target: [8.0, 1.0, 8.0],
            ..Camera::default()
        };
        camera.set_view_preset(ViewPreset::Top);
        interaction.mouse_input(MouseButton::Left, true);
        interaction.cursor_moved_camera(100.0, 100.0, &mut camera);
        // Drag straight up 50px. Top view: screen-up is world +Z, so only the
        // Z component of the target moves, along -Z.
        interaction.cursor_moved_camera(100.0, 50.0, &mut camera);

        assert!((camera.target[0] - 8.0).abs() < 1.0e-5);
        assert!((camera.target[1] - 1.0).abs() < 1.0e-5);
        assert!((camera.target[2] - 7.75).abs() < 1.0e-5);
    }

    #[test]
    fn preview_playback_pauses_seeks_scales_time_and_ignores_long_gaps() {
        let start = std::time::Instant::now();
        let mut playback = PreviewPlayback::new(AnimationPreset::Walk, true);

        playback.tick(start);
        playback.tick(start + std::time::Duration::from_millis(100));
        assert_eq!(playback.elapsed(), std::time::Duration::from_millis(100));

        playback.toggle(start + std::time::Duration::from_millis(100));
        playback.tick(start + std::time::Duration::from_millis(200));
        assert_eq!(playback.elapsed(), std::time::Duration::from_millis(100));
        playback.seek_frames(1);
        assert_eq!(
            playback.elapsed(),
            std::time::Duration::from_millis(100) + std::time::Duration::from_secs_f64(1.0 / 30.0)
        );

        playback.toggle(start + std::time::Duration::from_millis(200));
        playback.set_speed(2.0);
        playback.tick(start + std::time::Duration::from_millis(250));
        assert_eq!(
            playback.elapsed(),
            std::time::Duration::from_millis(200) + std::time::Duration::from_secs_f64(1.0 / 30.0)
        );
        playback.tick(start + std::time::Duration::from_secs(2));
        assert_eq!(
            playback.elapsed(),
            std::time::Duration::from_millis(200) + std::time::Duration::from_secs_f64(1.0 / 30.0)
        );
    }

    #[test]
    fn preview_posture_selects_the_animation_used_when_playback_starts() {
        let args = crate::args::Args::try_parse_from([
            "eidolon",
            "preview",
            "skin.png",
            "--posture",
            "fly",
        ])
        .expect("flying preview should parse");

        let crate::args::Command::Preview { scene, .. } = args.command else {
            panic!("Expected Preview");
        };
        let static_posture: Posture = scene.posture.into();
        let mut playback = PreviewPlayback::from_posture(scene.posture);

        assert_eq!(scene.posture, PostureCli::Fly);
        assert_eq!(playback.timeline.preset(), AnimationPreset::Fly);
        assert!(!playback.timeline.is_playing());
        assert_eq!(playback.sample(), static_posture);

        playback.toggle(std::time::Instant::now());
        assert_eq!(playback.sample(), static_posture);
    }

    #[test]
    fn preview_starts_every_animation_from_its_static_representative_frame() {
        for posture in PostureCli::ALL {
            let static_posture: Posture = posture.into();
            let mut playback = PreviewPlayback::from_posture(posture);

            playback.toggle(std::time::Instant::now());

            assert_eq!(playback.sample(), static_posture, "{posture:?}");
        }
    }
}
