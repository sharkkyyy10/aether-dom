//! Migrations for agents: what became of the tools and parameters that a new contract no longer has.
//!
//! A tool counts as renamed when a new one takes the same parameters and says the same about itself. When
//! two candidates fit equally well, or when an old call could not work on the new tool, it counts as
//! removed. A wrong alias is worse than a missing one.

use crate::contract::{Contract, Input, Property, Tool};
use crate::semver::{Level, compare};
use crate::text::words;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, HashSet};

/// Least similarity of two tools that count as one.
const SAME_TOOL: f64 = 0.8;
/// Least similarity of two parameters that count as one.
const SAME_PARAM: f64 = 0.6;
/// Versions kept in a published history.
pub const KEPT: usize = 10;

/// How to turn calls for an old version into calls for a new one.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Migrations {
    /// Old tool name to new tool name.
    #[serde(default)]
    pub rename: BTreeMap<String, String>,
    /// For each tool, by its new name: old parameter name to new parameter name.
    #[serde(default)]
    pub param_map: BTreeMap<String, BTreeMap<String, String>>,
    /// Tools without a successor.
    #[serde(default)]
    pub removed: Vec<String>,
    /// The version that needs these migrations.
    pub since: String,
}

/// Works out the migrations between two contracts.
#[must_use]
pub fn migrations(old: &Contract, new: &Contract) -> Migrations {
    let gone: Vec<(&String, &Tool)> = missing(&old.tools, &new.tools);
    let fresh: Vec<(&String, &Tool)> = missing(&new.tools, &old.tools);
    let rename: BTreeMap<String, String> = pairs(&gone, &fresh, SAME_TOOL, |(a, was), (b, now)| {
        tool_similarity(a, was, b, now)
    })
    .into_iter()
    .map(|(a, b)| (gone[a].0.clone(), fresh[b].0.clone()))
    .collect();
    let mut out = Migrations {
        since: new.version.clone(),
        ..Migrations::default()
    };
    for (name, was) in &old.tools {
        let now_name = rename.get(name).unwrap_or(name);
        let Some(now) = new.tools.get(now_name) else {
            out.removed.push(name.clone());
            continue;
        };
        let map = param_map(&was.input_schema, &now.input_schema);
        if !map.is_empty() {
            out.param_map.insert(now_name.clone(), map);
        }
    }
    out.rename = rename;
    out
}

fn missing<'a>(
    from: &'a BTreeMap<String, Tool>,
    other: &BTreeMap<String, Tool>,
) -> Vec<(&'a String, &'a Tool)> {
    from.iter()
        .filter(|(name, _)| !other.contains_key(*name))
        .collect()
}

/// Pairs that prefer each other over everybody else. Ties are left alone.
fn pairs<A, B>(
    left: &[A],
    right: &[B],
    least: f64,
    score: impl Fn(&A, &B) -> f64,
) -> Vec<(usize, usize)> {
    let table: Vec<Vec<f64>> = left
        .iter()
        .map(|a| right.iter().map(|b| score(a, b)).collect())
        .collect();
    let mut out = Vec::new();
    for (a, row) in table.iter().enumerate() {
        for (b, &s) in row.iter().enumerate() {
            let best_in_row = row.iter().enumerate().all(|(i, &o)| i == b || o < s);
            let best_in_column = table.iter().enumerate().all(|(i, r)| i == a || r[b] < s);
            if s >= least && best_in_row && best_in_column {
                out.push((a, b));
            }
        }
    }
    out
}

fn param_map(was: &Input, now: &Input) -> BTreeMap<String, String> {
    let gone: Vec<(&String, &Property)> = was
        .properties
        .iter()
        .filter(|(n, _)| !now.properties.contains_key(*n))
        .collect();
    let fresh: Vec<(&String, &Property)> = now
        .properties
        .iter()
        .filter(|(n, _)| !was.properties.contains_key(*n))
        .collect();
    pairs(&gone, &fresh, SAME_PARAM, |(a, was), (b, now)| {
        param_similarity(a, was, b, now)
    })
    .into_iter()
    .map(|(a, b)| (gone[a].0.clone(), fresh[b].0.clone()))
    .collect()
}

fn param_similarity(a: &str, was: &Property, b: &str, now: &Property) -> f64 {
    let list = |p: &Property| p.items.as_ref().map(|i| i.ty);
    if was.ty != now.ty || list(was) != list(now) {
        return 0.0;
    }
    let label = overlap(
        &tokens(was.description.as_deref().unwrap_or(a)),
        &tokens(now.description.as_deref().unwrap_or(b)),
    );
    // `q` and `query`, `max` and `max_price`.
    let short = a.starts_with(b) || b.starts_with(a);
    let name = overlap(&tokens(a), &tokens(b)).max(if short { 0.7 } else { 0.0 });
    label.max(name)
}

/// Half parameters, half wording.
fn tool_similarity(a: &str, was: &Tool, b: &str, now: &Tool) -> f64 {
    // An old call must not do something riskier under its new name.
    if now.effect > was.effect {
        return 0.0;
    }
    let (from, to) = (&was.input_schema, &now.input_schema);
    let map = param_map(from, to);
    let kept: BTreeSet<&String> = from
        .properties
        .keys()
        .map(|n| map.get(n).unwrap_or(n))
        .filter(|n| to.properties.contains_key(*n))
        .collect();
    // What the new tool demands has to be something that old calls always send.
    let sent: HashSet<&String> = from
        .required
        .iter()
        .map(|n| map.get(n).unwrap_or(n))
        .collect();
    if !to.required.iter().all(|n| sent.contains(n)) {
        return 0.0;
    }
    let label = overlap(&tokens(&was.description), &tokens(&now.description))
        .max(overlap(&tokens(a), &tokens(b)));
    let most = from.properties.len().max(to.properties.len());
    if most == 0 {
        // Two buttons without parameters have nothing but their wording in common.
        return label;
    }
    #[allow(clippy::cast_precision_loss)] // Parameter counts are small.
    let schema = kept.len() as f64 / most as f64;
    f64::midpoint(schema, label)
}

/// Words without version marks such as `v1`.
fn tokens(s: &str) -> BTreeSet<String> {
    let version = |w: &str| {
        w.strip_prefix('v')
            .unwrap_or(w)
            .bytes()
            .all(|b| b.is_ascii_digit())
    };
    words(s).into_iter().filter(|w| !version(w)).collect()
}

/// Share of words two texts have in common, from 0 to 1.
#[allow(clippy::cast_precision_loss)] // Word counts are small.
fn overlap(a: &BTreeSet<String>, b: &BTreeSet<String>) -> f64 {
    let total = a.len() + b.len();
    if total == 0 {
        return 0.0;
    }
    2.0 * a.intersection(b).count() as f64 / total as f64
}

/// One published version.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Release {
    #[serde(flatten)]
    pub contract: Contract,
    /// From the version before this one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub migrations: Option<Migrations>,
}

/// The file for `/.well-known/agent-contract.json`: the current contract, and earlier ones with the
/// migrations between them, newest first. It reads as a plain contract too.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Published {
    #[serde(flatten)]
    pub current: Release,
    #[serde(default)]
    pub history: Vec<Release>,
}

/// Adds a version to a published history. The same version again replaces the current one.
///
/// # Errors
/// When the version number goes back, or its step is too small for the changes.
pub fn publish(before: Option<Published>, contract: Contract) -> Result<Published, String> {
    let Some(before) = before else {
        return Ok(Published {
            current: Release {
                contract,
                migrations: None,
            },
            history: Vec::new(),
        });
    };
    let mut history = before.history;
    let previous = if before.current.contract.version == contract.version {
        history.first().map(|r| r.contract.clone())
    } else {
        let previous = before.current.contract.clone();
        history.insert(0, before.current);
        Some(previous)
    };
    let migrations = match &previous {
        None => None,
        Some(previous) => {
            let report = compare(previous, &contract)?;
            if !report.ok {
                return Err(format!(
                    "the changes since {} need version {} or later",
                    previous.version, report.next
                ));
            }
            (report.needs == Level::Major).then(|| migrations(previous, &contract))
        }
    };
    history.truncate(KEPT - 1);
    Ok(Published {
        current: Release {
            contract,
            migrations,
        },
        history,
    })
}
