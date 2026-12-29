//! Turns HTML into a flat summary tree: the visible elements in document order with roles, accessible
//! names and text.
//!
//! The tree is an array in document order. The descendants of node `i` are exactly the nodes
//! `i + 1..end`, so every later stage is a plain loop and deep nesting cannot overflow the stack.

use crate::selector::SelectorIndex;
use crate::text::{NAME_CHARS, clip, squeeze, squeeze_clip, words};
use crate::{clean, prescan};
use ego_tree::{NodeId, NodeRef, iter::Edge};
use scraper::{Html, Node as Dom, node::Element};
use std::collections::HashMap;
use std::ops::Range;

/// One visible element.
#[derive(Debug, Clone)]
pub struct Node {
    /// Position in the tree.
    pub id: usize,
    /// The element in the parsed document.
    pub dom: NodeId,
    pub tag: String,
    /// ARIA role, or the role implied by the tag.
    pub role: &'static str,
    /// Current value of a control.
    pub value: Option<String>,
    pub attrs: HashMap<String, String>,
    pub parent: Option<usize>,
    pub depth: usize,
    /// Descendants are `id + 1..end`.
    pub end: usize,
    /// Characters of text directly inside this element.
    pub own_text: usize,
    text: Range<usize>,
}

impl Node {
    /// An attribute value, empty when absent.
    #[must_use]
    pub fn attr(&self, key: &str) -> &str {
        self.attrs.get(key).map_or("", String::as_str)
    }

    #[must_use]
    pub fn has(&self, key: &str) -> bool {
        self.attrs.contains_key(key)
    }

    /// Folded words of the id and class attributes.
    #[must_use]
    pub fn tokens(&self) -> Vec<String> {
        words(&format!("{} {}", self.attr("id"), self.attr("class")))
    }

    #[must_use]
    pub fn is(&self, tag: &str) -> bool {
        self.tag == tag
    }
}

/// A parsed and cleaned page.
#[derive(Debug)]
pub struct Doc {
    pub html: Html,
    pub nodes: Vec<Node>,
    pub title: String,
    pub lang: String,
    index: SelectorIndex,
    text: String,
    ids: HashMap<String, usize>,
    labels: HashMap<String, usize>,
}

impl Doc {
    /// Parses a page. Never fails: HTML parsing is defined for every input.
    #[must_use]
    pub fn parse(source: &str) -> Self {
        Self::from_html(Html::parse_document(&prescan::strip(source)))
    }

    /// Builds the summary tree from a parsed document.
    #[must_use]
    pub fn from_html(html: Html) -> Self {
        let mut b = Builder::default();
        b.walk(&html);
        let title = html
            .tree
            .root()
            .descendants()
            .find(|n| n.value().as_element().is_some_and(|e| e.name() == "title"))
            .map(|n| dom_text(n))
            .unwrap_or_default();
        let lang = html
            .root_element()
            .value()
            .attr("lang")
            .unwrap_or_default()
            .trim()
            .to_owned();
        let mut ids = HashMap::new();
        let mut labels = HashMap::new();
        for n in &b.nodes {
            if n.has("id") {
                ids.entry(n.attr("id").to_owned()).or_insert(n.id);
            }
            if n.is("label") && n.has("for") {
                labels.entry(n.attr("for").to_owned()).or_insert(n.id);
            }
        }
        let index = SelectorIndex::new(&html);
        Self {
            html,
            nodes: b.nodes,
            title,
            lang,
            index,
            text: b.text,
            ids,
            labels,
        }
    }

    /// Descendants of a node, in document order.
    pub fn under(&self, i: usize) -> impl Iterator<Item = &Node> {
        self.nodes[i + 1..self.nodes[i].end].iter()
    }

    /// Direct children of a node.
    pub fn children(&self, i: usize) -> impl Iterator<Item = &Node> {
        let mut at = i + 1;
        let end = self.nodes[i].end;
        std::iter::from_fn(move || {
            let n = (at < end).then(|| &self.nodes[at])?;
            at = n.end;
            Some(n)
        })
    }

    /// Ancestors, nearest first.
    pub fn above(&self, i: usize) -> impl Iterator<Item = &Node> {
        std::iter::successors(self.nodes[i].parent, |&p| self.nodes[p].parent)
            .map(|p| &self.nodes[p])
    }

    /// True when `i` is `outer` or lies inside it.
    #[must_use]
    pub fn within(&self, i: usize, outer: usize) -> bool {
        (outer..self.nodes[outer].end).contains(&i)
    }

    /// All text under a node, with single spaces.
    #[must_use]
    pub fn text(&self, i: usize) -> String {
        squeeze(&self.text[self.nodes[i].text.clone()])
    }

    /// The start of the text under a node, at most `max` characters.
    #[must_use]
    pub fn short(&self, i: usize, max: usize) -> String {
        squeeze_clip(&self.text[self.nodes[i].text.clone()], max)
    }

    /// Accessible name: `aria-label`, `aria-labelledby`, `<label for>`, wrapping label, `placeholder`,
    /// `title`, then text, cut to 80 characters.
    #[must_use]
    pub fn name(&self, i: usize) -> String {
        let n = &self.nodes[i];
        let given = self.given_name(i);
        let name = if given.is_empty() {
            match n.tag.as_str() {
                "select" | "textarea" => String::new(),
                "input" => match n.attr("type") {
                    "submit" | "button" | "reset" => squeeze(n.attr("value")),
                    "image" => squeeze(n.attr("alt")),
                    _ => String::new(),
                },
                "img" => squeeze(n.attr("alt")),
                _ => {
                    let text = self.short(i, NAME_CHARS);
                    if text.is_empty() {
                        self.alt_under(i)
                    } else {
                        text
                    }
                }
            }
        } else {
            given
        };
        clip(&name, NAME_CHARS)
    }

    /// The part of the accessible name an author wrote on purpose, without falling back to the text.
    #[must_use]
    pub fn given_name(&self, i: usize) -> String {
        let n = &self.nodes[i];
        let mut name = squeeze(n.attr("aria-label"));
        if name.is_empty() {
            let parts: Vec<String> = n
                .attr("aria-labelledby")
                .split_whitespace()
                .filter_map(|id| self.ids.get(id))
                .map(|&at| self.short(at, NAME_CHARS))
                .collect();
            name = squeeze(&parts.join(" "));
        }
        if name.is_empty() && n.has("id") {
            name = self
                .labels
                .get(n.attr("id"))
                .map(|&at| self.short(at, NAME_CHARS))
                .unwrap_or_default();
        }
        if name.is_empty() && is_control(n) {
            let label = self.above(i).find(|a| a.is("label")).map(|a| a.id);
            name = label
                .map(|at| self.short(at, NAME_CHARS))
                .unwrap_or_default();
        }
        if name.is_empty() {
            name = squeeze(n.attr("placeholder"));
        }
        if name.is_empty() {
            name = squeeze(n.attr("title"));
        }
        clip(&name, NAME_CHARS)
    }

    fn alt_under(&self, i: usize) -> String {
        self.under(i)
            .find(|n| n.is("img") && !n.attr("alt").trim().is_empty())
            .map(|n| squeeze(n.attr("alt")))
            .unwrap_or_default()
    }

    /// Nearest heading, legend or caption inside a node.
    #[must_use]
    pub fn heading(&self, i: usize) -> String {
        self.under(i)
            .find(|n| n.role == "heading" || n.is("legend") || n.is("caption"))
            .map(|n| self.short(n.id, NAME_CHARS))
            .unwrap_or_default()
    }

    /// Number of elements a selector matches in the original page; 0 for an invalid selector.
    #[must_use]
    pub fn count(&self, css: &str) -> usize {
        scraper::Selector::parse(css).map_or(0, |s| self.html.select(&s).count())
    }

    /// A CSS selector that matches only this element.
    #[must_use]
    pub fn selector(&self, i: usize) -> String {
        self.html
            .tree
            .get(self.nodes[i].dom)
            .map(|n| self.index.selector(n))
            .unwrap_or_default()
    }
}

/// True for elements a person can change.
#[must_use]
pub fn is_control(n: &Node) -> bool {
    // A checkbox that says it opens a menu is a styling trick, not a choice.
    let trick = n.has("aria-haspopup") || n.has("aria-expanded") || n.role == "button";
    if trick && n.attr("type") == "checkbox" {
        return false;
    }
    match n.tag.as_str() {
        "select" | "textarea" => true,
        "input" => !matches!(
            n.attr("type"),
            "hidden" | "submit" | "button" | "reset" | "image"
        ),
        _ => false,
    }
}

/// True for elements that act when pressed, links excluded.
#[must_use]
pub fn is_button(n: &Node) -> bool {
    match n.tag.as_str() {
        "button" => true,
        "input" => matches!(n.attr("type"), "submit" | "button" | "image"),
        _ => n.role == "button",
    }
}

fn dom_text(n: NodeRef<'_, Dom>) -> String {
    let joined: String = n
        .descendants()
        .filter_map(|d| d.value().as_text().map(|t| &**t))
        .collect::<Vec<_>>()
        .concat();
    squeeze(&joined)
}

#[derive(Default)]
struct Builder {
    nodes: Vec<Node>,
    text: String,
}

impl Builder {
    fn walk(&mut self, html: &Html) {
        let mut open: Vec<usize> = Vec::new();
        // While set, everything up to the close of this DOM node is ignored.
        let mut skipping: Option<NodeId> = None;
        // Text inside a control belongs to its value, not to the text around it.
        let mut control: Option<usize> = None;
        let mut after_close = false;
        for edge in html.tree.root().traverse() {
            match edge {
                Edge::Open(n) => {
                    if skipping.is_some() {
                        continue;
                    }
                    match n.value() {
                        Dom::Element(el) => {
                            if clean::is_dropped(el) {
                                skipping = Some(n.id());
                                continue;
                            }
                            if after_close || !is_inline(el.name()) {
                                self.text.push(' ');
                            }
                            after_close = false;
                            let id = self.open(n, el, &open);
                            open.push(id);
                            if control.is_none() && matches!(el.name(), "select" | "textarea") {
                                control = Some(id);
                            }
                            if el.name() == "svg" {
                                // Keep the element, drop the drawing.
                                skipping = Some(n.id());
                            }
                        }
                        Dom::Text(t) => {
                            after_close = false;
                            let Some(&top) = open.last() else { continue };
                            if control.is_some() {
                                self.nodes[top].value.get_or_insert_default().push_str(t);
                            } else {
                                self.text.push_str(t);
                                self.nodes[top].own_text +=
                                    t.chars().filter(|c| !c.is_whitespace()).count();
                            }
                        }
                        _ => {}
                    }
                }
                Edge::Close(n) => {
                    let Some(el) = n.value().as_element() else {
                        continue;
                    };
                    if let Some(id) = skipping {
                        if id != n.id() {
                            continue;
                        }
                        skipping = None;
                        if el.name() != "svg" || clean::is_dropped(el) {
                            continue;
                        }
                    }
                    let Some(id) = open.pop() else { continue };
                    self.nodes[id].end = self.nodes.len();
                    self.nodes[id].text.end = self.text.len();
                    if control == Some(id) {
                        control = None;
                    }
                    if !is_inline(el.name()) {
                        self.text.push(' ');
                    }
                    after_close = true;
                }
            }
        }
    }

    fn open(&mut self, n: NodeRef<'_, Dom>, el: &Element, open: &[usize]) -> usize {
        let id = self.nodes.len();
        let attrs: HashMap<String, String> = el
            .attrs()
            .map(|(k, v)| (k.to_owned(), v.to_owned()))
            .collect();
        let mut node = Node {
            id,
            dom: n.id(),
            tag: el.name().to_owned(),
            role: "",
            value: el.attr("value").map(str::to_owned),
            attrs,
            parent: open.last().copied(),
            depth: open.len(),
            end: id + 1,
            own_text: 0,
            text: self.text.len()..self.text.len(),
        };
        if let Some(kind) = node.attrs.get_mut("type") {
            *kind = kind.trim().to_ascii_lowercase();
        }
        node.role = role(&node);
        self.nodes.push(node);
        id
    }
}

fn is_inline(tag: &str) -> bool {
    matches!(
        tag,
        "a" | "abbr"
            | "b"
            | "bdi"
            | "bdo"
            | "cite"
            | "code"
            | "data"
            | "del"
            | "dfn"
            | "em"
            | "font"
            | "i"
            | "ins"
            | "kbd"
            | "label"
            | "mark"
            | "q"
            | "s"
            | "samp"
            | "small"
            | "span"
            | "strong"
            | "sub"
            | "sup"
            | "time"
            | "tt"
            | "u"
            | "var"
    )
}

const ROLES: [&str; 34] = [
    "alert",
    "article",
    "banner",
    "button",
    "checkbox",
    "combobox",
    "complementary",
    "contentinfo",
    "dialog",
    "feed",
    "form",
    "grid",
    "group",
    "heading",
    "img",
    "link",
    "list",
    "listitem",
    "log",
    "main",
    "menu",
    "menuitem",
    "navigation",
    "none",
    "presentation",
    "radio",
    "region",
    "row",
    "search",
    "searchbox",
    "status",
    "tab",
    "table",
    "textbox",
];

fn role(n: &Node) -> &'static str {
    let given = n
        .attr("role")
        .split_whitespace()
        .next()
        .unwrap_or_default()
        .to_ascii_lowercase();
    if let Some(r) = ROLES.iter().find(|r| **r == given) {
        return r;
    }
    match n.tag.as_str() {
        "a" | "area" if n.has("href") => "link",
        "article" => "article",
        "aside" => "complementary",
        "button" | "summary" => "button",
        "dialog" => "dialog",
        "fieldset" | "details" => "group",
        "footer" => "contentinfo",
        "form" => "form",
        "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => "heading",
        "header" => "banner",
        "img" => "img",
        "input" => match n.attr("type") {
            "checkbox" => "checkbox",
            "radio" => "radio",
            "search" => "searchbox",
            "submit" | "button" | "reset" | "image" => "button",
            "hidden" => "none",
            _ => "textbox",
        },
        "li" => "listitem",
        "main" => "main",
        "nav" => "navigation",
        "ol" | "ul" => "list",
        "output" => "status",
        "search" => "search",
        "section" => "region",
        "select" => "combobox",
        "table" => "table",
        "textarea" => "textbox",
        "tr" => "row",
        _ => "",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn named(html: &str) -> String {
        let doc = Doc::parse(html);
        let at = doc.nodes.iter().find(|n| n.has("data-x")).unwrap().id;
        doc.name(at)
    }

    #[test]
    fn names_follow_the_documented_order() {
        for (html, want) in [
            ("<input data-x aria-label=' A  b ' title=t>", "A b"),
            (
                "<b id=l1>One</b><b id=l2>two</b><input data-x aria-labelledby='l1 l2 none'>",
                "One two",
            ),
            (
                "<label for=i>For</label><input data-x id=i placeholder=p>",
                "For",
            ),
            (
                "<label>Zone <select data-x><option>UTC</option></select></label>",
                "Zone",
            ),
            ("<input data-x placeholder=p title=t>", "p"),
            ("<input data-x title=t>", "t"),
            ("<button data-x>Add <b>to</b> cart</button>", "Add to cart"),
            (
                "<a data-x href=/><img src=x alt='The Post'></a>",
                "The Post",
            ),
            ("<input data-x type=submit value=Find>", "Find"),
            (
                "<button data-x><span>A</span><span>B</span></button>",
                "A B",
            ),
            ("<p data-x>pri<b>ce</b></p>", "price"),
            (
                "<form data-x aria-label='Site search'></form>",
                "Site search",
            ),
        ] {
            assert_eq!(named(html), want, "{html}");
        }
        assert_eq!(
            named(&format!("<p data-x>{}</p>", "ab ".repeat(60)))
                .chars()
                .count(),
            80
        );
    }

    #[test]
    fn hidden_parts_leave_no_text() {
        let doc = Doc::parse(
            "<body><p>seen</p><div hidden>no</div><svg><text>no</text></svg><noscript>no</noscript>\
             <template><p>no</p></template><p>too</p>",
        );
        assert_eq!(doc.text(0), "seen too");
    }

    #[test]
    fn subtree_ranges_match_the_nesting() {
        let doc = Doc::parse("<div id=a><ul><li>1<li>2</ul></div><p>");
        let a = doc.nodes.iter().find(|n| n.attr("id") == "a").unwrap();
        let under: Vec<&str> = doc.under(a.id).map(|n| n.tag.as_str()).collect();
        assert_eq!(under, ["ul", "li", "li"]);
        let ul = doc.children(a.id).next().unwrap();
        assert_eq!(doc.children(ul.id).count(), 2);
        assert!(doc.within(ul.id, a.id));
        assert_eq!(doc.above(ul.id).next().unwrap().id, a.id);
    }

    #[test]
    fn very_deep_pages_are_fine() {
        let html = "<div>".repeat(200_000);
        let doc = Doc::parse(&html);
        assert!(doc.nodes.len() > 500);
        assert!(!doc.selector(doc.nodes.len() - 1).is_empty());
    }

    #[test]
    fn fixture_pages_parse() {
        let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/../../fixtures/pages");
        let mut seen = 0;
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            let doc = Doc::parse(&std::fs::read_to_string(&path).unwrap());
            assert!(doc.nodes.len() > 10, "{path:?}");
            assert!(!doc.title.is_empty(), "{path:?}");
            seen += 1;
        }
        assert_eq!(seen, 30);
    }
}
