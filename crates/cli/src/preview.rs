use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use eidolon_core::{
    animation::AnimationPreset,
    camera::Camera,
    error::EidolonError,
    limits::ZOOM_RANGE,
    renderer::Renderer,
};
use winit::application::ApplicationHandler;
use winit::dpi::PhysicalSize;
use winit::event::{ElementState, MouseButton, MouseScrollDelta, WindowEvent};
use winit::event_loop::ActiveEventLoop;
use winit::keyboard::{Key, ModifiersState, NamedKey};
use winit::window::{Window, WindowId};

use crate::args::SceneArgs;
use crate::scene::{load_scene, LoadedScene};

pub struct PreviewApp {
    skin: Option<String>,
    scene_config: Option<PathBuf>,
    args: SceneArgs,
    initial_size: PhysicalSize<u32>,
    transparent: bool,
    renderer: Option<Renderer>,
    window: Option<Arc<Window>>,
    /// Keeps the DirectComposition objects alive for the surface (Windows transparency).
    #[cfg(windows)]
    composition: Option<crate::dcomp::CompositionVisual>,
    scene: Option<PreviewScene>,
    interaction: PreviewInteraction,
    modifiers: ModifiersState,
    load_error: Option<Box<dyn std::error::Error>>,
}

impl PreviewApp {
    pub fn new(
        skin: Option<String>,
        scene_config: Option<PathBuf>,
        args: SceneArgs,
        initial_size: PhysicalSize<u32>,
        transparent: bool,
    ) -> Self {
        Self {
            skin,
            scene_config,
            args,
            initial_size,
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
    pub fn finish(self) -> Result<(), Box<dyn std::error::Error>> {
        self.load_error.map_or(Ok(()), Err)
    }

    fn request_redraw(&self) {
        if let Some(window) = &self.window {
            window.request_redraw();
        }
    }
}

/// The previewed scene with its playback and selected character.
struct PreviewScene {
    loaded: LoadedScene,
    /// Index of the character that `1`-`5` animate.
    selected: usize,
    last_tick: Option<Instant>,
}

impl PreviewScene {
    fn new(loaded: LoadedScene) -> Self {
        let mut scene = Self {
            loaded,
            selected: 0,
            last_tick: None,
        };
        scene.select(0);
        scene
    }

    /// Select a character and highlight it. A lone character is not highlighted, because there
    /// is no other one to tell it from.
    fn select(&mut self, index: usize) {
        self.selected = index;
        let characters = &mut self.loaded.scene.characters;
        let several = characters.len() > 1;
        for (i, character) in characters.iter_mut().enumerate() {
            character.highlighted = several && i == index;
        }
    }

    fn select_next(&mut self) {
        self.select((self.selected + 1) % self.loaded.scene.characters.len());
    }

    fn select_previous(&mut self) {
        let count = self.loaded.scene.characters.len();
        self.select((self.selected + count - 1) % count);
    }

    /// Advance playback to `now` and pose the characters.
    fn tick(&mut self, now: Instant) {
        if let Some(previous) = self.last_tick {
            let delta = now.saturating_duration_since(previous);
            self.loaded.animation.clock_mut().advance(delta);
        }
        if self.loaded.animation.is_finished() {
            self.loaded.animation.clock_mut().pause();
        }
        self.last_tick = Some(now);
        self.loaded.pose();
    }

    /// Keep the time until the next tick from counting as playback.
    fn suspend(&mut self) {
        self.last_tick = None;
    }

    fn toggle_playback(&mut self, now: Instant) {
        self.tick(now);
        let finished = self.loaded.animation.is_finished();
        let clock = self.loaded.animation.clock_mut();
        if clock.is_playing() {
            clock.pause();
            return;
        }
        if finished {
            // Nothing is left to play: start over.
            clock.seek_to(Duration::ZERO);
        }
        clock.play();
    }

    fn animate_selected(&mut self, preset: AnimationPreset, now: Instant) {
        self.tick(now);
        self.loaded
            .animation
            .switch(self.selected, preset, Duration::ZERO);
    }

    fn adjust_speed(&mut self, factor: f32) {
        let clock = self.loaded.animation.clock_mut();
        clock.set_speed(clock.speed() * factor);
    }

    fn key_pressed(&mut self, key: &Key, modifiers: ModifiersState, now: Instant) {
        const FRAME: Duration = Duration::from_nanos(1_000_000_000 / 30);
        match key.as_ref() {
            Key::Named(NamedKey::Space) => self.toggle_playback(now),
            Key::Named(NamedKey::ArrowLeft) => self.loaded.animation.seek_back(FRAME),
            Key::Named(NamedKey::ArrowRight) => self.loaded.animation.clock_mut().seek_by(FRAME),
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

    fn cursor_moved_camera(&mut self, x: f64, y: f64, viewport_height: u32, camera: &mut Camera) {
        if let Some((last_x, last_y)) = self.last_cursor {
            let dx = (x - last_x) as f32;
            let dy = (y - last_y) as f32;
            match self.gesture {
                Some(DragGesture::Orbit) => {
                    camera.yaw -= dx * 0.4;
                    camera.pitch = (camera.pitch + dy * 0.4).clamp(1.0, 179.0);
                }
                Some(DragGesture::Pan) => {
                    // pan_offset keeps the moved object glued to the cursor; the camera
                    // orbits its target, so the scene follows the cursor when the target
                    // moves by the negated offset.
                    let point = cgmath::Vector3::from(camera.target);
                    let moved = point - camera.pan_offset(dx, dy, viewport_height, point);
                    camera.target = [moved.x, moved.y, moved.z];
                }
                None => {}
            }
        }
        self.last_cursor = Some((x, y));
    }

    fn scroll_camera(&mut self, delta: f32, camera: &mut Camera) {
        camera.scale = (camera.scale * 1.1_f32.powf(delta))
            .clamp(*ZOOM_RANGE.start(), *ZOOM_RANGE.end());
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

        match load_scene(
            &renderer,
            self.skin.as_deref(),
            self.scene_config.as_deref(),
            &self.args,
            (size.width, size.height),
        ) {
            Ok(loaded) => self.scene = Some(PreviewScene::new(loaded)),
            Err(error) => {
                self.load_error = Some(error);
                event_loop.exit();
                return;
            }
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
                    self.interaction.cursor_moved_camera(
                        position.x,
                        position.y,
                        viewport_height,
                        &mut scene.loaded.scene.camera,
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
                    self.interaction
                        .scroll_camera(lines, &mut scene.loaded.scene.camera);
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
                    let render_result = renderer.render_scene_frame(&scene.loaded.scene);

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
    use eidolon_core::animation::SceneAnimation;
    use eidolon_core::camera::ViewPreset;
    use eidolon_core::character::Posture;
    use std::path::Path;

    #[test]
    fn preview_left_drag_orbits_in_pointer_direction_and_clamps_pitch() {
        let mut interaction = PreviewInteraction::default();
        let mut camera = Camera::default();

        interaction.mouse_input(winit::event::MouseButton::Left, true, false);
        interaction.cursor_moved_camera(100.0, 100.0, 800, &mut camera);
        interaction.cursor_moved_camera(120.0, -1000.0, 800, &mut camera);

        assert_eq!(camera.target, Camera::default().target);
        assert_eq!(camera.yaw, 172.0);
        assert_eq!(camera.pitch, 1.0);

        interaction.cursor_moved_camera(120.0, 1000.0, 800, &mut camera);
        assert_eq!(camera.pitch, 179.0);
    }

    #[test]
    fn preview_right_drag_pans_without_rotating() {
        let mut interaction = PreviewInteraction::default();
        let mut camera = Camera::default();

        interaction.mouse_input(winit::event::MouseButton::Right, true, false);
        interaction.cursor_moved_camera(100.0, 100.0, 800, &mut camera);
        interaction.cursor_moved_camera(120.0, -1000.0, 800, &mut camera);

        assert_eq!(camera.yaw, 180.0);
        assert_eq!(camera.pitch, 90.0);
        assert_ne!(camera.target, Camera::default().target);
        // The scene follows the cursor: dragging right and up moves the target
        // along world +X (screen-left) and -Y (screen-down).
        assert!(camera.target[0] > 0.0);
        assert!(camera.target[1] < 0.0);
    }

    #[test]
    fn preview_scroll_zooms_with_safe_limits() {
        let mut interaction = PreviewInteraction::default();
        let mut camera = Camera::default();

        interaction.scroll_camera(1.0, &mut camera);
        assert!(camera.scale > 1.0);

        interaction.scroll_camera(-1000.0, &mut camera);
        assert_eq!(camera.scale, 0.1);

        interaction.scroll_camera(1000.0, &mut camera);
        assert_eq!(camera.scale, 10.0);
    }

    #[test]
    fn preview_pan_stays_in_view_plane_after_rotation() {
        let mut interaction = PreviewInteraction::default();
        let mut camera = Camera::default();

        interaction.mouse_input(MouseButton::Left, true, false);
        interaction.cursor_moved_camera(0.0, 0.0, 800, &mut camera);
        interaction.cursor_moved_camera(20.0, 10.0, 800, &mut camera);
        interaction.mouse_input(MouseButton::Left, false, false);
        let before = camera.target;

        interaction.mouse_input(MouseButton::Right, true, false);
        interaction.cursor_moved_camera(220.0, -40.0, 800, &mut camera);

        assert_ne!(camera.target, before);
        assert_ne!(camera.target[2], 0.0);
    }

    #[test]
    fn preview_pan_scales_inversely_with_zoom_and_zoom_does_not_move_the_target() {
        let mut wide = PreviewInteraction::default();
        let mut wide_camera = Camera::default();
        wide.mouse_input(MouseButton::Right, true, false);
        wide.cursor_moved_camera(100.0, 100.0, 800, &mut wide_camera);
        wide.cursor_moved_camera(120.0, 100.0, 800, &mut wide_camera);
        let wide_offset = cgmath::Vector3::from(wide_camera.target)
            - cgmath::Vector3::from(Camera::default().target);

        let mut narrow = PreviewInteraction::default();
        let mut narrow_camera = Camera {
            scale: 2.0,
            ..Camera::default()
        };
        narrow.mouse_input(MouseButton::Right, true, false);
        narrow.cursor_moved_camera(100.0, 100.0, 800, &mut narrow_camera);
        narrow.cursor_moved_camera(120.0, 100.0, 800, &mut narrow_camera);
        let narrow_offset = cgmath::Vector3::from(narrow_camera.target)
            - cgmath::Vector3::from(Camera::default().target);

        // Doubling the zoom halves the world distance a viewport pixel covers.
        assert!((narrow_offset.x - wide_offset.x / 2.0).abs() < 1.0e-6);
        assert!(narrow_offset.y == 0.0);
        assert!(narrow_offset.z.abs() < 1.0e-5);

        // Zooming after a pan no longer recomputes the target.
        let before = wide_camera.target;
        wide.scroll_camera(1.0, &mut wide_camera);
        assert_eq!(wide_camera.target, before);
    }

    #[test]
    fn preview_pan_matches_one_drag_of_twenty_pixels_and_two_drags_of_ten() {
        let mut single = PreviewInteraction::default();
        let mut single_camera = Camera::default();
        single.mouse_input(MouseButton::Right, true, false);
        single.cursor_moved_camera(100.0, 100.0, 800, &mut single_camera);
        single.cursor_moved_camera(120.0, 100.0, 800, &mut single_camera);

        let mut split = PreviewInteraction::default();
        let mut split_camera = Camera::default();
        split.mouse_input(MouseButton::Right, true, false);
        split.cursor_moved_camera(100.0, 100.0, 800, &mut split_camera);
        split.cursor_moved_camera(110.0, 100.0, 800, &mut split_camera);
        split.mouse_input(MouseButton::Right, false, false);
        split.mouse_input(MouseButton::Right, true, false);
        split.cursor_moved_camera(120.0, 100.0, 800, &mut split_camera);

        assert_eq!(single_camera.target, split_camera.target);
    }

    #[test]
    fn preview_shift_left_drag_pans_like_right_drag() {
        let mut shifted = PreviewInteraction::default();
        let mut shifted_camera = Camera::default();
        shifted.mouse_input(MouseButton::Left, true, true);
        shifted.cursor_moved_camera(100.0, 100.0, 800, &mut shifted_camera);
        shifted.cursor_moved_camera(140.0, 130.0, 800, &mut shifted_camera);

        let mut plain = PreviewInteraction::default();
        let mut plain_camera = Camera::default();
        plain.mouse_input(MouseButton::Right, true, false);
        plain.cursor_moved_camera(100.0, 100.0, 800, &mut plain_camera);
        plain.cursor_moved_camera(140.0, 130.0, 800, &mut plain_camera);

        assert_eq!(shifted_camera.target, plain_camera.target);
        assert_eq!(shifted_camera.yaw, 180.0);
        assert_eq!(shifted_camera.pitch, 90.0);
    }

    #[test]
    fn preview_gesture_stays_with_the_button_that_started_the_drag() {
        // Shift+left press pans; releasing Shift mid-drag must not switch to orbit.
        // The gesture is captured in mouse_input at press time, and cursor movement
        // never sees the modifier state again.
        let mut interaction = PreviewInteraction::default();
        let mut camera = Camera::default();
        interaction.mouse_input(MouseButton::Left, true, true);
        interaction.cursor_moved_camera(100.0, 100.0, 800, &mut camera);
        interaction.cursor_moved_camera(140.0, 130.0, 800, &mut camera);
        assert_ne!(camera.target, Camera::default().target);
        assert_eq!(camera.yaw, 180.0);
        assert_eq!(camera.pitch, 90.0);

        // A plain left press orbits; no amount of later movement pans.
        let mut interaction = PreviewInteraction::default();
        let mut camera = Camera::default();
        interaction.mouse_input(MouseButton::Left, true, false);
        interaction.cursor_moved_camera(100.0, 100.0, 800, &mut camera);
        interaction.cursor_moved_camera(140.0, 130.0, 800, &mut camera);
        assert_eq!(camera.target, Camera::default().target);
        assert_ne!(camera.yaw, 180.0);
    }

    #[test]
    fn preview_camera_pan_follows_screen_axes_at_default_view() {
        let mut interaction = PreviewInteraction::default();
        let mut camera = Camera::default();
        interaction.mouse_input(MouseButton::Right, true, false);
        interaction.cursor_moved_camera(100.0, 100.0, 800, &mut camera);
        // Drag right 100px and up 50px. Default view (yaw 180°, pitch 90°):
        // screen-right is world -X, screen-up is world +Y, so the scene follows
        // the cursor when the target moves along +X and -Y by the world distance
        // one viewport pixel covers at the orbit radius (2·4·tan30°/800).
        interaction.cursor_moved_camera(200.0, 50.0, 800, &mut camera);

        assert!((camera.target[0] - 0.5773503).abs() < 1.0e-5);
        assert!((camera.target[1] - 0.7113249).abs() < 1.0e-5);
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
        interaction.mouse_input(MouseButton::Right, true, false);
        interaction.cursor_moved_camera(100.0, 100.0, 800, &mut camera);
        // Drag straight up 50px. Top view: screen-up is world +Z, so only the
        // Z component of the target moves, along -Z.
        interaction.cursor_moved_camera(100.0, 50.0, 800, &mut camera);

        assert!((camera.target[0] - 8.0).abs() < 1.0e-5);
        assert!((camera.target[1] - 1.0).abs() < 1.0e-5);
        assert!((camera.target[2] - 7.7113249).abs() < 1.0e-5);
    }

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
        let loaded = load_scene(&renderer, skin, config, &preview_args(flags), (200, 150));
        PreviewScene::new(loaded.expect("load preview scene"))
    }

    fn skin_preview(flags: &[&str]) -> PreviewScene {
        preview(Some(&skin_path()), None, flags)
    }

    /// A preview of three characters that walk, wave, and fly.
    fn trio_preview() -> PreviewScene {
        configured_preview(serde_json::json!([
            { "skin": skin_path(), "posture": "walk" },
            { "skin": skin_path(), "posture": "wave" },
            { "skin": skin_path(), "posture": "fly" },
        ]))
    }

    fn configured_preview(characters: serde_json::Value) -> PreviewScene {
        let config = serde_json::json!({ "characters": characters });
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
        let characters = &scene.loaded.scene.characters;
        characters.iter().map(|c| c.posture).collect()
    }

    fn position(scene: &PreviewScene) -> Duration {
        scene.loaded.animation.clock().position()
    }

    #[test]
    fn headless_preview_loads_skin_and_renders_visibility_state() {
        let renderer = Renderer::new().expect("create headless preview renderer");
        let args = preview_args(&["--hide-outer", "--posture", "walk"]);
        let loaded = load_scene(&renderer, Some(&skin_path()), None, &args, (200, 150))
            .expect("load headless preview scene");
        let scene = PreviewScene::new(loaded);
        let image = renderer
            .render_scene(&scene.loaded.scene, 200, 150)
            .expect("render headless preview scene");

        assert!(image.pixels().any(|pixel| pixel[3] > 0));
        assert_eq!(renderer.body_draw_count(), 6);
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
        let speed = scene.loaded.animation.clock().speed();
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
            assert!(!scene.loaded.animation.clock().is_playing());

            press(&mut scene, Key::Named(NamedKey::Space), Instant::now());
            assert_eq!(postures(&scene), [still], "{name}");
            assert!(scene.loaded.animation.clock().is_playing());
        }
    }

    #[test]
    fn preview_stops_when_every_character_has_finished_and_space_starts_over() {
        let start = Instant::now();
        let mut scene = configured_preview(serde_json::json!([
            { "skin": skin_path(), "posture": "walk", "loop": false },
            { "skin": skin_path(), "posture": "run", "loop": false },
        ]));
        let first = postures(&scene);
        press(&mut scene, Key::Named(NamedKey::Space), start);
        for frame in 1..=11 {
            scene.tick(start + Duration::from_millis(100) * frame);
        }
        assert!(!scene.loaded.animation.clock().is_playing());
        assert_ne!(postures(&scene), first);

        press(
            &mut scene,
            Key::Named(NamedKey::Space),
            start + Duration::from_secs(3),
        );
        assert!(scene.loaded.animation.clock().is_playing());
        scene.tick(start + Duration::from_secs(3));
        assert_eq!(postures(&scene), first);
    }

    #[test]
    fn preview_plays_every_character_on_the_shared_clock() {
        let start = Instant::now();
        let mut scene = trio_preview();
        press(&mut scene, Key::Named(NamedKey::Space), start);
        scene.tick(start + Duration::from_millis(200));

        let expected = SceneAnimation::new([
            AnimationPreset::Walk,
            AnimationPreset::Wave,
            AnimationPreset::Fly,
        ]);
        let expected: Vec<_> = expected.postures_at(Duration::from_millis(200)).collect();
        assert_eq!(postures(&scene), expected);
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
            let characters = &scene.loaded.scene.characters;
            characters.iter().map(|c| c.highlighted).collect::<Vec<_>>()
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
