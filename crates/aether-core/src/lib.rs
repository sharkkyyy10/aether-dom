//! Compiles web pages into typed, callable functions.

pub mod clean;
pub mod extract;
pub mod prescan;
pub mod selector;
pub mod text;

/// Version of the engine and of every document it writes.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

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
