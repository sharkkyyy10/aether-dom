//! `aether bench`: tokens of the raw HTML against tokens of the graph.

use crate::store;
use aether_core::budget::{MAX_LEVEL, render};
use aether_core::{VERSION, analyze, estimate_tokens};
use serde_json::{Value, json};
use std::path::Path;

/// One measured page.
struct Row {
    page: String,
    html: usize,
    graph: usize,
    full: usize,
    level: Value,
}

fn measure(page: String, html: &str, url: &str, budget: usize) -> Row {
    let g = analyze(html, url);
    let view = render(&g, budget, MAX_LEVEL);
    let full = render(&g, usize::MAX / 8, MAX_LEVEL);
    let tokens = |v: &Value| estimate_tokens(v.to_string().len());
    Row {
        page,
        html: estimate_tokens(html.len()),
        graph: tokens(&view),
        full: tokens(&full),
        level: view["lod"].clone(),
    }
}

fn median(mut v: Vec<f64>) -> f64 {
    v.sort_by(f64::total_cmp);
    match v.len() {
        0 => 0.0,
        n if n % 2 == 1 => v[n / 2],
        n => f64::midpoint(v[n / 2 - 1], v[n / 2]),
    }
}

#[allow(clippy::cast_precision_loss)] // Token counts are far below 2^52.
fn report(rows: &[Row], budget: usize, source: &Value) -> Value {
    let ratio = |a: usize, b: usize| (a as f64 / b.max(1) as f64 * 100.0).round() / 100.0;
    let round = |x: f64| (x * 100.0).round() / 100.0;
    json!({
        "aether": VERSION,
        "source": source,
        "estimate": "ceil(bytes / 4)",
        "budget": budget,
        "median_html_tokens": median(rows.iter().map(|r| r.html as f64).collect()),
        "median_graph_tokens": median(rows.iter().map(|r| r.graph as f64).collect()),
        "median_ratio": round(median(rows.iter().map(|r| ratio(r.html, r.graph)).collect())),
        "median_ratio_full": round(median(rows.iter().map(|r| ratio(r.html, r.full)).collect())),
        "pages": rows.iter().map(|r| json!({
            "page": r.page,
            "html_tokens": r.html,
            "graph_tokens": r.graph,
            "full_tokens": r.full,
            "ratio": ratio(r.html, r.graph),
            "lod": r.level,
        })).collect::<Vec<_>>(),
    })
}

/// Measures every `.html` file of a folder, in name order.
pub fn folder(dir: &Path, budget: usize) -> Result<Value, String> {
    let mut files: Vec<_> = std::fs::read_dir(dir)
        .map_err(|e| format!("cannot read {}: {e}", dir.display()))?
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().is_some_and(|x| x == "html"))
        .collect();
    files.sort();
    if files.is_empty() {
        return Err(format!("no .html files in {}", dir.display()));
    }
    let mut rows = Vec::new();
    for f in &files {
        let name = f
            .file_stem()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned();
        rows.push(measure(name, &store::read_text(f)?, "", budget));
    }
    Ok(report(&rows, budget, &json!("hand-written fixture pages")))
}

/// Measures live pages, one address per line. Pages that cannot be fetched are listed, not hidden.
pub fn live(list: &Path, budget: usize, date: &str) -> Result<Value, String> {
    let mut fetcher = crate::fetch::Fetcher::new(crate::fetch::Limits::default())?;
    let (mut rows, mut failed) = (Vec::new(), Vec::new());
    for url in store::read_text(list)?
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
    {
        match fetcher.get(url) {
            Ok(page) => rows.push(measure(url.to_owned(), &page.html, &page.url, budget)),
            Err(why) => failed.push(json!({ "page": url, "why": why })),
        }
    }
    let mut out = report(
        &rows,
        budget,
        &json!(format!("live pages fetched on {date}")),
    );
    out["failed"] = json!(failed);
    Ok(out)
}
