//! Turns form controls and buttons into typed functions.

use crate::extract::{Doc, Node};
use crate::graph::{Effect, Function, Kind, Op, Param, ParamType, Step};
use crate::selector::is_stable;
use crate::text::{fold, has_any, has_phrase, snake, squeeze, words};
use indexmap::IndexMap;
use std::collections::{HashMap, HashSet};

/// The controls and buttons that belong together, usually a form.
#[derive(Debug, Clone)]
pub struct Group {
    pub at: usize,
    pub controls: Vec<usize>,
    /// The button that sends the group.
    pub submit: Option<usize>,
    pub is_form: bool,
}

const PAY: [&str; 14] = [
    "pay",
    "pay now",
    "place order",
    "buy now",
    "purchase",
    "complete order",
    "confirm order",
    "donate",
    "confirm and pay",
    "payer",
    "commander",
    "acheter",
    "faire un don",
    "valider la commande",
];
const SET: [&str; 33] = [
    "save",
    "update",
    "set",
    "apply",
    "change",
    "delete",
    "remove",
    "clear",
    "log out",
    "logout",
    "sign out",
    "cancel",
    "enable",
    "disable",
    "mark",
    "archive",
    "reset",
    "edit",
    "rename",
    "unsubscribe",
    "enregistrer",
    "modifier",
    "supprimer",
    "deconnexion",
    "appliquer",
    "annuler",
    "log in",
    "login",
    "sign in",
    "se connecter",
    "connexion",
    "unfollow",
    "unlike",
];
const CREATE: [&str; 38] = [
    "add",
    "create",
    "send",
    "post",
    "submit",
    "comment",
    "reply",
    "invite",
    "subscribe",
    "sign up",
    "register",
    "book",
    "reserve",
    "order",
    "upload",
    "publish",
    "like",
    "follow",
    "join",
    "rate",
    "vote",
    "share",
    "new",
    "request",
    "generate",
    "start",
    "run",
    "ajouter",
    "envoyer",
    "creer",
    "publier",
    "inscription",
    "reserver",
    "repondre",
    "commenter",
    "voter",
    "partager",
    "continue",
];
const LOOK: [&str; 22] = [
    "export",
    "download",
    "print",
    "copy",
    "show",
    "view",
    "preview",
    "convert",
    "calculate",
    "find",
    "search",
    "filter",
    "refresh",
    "open",
    "check",
    "compare",
    "load",
    "sort",
    "telecharger",
    "imprimer",
    "afficher",
    "rechercher",
];

fn first_hit(text: &[String], list: &[&str]) -> usize {
    (0..text.len())
        .find(|&i| {
            list.iter().any(|p| {
                let n = p.split(' ').count();
                i + n <= text.len() && has_phrase(&text[i..i + n], p)
            })
        })
        .unwrap_or(usize::MAX)
}

/// Side-effect class of a function, from its kind, its form method, its button text and its fields.
///
/// When nothing is known the answer is `mutating`, because asking before a harmless call costs less than
/// not asking before a harmful one.
#[must_use]
pub fn effect(doc: &Doc, kind: Kind, group: &Group) -> Effect {
    let submit = group
        .submit
        .map(|b| words(&doc.name(b)))
        .unwrap_or_default();
    let is_card = |&c: &usize| {
        let n = &doc.nodes[c];
        let name = words(&format!("{} {}", n.attr("name"), n.attr("id")));
        n.attr("autocomplete")
            .split_whitespace()
            .any(|t| t.starts_with("cc-"))
            || has_any(
                &name,
                &[
                    "card number",
                    "cardnumber",
                    "cvc",
                    "cvv",
                    "iban",
                    "ccnumber",
                ],
            )
    };
    if group.controls.iter().any(is_card) || has_any(&submit, &PAY) {
        return Effect::Payment;
    }
    match kind {
        Kind::Search | Kind::Filter | Kind::Paginate | Kind::Navigate => return Effect::Read,
        Kind::Login => return Effect::Idempotent,
        Kind::Signup | Kind::AddToCart => return Effect::Mutating,
        _ => {}
    }
    let node = &doc.nodes[group.at];
    // A link styled as a button only goes somewhere.
    if node.is("a") {
        return Effect::Read;
    }
    let method = fold(node.attr("method").trim());
    // The verb closest to the start of the label decides: "Delete post" deletes, "Post reply" posts.
    let (set, create, look) = (
        first_hit(&submit, &SET),
        first_hit(&submit, &CREATE),
        first_hit(&submit, &LOOK),
    );
    let first = set.min(create).min(look);
    if method == "get" {
        let destroys = has_any(&submit, &["delete", "remove", "unsubscribe", "supprimer"]);
        return if destroys {
            Effect::Idempotent
        } else {
            Effect::Read
        };
    }
    if first == usize::MAX {
        // A form without a method and without a verb sends a GET request, unless its fields say that a
        // script takes over.
        let writes = group.controls.iter().any(|&c| {
            let n = &doc.nodes[c];
            n.is("textarea") || matches!(n.attr("type"), "email" | "password" | "file")
        });
        let reads = group.is_form && method.is_empty() && !group.controls.is_empty() && !writes;
        return if reads {
            Effect::Read
        } else {
            Effect::Mutating
        };
    }
    if first == set {
        Effect::Idempotent
    } else if first == look && method != "post" {
        Effect::Read
    } else {
        Effect::Mutating
    }
}

/// Parameters and steps for a set of controls, in page order.
#[must_use]
pub fn compile(doc: &Doc, kind: Kind, group: &Group) -> (IndexMap<String, Param>, Vec<Step>) {
    let mut params: IndexMap<String, Param> = IndexMap::new();
    let mut steps = Vec::new();
    let mut done: HashSet<&str> = HashSet::new();
    let mut mates: HashMap<(&str, &str), Vec<usize>> = HashMap::new();
    for &c in &group.controls {
        let (name, ty) = (doc.nodes[c].attr("name"), doc.nodes[c].attr("type"));
        if !name.is_empty() && matches!(ty, "radio" | "checkbox") {
            mates.entry((name, ty)).or_default().push(c);
        }
    }
    let query = (kind == Kind::Search)
        .then(|| query_control(doc, group))
        .flatten();
    for &c in &group.controls {
        let n = &doc.nodes[c];
        let ty = n.attr("type");
        let name = n.attr("name");
        let mates: &[usize] = mates.get(&(name, ty)).map_or(&[], Vec::as_slice);
        let grouped = ty == "radio" || (ty == "checkbox" && mates.len() > 1);
        if grouped && done.contains(name) {
            continue;
        }
        let mut param = if grouped {
            done.insert(name);
            choice(doc, mates, ty == "checkbox")
        } else {
            single(doc, n)
        };
        let label = if grouped {
            group_label(doc, c)
        } else {
            doc.given_name(c)
        };
        if label.ends_with('*') {
            param.required = true;
        }
        let label = label.trim_end_matches(['*', ':', ' ']).to_owned();
        let key = if query == Some(c) {
            param.required = true;
            "query".to_owned()
        } else {
            param_name(n, &label)
        };
        let key = unique(&key, |k| params.contains_key(k));
        // Nobody can sign in with half of the fields, marked as required or not.
        param.required |= kind == Kind::Login && param.ty == ParamType::String;
        if !label.is_empty() {
            param.label = Some(label);
        }
        let op = match (n.tag.as_str(), ty) {
            _ if grouped => Op::Choose,
            ("select", _) => Op::Select,
            (_, "checkbox") => Op::Check,
            _ => Op::Fill,
        };
        let mut step =
            Step::new(op, &doc.selector(if grouped { group.at } else { c })).with_param(&key);
        if grouped {
            step.name = Some(name.to_owned());
        }
        steps.push(step);
        params.insert(key, param);
    }
    if group.is_form {
        steps.push(Step::new(Op::Submit, &doc.selector(group.at)));
    } else if let Some(b) = group.submit {
        steps.push(Step::new(Op::Click, &doc.selector(b)));
    } else if let Some(&c) = query.as_ref().or(group.controls.last())
        && kind != Kind::Filter
    {
        steps.push(Step::new(Op::PressEnter, &doc.selector(c)));
    }
    (params, steps)
}

/// The control that takes the search words.
#[must_use]
pub fn query_control(doc: &Doc, group: &Group) -> Option<usize> {
    let texts = || {
        group
            .controls
            .iter()
            .copied()
            .filter(|&c| is_text_input(&doc.nodes[c]))
    };
    texts()
        .find(|&c| doc.nodes[c].attr("type") == "search")
        .or_else(|| texts().find(|&c| names_a_search(&doc.nodes[c])))
        .or_else(|| texts().next())
}

/// True when the field name says "search".
#[must_use]
pub fn names_a_search(n: &Node) -> bool {
    let name = words(&format!("{} {}", n.attr("name"), n.attr("id")));
    n.attr("name") == "s"
        || has_any(
            &name,
            &[
                "q",
                "query",
                "search",
                "recherche",
                "keyword",
                "keywords",
                "searchterm",
            ],
        )
}

/// Single-line text fields.
#[must_use]
pub fn is_text_input(n: &Node) -> bool {
    n.is("input") && matches!(n.attr("type"), "" | "text" | "search")
}

fn param_name(n: &Node, label: &str) -> String {
    let own = Some(n.attr("name"))
        .filter(|v| is_stable(v))
        .and_then(|v| snake(v, 4));
    own.filter(|v| v.len() > 2)
        .or_else(|| snake(label, 3))
        .or_else(|| {
            Some(n.attr("id"))
                .filter(|v| is_stable(v))
                .and_then(|v| snake(v, 4))
        })
        .unwrap_or_else(|| {
            if n.attr("type").is_empty() {
                "value".into()
            } else {
                snake(n.attr("type"), 2).unwrap_or_default()
            }
        })
}

/// Adds `_2`, `_3` and so on until the name is free.
#[must_use]
pub fn unique(name: &str, taken: impl Fn(&str) -> bool) -> String {
    if !taken(name) {
        return name.to_owned();
    }
    // Doubles the number until a free one turns up, then closes in on the first free one. A page can
    // repeat a name a hundred thousand times.
    let is_taken = |n: usize| taken(&format!("{name}_{n}"));
    let (mut used, mut free) = (1, 2);
    while is_taken(free) {
        used = free;
        free *= 2;
    }
    while free - used > 1 {
        let middle = used + (free - used) / 2;
        if is_taken(middle) {
            used = middle;
        } else {
            free = middle;
        }
    }
    format!("{name}_{free}")
}

fn single(doc: &Doc, n: &Node) -> Param {
    let mut p = Param::new(ParamType::String);
    p.required = n.has("required") || n.attr("aria-required") == "true";
    if n.is("select") {
        return select(doc, n, p);
    }
    let value = n.value.as_deref().unwrap_or_default().trim();
    match n.attr("type") {
        "number" | "range" => {
            p.ty = ParamType::Number;
            p.min = n.attr("min").parse().ok().filter(|v: &f64| v.is_finite());
            p.max = n.attr("max").parse().ok().filter(|v: &f64| v.is_finite());
        }
        "checkbox" => {
            p.ty = ParamType::Bool;
            if n.has("checked") {
                p.default = Some("true".into());
            }
            return p;
        }
        format @ ("email" | "url" | "tel" | "date" | "month" | "week" | "time"
        | "datetime-local" | "color" | "password" | "file") => p.format = Some(format.to_owned()),
        _ => {}
    }
    if !value.is_empty() && !matches!(n.attr("type"), "password" | "file") {
        p.default = Some(squeeze(value));
    }
    p
}

fn select(doc: &Doc, n: &Node, mut p: Param) -> Param {
    p.ty = ParamType::Enum;
    p.multiple = n.has("multiple");
    let mut labels = Vec::new();
    let mut seen = HashSet::new();
    for o in doc
        .under(n.id)
        .filter(|o| o.is("option") && !o.has("disabled"))
    {
        let shown = squeeze(&option_text(doc, o));
        let value = if o.has("value") {
            o.attr("value").trim().to_owned()
        } else {
            shown.clone()
        };
        // An empty value is the "choose one" line.
        if value.is_empty() || !seen.insert(value.clone()) {
            continue;
        }
        if o.has("selected") {
            p.default = Some(value.clone());
        }
        p.options.push(value);
        labels.push(shown);
    }
    p.labels = useful_labels(&p.options, labels);
    p
}

fn option_text(doc: &Doc, o: &Node) -> String {
    let text: String = doc
        .html
        .tree
        .get(o.dom)
        .map(|n| {
            n.descendants()
                .filter_map(|d| d.value().as_text().map(|t| t.to_string()))
                .collect()
        })
        .unwrap_or_default();
    text
}

fn choice(doc: &Doc, mates: &[usize], multiple: bool) -> Param {
    let mut p = Param::new(ParamType::Enum);
    p.multiple = multiple;
    let mut labels = Vec::new();
    let mut seen = HashSet::new();
    for &m in mates {
        let n = &doc.nodes[m];
        p.required |= n.has("required");
        let value = if n.has("value") {
            n.attr("value").to_owned()
        } else {
            "on".to_owned()
        };
        if !seen.insert(value.clone()) {
            continue;
        }
        if n.has("checked") {
            p.default = Some(value.clone());
        }
        p.options.push(value);
        labels.push(doc.given_name(m));
    }
    p.labels = useful_labels(&p.options, labels);
    p
}

/// Labels are kept only when at least one tells more than its value.
fn useful_labels(values: &[String], labels: Vec<String>) -> Vec<String> {
    let same = |v: &String, l: &String| {
        let (v, l) = (words(v), words(l));
        l.is_empty() || v == l || v.iter().all(|w| w.len() > 2 && l.contains(w))
    };
    if values.iter().zip(&labels).all(|(v, l)| same(v, l)) {
        Vec::new()
    } else {
        labels
    }
}

/// Label of a radio or checkbox group: the legend of its fieldset or the name of its group.
fn group_label(doc: &Doc, c: usize) -> String {
    doc.above(c)
        .take(6)
        .find(|a| a.is("fieldset") || matches!(a.attr("role"), "radiogroup" | "group"))
        .map(|a| {
            let given = doc.given_name(a.id);
            if given.is_empty() {
                doc.heading(a.id)
            } else {
                given
            }
        })
        .unwrap_or_default()
}

/// Words that say nothing about what a form does.
const VAGUE: [&str; 22] = [
    "submit",
    "send",
    "ok",
    "go",
    "save",
    "apply",
    "continue",
    "next",
    "confirm",
    "update",
    "post",
    "yes",
    "envoyer",
    "valider",
    "enregistrer",
    "done",
    "finish",
    "create",
    "add",
    "the",
    "my",
    "form",
];

/// A function name for a form or button that has no fixed name.
#[must_use]
pub fn action_name(doc: &Doc, group: &Group) -> String {
    let node = &doc.nodes[group.at];
    let submit = group.submit.map(|b| doc.name(b)).unwrap_or_default();
    let clean = |s: &str| {
        let kept: Vec<String> = words(s)
            .into_iter()
            .filter(|w| !w.chars().any(|c| c.is_ascii_digit()))
            .collect();
        let telling = kept.iter().any(|w| !VAGUE.contains(&w.as_str()));
        telling.then(|| snake(&kept.join(" "), 4)).flatten()
    };
    let action = node
        .attr("action")
        .split(['?', '#'])
        .next()
        .unwrap_or_default();
    let last = action
        .rsplit('/')
        .find(|s| !s.is_empty())
        .unwrap_or_default();
    let stable = |s: &str| if is_stable(s) { clean(s) } else { None };
    clean(&submit)
        .or_else(|| {
            group
                .is_form
                .then(|| clean(&doc.given_name(group.at)))
                .flatten()
        })
        .or_else(|| {
            group
                .is_form
                .then(|| clean(&doc.heading(group.at)))
                .flatten()
        })
        .or_else(|| stable(node.attr("id")))
        .or_else(|| stable(node.attr("name")))
        .or_else(|| stable(node.attr("data-testid")))
        .or_else(|| stable(last))
        .or_else(|| snake(&submit, 4))
        .unwrap_or_else(|| "submit_form".to_owned())
}

/// Builds the function of a control group.
#[must_use]
pub fn function(doc: &Doc, kind: Kind, group: &Group) -> Function {
    let (params, steps) = compile(doc, kind, group);
    let name = match kind {
        Kind::FormGeneric | Kind::Action => action_name(doc, group),
        _ => kind.as_str().to_owned(),
    };
    Function {
        name,
        node: String::new(),
        effect: effect(doc, kind, group),
        params,
        steps,
    }
}
