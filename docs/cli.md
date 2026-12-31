# Command Line Reference

Eidolon ships a single binary with five subcommands: `render`, `preview`, `convert`, `identify`, and `check`.

## Render

Render a skin to a static image or animation file (headless).

```bash
eidolon render [OPTIONS] <SKIN> [OUTPUT]
```

**Positional arguments:**

| Arg        | Description                                                                                                    | Default                                         |
| ---------- | -------------------------------------------------------------------------------------------------------------- | ----------------------------------------------- |
| `<SKIN>`   | Path to the skin PNG file. Required unless `--scene-config` is specified, and mutually exclusive with it       | _(required unless --scene-config)_              |
| `[OUTPUT]` | Output path. Static: `.png`/`.webp`; animated: `.gif`/`.webp`/`.apng`/`.avif`. Also settable via `-o/--output` | `output.png`, or `output.webp` with `--animate` |

**Options:**

| Flag                            | Description                                                                                                    | Default                                         |
| ------------------------------- | -------------------------------------------------------------------------------------------------------------- | ----------------------------------------------- |
| `--scene-config <PATH>`         | Path to scene configuration file (JSON or TOML)                                                                | _(none)_                                        |
| `-o, --output <PATH>`           | Output path, as an alternative to the positional `[OUTPUT]`; required to name the output with `--scene-config` | `output.png`, or `output.webp` with `--animate` |
| `--width <PX>`                  | Output width in pixels                                                                                         | `800`                                           |
| `--height <PX>`                 | Output height in pixels                                                                                        | `600`                                           |
| `--animate`                     | Render a complete animation cycle of every character instead of one frame                                      | _(disabled)_                                    |
| `--fps <1..60>`                 | Animation frame rate; requires `--animate`                                                                     | `30`                                            |
| `--speed <0.25..4.0>`           | Animation playback speed; requires `--animate`                                                                 | `1.0`                                           |
| `--loop-count <N>`              | Animation loop metadata; `0` means infinite; requires `--animate`                                              | `0`                                             |
| `--slim`                        | Use slim arm geometry (Alex-style, 3px arms)                                                                   | _(classic, 4px)_                                |
| `--nametag <TEXT>`              | Render a Minecraft-style player name above the model                                                           | _(hidden)_                                      |
| `--disable-nametag-see-through` | Fully hide nametag pixels occluded by scene geometry                                                           | _(translucent when occluded)_                   |
| `--cape <PNG>`                  | Render a Cape using the specified Back equipment atlas                                                         | _(no cape)_                                     |
| `--elytra <PNG>`                | Render elytra using a 2:1 cape atlas (64x32 or HD)                                                             | _(no elytra)_                                   |
| `--hide-inner`                  | Hide all base skin meshes; cannot be combined with `--scene-config`                                            | _(disabled)_                                    |
| `--hide-outer`                  | Hide all overlay meshes; cannot be combined with `--scene-config`                                              | _(disabled)_                                    |
| `--hide-parts <PARTS>`          | Hide both layers of comma-separated parts: `head`, `body`, `right-arm`, `left-arm`, `right-leg`, `left-leg`    | _(none)_                                        |
| `--cape-pitch <DEG>`            | Override the selected posture's cape angle                                                                     | _(posture value)_                               |
| `--elytra-pitch <DEG>`          | Override the selected posture's elytra pitch                                                                   | _(posture value)_                               |
| `--elytra-spread <DEG>`         | Override the selected posture's elytra opening angle                                                           | _(posture value)_                               |
| `--view <PRESET>`               | Orthographic view: `front`, `back`, `left`, `right`, `top`, `isometric`                                        | _(perspective)_                                 |
| `--cam-yaw <DEG>`               | Camera orbit yaw in degrees                                                                                    | `180`                                           |
| `--cam-pitch <DEG>`             | Camera orbit pitch in degrees                                                                                  | `90`                                            |
| `--cam-zoom <FLOAT>`            | Camera magnification; higher = larger without moving the camera. Must be 0.1–10                                | _(frame all characters)_                        |
| `--background-image <PATH>`     | 2D background image (PNG/JPEG/WebP/…) rendered behind the scene                                                | _(backdrop color only)_                         |
| `--panorama <PATH>`             | Equirectangular panorama that follows camera yaw/pitch (translation ignored)                                   | _(backdrop color only)_                         |
| `--background-fit <FIT>`        | `cover`, `contain`, or `stretch` for `--background-image` (requires it)                                        | `cover`                                         |
| `--posture <ACTION>`            | Action: `idle`, `walk`, `run`, `wave`, `fly`                                                                   | `idle`                                          |

**Power-user options** (show in `--help` but not `-h`):

| Flag                      | Description                                   |
| ------------------------- | --------------------------------------------- |
| `--head-yaw <DEG>`        | Override head yaw (0° = forward)              |
| `--head-pitch <DEG>`      | Override head pitch (0° = level)              |
| `--left-arm-roll <DEG>`   | Override left arm roll                        |
| `--left-arm-pitch <DEG>`  | Override left arm pitch                       |
| `--right-arm-roll <DEG>`  | Override right arm roll                       |
| `--right-arm-pitch <DEG>` | Override right arm pitch                      |
| `--left-leg-pitch <DEG>`  | Override left leg pitch (0° = straight down)  |
| `--right-leg-pitch <DEG>` | Override right leg pitch (0° = straight down) |
| `--pos-x <FLOAT>`         | Character position X                          | `0` |
| `--pos-y <FLOAT>`         | Character position Y                          | `0` |
| `--pos-z <FLOAT>`         | Character position Z                          | `0` |
| `--rot-x <DEG>`           | Character rotation X                          | `0` |
| `--rot-y <DEG>`           | Character rotation Y                          | `0` |
| `--rot-z <DEG>`           | Character rotation Z                          | `0` |

### Examples

```bash
# Minimal — classic arms, idle pose, 800×600 PNG
eidolon render skin.png

# Slim arms, WebP output
eidolon render skin.png out.webp --slim

# Minecraft-style nametag
eidolon render skin.png --nametag Steve

# Fully hide nametag pixels behind the player or scene geometry
eidolon render skin.png --nametag Steve --disable-nametag-see-through

# Render Cape with an explicit Back equipment atlas
eidolon render skin.png --cape cape.png --cape-pitch 25

# Render elytra with custom pitch and opening angle (mutually exclusive with --cape)
eidolon render skin.png --elytra cape.png --elytra-pitch 18 --elytra-spread 45

# Wave pose, zoomed in, 1024×1024
eidolon render skin.png big.webp --posture wave --cam-zoom 1.5 --width 1024 --height 1024

# Custom camera angle
eidolon render skin.png --cam-yaw 210 --cam-pitch 80 --cam-zoom 1.2

# 2D background image behind the character (mutually exclusive with --panorama)
eidolon render skin.png --background-image bg.png --background-fit contain

# Equirectangular panorama that rotates with the camera
eidolon render skin.png --panorama sky.jpg --cam-yaw 90 --cam-pitch 60

# Override individual joints on top of a posture preset
eidolon render skin.png --posture walk --head-pitch 15 --left-arm-roll 30

# Render multi-character scene from configuration (JSON or TOML); the output is named with -o/--output
eidolon render --scene-config scene.json -o output.png

# Animated exports (GIF, Animated WebP, APNG, AVIF)
eidolon render skin.png walk.gif --animate --posture walk
eidolon render skin.png fly.webp --animate --posture fly --elytra cape.png --fps 60 --speed 1.5
eidolon render skin.png wave.gif --animate --posture wave --loop-count 3 --width 512 --height 512
eidolon render skin.png run.apng --animate --posture run
eidolon render skin.png dance.avif --animate --posture dance
```

### Scene Configuration Format

When rendering or previewing multi-character scenes via `--scene-config <PATH>`, configuration can be provided as JSON or TOML. A formal JSON Schema definition is provided at `schemas/scene.json`.

Example `scene.json`:

```json
{
  "camera": {
    "yaw": 200.0,
    "pitch": 80.0,
    "zoom": 1.2,
    "target": [0.0, 1.0, 0.0]
  },
  "characters": [
    {
      "texture": "steve.png",
      "skinType": "classic",
      "position": [-1.0, 0.0, 0.0],
      "animation": "walk",
      "nametag": "Steve",
      "backEquipment": { "texture": "cape.png", "kind": "cape" }
    },
    {
      "texture": "alex.png",
      "skinType": "slim",
      "position": [1.0, 0.0, 0.0],
      "animation": "wave",
      "nametag": "Alex"
    }
  ]
}
```

`characters` must contain at least one character; a configuration without any is rejected.

If the `camera` block is omitted, the camera automatically auto-frames to encompass all characters in the scene. `<SKIN>` is rendered as a scene with that one character, so it is framed the same way.

An optional `background` block sets the scene background. Exactly one of `color`, `image`, or
`panorama` may be present; image/panorama paths resolve relative to the config file. Explicit
`--background-image` / `--panorama` CLI flags override the configured background.

```json
{
  "background": { "image": { "texture": "bg.png", "fit": "contain" } },
  "characters": [{ "texture": "steve.png" }]
}
```

```json
{
  "background": { "color": [0.09, 0.11, 0.13, 1.0] },
  "characters": [{ "texture": "steve.png" }]
}
```

```json
{ "background": { "panorama": "sky.jpg" }, "characters": [{ "texture": "steve.png" }] }
```

`fit` is `cover` (default), `contain`, or `stretch`; `contain` letterbox areas show the backdrop
color, `color` values are RGBA floats in 0.0–1.0, and the panorama follows the camera
yaw/pitch while ignoring pan (orbit target).

`--view` and the `--cam-*` flags work with both `render` and `preview`, for `<SKIN>` and
`--scene-config` alike. The configured or auto-framed camera is the starting point. A preset replaces the angles and switches to orthographic
projection, preserving the target and zoom. Explicit `--cam-yaw` and `--cam-pitch` then override only
their respective axes, and `--cam-zoom` overrides magnification when supplied; it is absolute, not relative to the
auto-framed magnification. Without `--view`,
the camera remains perspective. `top` looks straight down; `isometric` looks diagonally downward from
35.264° above the horizon (yaw 225°, pitch ≈ 125.264°). Elevation is pitch minus 90°, so equal
foreshortening requires a pitch of `90° + asin(1/√3)`. A pitch of 60° would look up from below.

Format is inferred from the output filename extension. Static output supports PNG (`.png`) and WebP (`.webp`). Animated output supports GIF (`.gif`), WebP (`.webp`), APNG (`.apng`), and AVIF (`.avif`).
The output path must not contain `..` components (directory traversal is rejected).

`--posture` uses exactly the `AnimationPreset` names and is shared by static rendering, animated
rendering, and preview. Static rendering samples a representative frame; Walk and Run use the
quarter-cycle frame, while the other actions use phase zero. With `--animate`, explicit joint,
Cape, and Elytra overrides are applied after every sample.

`--animate` animates every character of a scene with its own `posture`, starting from the
representative frame. The output lasts until all characters are back at that frame: one cycle of the
action for a single character, and the least common multiple of the cycles for several, which is at
most 12 seconds at speed 1.

In a scene configuration, `"loop": false` makes a character play its action once. It then holds its
last pose, also until the end of an animated output. The default is `true`.
Animated WebP preserves full alpha and
uses lossless encoding; APNG preserves 8-bit RGBA frames losslessly; AVIF encodes animated AV1 frames with alpha; GIF quantizes to a 256-color palette, with Floyd-Steinberg dithering for frames exceeding 256 unique colors. Animated output dimensions
must not exceed 2048×2048.

## Preview

Open a live preview window.

```bash
eidolon preview [OPTIONS] <SKIN>
```

Accepts the same scene, camera, posture, and viewport options as `render`, plus all power-user overrides. No output path or format argument. The selected posture is shown at its representative frame with playback paused; `Space` starts the matching animation from that same frame. In a scene, every character plays the action configured as its `posture`.

With `--scene-config`, the initial window size comes from the scene's `viewport`. A single skin
defaults to 800×600. Each of `--width` and `--height` overrides only its own dimension. For example,
`--width 400` requests a 400×200 window for a 300×200 scene. The merged request follows the scene
limit of 1 to 8192 pixels per dimension. If the window manager adjusts the size, the camera uses
the actual window dimensions in physical pixels for initial auto-framing.

In the preview window, drag with the left mouse button to rotate, drag with the right mouse button (or Shift + left drag) to pan, and use the mouse wheel to zoom.
All characters share one clock: `Space` plays or pauses it, Left/Right seek by one nominal 30fps
frame, and `-`/`+` adjust its speed. Playback stops when no character has anything left to play, and
`Space` then starts it over. `1`–`5` switch the selected character to Idle/Walk/Run/Wave/Fly from
phase zero, without affecting the clock or the other characters. The first character is selected initially, and
`Tab`/`Shift+Tab` select the next or previous one. With several characters, the selected one is
tinted gold.

The window uses an opaque dark backdrop by default. `--transparent` switches to a per-pixel
transparent background: Windows renders through a DirectComposition swap chain, macOS and Wayland
use the window's own transparent composition, and X11 needs a compositing window manager (without
one the transparent area shows black).

### Examples

```bash
eidolon preview skin.png
eidolon preview skin.png --slim --cam-zoom 2.0
eidolon preview --scene-config scene.json
eidolon preview skin.png --nametag Steve
eidolon preview skin.png --cape cape.png
eidolon preview skin.png --elytra cape.png
eidolon preview skin.png --posture run --width 1024 --height 768
eidolon preview skin.png --posture walk
eidolon preview skin.png --transparent
eidolon preview skin.png --background-image bg.png --background-fit cover
eidolon preview skin.png --panorama sky.jpg
```

## Convert

Convert a legacy single-layer skin atlas (`width == height × 2`) to a square double-layer atlas.

```bash
eidolon convert <INPUT> [OUTPUT]
```

| Arg        | Description                                | Default      |
| ---------- | ------------------------------------------ | ------------ |
| `<INPUT>`  | Input PNG (width must be twice the height) | _(required)_ |
| `[OUTPUT]` | Output PNG path                            | `output.png` |

### Example

```bash
eidolon convert old_skin.png new_skin.png
```

## Identify

Inspect and classify a Minecraft texture (skin, cape, elytra) and check if it is HD or eligible for auto-upgrade.

```bash
eidolon identify [OPTIONS] <TEXTURE>
```

| Arg / Flag  | Description                          | Default                 |
| ----------- | ------------------------------------ | ----------------------- |
| `<TEXTURE>` | Path to the texture PNG image        | _(required)_            |
| `--json`    | Output the inspection report as JSON | _(human-readable text)_ |

Only PNG input is accepted (decided by magic bytes, not extension), and decoding is
bounded to 1024px per side; other containers and oversized inputs fail with exit code 2.

### Example

```bash
eidolon identify resources/bingling_sama.png
```

Sample output:

```text
File: resources/bingling_sama.png
Kind: SkinDoubleLayer
Dimensions: 64x64
HD: false (scale 1x)
Auto-upgradeable: false
Description: Modern 1.8+ double-layer player skin (standard resolution)
```

JSON output:

```bash
eidolon identify resources/bingling_sama.png --json
```

## Check

Validate a texture against the Minecraft asset-specification rule set. Unlike `identify` (classification), `check` judges whether the asset was authored per the Minecraft specification, using only UV layout and alpha — RGB content is never read, and the image is never rewritten or converted.

```bash
eidolon check <TEXTURE> --kind classic|slim|cape [--json] [--strict]
             [--ignore <ID>]... [--level error|warn|info]
```

| Arg / Flag        | Description                                                                                            | Default                 |
| ----------------- | ------------------------------------------------------------------------------------------------------ | ----------------------- |
| `<TEXTURE>`       | Path to the texture PNG image                                                                          | _(required)_            |
| `--kind <KIND>`   | Texture kind the image must conform to: `classic`, `slim`, or `cape` (cape/elytra share one rule set)  | _(required)_            |
| `--json`          | Output findings as JSON                                                                                | _(human-readable text)_ |
| `--strict`        | Treat warnings as failures (exit code 1)                                                               | _(errors only)_         |
| `--ignore <ID>`   | Rule ID skipped entirely (scanning, judgment, and exit code); repeatable                               | _(none)_                |
| `--level <LEVEL>` | Only show findings at this severity or above; filters the output only, never the judgment or exit code | `info`                  |

**Exit codes:** `0` clean, `1` when errors are found (or warnings with `--strict`), `2` for argument, file-read, or decode failures (including undecodable bytes, ICO containers, and textures exceeding 1024px per side).

### Rules

Front gates (all kinds; failing either skips region matching):

- `texture.format` (error) — decoded format is not PNG (detected from the file header, not the extension)
- `texture.dimensions` (error) — dimensions do not match the kind: `classic` accepts 64×64 / 64×32 and HD multiples, `slim` accepts 64×64 and HD multiples only, `cape` accepts 64×32 integer multiples

Skin rule set (`classic` / `slim`):

- `skin.base_alpha_not_opaque` (error) — any base-layer pixel with `alpha != 255`
- `skin.overlay_fully_opaque` (warn) — every overlay pixel is `alpha == 255` (strict, whole-layer check)
- `skin.unused_uv_nontransparent` (warn) — unsampled pixels with `alpha != 0` (the legacy hat-hack region is excluded for 2:1 layouts only)
- `skin.legacy_hat_hack` (warn) — the legacy `(32,0)-(64,32)` region is fully `alpha >= 128` (triggers `doNotchTransparencyHack`)
- `mc.base_alpha_rewritten` (info; warn under HD) — statement of how many pixels inside the `setNoAlpha` rectangles have `alpha != 255`
- `texture.hd_scale` (warn) — texture scale > 1

Cape / elytra rule set (`cape`):

- `cape.partial_alpha` (warn) — pixels with `0 < alpha < 255` in the cape or elytra faces
- `cape.region_empty` (warn) — the cape faces are entirely transparent
- `atlas.elytra_region_present` (info) — statement of the non-transparent pixel count in the elytra faces (a missing elytra region is valid input)
- `texture.hd_scale` (warn) — texture scale > 1

Info findings are declarative: when visible they always emit one statement (with `count: 0` when nothing matched) and never affect the exit code, even with `--strict`.

### Examples

```bash
eidolon check resources/bingling_sama.png --kind classic
```

Sample output:

```text
File: resources/bingling_sama.png
Kind: classic
Dimensions: 64x64
Scale: 1
Result: OK (0 error, 0 warn, 1 info)
[info] mc.base_alpha_rewritten: 416 pixel(s) in the setNoAlpha rectangles have alpha != 255 (first at (0,0) alpha=0)
```

JSON output:

```bash
eidolon check resources/Turtle_Cape.png --kind cape --json
```

```json
{
  "findings": [
    {
      "count": 205,
      "first_pixel": { "alpha": 255, "x": 34, "y": 2 },
      "id": "atlas.elytra_region_present",
      "message": "elytra region contains 205 non-transparent pixel(s) (first at (34,2) alpha=255)",
      "region": "elytra",
      "severity": "info"
    }
  ],
  "height": 32,
  "kind": "cape",
  "scale": 1,
  "summary": { "error": 0, "info": 1, "warn": 0 },
  "width": 64
}
```

The `--level` flag only filters the findings shown (and the corresponding text lines); the `Result` line and the JSON `summary` always reflect the complete judgment. `first_pixel` is an `{"x","y","alpha"}` object for the first matching pixel in scan order, or `null` for findings without a matching pixel (front gates, empty info statements).

## Help

Use `-h` for a concise option summary or `--help` for the full list including power-user overrides:

```bash
eidolon render -h
eidolon render --help
```

Enable logs with `RUST_LOG=info` when diagnosing rendering or asset-loading problems:

```bash
RUST_LOG=info eidolon render skin.png
```

See `troubleshooting.md` for common errors.
