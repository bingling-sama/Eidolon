# Wasm bindings crate

Status: accepted. Supersedes ADR 0004.

Eidolon keeps `crates/wasm` as the single WebAssembly bindings crate, which owns the `CanvasRenderer` class, the browser-facing types, and the `@eidolonmc/wasm` npm package. The core crate gains no `wasm` Cargo feature and exposes no browser bindings: on `wasm32`, core depends on `wasm-bindgen`, `wasm-bindgen-futures`, and `js-sys` only for the asynchronous GPU readback path, and that usage stays `pub(crate)`.

## Considered options

- Fold bindings into core behind a `wasm` feature, as ADR 0004 decided. Rejected because the repository took the opposite shape: bindings live in a dedicated crate, and moving them back couples browser types and `wasm-bindgen` to the engine while re-opening the drift that ADR 0004 set out to prevent.
- Expose wasm bindings from core on every target. Rejected because `wasm-bindgen` and browser types are integration concerns; native builds must not compile or expose them.
- Remove core's wasm32 `wasm-bindgen`/`js-sys` dependencies entirely and move async readback into the bindings crate. Rejected because the native and wasm readback paths share layout validation and padding removal, and the small `pub(crate)` platform dependency keeps that implementation shared.

## Consequences

- `crates/wasm` remains the only crate that imports `wasm-bindgen` for public types, and it builds the npm package with `wasm-pack build` (no `--features wasm`).
- Core stays feature-free. Its `wasm32`-only `wasm-bindgen`/`wasm-bindgen-futures`/`js-sys` usage is confined to `renderer/readback.rs` and is not re-exported.
- ADR 0004 no longer describes the repository and is superseded by this record.
