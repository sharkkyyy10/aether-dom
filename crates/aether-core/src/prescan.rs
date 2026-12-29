//! Finds tag boundaries and the byte ranges the parser never needs to see: comments and the bodies of
//! `<script>` and `<style>`.
//!
//! Real pages are often more script than markup, so dropping those bytes first makes the parse cheaper.
//! The scan follows the HTML tokenizer rules that decide where a tag ends: quoted attribute values,
//! raw-text elements, the escaped states inside scripts, and foreign content.
//!
//! The same scan exists in `zig/scan.zig`. It is used when the `zig-accel` feature is on and `zig` was
//! found at build time, and tests hold the two to identical output. It is a second implementation to
//! check against, not a faster one: on saved live pages it reached 0.5 to 0.7 times the speed of this
//! file, and either takes under a millisecond per page.

use memchr::memchr;
use std::ops::Range;

/// What a span covers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u32)]
pub enum SpanKind {
    /// An opening tag, from `<` to `>`.
    Open = 0,
    /// A closing tag.
    Close = 1,
    /// A comment, or something the tokenizer turns into one.
    Comment = 2,
    /// The body of a `<script>` or `<style>` element.
    Raw = 3,
}

/// A byte range of the source.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(C)]
pub struct Span {
    pub start: u32,
    pub end: u32,
    pub kind: SpanKind,
}

impl Span {
    /// The span as a range for slicing the source.
    #[must_use]
    pub const fn range(self) -> Range<usize> {
        self.start as usize..self.end as usize
    }
}

/// Scans with the Zig scanner when it is built in, else with [`scan_rust`]. The result is the same.
#[must_use]
pub fn scan(html: &str) -> Vec<Span> {
    #[cfg(all(feature = "zig-accel", aether_zig))]
    {
        crate::accel::scan(html)
    }
    #[cfg(not(all(feature = "zig-accel", aether_zig)))]
    {
        scan_rust(html)
    }
}

/// The scanner in plain Rust. Always present.
#[must_use]
pub fn scan_rust(html: &str) -> Vec<Span> {
    let b = html.as_bytes();
    // Offsets are 32 bits wide. The command line stops at 5 MB, far below this.
    let b = &b[..b.len().min(u32::MAX as usize)];
    let mut spans = Vec::with_capacity(b.len() / 24);
    let mut foreign = 0usize;
    let mut i = 0;
    while let Some(p) = memchr(b'<', &b[i..]) {
        let lt = i + p;
        let next = b.get(lt + 1).copied().unwrap_or(0);
        if next.is_ascii_alphabetic() {
            let end = tag_end(b, lt + 1);
            push(&mut spans, lt, end, SpanKind::Open);
            i = end;
            let name = tag_name(&b[lt + 1..end]);
            if name.eq_ignore_ascii_case(b"svg") || name.eq_ignore_ascii_case(b"math") {
                if !b[lt..end].ends_with(b"/>") {
                    foreign += 1;
                }
            } else if foreign == 0
                && let Some(skip) = raw_text(name)
            {
                let stop = if name.eq_ignore_ascii_case(b"script") {
                    script_end(b, end)
                } else {
                    raw_end(b, end, name)
                };
                if skip && stop > end {
                    push(&mut spans, end, stop, SpanKind::Raw);
                }
                i = stop;
            }
        } else if next == b'/' {
            let after = b.get(lt + 2).copied().unwrap_or(0);
            if after.is_ascii_alphabetic() {
                let end = tag_end(b, lt + 2);
                push(&mut spans, lt, end, SpanKind::Close);
                let name = tag_name(&b[lt + 2..end]);
                if name.eq_ignore_ascii_case(b"svg") || name.eq_ignore_ascii_case(b"math") {
                    foreign = foreign.saturating_sub(1);
                }
                i = end;
            } else if after == b'>' {
                i = lt + 3;
            } else if lt + 2 >= b.len() {
                // `</` at the very end is plain text.
                i = b.len();
            } else {
                i = bogus_end(b, lt + 2);
                push(&mut spans, lt, i, SpanKind::Comment);
            }
        } else if next == b'!' {
            if b[lt..].starts_with(b"<!--") {
                i = comment_end(b, lt + 4);
                push(&mut spans, lt, i, SpanKind::Comment);
            } else {
                // A doctype, or CDATA in foreign content. It is not reported, because removing a doctype
                // would change how the page is parsed.
                i = bogus_end(b, lt + 2);
            }
        } else if next == b'?' {
            i = bogus_end(b, lt + 2);
            push(&mut spans, lt, i, SpanKind::Comment);
        } else {
            i = lt + 1;
        }
        if i >= b.len() {
            break;
        }
    }
    spans
}

#[allow(clippy::cast_possible_truncation)] // The input was cut to 32-bit offsets.
fn push(spans: &mut Vec<Span>, start: usize, end: usize, kind: SpanKind) {
    spans.push(Span {
        start: start as u32,
        end: end as u32,
        kind,
    });
}

/// The source without comments and without script and style bodies.
#[must_use]
pub fn strip(html: &str) -> String {
    strip_spans(html, &scan(html))
}

/// Deepest nesting passed on to the parser. Browsers stop at 512.
const MAX_DEPTH: usize = 512;

/// Same as [`strip`], for spans that are already known.
///
/// Also flattens nesting deeper than [`MAX_DEPTH`]: the parser takes quadratic time on it, so a small
/// hostile page could otherwise keep it busy for hours.
#[must_use]
pub fn strip_spans(html: &str, spans: &[Span]) -> String {
    let mut out = String::with_capacity(html.len());
    let mut at = 0;
    let (mut depth, mut cut) = (0usize, 0usize);
    for s in spans {
        let source = html.get(s.range()).unwrap_or_default();
        let replacement = match s.kind {
            SpanKind::Raw => "",
            // An empty comment keeps the text on both sides apart: without it `&am<!-- -->p;` would turn
            // into an ampersand, and `<<!-- -->p>` into a tag.
            SpanKind::Comment => "<!---->",
            SpanKind::Open if nests(&source[1..]) => {
                if depth < MAX_DEPTH {
                    depth += 1;
                    continue;
                }
                cut += 1;
                "<!---->"
            }
            SpanKind::Close if nests(&source[2..]) => {
                if cut == 0 {
                    depth = depth.saturating_sub(1);
                    continue;
                }
                cut -= 1;
                "<!---->"
            }
            SpanKind::Open | SpanKind::Close => continue,
        };
        out.push_str(html.get(at..s.start as usize).unwrap_or_default());
        out.push_str(replacement);
        at = s.end as usize;
    }
    out.push_str(html.get(at..).unwrap_or_default());
    out
}

/// False for tags that hold nothing and for tags whose closing tag is optional: authors leave those out,
/// so counting them would see nesting where there is none.
fn nests(after_lt: &str) -> bool {
    const FLAT: [&str; 34] = [
        "area", "base", "br", "col", "embed", "hr", "img", "input", "link", "meta", "source",
        "track", "wbr", "p", "li", "dt", "dd", "tr", "td", "th", "tbody", "thead", "tfoot",
        "colgroup", "option", "optgroup", "rt", "rp", "html", "head", "body", "script", "style",
        "title",
    ];
    let name = tag_name(after_lt.as_bytes());
    !FLAT.iter().any(|f| name.eq_ignore_ascii_case(f.as_bytes()))
}

const fn is_space(c: u8) -> bool {
    matches!(c, b' ' | b'\t' | b'\n' | b'\r' | 0x0c)
}

fn tag_name(after_lt: &[u8]) -> &[u8] {
    let end = after_lt
        .iter()
        .position(|&c| is_space(c) || c == b'/' || c == b'>')
        .unwrap_or(after_lt.len());
    &after_lt[..end]
}

/// `Some(true)` for raw text that can be skipped, `Some(false)` for raw text that must stay.
fn raw_text(name: &[u8]) -> Option<bool> {
    const SKIP: [&[u8]; 2] = [b"script", b"style"];
    const KEEP: [&[u8]; 6] = [
        b"title",
        b"textarea",
        b"xmp",
        b"iframe",
        b"noembed",
        b"noframes",
    ];
    let is = |list: &[&[u8]]| list.iter().any(|n| name.eq_ignore_ascii_case(n));
    if is(&SKIP) {
        Some(true)
    } else if is(&KEEP) {
        Some(false)
    } else {
        None
    }
}

/// Position just after the `>` that ends the tag whose name starts at `i`.
fn tag_end(b: &[u8], mut i: usize) -> usize {
    #[derive(Clone, Copy)]
    enum At {
        TagName,
        BeforeName,
        Name,
        AfterName,
        BeforeValue,
        Bare,
    }
    let mut at = At::TagName;
    while i < b.len() {
        let c = b[i];
        i += 1;
        if c == b'>' {
            return i;
        }
        at = match at {
            At::TagName if is_space(c) || c == b'/' => At::BeforeName,
            At::TagName => At::TagName,
            At::BeforeName if is_space(c) || c == b'/' => At::BeforeName,
            // An equals sign here starts an attribute name.
            At::BeforeName => At::Name,
            At::Name | At::AfterName if c == b'=' => At::BeforeValue,
            At::Name if is_space(c) => At::AfterName,
            At::Name if c == b'/' => At::BeforeName,
            At::Name => At::Name,
            At::AfterName if is_space(c) => At::AfterName,
            At::AfterName if c == b'/' => At::BeforeName,
            At::AfterName => At::Name,
            At::BeforeValue if is_space(c) => At::BeforeValue,
            At::BeforeValue if c == b'"' || c == b'\'' => match memchr(c, &b[i..]) {
                Some(p) => {
                    i += p + 1;
                    At::BeforeName
                }
                None => return b.len(),
            },
            At::BeforeValue => At::Bare,
            At::Bare if is_space(c) => At::BeforeName,
            At::Bare => At::Bare,
        };
    }
    b.len()
}

fn bogus_end(b: &[u8], i: usize) -> usize {
    let from = i.min(b.len());
    memchr(b'>', &b[from..]).map_or(b.len(), |p| from + p + 1)
}

/// `i` is just after `<!--`.
fn comment_end(b: &[u8], i: usize) -> usize {
    if b[i..].starts_with(b">") {
        return i + 1;
    }
    if b[i..].starts_with(b"->") {
        return i + 2;
    }
    let mut from = i;
    while let Some(p) = memchr(b'>', &b[from..]) {
        let gt = from + p;
        let body = &b[i..gt];
        if body.ends_with(b"--") || body.ends_with(b"--!") {
            return gt + 1;
        }
        from = gt + 1;
    }
    b.len()
}

/// True when `b[i..]` starts with `name` followed by something that ends a tag name.
fn name_at(b: &[u8], i: usize, name: &[u8]) -> bool {
    let end = i + name.len();
    end < b.len()
        && b[i..end].eq_ignore_ascii_case(name)
        && (is_space(b[end]) || b[end] == b'/' || b[end] == b'>')
}

fn raw_end(b: &[u8], mut i: usize, name: &[u8]) -> usize {
    while let Some(p) = memchr(b'<', &b[i..]) {
        let lt = i + p;
        if b.get(lt + 1) == Some(&b'/') && name_at(b, lt + 2, name) {
            return lt;
        }
        i = lt + 1;
    }
    b.len()
}

/// Scripts have extra states: inside `<!-- ... -->` a nested `<script>` hides the next `</script>`.
fn script_end(b: &[u8], mut i: usize) -> usize {
    #[derive(Clone, Copy, PartialEq)]
    enum Mode {
        Plain,
        Escaped,
        Double,
    }
    let mut mode = Mode::Plain;
    while i < b.len() {
        match b[i] {
            b'<' => {
                let closes = b.get(i + 1) == Some(&b'/') && name_at(b, i + 2, b"script");
                if closes && mode != Mode::Double {
                    return i;
                }
                if closes {
                    mode = Mode::Escaped;
                } else if mode == Mode::Plain && b[i..].starts_with(b"<!--") {
                    mode = Mode::Escaped;
                    // The two dashes can also be the start of `-->`.
                    i += 2;
                    continue;
                } else if mode == Mode::Escaped && name_at(b, i + 1, b"script") {
                    mode = Mode::Double;
                }
                i += 1;
            }
            b'-' if mode != Mode::Plain && b[i..].starts_with(b"-->") => {
                mode = Mode::Plain;
                i += 3;
            }
            _ if mode == Mode::Plain => {
                i = memchr(b'<', &b[i..]).map_or(b.len(), |p| i + p);
            }
            _ => i += 1,
        }
    }
    b.len()
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;
    use scraper::{Html, Node};

    fn kinds(html: &str) -> Vec<(&str, SpanKind)> {
        scan_rust(html)
            .into_iter()
            .map(|s| (&html[s.range()], s.kind))
            .collect()
    }

    #[test]
    fn finds_tags_and_skips_bodies() {
        use SpanKind::{Close, Comment, Open, Raw};
        assert_eq!(
            kinds("<p title='a>b'>x</p><!-- <i> --><script>if(a<b){}</script>"),
            [
                ("<p title='a>b'>", Open),
                ("</p>", Close),
                ("<!-- <i> -->", Comment),
                ("<script>", Open),
                ("if(a<b){}", Raw),
                ("</script>", Close),
            ]
        );
    }

    #[test]
    fn quotes_only_count_as_attribute_values() {
        assert_eq!(kinds("<a b=it's>x"), [("<a b=it's>", SpanKind::Open)]);
        assert_eq!(kinds("<a =\">\">"), [("<a =\">", SpanKind::Open)]);
        assert_eq!(kinds("<a b = \">\">"), [("<a b = \">\">", SpanKind::Open)]);
    }

    #[test]
    fn title_and_textarea_text_is_kept() {
        let html = "<textarea><!-- keep --><script></textarea>";
        assert_eq!(strip(html), html);
    }

    #[test]
    fn unfinished_input_does_not_panic() {
        for s in [
            "<",
            "<a",
            "<a b=\"",
            "<!--",
            "<script>",
            "</",
            "<!",
            "<?",
            "<style>x</style",
            "<!--->",
        ] {
            let _ = strip(s);
        }
    }

    #[test]
    fn hostile_nesting_is_flattened_and_the_rest_survives() {
        let html = format!(
            "{}{}<p>after",
            "<div>".repeat(300_000),
            "</div>".repeat(300_000)
        );
        let flat = strip(&html);
        assert_eq!(flat.matches("<div>").count(), MAX_DEPTH);
        assert_eq!(flat.matches("</div>").count(), MAX_DEPTH);
        assert!(flat.ends_with("<p>after"));
    }

    /// The page as the parser sees it, without comments and without script and style text.
    fn shape(html: &str) -> Vec<String> {
        let doc = Html::parse_document(html);
        let mut out: Vec<String> = Vec::new();
        let mut text = String::new();
        for n in doc.tree.root().descendants() {
            match n.value() {
                Node::Element(e) => {
                    if !text.is_empty() {
                        out.push(std::mem::take(&mut text));
                    }
                    let mut attrs: Vec<_> = e.attrs().collect();
                    attrs.sort_unstable();
                    out.push(format!("{}{attrs:?}", e.name()));
                }
                Node::Text(t) => {
                    let raw = n
                        .parent()
                        .and_then(|p| p.value().as_element())
                        .is_some_and(|e| matches!(e.name(), "script" | "style"));
                    if !raw {
                        text.push_str(t);
                    }
                }
                _ => {}
            }
        }
        out.push(text);
        out
    }

    #[test]
    fn nested_script_escapes_follow_the_parser() {
        for s in [
            "<script><!-- <script> </script> --></script><p>a",
            "<script><!-- <script> </script> </script><p>b",
            "<script><!--> </script><p>c",
            "<script><!-- --> <script> </script><p>d",
            "<svg><style/><p>e</svg><style><p></style>f",
            "<svg><title/></svg><p>g<!-- x -->",
        ] {
            assert_eq!(shape(&strip(s)), shape(s), "{s}");
        }
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(4000))]

        /// The HTML parser is the referee: removing what the scan marked must not change the page.
        #[test]
        fn stripping_never_changes_the_page(parts in prop::collection::vec(prop::sample::select(vec![
            "<p>", "</p>", "<div class=\"a>b\">", "</div>", "<a href='x'", ">", "<", "=", "\"", "'", "/",
            "<!--", "-->", "--!>", "->", "-", "!", "<!doctype html>", "<?php ?>", "</>", "</ x>",
            "<script>", "</script>", "</script ", "<script src=a>", "<style>", "</style>", "</STYLE>",
            "<textarea>", "</textarea>", "<title>", "</title>", "<b c=d'e>", "text", " ", "\n", "é", "&amp;",
        ]), 0..24)) {
            let html = parts.concat();
            prop_assert_eq!(shape(&strip(&html)), shape(&html));
        }
    }
}
