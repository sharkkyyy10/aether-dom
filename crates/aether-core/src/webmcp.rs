//! Turns the compiled functions of a page into `WebMCP` declarative annotations.
//!
//! `WebMCP` lets a form describe itself to agents: `toolname`, `tooldescription` and `toolautosubmit` on the
//! form, `toolparamdescription` on its controls. The browser takes the parameter names from the `name` of
//! each control, so contracts use those names too. Attributes the author already wrote are never changed.

use crate::contract::{Input, Property, Tool};
use crate::extract::{Doc, Node, is_control};
use crate::graph::{Effect, Function, Intent, Kind, Op, Step};
use crate::intents::graph;
use crate::prescan::{SpanKind, scan};
use crate::text::{clip, squeeze};
use scraper::Selector;
use std::collections::BTreeSet;

/// The attributes this module writes, with the elements they belong on.
pub const FORM_ATTRIBUTES: [&str; 3] = ["toolname", "tooldescription", "toolautosubmit"];
pub const CONTROL_ATTRIBUTE: &str = "toolparamdescription";

/// Carries the source position of a tag through the parser.
const POSITION: &str = "data-aether-pos";
const DESCRIPTION_CHARS: usize = 200;

#[derive(Clone, Debug)]
enum Value {
    /// The final name of the tool, known once all pages are compiled.
    Name,
    Text(String),
    Flag,
}

/// An attribute to insert at a byte position of the source.
#[derive(Clone, Debug)]
struct Mark {
    at: usize,
    attribute: &'static str,
    value: Value,
}

/// A tool found on one page.
#[derive(Clone, Debug)]
pub struct Candidate {
    pub name: String,
    pub tool: Tool,
    /// True when the tool is a form and can be annotated.
    pub is_form: bool,
    marks: Vec<Mark>,
}

/// Compiles a page into tools. Menus and pagers are left out: they move between pages, and their entries
/// change with the content.
#[must_use]
pub fn candidates(html: &str) -> Vec<Candidate> {
    let doc = Doc::parse(&with_positions(html));
    let g = graph(&doc, "");
    let mut names = BTreeSet::new();
    let mut out = Vec::new();
    for f in &g.functions {
        let Some(intent) = g.intents.iter().find(|i| i.id == f.node) else {
            continue;
        };
        if matches!(intent.kind, Kind::Navigate | Kind::Paginate) {
            continue;
        }
        let form = f
            .steps
            .iter()
            .find(|s| s.op == Op::Submit)
            .and_then(|s| find(&doc, s.selector()));
        let candidate = match form {
            Some(form) => from_form(&doc, form, f, intent),
            None => from_page(f, intent),
        };
        // An author can give two forms the same name. The browser refuses the second one.
        if names.insert(candidate.name.clone()) {
            out.push(candidate);
        }
    }
    out
}

/// Writes the annotations of a page into its source. `names` holds the final name of each candidate.
/// Every other byte stays as it is.
#[must_use]
pub fn annotate(html: &str, candidates: &[Candidate], names: &[String]) -> String {
    let mut marks: Vec<(usize, String)> = Vec::new();
    for (c, name) in candidates.iter().zip(names) {
        for m in &c.marks {
            let text = match &m.value {
                Value::Name => format!(" {}=\"{}\"", m.attribute, escape(name)),
                Value::Text(t) => format!(" {}=\"{}\"", m.attribute, escape(t)),
                Value::Flag => format!(" {}", m.attribute),
            };
            marks.push((m.at, text));
        }
    }
    // Stable, so the attributes of one tag keep their order.
    marks.sort_by_key(|m| m.0);
    let mut out =
        String::with_capacity(html.len() + marks.iter().map(|m| m.1.len()).sum::<usize>());
    let mut from = 0;
    for (at, text) in marks {
        out.push_str(html.get(from..at).unwrap_or_default());
        out.push_str(&text);
        from = at;
    }
    out.push_str(html.get(from..).unwrap_or_default());
    out
}

fn escape(s: &str) -> String {
    s.replace('&', "&amp;").replace('"', "&quot;")
}

/// Adds the position just after its name to every opening tag.
fn with_positions(html: &str) -> String {
    let mut out = String::with_capacity(html.len() * 2);
    let mut from = 0;
    for s in scan(html).iter().filter(|s| s.kind == SpanKind::Open) {
        let tag = html.get(s.range()).unwrap_or_default();
        let name = tag
            .find(|c: char| c.is_ascii_whitespace() || c == '/' || c == '>')
            .unwrap_or(tag.len());
        let at = s.start as usize + name;
        out.push_str(html.get(from..at).unwrap_or_default());
        out.push_str(&format!(" {POSITION}={at} "));
        from = at;
    }
    out.push_str(html.get(from..).unwrap_or_default());
    out
}

/// The node a selector points at.
fn find<'a>(doc: &'a Doc, css: &str) -> Option<&'a Node> {
    let selector = Selector::parse(css).ok()?;
    let id = doc.html.select(&selector).next()?.id();
    doc.nodes.iter().find(|n| n.dom == id)
}

fn position(n: &Node) -> Option<usize> {
    n.attr(POSITION).parse().ok()
}

fn mark(marks: &mut Vec<Mark>, n: &Node, attribute: &'static str, value: Value) {
    if let Some(at) = position(n).filter(|_| !n.has(attribute)) {
        marks.push(Mark {
            at,
            attribute,
            value,
        });
    }
}

fn from_form(doc: &Doc, form: &Node, f: &Function, intent: &Intent) -> Candidate {
    let mut marks = Vec::new();
    let described = squeeze(form.attr("tooldescription"));
    let description = if described.is_empty() {
        describe(f, intent)
    } else {
        described
    };
    let own_name = form.attr("toolname").trim();
    mark(&mut marks, form, "toolname", Value::Name);
    mark(
        &mut marks,
        form,
        "tooldescription",
        Value::Text(description.clone()),
    );
    // Sending without a look by the visitor is only for forms that change nothing, and not for forms whose
    // author already decided.
    if f.effect == Effect::Read && own_name.is_empty() {
        mark(&mut marks, form, "toolautosubmit", Value::Flag);
    }
    let mut input = Input::default();
    for step in &f.steps {
        let Some(param) = step.param.as_ref().and_then(|p| f.params.get(p)) else {
            continue;
        };
        // Without a name the browser leaves the control out. Files can only be chosen by a person.
        let Some(control) = control(doc, form, step)
            .filter(|c| !c.attr("name").is_empty() && c.attr("type") != "file")
        else {
            continue;
        };
        let name = control.attr("name").to_owned();
        let mut property = Property::from_param(param);
        let written = squeeze(control.attr(CONTROL_ATTRIBUTE));
        let text = if written.is_empty() {
            param.label.clone().unwrap_or_else(|| readable(&name))
        } else {
            written
        };
        let text = clip(&text, DESCRIPTION_CHARS);
        mark(
            &mut marks,
            control,
            CONTROL_ATTRIBUTE,
            Value::Text(text.clone()),
        );
        property.description = Some(text);
        if param.required {
            input.required.insert(name.clone());
        }
        input.properties.insert(name, property);
    }
    Candidate {
        name: if own_name.is_empty() {
            f.name.clone()
        } else {
            own_name.to_owned()
        },
        tool: Tool {
            description,
            effect: f.effect,
            input_schema: input,
            pages: BTreeSet::new(),
        },
        is_form: true,
        marks,
    }
}

/// The control a step fills, or the first button of a radio or checkbox group.
fn control<'a>(doc: &'a Doc, form: &Node, step: &Step) -> Option<&'a Node> {
    let Some(name) = &step.name else {
        return find(doc, step.selector());
    };
    let id = form.attr("id");
    doc.nodes.iter().find(|n| {
        is_control(n)
            && n.attr("name") == name
            && (doc.within(n.id, form.id) || (!id.is_empty() && n.attr("form") == id))
    })
}

/// Buttons and lists outside forms are part of the contract, but `WebMCP` has no attributes for them.
fn from_page(f: &Function, intent: &Intent) -> Candidate {
    let mut input = Input::default();
    for (name, p) in &f.params {
        let mut property = Property::from_param(p);
        property.description = Some(p.label.clone().unwrap_or_else(|| readable(name)));
        if p.required {
            input.required.insert(name.clone());
        }
        input.properties.insert(name.clone(), property);
    }
    Candidate {
        name: f.name.clone(),
        tool: Tool {
            description: describe(f, intent),
            effect: f.effect,
            input_schema: input,
            pages: BTreeSet::new(),
        },
        is_form: false,
        marks: Vec::new(),
    }
}

/// `unit_price` as `Unit price`.
fn readable(name: &str) -> String {
    let text = crate::text::words(name).join(" ");
    let mut chars = text.chars();
    chars
        .next()
        .map(|c| c.to_uppercase().chain(chars).collect())
        .unwrap_or_default()
}

fn describe(f: &Function, intent: &Intent) -> String {
    let what = match intent.kind {
        Kind::Search => "Search",
        Kind::Login => "Sign in",
        Kind::Signup => "Create an account",
        Kind::Filter => "Narrow down the list",
        Kind::AddToCart => "Add to the cart",
        _ => "",
    };
    let name = squeeze(&intent.name);
    let same = crate::text::fold(&name) == crate::text::fold(what);
    let text = if what.is_empty() {
        // A name such as "Yes" says less than the function name made from the form.
        if name.chars().count() > 3 {
            name
        } else {
            readable(&f.name)
        }
    } else if name.is_empty() || same {
        what.to_owned()
    } else {
        format!("{what}: {name}")
    };
    let text = text.trim_end_matches(['.', ':', ' ']);
    let effect = match f.effect {
        Effect::Read => " Changes nothing.",
        Effect::Payment => " Spends money.",
        Effect::Idempotent | Effect::Mutating => "",
    };
    let text = clip(text, DESCRIPTION_CHARS - effect.chars().count() - 1);
    let stop = if text.ends_with(['?', '!', '…']) {
        ""
    } else {
        "."
    };
    format!("{text}{stop}{effect}")
}
