//! JSON shapes of the budgeted view. Key order is fixed, so equal input gives equal bytes.

use crate::graph::{Effect, Function, Intent, IntentGraph, Kind, Param};
use crate::text::{snake, words};
use indexmap::IndexSet;
use serde_json::{Map, Value, json};

/// Choices shown per parameter before the rest moves behind an `expand` pointer.
pub const SHOWN_VALUES: usize = 12;

/// Compact JSON. Serialising a [`Value`] cannot fail.
#[must_use]
pub fn compact(v: &Value) -> String {
    v.to_string()
}

/// The marker that stands for items left out.
#[must_use]
pub fn more(count: usize, id: &str, from: usize) -> Value {
    let expand = if from == 0 {
        id.to_owned()
    } else {
        format!("{id}@{from}")
    };
    json!({ "more": count, "expand": expand })
}

fn to_value<T: serde::Serialize>(v: &T) -> Value {
    serde_json::to_value(v).unwrap_or(Value::Null)
}

/// One parameter. Labels that only repeat the name are dropped, long choices are cut.
#[must_use]
pub fn param(function: &str, name: &str, p: &Param) -> Value {
    let mut p = p.clone();
    let repeats = |label: &String| {
        let label = words(label);
        name == "query" || words(name).iter().all(|w| label.contains(w))
    };
    if p.label.as_ref().is_some_and(repeats) {
        p.label = None;
    }
    let total = p.options.len();
    p.options.truncate(SHOWN_VALUES);
    p.labels.truncate(SHOWN_VALUES);
    let mut v = to_value(&p);
    if total > SHOWN_VALUES
        && let Value::Object(m) = &mut v
    {
        m.insert("more".into(), json!(total - SHOWN_VALUES));
        m.insert(
            "expand".into(),
            json!(format!("{function}.{name}@{SHOWN_VALUES}")),
        );
    }
    v
}

/// The function with its parameters `from..to` and the steps that use them. Steps without a parameter,
/// such as the final submit, come with the last page.
#[must_use]
pub fn function(f: &Function, from: usize, to: usize) -> Value {
    let mut m = Map::new();
    m.insert("fn".into(), json!(f.name));
    if f.effect != Effect::Read {
        m.insert("effect".into(), to_value(&f.effect));
    }
    let shown: IndexSet<&String> = f.params.keys().skip(from).take(to - from).collect();
    let params: Map<String, Value> = shown
        .iter()
        .map(|k| ((*k).clone(), param(&f.name, k, &f.params[*k])))
        .collect();
    if !params.is_empty() {
        m.insert("params".into(), Value::Object(params));
    }
    let last = to >= f.params.len();
    let steps: Vec<Value> = f
        .steps
        .iter()
        .filter(|s| s.param.as_ref().map_or(last, |p| shown.contains(p)))
        .map(to_value)
        .collect();
    m.insert("do".into(), Value::Array(steps));
    if !last {
        m.insert("more".into(), json!(f.params.len() - to));
        m.insert("expand".into(), json!(format!("{}@{to}", f.name)));
    }
    Value::Object(m)
}

/// `name(param: type, optional?: type)`.
#[must_use]
pub fn signature(f: &Function) -> String {
    let params: Vec<String> = f
        .params
        .iter()
        .map(|(k, p)| {
            let ty = to_value(&p.ty);
            format!(
                "{k}{}: {}",
                if p.required { "" } else { "?" },
                ty.as_str().unwrap_or("string")
            )
        })
        .collect();
    format!("{}({})", f.name, params.join(", "))
}

/// A one-line stand-in for a function. The name before the bracket is the id to expand.
#[must_use]
pub fn function_stub(f: &Function) -> Value {
    let mut sig = signature(f);
    if sig.len() > 120 {
        sig = format!("{}(… {} parameters)", f.name, f.params.len());
    }
    json!({ "sig": sig })
}

/// True when the functions of a region say everything there is to say about it, as for a form. Such a
/// region is not listed as a node of its own.
#[must_use]
pub fn is_told_by_functions(i: &Intent) -> bool {
    !i.functions.is_empty() && i.info.is_empty() && i.items.is_empty()
}

/// True when the function is listed with the other functions. A menu's function is not: the menu names
/// it, its only parameter is the text of a link, and [`crate::budget::expand`] has the steps.
#[must_use]
pub fn is_listed(owner: &Intent) -> bool {
    owner.kind != Kind::Navigate
}

/// A node without its facts. `expand` says that facts exist.
#[must_use]
pub fn node_head(i: &Intent) -> Map<String, Value> {
    let mut m = Map::new();
    m.insert("id".into(), json!(i.id));
    m.insert("kind".into(), json!(i.kind.as_str()));
    let repeats = |f: &String| snake(&i.name, 4).is_some_and(|n| n == *f);
    if !i.name.is_empty() && !i.functions.iter().any(repeats) {
        m.insert("name".into(), json!(i.name));
    }
    match i.functions.as_slice() {
        [] => {}
        [one] => {
            m.insert("fn".into(), json!(one));
        }
        many => {
            m.insert("fn".into(), json!(many));
        }
    }
    m
}

/// A node with optional facts and its items `from..to`.
#[must_use]
pub fn node(i: &Intent, facts: bool, from: usize, to: usize) -> Value {
    let mut m = node_head(i);
    if facts {
        for (k, v) in &i.info {
            m.insert(k.clone(), v.clone());
        }
    } else if !i.info.is_empty() && from == 0 {
        m.insert("expand".into(), json!(i.id));
    }
    if !i.items.is_empty() && (facts || i.info.is_empty()) {
        let mut items: Vec<Value> = i.items[from..to].to_vec();
        if to < i.items.len() {
            items.push(more(i.items.len() - to, &i.id, to));
        }
        m.insert("items".into(), Value::Array(items));
    }
    Value::Object(m)
}

/// The page facts at the top of a view.
#[must_use]
pub fn head(g: &IntentGraph) -> Map<String, Value> {
    let mut m = Map::new();
    if !g.url.is_empty() {
        m.insert("url".into(), json!(g.url));
    }
    m.insert("title".into(), json!(g.title));
    if !g.lang.is_empty() {
        m.insert("lang".into(), json!(g.lang));
    }
    m
}
