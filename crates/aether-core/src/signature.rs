//! Template signatures and the compiled-site cache.
//!
//! Pages built from the same template have nearly the same tag structure. A SimHash of that structure
//! recognises them, so a site's functions and fields are compiled once and later pages send only what
//! is different.

use crate::extract::Doc;
use crate::graph::{Function, IntentGraph, Kind};
use crate::intents::{field_name, is_text_block};
use crate::schema::unique;
use crate::serialize::{more, param};
use crate::text::{clip, snake};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use std::collections::{BTreeMap, HashSet};
use url::Url;
use xxhash_rust::xxh3::xxh3_64;

/// Pages at most this many bits apart share a template.
pub const MAX_DISTANCE: u32 = 6;
/// Deepest level that counts towards the signature.
const DEPTH: usize = 6;
/// Fields remembered per template.
const MAX_FIELDS: usize = 40;

/// Structure hash of a cleaned page: a 64-bit SimHash over (depth, tag, role and class tokens).
///
/// Repeats count logarithmically, so a list with 40 entries looks like one with 20.
#[must_use]
pub fn simhash(doc: &Doc) -> u64 {
    let base = doc
        .nodes
        .iter()
        .find(|n| n.is("body"))
        .map_or(0, |n| n.depth);
    let mut counts: BTreeMap<String, u32> = BTreeMap::new();
    for n in doc
        .nodes
        .iter()
        .filter(|n| n.depth >= base && n.depth - base <= DEPTH)
    {
        let mut tokens: Vec<&str> = n
            .attr("class")
            .split_whitespace()
            .chain(n.attr("role").split_whitespace())
            .filter(|t| !t.chars().any(|c| c.is_ascii_digit()))
            .collect();
        tokens.sort_unstable();
        tokens.dedup();
        *counts
            .entry(format!("{}|{}|{}", n.depth - base, n.tag, tokens.join(" ")))
            .or_insert(0) += 1;
    }
    let mut buckets = [0i64; 64];
    for (feature, count) in counts {
        let hash = xxh3_64(feature.as_bytes());
        let weight = i64::from(1 + count.ilog2());
        for (bit, bucket) in buckets.iter_mut().enumerate() {
            *bucket += if hash >> bit & 1 == 1 {
                weight
            } else {
                -weight
            };
        }
    }
    buckets
        .iter()
        .enumerate()
        .fold(0, |out, (bit, &b)| if b > 0 { out | 1 << bit } else { out })
}

/// Number of differing bits.
#[must_use]
pub const fn distance(a: u64, b: u64) -> u32 {
    (a ^ b).count_ones()
}

/// Origin and path pattern of an address: `/p/blue-mug-42` becomes `/p/*`.
#[must_use]
pub fn url_pattern(url: &str) -> Option<(String, String)> {
    let url = Url::parse(url).ok()?;
    let origin = url.origin();
    if !origin.is_tuple() {
        return None;
    }
    let parts: Vec<&str> = url
        .path_segments()?
        .map(|s| {
            let varies = s
                .chars()
                .any(|c| c.is_ascii_digit() || matches!(c, '-' | '_' | '%'));
            if varies || s.len() > 24 { "*" } else { s }
        })
        .collect();
    Some((
        origin.ascii_serialization(),
        format!("/{}", parts.join("/")),
    ))
}

/// A value that every page of a template has.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Field {
    pub name: String,
    /// Selector of the element that holds the value.
    pub at: String,
    /// The value on the page the template was compiled from.
    pub sample: String,
    /// True once a page had a different value.
    #[serde(default)]
    pub varies: bool,
}

/// Everything learned from the first page of a template.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Template {
    pub id: String,
    pub url_pattern: String,
    /// [`simhash`] as 16 hex digits.
    pub simhash: String,
    /// The page the template was compiled from; `aether verify` fetches it again.
    pub fixture: String,
    pub fields: Vec<Field>,
    pub functions: Vec<Function>,
}

impl Template {
    fn hash(&self) -> u64 {
        u64::from_str_radix(&self.simhash, 16).unwrap_or_default()
    }

    /// Compiles a template from one page.
    #[must_use]
    pub fn compile(id: String, url_pattern: String, doc: &Doc, graph: &IntentGraph) -> Self {
        Self {
            id,
            url_pattern,
            simhash: format!("{:016x}", simhash(doc)),
            fixture: graph.url.clone(),
            fields: fields(doc, graph),
            functions: graph.functions.clone(),
        }
    }

    /// The data of a later page: values that differ from the sample, lists and tables, and any change to
    /// the functions. Fields that equal the sample are only named, under `same`.
    pub fn read(&mut self, doc: &Doc, graph: &IntentGraph) -> Value {
        let mut data = Map::new();
        let mut same = Vec::new();
        for f in &mut self.fields {
            let Some(now) = value_at(doc, &f.at) else {
                continue;
            };
            f.varies |= now != f.sample;
            if f.varies {
                data.insert(f.name.clone(), json!(now));
            } else {
                same.push(f.name.clone());
            }
        }
        for i in &graph.intents {
            match i.kind {
                Kind::List | Kind::Table => {
                    let base = snake(&i.name, 3).unwrap_or_else(|| i.kind.as_str().to_owned());
                    let shown = i.items.len().min(10);
                    let mut items = i.items[..shown].to_vec();
                    if shown < i.items.len() {
                        items.push(more(i.items.len() - shown, &i.id, shown));
                    }
                    data.insert(unique(&base, |k| data.contains_key(k)), Value::Array(items));
                }
                Kind::Content => {
                    let lead = i
                        .info
                        .get("lead")
                        .and_then(Value::as_str)
                        .unwrap_or_default();
                    let known = data
                        .values()
                        .filter_map(Value::as_str)
                        .any(|v| v.contains(lead));
                    if !lead.is_empty() && !known {
                        data.insert(unique("lead", |k| data.contains_key(k)), json!(lead));
                    }
                    let covered = i
                        .items
                        .iter()
                        .filter_map(Value::as_object)
                        .flat_map(Map::values)
                        .all(|v| {
                            v.as_str().is_some_and(|t| {
                                data.values()
                                    .filter_map(Value::as_str)
                                    .any(|d| d.contains(t))
                            })
                        });
                    if !covered {
                        data.insert(
                            unique("text", |k| data.contains_key(k)),
                            more(i.items.len(), &i.id, 0),
                        );
                    }
                }
                _ => {}
            }
        }
        let mut out = Map::from_iter([
            ("template".to_owned(), json!(self.id)),
            ("data".to_owned(), Value::Object(data)),
        ]);
        if !same.is_empty() {
            out.insert("same".into(), json!(same));
        }
        let changes = self.function_changes(graph);
        if !changes.is_empty() {
            out.insert("fns".into(), Value::Object(changes));
        }
        Value::Object(out)
    }

    /// Functions that differ from the template: `null` when gone, the parameters that differ otherwise.
    #[must_use]
    pub fn function_changes(&self, graph: &IntentGraph) -> Map<String, Value> {
        let mut out = Map::new();
        for f in &self.functions {
            let Some(now) = graph.functions.iter().find(|g| g.name == f.name) else {
                out.insert(f.name.clone(), Value::Null);
                continue;
            };
            let mut params = Map::new();
            for (k, p) in &now.params {
                let mut was = f.params.get(k).cloned();
                if let Some(w) = &mut was {
                    // Node ids are positions, and defaults are page data.
                    w.of.clone_from(&p.of);
                    w.default.clone_from(&p.default);
                }
                if was.as_ref() != Some(p) {
                    params.insert(k.clone(), param(&f.name, k, p));
                }
            }
            for k in f.params.keys().filter(|k| !now.params.contains_key(*k)) {
                params.insert(k.clone(), Value::Null);
            }
            if !params.is_empty() {
                out.insert(f.name.clone(), Value::Object(params));
            }
        }
        for f in graph
            .functions
            .iter()
            .filter(|g| !self.functions.iter().any(|f| f.name == g.name))
        {
            out.insert(
                f.name.clone(),
                json!({ "new": crate::serialize::signature(f) }),
            );
        }
        out
    }
}

/// Compiled templates of one origin.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SiteCache {
    pub origin: String,
    pub templates: Vec<Template>,
}

/// Compiled templates of every site seen so far.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Sites {
    pub sites: Vec<SiteCache>,
}

impl Sites {
    /// Returns the page's data when its template is known. Otherwise compiles the template, remembers
    /// it and returns `None`.
    pub fn visit(&mut self, doc: &Doc, graph: &IntentGraph) -> Option<Value> {
        let (origin, pattern) = url_pattern(&graph.url)?;
        let hash = simhash(doc);
        let at = self
            .sites
            .iter()
            .position(|s| s.origin == origin)
            .unwrap_or_else(|| {
                self.sites.push(SiteCache {
                    origin,
                    templates: Vec::new(),
                });
                self.sites.len() - 1
            });
        let templates = &mut self.sites[at].templates;
        let known = templates
            .iter_mut()
            .filter(|t| t.url_pattern == pattern && distance(t.hash(), hash) <= MAX_DISTANCE)
            .min_by_key(|t| distance(t.hash(), hash));
        if let Some(t) = known {
            return Some(t.read(doc, graph));
        }
        let id = format!("t{}", templates.len() + 1);
        templates.push(Template::compile(id, pattern, doc, graph));
        None
    }
}

fn value_at(doc: &Doc, css: &str) -> Option<String> {
    let parsed = scraper::Selector::parse(css).ok()?;
    let dom = doc.html.select(&parsed).next()?.id();
    let node = doc.nodes.iter().find(|n| n.dom == dom)?;
    Some(clip(&doc.text(node.id), 280)).filter(|t| !t.is_empty())
}

/// Named single values in the main region: headings, prices, dates and anything with a telling class or
/// `itemprop`. Running text, lists, tables and forms are covered by their own intents.
fn fields(doc: &Doc, graph: &IntentGraph) -> Vec<Field> {
    let region = doc
        .nodes
        .iter()
        .find(|n| n.role == "main")
        .or_else(|| doc.nodes.iter().find(|n| n.is("body")));
    let Some(region) = region else {
        return Vec::new();
    };
    let owned: HashSet<_> = graph
        .intents
        .iter()
        .filter(|i| {
            !matches!(
                i.kind,
                Kind::Content | Kind::Links | Kind::Media | Kind::Status
            )
        })
        .filter_map(|i| scraper::Selector::parse(&i.at).ok())
        .filter_map(|s| doc.html.select(&s).next().map(|e| e.id()))
        .collect();
    let mut out: Vec<Field> = Vec::new();
    let mut named = Map::new();
    let mut i = region.id + 1;
    while i < region.end && out.len() < MAX_FIELDS {
        let n = &doc.nodes[i];
        if owned.contains(&n.dom) || matches!(n.tag.as_str(), "nav" | "header" | "footer") {
            i = n.end;
            continue;
        }
        if !is_text_block(doc, i) {
            i += 1;
            continue;
        }
        let text = clip(&doc.text(i), 280);
        let name = if n.is("h1") {
            "title".to_owned()
        } else {
            field_name(doc, n, &text, &named)
        };
        // `text` means that nothing in the markup says what this is.
        if name != "text" && !text.is_empty() && !(n.role == "heading" && !n.is("h1")) {
            let name = unique(&name, |k| named.contains_key(k));
            named.insert(name.clone(), json!(text));
            out.push(Field {
                name,
                at: doc.selector(i),
                sample: text,
                varies: false,
            });
        }
        i = n.end;
    }
    out
}
