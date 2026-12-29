//! Safe wrapper around the scanner in `zig/scan.zig`. The only unsafe code of the project is here.

use crate::prescan::{Span, SpanKind};

/// A span as the library writes it. The kind is a plain number until it has been checked.
#[repr(C)]
#[derive(Clone, Copy, Default)]
struct RawSpan {
    start: u32,
    end: u32,
    kind: u32,
}

#[allow(unsafe_code)]
mod ffi {
    use super::RawSpan;

    unsafe extern "C" {
        fn aether_scan(html: *const u8, len: usize, out: *mut RawSpan, cap: usize) -> usize;
    }

    /// Fills `out` from the start and returns how many spans the input has, which can be more than fit.
    pub fn scan(html: &[u8], out: &mut [RawSpan]) -> usize {
        // SAFETY: both pointers come from live slices and are passed with their lengths. The library reads
        // `len` bytes, writes at most `cap` spans and keeps neither pointer. `RawSpan` has the layout of
        // the library's `Span`, three 32-bit numbers, and every bit pattern of it is valid.
        unsafe { aether_scan(html.as_ptr(), html.len(), out.as_mut_ptr(), out.len()) }
    }
}

/// Same result as [`crate::prescan::scan_rust`].
#[must_use]
pub fn scan(html: &str) -> Vec<Span> {
    let b = html.as_bytes();
    let b = &b[..b.len().min(u32::MAX as usize)];
    let mut raw = vec![RawSpan::default(); b.len() / 24 + 16];
    let mut count = ffi::scan(b, &mut raw);
    if count > raw.len() {
        raw = vec![RawSpan::default(); count];
        count = ffi::scan(b, &mut raw);
    }
    raw.truncate(count);
    raw.into_iter()
        .map(|s| Span {
            start: s.start,
            end: s.end,
            kind: match s.kind {
                0 => SpanKind::Open,
                1 => SpanKind::Close,
                2 => SpanKind::Comment,
                _ => SpanKind::Raw,
            },
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::prescan::scan_rust;
    use proptest::prelude::*;

    #[test]
    fn same_spans_on_every_fixture() {
        let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/../../fixtures/pages");
        let mut seen = 0;
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            let html = std::fs::read_to_string(&path).unwrap();
            assert_eq!(scan(&html), scan_rust(&html), "{path:?}");
            seen += 1;
        }
        assert_eq!(seen, 30);
    }

    #[test]
    fn dense_input_gets_a_second_pass() {
        let html = "<b>".repeat(5000);
        assert_eq!(scan(&html).len(), 5000);
        assert_eq!(scan(&html), scan_rust(&html));
        assert!(scan("").is_empty());
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(4000))]
        #[test]
        fn same_spans_on_random_markup(parts in prop::collection::vec(prop::sample::select(vec![
            "<", ">", "</", "/>", "<!", "<!--", "-->", "--!>", "->", "-", "<?", "=", "\"", "'", " ", "/",
            "<script>", "</script>", "</script", "<SCRIPT ", "<style>", "</style>", "<title>", "</title>",
            "<textarea>", "</textarea>", "<svg>", "</svg>", "<svg/>", "<math>", "</math>", "<p>", "<a b=",
            "x", "é", "\n", "\0",
        ]), 0..40)) {
            let html = parts.concat();
            prop_assert_eq!(scan(&html), scan_rust(&html));
        }

        #[test]
        fn same_spans_on_random_text(html in ".{0,200}") {
            prop_assert_eq!(scan(&html), scan_rust(&html));
        }
    }
}
