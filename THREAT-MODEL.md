# Threat model: Eidolon Minecraft skin renderer

<!-- threat-model-format: 1 -->

## System

Eidolon is a Rust workspace that decodes Minecraft skin/cape PNGs and renders them with wgpu to image files or a live window: `crates/core` is the engine library, `crates/cli` the `eidolon` binary, `crates/wasm` the `@eidolonmc/wasm` browser bindings. It is consumed three ways: as a crates.io library/CLI run locally, as an npm module inside the browser studio, and as the resident HTTP rendering service in `examples/server` (Docker image published to GHCR, bound to `0.0.0.0:8080`, CORS `Any`, no authentication). The HTTP service is the only network-facing consumer; others run in the caller's own process or browser. Maintainers publish packages and images through GitHub Actions; whoever runs the container operates the service (assumed). Tests (`crates/*/tests`, benches), `examples/wasm` studio, `examples/rust`, `.trellis` scripts, docs and CI configs are not runtime artifacts.

## Principals

- P1 Remote HTTP client: unauthenticated caller that can reach the server port. Controls: URI path/query, JSON or form body, `skinUrl`/`capeUrl`/`elytraUrl`, `name`, `nametag`, definition/dimensions, posture, camera and scene characters. Trusted for: nothing.
- P2 Upstream texture/identity provider: Mojang, LittleSkin, or any host named by a P1 URL. Controls: status codes, profile JSON (UUID, texture URLs, model flag) and image bytes. Trusted for: nothing; responses are parsed defensively.
- P3 Local CLI operator: user invoking `eidolon` on their own machine. Controls: argv, environment, input paths and the output path for `render`/`convert`. Trusted for: reading and writing files their account can access.
- P4 Browser page / JS caller: host page importing `@eidolonmc/wasm`. Controls: byte arrays, canvas handle, nametag strings and camera/visibility values passed to bindings. Trusted for: nothing beyond the browser sandbox.
- P5 Maintainer / CI publisher: owner of the repository and workflow dispatch inputs. Controls: versions, npm dist-tags, workflow toggles, secrets and release tags. Trusted for: publishing and configuration.
- P6 Server operator/deployer: person or orchestrator running the container (assumed). Controls: `EIDOLON_*` env vars, bind host/port, worker and queue counts, container network privileges. Trusted for: configuration.

## Assets

- A1 Confidentiality of internal services and cloud metadata reachable from the server host's network namespace.
- A2 Availability of the rendering service: GPU worker threads, process memory and the bounded request queue.
- A3 Confidentiality of local files readable by the service account running the container.
- A4 Integrity of files the CLI operator is permitted to write (output path chosen on the command line).
- A5 Stability and memory of the browser process embedding the WASM bindings.
- A6 Publishing integrity for crates.io, npm and GHCR artifacts.

## Wanted

- W1 Caller-chosen texture URLs used as outbound GET targets allow SSRF against internal services or metadata endpoints. Where: S1, S2. Why: mitigated — the texture client resolves host names through a custom DNS resolver that keeps only public (or explicitly allowed) addresses, checks literal addresses and every redirect with `NetworkPolicy`, and disables the proxy so targets cannot resolve outside the policy. Enforced: `examples/server/src/target.rs` `NetworkPolicy`, `examples/server/src/fetcher.rs` `build_texture_client`.
- W2 Caller-chosen local paths are opened by the fetcher, enabling reads of service-account-readable files. Where: S1, S2. Why: mitigated — local targets are rejected unless a `LocalTextureRoot` is configured, and the resolved path must canonicalize to a regular file below that root. Enforced: `examples/server/src/target.rs` `LocalTextureRoot::read`.
- W3 Oversized decoded images, extreme dimensions or scene fan-out exhaust worker memory or starve the queue. Where: S1, S3. Why: request-field clamps do not bound decoded-image allocation (assumed).
- W4 Malformed image bytes trigger a panic in a render worker and reduce the worker pool. Where: S3, S4, S6. Why: mitigated — each job runs inside `catch_unwind`; a panicking job is answered with a generic internal error and the worker replaces (and safely drops) its Renderer before taking the next job. Enforced: `examples/server/src/worker.rs` `run_worker`.
- W5 CLI output paths permit writes outside the intended directory (traversal or overwrite). Where: S5. Why: only null-byte and file-name checks are applied (assumed).
- W6 Data-URI and local-file texture targets bypass the 10 MB HTTP response cap. Where: S2. Why: mitigated — data-URI payloads are bounded by their encoded length before decoding and by `MAX_IMAGE_BYTES` after, and local files are read through `LocalTextureRoot` with the same 10 MB cap. Enforced: `examples/server/src/fetcher.rs` `decode_data_uri_payload`, `read_local_texture`; `examples/server/src/target.rs` `LocalTextureRoot::read`.
- W7 Browser-supplied byte slices cause excessive allocation in the WASM inspect/load bindings. Where: S4, S6. Why: no explicit byte-size cap exists at the binding boundary (assumed).
- W8 Release workflow publishes or tags under mismatched inputs. Where: S7. Why: publishing credentials and the tag are high-value targets (assumed).

## Not wanted

## Validation

- V1 A finding must trace a concrete principal-controlled input to a named sink and show a confidentiality, integrity or availability consequence, not only a style issue.
- V2 Check with `cargo test -p eidolon-server -- --test-threads=1`, `cargo test -p eidolon-core`, `cargo test -p eidolon-cli`, `pnpm test:e2e` (WASM studio); example requests are in `examples/server/README.md` and sample textures in `resources/*.png`; the service builds via `cargo build --release -p eidolon-server`.

## Surfaces

### S1 HTTP routing and parameter validation

- paths: `examples/server/src/main.rs`, `examples/server/src/handlers.rs`, `examples/server/src/model.rs`
- reached by: P1
- input: HTTP method, URI path segment `{view}`, query string, and JSON or `x-www-form-urlencoded` body bytes.
- invariants:
  - I1 JSON bodies are parsed through an explicit `Deserializer` so serde_json's recursion limit is kept. Enforced: `examples/server/src/handlers.rs` `parse_post_query`.
  - I2 `{view}` is restricted to `front`, `back`, `both`. Enforced: `examples/server/src/handlers.rs` `parse_view_mode`.
  - I3 A scene request is capped at 64 characters. Enforced: `examples/server/src/handlers.rs` `MAX_SCENE_CHARACTERS`.
  - I4 Dimensions are clamped to 16..4096 and SkinRenderMC definition to 0.8..=3.5. Enforced: `examples/server/src/model.rs` `RenderQuery::dimensions`, `RenderQuery::resolved_definition`, `SceneRenderQuery::dimensions`.
  - I5 Required skin URL and username reject blank values. Enforced: `examples/server/src/model.rs` `resolved_skin_url`, `examples/server/src/handlers.rs` `mojang_image_handler`.
- sinks: `TextureFetcher::fetch` (S2), `RenderWorkerPool::submit` (S3), response header/body construction in `handle_render` and `render_scene_handler`.

### S2 Texture target resolution

- paths: `examples/server/src/fetcher.rs`
- reached by: P1, P2
- input: the caller-selected target string (base64 data URI, http(s) URL, or local path) and upstream profile JSON / image bytes.
- invariants:
  - I6 HTTP texture responses are capped at 10 MB. Enforced: `examples/server/src/fetcher.rs` `MAX_IMAGE_BYTES`.
  - I7 Outbound requests use a 10-second client timeout. Enforced: `examples/server/src/fetcher.rs` `TextureFetcher::new`.
  - I8 Upstream player IDs must be 32 hex digits before being embedded in a session URL. Enforced: `examples/server/src/fetcher.rs` `is_valid_player_id`.
  - I9 Player names are percent-encoded before URL concatenation. Enforced: `examples/server/src/fetcher.rs` `url_encode`.
- sinks: `reqwest::Client::get` to a caller-chosen URL, blocking `File` read via `spawn_blocking` of a caller-chosen path, `serde_json::from_slice` on upstream bytes, `Cache::insert`.

### S3 Render worker pool and resource bounds

- paths: `examples/server/src/worker.rs`, `examples/server/src/main.rs`, `examples/server/src/error.rs`
- reached by: P1
- input: fetched texture byte buffers plus the parsed single/scene render query.
- invariants:
  - I10 A bounded channel rejects excess jobs with HTTP 503. Enforced: `examples/server/src/worker.rs` `RenderWorkerPool::new`, `RenderWorkerPool::submit`.
  - I11 Worker and queue capacities are floored to at least one. Enforced: `examples/server/src/main.rs` `main`.
  - I12 Camera scale is floored at 0.01. Enforced: `examples/server/src/worker.rs` `execute_render`.
  - I13 Nametag text is truncated to 64 Unicode characters. Enforced: `crates/core/src/renderer/nametag.rs` `rasterize_nametag`.
- sinks: `Renderer::load_body_from_memory`, `Renderer::render`/`render_scene`, `image::RgbaImage::new`, `encode_static_image`, base64 encoding in `execute_render_json_all`.

### S4 WASM binding API

- paths: `crates/wasm/src/lib.rs`, `crates/wasm/src/classifier.rs`, `crates/wasm/src/renderer.rs`
- reached by: P4
- input: JS-supplied PNG byte slices, canvas handle, nametag strings and camera/visibility values.
- invariants:
  - I14 Binding failures are converted to `JsValue` errors instead of propagating Rust error types. Enforced: `crates/wasm/src/classifier.rs` `inspect_texture`, `crates/wasm/src/renderer.rs` `CanvasRenderer::load_skin`.
- sinks: `image::load_from_memory` via core, `Renderer::new_windowed_async`, panic hook installed by `init_logger`.

### S5 CLI argument and local file I/O

- paths: `crates/cli/src/args.rs`, `crates/cli/src/scene.rs`, `crates/cli/src/commands.rs`, `crates/cli/src/main.rs`
- reached by: P3
- input: argv strings, environment, JSON/TOML scene config contents, skin/cape paths and the output path.
- invariants:
  - I15 Numeric options use typed clap parsers and range validators. Enforced: `crates/cli/src/args.rs` `parse_positive_scale`, `parse_animation_speed`, `ViewportArgs`.
  - I16 Scene visibility config rejects unknown fields. Enforced: `crates/cli/src/scene.rs` `BodyVisibilityConfig`.
  - I17 Output paths reject NUL bytes and non-file paths; sizes must be nonzero and animation bounds enforced. Enforced: `crates/core/src/output.rs` `validate_path`, `validate_size`, `validate_animation`.
- sinks: `std::fs::read_to_string` in `load_scene_from_config`, `Renderer::load_body`, `output::write_output` writing to the operator-chosen path.

### S6 Core decoding and asset loading

- paths: `crates/core/src/assets.rs`, `crates/core/src/classifier.rs`, `crates/core/src/check/mod.rs`, `crates/core/src/renderer/mod.rs`
- reached by: P1 (indirect), P3, P4
- input: raw image bytes from network fetch, disk, or JS.
- invariants:
  - I18 Public decode paths surface failures as a typed `EidolonError`. Enforced: `crates/core/src/error.rs` `EidolonError`, `crates/core/src/classifier.rs` `inspect_texture`.
- sinks: `image::load_from_memory` in `assets.rs`/`classifier.rs`/`check/mod.rs`, GPU texture upload in `Renderer::load_body_from_memory`.

### S7 Release and deployment pipeline

- paths: `.github/workflows/release.yml`, `.github/workflows/release-server.yml`, `.github/workflows/deploy-wasm.yml`, `scripts/release.sh`
- reached by: P5
- input: workflow dispatch inputs, git refs/tags, `Cargo.toml` version and release scripts.
- invariants:
  - I19 npm dist-tag confirmation must match the requested tag. Enforced: `.github/workflows/release.yml` job `validate-inputs`.
  - I20 The release tag is created only after all enabled publishes succeed and never in dry-run. Enforced: `.github/workflows/release.yml` job `github-release`.
- sinks: `cargo publish`, npm publish, `git push` of the version tag, GHCR image push in `release-server.yml`.

## Global invariants

- G1 Public core APIs return `EidolonError` rather than `Box<dyn Error>` on failure. Enforced: `crates/core/src/error.rs` `EidolonError`.
- G2 Server render jobs pass through a bounded queue so request bursts cannot create unbounded concurrent GPU work. Enforced: `examples/server/src/worker.rs` `RenderWorkerPool::submit`.
