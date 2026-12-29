#![allow(dead_code)]
//! Helpers shared by the fixture tests.

use std::collections::BTreeMap;
use std::path::PathBuf;

pub fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fixtures")
}

/// Every fixture page by name, in a stable order.
pub fn pages() -> BTreeMap<String, String> {
    std::fs::read_dir(root().join("pages"))
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|x| x == "html"))
        .map(|p| {
            let name = p.file_stem().unwrap().to_str().unwrap().to_owned();
            (name, std::fs::read_to_string(&p).unwrap())
        })
        .collect()
}

pub fn page(name: &str) -> String {
    std::fs::read_to_string(root().join("pages").join(format!("{name}.html"))).unwrap()
}

pub fn url(name: &str) -> String {
    format!("https://fixtures.example/{name}")
}

/// Element ids matched by a selector.
pub fn select(doc: &scraper::Html, css: &str) -> Vec<ego_tree::NodeId> {
    let parsed = scraper::Selector::parse(css).unwrap_or_else(|e| panic!("{css}: {e}"));
    doc.select(&parsed).map(|e| e.id()).collect()
}
