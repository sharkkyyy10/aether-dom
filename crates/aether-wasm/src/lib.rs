//! Browser bindings for the engine.

use wasm_bindgen::prelude::wasm_bindgen;

/// Token estimate for a piece of text, identical to the command line.
#[wasm_bindgen]
#[must_use]
pub fn estimate_tokens(text: &str) -> usize {
    aether_core::estimate_tokens(text.len())
}

/// Engine version.
#[wasm_bindgen]
#[must_use]
pub fn version() -> String {
    aether_core::VERSION.to_owned()
}
