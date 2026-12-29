//! Change sets between two graphs of the same page.
//!
//! Nodes are matched by their stable selector. A node whose selector moved, because something was
//! inserted before it, is matched by kind and name instead. Items are matched by title, name or first
//! cell. A change of order alone is not reported.

use crate::graph::{Intent, IntentGraph, Kind};
use serde_json::{Map, Value, json};
use std::collections::{BTreeMap, HashMap, HashSet};

type Fields = Map<String, Value>;

/// A list of changes that turns `prev` into `next`.
#[must_use]
pub fn diff(prev: &IntentGraph, next: &IntentGraph) -> Vec<Value> {
    let mut out = Vec::new();
    if prev.title != next.title {
        out.push(json!({ "op": "changed", "node": "page", "field": "title", "from": prev.title, "to": next.title }));
    }
    let pairs = pair(&prev.intents, &next.intents);
    let matched: HashSet<usize> = pairs.values().copied().collect();
    for (n, new) in next.intents.iter().enumerate() {
        let Some(old) = pairs.get(&n).map(|&p| &prev.intents[p]) else {
            let mut change = Map::from_iter([
                ("op".to_owned(), json!("added")),
                ("node".to_owned(), json!(new.id)),
                ("kind".to_owned(), json!(new.kind.as_str())),
            ]);
            change.extend(facts(new));
            out.push(Value::Object(change));
            continue;
        };
        let label = if new.name.is_empty() {
            new.kind.as_str()
        } else {
            &new.name
        };
        for (field, from, to) in fields(&facts(old), &facts(new)) {
            // The item changes below say the same thing in more detail.
            if matches!(field.as_str(), "count" | "rows") && !new.items.is_empty() {
                continue;
            }
            out.push(change(&new.id, label, None, &field, from, to));
        }
        let (before, after) = (items(old), items(new));
        for (key, value) in &after {
            match before.get(key) {
                None => out.push(json!({ "op": "added", "node": new.id, "name": label, "item": key, "value": value })),
                Some(was) if was != value => {
                    for (field, from, to) in fields(was, value) {
                        out.push(change(&new.id, label, Some(key), &field, from, to));
                    }
                }
                Some(_) => {}
            }
        }
        for key in before.keys().filter(|k| !after.contains_key(*k)) {
            out.push(json!({ "op": "removed", "node": new.id, "name": label, "item": key }));
        }
    }
    for (n, old) in prev.intents.iter().enumerate() {
        if !matched.contains(&n) {
            let label = if old.name.is_empty() {
                old.kind.as_str()
            } else {
                &old.name
            };
            out.push(json!({ "op": "removed", "node": old.id, "kind": old.kind.as_str(), "name": label }));
        }
    }
    let shape = |g: &IntentGraph| -> BTreeMap<String, Value> {
        g.functions
            .iter()
            .map(|f| {
                (
                    f.name.clone(),
                    json!({ "params": f.params, "do": f.steps, "effect": f.effect }),
                )
            })
            .collect()
    };
    let (before, after) = (shape(prev), shape(next));
    for (name, now) in &after {
        match before.get(name) {
            None => out.push(json!({ "op": "added", "fn": name })),
            Some(was) if stable_part(was) != stable_part(now) => {
                out.push(json!({ "op": "changed", "fn": name }))
            }
            Some(_) => {}
        }
    }
    for name in before.keys().filter(|k| !after.contains_key(*k)) {
        out.push(json!({ "op": "removed", "fn": name }));
    }
    out
}

/// A function without its node references, which are only positions.
fn stable_part(f: &Value) -> Value {
    let mut f = f.clone();
    if let Some(params) = f.get_mut("params").and_then(Value::as_object_mut) {
        for p in params.values_mut().filter_map(Value::as_object_mut) {
            p.remove("of");
        }
    }
    f
}

fn change(
    node: &str,
    name: &str,
    item: Option<&String>,
    field: &str,
    from: Value,
    to: Value,
) -> Value {
    let mut m = Map::from_iter([
        ("op".to_owned(), json!("changed")),
        ("node".to_owned(), json!(node)),
        ("name".to_owned(), json!(name)),
    ]);
    if let Some(item) = item {
        m.insert("item".into(), json!(item));
    }
    m.insert("field".into(), json!(field));
    m.insert("from".into(), from);
    m.insert("to".into(), to);
    Value::Object(m)
}

fn facts(i: &Intent) -> Fields {
    let mut m = Map::new();
    if !i.name.is_empty() {
        m.insert("name".into(), json!(i.name));
    }
    m.extend(i.info.clone());
    m
}

/// Fields that differ, with `null` for a missing side.
fn fields(old: &Fields, new: &Fields) -> Vec<(String, Value, Value)> {
    let get = |m: &Fields, k: &String| m.get(k).cloned().unwrap_or(Value::Null);
    old.keys()
        .chain(new.keys().filter(|k| !old.contains_key(*k)))
        .filter(|k| old.get(*k) != new.get(*k))
        .map(|k| (k.clone(), get(old, k), get(new, k)))
        .collect()
}

/// Items by key, in key order. Repeated keys get a number.
fn items(i: &Intent) -> BTreeMap<String, Fields> {
    let columns: Vec<String> = i
        .info
        .get("columns")
        .and_then(Value::as_object)
        .map(|m| m.keys().cloned().collect())
        .unwrap_or_default();
    let mut out = BTreeMap::new();
    for item in &i.items {
        let fields: Fields = match item {
            Value::Object(m) => m.clone(),
            Value::Array(cells) => cells
                .iter()
                .enumerate()
                .map(|(n, v)| {
                    (
                        columns
                            .get(n)
                            .cloned()
                            .unwrap_or_else(|| format!("column {}", n + 1)),
                        v.clone(),
                    )
                })
                .collect(),
            other => Map::from_iter([("value".to_owned(), other.clone())]),
        };
        let key = ["title", "name"]
            .iter()
            .find_map(|k| fields.get(*k))
            .or_else(|| fields.values().next())
            .and_then(Value::as_str)
            .unwrap_or_default();
        let key = crate::schema::unique(key, |k| out.contains_key(k));
        out.insert(key, fields);
    }
    out
}

/// Maps positions in `next` to positions in `prev`.
fn pair(prev: &[Intent], next: &[Intent]) -> HashMap<usize, usize> {
    // Two nodes match when they give the same key. `None` matches nothing.
    type Key = fn(&Intent) -> Option<(Kind, String)>;
    let rules: [Key; 3] = [
        |i| Some((i.kind, i.at.clone())),
        |i| (!i.name.is_empty()).then(|| (i.kind, i.name.clone())),
        |i| (!i.functions.is_empty()).then(|| (i.kind, i.functions.join(" "))),
    ];
    let mut pairs = HashMap::new();
    let mut used = HashSet::new();
    for key in rules {
        // Positions still free, last one first, so that `pop` gives the earliest.
        let mut free: HashMap<(Kind, String), Vec<usize>> = HashMap::new();
        for p in (0..prev.len()).rev().filter(|p| !used.contains(p)) {
            if let Some(k) = key(&prev[p]) {
                free.entry(k).or_default().push(p);
            }
        }
        for (n, new) in next.iter().enumerate() {
            if pairs.contains_key(&n) {
                continue;
            }
            if let Some(p) = key(new).and_then(|k| free.get_mut(&k)?.pop()) {
                pairs.insert(n, p);
                used.insert(p);
            }
        }
    }
    pairs
}
