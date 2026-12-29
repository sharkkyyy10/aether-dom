//! Intent detection against the hand labels in `fixtures/labels.json`.

#![allow(clippy::unwrap_used, clippy::expect_used)] // This file is a test.

mod common;

use aether_core::graph::{Effect, IntentGraph, Kind};
use common::{page, pages, select, url};
use serde_json::Value;
use std::collections::{BTreeMap, HashSet};

fn labels() -> Value {
    serde_json::from_str(&std::fs::read_to_string(common::root().join("labels.json")).unwrap())
        .unwrap()
}

fn strings(v: &Value) -> Vec<&str> {
    v.as_array()
        .unwrap()
        .iter()
        .map(|s| s.as_str().unwrap())
        .collect()
}

#[test]
fn precision_and_recall_are_at_least_ninety_percent_per_kind() {
    #[derive(Default, Debug)]
    struct Score {
        hit: u32,
        extra: u32,
        missed: u32,
    }
    let labels = labels();
    let mut scores: BTreeMap<&str, Score> = BTreeMap::new();
    let mut notes = Vec::new();
    for (name, html) in pages() {
        let graph = aether_core::analyze(&html, &url(&name));
        let doc = scraper::Html::parse_document(&html);
        let mut want = HashSet::new();
        for (kind, targets) in labels["pages"][&name]["intents"].as_object().unwrap() {
            if kind == "media" {
                want.insert((kind.clone(), None));
                continue;
            }
            for css in strings(targets) {
                let hits = select(&doc, css);
                assert!(!hits.is_empty(), "{name}: label {css} matches nothing");
                want.insert((kind.clone(), Some(hits[0])));
            }
        }
        let mut got = HashSet::new();
        // `links` collects whatever is left, so there is nothing to label.
        for i in graph.intents.iter().filter(|i| i.kind != Kind::Links) {
            let at = (i.kind != Kind::Media).then(|| select(&doc, &i.at)[0]);
            got.insert((i.kind.as_str().to_owned(), at));
            if !want.contains(&(i.kind.as_str().to_owned(), at)) {
                notes.push(format!("{name}: extra {} at {}", i.kind.as_str(), i.at));
            }
        }
        for kind in Kind::ALL.iter().map(|k| k.as_str()) {
            let of = |set: &HashSet<(String, Option<ego_tree::NodeId>)>| -> HashSet<_> {
                set.iter().filter(|(k, _)| k == kind).cloned().collect()
            };
            let (w, g) = (of(&want), of(&got));
            if w.is_empty() && g.is_empty() {
                continue;
            }
            let s = scores.entry(kind).or_default();
            s.hit += u32::try_from(w.intersection(&g).count()).unwrap();
            s.extra += u32::try_from(g.difference(&w).count()).unwrap();
            let missed = w.difference(&g).count();
            s.missed += u32::try_from(missed).unwrap();
            if missed > 0 {
                notes.push(format!("{name}: missed {missed} {kind}"));
            }
        }
    }
    for n in &notes {
        println!("{n}");
    }
    for (kind, s) in &scores {
        let precision = f64::from(s.hit) / f64::from(s.hit + s.extra).max(1.0);
        let recall = f64::from(s.hit) / f64::from(s.hit + s.missed).max(1.0);
        println!("{kind:13} precision {precision:.2} recall {recall:.2} {s:?}");
    }
    for (kind, s) in &scores {
        assert!(
            s.hit * 10 >= (s.hit + s.extra) * 9,
            "{kind} precision: {s:?}"
        );
        assert!(s.hit * 10 >= (s.hit + s.missed) * 9, "{kind} recall: {s:?}");
    }
}

#[test]
fn side_effect_precision_is_at_least_ninety_percent() {
    let labels = labels();
    let (mut right, mut total) = (0, 0);
    for (name, html) in pages() {
        let graph = aether_core::analyze(&html, "");
        let doc = scraper::Html::parse_document(&html);
        for (css, want) in labels["pages"][&name]["effects"].as_object().unwrap() {
            let want: Effect = serde_json::from_value(want.clone()).unwrap();
            let at = select(&doc, css)[0];
            let functions: Vec<_> = graph
                .functions
                .iter()
                .filter(|f| {
                    graph
                        .intents
                        .iter()
                        .any(|i| i.id == f.node && select(&doc, &i.at)[0] == at)
                })
                .collect();
            total += 1;
            let ok = !functions.is_empty() && functions.iter().all(|f| f.effect == want);
            if ok {
                right += 1;
            } else {
                println!(
                    "{name} {css}: want {want:?}, got {:?}",
                    functions.iter().map(|f| f.effect).collect::<Vec<_>>()
                );
            }
        }
    }
    println!("{right} of {total}");
    assert!(right * 10 >= total * 9, "{right} of {total}");
}

fn every_target(graph: &IntentGraph) -> Vec<&str> {
    let steps = graph
        .functions
        .iter()
        .flat_map(|f| &f.steps)
        .map(aether_core::graph::Step::selector);
    graph
        .intents
        .iter()
        .map(|i| i.at.as_str())
        .chain(steps)
        .collect()
}

#[test]
fn every_selector_matches_exactly_one_element() {
    for (name, html) in pages() {
        let graph = aether_core::analyze(&html, "");
        let doc = scraper::Html::parse_document(&html);
        for css in every_target(&graph) {
            assert_eq!(select(&doc, css).len(), 1, "{name}: {css}");
        }
    }
}

#[test]
fn no_visible_link_is_lost() {
    for (name, html) in pages() {
        let graph = aether_core::analyze(&html, "");
        let everything = serde_json::to_string(&graph).unwrap();
        let doc = aether_core::extract::Doc::parse(&html);
        for n in doc
            .nodes
            .iter()
            .filter(|n| n.is("a") && !n.attr("href").starts_with('#'))
        {
            let paged = graph.intents.iter().any(|i| {
                i.kind == Kind::Paginate
                    && select(&doc.html, &format!("{} a", i.at)).contains(&n.dom)
            });
            let href = serde_json::to_string(n.attr("href")).unwrap();
            assert!(paged || everything.contains(&href), "{name}: {href}");
        }
    }
}

fn function<'a>(graph: &'a IntentGraph, name: &str) -> &'a aether_core::graph::Function {
    graph
        .functions
        .iter()
        .find(|f| f.name == name)
        .unwrap_or_else(|| {
            panic!(
                "no {name} in {:?}",
                graph.functions.iter().map(|f| &f.name).collect::<Vec<_>>()
            )
        })
}

#[test]
fn functions_have_the_documented_shape() {
    let graph = aether_core::analyze(&page("shop-product-mug"), "");
    let search = serde_json::to_value(function(&graph, "search")).unwrap();
    assert_eq!(search["params"]["query"]["type"], "string");
    assert_eq!(search["params"]["query"]["required"], true);
    assert_eq!(search["do"][0]["op"], "fill");
    assert_eq!(search["do"][0]["target"], "css:#q");
    assert_eq!(search["do"][1]["op"], "submit");

    let add = serde_json::to_value(function(&graph, "add_to_cart")).unwrap();
    assert_eq!(add["params"]["qty"]["type"], "number");
    assert_eq!(add["params"]["qty"]["max"], 12);
    assert_eq!(
        add["params"]["finish"]["values"],
        serde_json::json!(["ash", "ink", "raw"])
    );
    assert_eq!(add["params"]["finish"]["required"], true);
    assert_eq!(add["effect"], "mutating");
}

#[test]
fn repeated_buttons_become_one_function() {
    let graph = aether_core::analyze(&page("shop-category"), "");
    let add = function(&graph, "add_to_cart");
    assert_eq!(add.steps[0].inner.as_deref(), Some("button.product__add"));
    let list = graph.intents.iter().find(|i| i.kind == Kind::List).unwrap();
    assert_eq!(
        add.params["item"].of.as_deref().map(|_| list.items.len()),
        Some(7)
    );
    assert_eq!(list.items[0]["title"], "Stoneware mug");
    assert_eq!(list.info["fields"]["price"], "money");
}

/// A search box outside any form belongs with its button, not with everything else on the page.
#[test]
fn a_loose_control_does_not_swallow_the_page() {
    let rows: String = (0..20)
        .map(|i| format!("<li><a href=/{i}>Item number {i}</a><p>some text {i}</p></li>"))
        .collect();
    for page in [
        format!(
            "<body><ul>{rows}</ul><input name=q><button>Search</button><button>Buy now</button>"
        ),
        format!(
            "<body><div id=app><div><input name=q><button>Search</button></div><nav><a href=/a>A</a>\
             </nav><ul>{rows}</ul><button>Buy now</button></div>"
        ),
        format!(
            "<body><div id=app><div><input name=q></div><nav><a href=/a>A</a></nav><ul>{rows}</ul>\
             <button>Buy now</button></div>"
        ),
    ] {
        let g = aether_core::analyze(&page, "");
        let list = g.intents.iter().find(|i| i.kind == Kind::List);
        assert_eq!(list.map(|l| l.items.len()), Some(20), "{page}");
        let effect = |name: &str| {
            g.functions
                .iter()
                .find(|f| f.name == name)
                .map(|f| f.effect)
        };
        assert_eq!(effect("search"), Some(Effect::Read), "{page}");
        assert_eq!(effect("buy_now"), Some(Effect::Payment), "{page}");
    }
}
