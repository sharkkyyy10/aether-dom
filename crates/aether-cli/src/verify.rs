//! `aether verify`: fetches the pages that templates were compiled from and reports what drifted.

use crate::fetch::{Fetcher, Limits};
use aether_core::extract::Doc;
use aether_core::intents::graph;
use aether_core::signature::{MAX_DISTANCE, Sites, Template, distance, simhash};
use serde_json::{Value, json};

/// Checks every template. A template whose page changed is compiled again in place.
///
/// Returns one report per template and whether all of them still held.
pub fn verify(sites: &mut Sites) -> Result<(Vec<Value>, bool), String> {
    let mut fetcher = Fetcher::new(Limits::default())?;
    let mut reports = Vec::new();
    let mut good = true;
    for site in &mut sites.sites {
        for t in &mut site.templates {
            let page = match fetcher.get(&t.fixture) {
                Ok(page) => page,
                Err(e) => {
                    good = false;
                    reports.push(json!({ "url": t.fixture, "template": t.id, "status": "unreachable", "why": e }));
                    continue;
                }
            };
            let doc = Doc::parse(&page.html);
            let now = graph(&doc, &t.fixture);
            let before = u64::from_str_radix(&t.simhash, 16).unwrap_or_default();
            let bits = distance(before, simhash(&doc));
            let broken = broken_selectors(&doc, t);
            let changes = t.function_changes(&now);
            let drifted = bits > MAX_DISTANCE || !broken.is_empty() || !changes.is_empty();
            let mut report = json!({
                "url": t.fixture,
                "template": t.id,
                "status": if drifted { "recompiled" } else { "ok" },
                "distance": bits,
            });
            if drifted {
                good = false;
                report["fns"] = Value::Object(changes);
                report["broken"] = json!(broken);
                *t = Template::compile(t.id.clone(), t.url_pattern.clone(), &doc, &now);
            }
            reports.push(report);
        }
    }
    Ok((reports, good))
}

/// Targets of compiled steps that no longer match exactly one element.
fn broken_selectors(doc: &Doc, t: &Template) -> Vec<String> {
    let mut out: Vec<String> = t
        .functions
        .iter()
        .flat_map(|f| &f.steps)
        .map(|s| s.selector().to_owned())
        .filter(|css| doc.count(css) != 1)
        .collect();
    out.sort_unstable();
    out.dedup();
    out
}
