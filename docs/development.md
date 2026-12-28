# Development

This guide covers the local commands used while changing Eidolon.

## Setup

Install the latest stable Rust toolchain, then build the workspace:

```bash
cargo build
```

Formatting is managed by [dprint](https://dprint.dev) (`dprint.json` at the repo root).
`pnpm install` brings the dprint binary; format or verify with:

```bash
pnpm format
pnpm format:check
```

The renderer loads models and sample textures from `resources/`, so run commands from the repository
root unless you pass absolute paths.

## Useful Commands

```bash
dprint check
cargo clippy --workspace --all-targets --all-features
cargo test -p eidolon-core --lib -- --test-threads=1
cargo test -p eidolon-cli
cargo test -p eidolon-server
cargo run -- render resources/bingling_sama.png
cargo run -- preview resources/bingling_sama.png
cargo bench -p eidolon-core
pnpm --dir examples/wasm run test:e2e
```

`cargo bench` executes in-memory rendering, processing, and transient animation export benchmarks.

## Testing Notes

- **Core Engine Unit Tests** (`crates/core`): Tests cover projection matrices, view presets, skin conversion, texture inspection/classification, animation presets and the shared animation clock, nametag rasterization, model loading, and output encoding. Run with `cargo test -p eidolon-core --lib -- --test-threads=1`.
- **CLI Tests** (`crates/cli`): Tests cover scene camera overrides, argument parsing, default options, and subcommand flags. Run with `cargo test -p eidolon-cli`.
- **Server Microservice Tests** (`examples/server`): Unit and HTTP integration tests cover query deserialization, resolution scaling, parameter merging, URL percent-encoding, date formatting, opaque background blending, default skin fallbacks, dual-view stitching, multi-character scene rendering, and HTTP endpoint routing. Run with `cargo test -p eidolon-server`.
- **WASM Browser E2E Tests** (`examples/wasm`): Playwright tests cover camera presets, custom orbits, WebGPU canvas rendering, playback, responsive controls, and format export in a browser environment. Run with `pnpm --dir examples/wasm run test:e2e`.

Run `cargo test -p eidolon-core --test camera_presets` for all six views. The portable comparison
allows small color and edge differences and rejects black, white and mirrored controls. The Camera
snapshots CI job pins Lavapipe and sets `EIDOLON_EXACT_PRESETS=1` and `INSTA_UPDATE=no` for
byte-for-byte insta PNG checks. For intentional changes, inspect the `camera-presets` artifact and
manually copy approved images into `crates/core/tests/snapshots/camera_presets/` before committing.
CI never accepts changes automatically.

Run `cargo bench -p eidolon-core --bench performance_benchmark -- camera_projection` to compare
perspective and orthographic projection matrix computation.

Smoke-test rendering manually:

```bash
cargo run -- render resources/bingling_sama.png
cargo run -- render resources/bingling_sama.png out.webp --slim --posture wave
cargo run -- identify resources/bingling_sama.png
```

When changing rendering behavior, compare output images before and after the change. The sample
assets in `resources/` cover both classic and slim geometry plus single-layer conversion.

## Adding Assets

For skins:

- Use PNG files.
- Use square double-layer skins such as `64x64`, or legacy single-layer skins where
  `width == height * 2`, such as `64x32`.
- Use `--slim` for 3px arm skins; omit it for classic 4px arm skins.

For OBJ models:

- Preserve the required object names documented in `architecture.md`.
- Keep UVs aligned to Minecraft skin atlas coordinates.
- Confirm both inner and layer meshes render correctly.
