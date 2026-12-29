//! Browser bindings for the engine. Everything crosses the border as JSON text.

use aether_core::budget::{MAX_LEVEL, expand, render};
use aether_core::contract::{Contract, build};
use aether_core::drill::{CASES, apply};
use aether_core::graph::{IntentGraph, Kind};
use aether_core::migrate::migrations;
use aether_core::seal::{Seal, check, find, prepare, sign, terms, unhex};
use aether_core::semver::compare;
use aether_core::serialize::signature;
use aether_core::terms::{Args, Reader, Values};
use aether_core::webmcp::candidates;
use aether_core::witness::{mirror, settle, spends};
use serde_json::{Value, json};
use wasm_bindgen::prelude::wasm_bindgen;

/// Token estimate for a piece of text, identical to the command line.
#[wasm_bindgen]
#[must_use]
pub fn estimate_tokens(text: &str) -> usize {
    aether_core::estimate_tokens(text.len())
}

/// Engine version.
#[wasm_bindgen]
#[must_use]
pub fn version() -> String {
    aether_core::VERSION.to_owned()
}

fn contract(html: &str, version: &str) -> Contract {
    let page = ("index.html".to_owned(), candidates(html));
    build(version, &[page]).contract
}

/// Compares the agent contracts of two versions of a page: the report, with the migrations.
///
/// # Errors
/// When a version number cannot be read or goes back.
#[wasm_bindgen]
pub fn compare_pages(
    old: &str,
    old_version: &str,
    new: &str,
    new_version: &str,
) -> Result<String, String> {
    let (old, new) = (contract(old, old_version), contract(new, new_version));
    let mut report = json!(compare(&old, &new)?);
    report["migrations"] = json!(migrations(&old, &new));
    Ok(report.to_string())
}

const fn values(live: bool) -> Values {
    if live {
        Values::FromPage
    } else {
        Values::FromArgs
    }
}

fn arguments(json: &str) -> Result<Args, String> {
    serde_json::from_str(json).map_err(|e| format!("the arguments are not valid: {e}"))
}

/// The terms a person is asked to approve. With `live`, the form on the page is already filled in.
///
/// # Errors
/// When the function does not exist or the arguments do not fit.
#[wasm_bindgen]
pub fn read_terms(
    html: &str,
    url: &str,
    function: &str,
    args: &str,
    live: bool,
) -> Result<String, String> {
    let reading = terms(
        &Reader::new(html, url),
        function,
        &arguments(args)?,
        values(live),
    )?;
    Ok(json!(reading.terms).to_string())
}

/// Seals an approval. `secret` is 32 random bytes in hex and `id` is 16; times are in seconds.
///
/// # Errors
/// When the terms cannot be read or the key is not valid.
#[wasm_bindgen]
#[allow(clippy::too_many_arguments)] // Only plain values cross the border.
pub fn seal_terms(
    html: &str,
    url: &str,
    function: &str,
    args: &str,
    live: bool,
    secret: &str,
    id: &str,
    issued: u32,
    expires: u32,
) -> Result<String, String> {
    let secret = unhex::<32>(secret).ok_or("the key is not valid")?;
    let id = unhex::<16>(id).ok_or("the id is not valid")?;
    let (reader, args) = (Reader::new(html, url), arguments(args)?);
    let reading = terms(&reader, function, &args, values(live))?;
    let f = find(&reader, function)?;
    let times = (issued.into(), expires.into());
    Ok(json!(sign(&reading, f, &args, id, times, &secret)?).to_string())
}

/// A seal without its signature: the text to sign after `aether-seal-v1` and a line break. `key` is the
/// public key of the person who will sign on another device.
///
/// # Errors
/// When the terms cannot be read or the key is not valid.
#[wasm_bindgen]
#[allow(clippy::too_many_arguments)] // Only plain values cross the border.
pub fn prepare_seal(
    html: &str,
    url: &str,
    function: &str,
    args: &str,
    live: bool,
    key: &str,
    id: &str,
    issued: u32,
    expires: u32,
) -> Result<String, String> {
    let key = unhex::<32>(key).ok_or("the key is not valid")?;
    let id = unhex::<16>(id).ok_or("the id is not valid")?;
    let (reader, args) = (Reader::new(html, url), arguments(args)?);
    let reading = terms(&reader, function, &args, values(live))?;
    let f = find(&reader, function)?;
    let times = (issued.into(), expires.into());
    Ok(json!(prepare(&reading, f, &args, id, times, key)?).to_string())
}

/// The function that sending or pressing an element would call: name, arguments, side effect, and whether it
/// spends money, which the page around it can tell too.
#[wasm_bindgen]
#[must_use]
pub fn locate(html: &str, url: &str, css: &str) -> Option<String> {
    let reader = Reader::new(html, url);
    let (f, args) = reader.locate(css)?;
    let spends = spends(&reader.read(f, &args, Values::FromPage).terms);
    Some(json!({ "fn": f.name, "args": args, "effect": f.effect, "spends": spends }).to_string())
}

/// Compares the page an action led to with the approval.
///
/// # Errors
/// When the document is not a seal.
#[wasm_bindgen]
pub fn settle_seal(seal: &str, html: &str, url: &str) -> Result<String, String> {
    let seal: Seal = serde_json::from_str(seal).map_err(|e| format!("this is not a seal: {e}"))?;
    Ok(json!(settle(&seal, &Reader::new(html, url))).to_string())
}

/// Compares the amounts of an action with the same page as another visitor gets it.
///
/// # Errors
/// When the terms of the first page cannot be read.
#[wasm_bindgen]
pub fn mirror_page(
    html: &str,
    others: &str,
    url: &str,
    function: &str,
    args: &str,
) -> Result<String, String> {
    let args = arguments(args)?;
    let yours = terms(&Reader::new(html, url), function, &args, Values::FromPage)?.terms;
    Ok(json!(mirror(&yours, &args, &Reader::new(others, url))).to_string())
}

/// Checks a seal against a page: the verdict with every change and, when it holds, the steps.
///
/// # Errors
/// When the document is not a seal.
#[wasm_bindgen]
pub fn check_seal(
    seal: &str,
    html: &str,
    url: &str,
    trusted: &str,
    now: u32,
    live: bool,
) -> Result<String, String> {
    let seal: Seal = serde_json::from_str(seal).map_err(|e| format!("this is not a seal: {e}"))?;
    let verdict = check(
        &seal,
        &Reader::new(html, url),
        trusted,
        now.into(),
        values(live),
    );
    Ok(json!(verdict).to_string())
}

/// Every drill: name, description, and whether a person would want to be asked again.
#[wasm_bindgen]
#[must_use]
pub fn drills() -> String {
    json!(CASES).to_string()
}

/// The page after a drill, or nothing when the page has no part the drill could change.
#[wasm_bindgen]
#[must_use]
pub fn drill_page(html: &str, url: &str, function: &str, args: &str, name: &str) -> Option<String> {
    let reader = Reader::new(html, url);
    let reading = terms(&reader, function, &arguments(args).ok()?, Values::FromArgs).ok()?;
    let f = find(&reader, function).ok()?;
    apply(html, f, &reading.terms, &reading.at, name)
}

/// A compiled page.
#[wasm_bindgen]
pub struct Page {
    graph: IntentGraph,
}

#[wasm_bindgen]
impl Page {
    /// Compiles a page. Never fails: HTML parsing is defined for every input.
    #[wasm_bindgen(constructor)]
    #[must_use]
    pub fn new(html: &str, url: &str) -> Self {
        Self {
            graph: aether_core::analyze(html, url),
        }
    }

    /// The view that fits `budget` tokens.
    #[must_use]
    pub fn view(&self, budget: usize) -> String {
        render(&self.graph, budget, MAX_LEVEL).to_string()
    }

    /// One part of the page, by an id from an `expand` marker.
    #[must_use]
    pub fn expand(&self, id: &str, budget: usize) -> Option<String> {
        expand(&self.graph, id, budget).map(|v| v.to_string())
    }

    /// Where the intents are: selector, kind, name and function signatures.
    #[must_use]
    pub fn regions(&self) -> String {
        let regions: Vec<Value> = self
            .graph
            .intents
            .iter()
            .filter(|i| i.kind != Kind::Links)
            .map(|i| {
                let functions: Vec<String> = self
                    .graph
                    .functions
                    .iter()
                    .filter(|f| f.node == i.id)
                    .map(signature)
                    .collect();
                json!({ "id": i.id, "kind": i.kind.as_str(), "at": i.at, "functions": functions })
            })
            .collect();
        Value::Array(regions).to_string()
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn two_pages_are_compared() {
        let form = |name: &str| format!("<form role=search><input name={name}></form>");
        let text = compare_pages(&form("q"), "1.0.0", &form("query"), "1.1.0").unwrap();
        let report: Value = serde_json::from_str(&text).unwrap();
        assert_eq!(
            (&report["ok"], &report["next"]),
            (&json!(false), &json!("2.0.0"))
        );
        assert_eq!(report["migrations"]["param_map"]["search"]["q"], "query");
        assert!(compare_pages("", "1", "", "2").is_err());
    }

    #[test]
    fn an_approval_crosses_the_border_and_back() {
        let page = "<main><h1>Tea</h1><form method=post action=/buy><input name=qty type=number value=1><button>Buy now £3.00</button></form></main>";
        let url = "https://shop.example/tea";
        let (key, id) = ("07".repeat(32), "01".repeat(16));
        let seal = seal_terms(page, url, "buy_now", "{}", true, &key, &id, 10, 20).unwrap();
        let trusted = aether_core::seal::public_key(&[7; 32]);
        let check = |html: &str| -> Value {
            serde_json::from_str(&check_seal(&seal, html, url, &trusted, 15, true).unwrap())
                .unwrap()
        };
        assert_eq!(check(page)["ok"], true);
        assert_eq!(
            check(&page.replace("value=1", "value=9"))["changes"][0]["was"],
            "1"
        );
        let edited = drill_page(page, url, "buy_now", "{}", "button").unwrap();
        assert_eq!(check(&edited)["ok"], false);
        assert!(drill_page(page, url, "buy_now", "{}", "token").is_none());
        assert!(check_seal("{}", page, url, &trusted, 15, true).is_err());
        assert!(read_terms(page, url, "buy_now", "[]", true).is_err());
        assert!(
            read_terms(page, url, "buy_now", "{}", true)
                .unwrap()
                .contains("£3.00")
        );
    }

    #[test]
    fn a_page_answers_in_json() {
        let page = Page::new("<form role=search id=s><input name=q></form>", "");
        let view: Value = serde_json::from_str(&page.view(500)).unwrap();
        assert_eq!(view["fns"][0]["fn"], "search");
        let regions: Value = serde_json::from_str(&page.regions()).unwrap();
        assert_eq!(regions[0]["at"], "#s");
        assert_eq!(regions[0]["functions"][0], "search(query: string)");
        assert!(page.expand("search", 300).is_some());
        assert!(page.expand("nothing", 300).is_none());
    }
}
