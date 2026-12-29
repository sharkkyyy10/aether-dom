//! Fits a graph into a token budget.
//!
//! The budget is a hard limit: at 50 tokens or more, the output is never larger. What does not fit is
//! never dropped silently. A `{"more": n, "expand": id}` marker takes its place, and following every
//! marker with [`expand`] recovers the complete graph.
//!
//! | Level | Adds |
//! |---|---|
//! | 0 | functions, and menus by name |
//! | 1 | facts about text, tables, lists and live regions |
//! | 2 | the first five items of each region |
//! | 3 | everything |

use crate::estimate_tokens;
use crate::graph::{Function, Intent, IntentGraph, Kind};
use crate::serialize::{
    compact, function, function_stub, head, is_listed, is_told_by_functions, more, node, node_head,
};
use crate::text::clip;
use serde_json::{Map, Value, json};

/// Smallest budget for which the limit is guaranteed.
pub const MIN_BUDGET: usize = 50;
/// Highest level of detail.
pub const MAX_LEVEL: u8 = 3;
/// Items per region at level 2.
const SAMPLE: usize = 5;

fn size(v: &Value) -> usize {
    compact(v).len()
}

/// Functions and nodes in the order they are shown: the most useful kinds first, then page order.
fn ordered(g: &IntentGraph) -> (Vec<&Function>, Vec<&Intent>) {
    let mut nodes: Vec<&Intent> = g.intents.iter().collect();
    nodes.sort_by_key(|i| i.kind);
    let functions = nodes
        .iter()
        .filter(|i| is_listed(i))
        .flat_map(|i| g.functions.iter().filter(|f| f.node == i.id))
        .collect();
    nodes.retain(|i| !is_told_by_functions(i));
    (functions, nodes)
}

/// How much of each part is shown.
struct Plan {
    head: Map<String, Value>,
    functions: Vec<bool>,
    /// Shown items per node; `None` while only the node's name is shown.
    nodes: Vec<Option<usize>>,
}

/// Renders the graph at the highest level of detail, up to `max_level`, that fits `budget` tokens.
#[must_use]
pub fn render(g: &IntentGraph, budget: usize, max_level: u8) -> Value {
    let limit = budget.max(MIN_BUDGET) * 4;
    let (functions, nodes) = ordered(g);
    let frame = |head: &Map<String, Value>| {
        let mut m = head.clone();
        m.insert("lod".into(), json!(0));
        m.insert(
            "fns".into(),
            json!([more(functions.len(), "fns", functions.len())]),
        );
        m.insert(
            "nodes".into(),
            json!([more(nodes.len(), "nodes", nodes.len())]),
        );
        size(&Value::Object(m))
    };
    let mut plan = Plan {
        head: head(g),
        functions: Vec::new(),
        nodes: Vec::new(),
    };
    // A long address or title must not eat the whole budget.
    for (key, chars) in [
        ("title", 60),
        ("url", 0),
        ("title", 15),
        ("lang", 0),
        ("title", 0),
    ] {
        if frame(&plan.head) * 2 <= limit {
            break;
        }
        if chars == 0 {
            plan.head.shift_remove(key);
        } else if let Some(Value::String(s)) = plan.head.get_mut(key) {
            *s = clip(s, chars);
        }
    }
    let mut left = limit.saturating_sub(frame(&plan.head));
    let mut take = |cost: usize| {
        let ok = cost <= left;
        if ok {
            left -= cost;
        }
        ok
    };
    // Every step below pays for the worst case, so the finished view can only be smaller than planned.
    let mut level = 0;
    let mut complete = true;

    for f in &functions {
        if !take(size(&function_stub(f)) + 1) {
            complete = false;
            break;
        }
        plan.functions.push(false);
    }
    let reserve = |i: &Intent| size(&more(i.items.len(), &i.id, i.items.len())) + 12;
    let bare = |i: &Intent| size(&Value::Object(node_head(i))) + i.id.len() + 13 + reserve(i);
    let actionable = nodes.iter().take_while(|i| i.kind.is_actionable()).count();
    for i in &nodes[..actionable] {
        if !complete || !take(bare(i)) {
            complete = false;
            break;
        }
        plan.nodes.push(None);
    }
    if max_level >= 1 {
        if plan.nodes.len() == actionable {
            for i in &nodes[actionable..] {
                if !take(bare(i)) {
                    complete = false;
                    break;
                }
                plan.nodes.push(None);
            }
        }
        for (n, i) in nodes.iter().enumerate().take(plan.nodes.len()) {
            if take(size(&Value::Object(i.info.clone()))) {
                plan.nodes[n] = Some(0);
            } else {
                complete = false;
            }
        }
    }
    // Steps come after facts: a signature already says what a function does, and its steps are one
    // `expand` away, while a table without its columns says nothing.
    for (n, f) in functions.iter().enumerate().take(plan.functions.len()) {
        let cost = size(&function(f, 0, f.params.len())).saturating_sub(size(&function_stub(f)));
        plan.functions[n] = take(cost);
        complete &= plan.functions[n];
    }
    if complete {
        level = max_level.min(1);
    }
    for (this, stop) in [(2, SAMPLE), (3, usize::MAX)] {
        if max_level < this {
            break;
        }
        // Rows, entries and text come before the links of menus. Within a group, regions take turns, so
        // that none starves the others.
        let is_data = |i: &Intent| matches!(i.kind, Kind::Content | Kind::Table | Kind::List);
        for data in [true, false] {
            let mut open: Vec<usize> = (0..plan.nodes.len())
                .filter(|&n| plan.nodes[n].is_some() && is_data(nodes[n]) == data)
                .collect();
            while !open.is_empty() {
                open.retain(|&n| {
                    let shown = plan.nodes[n].unwrap_or(0);
                    if shown >= nodes[n].items.len().min(stop) {
                        return false;
                    }
                    let ok = take(size(&nodes[n].items[shown]) + 1);
                    if ok {
                        plan.nodes[n] = Some(shown + 1);
                    } else {
                        complete = false;
                    }
                    ok
                });
            }
        }
        if complete {
            level = this;
        }
    }
    assemble(plan, &functions, &nodes, level)
}

fn assemble(plan: Plan, functions: &[&Function], nodes: &[&Intent], level: u8) -> Value {
    let mut out = plan.head;
    out.insert("lod".into(), json!(level));
    let mut list: Vec<Value> = functions
        .iter()
        .zip(&plan.functions)
        .map(|(f, &full)| {
            if full {
                function(f, 0, f.params.len())
            } else {
                function_stub(f)
            }
        })
        .collect();
    if list.len() < functions.len() {
        list.push(more(functions.len() - list.len(), "fns", list.len()));
    }
    out.insert("fns".into(), Value::Array(list));
    let mut list: Vec<Value> = nodes
        .iter()
        .zip(&plan.nodes)
        .map(|(i, shown)| node(i, shown.is_some(), 0, shown.unwrap_or(0)))
        .collect();
    if list.len() < nodes.len() {
        list.push(more(nodes.len() - list.len(), "nodes", list.len()));
    }
    out.insert("nodes".into(), Value::Array(list));
    Value::Object(out)
}

/// Shows one part of the graph within `budget` tokens. Accepts every id that a view puts in `expand`:
///
/// - `n5`, `n5@20`: a node, and its items from the 20th on
/// - `search`, `search@3`: a function, and its parameters from the 3rd on
/// - `search.country@12`, `n5.columns@8`: a long list of choices or facts
/// - `fns@4`, `nodes@9`: the rest of the functions or nodes
///
/// Returns `None` for an unknown id.
#[must_use]
pub fn expand(g: &IntentGraph, id: &str, budget: usize) -> Option<Value> {
    let limit = budget.max(MIN_BUDGET) * 4;
    let (path, from) = match id.rsplit_once('@') {
        Some((path, n)) => (path, n.parse::<usize>().ok()?),
        None => (id, 0),
    };
    let (functions, nodes) = ordered(g);
    if path == "fns" || path == "nodes" {
        let stubs: Vec<Value> = if path == "fns" {
            functions.iter().map(|f| function_stub(f)).collect()
        } else {
            nodes.iter().map(|i| node(i, false, 0, 0)).collect()
        };
        return page(limit, from, stubs.len(), |to| {
            let mut list = stubs[from..to].to_vec();
            if to < stubs.len() {
                list.push(more(stubs.len() - to, path, to));
            }
            json!({ path: list })
        });
    }
    if let Some(i) = g.intents.iter().find(|i| i.id == path) {
        if from == 0 {
            // Facts that are too long on their own move behind their own markers.
            let mut slim = i.clone();
            for (key, v) in &mut slim.info {
                if size(v) * 3 > limit {
                    let n = v
                        .as_array()
                        .map(Vec::len)
                        .or_else(|| v.as_object().map(Map::len))
                        .unwrap_or(1);
                    *v = more(n, &format!("{path}.{key}"), 0);
                }
            }
            return page(limit, 0, i.items.len(), |to| node(&slim, true, 0, to));
        }
        return page(limit, from, i.items.len(), |to| {
            let Value::Object(mut m) = node(i, true, from, to) else {
                return Value::Null;
            };
            m.retain(|k, _| k == "id" || k == "items");
            Value::Object(m)
        });
    }
    if let Some(f) = g.functions.iter().find(|f| f.name == path) {
        return page(limit, from, f.params.len(), |to| function(f, from, to));
    }
    let (owner, key) = path.split_once('.')?;
    let values: Value = if let Some(f) = g.functions.iter().find(|f| f.name == owner) {
        let p = f.params.get(key)?;
        if p.labels.is_empty() {
            json!(p.options)
        } else {
            Value::Object(
                p.options
                    .iter()
                    .cloned()
                    .zip(p.labels.iter().map(|l| json!(l)))
                    .collect(),
            )
        }
    } else {
        g.intents
            .iter()
            .find(|i| i.id == owner)?
            .info
            .get(key)?
            .clone()
    };
    let len = match &values {
        Value::Array(a) => a.len(),
        Value::Object(m) => m.len(),
        _ => 1,
    };
    page(limit, from, len, |to| {
        let part = match &values {
            Value::Array(a) => Value::Array(a[from..to].to_vec()),
            Value::Object(m) => Value::Object(
                m.iter()
                    .skip(from)
                    .take(to - from)
                    .map(|(k, v)| (k.clone(), v.clone()))
                    .collect(),
            ),
            other => json!([other]),
        };
        let mut out = Map::from_iter([("id".to_owned(), json!(path)), ("values".to_owned(), part)]);
        if to < len {
            out.insert("more".into(), json!(len - to));
            out.insert("expand".into(), json!(format!("{path}@{to}")));
        }
        Value::Object(out)
    })
}

/// The largest page `from..to` that fits. A single entry that is too large on its own is shown with its
/// strings cut and `"clipped": true`, so that following markers always moves forward.
fn page(limit: usize, from: usize, len: usize, show: impl Fn(usize) -> Value) -> Option<Value> {
    if from > len {
        return None;
    }
    let fits = |to: usize| Some(show(to)).filter(|v| size(v) <= limit);
    // Grow in doubling steps, then narrow down. Every candidate is measured, never assumed.
    let mut best = None;
    let (mut low, mut step) = (from, 1);
    while low < len {
        let to = (low + step).min(len);
        match fits(to) {
            Some(v) => {
                best = Some(v);
                low = to;
                step *= 2;
            }
            None if step == 1 => break,
            None => step = 1,
        }
    }
    if from == len {
        best = fits(from);
    }
    if best.is_some() {
        return best;
    }
    let one = (from + 1).min(len);
    for chars in [200, 120, 60, 30, 15, 6] {
        let mut v = show(one);
        cut(&mut v, chars);
        if let Value::Object(m) = &mut v {
            m.insert("clipped".into(), json!(true));
        }
        if size(&v) <= limit {
            return Some(v);
        }
    }
    // Only reachable when one entry has dozens of fields: name the size that would be enough.
    Some(json!({ "clipped": true, "needs": estimate_tokens(size(&show(one))) }))
}

/// Shortens every string except the ones needed to continue.
fn cut(v: &mut Value, chars: usize) {
    match v {
        Value::String(s) => *s = clip(s, chars),
        Value::Array(a) => a.iter_mut().for_each(|v| cut(v, chars)),
        Value::Object(m) => {
            for (k, v) in m.iter_mut() {
                if !matches!(k.as_str(), "id" | "expand" | "target" | "fn") {
                    cut(v, chars);
                }
            }
        }
        _ => {}
    }
}
