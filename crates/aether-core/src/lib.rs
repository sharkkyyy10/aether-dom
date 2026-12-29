//! Compiles web pages into typed, callable functions.

#[cfg(all(feature = "zig-accel", aether_zig))]
mod accel;
pub mod budget;
pub mod clean;
pub mod contract;
pub mod diff;
pub mod drill;
pub mod extract;
pub mod graph;
pub mod intents;
pub mod migrate;
pub mod prescan;
pub mod schema;
pub mod seal;
pub mod selector;
pub mod semver;
pub mod serialize;
pub mod signature;
pub mod terms;
pub mod text;
pub mod webmcp;
pub mod witness;

/// Version of the engine and of every document it writes.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// Compiles a page into its intent graph. `url` is recorded as is and may be empty.
#[must_use]
pub fn analyze(html: &str, url: &str) -> graph::IntentGraph {
    intents::graph(&extract::Doc::parse(html), url)
}

/// Token estimate used everywhere in this project: four bytes per token, rounded up.
#[must_use]
pub const fn estimate_tokens(bytes: usize) -> usize {
    bytes.div_ceil(4)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tokens_round_up() {
        assert_eq!(estimate_tokens(0), 0);
        assert_eq!(estimate_tokens(1), 1);
        assert_eq!(estimate_tokens(4), 1);
        assert_eq!(estimate_tokens(5), 2);
    }
}
