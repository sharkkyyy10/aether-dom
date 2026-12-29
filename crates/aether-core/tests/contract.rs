//! Annotations, contracts and their versions.

#![allow(clippy::unwrap_used, clippy::expect_used)] // This file is a test.

mod common;

use aether_core::contract::{Built, Contract, Property, Type, build};
use aether_core::migrate::{KEPT, Published, migrations, publish};
use aether_core::semver::{Level, compare, covers};
use aether_core::webmcp::{CONTROL_ATTRIBUTE, Candidate, FORM_ATTRIBUTES, annotate, candidates};
use common::pages;
use proptest::prelude::*;
use scraper::{ElementRef, Html, Selector};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet, HashSet};

fn compile(sources: &[(&str, &str)]) -> (Vec<String>, Built) {
    let found: Vec<(String, Vec<Candidate>)> = sources
        .iter()
        .map(|(name, html)| ((*name).to_owned(), candidates(html)))
        .collect();
    let built = build("1.0.0", &found);
    let pages = sources
        .iter()
        .zip(&found)
        .zip(&built.names)
        .map(|(((_, html), (_, c)), names)| annotate(html, c, names))
        .collect();
    (pages, built)
}

fn all(doc: &Html, css: &str) -> Vec<ElementRef<'static>> {
    // Leaking keeps the helper simple; the test process is short.
    let doc: &'static Html = Box::leak(Box::new(doc.clone()));
    doc.select(&Selector::parse(css).unwrap()).collect()
}

/// Elements with their attributes, without the annotations.
fn plain(html: &str) -> Vec<(String, BTreeMap<String, String>)> {
    let doc = Html::parse_document(html);
    all(&doc, "*")
        .into_iter()
        .map(|e| {
            let attrs = e
                .value()
                .attrs()
                .filter(|(k, _)| !FORM_ATTRIBUTES.contains(k) && *k != CONTROL_ATTRIBUTE)
                .map(|(k, v)| (k.to_owned(), v.to_owned()))
                .collect();
            (e.value().name().to_owned(), attrs)
        })
        .collect()
}

#[test]
fn every_fixture_page_gets_valid_annotations() {
    let pages = pages();
    let sources: Vec<(&str, &str)> = pages
        .iter()
        .map(|(n, h)| (n.as_str(), h.as_str()))
        .collect();
    let (annotated, built) = compile(&sources);
    let mut forms = 0;
    for ((name, before), after) in &sources
        .iter()
        .zip(&annotated)
        .map(|(s, a)| (*s, a))
        .collect::<Vec<_>>()
    {
        // Nothing but annotations was added, and they sit on the elements they belong on.
        assert_eq!(plain(before), plain(after), "{name}");
        let doc = Html::parse_document(after);
        for e in all(&doc, "*") {
            for (key, value) in e.value().attrs().filter(|(k, _)| k.starts_with("tool")) {
                let tag = e.value().name();
                if FORM_ATTRIBUTES.contains(&key) {
                    assert_eq!(tag, "form", "{name}");
                } else {
                    assert_eq!(key, CONTROL_ATTRIBUTE, "{name}");
                    assert!(
                        matches!(tag, "input" | "select" | "textarea"),
                        "{name}: {tag}"
                    );
                    assert!(e.value().attr("name").is_some(), "{name}");
                }
                assert_eq!(value.is_empty(), key == "toolautosubmit", "{name}: {key}");
            }
        }
        // What a browser derives from the annotated form is what the contract says.
        let mut names = HashSet::new();
        for form in all(&doc, "form[toolname]") {
            forms += 1;
            let tool = form.value().attr("toolname").unwrap();
            assert!(names.insert(tool), "{name}: {tool} twice");
            let legal = |c: char| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.');
            assert!(tool.len() <= 128 && tool.chars().all(legal), "{tool}");
            let entry = &built.contract.tools[tool];
            assert!(entry.pages.contains(*name));
            let auto = form.value().attr("toolautosubmit").is_some();
            assert_eq!(
                auto,
                serde_json::to_value(entry.effect).unwrap() == "read",
                "{name}: {tool}"
            );
            let derived: BTreeSet<&str> = form
                .select(&Selector::parse("input,select,textarea").unwrap())
                .filter(|c| {
                    let ty = c.value().attr("type").unwrap_or_default();
                    !matches!(
                        ty,
                        "hidden" | "submit" | "button" | "reset" | "image" | "file"
                    ) && c.value().attr("disabled").is_none()
                })
                .filter_map(|c| c.value().attr("name"))
                .collect();
            let written: BTreeSet<&str> = entry
                .input_schema
                .properties
                .keys()
                .map(String::as_str)
                .collect();
            assert_eq!(derived, written, "{name}: {tool}");
        }
        // A second run finds nothing left to add.
        let found = candidates(after);
        let own: Vec<String> = found.iter().map(|c| c.name.clone()).collect();
        assert_eq!(&&annotate(after, &found, &own), after, "{name}");
    }
    assert!(forms >= 25, "only {forms} forms");
}

/// Checks a tool's input against the part of JSON Schema that `WebMCP` clients rely on.
fn check_schema(v: &Value, path: &str) {
    let m = v.as_object().unwrap();
    let ty = m["type"].as_str().unwrap();
    for (key, value) in m {
        let fits = match key.as_str() {
            "type" => ["string", "number", "boolean", "array", "object"].contains(&ty),
            "description" => value.as_str().is_some_and(|s| !s.trim().is_empty()),
            "format" => {
                ty == "string"
                    && ["email", "uri", "date", "time"].contains(&value.as_str().unwrap())
            }
            "minimum" | "maximum" => ty == "number" && value.is_number(),
            "enum" => {
                let list = value.as_array().unwrap();
                let unique: HashSet<&str> = list.iter().map(|s| s.as_str().unwrap()).collect();
                ty == "string" && !list.is_empty() && unique.len() == list.len()
            }
            "items" => {
                check_schema(value, &format!("{path}[]"));
                ty == "array"
            }
            "properties" => {
                for (k, p) in value.as_object().unwrap() {
                    check_schema(p, &format!("{path}.{k}"));
                }
                ty == "object"
            }
            "required" => {
                let known = m["properties"].as_object().unwrap();
                ty == "object"
                    && value
                        .as_array()
                        .unwrap()
                        .iter()
                        .all(|r| known.contains_key(r.as_str().unwrap()))
            }
            _ => false,
        };
        assert!(fits, "{path}: {key} = {value}");
    }
    assert_eq!(ty == "array", m.contains_key("items"), "{path}");
}

#[test]
fn every_tool_schema_is_valid() {
    let pages = pages();
    let sources: Vec<(&str, &str)> = pages
        .iter()
        .map(|(n, h)| (n.as_str(), h.as_str()))
        .collect();
    let (_, built) = compile(&sources);
    assert!(built.contract.tools.len() > 20);
    for (name, tool) in &built.contract.tools {
        let v = serde_json::to_value(tool).unwrap();
        check_schema(&v["inputSchema"], name);
        assert!(
            !tool.description.is_empty() && !tool.pages.is_empty(),
            "{name}"
        );
    }
    let v = serde_json::to_value(&built.contract).unwrap();
    assert_eq!(
        serde_json::from_value::<Contract>(v).unwrap(),
        built.contract
    );
}

#[test]
fn what_the_author_wrote_is_kept() {
    let html = "<form toolname=find_book action=/s role=search>\n<input name=q toolparamdescription='Title or \
                author'><button>Go</button></form>";
    let (pages, built) = compile(&[("a.html", html)]);
    let tool = &built.contract.tools["find_book"];
    assert_eq!(
        tool.input_schema.properties["q"].description.as_deref(),
        Some("Title or author")
    );
    // The author left automatic sending out, so it stays out.
    assert_eq!(
        pages[0],
        html.replace(
            "<form",
            "<form tooldescription=\"Search. Changes nothing.\""
        )
    );
}

#[test]
fn text_from_the_page_cannot_leave_its_attribute() {
    let html = "<form method=post><label>A \"><script>x</script> &amp; b <input name=a></label><button>Save</button></form>";
    let (pages, _) = compile(&[("a.html", html)]);
    assert_eq!(plain(html), plain(&pages[0]));
}

#[test]
fn variants_of_a_tool_are_merged_or_told_apart() {
    let filter = |options: &str, more: &str| {
        format!(
            "<form method=get><label>Size <select name=size>{options}</select></label>{more}<button>Apply</button></form>"
        )
    };
    let (s, m) = ("<option>S", "<option>M");
    let (_, built) = compile(&[
        ("a.html", &filter(s, "")),
        ("b.html", &filter(m, "")),
        (
            "c/d.html",
            &filter(
                s,
                "<label>Color <select name=color><option>Red</select></label>",
            ),
        ),
    ]);
    let names: Vec<&String> = built.contract.tools.keys().collect();
    assert_eq!(names, ["filter", "filter_c_d"]);
    let size = &built.contract.tools["filter"].input_schema.properties["size"];
    assert_eq!(size.values, Some(vec!["S".to_owned(), "M".to_owned()]));
}

fn contract(version: &str, tools: &Value) -> Contract {
    serde_json::from_value(json!({ "version": version, "tools": tools })).unwrap()
}

#[test]
fn twenty_pairs_get_the_right_verdict() {
    let text = std::fs::read_to_string(common::root().join("contracts/pairs.json")).unwrap();
    let pairs: Vec<Value> = serde_json::from_str(&text).unwrap();
    assert_eq!(pairs.len(), 20);
    for p in &pairs {
        let needs = p["needs"].as_str().unwrap();
        for (to, declares) in [("1.4.2", 0), ("1.4.3", 1), ("1.5.0", 2), ("2.0.0", 3)] {
            let r = compare(&contract("1.4.2", &p["old"]), &contract(to, &p["new"])).unwrap();
            assert_eq!(
                serde_json::to_value(r.needs).unwrap(),
                needs,
                "{}",
                p["name"]
            );
            let rank = ["none", "patch", "minor", "major"]
                .iter()
                .position(|l| *l == needs)
                .unwrap();
            assert_eq!(r.ok, declares >= rank, "{} to {to}", p["name"]);
            assert_eq!(r.next, ["1.4.2", "1.4.3", "1.5.0", "2.0.0"][rank]);
        }
    }
}

#[test]
fn versions_follow_their_own_rules() {
    let (a, b) = (
        json!({ "x": { "description": "d", "effect": "read", "inputSchema": { "type": "object" } } }),
        json!({}),
    );
    // Before 1.0.0 a minor step is enough to break things.
    let r = compare(&contract("0.3.1", &a), &contract("0.4.0", &b)).unwrap();
    assert!(r.ok && r.needs == Level::Major && r.next == "0.4.0");
    assert!(
        !compare(&contract("0.3.1", &a), &contract("0.3.2", &b))
            .unwrap()
            .ok
    );
    for (from, to) in [
        ("2.0.0", "1.9.9"),
        ("1.0", "1.1.0"),
        ("1.0.0", "v2.0.0"),
        ("1.0.0", "1.0.0.1"),
    ] {
        assert!(
            compare(&contract(from, &a), &contract(to, &a)).is_err(),
            "{from} {to}"
        );
    }
}

/// True when a value fits a property. Written apart from the code it checks.
fn accepts(p: &Property, v: &Value) -> bool {
    match (p.ty, v) {
        (Type::String, Value::String(s)) => p.values.as_ref().is_none_or(|l| l.contains(s)),
        (Type::Number, Value::Number(n)) => {
            let n = n.as_f64().unwrap();
            p.minimum.is_none_or(|m| n >= m) && p.maximum.is_none_or(|m| n <= m)
        }
        (Type::Boolean, Value::Bool(_)) => true,
        (Type::Array, Value::Array(l)) => l
            .iter()
            .all(|v| p.items.as_ref().is_none_or(|i| accepts(i, v))),
        _ => false,
    }
}

fn property() -> impl Strategy<Value = Property> {
    let bound = || prop::option::of((0..4).prop_map(f64::from));
    let choices = prop::option::of(prop::collection::btree_set("[abc]", 1..4));
    let leaf = prop_oneof![
        choices.prop_map(|c| {
            let mut p = Property::new(Type::String);
            p.values = c.map(|c| c.into_iter().collect());
            p
        }),
        (bound(), bound())
            .prop_filter("not empty", |(a, b)| a.zip(*b).is_none_or(|(a, b)| a <= b))
            .prop_map(|(a, b)| {
                let mut p = Property::new(Type::Number);
                (p.minimum, p.maximum) = (a, b);
                p
            }),
        Just(Property::new(Type::Boolean)),
    ];
    (leaf, any::<bool>()).prop_map(|(leaf, list)| {
        if !list {
            return leaf;
        }
        let mut p = Property::new(Type::Array);
        p.items = Some(Box::new(leaf));
        p
    })
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(4000))]
    #[test]
    fn a_wider_type_accepts_every_old_value(wide in property(), narrow in property()) {
        let mut values: Vec<Value> = ["a", "b", "c", "zz"].iter().map(|s| json!(s)).collect();
        values.extend((-1..6).map(|n| json!(n)));
        values.push(json!(true));
        let lists: Vec<Value> = values.iter().map(|v| json!([v])).collect();
        values.extend(lists);
        let all_fit = values.iter().filter(|v| accepts(&narrow, v)).all(|v| accepts(&wide, v));
        // In both directions: no missed break, and no false alarm.
        prop_assert_eq!(covers(&wide, &narrow), all_fit);
    }
}

#[test]
fn migrations_are_right_on_twelve_pairs() {
    let text = std::fs::read_to_string(common::root().join("contracts/migrations.json")).unwrap();
    let pairs: Vec<Value> = serde_json::from_str(&text).unwrap();
    assert_eq!(pairs.len(), 12);
    for p in &pairs {
        let got = migrations(&contract("1.0.0", &p["old"]), &contract("2.0.0", &p["new"]));
        let want = json!({
            "rename": p["rename"], "param_map": p["param_map"], "removed": p["removed"], "since": "2.0.0",
        });
        assert_eq!(serde_json::to_value(got).unwrap(), want, "{}", p["name"]);
    }
}

#[test]
fn a_published_history_keeps_ten_versions() {
    let tools = |n: usize| {
        json!({ format!("search_v{n}"): {
            "description": "Search the shop.", "effect": "read",
            "inputSchema": { "type": "object", "properties": { "q": { "type": "string" } }, "required": ["q"] },
        }})
    };
    let mut file = None;
    for n in 1..=13 {
        file = Some(publish(file, contract(&format!("{n}.0.0"), &tools(n))).unwrap());
    }
    let file = file.unwrap();
    assert_eq!(file.history.len() + 1, KEPT);
    assert_eq!(file.history[0].contract.version, "12.0.0");
    let last = file.current.migrations.clone().unwrap();
    assert_eq!(last.rename["search_v12"], "search_v13");
    // The file round-trips, and reads as a plain contract.
    let v = serde_json::to_value(&file).unwrap();
    assert_eq!(
        serde_json::from_value::<Published>(v.clone()).unwrap(),
        file
    );
    assert_eq!(
        serde_json::from_value::<Contract>(v).unwrap().version,
        "13.0.0"
    );
    // Publishing the same version again changes nothing; a step that is too small is refused.
    let again = publish(Some(file.clone()), file.current.contract.clone()).unwrap();
    assert_eq!(again, file);
    let e = publish(Some(file), contract("13.1.0", &tools(14))).unwrap_err();
    assert!(e.contains("14.0.0"), "{e}");
}
