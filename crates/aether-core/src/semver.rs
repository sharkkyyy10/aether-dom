//! Semantic versioning for agent contracts.
//!
//! A change is breaking when a call that was correct before can fail or do something riskier now. The
//! question for a parameter is always the same: does the new type accept everything the old one did?

use crate::contract::{Contract, Input, Property, Tool};
use serde::Serialize;
use std::collections::BTreeSet;

/// Size of a change, and of a version step.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Level {
    None,
    Patch,
    Minor,
    Major,
}

/// One difference between two contracts.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Change {
    pub level: Level,
    pub tool: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub param: Option<String>,
    /// A sentence for the person who reviews the change.
    pub what: String,
}

/// The verdict on two contracts.
#[derive(Clone, Debug, Serialize)]
pub struct Report {
    /// True when the version step is at least as large as the changes demand.
    pub ok: bool,
    pub from: String,
    pub to: String,
    /// The step the changes demand.
    pub needs: Level,
    /// The step the version numbers make.
    pub declares: Level,
    /// The smallest version that would be right.
    pub next: String,
    pub changes: Vec<Change>,
}

type Version = (u64, u64, u64);

/// Reads `major.minor.patch`. A suffix such as `-beta.1` is allowed and ignored.
fn version(s: &str) -> Result<Version, String> {
    let bad = || format!("{s:?} is not a version such as 1.2.3");
    let core = s.split(['-', '+']).next().unwrap_or_default();
    let mut parts = core.split('.').map(|p| {
        let plain = !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit());
        plain.then(|| p.parse::<u64>().ok()).flatten()
    });
    let mut next = || parts.next().flatten().ok_or_else(bad);
    let found = (next()?, next()?, next()?);
    if parts.next().is_some() {
        return Err(bad());
    }
    Ok(found)
}

fn step(from: Version, to: Version) -> Level {
    if to.0 > from.0 {
        Level::Major
    } else if to.1 > from.1 {
        Level::Minor
    } else if to.2 > from.2 {
        Level::Patch
    } else {
        Level::None
    }
}

fn after(v: Version, needs: Level) -> String {
    // Before 1.0.0 a minor step may break things. That is the rule of semantic versioning itself.
    let needs = if v.0 == 0 && needs == Level::Major {
        Level::Minor
    } else {
        needs
    };
    let (a, b, c) = match needs {
        Level::None => v,
        Level::Patch => (v.0, v.1, v.2 + 1),
        Level::Minor => (v.0, v.1 + 1, 0),
        Level::Major => (v.0 + 1, 0, 0),
    };
    format!("{a}.{b}.{c}")
}

/// Compares two contracts.
///
/// # Errors
/// When a version number cannot be read, or the new one is lower than the old one.
pub fn compare(old: &Contract, new: &Contract) -> Result<Report, String> {
    let (from, to) = (version(&old.version)?, version(&new.version)?);
    if to < from {
        return Err(format!(
            "the version goes back from {} to {}",
            old.version, new.version
        ));
    }
    let mut changes = changes(old, new);
    changes.sort_by_key(|c| std::cmp::Reverse(c.level));
    let needs = changes.iter().map(|c| c.level).max().unwrap_or(Level::None);
    let declares = step(from, to);
    let enough = if from.0 == 0 && needs == Level::Major {
        Level::Minor
    } else {
        needs
    };
    Ok(Report {
        ok: declares >= enough,
        from: old.version.clone(),
        to: new.version.clone(),
        needs,
        declares,
        next: after(from, needs),
        changes,
    })
}

fn changes(old: &Contract, new: &Contract) -> Vec<Change> {
    let mut out = Vec::new();
    for (name, was) in &old.tools {
        match new.tools.get(name) {
            None => out.push(change(Level::Major, name, None, "was removed")),
            Some(now) => tool(name, was, now, &mut out),
        }
    }
    for name in new.tools.keys().filter(|n| !old.tools.contains_key(*n)) {
        out.push(change(Level::Minor, name, None, "is new"));
    }
    out
}

fn change(level: Level, tool: &str, param: Option<&str>, what: &str) -> Change {
    Change {
        level,
        tool: tool.to_owned(),
        param: param.map(str::to_owned),
        what: what.to_owned(),
    }
}

fn tool(name: &str, was: &Tool, now: &Tool, out: &mut Vec<Change>) {
    if was.effect != now.effect {
        // An agent that calls freely because a tool is harmless must hear about it when that ends.
        let level = if now.effect > was.effect {
            Level::Major
        } else {
            Level::Minor
        };
        let word = |t: &Tool| serde_json::to_value(t.effect).unwrap_or_default();
        out.push(change(
            level,
            name,
            None,
            &format!("changed its effect from {} to {}", word(was), word(now)),
        ));
    }
    params(name, &was.input_schema, &now.input_schema, out);
    if was.description != now.description {
        out.push(change(Level::Patch, name, None, "has another description"));
    }
}

fn params(tool: &str, was: &Input, now: &Input, out: &mut Vec<Change>) {
    let mut add = |level, param: &str, what: &str| out.push(change(level, tool, Some(param), what));
    for (name, old) in &was.properties {
        let Some(new) = now.properties.get(name) else {
            add(Level::Major, name, "was removed");
            continue;
        };
        match (was.required.contains(name), now.required.contains(name)) {
            (false, true) => add(Level::Major, name, "is now required"),
            (true, false) => add(Level::Minor, name, "is now optional"),
            _ => {}
        }
        if !covers(new, old) {
            add(Level::Major, name, "accepts less than before");
        } else if !covers(old, new) {
            add(Level::Minor, name, "accepts more than before");
        } else if old.description != new.description {
            add(Level::Patch, name, "has another description");
        }
    }
    for name in now
        .properties
        .keys()
        .filter(|n| !was.properties.contains_key(*n))
    {
        if now.required.contains(name) {
            add(Level::Major, name, "is new and required");
        } else {
            add(Level::Minor, name, "is new and optional");
        }
    }
}

/// True when every value that `narrow` accepts is accepted by `wide`. When a format makes the answer
/// uncertain it is `false`, so that doubt counts as breaking.
#[must_use]
pub fn covers(wide: &Property, narrow: &Property) -> bool {
    if wide.ty != narrow.ty {
        return false;
    }
    let format = wide.format.is_none() || wide.format == narrow.format;
    let low = wide
        .minimum
        .is_none_or(|w| narrow.minimum.is_some_and(|n| n >= w));
    let high = wide
        .maximum
        .is_none_or(|w| narrow.maximum.is_some_and(|n| n <= w));
    let values = wide.values.as_ref().is_none_or(|w| {
        let w: BTreeSet<&String> = w.iter().collect();
        narrow
            .values
            .as_ref()
            .is_some_and(|n| n.iter().all(|v| w.contains(v)))
    });
    let items = match (&wide.items, &narrow.items) {
        (None, _) => true,
        (Some(w), Some(n)) => covers(w, n),
        (Some(_), None) => false,
    };
    format && low && high && values && items
}
