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
- **Multi-Character Scenes**: Any number of characters, each with its own skin, cape or elytra, nametag, position, and animation.
- **Animation**: Procedural animations (`idle`, `walk`, `run`, `wave`, `fly`) on one shared clock.
- **Camera**: Automatic framing, orbit and zoom, and orthographic view presets.
- **Backgrounds**: Solid colors, images, and panoramas.
- **Texture Analysis**: In-memory inspection and classification of Minecraft skin textures.
- **Body Visibility**: Independently toggle the inner and outer mesh of each body part.

## Quick Start

```typescript
import { CanvasRenderer, inspect_texture } from '@eidolonmc/wasm';

async function main() {
  const response = await fetch('/skin.png');
  const skin = new Uint8Array(await response.arrayBuffer());

  // Optional: inspect the texture first
  const report = inspect_texture(skin);
  console.log(report.kind, `${report.width}x${report.height}`, report.description);

  // Attach to an existing canvas whose width and height are set
  const canvas = document.getElementById('skin-canvas') as HTMLCanvasElement;
  const renderer = await CanvasRenderer.new(canvas);

  // Add a character and animate it
  const steve = renderer.add_character(skin, 'classic'); // or 'slim'
  renderer.set_character_nametag(steve, 'Steve', true);
  renderer.set_character_animation(steve, 'walk');
  renderer.set_animation_playing(true);

  let last: number | undefined;
  function frame(now: number) {
    renderer.advance_animation(last === undefined ? 0 : (now - last) / 1000);
    last = now;
    renderer.render_frame();
    requestAnimationFrame(frame);
  }
  requestAnimationFrame(frame);
}

main();
```

Log messages go to the browser console; the module sets this up when it loads.

## Characters

`add_character(skin, skin_type)` returns an ID that the other character methods take as their first
argument. A scene needs at least one character: `render_frame` and `capture_frame` throw without any.

| Method                                                                                               | Purpose                                                                                                                                                             |
| ---------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `add_character(skin, skin_type)`                                                                     | Add a character from skin PNG bytes; `skin_type` is `classic` or `slim`                                                                                             |
| `remove_character(id)`, `clear_characters()`                                                         | Remove one character or all of them; IDs start over after clearing                                                                                                  |
| `get_character_count()`                                                                              | Number of characters                                                                                                                                                |
| `set_character_skin(id, skin, skin_type)`                                                            | Replace the skin and arm width                                                                                                                                      |
| `set_character_cape(id, png)`, `set_character_elytra(id, png)`                                       | Put on a cape or elytra, replacing whichever is worn                                                                                                                |
| `clear_character_cape(id)`, `clear_character_elytra(id)`                                             | Take off the cape or elytra; both do the same                                                                                                                       |
| `set_character_nametag(id, name, see_through)`                                                       | Set the nametag; `undefined` or a blank name removes it                                                                                                             |
| `set_character_position(id, x, y, z)`, `set_character_rotation(id, x, y, z)`                         | Place the character in the world; rotation is in degrees. Non-finite values throw and change nothing                                                                |
| `character_position(id)`, `character_rotation(id)`                                                   | Current position or rotation as a `Float32Array` `[x, y, z]`                                                                                                        |
| `reset_character_position(id)`, `reset_character_rotation(id)`                                       | Move the character back to the origin / zero rotation                                                                                                               |
| `pan_character(id, dx, dy, viewport_height)`                                                         | Move the character along the camera view plane so it follows the cursor; `dx`/`dy` in pixels, `viewport_height` the canvas height those pixels are measured against |
| `set_character_part_visibility(id, part, inner, outer)`                                              | Show or hide the two layers of one body part                                                                                                                        |
| `set_character_inner_layers_visible(id, visible)`, `set_character_outer_layers_visible(id, visible)` | Show or hide one layer of every body part                                                                                                                           |
| `set_character_all_parts_visible(id, visible)`                                                       | Show or hide every body mesh                                                                                                                                        |

The body parts are `head`, `body`, `rightArm`, `leftArm`, `rightLeg`, and `leftLeg`.

## Animation

Every character plays its own animation on one shared clock. New characters are `idle`, and the clock
starts paused.

- `set_character_animation(id, name)` plays `idle`, `walk`, `run`, `wave`, or `fly` from the start of
  its cycle.
- `set_character_posture(id, name)` takes the same names but starts from the frame that represents the
  action in a still image, such as the widest swing of `walk`. This does not pause playback: if the
  clock is running, the animation continues from that frame. To keep a still pose, pause the shared
  clock with `set_animation_playing(false)`.

- `set_character_animation_loop(id, looping)` chooses whether the animation repeats, which is the
  default, or plays once and holds its last pose. A repeating animation then ends with its current
  repetition.

None of these affects the clock or the other characters.

- `set_animation_playing(playing)` and `set_animation_speed(speed)` control the clock, and
  `seek_animation(seconds)` moves it.
- `advance_animation(delta_seconds)` moves a playing clock. Call it once per frame.
- `animation_time()` is the position of the clock, which grows without wrapping, and
  `animation_playing()` tells whether it runs.
- `animation_duration()` is the time after which every looping character is back at its starting pose:
  with one character, the length of its animation.
- `animation_finished()` is true once every character has played its animation and none repeats. The
  clock keeps running until you pause it.

These work without characters too.

`set_character_elytra_angles(id, pitch, spread)` fixes a character's elytra until
`reset_character_elytra_angles(id)`. `elytra_pitch(id)` and `elytra_spread(id)` return its current
angles.

## Camera

`add_character` frames all characters for the current canvas size, until you choose a camera with
`set_camera`, `set_view_preset`, `set_orthographic_view`, or `set_perspective_view`. After that the
camera stays as you set it; `clear_characters()` turns automatic framing back on. Moving or removing a
character and resizing the canvas never change the camera.

`set_camera(yaw, pitch, scale)` sets the orbit and zoom, and preserves the current lens and target.
`camera_scale()` returns the current zoom, so that interactive controls can start from the framed one.

`set_view_preset(name)` accepts `front`, `back`, `left`, `right`, `top`, or `isometric`. It changes the
view angles and switches to an orthographic lens, preserving zoom and target. An unknown name
throws without changing the camera. Use `camera_angles()` to seed an interactive orbit controller
after choosing a preset. `set_perspective_view()` restores perspective without changing the framing
controls, and `set_orthographic_view()` keeps the current orbit.

`pan_character(id, dx, dy, viewport_height)` pans a character along the camera's view plane: it
converts the pixel drag into world units from the camera's field of view and the character's depth,
so the character stays glued to the cursor at any zoom. Pass CSS pixels with `canvas.clientHeight`,
or physical pixels with `canvas.height`.

## Canvas, Background, and Export

- `resize(width, height)` updates the surface after the canvas size has changed.
- `set_background(r, g, b, a)` sets the backdrop color, with components from 0 to 1.
- `set_background_image(bytes)` and `set_panorama(bytes)` draw an image or an equirectangular panorama
  over it, `set_background_fit(fit)` accepts `cover`, `contain`, or `stretch`, and
  `clear_background()` removes the image.
- `await capture_frame(width, height, format)` renders off-screen and returns the encoded bytes.
  `format` is `png` (default), `webp`, or `jpeg`.

## Errors

Failing methods throw the message of a core `EidolonError` as a string. Its prefix tells the kind of
error, for example `Invalid value: …` for an unknown name, `Not found: …` for an unknown character ID,
and `Invalid state: …` for rendering a scene without characters.

## Related Packages

- [`eidolon-core`](https://crates.io/crates/eidolon-core): Rust core rendering engine.
- [`eidolon-cli`](https://crates.io/crates/eidolon-cli): Desktop CLI executable.

## License

Licensed under the [MIT License](https://github.com/bingling-sama/eidolon/blob/main/LICENSE).
