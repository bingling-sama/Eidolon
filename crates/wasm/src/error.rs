use eidolon_core::error::EidolonError;
use wasm_bindgen::prelude::*;

/// An [`EidolonError`] that JavaScript receives as its message.
#[derive(Debug)]
pub struct WasmError(EidolonError);

impl<E: Into<EidolonError>> From<E> for WasmError {
    fn from(error: E) -> Self {
        Self(error.into())
    }
}

impl From<WasmError> for JsValue {
    fn from(error: WasmError) -> Self {
        // Prefix the stable machine code so callers can branch on `Error.message`
        // before the full typed Error object lands (T9).
        JsValue::from_str(&format!("{}: {}", error.0.kind().as_str(), error.0))
    }
}
