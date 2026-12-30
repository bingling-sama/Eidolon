use eidolon_core::error::EidolonError;
use wasm_bindgen::prelude::*;

/// An [`EidolonError`] that JavaScript receives as a typed [`js_sys::Error`].
///
/// The thrown error has:
/// - `name` set to `"EidolonError"`,
/// - `code` set to the snake_case machine code from [`eidolon_core::error::ErrorKind::as_str`]
///   (one of `io`, `image`, `gpu`, `model`, `texture`, `conversion`, `invalid_path`, `output`,
///   `surface`, `invalid_value`, `not_found`, `invalid_state`),
/// - `message` set to `"{code}: {display}"`, so the machine code is recoverable from
///   `Error.message` even without reading `Error.code`.
#[derive(Debug)]
pub struct WasmError(EidolonError);

impl<E: Into<EidolonError>> From<E> for WasmError {
    fn from(error: E) -> Self {
        Self(error.into())
    }
}

impl From<WasmError> for JsValue {
    fn from(error: WasmError) -> Self {
        let code = error.0.kind().as_str();
        let message = format!("{code}: {}", error.0);

        let js_error = js_sys::Error::new(&message);
        // `js_sys::Error` exposes `name`/`message`, but not `code`, so attach it with `Reflect`.
        let target: &JsValue = js_error.as_ref();
        let _ = js_sys::Reflect::set(
            target,
            &JsValue::from_str("name"),
            &JsValue::from_str("EidolonError"),
        );
        let _ = js_sys::Reflect::set(target, &JsValue::from_str("code"), &JsValue::from_str(code));
        js_error.into()
    }
}
