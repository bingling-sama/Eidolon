//! WASM bindings for Eidolon via WebGPU.
//!
//! Build with `wasm-pack build --target bundler`, then import from JS.
//! Requires a browser with WebGPU support (Chrome 113+, Edge 113+, Firefox Nightly).

#![cfg(any(target_arch = "wasm32", test))]

#[cfg(target_arch = "wasm32")]
pub mod classifier;
#[cfg(target_arch = "wasm32")]
mod error;
#[cfg(target_arch = "wasm32")]
pub mod renderer;
mod scene;

#[cfg(target_arch = "wasm32")]
pub use classifier::{inspect_texture, JsTextureReport};
#[cfg(target_arch = "wasm32")]
pub use renderer::CanvasRenderer;

#[cfg(target_arch = "wasm32")]
use wasm_bindgen::prelude::*;

/// Initialize `console_log` so Rust `log` macros print to the browser console.
#[cfg(target_arch = "wasm32")]
#[wasm_bindgen(start)]
pub fn init_logger() {
    console_log::init_with_level(log::Level::Info).ok();
    console_error_panic_hook::set_once();
    log::info!("eidolon WASM initialized");
}
