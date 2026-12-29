//! The agent contract of a site: every tool its pages offer, with parameters, types and side effects.
//!
//! The contract is one JSON file to keep under version control. [`crate::semver`] compares two of them.

use crate::graph::{Effect, Param, ParamType, plain_number};
use crate::schema::unique;
use crate::text::snake;
use crate::webmcp::Candidate;
use indexmap::IndexMap;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, HashMap};

/// Types of the JSON Schema subset in use.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Type {
    String,
    Number,
    Boolean,
    Array,
    Object,
}

/// One parameter, written as JSON Schema.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Property {
    #[serde(rename = "type")]
    pub ty: Type,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub format: Option<String>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        serialize_with = "plain_number"
    )]
    pub minimum: Option<f64>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        serialize_with = "plain_number"
    )]
    pub maximum: Option<f64>,
    #[serde(default, rename = "enum", skip_serializing_if = "Option::is_none")]
    pub values: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub items: Option<Box<Property>>,
}

impl Property {
    #[must_use]
    pub const fn new(ty: Type) -> Self {
        Self {
            ty,
            description: None,
            format: None,
            minimum: None,
            maximum: None,
            values: None,
            items: None,
        }
    }

    /// The schema of a compiled parameter.
    #[must_use]
    pub fn from_param(p: &Param) -> Self {
        let mut out = Self::new(match p.ty {
            ParamType::Number => Type::Number,
            ParamType::Bool => Type::Boolean,
            ParamType::String | ParamType::Enum => Type::String,
        });
        out.minimum = p.min;
        out.maximum = p.max;
        // Only formats that JSON Schema defines.
        out.format = p.format.as_deref().and_then(|f| match f {
            "email" | "date" | "time" => Some(f.to_owned()),
            "url" => Some("uri".to_owned()),
            _ => None,
        });
        if p.ty == ParamType::Enum && !p.options.is_empty() {
            out.values = Some(p.options.clone());
        }
        if p.multiple {
            let mut list = Self::new(Type::Array);
            list.items = Some(Box::new(out));
            list
        } else {
            out
        }
    }

    /// Accepts everything that either of the two accepts. `None` when the types differ.
    fn merge(&self, other: &Self) -> Option<Self> {
        if self.ty != other.ty {
            return None;
        }
        let either = |a: Option<f64>, b: Option<f64>, pick: fn(f64, f64) -> f64| Some(pick(a?, b?));
        Some(Self {
            ty: self.ty,
            description: self
                .description
                .clone()
                .or_else(|| other.description.clone()),
            format: self.format.clone().filter(|_| self.format == other.format),
            minimum: either(self.minimum, other.minimum, f64::min),
            maximum: either(self.maximum, other.maximum, f64::max),
            values: match (&self.values, &other.values) {
                (Some(a), Some(b)) => {
                    let new = b.iter().filter(|v| !a.contains(v));
                    Some(a.iter().chain(new).cloned().collect())
                }
                _ => None,
            },
            items: match (&self.items, &other.items) {
                (Some(a), Some(b)) => Some(Box::new(a.merge(b)?)),
                _ => None,
            },
        })
    }
}

/// The input of a tool, written as JSON Schema.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Input {
    #[serde(rename = "type")]
    pub ty: Type,
    #[serde(default)]
    pub properties: IndexMap<String, Property>,
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub required: BTreeSet<String>,
}

impl Default for Input {
    fn default() -> Self {
        Self {
            ty: Type::Object,
            properties: IndexMap::new(),
            required: BTreeSet::new(),
        }
    }
}

impl Input {
    /// Accepts the calls of both. `None` when the two have other parameters or other types.
    fn merge(&self, other: &Self) -> Option<Self> {
        if self.properties.len() != other.properties.len() {
            return None;
        }
        let mut properties = IndexMap::new();
        for (name, p) in &self.properties {
            properties.insert(name.clone(), p.merge(other.properties.get(name)?)?);
        }
        Some(Self {
            ty: Type::Object,
            properties,
            required: self
                .required
                .intersection(&other.required)
                .cloned()
                .collect(),
        })
    }
}

/// One tool.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Tool {
    pub description: String,
    pub effect: Effect,
    pub input_schema: Input,
    /// Pages that offer the tool, relative to the site root.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub pages: BTreeSet<String>,
}

/// Everything a site offers to agents.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Contract {
    pub version: String,
    pub tools: BTreeMap<String, Tool>,
}

/// A contract, and the name each page uses for each of its tools.
#[derive(Debug)]
pub struct Built {
    pub contract: Contract,
    /// One entry per page, one name per candidate, in the order given.
    pub names: Vec<Vec<String>>,
}

/// Combines the tools of all pages.
///
/// Tools with the same name, effect and parameters are one tool, even when their choices differ from page
/// to page. When the parameters differ, the most common variant keeps the name and the others get the name
/// of their page added.
#[must_use]
pub fn build(version: &str, pages: &[(String, Vec<Candidate>)]) -> Built {
    struct Variant {
        tool: Tool,
        members: Vec<(usize, usize)>,
    }
    let mut by_name: BTreeMap<&str, Vec<Variant>> = BTreeMap::new();
    for (p, (path, candidates)) in pages.iter().enumerate() {
        for (c, candidate) in candidates.iter().enumerate() {
            let variants = by_name.entry(&candidate.name).or_default();
            let mut tool = candidate.tool.clone();
            tool.pages.insert(path.clone());
            let same = variants.iter_mut().find_map(|v| {
                let input = (v.tool.effect == tool.effect)
                    .then(|| v.tool.input_schema.merge(&tool.input_schema))??;
                Some((v, input))
            });
            if let Some((v, input)) = same {
                v.tool.input_schema = input;
                v.tool.pages.append(&mut tool.pages);
                v.members.push((p, c));
            } else {
                variants.push(Variant {
                    tool,
                    members: vec![(p, c)],
                });
            }
        }
    }
    let mut tools: BTreeMap<String, Tool> = BTreeMap::new();
    let mut final_names: HashMap<(usize, usize), String> = HashMap::new();
    let mut late = Vec::new();
    for (name, mut variants) in by_name {
        // Stable, so the first page decides between equally common variants.
        variants.sort_by_key(|v| std::cmp::Reverse(v.tool.pages.len()));
        for (n, v) in variants.into_iter().enumerate() {
            if n > 0 {
                late.push((name, v));
                continue;
            }
            for m in v.members {
                final_names.insert(m, name.to_owned());
            }
            tools.insert(name.to_owned(), v.tool);
        }
    }
    // Names with a page come second, so that they never take a plain name away.
    for (name, v) in late {
        let page = v.tool.pages.first().map(String::as_str).unwrap_or_default();
        let stem = page.rsplit_once('.').map_or(page, |(stem, _)| stem);
        let wanted = snake(stem, 6).map_or_else(|| name.to_owned(), |s| format!("{name}_{s}"));
        let full = unique(&wanted, |k| tools.contains_key(k));
        for m in v.members {
            final_names.insert(m, full.clone());
        }
        tools.insert(full, v.tool);
    }
    let names = pages
        .iter()
        .enumerate()
        .map(|(p, (_, candidates))| {
            (0..candidates.len())
                .map(|c| final_names.remove(&(p, c)).unwrap_or_default())
                .collect()
        })
        .collect();
    Built {
        contract: Contract {
            version: version.to_owned(),
            tools,
        },
        names,
    }
}
