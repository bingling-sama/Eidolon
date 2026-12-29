# Architecture

Eidolon is split into a small CLI binary and a reusable rendering library. The binary parses scene
options and delegates frame rendering to the library. The library owns GPU setup, skin loading,
model loading, frame rendering, and rendered-output policy.

## Workspace Layout

Eidolon is structured as a Cargo + pnpm monorepo:

- `crates/core` (`eidolon-core`): Pure rendering engine library.
  - `src/lib.rs` exposes core modules: `animation`, `assets`, `back_equipment`, `background`, `body`, `camera`, `character`, `check`, `classifier`, `constants`, `converter`, `error`, `model`, `output`, `renderer`, `scene`, `visibility`.
  - `src/animation.rs` provides stateless `AnimationPreset` sampling, stateful playback (`SceneAnimation`, whose characters share an `AnimationClock`), and deterministic `AnimationSchedule` frame times.
  - `src/classifier.rs` provides texture inspection, HD scale detection, and auto-classification (`inspect_texture`, `classify_texture`).
  - `src/output.rs` owns output intent, path resolution, format validation, timing, encoding, and file writing (PNG, WebP, GIF, APNG, AVIF).
  - `src/error.rs` defines `EidolonError` — the typed error enum returned by all public APIs.
  - `src/body.rs` defines `Body`, which owns a Skin and its classic/slim geometry selection.
  - `src/back_equipment.rs` defines the shared Back equipment atlas and Cape/Elytra presentation.
  - `src/camera.rs` computes view and projection matrices for an orbit camera with custom target.
  - `src/character.rs` defines resource ownership, posture presets (0° = neutral for all joints), and character transforms. A Character always contains a Body or Back equipment.
  - `src/scene.rs` defines `Scene` containing multiple `Character` entities, scene AABB calculation, and `auto_frame_camera`.
  - `src/model.rs` loads the classic and slim OBJ meshes from `resources/`. Supports loading from file path or in-memory bytes.
  - `src/converter.rs` implements single-layer to double-layer skin atlas conversion.
  - Private `src/model/cape.rs` and `src/model/elytra.rs` build Renderer-owned geometry using skinview3d atlas mappings.
  - Private `src/texture.rs` uploads PNG atlases and expands legacy single-layer Skins when required.
  - `src/renderer/` contains the shared `wgpu` renderer split into submodules:
    - `mod.rs` — `Renderer` struct: headless + windowed creation, single-pass multi-character rendering with dynamic uniform chunking, public API.
    - `background.rs` — background pass uniforms (viewport/fit/inverse view-projection) and CPU-side mirrors of the shader math.
    - `nametag.rs` — Minecraft / Unifont text rasterization, cached label geometry, and billboard transforms.
    - `pipeline.rs` — wgpu render pipeline creation from the embedded WGSL shader.
    - `readback.rs` — GPU → CPU buffer copy with row-padding, mapped readback to `ImageBuffer`.
    - `uniforms.rs` — per-body-part uniform data, dynamic uniform buffer chunking (up to 16 characters per chunk), `PART_CONFIGS` with `PartId` enum for draw-order safety.
  - `benches/performance_benchmark.rs` defines Criterion benchmark suites for resolution scaling, scene variations, asset loading, image processing, animation sampling, and static/animated exports.
- `crates/cli` (`eidolon-cli`): Command line interface binary (`eidolon`).
  - `src/main.rs`: Lightweight 57-line entry point initializing logger and dispatching parsed CLI subcommands.
  - `src/args.rs`: Clap argument structs and enums (`Cli`, `Command`, `SceneArgs`, `ViewportArgs`, `RenderAnimationArgs`).
  - `src/commands.rs`: Execution handlers for `render`, `convert`, and `identify` subcommands, including `--scene-config` support.
  - `src/preview.rs`: Desktop interactive window loop with `winit` and `wgpu` surface presentation, shared playback clock, and character selection.
  - `src/scene.rs`: Shared scene state resolution, JSON/TOML scene config parsing, posture overrides, and camera computation.
- `crates/wasm` (`eidolon-wasm`): WebAssembly bindings and `@eidolonmc/wasm` npm package.
  - `src/lib.rs`: WASM entry point, logger and panic hook initialization, public re-exports.
  - `src/classifier.rs`: `inspect_texture` JS binding returning `JsTextureReport`.
  - `src/renderer.rs`: `CanvasRenderer` JS bindings: real-time WebGPU canvas presenter, character, animation, and camera methods, and offscreen frame capture.
  - `src/scene.rs`: The scene behind the canvas — character IDs, shared animation clock, and automatic framing — without browser types, so that it is tested natively.
  - `src/error.rs`: Conversion of `EidolonError` to the message that JavaScript receives.
- `examples/rust`: Standalone Rust usage examples depending on `eidolon-core`.
- `examples/wasm`: Web studio application consuming `@eidolonmc/wasm`.
- `examples/server`: Resident high-performance HTTP microservice for offscreen skin rendering with worker thread pool, LRU image caching, and 1:1 SkinRenderMC API drop-in compatibility.

## Render Flow

For `cargo run -- render skin.png`, the flow is:

1. `crates/cli/src/main.rs` and `args.rs` parse CLI arguments into `Command::Render`.
2. `commands.rs` calls `scene::scene_state_and_camera_from_scene` to resolve resource-independent scene state and a `Camera`.
3. `Renderer::new` creates a headless `wgpu` device, queue, render pipeline, and loads both OBJ
   model variants.
4. `Renderer::load_body` reads the PNG Skin, converts a legacy atlas when needed, uploads it, and
   returns a Renderer-context-bound `Body`. The CLI then constructs a `Character` and optionally
   equips a shared Back equipment atlas as Cape or Elytra.
5. `output::write_output` resolves the requested output path and intent, asks Renderer for one or
   more RGBA frames, and writes PNG, WebP, GIF, or Animated WebP. Extension normalization preserves
   the parent directory and returns the final written path.

For each offscreen frame, Renderer creates the render target and submits the render pass. The private
`renderer::readback` module then owns a second ordered submission that copies the completed texture
into a mapped buffer, removes row padding, and returns RGBA pixels. Native mapping waits
synchronously for `Renderer::render`; wasm mapping waits asynchronously for `Renderer::render_async`.
Both adapters share the same layout validation and padding-removal implementation.

When `Character::nametag` is set, the Renderer rasterizes a single-line label texture and stores
the generated GPU resource in that Character. Character clones share the cached resource via `Arc`.
The anchor transforms the player collision box, computes its scene-space AABB, and places the label
at the AABB's horizontal center just above its highest point. An unlit billboard pipeline draws it
after the player mesh. The default path draws a 25%-opacity depth-independent pass followed by the
normal depth-tested pass; the collision box is 1.8 world units tall and the default label gap is
0.5 units; `nametag_see_through = false` skips the first pass.

For `preview`, the same scene data and pipeline are used, but `Renderer::new_windowed` creates a
window surface and `render_scene_frame` presents each frame to the swapchain.

`render` and `preview` load both `<SKIN>` and `--scene-config` into one `LoadedScene`: a `Scene`, a
`SceneAnimation`, and the joint overrides. A skin becomes a scene with one character. The camera is
auto-framed unless the configuration has a `camera` block, then `--view` and the explicit `--cam-*`
flags are applied. Panning in the preview moves `Camera::target`, never a character; the
WASM `pan_character` binding moves a character's world `position` instead.

A `SceneAnimation` holds one `AnimationClock` and, per character, an `AnimationPreset`, the clock
position at which it started, and a `LoopMode`. The clock only counts; each character repeats its
cycle or holds its last pose, and changing one affects neither the clock nor the others. The CLI and
the WASM bindings share this model. Characters start at the representative frame of their posture, which is also what static
rendering shows; preview starts paused on it. For `render --animate`, an `AnimationSchedule` samples
the common cycle of all characters uniformly, applies explicit Posture overrides in its frame
producer, and passes each RGBA frame to `output::write_output`. GIF delays and
WebP timestamps remain output-adapter concerns and use cumulative rounding so fractional frame
durations do not drift. The Renderer remains responsible only for individual frames.

## Model And Skin Assumptions

The bundled OBJ files are expected to contain these object names:

- `Head`, `Hat Layer`
- `Body`, `Body Layer`
- `Right Arm`, `Right Arm Layer`
- `Left Arm`, `Left Arm Layer`
- `Right Leg`, `Right Leg Layer`
- `Left Leg`, `Left Leg Layer`

`SkinType::Classic` uses `resources/classic.obj`; `SkinType::Slim` uses `resources/slim.obj`.
Textures are sampled with nearest filtering so Minecraft skin pixels stay crisp.

## Coordinate And Angle Conventions

- **Camera**: yaw and pitch are degrees. `yaw` orbits around the Y axis (0° = front-right, 180° = front). `pitch` is measured from horizontal (90° = level). The eye orbits `Camera::target` (`(0, 1, 0)` by default) at a constant radius.
- **Camera scale** (CLI: `--cam-zoom`): positive. Larger = closer, implemented as a lens zoom:
  the orbit radius stays fixed and the field of view narrows (clamped to 1-120 degrees).
- **Posture**: all joint angles are degrees. 0° = neutral (no rotation from the model's bind pose). Positive yaw turns the head right. Positive pitch tilts the head up / swings limbs forward.
- **Elytra posture**: the mirrored pair rotates around the central upper-back attachment at `(0, 1.5, 0.125)`. Pitch is shared; yaw and roll describe the left side and are mirrored on the right. Local XYZ Euler angles use the upstream `Rz × Ry × Rx` matrix order. `FLYING` uses 20° pitch and a 60° spread.
- **Character rotation**: Euler rotation in X, then Y, then Z order, applied before per-joint matrices.
- **Pivot articulation**: `body_pitch` rotates the full character around `(0, 1, 0)`. Each limb then rotates around a hardcoded joint pivot (e.g., right arm at `(0.3125, 1.375, 0.0)`). The transform is `base × translate(pivot) × rotate × translate(-pivot)`.

## Body Part Ordering

The renderer draws six body parts in a fixed order: Head → Right Arm → Left Arm → Right Leg → Left Leg → Body. Both the uniform computation and the draw loop consume `PART_CONFIGS` in `uniforms.rs`, which carries a `PartId` enum per entry. This guarantees the uniform upload and vertex buffer selection stay in sync — reordering `PART_CONFIGS` automatically reorders both.

## Error Handling

The public API returns `EidolonError` (not `Box<dyn Error>`). Variants:

| Variant                       | Source                                              |
| ----------------------------- | --------------------------------------------------- |
| `Io(std::io::Error)`          | File I/O failures                                   |
| `Image(image::ImageError)`    | Image decoding or processing failures               |
| `Gpu(String)`                 | Adapter, device, pipeline, or buffer failures       |
| `Model(String)`               | Missing or malformed OBJ model parts                |
| `Texture(String)`             | Skin PNG decode or upload failures                  |
| `Conversion(String)`          | Single→double layer conversion errors               |
| `InvalidPath(String)`         | Null bytes or unresolvable paths                    |
| `Output(String)`              | Output validation, encoding, or write failures      |
| `Surface(SurfaceError)`       | Window surface acquisition or presentation failures |
| `InvalidValue(String)`        | An argument outside the accepted set or range       |
| `NotFound(String)`            | A referenced entity, such as a character ID         |
| `InvalidState(String)`        | An operation not possible in the current state      |

Internal `pub(crate)` functions in `readback.rs` and `uniforms.rs` also use `EidolonError`. The WASM
bindings return it as well; JavaScript receives its message.

## Current Limits

- Skins and Back equipment atlases are loaded from PNG paths or PNG bytes.
- Cape and Elytra share one 2:1 Back equipment atlas (64x32 or an HD multiple) and are selected by
  `BackEquipmentKind`. Either presentation can render without a Body.
- Character GPU resources are bound to the Renderer that loaded them. Clones share immutable GPU
  allocations through `Arc`; a different Renderer must load its own resources.
- The renderer expects a usable `wgpu` backend. Headless rendering still creates a GPU adapter.
- Model loading requires the exact object names listed above.
- Nametags are single-line and render at most 64 Unicode characters.
