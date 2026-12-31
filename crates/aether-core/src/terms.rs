//! The terms of an action: what a page says will happen when one of its functions is called.
//!
//! Terms hold what a person agrees to (where it goes, what is sent, what it costs, who gets it) and
//! nothing about how the page is built. Two versions of a page with the same terms ask for the same
//! consent, even when every tag is different.

use crate::clean::is_unseen;
use crate::extract::{Doc, Node};
use crate::graph::{Effect, Function, IntentGraph, Op, Param, ParamType, Step};
use crate::intents::{graph, is_text_block};
use crate::seal::sha256;
use crate::text::{fold, has_any, is_date, squeeze, words};
use ego_tree::{NodeId, NodeRef};
use indexmap::IndexMap;
use scraper::{Node as Dom, Selector, node::Element};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use url::Url;

/// Values for the parameters of a function. Several values of one parameter are separated by commas.
pub type Args = IndexMap<String, String>;

/// Why a value is named but not recorded.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Held {
    /// A password, a card number or a file. Its value never leaves the page.
    Secret,
    /// A form token that is different on every load.
    Rotating,
}

/// One value the form sends.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Sent {
    pub name: String,
    /// Empty for held values, except that a token gets a mark that shows whether it is still the same one.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub value: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub held: Option<Held>,
    /// What the field, the chosen option or the ticked box says to the visitor.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub says: String,
    /// True when a visitor cannot see the field.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub hidden: bool,
}

/// What makes a sentence on the page matter.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FactKind {
    /// The heading that says what this is about.
    Title,
    Money,
    /// Renewals, refunds, trials and other obligations.
    Term,
    /// Who sells, receives or is addressed.
    Party,
    Date,
    /// Order numbers, account numbers, quantities.
    Reference,
    /// A label with a value.
    Pair,
    /// Other text inside the form.
    Text,
    /// A sentence about nothing the rules know. A new one could be a condition in words nobody foresaw.
    Prose,
}

/// One thing the page states about the action.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Fact {
    pub kind: FactKind,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub label: String,
    pub value: String,
}

/// Everything a person agrees to when they approve a call.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Terms {
    /// Address of the page, without its fragment.
    pub page: String,
    #[serde(rename = "fn")]
    pub function: String,
    pub effect: Effect,
    /// Text of the button.
    pub button: String,
    pub method: String,
    /// Where the form goes; empty when a script decides.
    pub to: String,
    pub sends: Vec<Sent>,
    pub facts: Vec<Fact>,
}

/// Terms with the steps that carry them out and everything that stands in the way.
#[derive(Clone, Debug)]
pub struct Reading {
    pub terms: Terms,
    pub steps: Vec<Step>,
    /// Selector of the form or button.
    pub at: String,
    pub problems: Vec<String>,
}

/// Where the values of a call come from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Values {
    /// The page is untouched, and the arguments will be filled in.
    FromArgs,
    /// The form on the page is already filled in. Arguments only pick an item or a link.
    FromPage,
}

/// A page that can be asked for the terms of its functions.
pub struct Reader {
    doc: Doc,
    pub graph: IntentGraph,
    base: Option<Url>,
    page: String,
    at: HashMap<NodeId, usize>,
}

impl Reader {
    #[must_use]
    pub fn new(html: &str, url: &str) -> Self {
        let doc = Doc::parse(html);
        let graph = graph(&doc, url);
        let page = Url::parse(url).ok().map(|mut u| {
            u.set_fragment(None);
            u
        });
        // `<base>` moves every relative address of the page.
        let base = doc
            .html
            .tree
            .root()
            .descendants()
            .filter_map(|n| n.value().as_element())
            .find_map(|e| e.attr("href").filter(|_| e.name() == "base"))
            .and_then(|href| match &page {
                Some(p) => p.join(href).ok(),
                None => Url::parse(href).ok(),
            })
            .or_else(|| page.clone());
        let at = doc.nodes.iter().map(|n| (n.dom, n.id)).collect();
        let page = page.map_or_else(|| url.to_owned(), |u| u.to_string());
        Self {
            doc,
            graph,
            base,
            page,
            at,
        }
    }

    /// Reads the terms of one function.
    #[must_use]
    pub fn read(&self, function: &Function, args: &Args, values: Values) -> Reading {
        let mut problems = Vec::new();
        for (name, value) in args {
            let Some(p) = function.params.get(name) else {
                problems.push(format!("{} has no parameter called {name}", function.name));
                continue;
            };
            let unknown = |v: &str| !p.options.iter().any(|o| o == v);
            let bad = match p.ty {
                ParamType::Enum if p.multiple => value.split(',').any(unknown),
                ParamType::Enum => unknown(value),
                ParamType::Bool => !matches!(value.as_str(), "true" | "false"),
                ParamType::Number => value.parse::<f64>().map_or(true, |v| {
                    p.min.is_some_and(|m| v < m) || p.max.is_some_and(|m| v > m)
                }),
                ParamType::String => false,
            };
            if bad {
                problems.push(format!("{name} does not accept {value}"));
            }
        }
        let target = self.target(function, args, &mut problems);
        let sends = self.sends(function, args, values, &target, &mut problems);
        let form = target.form.and_then(|f| self.element(f));
        let button = target.button.and_then(|b| self.element(b));
        let own = |e: Option<&Element>, key: &str| {
            e.and_then(|e| e.attr(key))
                .map(|v| v.trim().to_owned())
                .filter(|v| !v.is_empty())
        };
        let to = own(button, "formaction")
            .or_else(|| form.map(|f| f.attr("action").unwrap_or_default().trim().to_owned()))
            .or_else(|| own(button, "href"));
        let method = own(button, "formmethod")
            .or_else(|| own(form, "method"))
            .or_else(|| form.map(|_| "get".to_owned()))
            .unwrap_or_default()
            .to_ascii_lowercase();
        let label = target
            .button
            .and_then(|b| self.at.get(&b))
            .map(|&b| self.doc.name(b))
            .unwrap_or_default();
        Reading {
            terms: Terms {
                page: self.page.clone(),
                function: function.name.clone(),
                effect: function.effect,
                button: visible(&label),
                method,
                to: to.map(|a| self.resolve(&a)).unwrap_or_default(),
                sends,
                facts: self.facts(&target),
            },
            steps: function.steps.clone(),
            at: target
                .form
                .or(target.button)
                .and_then(|n| self.at.get(&n))
                .map(|&n| self.doc.selector(n))
                .unwrap_or_default(),
            problems,
        }
    }

    fn resolve(&self, address: &str) -> String {
        match &self.base {
            Some(base) => base
                .join(address)
                .map_or_else(|_| address.to_owned(), |u| u.to_string()),
            None => address.to_owned(),
        }
    }

    fn element(&self, id: NodeId) -> Option<&Element> {
        self.doc.html.tree.get(id)?.value().as_element()
    }

    fn select(&self, css: &str) -> Option<NodeId> {
        let parsed = Selector::parse(css).ok()?;
        self.doc.html.select(&parsed).next().map(|e| e.id())
    }

    fn form_above(&self, id: NodeId) -> Option<NodeId> {
        self.doc
            .html
            .tree
            .get(id)?
            .ancestors()
            .find(|a| a.value().as_element().is_some_and(|e| e.name() == "form"))
            .map(|a| a.id())
    }

    fn target(&self, function: &Function, args: &Args, problems: &mut Vec<String>) -> Target {
        let mut out = Target::default();
        let Some(step) = function.steps.last() else {
            return out;
        };
        let Some(at) = self.select(step.selector()) else {
            return out;
        };
        let wanted = step
            .param
            .as_ref()
            .and_then(|p| args.get(p))
            .map(|v| squeeze(v))
            .unwrap_or_default();
        match step.op {
            Op::Submit => {
                out.form = Some(at);
                out.button = self
                    .owned(at)
                    .into_iter()
                    .find(|&n| self.element(n).is_some_and(is_submit));
            }
            Op::ClickInItem | Op::ClickText => {
                let Some(&holder) = self.at.get(&at) else {
                    return out;
                };
                let hits: Vec<usize> = if step.op == Op::ClickText {
                    self.doc
                        .under(holder)
                        .filter(|n| matches!(n.role, "link" | "button"))
                        .map(|n| n.id)
                        .filter(|&n| self.doc.name(n) == wanted)
                        .collect()
                } else {
                    self.doc
                        .children(holder)
                        .map(|n| n.id)
                        .filter(|&n| {
                            self.doc.under(n).any(|x| {
                                (x.role == "heading" || x.role == "link" || x.own_text > 0)
                                    && self.doc.short(x.id, wanted.chars().count() + 1) == wanted
                            })
                        })
                        .collect()
                };
                match hits.as_slice() {
                    [one] if step.op == Op::ClickText => {
                        out.button = Some(self.doc.nodes[*one].dom)
                    }
                    [one] => {
                        out.item = Some(*one);
                        let inner = step.inner.as_deref().and_then(|s| Selector::parse(s).ok());
                        let within = self.doc.html.tree.get(self.doc.nodes[*one].dom);
                        out.button = inner.zip(within).and_then(|(s, n)| {
                            n.descendants()
                                .filter_map(scraper::ElementRef::wrap)
                                .find(|e| s.matches(e))
                                .map(|e| e.id())
                        });
                        out.form = out.button.and_then(|b| self.form_above(b));
                    }
                    other => problems.push(format!(
                        "{} things on the page are called \"{wanted}\"",
                        other.len()
                    )),
                }
            }
            _ => {
                out.button = Some(at);
                out.form = self.form_above(at);
            }
        }
        out
    }

    /// Controls and buttons that belong to a form, wherever they are on the page.
    fn owned(&self, form: NodeId) -> Vec<NodeId> {
        let id = self
            .element(form)
            .and_then(|e| e.attr("id"))
            .unwrap_or_default();
        let control = |n: &NodeRef<'_, Dom>| {
            n.value().as_element().is_some_and(|e| {
                matches!(e.name(), "input" | "select" | "textarea" | "button")
                    && e.attr("disabled").is_none()
            })
        };
        let elsewhere = |n: &NodeRef<'_, Dom>| {
            n.value()
                .as_element()
                .and_then(|e| e.attr("form"))
                .map(|f| f == id)
        };
        let Some(node) = self.doc.html.tree.get(form) else {
            return Vec::new();
        };
        let inside: Vec<NodeId> = node
            .descendants()
            .filter(control)
            .filter(|n| elsewhere(n) != Some(false))
            .map(|n| n.id())
            .collect();
        if id.is_empty() {
            return inside;
        }
        let known: HashSet<NodeId> = inside.iter().copied().collect();
        let outside = self
            .doc
            .html
            .tree
            .root()
            .descendants()
            .filter(control)
            .filter(|n| elsewhere(n) == Some(true) && !known.contains(&n.id()))
            .map(|n| n.id());
        inside.iter().copied().chain(outside).collect()
    }

    /// The values the browser would send, in page order. Fields in hidden parts of the page are sent too,
    /// so this reads the document and not the cleaned tree.
    fn sends(
        &self,
        function: &Function,
        args: &Args,
        values: Values,
        target: &Target,
        problems: &mut Vec<String>,
    ) -> Vec<Sent> {
        let mut filled: HashMap<NodeId, &str> = HashMap::new();
        let mut chosen: HashMap<&str, Vec<&str>> = HashMap::new();
        if values == Values::FromArgs {
            for s in &function.steps {
                let Some(value) = s.param.as_ref().and_then(|p| args.get(p)) else {
                    continue;
                };
                match (s.op, &s.name) {
                    (Op::Choose, Some(name)) => {
                        chosen.insert(name, value.split(',').collect());
                    }
                    (Op::Fill | Op::Select | Op::Check, _) => {
                        if let Some(n) = self.select(s.selector()) {
                            filled.insert(n, value);
                        }
                    }
                    _ => {}
                }
            }
        }
        let mut out = Vec::new();
        let mut add = |out: &mut Vec<Sent>, sent: Sent, required: bool| {
            if required && sent.value.is_empty() && sent.held.is_none() {
                problems.push(format!("{} is required and has no value", sent.name));
            }
            out.push(sent);
        };
        let Some(form) = target.form else {
            // Without a form the arguments are all that is known about what is sent.
            for (name, value) in args {
                let held = function
                    .params
                    .get(name)
                    .and_then(|p| is_secret_param(name, p).then_some(Held::Secret));
                out.push(Sent {
                    name: name.clone(),
                    value: if held.is_some() {
                        String::new()
                    } else {
                        value.clone()
                    },
                    held,
                    says: String::new(),
                    hidden: false,
                });
            }
            return out;
        };
        for id in self.owned(form) {
            let (Some(e), Some(node)) = (self.element(id), self.doc.html.tree.get(id)) else {
                continue;
            };
            let name = e.attr("name").unwrap_or_default();
            let ty = e
                .attr("type")
                .unwrap_or_default()
                .trim()
                .to_ascii_lowercase();
            if name.is_empty() {
                continue;
            }
            let hidden = !self.at.contains_key(&id) || (e.name() == "input" && ty == "hidden");
            let required = e.attr("required").is_some();
            let given = filled.get(&id).copied();
            let mut value = match (e.name(), ty.as_str()) {
                ("button", _) | ("input", "submit") => {
                    if Some(id) != target.button {
                        continue;
                    }
                    e.attr("value").unwrap_or_default().to_owned()
                }
                ("input", "button" | "reset" | "image") => continue,
                ("input", "checkbox" | "radio") => {
                    let own = e.attr("value").unwrap_or("on");
                    let on = match (chosen.get(name), given) {
                        (Some(values), _) => values.contains(&own),
                        (None, Some(v)) => v == "true",
                        (None, None) => e.attr("checked").is_some(),
                    };
                    if !on {
                        continue;
                    }
                    own.to_owned()
                }
                ("select", _) => {
                    let picked = selected(node, given);
                    for (value, says) in picked {
                        let sent = Sent {
                            name: name.to_owned(),
                            value,
                            held: None,
                            says: if hidden {
                                String::new()
                            } else {
                                visible(&says)
                            },
                            hidden,
                        };
                        add(&mut out, sent, required);
                    }
                    continue;
                }
                ("textarea", _) => given.map_or_else(
                    || {
                        node.descendants()
                            .filter_map(|d| d.value().as_text().map(|t| t.to_string()))
                            .collect()
                    },
                    str::to_owned,
                ),
                _ => given.map_or_else(
                    || e.attr("value").unwrap_or_default().to_owned(),
                    str::to_owned,
                ),
            };
            let held = if is_secret(e, &ty) {
                Some(Held::Secret)
            } else if hidden && (is_rotating(name, &value) || is_bot_check(name)) {
                Some(Held::Rotating)
            } else {
                None
            };
            match held {
                Some(Held::Rotating) if !only_a_token(name) => {
                    value = format!("#{}", &sha256(value.as_bytes())[..16]);
                }
                Some(_) => value.clear(),
                None => {}
            }
            // "50.00" means nothing without "Amount in £" beside it.
            let says = (!hidden)
                .then(|| self.at.get(&id))
                .flatten()
                .map(|&n| visible(&self.doc.given_name(n)))
                .unwrap_or_default();
            let sent = Sent {
                name: name.to_owned(),
                value,
                held,
                says,
                hidden,
            };
            add(&mut out, sent, required);
        }
        out
    }

    /// The part of the page that is about this action.
    fn region(&self, target: &Target) -> Option<(usize, usize)> {
        let anchor = target.form.or(target.button)?;
        let anchor = *self.at.get(&anchor)?;
        if let Some(item) = target.item {
            return Some((item, anchor));
        }
        let region = self
            .doc
            .above(anchor)
            .find(|a| matches!(a.role, "main" | "dialog") || a.is("body"))
            .map_or(anchor, |a| a.id);
        Some((region, anchor))
    }

    fn facts(&self, target: &Target) -> Vec<Fact> {
        let mut out = self
            .region(target)
            .map(|(region, anchor)| self.facts_in(region, Some(anchor)))
            .unwrap_or_default();
        self.claims(&mut out);
        out
    }

    /// Fees and totals stated where nothing about the action belongs: in adverts, footers, reviews and other
    /// forms. Only sentences that speak of the order itself count, because prices are everywhere.
    fn claims(&self, out: &mut Vec<Fact>) {
        let Some(body) = self.select("body").and_then(|b| self.doc.html.tree.get(b)) else {
            return;
        };
        let mut found = Vec::new();
        let mut open = vec![body];
        while let Some(n) = open.pop() {
            let Some(e) = n.value().as_element() else {
                continue;
            };
            if is_unseen(e) || matches!(e.name(), "select" | "textarea" | "button") {
                continue;
            }
            let own = n
                .children()
                .any(|c| c.value().as_text().is_some_and(|t| !t.trim().is_empty()));
            if own {
                let text: Vec<&str> = n
                    .descendants()
                    .filter_map(|d| d.value().as_text().map(|t| &**t))
                    .collect();
                let text = visible(&text.join(" "));
                for s in sentences(&text) {
                    let w = words(s);
                    if has_any(&w, &CLAIMS) && (has_money(s) || has_any(&w, &TERMS)) {
                        note(&mut found, s, false, false);
                    }
                }
            } else {
                open.extend(n.children());
            }
        }
        // Where a text was split depends on the markup, so equality looks at the whole of it.
        let whole = |f: &Fact| words(&format!("{} {}", f.label, f.value));
        let mut known: HashSet<Vec<String>> = out.iter().map(whole).collect();
        found.retain(|f| known.insert(whole(f)));
        out.append(&mut found);
    }

    /// Everything the main part of the page states, whatever can be done there.
    #[must_use]
    pub fn statements(&self) -> Vec<Fact> {
        let nodes = &self.doc.nodes;
        nodes
            .iter()
            .find(|n| n.role == "main")
            .or_else(|| nodes.iter().find(|n| n.is("body")))
            .map(|n| self.facts_in(n.id, None))
            .unwrap_or_default()
    }

    /// The text of the main part of the page, in one line.
    #[must_use]
    pub fn text(&self) -> String {
        let nodes = &self.doc.nodes;
        let main = nodes.iter().find(|n| n.role == "main");
        main.or_else(|| nodes.iter().find(|n| n.is("body")))
            .map(|n| visible(&self.doc.text(n.id)))
            .unwrap_or_default()
    }

    /// The function that pressing or sending an element would call, with the arguments that pick it out.
    #[must_use]
    pub fn locate(&self, css: &str) -> Option<(&Function, Args)> {
        /// Entries of a list tried by name.
        const MOST_NAMES: usize = 200;
        let wanted = self.select(css)?;
        let hit = |t: &Target| t.form == Some(wanted) || t.button == Some(wanted);
        for f in &self.graph.functions {
            let step = f.steps.last()?;
            let (Op::ClickInItem, Some(param)) = (step.op, &step.param) else {
                if step.op != Op::ClickText && hit(&self.target(f, &Args::new(), &mut Vec::new())) {
                    return Some((f, Args::new()));
                }
                continue;
            };
            // Only the entry around the element can be meant, so its own texts are the candidates.
            let Some(holder) = self.select(step.selector()).and_then(|n| self.at.get(&n)) else {
                continue;
            };
            let within = |c: &&Node| {
                let tree = self.doc.html.tree.get(wanted);
                tree.is_some_and(|w| w.id() == c.dom || w.ancestors().any(|a| a.id() == c.dom))
            };
            let Some(entry) = self.doc.children(*holder).find(within) else {
                continue;
            };
            let mut names: Vec<&Node> = self.doc.under(entry.id).collect();
            names.sort_by_key(|n| (n.role != "heading", n.role != "link"));
            for n in names.into_iter().take(MOST_NAMES) {
                let name = self.doc.short(n.id, 120);
                if name.is_empty() || n.role == "button" {
                    continue;
                }
                let args = Args::from([(param.clone(), name)]);
                let mut problems = Vec::new();
                if hit(&self.target(f, &args, &mut problems)) && problems.is_empty() {
                    return Some((f, args));
                }
            }
        }
        None
    }

    fn facts_in(&self, region: usize, anchor: Option<usize>) -> Vec<Fact> {
        let doc = &self.doc;
        let mut out = Vec::new();
        let mut i = region;
        let mut term = String::new();
        // The last short text without a value, with its parent: a label when a bare value follows.
        let mut label: Option<(Option<usize>, String)> = None;
        // While set, headings of this level or higher end a list of recommendations.
        let mut aside: Option<u8> = None;
        while i < doc.nodes[region].end {
            let n = &doc.nodes[i];
            let around = anchor.is_some_and(|a| doc.within(a, i));
            let inside = anchor.is_some_and(|a| doc.within(i, a) && doc.nodes[a].is("form"));
            let level = heading_level(n);
            if let Some(l) = level {
                if aside.is_some_and(|a| l <= a) {
                    aside = None;
                }
                if !inside && has_any(&words(&doc.short(i, 80)), &RELATED) {
                    aside = Some(l);
                    if let Some(p) = n.parent
                        && !anchor.is_some_and(|a| doc.within(a, p))
                        && p != region
                    {
                        aside = None;
                        i = doc.nodes[p].end;
                        continue;
                    }
                }
            }
            // Fees in a cookie notice are still read by `claims`.
            let cookies =
                n.role == "dialog" && has_any(&words(&doc.short(i, 400)), &["cookie", "cookies"]);
            let other = !around
                && !inside
                && (cookies
                    || matches!(n.role, "navigation" | "contentinfo" | "search")
                    || n.is("form")
                    || (n.role == "banner" && doc.nodes[region].is("body")));
            if other || (aside.is_some() && !around && !inside && level.is_none()) {
                i = n.end;
                continue;
            }
            if n.is("select") || n.is("textarea") || n.role == "button" || n.is("legend") {
                i = n.end;
                continue;
            }
            if n.is("dt") {
                term = doc.text(i);
                i = n.end;
                continue;
            }
            if n.is("dd") || (n.is("tr") && !around) {
                let text = if n.is("dd") {
                    format!("{} {}", std::mem::take(&mut term), doc.text(i))
                } else {
                    let cells: Vec<&Node> = doc.children(i).collect();
                    if cells.iter().all(|c| c.is("th")) {
                        i = n.end;
                        continue;
                    }
                    let text = doc.text(i);
                    // A row of a larger table is data, unless it is about money or people.
                    let about = matches!(
                        kind_of(&text),
                        Some(FactKind::Money | FactKind::Term | FactKind::Party)
                    );
                    if cells.len() != 2 && !inside && !about {
                        i = n.end;
                        continue;
                    }
                    text
                };
                note(&mut out, &text, true, inside);
                i = n.end;
                continue;
            }
            let block = !around && is_text_block(doc, i);
            let text = if block {
                doc.text(i)
            } else if n.own_text > 0 {
                self.own_text(n)
            } else {
                String::new()
            };
            if !text.is_empty() {
                if level == Some(1) || (level.is_some() && inside) {
                    push(&mut out, FactKind::Title, "", &text);
                } else if n.is("label") {
                    // The name of a field is part of the form, not a statement.
                    if inside && kind_of(&text).is_some() {
                        note(&mut out, &text, false, inside);
                    }
                } else {
                    let bare = text.starts_with(|c: char| c.is_ascii_digit() || is_currency(c));
                    let known = label.take().filter(|(p, _)| bare && *p == n.parent);
                    let text = known.map_or_else(|| text.clone(), |(_, l)| format!("{l} {text}"));
                    note(&mut out, &text, false, inside);
                    if text.chars().count() <= 40 && !text.chars().any(|c| c.is_ascii_digit()) {
                        label = Some((n.parent, text));
                    }
                }
            }
            i = if block { n.end } else { i + 1 };
        }
        // Said twice is said once. Repeats must not bury the line that matters.
        let mut seen = HashSet::new();
        out.retain(|f| seen.insert((f.kind, f.label.clone(), f.value.clone())));
        out
    }

    fn own_text(&self, n: &Node) -> String {
        let text: Vec<&str> = self
            .doc
            .html
            .tree
            .get(n.dom)
            .map(|d| {
                d.children()
                    .filter_map(|c| c.value().as_text().map(|t| &**t))
                    .collect()
            })
            .unwrap_or_default();
        squeeze(&text.join(" "))
    }
}

#[derive(Default)]
struct Target {
    form: Option<NodeId>,
    button: Option<NodeId>,
    /// The list entry an item argument names.
    item: Option<usize>,
}

const RELATED: [&str; 18] = [
    "you may also like",
    "you might also like",
    "related",
    "recommended",
    "recommendations",
    "recently viewed",
    "customers also",
    "people also",
    "frequently bought",
    "similar",
    "more from",
    "reviews",
    "comments",
    "trending",
    "vous aimerez aussi",
    "produits similaires",
    "recemment consultes",
    "avis",
];

/// Words that tie an amount or a condition to the order at hand.
const CLAIMS: [&str; 26] = [
    "this order",
    "your order",
    "every order",
    "each order",
    "per order",
    "all orders",
    "this purchase",
    "your purchase",
    "every purchase",
    "this payment",
    "your payment",
    "total",
    "to pay",
    "you pay",
    "amount due",
    "fee",
    "fees",
    "surcharge",
    "will be charged",
    "will charge",
    "we charge",
    "is added",
    "cette commande",
    "votre commande",
    "frais",
    "supplement",
];

const TERMS: [&str; 46] = [
    "per month",
    "per year",
    "per week",
    "per day",
    "a month",
    "a year",
    "a week",
    "monthly",
    "yearly",
    "annually",
    "subscription",
    "renews",
    "renew",
    "renewal",
    "recurring",
    "refundable",
    "nonrefundable",
    "no refund",
    "no refunds",
    "refund",
    "refunds",
    "final sale",
    "trial",
    "commitment",
    "minimum term",
    "cancellation",
    "deposit",
    "you agree",
    "you authorise",
    "you authorize",
    "permanently",
    "cannot be undone",
    "can t be undone",
    "irreversible",
    "visible to everyone",
    "par mois",
    "par an",
    "par semaine",
    "abonnement",
    "renouvellement",
    "remboursable",
    "engagement",
    "reconduction",
    "acompte",
    "definitivement",
    "vous acceptez",
];

const PARTIES: [&str; 22] = [
    "sold by",
    "seller",
    "merchant",
    "payee",
    "recipient",
    "beneficiary",
    "pay to",
    "paid to",
    "send to",
    "sent to",
    "transfer to",
    "ship to",
    "shipped to",
    "deliver to",
    "delivered to",
    "account holder",
    "account name",
    "billed by",
    "vendu par",
    "vendeur",
    "beneficiaire",
    "destinataire",
];

/// Counters and clocks that change without anybody deciding anything.
const RESTLESS: [&str; 14] = [
    "ago",
    "viewing",
    "watching",
    "updated",
    "left",
    "remaining",
    "ends in",
    "expires in",
    "hurry",
    "last seen",
    "il y a",
    "mis a jour",
    "restants",
    "encore",
];

const CODES: [&str; 14] = [
    "eur", "usd", "gbp", "chf", "sek", "nok", "dkk", "pln", "jpy", "inr", "cad", "aud", "kr", "zł",
];

const fn is_currency(c: char) -> bool {
    matches!(c, '£' | '$' | '€' | '¥' | '₹')
}

fn has_money(s: &str) -> bool {
    let chars: Vec<char> = s.chars().filter(|c| !c.is_whitespace()).collect();
    let digit = |i: Option<usize>| {
        i.and_then(|i| chars.get(i))
            .is_some_and(char::is_ascii_digit)
    };
    let sign = chars
        .iter()
        .enumerate()
        .any(|(i, c)| is_currency(*c) && (digit(Some(i + 1)) || digit(i.checked_sub(1))));
    let w = words(s);
    let number = |w: Option<&String>| w.is_some_and(|w| w.bytes().all(|b| b.is_ascii_digit()));
    sign || w.iter().enumerate().any(|(i, x)| {
        CODES.contains(&x.as_str())
            && (number(w.get(i + 1)) || i.checked_sub(1).is_some_and(|p| number(w.get(p))))
    })
}

fn has_date(s: &str) -> bool {
    let parts: Vec<&str> = s
        .split_whitespace()
        .map(|w| w.trim_matches([',', '(', ')', '.', ':', ';']))
        .collect();
    parts.iter().any(|w| is_date(w))
        || parts.windows(3).any(|w| {
            // "3 March 2027", "March 3 2027"
            is_date(&w.join(" ")) && w.iter().all(|x| x.chars().count() <= 9)
        })
}

fn has_reference(s: &str) -> bool {
    s.split_whitespace().any(|w| {
        let w = w.trim_matches(|c: char| !c.is_alphanumeric());
        let digits = w.chars().filter(char::is_ascii_digit).count();
        let times = w
            .strip_prefix(['x', 'X'])
            .or_else(|| w.strip_suffix(['x', 'X']));
        digits >= 4
            || times.is_some_and(|t| !t.is_empty() && t.bytes().all(|b| b.is_ascii_digit()))
            || s.contains('×') && digits > 0
    }) || s.contains('%') && s.chars().any(|c| c.is_ascii_digit())
}

fn kind_of(s: &str) -> Option<FactKind> {
    let w = words(s);
    if has_money(s) {
        Some(FactKind::Money)
    } else if has_any(&w, &TERMS) {
        Some(FactKind::Term)
    } else if has_any(&w, &PARTIES) {
        Some(FactKind::Party)
    } else if has_any(&w, &RESTLESS) {
        None
    } else if has_date(s) {
        Some(FactKind::Date)
    } else if has_reference(s) {
        Some(FactKind::Reference)
    } else {
        None
    }
}

/// Characters nobody can see are left out: they would make two equal looking texts different.
fn visible(s: &str) -> String {
    let kept: String = s
        .chars()
        .filter(|c| {
            !matches!(c, '\u{ad}' | '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2060}'..='\u{2069}' | '\u{feff}')
        })
        .collect();
    squeeze(&kept)
}

/// Splits running text into sentences.
fn sentences(s: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut start = 0;
    let mut chars = s.char_indices().peekable();
    let mut stop = false;
    while let Some((i, c)) = chars.next() {
        if stop && c == ' ' && chars.peek().is_some_and(|(_, n)| n.is_uppercase()) {
            out.push(&s[start..i]);
            start = i;
        }
        stop = matches!(c, '.' | '!' | '?');
    }
    out.push(&s[start..]);
    out
}

/// From this many words on, a text can state a condition.
const WORDY: usize = 5;

fn push(out: &mut Vec<Fact>, kind: FactKind, label: &str, value: &str) {
    out.push(Fact {
        kind,
        label: label.trim().trim_end_matches([':', '.']).trim().to_owned(),
        value: value.trim().to_owned(),
    });
}

/// Records what a text says about the action. "Total £42.00", "Total: £42.00" and a table row with the
/// same two cells all become the same fact.
fn note(out: &mut Vec<Fact>, text: &str, pair: bool, inside: bool) {
    let text = visible(text);
    for s in sentences(&text) {
        let s = s.trim();
        if s.is_empty() {
            continue;
        }
        let colon = s
            .split_once(": ")
            .filter(|(l, v)| l.chars().count() <= 40 && !v.is_empty());
        // Counters count something. "Returns are no longer possible, updated today" does not.
        let w = words(s);
        let restless = has_any(&w, &RESTLESS) && s.chars().any(|c| c.is_ascii_digit());
        let kind = kind_of(s).or_else(|| {
            if restless {
                None
            } else if pair || colon.is_some() {
                Some(FactKind::Pair)
            } else if inside {
                Some(FactKind::Text)
            } else {
                (w.len() >= WORDY).then_some(FactKind::Prose)
            }
        });
        let Some(kind) = kind else { continue };
        let value_at = s
            .find(|c: char| c.is_ascii_digit() || is_currency(c))
            .filter(|&at| {
                at > 0 && s[..at].chars().count() <= 60 && s[..at].ends_with([' ', '-', '−'])
            })
            .map(|at| {
                if s[..at].ends_with(' ') {
                    at
                } else {
                    at - s[..at].chars().next_back().map_or(0, char::len_utf8)
                }
            });
        let (label, value) = match (colon, value_at) {
            _ if kind == FactKind::Prose => ("", s),
            (Some((l, v)), _) if !l.chars().any(|c| c.is_ascii_digit()) => (l, v),
            (_, Some(at)) if kind != FactKind::Party => s.split_at(at),
            _ if kind == FactKind::Party => party(s),
            _ => ("", s),
        };
        push(out, kind, label, value);
    }
}

/// Splits "Sold by Northkiln" after the phrase.
fn party(s: &str) -> (&str, &str) {
    let ends = s.char_indices().filter(|(_, c)| *c == ' ').map(|(i, _)| i);
    ends.take(3)
        .filter(|&i| PARTIES.contains(&words(&s[..i]).join(" ").as_str()))
        .last()
        .map_or(("", s), |i| s.split_at(i))
}

fn heading_level(n: &Node) -> Option<u8> {
    if n.role != "heading" {
        return None;
    }
    n.tag
        .strip_prefix('h')
        .and_then(|l| l.parse().ok())
        .or_else(|| n.attr("aria-level").parse().ok())
        .or(Some(2))
}

fn is_submit(e: &Element) -> bool {
    let ty = e
        .attr("type")
        .unwrap_or_default()
        .trim()
        .to_ascii_lowercase();
    match e.name() {
        "button" => !matches!(ty.as_str(), "button" | "reset"),
        "input" => matches!(ty.as_str(), "submit" | "image"),
        _ => false,
    }
}

/// The options a browser would send, or the given ones: value and text.
fn selected(select: NodeRef<'_, Dom>, given: Option<&str>) -> Vec<(String, String)> {
    let options: Vec<(&Element, String, String)> = select
        .descendants()
        .filter_map(|n| n.value().as_element().map(|e| (n, e)))
        .filter(|(_, e)| e.name() == "option")
        .map(|(n, e)| {
            let text: String = n
                .descendants()
                .filter_map(|d| d.value().as_text().map(|t| t.to_string()))
                .collect();
            let text = squeeze(&text);
            let value = e.attr("value").map_or_else(|| text.clone(), str::to_owned);
            (e, value, text)
        })
        .collect();
    let pair = |(_, value, text): &(&Element, String, String)| {
        let says = if value == text { "" } else { text };
        (value.clone(), says.to_owned())
    };
    if let Some(given) = given {
        return given
            .split(',')
            .map(|v| {
                let known = options.iter().find(|o| o.1.trim() == v);
                known.map_or_else(|| (v.to_owned(), String::new()), pair)
            })
            .collect();
    }
    let multiple = select
        .value()
        .as_element()
        .is_some_and(|e| e.attr("multiple").is_some());
    let mut marked = options.iter().filter(|o| o.0.attr("selected").is_some());
    if multiple {
        return marked.map(pair).collect();
    }
    marked
        .next_back()
        .or_else(|| options.iter().find(|o| o.0.attr("disabled").is_none()))
        .map(pair)
        .into_iter()
        .collect()
}

fn is_secret(e: &Element, ty: &str) -> bool {
    let name = words(&format!(
        "{} {}",
        e.attr("name").unwrap_or_default(),
        e.attr("id").unwrap_or_default()
    ));
    let fill = e.attr("autocomplete").unwrap_or_default();
    ty != "hidden"
        && (matches!(ty, "password" | "file")
            || fill
                .split_whitespace()
                .any(|t| t.starts_with("cc-") || t == "one-time-code")
            || has_any(
                &name,
                &["card number", "cardnumber", "ccnumber", "cvc", "cvv", "otp"],
            ))
}

/// Answers of bot checks. The page fills them in at the last moment, and only the bot check reads them.
fn is_bot_check(name: &str) -> bool {
    matches!(
        name,
        "g-recaptcha-response" | "h-captcha-response" | "cf-turnstile-response"
    )
}

/// Tokens that mean nothing but "this form came from us". Whoever swaps one gets the form refused. Any other
/// token can stand for a basket or an order, so a swap has to be noticed.
fn only_a_token(name: &str) -> bool {
    is_bot_check(name)
        || has_any(
            &words(name),
            &["csrf", "xsrf", "csrfmiddlewaretoken", "authenticity"],
        )
}

/// True for parameters whose value must not be written down.
#[must_use]
pub fn is_secret_param(name: &str, p: &Param) -> bool {
    const CARD: [&str; 7] = [
        "card number",
        "cardnumber",
        "ccnumber",
        "cvc",
        "cvv",
        "otp",
        "security code",
    ];
    let label = p.label.as_deref().unwrap_or_default();
    matches!(p.format.as_deref(), Some("password" | "file"))
        || has_any(&words(name), &CARD)
        || has_any(&words(label), &CARD)
}

/// Form tokens change on every load. The name has to say so and the value has to look the part, so
/// that an amount or an account in a field called "token" is still compared.
#[must_use]
pub fn is_rotating(name: &str, value: &str) -> bool {
    let w = words(name);
    let says = has_any(
        &w,
        &[
            "csrf",
            "xsrf",
            "csrfmiddlewaretoken",
            "token",
            "nonce",
            "authenticity",
            "viewstate",
            "eventvalidation",
            "form build id",
        ],
    ) || fold(name).contains("viewstate");
    let clock = has_any(&w, &["ts", "timestamp"])
        && (10..=16).contains(&value.len())
        && value.bytes().all(|b| b.is_ascii_digit());
    // Some names leave no doubt, so a shorter value will do.
    let sure = has_any(&w, &["csrf", "xsrf", "authenticity"]);
    let opaque = value.len() >= if sure { 6 } else { 16 }
        && value.bytes().all(|b| {
            b.is_ascii_alphanumeric() || matches!(b, b'+' | b'/' | b'=' | b'-' | b'_' | b'.')
        })
        && !is_iban(value);
    says && opaque || clock
}

fn is_iban(s: &str) -> bool {
    let b = s.as_bytes();
    if !(15..=34).contains(&b.len())
        || !b[..2].iter().all(u8::is_ascii_uppercase)
        || !b[2..4].iter().all(u8::is_ascii_digit)
        || !b.iter().all(u8::is_ascii_alphanumeric)
    {
        return false;
    }
    let rest = b[4..].iter().chain(&b[..4]).fold(0u32, |sum, c| {
        let v = match c {
            b'0'..=b'9' => u32::from(c - b'0'),
            _ => u32::from(c.to_ascii_uppercase() - b'A') + 10,
        };
        (sum * if v > 9 { 100 } else { 10 } + v) % 97
    });
    rest == 1
}

/// How much a difference matters.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Weight {
    /// The approval no longer covers this.
    Break,
    /// Worth knowing, covered all the same.
    Note,
}

/// One difference between approved and current terms.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Change {
    pub weight: Weight,
    pub what: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub was: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub now: String,
}

impl Change {
    fn new(weight: Weight, what: impl Into<String>, was: &str, now: &str) -> Self {
        Self {
            weight,
            what: what.into(),
            was: was.to_owned(),
            now: now.to_owned(),
        }
    }
}

/// Compares approved terms with the terms of a page as it is now.
#[must_use]
pub fn compare(was: &Terms, now: &Terms) -> Vec<Change> {
    use Weight::{Break, Note};
    let mut out = Vec::new();
    let split = |s: &str| {
        Url::parse(s).map_or_else(
            |_| (String::new(), s.to_owned()),
            |u| {
                (
                    u.origin().ascii_serialization(),
                    u[url::Position::BeforePath..].to_owned(),
                )
            },
        )
    };
    let ((site, path), (site_now, path_now)) = (split(&was.page), split(&now.page));
    if site != site_now {
        out.push(Change::new(Break, "site", &site, &site_now));
    } else if path != path_now {
        out.push(Change::new(Note, "page address", &path, &path_now));
    }
    if !same_address(&was.to, &now.to) {
        out.push(Change::new(Break, "destination", &was.to, &now.to));
    } else if was.to != now.to {
        out.push(Change::new(Note, "token in the address", "", ""));
    }
    if was.method != now.method {
        out.push(Change::new(Break, "method", &was.method, &now.method));
    }
    if plainly(&was.button) != plainly(&now.button) {
        out.push(Change::new(Break, "button", &was.button, &now.button));
    }
    if was.effect != now.effect {
        let weight = if now.effect > was.effect { Break } else { Note };
        let name = |e: Effect| format!("{e:?}").to_lowercase();
        out.push(Change::new(
            weight,
            "side effect",
            &name(was.effect),
            &name(now.effect),
        ));
    }
    compare_sends(&was.sends, &now.sends, &mut out);
    compare_facts(&was.facts, &now.facts, &mut out);
    out
}

/// Addresses are equal when they differ in rotating parameters only.
fn same_address(a: &str, b: &str) -> bool {
    if a == b {
        return true;
    }
    let (Ok(a), Ok(b)) = (Url::parse(a), Url::parse(b)) else {
        return false;
    };
    let query = |u: &Url| -> Vec<(String, String)> {
        u.query_pairs()
            .map(|(k, v)| {
                let v = if is_rotating(&k, &v) {
                    String::new()
                } else {
                    v.into_owned()
                };
                (k.into_owned(), v)
            })
            .collect()
    };
    a[..url::Position::AfterPath] == b[..url::Position::AfterPath] && query(&a) == query(&b)
}

fn compare_sends(was: &[Sent], now: &[Sent], out: &mut Vec<Change>) {
    let show = |s: &Sent| match s.held {
        Some(Held::Secret) => "(secret)".to_owned(),
        Some(Held::Rotating) => "(form token)".to_owned(),
        None if s.says.is_empty() => s.value.clone(),
        None => format!("{} ({})", s.value, s.says),
    };
    let group = |list: &[Sent]| {
        let mut by: IndexMap<String, Vec<Sent>> = IndexMap::new();
        for s in list {
            by.entry(s.name.clone()).or_default().push(s.clone());
        }
        by
    };
    let (was, now) = (group(was), group(now));
    let join = |v: &[Sent]| v.iter().map(show).collect::<Vec<_>>().join(", ");
    for (name, old) in &was {
        let field = format!("sends {name}");
        match now.get(name) {
            None => {
                let empty = is_bot_check(name)
                    || old.iter().all(|s| s.value.is_empty() && s.held.is_none());
                let weight = if empty { Weight::Note } else { Weight::Break };
                out.push(Change::new(weight, field, &join(old), ""));
            }
            Some(new) => {
                let same = old.len() == new.len()
                    && old
                        .iter()
                        .zip(new)
                        .all(|(a, b)| a.value == b.value && a.held == b.held && a.says == b.says);
                let tokens = |v: &[Sent]| v.iter().all(|s| s.held == Some(Held::Rotating));
                if tokens(old) && tokens(new) && old.len() == new.len() {
                    if !same {
                        out.push(Change::new(Weight::Note, format!("token {name}"), "", ""));
                    }
                } else if !same {
                    out.push(Change::new(Weight::Break, field, &join(old), &join(new)));
                }
            }
        }
    }
    for (name, new) in now.iter().filter(|(k, _)| !was.contains_key(*k)) {
        let harmless = new
            .iter()
            .all(|s| s.value.is_empty() && s.held != Some(Held::Secret) || is_bot_check(name));
        let weight = if harmless {
            Weight::Note
        } else {
            Weight::Break
        };
        out.push(Change::new(
            weight,
            format!("also sends {name}"),
            "",
            &join(new),
        ));
    }
}

/// Writes amounts without empty cents and months with three letters.
fn plainly(s: &str) -> String {
    const MONTHS: [&str; 12] = [
        "january",
        "february",
        "march",
        "april",
        "may",
        "june",
        "july",
        "august",
        "september",
        "october",
        "november",
        "december",
    ];
    let s = if has_money(s) {
        s.split(' ')
            .map(|w| {
                w.strip_suffix(".00")
                    .or_else(|| w.strip_suffix(",00"))
                    .unwrap_or(w)
            })
            .collect::<Vec<_>>()
            .join(" ")
    } else {
        s.to_owned()
    };
    if !has_date(&s) {
        return s;
    }
    s.split(' ')
        .map(|w| {
            let month = MONTHS.contains(&w.to_ascii_lowercase().as_str());
            if month { &w[..3] } else { w }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

fn compare_facts(was: &[Fact], now: &[Fact], out: &mut Vec<Change>) {
    // Titles, dates and money keep their own lanes, so a price never pairs with an order number.
    let key = |f: &Fact| (f.kind == FactKind::Title, words(&f.label).join(" "));
    // Where a text was split into label and value depends on the markup, so equality looks at both.
    // and "£142" and "£142.00" say the same.
    let same = |f: &Fact| {
        format!("{} {}", fold(&f.label), plainly(&f.value))
            .trim()
            .to_owned()
    };
    let mut spare: HashMap<String, usize> = HashMap::new();
    for f in now {
        *spare.entry(same(f)).or_default() += 1;
    }
    let mut take = |f: &Fact| {
        spare
            .get_mut(&same(f))
            .filter(|n| **n > 0)
            .map(|n| *n -= 1)
            .is_some()
    };
    let gone: Vec<&Fact> = was.iter().filter(|f| !take(f)).collect();
    let mut left = spare;
    let mut added: IndexMap<(bool, String), Vec<&Fact>> = IndexMap::new();
    for f in now.iter().rev() {
        if let Some(n) = left.get_mut(&same(f)).filter(|n| **n > 0) {
            *n -= 1;
            added.entry(key(f)).or_default().push(f);
        }
    }
    // The same amount or sentence said twice is said once.
    let kept: HashSet<String> = now.iter().map(same).collect();
    let known: HashSet<String> = was.iter().map(same).collect();
    let name = |f: &Fact| match (f.kind, f.label.is_empty()) {
        (FactKind::Title, _) => "title".to_owned(),
        (_, false) => f.label.clone(),
        (FactKind::Money, _) => "amount".to_owned(),
        (FactKind::Term, _) => "condition".to_owned(),
        (FactKind::Party, _) => "party".to_owned(),
        (FactKind::Date, _) => "date".to_owned(),
        (FactKind::Reference, _) => "reference".to_owned(),
        (FactKind::Prose, _) => "sentence".to_owned(),
        _ => "text".to_owned(),
    };
    for f in gone {
        if kept.contains(&same(f)) {
            continue;
        }
        if let Some(new) = added.get_mut(&key(f)).and_then(Vec::pop) {
            let short = |f: &Fact| f.kind == FactKind::Text && words(&f.value).len() < WORDY;
            let weight = if f.kind == FactKind::Prose && new.kind == FactKind::Prose
                || short(f) && short(new)
            {
                Weight::Note
            } else {
                Weight::Break
            };
            out.push(Change::new(weight, name(f), &f.value, &new.value));
            continue;
        }
        let weight = if matches!(f.kind, FactKind::Text | FactKind::Pair | FactKind::Prose) {
            Weight::Note
        } else {
            Weight::Break
        };
        out.push(Change::new(weight, name(f), &f.value, ""));
    }
    for f in added.into_values().flat_map(|v| v.into_iter().rev()) {
        if known.contains(&same(f)) {
            continue;
        }
        // A sentence the rules do not know is reported and does not stop. Stopping at each one refused more
        // ordinary changes than harmful ones: results/study-attacks-second-frozen.json.
        let weight = match f.kind {
            FactKind::Text if words(&f.value).len() < WORDY => Weight::Note,
            FactKind::Title | FactKind::Date | FactKind::Prose => Weight::Note,
            _ => Weight::Break,
        };
        out.push(Change::new(
            weight,
            format!("new: {}", name(f)),
            "",
            &f.value,
        ));
    }
}
