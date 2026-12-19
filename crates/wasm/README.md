# @eidolonmc/wasm

[![NPM Version](https://img.shields.io/npm/v/@eidolonmc/wasm.svg)](https://www.npmjs.com/package/@eidolonmc/wasm)
[![License: MIT](https://img.shields.io/badge/License-MIT-blue.svg)](LICENSE)

WebAssembly bindings for **Eidolon**, a Minecraft skin 3D renderer written in Rust.

`@eidolonmc/wasm` enables hardware-accelerated 3D Minecraft skin rendering directly in the browser via WebGPU and WebGL.

## Installation

```bash
npm install @eidolonmc/wasm
# or
pnpm add @eidolonmc/wasm
# or
yarn add @eidolonmc/wasm
```

## Features

- **In-Browser 3D Rendering**: Render directly onto an HTML `<canvas>` element using WebGPU or WebGL.
- **Classic & Slim Player Models**: Accurate Steve and Alex geometry with dual-layer overlay support.
- **Interactive Controls**: Camera orbit, zoom, and procedural animations (`idle`, `walk`, `run`, `wave`, `fly`).
- **Texture Analysis**: In-memory inspection and classification of Minecraft skin textures.
- **Body Visibility**: Independently toggle the inner and outer mesh of each body part.

## Quick Start

```typescript
import { CanvasRenderer, init_logger, inspect_texture } from '@eidolonmc/wasm';

async function main() {
  // Optional: Initialize logging to browser developer console
  init_logger();

  // Inspect skin texture metadata
  const skinBytes = await fetch('/skin.png').then((res) => res.arrayBuffer());
  const report = inspect_texture(new Uint8Array(skinBytes));
  console.log('Texture Type:', report.texture_type); // "SkinClassic" | "SkinSlim"
  console.log('Is Single Layer:', report.is_single_layer);

  // Initialize CanvasRenderer onto an existing HTML canvas
  const canvas = document.getElementById('skin-canvas') as HTMLCanvasElement;
  const renderer = await new CanvasRenderer(canvas);

  // Load character body
  await renderer.load_body(new Uint8Array(skinBytes), report.skin_type === 'Slim');

  // Set pose and camera
  renderer.set_posture('wave');
  renderer.set_camera(180, 85, 1.2); // yaw, pitch, zoom
  renderer.set_view_preset('isometric'); // orthographic; keeps the current zoom and target
  renderer.set_outer_layers_visible(false);
  renderer.set_part_visibility('head', true, true);
  renderer.set_all_parts_visible(true); // restore every body mesh

  // Render a frame
  renderer.render();
}

main();
```

The accepted single-character part names are `head`, `body`, `rightArm`,
`leftArm`, `rightLeg`, and `leftLeg`. The scene entity equivalents are
`set_character_part_visibility`, `set_character_inner_layers_visible`,
`set_character_outer_layers_visible`, and `set_character_all_parts_visible`;
they take the entity ID returned by `add_character`.

## Related Packages

- [`eidolon-core`](https://crates.io/crates/eidolon-core): Rust core rendering engine.
- [`eidolon-cli`](https://crates.io/crates/eidolon-cli): Desktop CLI executable.

## License

Licensed under the [MIT License](https://github.com/bingling-sama/eidolon/blob/main/LICENSE).

### Camera presets

`set_view_preset(name)` accepts `front`, `back`, `left`, `right`, `top`, or `isometric`. It changes the
view angles and switches to an orthographic lens, preserving zoom and target. An unknown name
throws without changing the camera. Use `camera_angles()` to seed an interactive orbit controller
after choosing a preset. `set_camera(yaw, pitch, scale)` preserves the current lens; call
`set_perspective_view()` to restore perspective without changing the framing controls. The corresponding
`set_orthographic_view()` keeps the current orbit. In the example, Custom orthographic restores the
last orbit dragged in orthographic mode, or uses the current angles before the first drag.
