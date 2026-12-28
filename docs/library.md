# Library Usage

Eidolon can be used as a Rust library. The core rendering engine is provided by the `eidolon-core` package (library crate name `eidolon_core`).

## Add Dependency

For local development or within this monorepo, add a path dependency:

```toml
[dependencies]
eidolon_core = { path = "crates/core" }
```

Or alias it to `eidolon`:

```toml
[dependencies]
eidolon = { package = "eidolon-core", path = "crates/core" }
```

Then import types from `eidolon` (or `eidolon_core`).

## Minimal Example

```rust
use eidolon::{
    camera::Camera,
    character::{Character, SkinType},
    output::{write_output, OutputIntent, StaticFormat},
    renderer::Renderer,
};
use std::time::Duration;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let renderer = Renderer::new()?;

    let body = renderer.load_body("skin.png", SkinType::Classic)?;
    let character = Character::from_body(body);           // stand posture by default
    let camera = Camera::new();                            // yaw=180, pitch=90, scale=1.0

    write_output(
        "output.png",
        OutputIntent::Static {
            format: StaticFormat::Png,
            size: (800, 600),
        },
        |_: Duration| renderer.render(&character, &camera, 800, 600),
    )?;

    Ok(())
}
```

Key points:

- `Character` owns its per-character visual resources. It must contain a `Body` or Back equipment.
- `Body` combines a Skin with `SkinType`; single-layer Skins are expanded automatically when loaded.
- Cloning a `Character`, `Body`, or `BackEquipmentAtlas` shares immutable GPU resources. Resources can only be rendered by the `Renderer` that loaded them; load them again for another Renderer.
- `Camera::new()` defaults: yaw 180° (front view), pitch 90° (level), scale 1.0, target `[0.0, 1.0, 0.0]`.
- `StaticFormat` supports `Png` and `WebP`. `OutputIntent` makes the requested format explicit; the output module normalizes the filename extension and returns the final path.
- `AnimationFormat` supports `Gif`, animated `WebP`, `Apng`, and `Avif`. `OutputIntent::Animation` accepts a cycle duration (such as `AnimationPreset::cycle_duration()` or `SceneAnimation::cycle_duration()`), FPS, speed multiplier, loop count, and frame producer, then returns the final path.

## Body Visibility

Each `Character` has a `body_visibility` value controlling the inner and outer mesh
of the head, body, both arms, and both legs. All twelve values are visible by default.

```rust
use eidolon::visibility::BodyPartId;

character.body_visibility.set_outer_layers(false);
character.body_visibility.set_part(BodyPartId::Head, true, true);
```

`inner` is the base skin mesh and `outer` is the hat, jacket, sleeve, or pants overlay
mesh. Visibility is per character, survives skin replacement, and does not hide capes,
elytra, or nametags. `set_all(false)` hides body geometry without unloading the body
or changing camera framing.

## Error Handling

The public API returns `EidolonError`, a typed enum:

```rust
use eidolon::{character::SkinType, error::EidolonError};

match renderer.load_body("skin.png", SkinType::Classic) {
    Ok(body) => { /* ... */ }
    Err(EidolonError::Io(e)) => eprintln!("File error: {e}"),
    Err(EidolonError::Texture(msg)) => eprintln!("Texture error: {msg}"),
    Err(e) => eprintln!("Other error: {e}"),
}
```

Variants: `Io`, `Gpu`, `Model`, `Texture`, `Conversion`, `InvalidPath`, `Output`, `Surface`, `InvalidValue`, `NotFound`, and `InvalidState`. The `Io` variant wraps `std::io::Error`; `Output` covers output validation, encoding, and write failures; `Surface` preserves `wgpu::SurfaceError` so a window loop can recover from `Lost` and exit on `OutOfMemory`.

## Custom Pose Example

```rust
use eidolon::{
    back_equipment::{BackEquipment, BackEquipmentKind},
    camera::Camera,
    character::{Character, DefaultPostures, SkinType, Posture},
    output::{write_output, OutputIntent, StaticFormat},
    renderer::Renderer,
};
use std::time::Duration;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let renderer = Renderer::new()?;
    let body = renderer.load_body("skin.png", SkinType::Slim)?;
    let atlas = renderer.load_back_equipment_atlas("cape.png")?;
    let mut character = Character::from_body(body);
    character.nametag = Some("Steve".to_owned());
    character.nametag_see_through = false; // optional: fully hide occluded pixels
    character.posture = DefaultPostures::WAVE;
    character.rotation.y = 20.0;    // 20° around Y axis
    character.posture.cape_pitch = 10.8;
    character.equip(BackEquipment::new(atlas, BackEquipmentKind::Cape));

    let camera = Camera {
        yaw: 210.0,
        pitch: 90.0,
        scale: 1.2,
        target: [0.0, 1.0, 0.0],
    };

    write_output(
        "wave.png",
        OutputIntent::Static {
            format: StaticFormat::Png,
            size: (1024, 1024),
        },
        |_: Duration| renderer.render(&character, &camera, 1024, 1024),
    )?;

    Ok(())
}
```

## Multi-Character Scene

Manage and render multiple characters in a shared 3D scene using `Scene`:

```rust
use cgmath::Vector3;
use eidolon::{
    camera::Camera,
    character::{Character, DefaultPostures, SkinType},
    output::{write_output, OutputIntent, StaticFormat},
    renderer::Renderer,
    scene::Scene,
};
use std::time::Duration;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let renderer = Renderer::new()?;

    let mut scene = Scene::new(Camera {
        yaw: 200.0,
        pitch: 80.0,
        scale: 1.2,
        target: [0.0, 1.0, 0.0],
    });

    let steve_body = renderer.load_body("steve.png", SkinType::Classic)?;
    let mut steve = Character::from_body(steve_body);
    steve.position = Vector3::new(-1.2, 0.0, 0.0);
    steve.nametag = Some("Steve".to_owned());
    scene.add_character(steve);

    let alex_body = renderer.load_body("alex.png", SkinType::Slim)?;
    let mut alex = Character::from_body(alex_body);
    alex.position = Vector3::new(1.2, 0.0, 0.0);
    alex.posture = DefaultPostures::WAVE;
    alex.nametag = Some("Alex".to_owned());
    scene.add_character(alex);

    write_output(
        "scene.png",
        OutputIntent::Static {
            format: StaticFormat::Png,
            size: (1280, 720),
        },
        |_: Duration| renderer.render_scene(&scene, 1280, 720),
    )?;

    Ok(())
}
```

Multi-character features:

- `Scene::new(camera)` creates a multi-character container with its own camera.
- `scene.add_character(character)` appends character entities. Characters are positioned and rotated in world space via `character.position` and `character.rotation` (`cgmath::Vector3<f32>`).
- `scene.compute_bounding_box()` calculates the combined scene-space AABB bounding box `(Point3<f32>, Point3<f32>)` across all characters.
- `scene.auto_frame_camera(fov_deg, aspect_ratio)` automatically adjusts the camera target position and zoom scale to frame all characters.
- `renderer.render_scene(&scene, width, height)` renders all characters in a single render pass with 4 phases (Phase 0: background, Phase 1: character bodies/layers, Phase 2: occluded translucent nametags, Phase 3: front nametags) and dynamic uniform chunking.

## Scene Backgrounds

A scene can carry a `Background`: a solid `Color`, a 2D `Image` with a fit mode, or an
equirectangular `Panorama` that follows the camera rotation. `Scene::background` defaults to
`None`, which keeps the renderer-wide backdrop clear color (`Renderer::set_clear_color`,
transparent black by default).

```rust
use eidolon_core::background::{Background, BackgroundFit};

// Solid color (overrides the backdrop for this scene):
scene.background = Some(Background::Color([0.09, 0.11, 0.13, 1.0]));

// 2D image composited over the backdrop, with a fill mode:
let image = renderer.load_background_image("bg.png")?; // PNG/JPEG/WebP/…
scene.background = Some(image.with_fit(BackgroundFit::Contain));
// fit modes: Cover (default), Contain (letterbox shows the backdrop), Stretch

// Equirectangular panorama following camera yaw/pitch (pan is ignored):
scene.background = Some(renderer.load_panorama("sky.jpg")?);
```

- `Renderer::load_background_image` / `load_panorama` read from a file; the `_from_memory`
  variants decode bytes (used by the WASM adapter, which caps input slices at 64 MiB).
  Decoding is bounded to 4096px per dimension and 128 MiB.
- Background textures are bound to the renderer that created them; `render_scene` rejects a
  `Scene` whose background belongs to a different renderer context.
- The background is drawn first in the same render pass (depth write off); characters
  alpha-composite over it, so semi-transparent skin pixels show the background through.

## Custom Posture

Build a `Posture` directly. All angles are degrees, 0° = neutral (no rotation from bind pose):

```rust
let posture = Posture {
    cape_pitch: 10.8,        // recommended cape angle for this posture
    body_pitch: 0.0,         // whole-character pitch around its center
    elytra_pitch: 15.0,      // shared Elytra pitch
    elytra_yaw: 0.5729578,   // left-side yaw; mirrored on the right
    elytra_roll: 15.0,       // left-side roll; mirrored on the right
    head_yaw: 0.0,           // 0° = facing forward, positive = turn right
    head_pitch: 0.0,         // 0° = level, positive = look up
    left_arm_roll: 0.0,      // 0° = neutral
    left_arm_pitch: 0.0,     // 0° = arm down, negative = swing forward
    right_arm_roll: 0.0,
    right_arm_pitch: 0.0,
    left_leg_pitch: 0.0,     // 0° = straight down
    right_leg_pitch: 0.0,
};
```

Presets are available via `DefaultPostures`:

| Constant                   | Description                                                            |
| -------------------------- | ---------------------------------------------------------------------- |
| `DefaultPostures::STAND`   | Neutral standing pose; cape 10.8°                                      |
| `DefaultPostures::WAVE`    | Left arm raised in a wave; cape 10.8°                                  |
| `DefaultPostures::WALKING` | Arms and legs in walking swing; cape baseline 10.8°                    |
| `DefaultPostures::RUNNING` | Arms and legs in running swing; cape baseline 54°                      |
| `DefaultPostures::FLYING`  | Horizontal player with neutral limbs, 20° pitch, and 60° elytra spread |

## Procedural Animation

`AnimationPreset` is the stateless sampling primitive: callers provide a time and receive a complete
`Posture`. `SceneAnimation` adds portable playback state, while `AnimationSchedule` provides
deterministic sample times for offline output.

```rust
use eidolon::animation::AnimationPreset;
use std::time::Duration;

let animation = AnimationPreset::Walk;
let time = Duration::from_millis(250);
character.posture = animation.sample(time);

assert_eq!(
    animation.sample(Duration::ZERO),
    animation.sample(animation.cycle_duration()),
);
```

Available presets are `Idle` (4s), `Walk` (1s), `Run` (0.6s), `Wave` (1.2s), and `Fly` (1.5s).

`SceneAnimation` plays one preset per character, for one character or many, on a shared
`AnimationClock`:

```rust
use eidolon::animation::{AnimationPreset, LoopMode, SceneAnimation};
use std::time::Duration;

// One preset per character of `scene`, in the same order.
let mut animation = SceneAnimation::new([AnimationPreset::Walk, AnimationPreset::Wave]);
animation.clock_mut().play();

// Each frame:
animation.clock_mut().advance(frame_delta);
for (character, posture) in scene.characters.iter_mut().zip(animation.postures()) {
    character.posture = posture;
}

// Switch the second character to Fly from the start of its cycle, and play it only once.
animation.switch(1, AnimationPreset::Fly, Duration::ZERO);
animation.set_loop_mode(1, LoopMode::Once);
```

Callers provide frame deltas, so native `Instant` and browser animation timestamps remain in their
adapters. The clock owns speed, play/pause, and seeking, and ignores frame gaps over 250ms. Its
position never wraps: each character repeats its own cycle, or with `LoopMode::Once` plays it once
and holds the last pose until the clock is moved back. Switching a character affects neither the
clock nor the other characters.

`new` and `push` start a character at `AnimationPreset::representative_time()`, the frame used for
still images. `cycle_duration()` is the time after which every looping character is back at its
starting pose. `is_finished()` is true once every character has finished; the clock keeps running
until you pause it.

Set `Character::highlighted` to tint a character gold, for example to mark a selection.

## Skin Conversion

Convert legacy single-layer skins to double-layer without rendering:

```rust
use eidolon::converter;

let img = image::open("old_skin.png")?;
let double_layer = converter::single2double(&img)?;
double_layer.save("new_skin.png")?;
```

The input must have `width == height * 2` (e.g., 64×32). Returns `EidolonError::Conversion` on invalid input.

## Texture Inspection & Classification

Inspect and classify Minecraft skin, cape, or elytra textures from image bytes:

```rust
use eidolon::classifier::{inspect_texture, TextureKind};

let bytes = std::fs::read("skin.png")?;
let report = inspect_texture(&bytes)?;

println!("Detected kind: {}", report.kind.as_str());
println!("Dimensions: {}x{}", report.width, report.height);
println!("HD scale: {}x (is_hd={})", report.hd_scale, report.is_hd);
println!("Can auto-upgrade: {}", report.can_auto_upgrade);
```

Supported kinds include `SkinDoubleLayer`, `SkinSingleLayer`, `Cape`, `Elytra`, `CapeAndElytra`, and `Unknown`.

`inspect_texture` accepts PNG only (by magic bytes, not extension) and enforces the
1024px per-dimension decode ceiling; other containers and oversized inputs return
`EidolonError::Texture` before any pixel buffer is allocated.

## Texture Loading Contract

All texture decode entry points (`RawSkin::from_memory` / `from_file` / `from_image`,
`RawCapeAtlas::from_memory` / `from_file`, `decode_skin_image`, `inspect_texture`,
`check_bytes`) accept **PNG only**, decided by magic bytes. ICO containers are rejected
with a dedicated error, and every dimension check runs before any pixel buffer is
allocated:

- Skins must be 64x64 or 64x32 (or an integer HD multiple), up to 16x HD (1024x1024).
  Non-square / non-2:1 / non-64-multiple shapes are rejected.
- Cape / elytra atlases must be 64x32 or an integer HD multiple, up to 16x HD (1024x512).
- Decoding runs under a per-dimension ceiling of 1024px and a 16 MiB allocation budget.
- `decode_skin_image(&[u8])` decodes skin bytes under the skin dimension contract.
  `inspect_texture` and `check_bytes` apply the same PNG-only gate and ceilings without
  the shape contract (in `check_bytes`, a decodable non-PNG still yields a
  `texture.format` finding instead of an error).

Decode failures return `EidolonError::Texture`.

## Texture Specification Check

Validate a texture against the Minecraft asset-specification rule set (`.trellis/research/check-texture-rules.md`). Judgments use only UV layout and alpha — RGB content is never read, and the image is never rewritten or converted:

```rust
use eidolon::check::{check_bytes, CheckKind, CheckOptions, Severity};

let bytes = std::fs::read("skin.png")?;
let opts = CheckOptions::default(); // min_level: Info, no ignored rules
let report = check_bytes(&bytes, CheckKind::Classic, &opts)?;

// The summary always reflects the complete judgment; `findings` is
// filtered by `opts.min_level`.
println!("Summary: {} error, {} warn, {} info", report.summary.error, report.summary.warn, report.summary.info);
for finding in &report.findings {
    println!("[{}] {}: {}", finding.severity.as_str(), finding.id, finding.message);
}

// Exit-code style verdict: false on errors, or on warnings with `strict`.
assert!(report.is_clean(false));
```

Key API:

- `CheckKind::{Classic, Slim, Cape}` — the texture kind to validate (`Cape` covers cape/elytra atlases).
- `CheckOptions { min_level, ignore }` — `min_level` filters the returned `findings` (the `summary` always counts everything); `ignore` removes rule IDs (e.g. `"texture.hd_scale"`) from scanning, judgment, and exit codes entirely. `with_min_level` / `with_ignore` builder helpers are provided.
- `check_bytes(&[u8], kind, &opts) -> Result<Report, EidolonError>` — validates raw bytes and enforces the PNG-only gate by file header (not extension). A decodable non-PNG yields a `texture.format` error finding; undecodable bytes, ICO containers, and textures exceeding the 1024px per-dimension decode ceiling return `Err`.
- `check_image(&DynamicImage, kind, &opts) -> Report` — validates already-decoded data (no format gate).
- `Report { kind, width, height, scale, findings, summary }` with `Report::is_clean(strict)` and `Report::has_errors()` (the error-only gate reserved for render/preview pre-validation).
- `Finding { id, severity, region, count, first_pixel, message }` — `first_pixel` is `Some(PixelRef { x, y, alpha })` for the first matching pixel in scan order, `None` when the finding has no matching pixel (front gates, empty statements).
- `Severity::{Error, Warn, Info}` — info findings are declarative statements: when visible they always emit one finding (with `count: 0` when nothing matched) and never affect `is_clean`.

## Windowed Preview

For interactive preview, use `Renderer::new_windowed` with a `winit` window:

```rust
use std::sync::Arc;
use winit::window::Window;

let window = Arc::new(/* winit Window */);
let renderer = Renderer::new_windowed(window)?;
let body = renderer.load_body("skin.png", SkinType::Classic)?;
let character = Character::from_body(body);

// In your event loop:
let scene = Scene::with_characters(vec![character.clone()], camera);
renderer.render_scene_frame(&scene)?;
```

A window created with `with_transparent(true)` still presents through an HWND swap chain, which
ignores per-pixel alpha on Windows. To get a transparent background there, create the window
without a redirection surface and let the renderer present into a DirectComposition visual:

```rust
#[cfg(windows)]
let renderer = unsafe { Renderer::new_windowed_composition(visual_ptr, width, height)? };
```

`visual_ptr` is the raw `*mut c_void` behind an `IDCompositionVisual` and must outlive the
renderer. The constructor forces the DX12 backend, the only one that can present into a
composition visual.

## Notes

- `Renderer::new()` and `Renderer::new_windowed()` load both bundled OBJ models from `resources/`, so run from the repository root or keep those resource paths available.
- `Model::load_from_obj_bytes()` is available for loading OBJ data from memory.
- `Camera::scale` (renamed `cam_zoom` in the CLI) magnifies with a lens zoom: the orbit radius is
  fixed and the field of view narrows as `scale` grows.
- `Camera::target` sets the look-at point in world space (default `[0.0, 1.0, 0.0]` centers on the character torso). In interactive preview, panning shifts `target` parallel to the camera view plane.
- `Camera::pan(dx, dy)` moves `target` by a world-space offset along the camera's screen-right and screen-up axes; orbit angles, zoom and projection are unchanged. Callers pass world units directly.
- For cursor-driven panning, `Camera::pan_offset(dx, dy, viewport_height, point)` converts a pixel drag into a world-space offset that keeps `point` glued to the cursor: it uses the camera's actual (zoomed, clamped) field of view and the point's depth, so no hand-tuned sensitivity is needed. `Camera::world_units_per_pixel(viewport_height, depth)` returns the conversion factor alone. The wasm demo and the CLI preview use this for character and camera panning.
- Character rotation is Euler: X first, then Y, then Z.
- Set `Character::nametag` to `Some(name)` to draw an unlit, camera-facing label above the player.
  The label uses the bundled Minecraft pixel font (with Unifont fallback for Unicode), a white glyph shadow, a translucent black
  background, and scene depth testing. Nametags are single-line and limited to 64 characters;
  characters missing from the bundled font use its standard missing-glyph box.
- Nametag spacing is applied along the scene's vertical Y axis after finding the highest point of
  the transformed player collision box's scene-space AABB. The label is centered over that AABB.
  The collision box is 1.8 world units tall and the default gap is 0.5 units.
  Occluded pixels render at 25% opacity by default, followed by the normal depth-tested pass. Set
  `Character::nametag_see_through` to `false` to hide occluded pixels completely.
- Load a shared atlas with `Renderer::load_back_equipment_atlas()`, then construct
  `BackEquipment::new(atlas, BackEquipmentKind::Cape)` or `BackEquipmentKind::Elytra`. Changing
  `BackEquipment::kind` switches presentation without reloading the atlas.
- A Character may contain Back equipment without a Body, so Cape and Elytra can render alone in
  the same player coordinate system. `Posture::cape_pitch` rotates Cape around the top-back
  attachment edge; the skinview3d-compatible default is `10.8` degrees.
- Elytra use the same 2:1 Back equipment atlas format (64x32 or an HD multiple). Posture controls
  the mirrored Elytra pair through `elytra_pitch`, `elytra_yaw`, and `elytra_roll`; both sides
  rotate around the central upper-back attachment, with yaw and roll mirrored on the right.
  `DefaultPostures::FLYING`
  uses `20°` pitch and a `60°` spread; applications can construct other
  snapshots with the same fields. `BackEquipmentKind` makes Cape and Elytra mutually exclusive.

![Elytra rendered from the rear](elytra-preview.png)
