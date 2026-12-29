//! `aether contract` and `aether diff-contract`.

use crate::annotate::{compile, sources};
use crate::store;
use aether_core::contract::Contract;
use aether_core::migrate::{Migrations, Published, migrations, publish};
use aether_core::semver::{Report, compare};
use std::fmt::Write as _;
use std::path::Path;

/// Builds the contract of a folder of pages.
pub fn build(root: &Path, version: &str) -> Result<Contract, String> {
    Ok(compile(version, &sources(root)?).1.contract)
}

fn load(path: &Path) -> Result<Contract, String> {
    serde_json::from_value(store::read_json(path)?)
        .map_err(|e| format!("{} is not an agent contract: {e}", path.display()))
}

pub fn diff(old: &Path, new: &Path) -> Result<(Report, Migrations), String> {
    let (old, new) = (load(old)?, load(new)?);
    Ok((compare(&old, &new)?, migrations(&old, &new)))
}

/// Adds a version to the history file, which is created when it does not exist yet.
pub fn publish_to(path: &Path, contract: Contract) -> Result<(), String> {
    let before: Option<Published> = if path.exists() {
        let value = store::read_json(path)?;
        Some(
            serde_json::from_value(value)
                .map_err(|e| format!("{} is not an agent contract: {e}", path.display()))?,
        )
    } else {
        None
    };
    let file = publish(before, contract)?;
    store::write_json(
        path,
        &serde_json::to_value(file).map_err(|e| e.to_string())?,
    )
}

/// What agents have to change, for a person.
pub fn advice(m: &Migrations) -> String {
    let mut out = String::new();
    for (old, new) in &m.rename {
        let _ = writeln!(out, "Agents can call {new} instead of {old}.");
    }
    for (tool, map) in &m.param_map {
        for (old, new) in map {
            let _ = writeln!(out, "In {tool}, {old} is now called {new}.");
        }
    }
    out
}

/// The report for a person, as printed in a build log.
pub fn text(r: &Report) -> String {
    let word = |l| {
        serde_json::to_value(l)
            .ok()
            .and_then(|v| v.as_str().map(str::to_owned))
            .unwrap_or_default()
    };
    let mut out = String::new();
    for c in &r.changes {
        let param = c.param.as_ref().map_or(String::new(), |p| format!(".{p}"));
        let _ = writeln!(out, "{:<6} {}{param} {}", word(c.level), c.tool, c.what);
    }
    let _ = if r.changes.is_empty() {
        writeln!(out, "No changes.")
    } else if r.ok {
        writeln!(out, "{} to {} is enough for these changes.", r.from, r.to)
    } else {
        writeln!(
            out,
            "These changes need version {} or later, and the new contract says {}.",
            r.next, r.to
        )
    };
    out
}
