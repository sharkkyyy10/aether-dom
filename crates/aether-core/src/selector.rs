//! Stable CSS selectors that match exactly one element of a page.
//!
//! In order of preference: `id`, `name`, `data-testid`, `aria-label`, then a structural path from the
//! nearest ancestor that has one of those. Values that look machine-made (long digit or hex runs) are
//! rejected, because they change with every build.

use ego_tree::{NodeId, NodeRef};
use scraper::{Html, Node, node::Element};
use std::collections::HashMap;

/// Tags that are good anchors for a structural path when the page has only one of them.
const LANDMARKS: [&str; 11] = [
    "body", "main", "header", "footer", "nav", "aside", "article", "form", "table", "h1", "search",
];

/// Counts how often each candidate key occurs, so that uniqueness is a lookup instead of a search.
#[derive(Debug)]
pub struct SelectorIndex {
    counts: HashMap<String, u32>,
    nth: HashMap<NodeId, (u32, u32)>,
}

impl SelectorIndex {
    /// Indexes the whole document, including the parts that are cleaned away later: a selector has to be
    /// unique in the page the browser sees.
    #[must_use]
    pub fn new(html: &Html) -> Self {
        let mut counts = HashMap::new();
        let mut nth = HashMap::new();
        let mut of_type: HashMap<&str, u32> = HashMap::new();
        for node in html.tree.root().descendants() {
            if let Some(el) = node.value().as_element() {
                for key in candidates(el) {
                    *counts.entry(key).or_insert(0) += 1;
                }
                *counts.entry(el.name().to_owned()).or_insert(0) += 1;
            }
            of_type.clear();
            let mut order = Vec::new();
            for child in node.children() {
                if let Some(el) = child.value().as_element() {
                    let n = of_type.entry(el.name()).or_insert(0);
                    *n += 1;
                    order.push((child.id(), el.name(), *n));
                }
            }
            for (id, name, n) in order {
                nth.insert(id, (n, of_type.get(name).copied().unwrap_or(n)));
            }
        }
        Self { counts, nth }
    }

    fn once(&self, key: &str) -> bool {
        self.counts.get(key) == Some(&1)
    }

    /// A selector made of one attribute, if one is stable and unique.
    fn direct(&self, el: &Element) -> Option<String> {
        candidates(el).into_iter().find(|key| self.once(key))
    }

    /// A selector that matches exactly this element.
    #[must_use]
    pub fn selector(&self, node: NodeRef<'_, Node>) -> String {
        let Some(el) = node.value().as_element() else {
            return String::new();
        };
        if let Some(found) = self.direct(el) {
            return found;
        }
        // Fields share names across forms, as in "email" for both login and newsletter.
        if let Some(name) = name_key(el)
            && let Some(form) = node
                .ancestors()
                .find(|a| a.value().as_element().is_some_and(|e| e.name() == "form"))
        {
            let inside = form
                .descendants()
                .filter_map(|n| n.value().as_element())
                .filter(|e| name_key(e).as_deref() == Some(name.as_str()))
                .count();
            if inside == 1 {
                return format!("{} {name}", self.selector(form));
            }
        }
        self.path(node)
    }

    fn path(&self, node: NodeRef<'_, Node>) -> String {
        let mut steps = Vec::new();
        let mut at = Some(node);
        while let Some(n) = at {
            let Some(el) = n.value().as_element() else {
                at = n.parent();
                continue;
            };
            if n.id() != node.id()
                && let Some(anchor) = self.direct(el)
            {
                steps.push(anchor);
                break;
            }
            let tag = el.name();
            if tag == "html" || (LANDMARKS.contains(&tag) && self.once(tag)) {
                steps.push(tag.to_owned());
                break;
            }
            let (n_th, total) = self.nth.get(&n.id()).copied().unwrap_or((1, 1));
            steps.push(if total == 1 {
                tag.to_owned()
            } else {
                format!("{tag}:nth-of-type({n_th})")
            });
            at = n.parent();
        }
        steps.reverse();
        steps.join(" > ")
    }
}

fn candidates(el: &Element) -> Vec<String> {
    let mut out = Vec::new();
    if let Some(id) = el.attr("id").filter(|v| is_stable(v)) {
        out.push(if is_ident(id) {
            format!("#{id}")
        } else {
            format!("[id={}]", quote(id))
        });
    }
    out.extend(name_key(el));
    if let Some(v) = el.attr("data-testid").filter(|v| is_stable(v)) {
        out.push(format!("[data-testid={}]", quote(v)));
    }
    if let Some(v) = el.attr("aria-label").filter(|v| is_stable(v)) {
        out.push(format!("{}[aria-label={}]", el.name(), quote(v)));
    }
    out
}

fn name_key(el: &Element) -> Option<String> {
    let v = el.attr("name").filter(|v| is_stable(v))?;
    Some(format!("{}[name={}]", el.name(), quote(v)))
}

/// False for empty values and for values that look machine-made: four or more digits in a row, eight or
/// more hex digits in a row, or the `:r1:` form used by interface libraries.
#[must_use]
pub fn is_stable(value: &str) -> bool {
    let value = value.trim();
    if value.is_empty() || (value.starts_with(':') && value.ends_with(':')) {
        return false;
    }
    let (mut digits, mut hex) = (0, 0);
    for c in value.bytes() {
        digits = if c.is_ascii_digit() { digits + 1 } else { 0 };
        hex = if matches!(c, b'0'..=b'9' | b'a'..=b'f') {
            hex + 1
        } else {
            0
        };
        if digits >= 4 || hex >= 8 {
            return false;
        }
    }
    true
}

fn is_ident(s: &str) -> bool {
    let mut chars = s.strip_prefix('-').unwrap_or(s).chars();
    chars
        .next()
        .is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
        && chars.all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
}

/// An attribute value for a selector. Bare when possible, because quotes cost tokens inside JSON.
#[must_use]
pub fn quote(v: &str) -> String {
    if is_ident(v) {
        return v.to_owned();
    }
    let mut out = String::from("'");
    for c in v.chars() {
        match c {
            '\'' | '\\' => {
                out.push('\\');
                out.push(c);
            }
            c if c.is_control() => {
                out.push_str(&format!("\\{:x} ", c as u32));
            }
            c => out.push(c),
        }
    }
    out.push('\'');
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;
    use scraper::Selector;

    fn all_unique(html: &str) -> Vec<String> {
        let doc = Html::parse_document(html);
        let index = SelectorIndex::new(&doc);
        doc.tree
            .root()
            .descendants()
            .filter(|n| n.value().is_element())
            // Template contents live outside the page: no selector reaches them, in a browser either.
            .filter(|n| !n.ancestors().any(|a| a.value().is_fragment()))
            .map(|n| {
                let css = index.selector(n);
                let parsed = Selector::parse(&css).unwrap_or_else(|e| panic!("{css}: {e}"));
                let hits: Vec<_> = doc.select(&parsed).map(|e| e.id()).collect();
                assert_eq!(hits, [n.id()], "{css}");
                css
            })
            .collect()
    }

    #[test]
    fn machine_made_ids_are_rejected() {
        for bad in ["btn-83920174", "x-deadbeef01", ":r1:", "", "a1234"] {
            assert!(!is_stable(bad), "{bad}");
        }
        for good in ["add-form", "q", "su-pass2", "step-123", "facade"] {
            assert!(is_stable(good), "{good}");
        }
    }

    #[test]
    fn prefers_id_then_name_then_test_id_then_label() {
        let got = all_unique(
            "<form id=s><input id=q name=q><input name='user[email]'><b data-testid='x y'></b>\
             <i aria-label=\"it's\"></i></form>",
        );
        for want in [
            "#s",
            "#q",
            "input[name='user[email]']",
            "[data-testid='x y']",
            "i[aria-label='it\\'s']",
        ] {
            assert!(got.iter().any(|g| g == want), "{want} not in {got:?}");
        }
    }

    #[test]
    fn a_shared_name_is_scoped_to_its_form() {
        let got =
            all_unique("<form id=a><input name=email></form><form id=b><input name=email></form>");
        assert!(got.contains(&"#a input[name=email]".to_owned()), "{got:?}");
    }

    proptest! {
        #[test]
        fn every_element_gets_a_selector_of_its_own(parts in prop::collection::vec(prop::sample::select(vec![
            "<div>", "</div>", "<p id=a>", "<p id=b>", "<ul><li>", "<li>", "</ul>", "<form>", "</form>",
            "<input name=x>", "<input name='y\"z'>", "<main>", "<nav aria-label=n>", "<b id=12345>",
            "<table><tr><td>", "</table>", "<svg><path/></svg>", "<a data-testid=t>", "<i id='1 a'>",
            "<template><p></template>", "text",
        ]), 0..30)) {
            all_unique(&parts.concat());
        }
    }
}
