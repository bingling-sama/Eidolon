use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use eidolon_core::{
    animation::AnimationPreset, controller::SceneController, error::EidolonError,
    renderer::Renderer, scene::CharacterId,
};
use winit::application::ApplicationHandler;
use winit::dpi::PhysicalSize;
use winit::event::{ElementState, MouseButton, MouseScrollDelta, WindowEvent};
use winit::event_loop::ActiveEventLoop;
use winit::keyboard::{Key, ModifiersState, NamedKey};
use winit::window::{Window, WindowId};

use crate::args::{SceneArgs, ViewportArgs};
use crate::scene::{load_scene, LoadedScene, PostureOverrides};

pub struct PreviewApp {
    skin: Option<String>,
    scene_config: Option<PathBuf>,
    args: SceneArgs,
    initial_size: PhysicalSize<u32>,
    viewport: ViewportArgs,
    transparent: bool,
    renderer: Option<Renderer>,
    window: Option<Arc<Window>>,
    /// Keeps the DirectComposition objects alive for the surface (Windows transparency).
    #[cfg(windows)]
    composition: Option<crate::dcomp::CompositionVisual>,
    scene: Option<PreviewScene>,
    interaction: PreviewInteraction,
    modifiers: ModifiersState,
    load_error: Option<EidolonError>,
}

impl PreviewApp {
    pub fn new(
        skin: Option<String>,
        scene_config: Option<PathBuf>,
        args: SceneArgs,
        initial_size: PhysicalSize<u32>,
        viewport: ViewportArgs,
        transparent: bool,
    ) -> Self {
        Self {
            skin,
            scene_config,
            args,
            initial_size,
            viewport,
            transparent,
            renderer: None,
            window: None,
            #[cfg(windows)]
            composition: None,
            scene: None,
            interaction: PreviewInteraction::default(),
            modifiers: ModifiersState::empty(),
            load_error: None,
        }
    }

    /// The outcome once the event loop has ended.
    pub fn finish(self) -> Result<(), EidolonError> {
        self.load_error.map_or(Ok(()), Err)
    }

    fn request_redraw(&self) {
        if let Some(window) = &self.window {
            window.request_redraw();
        }
    }

    /// Create the window, renderer and scene, or record the first failure. Errors are surfaced
    /// through [`PreviewApp::finish`] instead of panicking, so a missing skin or scene config
    /// reports a normal non-zero exit code (issue #53).
    fn init(&mut self, event_loop: &ActiveEventLoop) -> Result<(), EidolonError> {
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
        let window = Arc::new(
            event_loop
                .create_window(window_attrs)
                .map_err(|e| EidolonError::gpu(format!("failed to create window: {e}")))?,
        );

        #[cfg(windows)]
        let composition = if composition_enabled {
            Some(crate::dcomp::CompositionVisual::attach(window.as_ref())?)
        } else {
            None
        };

        let size = window.inner_size();
        #[cfg(windows)]
        let mut renderer = if let Some(composition) = &composition {
            unsafe {
                Renderer::new_windowed_composition(composition.as_ptr(), size.width, size.height)
            }?
        } else {
            if self.transparent {
                log::warn!(
                    "DX12 or DirectComposition is unavailable; using an opaque preview background"
                );
            }
            let mut renderer = Renderer::new_windowed(window.clone(), size.width, size.height)?;
            renderer.set_clear_color(0.094, 0.106, 0.129, 1.0);
            renderer
        };

        #[cfg(not(windows))]
        let mut renderer = {
            let mut renderer = Renderer::new_windowed(window.clone(), size.width, size.height)?;
            // The renderer clears to transparent black by default, which is what the offscreen
            // PNG path wants. An opaque window needs its own backdrop.
            if !self.transparent {
                renderer.set_clear_color(0.094, 0.106, 0.129, 1.0);
            }
            renderer
        };

        renderer.resize(size.width, size.height);
        #[cfg(windows)]
        if let Some(composition) = &composition {
            composition.commit();
        }

        let loaded = load_scene(
            &renderer,
            self.skin.as_deref(),
            self.scene_config.as_deref(),
            &self.args,
            &self.viewport,
            Some((size.width, size.height)),
        )?;

        self.scene = Some(PreviewScene::new(loaded));
        self.renderer = Some(renderer);
        #[cfg(windows)]
        {
            self.composition = composition;
        }
        self.window = Some(window);
        Ok(())
    }
}

/// The previewed scene with its playback and selected character, driven by core's
/// [`SceneController`] so camera interaction and playback behave like every other entry point.
struct PreviewScene {
    controller: SceneController,
    posture_overrides: PostureOverrides,
    last_tick: Option<Instant>,
}

impl PreviewScene {
    fn new(loaded: LoadedScene) -> Self {
        let mut scene = Self {
            controller: SceneController::new(loaded.scene),
            posture_overrides: loaded.posture_overrides,
            last_tick: None,
        };
        scene.select_first();
        scene
    }

    /// Select the first character and refresh highlighting.
    fn select_first(&mut self) {
        let first = self.controller.scene().ids().next();
        if let Some(id) = first {
            let _ = self.controller.select(id);
        }
        self.refresh_highlight();
    }

    /// Highlight the selected character; a lone character is not highlighted, because there is no
    /// other one to tell it from.
    fn refresh_highlight(&mut self) {
        let selected = self.controller.selected();
        let ids: Vec<CharacterId> = self.controller.scene().ids().collect();
        let several = ids.len() > 1;
        for id in ids {
            if let Ok(character) = self.controller.scene_mut().get_mut(id) {
                character.highlighted = several && Some(id) == selected;
            }
        }
    }

    fn select_next(&mut self) {
        let ids: Vec<CharacterId> = self.controller.scene().ids().collect();
        if ids.is_empty() {
            return;
        }
        let current = self.controller.selected().unwrap_or(ids[0]);
        let position = ids.iter().position(|id| *id == current).unwrap_or(0);
        let next = ids[(position + 1) % ids.len()];
        if self.controller.select(next).is_ok() {
            self.refresh_highlight();
        }
    }

    fn select_previous(&mut self) {
        let ids: Vec<CharacterId> = self.controller.scene().ids().collect();
        if ids.is_empty() {
            return;
        }
        let count = ids.len();
        let current = self.controller.selected().unwrap_or(ids[0]);
        let position = ids.iter().position(|id| *id == current).unwrap_or(0);
        let previous = ids[(position + count - 1) % count];
        if self.controller.select(previous).is_ok() {
            self.refresh_highlight();
        }
    }

    /// Sample every character's animation at the clock position and apply the fixed joint
    /// overrides.
    fn pose(&mut self) {
        self.controller.scene_mut().apply_animation();
        let ids: Vec<CharacterId> = self.controller.scene().ids().collect();
        for id in ids {
            if let Ok(character) = self.controller.scene_mut().get_mut(id) {
                character.posture = self.posture_overrides.apply(character.posture);
            }
        }
    }

    /// Advance playback to `now` and pose the characters.
    fn tick(&mut self, now: Instant) {
        if let Some(previous) = self.last_tick {
            let delta = now.saturating_duration_since(previous);
            self.controller.scene_mut().clock_mut().advance(delta);
        }
        if self.controller.scene().is_finished() {
            self.controller.pause();
        }
        self.last_tick = Some(now);
        self.pose();
    }

    /// Keep the time until the next tick from counting as playback.
    fn suspend(&mut self) {
        self.last_tick = None;
    }

    fn toggle_playback(&mut self, now: Instant) {
        self.tick(now);
        let finished = self.controller.scene().is_finished();
        if self.controller.scene().clock().is_playing() {
            self.controller.pause();
            return;
        }
        if finished {
            // Nothing is left to play: start over.
            self.controller.seek(Duration::ZERO);
        }
        self.controller.play();
    }

    fn animate_selected(&mut self, preset: AnimationPreset, now: Instant) {
        self.tick(now);
        if let Some(id) = self.controller.selected() {
            let _ = self
                .controller
                .scene_mut()
                .switch(id, preset, Duration::ZERO);
        }
    }

    fn adjust_speed(&mut self, factor: f32) {
        let speed = self.controller.scene().clock().speed() * factor;
        let _ = self.controller.set_speed(speed);
    }

    fn key_pressed(&mut self, key: &Key, modifiers: ModifiersState, now: Instant) {
        const FRAME: Duration = Duration::from_nanos(1_000_000_000 / 30);
        match key.as_ref() {
            Key::Named(NamedKey::Space) => self.toggle_playback(now),
            Key::Named(NamedKey::ArrowLeft) => self.controller.scene_mut().seek_back(FRAME),
            Key::Named(NamedKey::ArrowRight) => {
                self.controller.scene_mut().clock_mut().seek_by(FRAME)
            }
            Key::Named(NamedKey::Tab) if modifiers.shift_key() => self.select_previous(),
            Key::Named(NamedKey::Tab) => self.select_next(),
            Key::Character("1") => self.animate_selected(AnimationPreset::Idle, now),
            Key::Character("2") => self.animate_selected(AnimationPreset::Walk, now),
            Key::Character("3") => self.animate_selected(AnimationPreset::Run, now),
            Key::Character("4") => self.animate_selected(AnimationPreset::Wave, now),
            Key::Character("5") => self.animate_selected(AnimationPreset::Fly, now),
            Key::Character("-") => self.adjust_speed(0.8),
            Key::Character("+" | "=") => self.adjust_speed(1.25),
            _ => {}
        }
    }
}

/// What a held drag does. Decided when the button goes down, so changing
/// modifiers mid-drag never switches between orbit and pan.
#[derive(Clone, Copy, PartialEq)]
enum DragGesture {
    Orbit,
    Pan,
}

#[derive(Default)]
struct PreviewInteraction {
    left_pressed: bool,
    right_pressed: bool,
    gesture: Option<DragGesture>,
    last_cursor: Option<(f64, f64)>,
}

impl PreviewInteraction {
    fn mouse_input(&mut self, button: MouseButton, pressed: bool, shift: bool) {
        if button == MouseButton::Left {
            self.left_pressed = pressed;
        } else if button == MouseButton::Right {
            self.right_pressed = pressed;
        }
        if pressed {
            // Left orbits, right or Shift+left pans. The choice sticks for the
            // whole drag: mouse_input only runs on press/release, so later
            // Shift changes cannot change the gesture.
            self.gesture = Some(if button == MouseButton::Right || shift {
                DragGesture::Pan
            } else {
                DragGesture::Orbit
            });
        } else if !self.left_pressed && !self.right_pressed {
            self.gesture = None;
        }
    }

    fn cursor_moved(
        &mut self,
        controller: &mut SceneController,
        x: f64,
        y: f64,
        viewport_height: u32,
    ) {
        if let Some((last_x, last_y)) = self.last_cursor {
            let dx = (x - last_x) as f32;
            let dy = (y - last_y) as f32;
            match self.gesture {
                Some(DragGesture::Orbit) => {
                    let _ = controller.orbit(dx, dy);
                }
                Some(DragGesture::Pan) => {
                    let _ = controller.pan_camera(dx, dy, viewport_height);
                }
                None => {}
            }
        }
        self.last_cursor = Some((x, y));
    }

    fn scroll(&mut self, controller: &mut SceneController, delta: f32) {
        // Wheel deltas are small; clamp the exponent so `1.1^delta` stays finite, letting the
        // controller clamp the resulting zoom to its own limits.
        let factor = 1.1_f32.powf(delta.clamp(-50.0, 50.0));
        let _ = controller.zoom(factor);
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
        if let Err(error) = self.init(event_loop) {
            self.load_error = Some(error);
            event_loop.exit();
        }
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
                self.request_redraw();
            }
            WindowEvent::MouseInput { state, button, .. } => {
                self.interaction.mouse_input(
                    button,
                    state == ElementState::Pressed,
                    self.modifiers.shift_key(),
                );
            }
            WindowEvent::CursorMoved { position, .. } => {
                if let Some(scene) = &mut self.scene {
                    let viewport_height = self
                        .window
                        .as_ref()
                        .map(|window| window.inner_size().height)
                        .unwrap_or(0);
                    self.interaction.cursor_moved(
                        &mut scene.controller,
                        position.x,
                        position.y,
                        viewport_height,
                    );
                }
                self.request_redraw();
            }
            WindowEvent::MouseWheel { delta, .. } => {
                let lines = match delta {
                    MouseScrollDelta::LineDelta(_, y) => y,
                    MouseScrollDelta::PixelDelta(position) => position.y as f32 / 50.0,
                };
                if let Some(scene) = &mut self.scene {
                    self.interaction.scroll(&mut scene.controller, lines);
                }
                self.request_redraw();
            }
            WindowEvent::ModifiersChanged(modifiers) => self.modifiers = modifiers.state(),
            WindowEvent::KeyboardInput { event, .. }
                if event.state == ElementState::Pressed && !event.repeat =>
            {
                if let Some(scene) = &mut self.scene {
                    scene.key_pressed(&event.logical_key, self.modifiers, Instant::now());
                }
                self.request_redraw();
            }
            WindowEvent::Focused(_) => {
                if let Some(scene) = &mut self.scene {
                    scene.suspend();
                }
            }
            WindowEvent::RedrawRequested => {
                if let (Some(renderer), Some(scene)) = (&self.renderer, &mut self.scene) {
                    scene.tick(Instant::now());
                    let render_result = renderer.render_scene_frame(scene.controller.scene());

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
                self.request_redraw();
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use clap::Parser;
    use eidolon_core::camera::Camera;
    use eidolon_core::character::Posture;
    use eidolon_core::scene::Scene;
    use std::path::Path;

    fn make_controller(camera: Camera) -> SceneController {
        SceneController::new(Scene::new(camera))
    }

    #[test]
    fn preview_left_drag_orbits_in_pointer_direction_and_clamps_pitch() {
        let mut interaction = PreviewInteraction::default();
        let mut controller = make_controller(Camera::default());

        interaction.mouse_input(winit::event::MouseButton::Left, true, false);
        interaction.cursor_moved(&mut controller, 100.0, 100.0, 800);
        interaction.cursor_moved(&mut controller, 120.0, -1000.0, 800);

        assert_eq!(controller.scene().camera.target, Camera::default().target);
        assert_eq!(controller.scene().camera.yaw, 172.0);
        assert_eq!(controller.scene().camera.pitch, 1.0);

        interaction.cursor_moved(&mut controller, 120.0, 1000.0, 800);
        assert_eq!(controller.scene().camera.pitch, 179.0);
    }

    #[test]
    fn preview_right_drag_pans_without_rotating() {
        let mut interaction = PreviewInteraction::default();
        let mut controller = make_controller(Camera::default());

        interaction.mouse_input(winit::event::MouseButton::Right, true, false);
        interaction.cursor_moved(&mut controller, 100.0, 100.0, 800);
        interaction.cursor_moved(&mut controller, 120.0, -1000.0, 800);

        assert_eq!(controller.scene().camera.yaw, 180.0);
        assert_eq!(controller.scene().camera.pitch, 90.0);
        assert_ne!(controller.scene().camera.target, Camera::default().target);
        // The scene follows the cursor: dragging right and up moves the target
        // along world +X (screen-left) and -Y (screen-down).
        assert!(controller.scene().camera.target[0] > 0.0);
        assert!(controller.scene().camera.target[1] < 0.0);
    }

    #[test]
    fn preview_scroll_zooms_with_safe_limits() {
        let mut interaction = PreviewInteraction::default();
        let mut controller = make_controller(Camera::default());

        interaction.scroll(&mut controller, 1.0);
        assert!(controller.scene().camera.zoom > 1.0);

        interaction.scroll(&mut controller, -1000.0);
        assert_eq!(controller.scene().camera.zoom, 0.1);

        interaction.scroll(&mut controller, 1000.0);
        assert_eq!(controller.scene().camera.zoom, 10.0);
    }

    #[test]
    fn preview_pan_stays_in_view_plane_after_rotation() {
        let mut interaction = PreviewInteraction::default();
        let mut controller = make_controller(Camera::default());

        interaction.mouse_input(MouseButton::Left, true, false);
        interaction.cursor_moved(&mut controller, 0.0, 0.0, 800);
        interaction.cursor_moved(&mut controller, 20.0, 10.0, 800);
        interaction.mouse_input(MouseButton::Left, false, false);
        let before = controller.scene().camera.target;

        interaction.mouse_input(MouseButton::Right, true, false);
        interaction.cursor_moved(&mut controller, 220.0, -40.0, 800);

        assert_ne!(controller.scene().camera.target, before);
        assert_ne!(controller.scene().camera.target[2], 0.0);
    }

    #[test]
    fn preview_gesture_stays_with_the_button_that_started_the_drag() {
        // Shift+left press pans; releasing Shift mid-drag must not switch to orbit.
        let mut interaction = PreviewInteraction::default();
        let mut controller = make_controller(Camera::default());
        interaction.mouse_input(MouseButton::Left, true, true);
        interaction.cursor_moved(&mut controller, 100.0, 100.0, 800);
        interaction.cursor_moved(&mut controller, 140.0, 130.0, 800);
        assert_ne!(controller.scene().camera.target, Camera::default().target);
        assert_eq!(controller.scene().camera.yaw, 180.0);
        assert_eq!(controller.scene().camera.pitch, 90.0);

        // A plain left press orbits; no amount of later movement pans.
        let mut interaction = PreviewInteraction::default();
        let mut controller = make_controller(Camera::default());
        interaction.mouse_input(MouseButton::Left, true, false);
        interaction.cursor_moved(&mut controller, 100.0, 100.0, 800);
        interaction.cursor_moved(&mut controller, 140.0, 130.0, 800);
        assert_eq!(controller.scene().camera.target, Camera::default().target);
        assert_ne!(controller.scene().camera.yaw, 180.0);
    }

    // ── PreviewScene playback and selection (GPU: requires a headless renderer) ──

    fn preview_args(flags: &[&str]) -> SceneArgs {
        let argv = ["eidolon", "preview", "skin.png"].iter().chain(flags);
        let args = crate::args::Args::try_parse_from(argv).expect("preview flags should parse");
        match args.command {
            crate::args::Command::Preview { scene, .. } => scene,
            _ => panic!("Expected Preview"),
        }
    }

    fn preview(skin: Option<&str>, config: Option<&Path>, flags: &[&str]) -> PreviewScene {
        let renderer = Renderer::new().expect("create headless preview renderer");
        let loaded = load_scene(
            &renderer,
            skin,
            config,
            &preview_args(flags),
            &ViewportArgs {
                width: None,
                height: None,
            },
            Some((200, 150)),
        )
        .expect("load preview scene");
        assert_eq!(loaded.viewport, (200, 150));
        PreviewScene::new(loaded)
    }

    #[test]
    fn preview_frames_the_measured_portrait_window_even_with_explicit_landscape_flags() {
        let renderer = Renderer::new().expect("create headless preview renderer");
        let viewport = ViewportArgs {
            width: Some(300),
            height: Some(200),
        };
        let mut loaded = load_scene(
            &renderer,
            Some(&skin_path()),
            None,
            &preview_args(&[]),
            &viewport,
            Some((150, 300)),
        )
        .unwrap();
        assert_eq!(loaded.viewport, (150, 300));
        let zoom = loaded.scene.camera.zoom;
        loaded
            .scene
            .auto_frame_camera(eidolon_core::limits::DEFAULT_FOV_DEG, 0.5);
        assert!((zoom - loaded.scene.camera.zoom).abs() < f32::EPSILON);
        loaded
            .scene
            .auto_frame_camera(eidolon_core::limits::DEFAULT_FOV_DEG, 1.5);
        assert!(zoom < loaded.scene.camera.zoom);
    }

    fn skin_preview(flags: &[&str]) -> PreviewScene {
        preview(Some(&skin_path()), None, flags)
    }

    /// A preview of three characters that walk, wave, and fly.
    fn trio_preview() -> PreviewScene {
        configured_preview(serde_json::json!([
            skin_character(&skin_path(), "walk", "loop"),
            skin_character(&skin_path(), "wave", "loop"),
            skin_character(&skin_path(), "fly", "loop"),
        ]))
    }

    /// A complete [`SceneSpec`] character: the spec requires every field besides `id`,
    /// `backEquipment` and `nametag`.
    fn skin_character(texture: &str, posture: &str, loop_mode: &str) -> serde_json::Value {
        serde_json::json!({
            "texture": texture,
            "skinType": "classic",
            "animation": posture,
            "loopMode": loop_mode,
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
        })
    }

    fn configured_preview(characters: serde_json::Value) -> PreviewScene {
        let config = serde_json::json!({
            "viewport": { "width": 300, "height": 200 },
            "characters": characters,
        });
        let path = std::env::temp_dir().join(format!(
            "eidolon-preview-{}-{:?}.json",
            std::process::id(),
            std::thread::current().id()
        ));
        std::fs::write(&path, config.to_string()).expect("write config");
        let scene = preview(None, Some(&path), &[]);
        std::fs::remove_file(&path).expect("remove config");
        scene
    }

    fn skin_path() -> String {
        format!(
            "{}/../../resources/bingling_sama.png",
            env!("CARGO_MANIFEST_DIR")
        )
    }

    fn press(scene: &mut PreviewScene, key: Key, now: Instant) {
        scene.key_pressed(&key, ModifiersState::empty(), now);
    }

    fn character(key: &str) -> Key {
        Key::Character(key.into())
    }

    fn postures(scene: &PreviewScene) -> Vec<Posture> {
        scene
            .controller
            .scene()
            .characters()
            .map(|c| c.posture)
            .collect()
    }

    fn position(scene: &PreviewScene) -> Duration {
        scene.controller.scene().clock().position()
    }

    #[test]
    fn preview_playback_pauses_seeks_scales_time_and_ignores_long_gaps() {
        let millis = Duration::from_millis;
        let frame = Duration::from_nanos(33_333_333);
        let start = Instant::now();
        let mut scene = skin_preview(&["--posture", "walk"]);

        press(&mut scene, Key::Named(NamedKey::Space), start);
        scene.tick(start + millis(100));
        assert_eq!(position(&scene), millis(100));

        press(&mut scene, Key::Named(NamedKey::Space), start + millis(100));
        scene.tick(start + millis(200));
        assert_eq!(position(&scene), millis(100));
        press(&mut scene, Key::Named(NamedKey::ArrowRight), start);
        assert_eq!(position(&scene), millis(100) + frame);
        press(&mut scene, Key::Named(NamedKey::ArrowLeft), start);
        assert_eq!(position(&scene), millis(100));

        press(&mut scene, Key::Named(NamedKey::Space), start + millis(200));
        for _ in 0..4 {
            press(&mut scene, character("+"), start);
        }
        let speed = scene.controller.scene().clock().speed();
        assert!((speed - 1.25_f32.powi(4)).abs() < 1.0e-5);
        scene.tick(start + millis(250));
        let after = position(&scene);
        assert_eq!(after, millis(100) + millis(50).mul_f64(speed.into()));
        scene.tick(start + Duration::from_secs(2));
        assert_eq!(position(&scene), after);

        scene.suspend();
        scene.tick(start + millis(2_100));
        assert_eq!(position(&scene), after);
    }

    #[test]
    fn preview_starts_every_animation_from_its_static_representative_frame() {
        for (name, preset) in ["idle", "walk", "run", "wave", "fly"]
            .into_iter()
            .zip(AnimationPreset::ALL)
        {
            let still = preset.sample(preset.representative_time());
            let mut scene = skin_preview(&["--posture", name]);
            assert_eq!(postures(&scene), [still], "{name}");
            assert!(!scene.controller.scene().clock().is_playing());

            press(&mut scene, Key::Named(NamedKey::Space), Instant::now());
            assert_eq!(postures(&scene), [still], "{name}");
            assert!(scene.controller.scene().clock().is_playing());
        }
    }

    #[test]
    fn preview_stops_when_every_character_has_finished_and_space_starts_over() {
        let start = Instant::now();
        let mut scene = configured_preview(serde_json::json!([
            skin_character(&skin_path(), "walk", "once"),
            skin_character(&skin_path(), "run", "once"),
        ]));
        let first = postures(&scene);
        press(&mut scene, Key::Named(NamedKey::Space), start);
        for frame in 1..=11 {
            scene.tick(start + Duration::from_millis(100) * frame);
        }
        assert!(!scene.controller.scene().clock().is_playing());
        assert_ne!(postures(&scene), first);

        press(
            &mut scene,
            Key::Named(NamedKey::Space),
            start + Duration::from_secs(3),
        );
        assert!(scene.controller.scene().clock().is_playing());
        scene.tick(start + Duration::from_secs(3));
        assert_eq!(postures(&scene), first);
    }

    #[test]
    fn number_keys_animate_only_the_selected_character() {
        let now = Instant::now();
        let mut scene = trio_preview();
        let before = postures(&scene);

        press(&mut scene, Key::Named(NamedKey::Tab), now);
        press(&mut scene, character("3"), now);
        scene.tick(now);

        let after = postures(&scene);
        assert_eq!(after[0], before[0]);
        assert_eq!(after[1], AnimationPreset::Run.sample(Duration::ZERO));
        assert_eq!(after[2], before[2]);
    }

    #[test]
    fn tab_cycles_the_highlighted_character_in_both_directions() {
        let now = Instant::now();
        let mut scene = trio_preview();
        let highlighted = |scene: &PreviewScene| {
            scene
                .controller
                .scene()
                .characters()
                .map(|c| c.highlighted)
                .collect::<Vec<_>>()
        };
        assert_eq!(highlighted(&scene), [true, false, false]);
        for expected in [
            [false, true, false],
            [false, false, true],
            [true, false, false],
        ] {
            press(&mut scene, Key::Named(NamedKey::Tab), now);
            assert_eq!(highlighted(&scene), expected);
        }
        scene.key_pressed(&Key::Named(NamedKey::Tab), ModifiersState::SHIFT, now);
        assert_eq!(highlighted(&scene), [false, false, true]);

        let mut single = skin_preview(&[]);
        assert_eq!(highlighted(&single), [false]);
        press(&mut single, Key::Named(NamedKey::Tab), now);
        assert_eq!(highlighted(&single), [false]);
    }
}
