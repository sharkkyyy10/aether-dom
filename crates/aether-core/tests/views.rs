//! Budget, expansion, diff and golden files.

#![allow(clippy::unwrap_used, clippy::expect_used)] // This file is a test.

mod common;

use aether_core::budget::{MAX_LEVEL, expand, render};
use aether_core::diff::diff;
use aether_core::graph::IntentGraph;
use aether_core::serialize::{is_listed, is_told_by_functions};
use aether_core::{analyze, estimate_tokens};
use common::{page, pages, url};
use proptest::prelude::*;
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::LazyLock;

static GRAPHS: LazyLock<Vec<IntentGraph>> =
    LazyLock::new(|| pages().iter().map(|(n, h)| analyze(h, &url(n))).collect());

fn tokens(v: &Value) -> usize {
    estimate_tokens(v.to_string().len())
}

#[test]
fn golden_files_are_up_to_date() {
    let update = std::env::var_os("UPDATE_GOLDEN").is_some();
    let mut stale = Vec::new();
    for (name, html) in pages() {
        let graph = analyze(&html, &url(&name));
        let golden = json!({ "graph": graph, "view_500": render(&graph, 500, MAX_LEVEL) });
        let text = serde_json::to_string_pretty(&golden).unwrap() + "\n";
        let path = common::root().join("expected").join(format!("{name}.json"));
        if update {
            std::fs::write(&path, &text).unwrap();
        } else if std::fs::read_to_string(&path).unwrap_or_default() != text {
            stale.push(name);
        }
    }
    assert!(
        stale.is_empty(),
        "output changed for {stale:?}; review, then run UPDATE_GOLDEN=1 cargo test"
    );
}

#[test]
fn a_saved_graph_loads_back_unchanged() {
    for g in GRAPHS.iter() {
        let text = serde_json::to_string(g).unwrap();
        assert_eq!(&serde_json::from_str::<IntentGraph>(&text).unwrap(), g);
    }
}

#[test]
fn a_large_budget_shows_everything() {
    for g in GRAPHS.iter() {
        let v = render(g, 1_000_000, MAX_LEVEL);
        assert_eq!(v["lod"], 3);
        let listed = g.intents.iter().filter(|i| !is_told_by_functions(i));
        for (i, n) in listed.map(|i| (i, find(&v, &i.id))) {
            assert_eq!(n["items"].as_array().map_or(0, Vec::len), i.items.len());
        }
    }
}

fn find<'a>(v: &'a Value, id: &str) -> &'a Value {
    v["nodes"]
        .as_array()
        .unwrap()
        .iter()
        .find(|n| n["id"] == id)
        .unwrap()
}

#[test]
fn levels_add_detail_in_the_documented_order() {
    let g = analyze(&page("shop-category"), "");
    let list = |level| {
        let v = render(&g, 100_000, level);
        assert_eq!(v["lod"], level);
        v["nodes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|n| n["kind"] == "list")
            .cloned()
    };
    assert!(list(0).is_none());
    assert_eq!(list(1).unwrap()["count"], 7);
    assert_eq!(
        list(1).unwrap()["items"].as_array().unwrap().len(),
        1,
        "only the marker"
    );
    let two = list(2).unwrap();
    assert_eq!(two["items"].as_array().unwrap().len(), 6);
    assert_eq!(two["items"][5]["more"], 2);
    assert_eq!(list(3).unwrap()["items"].as_array().unwrap().len(), 7);
}

/// Follows every `expand` marker and collects what was seen.
#[derive(Default)]
struct Walk {
    items: BTreeMap<String, BTreeSet<String>>,
    facts: BTreeSet<String>,
    params: BTreeSet<String>,
    values: BTreeSet<String>,
    steps: BTreeSet<String>,
    clipped: bool,
    seen: BTreeSet<String>,
}

impl Walk {
    fn run(g: &IntentGraph, budget: usize) -> Self {
        let mut w = Self::default();
        let mut todo = Vec::new();
        let first = render(g, budget, MAX_LEVEL);
        assert!(tokens(&first) <= budget);
        w.visit(&first, &mut todo);
        while let Some(id) = todo.pop() {
            if !w.seen.insert(id.clone()) {
                continue;
            }
            assert!(w.seen.len() < 5000, "expansion does not end");
            let v = expand(g, &id, budget).unwrap_or_else(|| panic!("unknown id {id}"));
            assert!(tokens(&v) <= budget, "{id} at {budget}: {v}");
            w.visit(&v, &mut todo);
        }
        w
    }

    fn visit(&mut self, v: &Value, todo: &mut Vec<String>) {
        match v {
            Value::Object(m) => {
                self.clipped |= m.contains_key("clipped");
                if let Some(id) = m.get("expand").and_then(Value::as_str) {
                    todo.push(id.to_owned());
                }
                if let Some(sig) = m.get("sig").and_then(Value::as_str) {
                    todo.push(sig.split('(').next().unwrap().to_owned());
                }
                if let Some(id) = m.get("id").and_then(Value::as_str) {
                    let set = self.items.entry(id.to_owned()).or_default();
                    for i in m
                        .get("items")
                        .and_then(Value::as_array)
                        .into_iter()
                        .flatten()
                    {
                        if i.get("expand").is_none() {
                            set.insert(i.to_string());
                        }
                    }
                    for (k, v) in m
                        .iter()
                        .filter(|(k, _)| !matches!(k.as_str(), "items" | "values"))
                    {
                        self.facts.insert(format!("{id}.{k}={v}"));
                    }
                    self.leaves(id, m.get("values"));
                }
                if let Some(f) = m.get("fn").and_then(Value::as_str) {
                    for (k, p) in m
                        .get("params")
                        .and_then(Value::as_object)
                        .into_iter()
                        .flatten()
                    {
                        self.params.insert(format!("{f}.{k}"));
                        self.leaves(&format!("{f}.{k}"), p.get("values"));
                    }
                    for s in m.get("do").and_then(Value::as_array).into_iter().flatten() {
                        self.steps.insert(format!("{f}:{s}"));
                    }
                }
                m.values().for_each(|v| self.visit(v, todo));
            }
            Value::Array(a) => a.iter().for_each(|v| self.visit(v, todo)),
            _ => {}
        }
    }

    fn leaves(&mut self, at: &str, values: Option<&Value>) {
        match values {
            Some(Value::Array(a)) => self.values.extend(a.iter().map(|v| format!("{at}={v}"))),
            Some(Value::Object(m)) => self
                .values
                .extend(m.keys().map(|k| format!("{at}={}", json!(k)))),
            _ => {}
        }
    }
}

fn assert_complete(g: &IntentGraph, w: &Walk) {
    for i in g.intents.iter().filter(|i| !is_told_by_functions(i)) {
        let seen = w
            .items
            .get(&i.id)
            .unwrap_or_else(|| panic!("{} never shown", i.id));
        for item in &i.items {
            assert!(seen.contains(&item.to_string()), "{} lost {item}", i.id);
        }
        for (k, v) in &i.info {
            let direct = w.facts.contains(&format!("{}.{k}={v}", i.id));
            let paged = match v {
                Value::Array(a) => a
                    .iter()
                    .all(|x| w.values.contains(&format!("{}.{k}={x}", i.id))),
                Value::Object(m) => m
                    .keys()
                    .all(|x| w.values.contains(&format!("{}.{k}={}", i.id, json!(x)))),
                other => w.values.contains(&format!("{}.{k}={other}", i.id)),
            };
            assert!(direct || paged, "{}.{k} lost", i.id);
        }
    }
    for f in &g.functions {
        // A menu names its function; the steps are one call away.
        let menu = g.intents.iter().any(|i| i.id == f.node && !is_listed(i));
        if menu {
            assert!(
                w.facts
                    .contains(&format!("{}.fn={}", f.node, json!(f.name))),
                "{} lost",
                f.name
            );
            assert!(expand(g, &f.name, 200).is_some());
            continue;
        }
        for (k, p) in &f.params {
            assert!(
                w.params.contains(&format!("{}.{k}", f.name)),
                "{}.{k} lost",
                f.name
            );
            for v in &p.options {
                assert!(
                    w.values.contains(&format!("{}.{k}={}", f.name, json!(v))),
                    "{}.{k} lost {v}",
                    f.name
                );
            }
        }
        for s in &f.steps {
            assert!(
                w.steps.contains(&format!("{}:{}", f.name, json!(s))),
                "{} lost a step",
                f.name
            );
        }
    }
}

/// A page with everything that is hard to fit: long names, many choices, wide tables, long text.
fn hostile(choices: usize, columns: usize, rows: usize, words: usize) -> String {
    let options: String = (0..choices)
        .map(|i| format!("<option value='c{i}'>Country number {i}</option>"))
        .collect();
    let fields: String = (0..columns)
        .map(|i| format!("<label>Field {i}<input name=field_{i}x></label>"))
        .collect();
    let head: String = (0..columns)
        .map(|i| format!("<th>Column \"{i}\" é</th>"))
        .collect();
    let body: String = (0..rows)
        .map(|r| {
            format!(
                "<tr>{}</tr>",
                (0..columns)
                    .map(|c| format!("<td>{r}:{c} {}</td>", "ü".repeat(c)))
                    .collect::<String>()
            )
        })
        .collect();
    format!(
        "<title>{}</title><main><h1>T</h1><p>{}</p><form method=post action=/x><select name=country>{options}</select>{fields}\
         <button>Order now please</button></form><table><tr>{head}</tr>{body}</table></main>",
        "Very long title ".repeat(40),
        "Several words of text. ".repeat(words)
    )
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(400))]

    #[test]
    fn output_parses_and_never_exceeds_the_budget(page in 0usize..30, budget in 50usize..5000, level in 0u8..=3) {
        let g = &GRAPHS[page];
        let text = render(g, budget, level).to_string();
        prop_assert!(serde_json::from_str::<Value>(&text).is_ok());
        prop_assert!(estimate_tokens(text.len()) <= budget, "{} > {budget}", estimate_tokens(text.len()));
    }

    #[test]
    fn following_the_markers_recovers_the_whole_graph(page in 0usize..30, budget in 50usize..3000) {
        let g = &GRAPHS[page];
        let w = Walk::run(g, budget);
        if !w.clipped {
            assert_complete(g, &w);
        }
        prop_assert!(budget < 400 || !w.clipped, "nothing in the fixtures needs cutting at {budget}");
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(60))]

    #[test]
    fn hostile_pages_respect_the_budget_too(
        choices in 0usize..300, columns in 1usize..40, rows in 0usize..60, words in 0usize..300, budget in 50usize..2500,
    ) {
        let g = analyze(&hostile(choices, columns, rows, words), &format!("https://x.example/{}", "a/".repeat(words)));
        let w = Walk::run(&g, budget);
        if !w.clipped {
            assert_complete(&g, &w);
        }
    }
}

#[test]
fn unknown_ids_are_refused() {
    let g = &GRAPHS[0];
    for id in [
        "n99",
        "nope",
        "n1@x",
        "fns@999",
        "n1.nope",
        "",
        "@",
        "n1@99999999999999999999999",
    ] {
        assert!(expand(g, id, 500).is_none(), "{id}");
    }
}

#[test]
fn a_cart_update_reads_like_a_sentence() {
    let before = analyze(&page("shop-cart-before"), "");
    let after = analyze(&page("shop-cart-after"), "");
    let changes = diff(&before, &after);
    let has = |want: Value| {
        let ok = changes.iter().any(|c| {
            want.as_object()
                .unwrap()
                .iter()
                .all(|(k, v)| c.get(k) == Some(v))
        });
        assert!(ok, "{want} not in {}", json!(changes));
    };
    has(json!({ "op": "changed", "name": "cart count", "field": "text", "from": "1", "to": "2" }));
    has(json!({ "op": "added", "kind": "status", "text": "Added" }));
    has(json!({ "op": "added", "item": "Stoneware mug" }));
    has(json!({ "op": "changed", "name": "cart total", "from": "£24.00", "to": "£42.00" }));
    assert!(tokens(&json!(changes)) < 200, "{}", json!(changes));
    assert_eq!(diff(&before, &after), changes, "not deterministic");
}

#[test]
fn equal_pages_have_no_changes_and_swapping_reverses_them() {
    for g in GRAPHS.iter() {
        assert_eq!(diff(g, g), Vec::<Value>::new());
    }
    let (a, b) = (
        analyze(&page("shop-cart-before"), ""),
        analyze(&page("shop-cart-after"), ""),
    );
    let count = |v: &[Value], op: &str| v.iter().filter(|c| c["op"] == op).count();
    let (there, back) = (diff(&a, &b), diff(&b, &a));
    assert_eq!(count(&there, "added"), count(&back, "removed"));
    assert_eq!(count(&there, "changed"), count(&back, "changed"));
}

/// Shapes that once took quadratic time. At this size a linear engine needs well under a second each in
/// a debug build, and a quadratic one needs minutes.
#[test]
fn hostile_shapes_take_linear_time() {
    let shapes = [
        "<ul><li>x y",
        "<a href=/x>go</a> ",
        "<div role=status>x</div>",
        "<div><a href=/n>next</a></div>",
        "<div><input name=a><button>x</button></div>",
        "<input type=radio name=r value=1 aria-label=a>",
        "<form><input name=q><button>Add to cart</button></form>",
        "<div>£1 <h2>Related</h2>",
        "<dl><dt>a<dd>£2.",
        "<form method=post><p>£3. Then £4 a month. ",
    ];
    std::thread::scope(|scope| {
        for shape in shapes {
            scope.spawn(move || {
                let html = shape.repeat(400_000 / shape.len());
                let start = std::time::Instant::now();
                let reader = aether_core::terms::Reader::new(&html, "");
                let graph = &reader.graph;
                let view = aether_core::budget::render(graph, 500, 3);
                assert!(view.is_object());
                // As many functions as one check of a seal looks at.
                for f in graph.functions.iter().take(8) {
                    let args = aether_core::terms::Args::new();
                    let _ = reader.read(f, &args, aether_core::terms::Values::FromPage);
                }
                let took = start.elapsed().as_secs();
                assert!(took < 20, "{shape} took {took} s");
            });
        }
    });
}
