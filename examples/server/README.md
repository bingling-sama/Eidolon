# Eidolon HTTP Rendering Server

A resident high-performance HTTP microservice for offscreen Minecraft skin rendering.

## Advantages

- **Zero GPU Cold Start**: `Renderer`, WGPU context, shaders, and OBJ models remain resident in memory. Per-request latency drops from ~400ms down to ~10–25ms.
- **Concurrent Worker Pool**: Render tasks are dispatched to dedicated worker threads with queue buffering and backpressure.
- **In-Memory Image Caching**: Network-fetched skins/capes (e.g. from Mojang CDN) are cached in memory using `moka` LRU cache.
- **Zero Disk Writes**: Rendered frames are encoded directly into memory buffers and streamed to the HTTP response.

## Quick Start

### 1. Docker (Recommended)

```bash
# Start with docker-compose from repository root
docker compose -f examples/server/docker-compose.yml up -d --build

# Or from examples/server directory directly
cd examples/server && docker compose up -d --build

# Or build & run directly with Docker
docker build -f examples/server/Dockerfile -t eidolon-server .
docker run -d --name eidolon-server -p 8080:8080 eidolon-server
```

### 2. Native Cargo Run

```bash
# Set headless rendering environment (if running without physical display/GPU)
export LIBGL_ALWAYS_SOFTWARE=1
export MESA_LOADER_DRIVER_OVERRIDE=llvmpipe

# Run server
cargo run --release -p eidolon-server -- --port 8080 --workers 2
```

## CLI / Environment Options

| Flag                 | Env Variable               | Default   | Description                                             |
| -------------------- | -------------------------- | --------- | ------------------------------------------------------- |
| `--host`             | `EIDOLON_HOST`             | `0.0.0.0` | Bind address                                            |
| `-p, --port`         | `EIDOLON_PORT`             | `8080`    | Port to listen on                                       |
| `-w, --workers`      | `EIDOLON_WORKERS`          | `2`       | Number of dedicated GPU worker threads                  |
| `--queue-capacity`   | `EIDOLON_QUEUE_CAPACITY`   | `256`     | Maximum pending render queue depth                      |
| `--cache-entries`    | `EIDOLON_CACHE_ENTRIES`    | `2048`    | Max in-memory texture cache count                       |
| `--cache-max-mb`     | `EIDOLON_CACHE_MAX_MB`     | `256`     | Max memory for cached textures in MB, `0` for no cache  |
| `--cache-ttl`        | `EIDOLON_CACHE_TTL`        | `3600`    | Texture cache TTL in seconds                            |
| `--max-downloads`    | `EIDOLON_MAX_DOWNLOADS`    | `32`      | Max concurrent texture downloads, all requests combined |
| `--scene-downloads`  | `EIDOLON_SCENE_DOWNLOADS`  | `8`       | Max concurrent texture downloads for one scene          |
| `--scene-max-mb`     | `EIDOLON_SCENE_MAX_MB`     | `64`      | Max combined size of one scene's textures in MB         |
| `--texture-dir`      | `EIDOLON_TEXTURE_DIR`      | unset     | Directory local texture paths may be read from          |
| `--allowed-networks` | `EIDOLON_ALLOWED_NETWORKS` | unset     | Non-public IPs or CIDR blocks texture URLs may point to |

### Texture Targets

Every endpoint accepts the same targets for skins, capes, and elytra, each limited to 10 MB:

- **`http(s)` URL**: Only public addresses are contacted. Loopback, private, link-local, and other special-purpose addresses are rejected with HTTP 400, also when a host name resolves to one or a redirect leads to one. To load textures from your own network, list its addresses, e.g. `--allowed-networks 192.168.1.0/24,fd00:1234::/32`. Texture downloads do not use `HTTP_PROXY` / `HTTPS_PROXY`, because a proxy would bypass this check.
- **Base64 data URI**: `data:image/png;base64,...`. The 10 MB limit applies to the decoded image, but a separate 2 MB limit on the whole request body (the default of the web framework, not a texture limit) is reached first. Pass larger images by URL.
- **Local file**: Rejected unless `--texture-dir` is set. Paths are relative to that directory; anything outside it, including through `..` or symlinks, is rejected. Only the server operator should be able to write to it.

## API Endpoints

### SkinRenderMC Full Compatibility Endpoints

The server provides 1:1 drop-in replacement endpoints matching the [SerinaNya/SkinRenderMC](https://github.com/SerinaNya/SkinRenderMC) API.

![SkinRenderMC Preview](../../docs/skinrendermc-preview.png)

_Figure: Dual-view (`both`) rendered output with `#FFFFFF` opaque background (`transparent=false`) and overhead `nametag`._

#### 1. `GET /`

Returns the SkinRenderMC status payload.

```json
{
  "status": 200,
  "msg": "SkinRenderMC"
}
```

#### 2. `GET /url/image/{view}` and `POST /url/image/{view}`

Renders character images by texture URL for a given view (`front`, `back`, or `both`). POST requests seamlessly accept `application/json`, `application/x-www-form-urlencoded`, or URL query parameters.

- **Path Parameter**: `{view}` - `front`, `back`, or `both`.
- **Dimensions**:
  - `front` / `back`: Strictly derived from `definition`: `350 * definition` × `670 * definition` (e.g. 700x1340 at default definition 2.0).
  - `both`: Strictly derived from `definition`: `700 * definition` × `670 * definition` (e.g. 1400x1340 at default definition 2.0), stitching front (left) and back (right).
- **Query / JSON / Form Parameters**:
  - `skinUrl` (string, required): Texture target of the player skin.
  - `capeUrl` (string, optional): Texture target of the player cape.
  - `nameTag` or `nametag` (string, optional): Text for player nameplate above head.
  - `definition` (float, optional, default `2.0`): Resolution multiplier in range `0.8..=3.5`.
  - `transparent` (bool, optional, default `true`): If `false`, transparent areas are blended onto `#FFFFFF` opaque background.
  - `slim` (bool, optional): Overrides Alex 3px arm detection.

```bash
# Render both front and back (GET)
curl "http://127.0.0.1:8080/url/image/both?skinUrl=https://textures.minecraft.net/texture/...&nameTag=Steve" -o both.png

# Render both front and back (POST with JSON)
curl -X POST "http://127.0.0.1:8080/url/image/both" \
  -H "Content-Type: application/json" \
  -d '{"skinUrl": "https://textures.minecraft.net/texture/...", "nameTag": "Steve", "definition": 2.0}' \
  -o both.png
```

#### 3. `GET /url/json/all`

Renders `front`, `back`, and `both` views simultaneously and returns them as Base64 strings in a JSON payload. Respects `transparent=false` by compositing on `#FFFFFF`.

- **Output**:

```json
{
  "front_b64": "...",
  "back_b64": "...",
  "both_b64": "...",
  "backendInfo": {
    "slim": false,
    "serverTimeJs": "Mon Nov 02 2026 15:04:05 GMT+0000 (Coordinated Universal Time)"
  }
}
```

#### 4. `GET /mojang/image/{view}`

Directly queries official Mojang session servers to resolve skin and cape textures and slim model metadata by player username, then renders the requested view (`front`, `back`, or `both`).

- **Query Parameters**:
  - `name` (string, required): Minecraft player username (e.g. `Steve`).
  - Supports all SkinRenderMC options (`definition`, `transparent`, etc.).
- **Default Skin Fallback**: If a player account exists but has never uploaded a custom skin, the service automatically falls back to Mojang's official Steve (classic 4px) or Alex (slim 3px) texture based on the player UUID hash parity.
- **Upstream Error Handling**: Upstream rate limits (HTTP 429) or session server outages (HTTP 5xx) are mapped to HTTP 502 (Bad Gateway) with descriptive error messages instead of false 404 (Not Found).

```bash
curl "http://127.0.0.1:8080/mojang/image/both?name=Steve" -o steve.png
```

#### 5. `GET /littleskin/image/{view}`

Queries LittleSkin Yggdrasil API to resolve player skin, cape textures, and slim model metadata by username, then renders the requested view.

- **Query Parameters**:
  - `name` (string, required): LittleSkin player username.
  - Supports all SkinRenderMC options (`definition`, `transparent`, etc.).
- **Default Skin Fallback & Error Handling**: Same fallback and error handling as Mojang endpoint.

```bash
curl "http://127.0.0.1:8080/littleskin/image/both?name=BinglingTX" -o bingling.png
```

---

### Custom Rendering & Utilities

#### `GET /render` / `POST /render` (Flexible Single View)

#### Parameters

| Parameter                               | Type                   | Default      | Description                                                                             |
| --------------------------------------- | ---------------------- | ------------ | --------------------------------------------------------------------------------------- |
| `skinUrl` (or `skin_url`, `skin`)       | string                 | **Required** | Texture target of the player skin PNG                                                   |
| `capeUrl` (or `cape_url`, `cape`)       | string                 | `None`       | Texture target of the cape PNG                                                          |
| `elytraUrl` (or `elytra_url`, `elytra`) | string                 | `None`       | Texture target of the elytra PNG                                                        |
| `slim`                                  | bool / string          | `false`      | Alex slim arm geometry (`true`, `false`, `1`, `0`)                                      |
| `posture`                               | string                 | `idle`       | `idle`, `walk`, `run`, `wave`, `fly`                                                    |
| `width`                                 | u32                    | `512`        | Image width in pixels                                                                   |
| `height`                                | u32                    | `512`        | Image height in pixels                                                                  |
| `format`                                | string                 | `png`        | `png` or `webp`                                                                         |
| `nametag`                               | string                 | `None`       | Player nameplate rendered above head                                                    |
| `hideInner` / `hide_inner`              | bool                   | `false`      | Hide all base skin meshes                                                               |
| `hideOuter` / `hide_outer`              | bool                   | `false`      | Hide all overlay meshes                                                                 |
| `hideParts` / `hide_parts`              | comma-separated string | `None`       | Hide both layers of `head`, `body`, `right-arm`, `left-arm`, `right-leg`, or `left-leg` |
| `cam_yaw`                               | f32                    | `180.0`      | Camera orbit yaw (degrees)                                                              |
| `cam_pitch`                             | f32                    | `90.0`       | Camera orbit pitch (degrees)                                                            |
| `cam_zoom`                              | f32                    | `1.0`        | Camera zoom multiplier                                                                  |

#### Example Request

```bash
curl "http://127.0.0.1:8080/render?skinUrl=https://textures.minecraft.net/texture/xxx&hideOuter=true&hideParts=right-arm,left-arm" -o player.png
```

#### `POST /scene/render` (Multi-character Scene Rendering)

Renders a 3D scene containing multiple characters specified in JSON. If `camera` is omitted, the camera automatically frames and centers all characters in the scene.

##### Request Body

```json
{
  "viewport": { "width": 800, "height": 600 },
  "camera": {
    "yaw": 180.0,
    "pitch": 90.0,
    "zoom": 1.0,
    "target": [0.0, 1.0, 0.0]
  },
  "characters": [
    {
      "texture": "https://textures.minecraft.net/texture/xxx",
      "skinType": "classic",
      "position": [-0.8, 0.0, 0.0],
      "rotation": [0.0, 15.0, 0.0],
      "animation": "wave",
      "nametag": "Alex"
    },
    {
      "texture": "https://textures.minecraft.net/texture/yyy",
      "backEquipment": {
        "texture": "https://textures.minecraft.net/texture/zzz",
        "kind": "cape"
      },
      "skinType": "slim",
      "position": [0.8, 0.0, 0.0],
      "rotation": [0.0, -15.0, 0.0],
      "animation": "walk",
      "nametag": "Steve"
    }
  ]
}
```

- A scene has 1 to 64 characters.
- Each character supports: `texture` (skin), `skinType` (`classic` or `slim`), `animation` (`idle`, `walk`, `run`, `wave`, `fly`), `loopMode`, `position`, `rotation`, `visibility`, `nametag`, `nametagSeeThrough`, and `backEquipment` (cape or elytra).
- Output format is chosen with the `?format=png|webp` query parameter.

### 2. `GET /health`

Healthcheck endpoint. Returns JSON:

```json
{
  "status": "ok",
  "workers": 2,
  "uptime_secs": 120
}
```

`workers` is the number of render workers that finished initializing. When
none are alive — for example when every worker failed to create its renderer —
the endpoint returns HTTP 503:

```json
{
  "status": "unavailable",
  "reason": "no render workers available",
  "workers": 0,
  "uptime_secs": 120
}
```

## Operational Considerations & Limitations

- **Upstream Rate Limits**: Unauthenticated profile lookups against Mojang (`api.mojang.com` / `sessionserver.mojang.com`) are throttled by Mojang (~600 requests / 10 minutes per IP). LittleSkin endpoints also apply per-IP rate limits.
- **Texture Caching**: Downloaded texture bytes are cached in an in-memory LRU cache (`--cache-entries`, `--cache-max-mb`, `--cache-ttl`).
- **Memory Footprint**: `/url/json/all` concurrently renders three separate views and encodes them to base64, which temporarily allocates multiple image buffers. Ensure worker concurrency (`--workers`) matches host memory capacity.
- **Texture Download Limits**: `--max-downloads` bounds the textures downloaded at the same time across all requests, and `--scene-downloads` how many of them a single scene may use; further downloads wait. A scene is rejected with HTTP 400 once its textures exceed `--scene-max-mb` combined. Player lookups against Mojang and LittleSkin do not count as texture downloads.

## Testing

Run the server microservice test suite:

```bash
cargo test -p eidolon-server
```

The test suite covers:

- Route matching and HTTP status code mappings (`GET /`, `/health`, error handlers)
- POST parameter decoding and Query/Body parameter merging
- Definition resolution scaling calculations (`0.8..=3.5`)
- Opaque `#FFFFFF` background alpha blending
- Mojang/LittleSkin URL percent-encoding (`url_encode`)
- Java-compliant UUID hash parity determination (`default_model_is_alex`) and default Steve/Alex fallback
- Dual-view horizontal stitching and PNG encoding
- Texture target validation: blocked addresses, redirects, local paths, and size limits

## Python Integration (`skinrendermcapi.py`)

Replace `subprocess.run(["eidolon", "render", ...])` with a direct HTTP request:

```python
import httpx

def render_skin(skin_url: str, cape_url: str = None, is_slim: bool = False) -> bytes:
    response = httpx.get(
        "http://127.0.0.1:8080/render",
        params={
            "skinUrl": skin_url,
            "capeUrl": cape_url,
            "slim": is_slim,
            "posture": "idle",
            "width": 512,
            "height": 512,
        },
        timeout=10.0,
    )
    response.raise_for_status()
    return response.content
```
