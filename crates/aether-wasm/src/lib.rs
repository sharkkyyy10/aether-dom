//! Browser bindings for the engine. Everything crosses the border as JSON text.

use aether_core::budget::{MAX_LEVEL, expand, render};
use aether_core::graph::{IntentGraph, Kind};
use aether_core::serialize::signature;
use serde_json::{Value, json};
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

/// A compiled page.
#[wasm_bindgen]
pub struct Page {
    graph: IntentGraph,
}

#[wasm_bindgen]
impl Page {
    /// Compiles a page. Never fails: HTML parsing is defined for every input.
    #[wasm_bindgen(constructor)]
    #[must_use]
    pub fn new(html: &str, url: &str) -> Self {
        Self {
            graph: aether_core::analyze(html, url),
        }
    }

    /// The view that fits `budget` tokens.
    #[must_use]
    pub fn view(&self, budget: usize) -> String {
        render(&self.graph, budget, MAX_LEVEL).to_string()
    }

    /// One part of the page, by an id from an `expand` marker.
    #[must_use]
    pub fn expand(&self, id: &str, budget: usize) -> Option<String> {
        expand(&self.graph, id, budget).map(|v| v.to_string())
    }

    /// Where the intents are: selector, kind, name and function signatures.
    #[must_use]
    pub fn regions(&self) -> String {
        let regions: Vec<Value> = self
            .graph
            .intents
            .iter()
            .filter(|i| i.kind != Kind::Links)
            .map(|i| {
                let functions: Vec<String> = self
                    .graph
                    .functions
                    .iter()
                    .filter(|f| f.node == i.id)
                    .map(signature)
                    .collect();
                json!({ "id": i.id, "kind": i.kind.as_str(), "at": i.at, "functions": functions })
            })
            .collect();
        Value::Array(regions).to_string()
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn a_page_answers_in_json() {
        let page = Page::new("<form role=search id=s><input name=q></form>", "");
        let view: Value = serde_json::from_str(&page.view(500)).unwrap();
        assert_eq!(view["fns"][0]["fn"], "search");
        let regions: Value = serde_json::from_str(&page.regions()).unwrap();
        assert_eq!(regions[0]["at"], "#s");
        assert_eq!(regions[0]["functions"][0], "search(query: string)");
        assert!(page.expand("search", 300).is_some());
        assert!(page.expand("nothing", 300).is_none());
    }
}
