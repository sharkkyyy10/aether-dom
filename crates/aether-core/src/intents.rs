//! Groups the elements of a page into intents.
//!
//! Detectors run from the most specific to the most general. Each one claims the elements it explains,
//! so a later detector never describes the same region twice.

use crate::extract::{Doc, Node, is_button, is_control};
use crate::graph::{Effect, Function, Intent, IntentGraph, Kind, Op, Param, ParamType, Step};
use crate::schema::{self, Group};
use crate::text::{clip, fold, has_any, is_date, is_money, is_number, snake, squeeze, words};
use indexmap::{IndexMap, IndexSet};
use serde_json::{Map, Value, json};
use std::collections::{HashMap, HashSet};

/// Longest text kept in one field, in characters.
const FIELD_CHARS: usize = 280;

struct Found {
    at: usize,
    kind: Kind,
    name: String,
    info: Map<String, Value>,
    items: Vec<Value>,
    functions: Vec<Function>,
}

impl Found {
    fn new(at: usize, kind: Kind, name: String) -> Self {
        Self {
            at,
            kind,
            name,
            info: Map::new(),
            items: Vec::new(),
            functions: Vec::new(),
        }
    }
}

struct Finder<'a> {
    /// Nodes that became menus.
    menus: HashSet<usize>,
    /// Links of every menu, to recognise the same menu again.
    menu_items: HashSet<String>,
    /// Address and parameters of every search, to recognise the same search again.
    searches: HashSet<String>,
    /// Controls and buttons that name their form with a `form` attribute.
    members: HashMap<&'a str, Vec<usize>>,
    doc: &'a Doc,
    claimed: Vec<bool>,
    found: Vec<Found>,
}

/// Builds the graph of a parsed page.
#[must_use]
pub fn graph(doc: &Doc, url: &str) -> IntentGraph {
    let mut members: HashMap<&str, Vec<usize>> = HashMap::new();
    for n in doc.nodes.iter().filter(|n| !n.attr("form").is_empty()) {
        members.entry(n.attr("form")).or_default().push(n.id);
    }
    let mut f = Finder {
        doc,
        menus: HashSet::new(),
        menu_items: HashSet::new(),
        searches: HashSet::new(),
        members,
        claimed: vec![false; doc.nodes.len()],
        found: Vec::new(),
    };
    f.forms();
    f.loose_controls();
    f.pagination();
    f.navigation();
    f.tables();
    f.lists();
    f.buttons();
    f.status();
    f.content();
    f.media();
    f.links();
    f.finish(url)
}

impl Finder<'_> {
    fn claim(&mut self, i: usize) {
        let end = self.doc.nodes[i].end;
        self.claimed[i..end].fill(true);
    }

    fn free(&self) -> Vec<usize> {
        (0..self.doc.nodes.len())
            .filter(|&i| !self.claimed[i])
            .collect()
    }

    fn finish(mut self, url: &str) -> IntentGraph {
        // Page order, with the list of leftover links at the end.
        self.found
            .sort_by_key(|f| (f.kind == Kind::Links, f.at, f.kind));
        let mut functions: Vec<Function> = Vec::new();
        let mut taken: HashSet<String> = HashSet::new();
        let mut intents = Vec::new();
        for (n, f) in self.found.into_iter().enumerate() {
            let id = format!("n{}", n + 1);
            let mut names = Vec::new();
            for mut function in f.functions {
                function.name = schema::unique(&function.name, |k| taken.contains(k));
                taken.insert(function.name.clone());
                names.push(function.name.clone());
                function.node.clone_from(&id);
                for p in function.params.values_mut() {
                    if p.of.is_some() {
                        p.of = Some(id.clone());
                    }
                }
                functions.push(function);
            }
            intents.push(Intent {
                id,
                kind: f.kind,
                name: f.name,
                at: self.doc.selector(f.at),
                functions: names,
                info: f.info,
                items: f.items,
            });
        }
        IntentGraph {
            aether: crate::VERSION.to_owned(),
            url: url.to_owned(),
            title: self.doc.title.clone(),
            lang: self.doc.lang.clone(),
            functions,
            intents,
        }
    }

    // ---- forms -------------------------------------------------------------------------------------

    fn forms(&mut self) {
        for i in self.free() {
            let n = &self.doc.nodes[i];
            let region = n.is("form") || matches!(n.role, "search" | "form");
            if !region || self.claimed[i] {
                continue;
            }
            // `<div role=search><form>` is one search, and the form is the part that can be submitted.
            let at = if n.is("form") {
                i
            } else {
                let mut inner = self.doc.under(i).filter(|x| x.is("form"));
                match (inner.next(), inner.next()) {
                    (Some(form), None) => form.id,
                    (Some(_), Some(_)) => continue,
                    _ => i,
                }
            };
            let is_search = n.role == "search";
            // A form that is only a button is handled with the buttons, where a list can fold twenty
            // "Add to cart" forms into one function.
            if let Some(group) = self.form_group(at).filter(|g| !g.controls.is_empty()) {
                self.add_group(&group, is_search);
                self.claim(i);
            }
        }
    }

    fn form_group(&self, at: usize) -> Option<Group> {
        let doc = self.doc;
        let form = &doc.nodes[at];
        let id = form.attr("id");
        let outside = self
            .members
            .get(id)
            .into_iter()
            .flatten()
            .filter(|&&n| !doc.within(n, at))
            .map(|&n| &doc.nodes[n]);
        let members: Vec<&Node> = doc.under(at).chain(outside).collect();
        let controls: Vec<usize> = members
            .iter()
            .filter(|n| is_control(n) && is_enabled(n))
            .map(|n| n.id)
            .collect();
        let buttons: Vec<usize> = members
            .iter()
            .filter(|n| is_button(n) && is_enabled(n))
            .map(|n| n.id)
            .collect();
        if controls.is_empty() && buttons.is_empty() {
            return None;
        }
        let is_form = form.is("form");
        let submit = buttons
            .iter()
            .copied()
            .find(|&b| is_form && doc.nodes[b].attr("type") != "button")
            .or_else(|| self.submit_like(&buttons));
        Some(Group {
            at,
            controls,
            submit,
            is_form,
        })
    }

    /// The button that most likely sends a group of controls: the last one whose text is not about
    /// showing or hiding something.
    fn submit_like(&self, buttons: &[usize]) -> Option<usize> {
        let named = |&&b: &&usize| {
            if is_toggle(&self.doc.nodes[b]) {
                return false;
            }
            let w = words(&self.doc.name(b));
            !w.is_empty()
                && !has_any(
                    &w,
                    &["show password", "hide password", "clear", "close", "reset"],
                )
        };
        buttons.iter().rev().find(named).or(buttons.last()).copied()
    }

    fn add_group(&mut self, group: &Group, is_search: bool) {
        let doc = self.doc;
        let kind = self.classify(group, is_search);
        let name = {
            let given = doc.given_name(group.at);
            if !given.is_empty() {
                given
            } else if kind == Kind::Search {
                schema::query_control(doc, group)
                    .map(|c| doc.name(c))
                    .unwrap_or_default()
            } else {
                let heading = doc.heading(group.at);
                if heading.is_empty() {
                    group.submit.map(|b| doc.name(b)).unwrap_or_default()
                } else {
                    heading
                }
            }
        };
        let function = schema::function(doc, kind, group);
        // Many pages carry the same search box twice, for narrow and for wide screens.
        let action = doc.nodes[group.at].attr("action");
        if kind == Kind::Search
            && !self
                .searches
                .insert(format!("{action} {:?}", function.params))
        {
            return;
        }
        let mut found = Found::new(group.at, kind, name);
        found.functions.push(function);
        self.found.push(found);
    }

    fn classify(&self, group: &Group, is_search: bool) -> Kind {
        let doc = self.doc;
        let node = &doc.nodes[group.at];
        let controls: Vec<&Node> = group.controls.iter().map(|&c| &doc.nodes[c]).collect();
        let submit = group
            .submit
            .map(|b| words(&doc.name(b)))
            .unwrap_or_default();
        let own = words(&format!(
            "{} {} {} {} {}",
            node.attr("id"),
            node.attr("class"),
            node.attr("name"),
            node.attr("data-testid"),
            node.attr("aria-label")
        ));
        let action = words(node.attr("action"));
        if controls.is_empty() {
            return if is_cart(&submit, &action, &own) {
                Kind::AddToCart
            } else {
                Kind::Action
            };
        }

        let passwords: Vec<&&Node> = controls
            .iter()
            .filter(|n| n.attr("type") == "password")
            .collect();
        if !passwords.is_empty() {
            let token = |t: &str| {
                passwords
                    .iter()
                    .any(|n| n.attr("autocomplete").split_whitespace().any(|a| a == t))
            };
            let heading = words(&doc.heading(group.at));
            let joins = [&submit, &own, &action, &heading]
                .iter()
                .any(|w| has_any(w, &JOIN));
            let has_user = controls.iter().any(|n| is_user_field(n));
            return if token("current-password") && token("new-password") || !has_user {
                Kind::FormGeneric
            } else if passwords.len() >= 2 || token("new-password") || joins {
                Kind::Signup
            } else {
                Kind::Login
            };
        }

        if is_cart(&submit, &action, &own) {
            return Kind::AddToCart;
        }

        let method = fold(node.attr("method").trim());
        let text_like = controls
            .iter()
            .filter(|n| schema::is_text_input(n) || n.is("textarea") || is_user_field(n))
            .count();
        let searches = is_search
            || controls.iter().any(|n| n.attr("type") == "search")
            || (method != "post"
                && text_like <= 2
                && controls
                    .iter()
                    .any(|n| schema::is_text_input(n) && schema::names_a_search(n)));
        let says_search = has_any(
            &submit,
            &["search", "find", "rechercher", "chercher", "recherche"],
        );
        let searches =
            searches || (says_search && method != "post" && text_like == 1 && controls.len() <= 3);
        if searches && text_like > 0 {
            return Kind::Search;
        }

        let choices_only = controls.iter().all(|n| {
            n.is("select") || matches!(n.attr("type"), "checkbox" | "radio" | "range" | "number")
        });
        let narrows = |w: &[String]| has_any(w, &NARROW);
        if choices_only && method != "post" && (submit.is_empty() || narrows(&submit)) {
            return Kind::Filter;
        }
        if choices_only && has_any(&submit, &["filter", "refine", "filtrer", "affiner"]) {
            return Kind::Filter;
        }
        Kind::FormGeneric
    }

    /// Controls without a form, as built by many script-driven interfaces.
    fn loose_controls(&mut self) {
        let doc = self.doc;
        let loose: Vec<usize> = self
            .free()
            .into_iter()
            .filter(|&i| {
                is_control(&doc.nodes[i])
                    && is_enabled(&doc.nodes[i])
                    && doc.nodes[i].attr("form").is_empty()
                    // Unnamed boxes and radio buttons drive carousels and menus.
                    && !(matches!(doc.nodes[i].attr("type"), "checkbox" | "radio")
                        && doc.given_name(i).is_empty())
            })
            .collect();
        // Claims only grow, so both answers below stay valid once found.
        let mut next_button: HashMap<usize, usize> = HashMap::new();
        let mut taken: HashSet<usize> = HashSet::new();
        let mut wide: HashMap<usize, bool> = HashMap::new();
        for &c in &loose {
            if self.claimed[c] {
                continue;
            }
            // Climb to the smallest box that also holds a button, but never to a whole page region.
            let mut at = doc.nodes[c]
                .parent
                .filter(|&p| !is_region(&doc.nodes[p]))
                .unwrap_or(c);
            for a in doc.above(c) {
                let whole = *wide.entry(a.id).or_insert_with(|| is_wide(doc, a.id));
                if is_region(a) || matches!(a.tag.as_str(), "tr" | "li") || whole {
                    break;
                }
                at = a.id;
                let next = next_button.entry(a.id).or_insert(a.id + 1);
                while *next < a.end {
                    let n = &doc.nodes[*next];
                    if is_button(n) && is_enabled(n) && !self.claimed[n.id] {
                        break;
                    }
                    *next += 1;
                }
                if *next < a.end {
                    break;
                }
            }
            if self.claimed[at] || taken.contains(&at) || doc.under(at).any(|n| self.claimed[n.id])
            {
                taken.insert(at);
                at = c;
            }
            let mut group = self.form_group(at).unwrap_or(Group {
                at,
                controls: Vec::new(),
                submit: None,
                is_form: false,
            });
            if group.controls.is_empty() {
                group.controls.push(c);
            }
            if at == c && group.submit.is_none() {
                // Without a box of its own, the control goes with the button right after it.
                group.submit = doc
                    .nodes
                    .get(doc.nodes[c].end)
                    .filter(|b| b.parent == doc.nodes[c].parent && is_button(b) && is_enabled(b))
                    .filter(|b| !is_toggle(b) && !self.claimed[b.id])
                    .map(|b| b.id);
            }
            self.add_group(&group, false);
            self.claim(at);
            if let Some(b) = group.submit {
                self.claim(b);
            }
        }
    }

    // ---- pagination and navigation -----------------------------------------------------------------

    fn pagination(&mut self) {
        let doc = self.doc;
        let mut only_turns: HashMap<usize, bool> = HashMap::new();
        let mut taken: HashSet<usize> = HashSet::new();
        for i in self.free() {
            let n = &doc.nodes[i];
            if self.claimed[i] || !is_pressable(n) || page_turn(doc, n).is_none() {
                continue;
            }
            let marked = doc.above(i).take(5).find(|a| {
                a.tag != "body" && a.tag != "main" && {
                    let mut w = a.tokens();
                    w.extend(words(a.attr("aria-label")));
                    has_any(&w, &["pagination", "pager", "pages", "paginator", "paging"])
                }
            });
            let parent = doc.above(i).next().filter(|p| {
                !matches!(p.tag.as_str(), "body" | "main" | "section" | "article")
                    && *only_turns.entry(p.id).or_insert_with(|| {
                        doc.under(p.id).filter(|x| is_pressable(x)).all(|x| {
                            page_turn(doc, x).is_some()
                                || is_number(&doc.name(x.id))
                                || !is_enabled(x)
                        })
                    })
            });
            let at = marked.or(parent).map_or(i, |a| a.id);
            if taken.contains(&at) || doc.under(at).any(|x| self.claimed[x.id]) {
                taken.insert(at);
                continue;
            }
            self.add_pager(at);
            self.claim(at);
        }
    }

    fn add_pager(&mut self, at: usize) {
        let doc = self.doc;
        let mut found = Found::new(at, Kind::Paginate, doc.given_name(at));
        let presses: Vec<&Node> = std::iter::once(&doc.nodes[at])
            .chain(doc.under(at))
            .filter(|n| is_pressable(n) && is_enabled(n))
            .collect();
        for n in &presses {
            let Some(turn) = page_turn(doc, n) else {
                continue;
            };
            if found.functions.iter().any(|f| f.name == turn) {
                continue;
            }
            found
                .functions
                .push(press(turn, Effect::Read, &doc.selector(n.id)));
        }
        let mut pages: IndexSet<String> = IndexSet::new();
        for n in &presses {
            let name = doc.name(n.id);
            if name.bytes().all(|b| b.is_ascii_digit()) && !name.is_empty() {
                pages.insert(name);
            }
        }
        if pages.len() > 1 {
            let mut page = Param::new(ParamType::Enum);
            page.required = true;
            page.options = pages.into_iter().collect();
            found.functions.push(Function {
                name: "go_to_page".into(),
                node: String::new(),
                effect: Effect::Read,
                params: IndexMap::from([("page".to_owned(), page)]),
                steps: vec![Step::new(Op::ClickText, &doc.selector(at)).with_param("page")],
            });
        }
        if !found.functions.is_empty() {
            self.found.push(found);
        }
    }

    fn navigation(&mut self) {
        let doc = self.doc;
        for i in self.free() {
            let n = &doc.nodes[i];
            if self.claimed[i] || n.role != "navigation" {
                continue;
            }
            self.add_menu(i, 1);
        }
        // Headers, footers and menus that were not marked up as navigation. The innermost match wins.
        for i in self.free().into_iter().rev() {
            let n = &doc.nodes[i];
            let landmark = matches!(n.tag.as_str(), "header" | "footer")
                && !doc
                    .above(i)
                    .any(|a| matches!(a.tag.as_str(), "article" | "main" | "section"));
            let looks = matches!(n.tag.as_str(), "div" | "ul")
                && looks_like_menu(n)
                && self.mostly_links(i);
            if !(landmark || looks) || self.claimed[i] || doc.under(i).any(|x| self.is_menu(x.id)) {
                continue;
            }
            self.add_menu(i, 2);
        }
    }

    /// True when most of the text under a node is link text.
    fn mostly_links(&self, i: usize) -> bool {
        let doc = self.doc;
        let links: usize = doc
            .under(i)
            .filter(|n| is_link(n))
            .map(|n| doc.text(n.id).chars().count())
            .sum();
        links * 10 >= doc.text(i).chars().count() * 6
    }

    fn is_menu(&self, i: usize) -> bool {
        self.menus.contains(&i)
    }

    fn add_menu(&mut self, at: usize, least: usize) {
        let doc = self.doc;
        let mut items = Vec::new();
        let mut names = HashSet::new();
        for n in doc.under(at).filter(|n| is_link(n) && !self.claimed[n.id]) {
            let name = doc.name(n.id);
            if !name.is_empty() && names.insert(fold(&name)) {
                items.push(json!({ "name": name, "url": n.attr("href") }));
            }
        }
        let back_to_top = |i: &Value| i["url"].as_str().is_some_and(|u| u.starts_with('#'));
        if items.len() < least || (items.len() == 1 && back_to_top(&items[0])) {
            return;
        }
        if !self
            .menu_items
            .insert(Value::from(items.clone()).to_string())
        {
            // The same menu again, for another screen width.
            self.claim(at);
            return;
        }
        let n = &doc.nodes[at];
        let given = doc.given_name(at);
        let name = if given.is_empty() {
            let id = Some(n.attr("id"))
                .filter(|v| crate::selector::is_stable(v))
                .map(|v| words(v).join(" "));
            match n.tag.as_str() {
                "header" => "Header".into(),
                "footer" => "Footer".into(),
                _ => Some(doc.heading(at))
                    .filter(|h| !h.is_empty())
                    .or_else(|| id.filter(|v| !v.is_empty()))
                    .unwrap_or_else(|| "Menu".into()),
            }
        } else {
            given
        };
        let mut to = Param::new(ParamType::String);
        to.required = true;
        to.of = Some(String::new());
        let short = snake(&name, 3).unwrap_or_else(|| "menu".into());
        let mut found = Found::new(at, Kind::Navigate, name);
        found.functions.push(Function {
            name: format!("open_{short}"),
            node: String::new(),
            effect: Effect::Read,
            params: IndexMap::from([("to".to_owned(), to)]),
            steps: vec![Step::new(Op::ClickText, &doc.selector(at)).with_param("to")],
        });
        found.items = items;
        self.found.push(found);
        // Only the links are explained. A cart counter or a button in the same bar is still open.
        for x in doc
            .under(at)
            .filter(|n| is_link(n))
            .map(|n| n.id)
            .collect::<Vec<_>>()
        {
            self.claimed[x] = true;
        }
        self.claimed[at] = true;
        self.menus.insert(at);
    }

    // ---- tables and lists --------------------------------------------------------------------------

    fn tables(&mut self) {
        let doc = self.doc;
        for i in self.free() {
            let t = &doc.nodes[i];
            if self.claimed[i] || !t.is("table") || matches!(t.role, "none" | "presentation") {
                continue;
            }
            // A table that holds a table or a form is there for layout.
            if doc.under(i).any(|n| n.is("table") || n.is("form")) {
                continue;
            }
            let rows: Vec<Vec<&Node>> = doc
                .under(i)
                .filter(|n| n.is("tr"))
                .map(|r| {
                    doc.children(r.id)
                        .filter(|c| c.is("td") || c.is("th"))
                        .collect()
                })
                .filter(|cells: &Vec<&Node>| !cells.is_empty())
                .collect();
            let cell = |c: &&Node| doc.short(c.id, FIELD_CHARS);
            let pairs = rows.len() > 1
                && rows
                    .iter()
                    .all(|r| r.len() == 2 && r[0].is("th") && r[1].is("td"));
            let (titles, body): (Vec<String>, &[Vec<&Node>]) = if pairs {
                // Every row is a fact: a heading and its value.
                (vec!["Name".into(), "Value".into()], &rows)
            } else {
                let Some((head, body)) = rows.split_first() else {
                    continue;
                };
                let labelled = head.iter().all(|c| c.is("th") || in_thead(doc, c));
                if head.len() < 2 || body.is_empty() || !labelled {
                    continue;
                }
                (head.iter().map(cell).collect(), body)
            };
            let body: Vec<Vec<String>> =
                body.iter().map(|r| r.iter().map(cell).collect()).collect();
            let mut columns = Map::new();
            for (n, title) in titles.iter().enumerate() {
                let title = if title.is_empty() {
                    format!("column {}", n + 1)
                } else {
                    title.clone()
                };
                let key = schema::unique(&title, |k| columns.contains_key(k));
                let kind = value_type(body.iter().filter_map(|r| r.get(n)).map(String::as_str));
                columns.insert(key, json!(kind));
            }
            let name = {
                let given = doc.given_name(i);
                if given.is_empty() {
                    doc.heading(i)
                } else {
                    given
                }
            };
            let mut found = Found::new(i, Kind::Table, name);
            found.info.insert("rows".into(), json!(body.len()));
            found.info.insert("columns".into(), Value::Object(columns));
            found.items = body.into_iter().map(|r| json!(r)).collect();
            self.found.push(found);
            self.claim(i);
        }
    }

    fn lists(&mut self) {
        let doc = self.doc;
        for i in self.free() {
            let c = &doc.nodes[i];
            if self.claimed[i]
                || matches!(
                    c.tag.as_str(),
                    "html" | "p" | "table" | "tr" | "select" | "svg"
                )
            {
                continue;
            }
            // A menu already lists its links.
            if doc.above(i).any(|a| self.is_menu(a.id)) {
                continue;
            }
            let Some(items) = self.repeated(i) else {
                continue;
            };
            // Long entries are sections of an article. Counting stops as soon as that is clear.
            let most = 600 * items.len() + items.len();
            let chars = items
                .iter()
                .scan(0, |sum, &n| {
                    (*sum <= most).then(|| {
                        *sum += doc.short(n, most).chars().count();
                        *sum
                    })
                })
                .last()
                .unwrap_or(0);
            if chars >= most {
                continue;
            }
            let entries: Vec<Map<String, Value>> = items.iter().map(|&n| self.entry(n)).collect();
            let rich = entries.iter().filter(|e| e.len() >= 2).count();

            // Bare links side by side say no more than the link list does.
            let only_links = entries
                .iter()
                .all(|e| e.len() <= 2 && e.contains_key("url"));
            let bare = only_links
                && (items.len() < 5
                    || (!matches!(c.role, "list" | "feed")
                        && items.iter().all(|&n| is_link(&doc.nodes[n]))));
            if rich * 2 < items.len() || bare {
                continue;
            }
            let mut fields: IndexMap<String, Vec<&str>> = IndexMap::new();
            for e in &entries {
                for (k, v) in e {
                    fields
                        .entry(k.clone())
                        .or_default()
                        .push(v.as_str().unwrap_or_default());
                }
            }
            let shape: Map<String, Value> = fields
                .iter()
                .filter(|(_, v)| v.len() * 2 >= entries.len())
                .map(|(k, v)| {
                    let kind = if k == "url" {
                        "url"
                    } else {
                        value_type(v.iter().copied())
                    };
                    (k.clone(), json!(kind))
                })
                .collect();
            let mut found = Found::new(i, Kind::List, doc.given_name(i));
            found.info.insert("count".into(), json!(entries.len()));
            found.info.insert("fields".into(), Value::Object(shape));
            for (label, inner) in self.item_buttons(&items) {
                let own = &doc.nodes[inner.1];
                let is_cart = is_cart(&words(&label), &[], &own.tokens());
                let group = Group {
                    at: inner.1,
                    controls: Vec::new(),
                    submit: Some(inner.1),
                    is_form: false,
                };
                let kind = if is_cart {
                    Kind::AddToCart
                } else {
                    Kind::Action
                };
                let mut item = Param::new(ParamType::String);
                item.required = true;
                item.of = Some(String::new());
                let mut step = Step::new(Op::ClickInItem, &doc.selector(i)).with_param("item");
                step.inner = Some(inner.0);
                let function = Function {
                    name: if is_cart {
                        "add_to_cart".into()
                    } else {
                        schema::action_name(doc, &group)
                    },
                    node: String::new(),
                    effect: schema::effect(doc, kind, &group),
                    params: IndexMap::from([("item".to_owned(), item)]),
                    steps: vec![step],
                };
                if is_cart {
                    let mut cart = Found::new(i, Kind::AddToCart, label);
                    cart.functions.push(function);
                    self.found.push(cart);
                } else {
                    found.functions.push(function);
                }
            }
            found.items = entries.into_iter().map(Value::Object).collect();
            self.found.push(found);
            // Links that an entry does not mention stay open for the link list.
            let kept: Vec<usize> = items
                .iter()
                .flat_map(|&n| {
                    std::iter::once(&doc.nodes[n])
                        .chain(doc.under(n))
                        .filter(|x| is_link(x))
                        .skip(1)
                })
                .map(|x| x.id)
                .collect();
            self.claim(i);
            for k in kept {
                self.claimed[k] = false;
            }
        }
    }

    /// At least three children of `i` that look alike.
    fn repeated(&self, i: usize) -> Option<Vec<usize>> {
        let doc = self.doc;
        let mut groups: IndexMap<String, Vec<usize>> = IndexMap::new();
        if doc.nodes[i].is("dl") {
            // Terms are read together with their descriptions.
            let entries: Vec<usize> = doc
                .children(i)
                .filter(|c| c.is("dd"))
                .map(|c| c.id)
                .collect();
            return (entries.len() >= 3).then_some(entries);
        }
        for c in doc.children(i) {
            let skip = matches!(
                c.tag.as_str(),
                "p" | "h1"
                    | "h2"
                    | "h3"
                    | "h4"
                    | "h5"
                    | "h6"
                    | "pre"
                    | "br"
                    | "hr"
                    | "img"
                    | "option"
                    | "dt"
                    | "dd"
                    | "label"
                    | "form"
                    | "fieldset"
                    | "header"
                    | "footer"
                    | "nav"
                    | "main"
                    | "table"
                    | "button"
                    | "input"
                    | "span"
                    | "b"
                    | "strong"
                    | "em"
                    | "i"
                    | "code"
                    | "td"
                    | "th"
                    | "svg"
                    | "source"
                    | "small"
                    | "font"
                    | "blockquote"
                    | "figure"
                    | "video"
            ) || (matches!(c.tag.as_str(), "section" | "tr")
                && c.attr("class").is_empty());
            if skip || self.claimed[c.id] {
                continue;
            }
            let mut class: Vec<&str> = c
                .attr("class")
                .split_whitespace()
                .filter(|t| {
                    !t.contains("--")
                        && !t.chars().any(|c| c.is_ascii_digit())
                        && !matches!(
                            *t,
                            "active" | "first" | "last" | "selected" | "current" | "odd" | "even"
                        )
                })
                .collect();
            class.sort_unstable();
            let shape = if class.is_empty() {
                doc.children(c.id)
                    .next()
                    .map(|n| n.tag.clone())
                    .unwrap_or_default()
            } else {
                class.join(".")
            };
            groups
                .entry(format!("{}|{shape}", c.tag))
                .or_default()
                .push(c.id);
        }
        let mut best: Option<Vec<usize>> = None;
        for g in groups.into_values() {
            if g.len() >= 3 && best.as_ref().is_none_or(|b| g.len() > b.len()) {
                best = Some(g);
            }
        }
        best
    }

    /// The fields of one list entry.
    fn entry(&self, item: usize) -> Map<String, Value> {
        let doc = self.doc;
        let mut out = Map::new();
        let links = || {
            std::iter::once(&doc.nodes[item])
                .chain(doc.under(item))
                .filter(|n| is_link(n))
        };
        // The first link that says something. A bare icon, such as a vote arrow, comes last.
        let url = links()
            .find(|n| doc.name(n.id).chars().any(char::is_alphabetic))
            .or_else(|| links().next())
            .map(|n| n.attr("href").trim().to_owned());
        let mut first_key = None;
        if doc.nodes[item].is("dd") {
            // The nearest term before this description. Looking back a little is enough: a term with dozens
            // of descriptions is not a list of facts.
            let parent = doc.nodes[item].parent;
            let before = |i: usize| {
                let last = &doc.nodes[i.checked_sub(1)?];
                std::iter::once(last)
                    .chain(doc.above(last.id))
                    .find(|n| n.parent == parent)
            };
            let term = std::iter::successors(before(item), |n| before(n.id))
                .take(64)
                .find(|n| n.is("dt"));
            if let Some(term) = term {
                out.insert("title".into(), json!(doc.short(term.id, FIELD_CHARS)));
            }
        }
        let mut has_text = None;
        let mut i = item;
        while i < doc.nodes[item].end {
            let n = &doc.nodes[i];
            if is_button(n) || is_control(n) {
                i = n.end;
                continue;
            }
            if n.is("img")
                && !n.attr("alt").trim().is_empty()
                && !*has_text.get_or_insert_with(|| doc.under(item).any(|t| t.own_text > 0))
            {
                out.entry("title")
                    .or_insert_with(|| json!(clip(&squeeze(n.attr("alt")), FIELD_CHARS)));
            }
            if !is_text_block(doc, i) {
                i += 1;
                continue;
            }
            let text = doc.short(i, FIELD_CHARS);
            i = n.end;
            if text.is_empty() || out.len() >= 8 {
                continue;
            }
            let key = field_name(doc, n, &text, &out);
            if out.values().any(|v| v.as_str() == Some(text.as_str())) {
                continue;
            }
            let key = schema::unique(&key, |k| out.contains_key(k));
            if text.chars().any(char::is_alphabetic) {
                first_key.get_or_insert_with(|| key.clone());
            }
            out.insert(key, json!(text));
        }
        // Every entry gets a title, because functions address entries by title.
        if !out.contains_key("title")
            && let Some(first) = first_key
        {
            out = out
                .into_iter()
                .map(|(k, v)| (if k == first { "title".into() } else { k }, v))
                .collect();
        }
        if let Some(url) = url {
            out.insert("url".into(), json!(url));
        }
        out
    }

    /// Buttons that at least half of the entries have, with a selector relative to the entry.
    fn item_buttons(&self, items: &[usize]) -> Vec<(String, (String, usize))> {
        let doc = self.doc;
        let mut seen: IndexMap<String, Vec<(usize, usize)>> = IndexMap::new();
        for &item in items {
            for b in doc
                .under(item)
                .filter(|n| is_button(n) && is_enabled(n) && !is_toggle(n))
            {
                let name = doc.name(b.id);
                if !name.is_empty() && !is_chrome(&words(&name)) {
                    seen.entry(name).or_default().push((item, b.id));
                }
            }
        }
        seen.into_iter()
            .filter(|(_, hits)| hits.len() * 2 >= items.len())
            .filter_map(|(name, hits)| {
                let (item, button) = *hits.first()?;
                let b = &doc.nodes[button];
                let tag = &b.tag;
                let mut options = Vec::new();
                if !b.attr("aria-label").is_empty() {
                    options.push(format!(
                        "{tag}[aria-label={}]",
                        crate::selector::quote(b.attr("aria-label"))
                    ));
                }
                options.extend(
                    b.attr("class")
                        .split_whitespace()
                        .filter(|c| {
                            c.bytes()
                                .all(|x| x.is_ascii_alphanumeric() || x == b'-' || x == b'_')
                        })
                        .filter(|c| c.starts_with(|x: char| x.is_ascii_alphabetic()))
                        .map(|c| format!("{tag}.{c}")),
                );
                options.push(tag.clone());
                let hits_in = |css: &str, item: usize| -> usize {
                    let Ok(parsed) = scraper::Selector::parse(css) else {
                        return 0;
                    };
                    let Some(node) = doc.html.tree.get(doc.nodes[item].dom) else {
                        return 0;
                    };
                    scraper::ElementRef::wrap(node).map_or(0, |e| e.select(&parsed).count())
                };
                let inner = options.into_iter().find(|css| hits_in(css, item) == 1)?;
                Some((name, (inner, button)))
            })
            .collect()
    }

    // ---- buttons, live regions, text, media, links -------------------------------------------------

    fn buttons(&mut self) {
        let doc = self.doc;
        for i in self.free() {
            let n = &doc.nodes[i];
            if self.claimed[i] || !is_enabled(n) || !(is_button(n) || is_link(n)) {
                continue;
            }
            let name = doc.name(i);
            let own = words(&format!("{} {}", n.attr("id"), n.attr("data-testid")));
            let cart = is_cart(&words(&name), &[], &own);
            // A toggle opens a menu; it does nothing an agent could call.
            let toggle =
                is_toggle(n) || n.role == "tab" || n.is("summary") || is_chrome(&words(&name));
            // A headline inside a button is text, not the name of an action.
            let wordy = words(&name).len() > 6;
            if name.is_empty() || (!cart && (toggle || wordy)) || !(is_button(n) || cart) {
                continue;
            }
            // Inside a form that has nothing else, pressing the button submits the form.
            let form = doc
                .above(i)
                .find(|a| a.is("form"))
                .filter(|_| n.attr("type") != "button");
            let group = Group {
                at: form.map_or(i, |f| f.id),
                controls: Vec::new(),
                submit: Some(i),
                is_form: form.is_some(),
            };
            let kind = if cart { Kind::AddToCart } else { Kind::Action };
            let mut found = Found::new(group.at, kind, name);
            found.functions.push(schema::function(doc, kind, &group));
            self.found.push(found);
            self.claim(group.at);
        }
    }

    fn status(&mut self) {
        let doc = self.doc;
        let mut told: HashSet<usize> = self
            .found
            .iter()
            .filter(|f| !matches!(f.kind, Kind::Navigate | Kind::FormGeneric))
            .map(|f| f.at)
            .collect();
        for i in 0..doc.nodes.len() {
            let n = &doc.nodes[i];
            let live = matches!(n.role, "status" | "alert")
                || matches!(n.attr("aria-live"), "polite" | "assertive");
            let inside = live && doc.above(i).any(|a| told.contains(&a.id));
            let text = if live && !inside {
                doc.short(i, FIELD_CHARS)
            } else {
                String::new()
            };
            if text.is_empty() {
                continue;
            }
            let given = doc.given_name(i);
            let name = if given.is_empty() {
                Some(n.attr("id"))
                    .filter(|v| crate::selector::is_stable(v))
                    .map(|v| words(v).join(" "))
                    .unwrap_or_default()
            } else {
                given
            };
            let mut found = Found::new(i, Kind::Status, name);
            found.info.insert("text".into(), json!(text));
            self.found.push(found);
            told.insert(i);
            self.claim(i);
        }
    }

    /// Text blocks of a region that no other intent explains.
    fn blocks(&self, region: usize) -> Vec<(usize, &'static str, String)> {
        let doc = self.doc;
        let mut out = Vec::new();
        let mut i = region + 1;
        while i < doc.nodes[region].end {
            let n = &doc.nodes[i];
            let form = self.claimed[i] && !is_link(n);
            let pressed = is_button(n) && words(&doc.name(i)).len() <= 6;
            if form || pressed || is_control(n) {
                // Menus claim themselves and their links but leave the rest open.
                i = if self.is_menu(i) { i + 1 } else { n.end };
                continue;
            }
            if is_text_block(doc, i) {
                let kind = if n.role == "heading" {
                    "h"
                } else if n.is("pre") {
                    "code"
                } else if n.is("li") {
                    "li"
                } else {
                    "p"
                };
                let text = doc.text(i);
                if !text.is_empty() {
                    out.push((i, kind, text));
                }
                i = n.end;
                continue;
            }
            if n.own_text > 0 {
                let own = own_text(doc, i);
                if !own.is_empty() {
                    out.push((i, if n.is("li") { "li" } else { "p" }, own));
                }
            }
            i += 1;
        }
        out
    }

    fn content(&mut self) {
        let doc = self.doc;
        let find = |test: &dyn Fn(&Node) -> bool| -> Vec<usize> {
            doc.nodes
                .iter()
                .filter(|n| test(n) && !self.claimed[n.id])
                .map(|n| n.id)
                .collect()
        };
        let mains = find(&|n| n.role == "main");
        let articles = find(&|n| n.is("article"));
        let region = match (mains.first(), articles.as_slice()) {
            (Some(&m), [a]) if doc.within(*a, m) && self.prose(*a) * 10 >= self.prose(m) * 6 => {
                Some(*a)
            }
            (Some(&m), _) => Some(m),
            (None, [a]) => Some(*a),
            (None, _) => self.densest(),
        };
        let Some(region) = region else { return };
        if self.prose(region) < 120 {
            return;
        }
        let blocks = self.blocks(region);
        let mut info = Map::new();
        let title = blocks
            .iter()
            .find(|(i, k, _)| *k == "h" && doc.nodes[*i].is("h1"))
            .or_else(|| blocks.iter().find(|(_, k, _)| *k == "h"))
            .map_or_else(|| doc.title.clone(), |b| b.2.clone());
        info.insert("title".into(), json!(clip(&title, FIELD_CHARS)));
        let lead: Vec<&str> = blocks
            .iter()
            .filter(|(_, k, t)| *k == "p" && is_prose(t))
            .map(|b| b.2.as_str())
            .collect();
        info.insert("lead".into(), json!(clip(&lead.join(" "), FIELD_CHARS)));
        let outline: Vec<String> = blocks
            .iter()
            .filter(|(i, k, t)| *k == "h" && !doc.nodes[*i].is("h1") && *t != title)
            .take(8)
            .map(|b| clip(&b.2, 60))
            .collect();
        if !outline.is_empty() {
            info.insert("outline".into(), json!(outline));
        }
        let mut found = Found::new(region, Kind::Content, String::new());
        found.info = info;
        for (_, kind, text) in blocks {
            for part in chunks(&text) {
                found.items.push(json!({ kind: part }));
            }
        }
        self.found.push(found);
    }

    /// Characters of running text under a node that nothing else explains.
    fn prose(&self, region: usize) -> usize {
        self.blocks(region)
            .iter()
            .filter(|(_, k, t)| matches!(*k, "p" | "li") && is_prose(t))
            .map(|(_, _, t)| t.chars().count())
            .sum()
    }

    /// The element that directly holds the most running text, for pages without `main` or `article`.
    fn densest(&self) -> Option<usize> {
        let doc = self.doc;
        let mut score: IndexMap<usize, usize> = IndexMap::new();
        for (i, kind, text) in self.blocks(0) {
            if !matches!(kind, "p" | "li") || !is_prose(&text) {
                continue;
            }
            let own = !is_text_block(doc, i);
            let parent = if own {
                Some(i)
            } else {
                doc.above(i)
                    .find(|a| !matches!(a.tag.as_str(), "ul" | "ol" | "li" | "blockquote" | "font"))
                    .map(|a| a.id)
            };
            if let Some(p) = parent {
                *score.entry(p).or_default() += text.chars().count();
            }
        }
        // `max_by_key` keeps the last maximum; reversing makes it the first in document order.
        score
            .into_iter()
            .rev()
            .max_by_key(|&(_, s)| s)
            .map(|(i, _)| i)
    }

    fn media(&mut self) {
        let doc = self.doc;
        let region = doc
            .nodes
            .iter()
            .find(|n| n.role == "main")
            .map_or(0, |n| n.id);
        let mut items = Vec::new();
        let mut at = Vec::new();
        for n in doc
            .nodes
            .iter()
            .filter(|n| doc.within(n.id, region) && !self.claimed[n.id])
        {
            let (key, text) = match n.tag.as_str() {
                "img" => ("image", squeeze(n.attr("alt"))),
                "video" | "audio" => ("video", doc.given_name(n.id)),
                _ => continue,
            };
            if doc
                .above(n.id)
                .any(|a| self.claimed[a.id] || matches!(a.tag.as_str(), "header" | "footer"))
            {
                continue;
            }
            if !text.is_empty() {
                items.push(json!({ key: clip(&text, FIELD_CHARS) }));
                at.push(n.id);
            }
        }
        let Some(&first) = at.first() else { return };
        let mut found = Found::new(
            if at.len() == 1 { first } else { region },
            Kind::Media,
            String::new(),
        );
        found.items = items;
        self.found.push(found);
    }

    /// Every link that is not part of a menu, a pager or a list entry, so that none is lost.
    fn links(&mut self) {
        let doc = self.doc;
        let mut told = vec![false; doc.nodes.len()];
        let mut end = 0;
        let mut regions: Vec<usize> = self
            .found
            .iter()
            .filter(|f| {
                matches!(
                    f.kind,
                    Kind::Navigate | Kind::Paginate | Kind::List | Kind::AddToCart
                )
            })
            .map(|f| f.at)
            .collect();
        regions.sort_unstable();
        for at in regions {
            // Regions nest or stay apart, so only the part after the last one is new.
            let stop = doc.nodes[at].end;
            if stop > end {
                told[at.max(end)..stop].fill(true);
                end = stop;
            }
        }
        let mut seen: HashSet<(String, String)> = HashSet::new();
        let mut items = Vec::new();
        for n in doc.nodes.iter().filter(|n| is_link(n)) {
            let explained = self.claimed[n.id] && told[n.id];
            let name = doc.name(n.id);
            let url = n.attr("href").trim().to_owned();
            if !explained
                && !name.is_empty()
                && !url.starts_with('#')
                && seen.insert((name.clone(), url.clone()))
            {
                items.push(json!({ "name": name, "url": url }));
            }
        }
        if items.is_empty() {
            return;
        }
        let body = doc.nodes.iter().find(|n| n.is("body")).map_or(0, |n| n.id);
        let mut found = Found::new(body, Kind::Links, "Other links".into());
        found.items = items;
        self.found.push(found);
    }
}

const JOIN: [&str; 14] = [
    "sign up",
    "signup",
    "register",
    "registration",
    "create account",
    "create your account",
    "create an account",
    "join",
    "get started",
    "inscription",
    "s inscrire",
    "creer un compte",
    "creer mon compte",
    "new account",
];

const NARROW: [&str; 19] = [
    "filter",
    "apply",
    "refine",
    "sort",
    "update",
    "show",
    "view",
    "see",
    "go",
    "ok",
    "filtrer",
    "appliquer",
    "trier",
    "affiner",
    "afficher",
    "voir",
    "search",
    "results",
    "rechercher",
];

const CART: [&str; 12] = [
    "add to cart",
    "add to basket",
    "add to bag",
    "add to trolley",
    "add to my cart",
    "add to my bag",
    "add item to cart",
    "ajouter au panier",
    "ajouter a mon panier",
    "mettre au panier",
    "addtocart",
    "add all to cart",
];

/// First words of buttons that only rearrange the interface.
const CHROME: [&str; 26] = [
    "toggle",
    "menu",
    "open",
    "close",
    "hide",
    "show",
    "expand",
    "collapse",
    "more",
    "dismiss",
    "minimize",
    "maximize",
    "copy",
    "skip",
    "scroll",
    "back to top",
    "move",
    "previous slide",
    "next slide",
    "play",
    "pause",
    "ouvrir",
    "fermer",
    "afficher",
    "masquer",
    "copier",
];

fn is_chrome(name: &[String]) -> bool {
    CHROME.iter().any(|c| {
        let n = c.split(' ').count();
        name.len() >= n && has_any(&name[..n], &[c])
    })
}

fn is_region(n: &Node) -> bool {
    matches!(
        n.tag.as_str(),
        "main" | "body" | "html" | "section" | "article"
    )
}

/// True for a box that holds parts of the page beyond one group of controls, such as the root element
/// of a script-driven interface.
fn is_wide(doc: &Doc, i: usize) -> bool {
    let part = |n: &Node| {
        matches!(
            n.tag.as_str(),
            "main" | "nav" | "header" | "footer" | "article" | "table"
        )
    };
    doc.under(i).any(part) || doc.short(i, 600).chars().count() == 600
}

/// Opens or closes something, by its own declaration.
fn is_toggle(n: &Node) -> bool {
    n.has("aria-expanded") || n.has("aria-haspopup")
}

/// A class or id that ends in a menu word, as in `main-nav`. Parts of a component, as in
/// `step-nav__panel`, do not count.
fn looks_like_menu(n: &Node) -> bool {
    n.attr("class")
        .split_whitespace()
        .chain([n.attr("id")])
        .filter(|t| !t.contains("__"))
        .any(|t| {
            words(t).last().is_some_and(|w| {
                matches!(
                    w.as_str(),
                    "nav" | "navbar" | "navigation" | "menu" | "footer" | "header"
                )
            })
        })
}

fn is_cart(text: &[String], action: &[String], own: &[String]) -> bool {
    has_any(text, &CART)
        || has_any(
            own,
            &[
                "add to cart",
                "add to basket",
                "add to bag",
                "addtocart",
                "ajout panier",
            ],
        )
        || has_any(
            action,
            &[
                "cart add",
                "add to cart",
                "basket add",
                "bag add",
                "panier ajout",
                "panier ajouter",
            ],
        )
}

fn is_user_field(n: &Node) -> bool {
    n.is("input")
        && (n.attr("type") == "email"
            || n.attr("autocomplete")
                .split_whitespace()
                .any(|t| matches!(t, "username" | "email"))
            || (schema::is_text_input(n)
                && has_any(
                    &words(&format!(
                        "{} {} {}",
                        n.attr("name"),
                        n.attr("id"),
                        n.attr("placeholder")
                    )),
                    &[
                        "user",
                        "username",
                        "email",
                        "login",
                        "account",
                        "identifier",
                        "userid",
                        "courriel",
                        "identifiant",
                        "mail",
                        "utilisateur",
                        "phone",
                        "handle",
                    ],
                )))
}

fn is_enabled(n: &Node) -> bool {
    !n.has("disabled") && !n.has("readonly") && n.attr("aria-disabled") != "true"
}

fn is_link(n: &Node) -> bool {
    (n.is("a") || n.is("area")) && {
        let href = n.attr("href").trim();
        !href.is_empty()
            && !href
                .get(..11)
                .is_some_and(|p| p.eq_ignore_ascii_case("javascript:"))
    }
}

fn is_pressable(n: &Node) -> bool {
    is_link(n) || is_button(n)
}

/// The function a paging link or button stands for.
fn page_turn(doc: &Doc, n: &Node) -> Option<&'static str> {
    let rel = n.attr("rel");
    if rel.split_whitespace().any(|r| r == "next") {
        return Some("next_page");
    }
    if rel.split_whitespace().any(|r| r == "prev") {
        return Some("previous_page");
    }
    let text = words(&doc.name(n.id)).join(" ");
    match text.as_str() {
        "next" | "next page" | "suivant" | "suivante" | "page suivante" | "older"
        | "older posts" => Some("next_page"),
        "previous" | "prev" | "previous page" | "precedent" | "precedente" | "page precedente"
        | "newer" | "newer posts" => Some("previous_page"),
        "load more" | "show more" | "show more results" | "more results" | "voir plus"
        | "afficher plus" | "charger plus" | "load more results" => Some("load_more"),
        _ => None,
    }
}

fn press(name: &str, effect: Effect, selector: &str) -> Function {
    Function {
        name: name.to_owned(),
        node: String::new(),
        effect,
        params: IndexMap::new(),
        steps: vec![Step::new(Op::Click, selector)],
    }
}

fn in_thead(doc: &Doc, cell: &Node) -> bool {
    doc.above(cell.id).take(2).any(|a| a.is("thead"))
}

/// The type at least four in five values share, ignoring blanks.
fn value_type<'a>(values: impl Iterator<Item = &'a str>) -> &'static str {
    let mut counts: HashMap<&'static str, usize> = HashMap::new();
    let mut total = 0;
    for v in values.filter(|v| !matches!(v.trim(), "" | "-" | "–" | "—" | "n/a" | "N/A")) {
        total += 1;
        let kind = if is_money(v) {
            "money"
        } else if is_date(v) {
            "date"
        } else if is_number(v) {
            "number"
        } else {
            "text"
        };
        *counts.entry(kind).or_default() += 1;
    }
    ["money", "date", "number"]
        .into_iter()
        .find(|k| total > 0 && counts.get(k).copied().unwrap_or(0) * 5 >= total * 4)
        .unwrap_or("text")
}

/// True when a node has text and holds nothing but inline elements.
pub(crate) fn is_text_block(doc: &Doc, i: usize) -> bool {
    let inline = |n: &Node| {
        matches!(
            n.tag.as_str(),
            "a" | "abbr"
                | "b"
                | "bdi"
                | "bdo"
                | "br"
                | "cite"
                | "code"
                | "data"
                | "del"
                | "dfn"
                | "em"
                | "font"
                | "i"
                | "ins"
                | "kbd"
                | "mark"
                | "q"
                | "s"
                | "samp"
                | "small"
                | "span"
                | "strong"
                | "sub"
                | "sup"
                | "time"
                | "tt"
                | "u"
                | "var"
                | "wbr"
        )
    };
    let n = &doc.nodes[i];
    // Inline siblings under a link or a span are separate facts, as in `<a><img><span>name</span></a>`.
    if inline(n) && n.own_text == 0 && doc.under(i).nth(1).is_some() {
        return false;
    }
    (n.own_text > 0 || doc.under(i).any(|x| x.own_text > 0))
        && doc.under(i).all(|x| inline(x) && !is_button(x))
        && (n.own_text > 0
            || !matches!(
                n.tag.as_str(),
                "div" | "li" | "section" | "article" | "ul" | "ol"
            ))
}

fn own_text(doc: &Doc, i: usize) -> String {
    let text: Vec<String> = doc
        .html
        .tree
        .get(doc.nodes[i].dom)
        .map(|n| {
            n.children()
                .filter_map(|c| c.value().as_text().map(|t| t.to_string()))
                .collect()
        })
        .unwrap_or_default();
    squeeze(&text.join(" "))
}

fn is_prose(t: &str) -> bool {
    t.chars().count() >= 40
}

/// A field key for a piece of an entry, from its markup or from what it looks like.
pub(crate) fn field_name(doc: &Doc, n: &Node, text: &str, out: &Map<String, Value>) -> String {
    let wrapper = doc
        .above(n.id)
        .next()
        .filter(|p| doc.children(p.id).nth(1).is_none());
    let prop = Some(n.attr("itemprop"))
        .filter(|p| !p.is_empty())
        .or_else(|| wrapper.map(|p| p.attr("itemprop")))
        .unwrap_or_default();
    if !prop.is_empty() {
        return match prop {
            "name" | "headline" => "title".into(),
            p => snake(p, 2).unwrap_or_else(|| "text".into()),
        };
    }
    let heading = n.role == "heading" || doc.above(n.id).take(1).any(|a| a.role == "heading");
    if heading && !out.contains_key("title") {
        return "title".into();
    }
    if n.is("time") || is_date(text) {
        return "date".into();
    }
    if is_money(text) {
        return "price".into();
    }
    // A link after two other facts is a detail, such as a tag, and not what the entry is called.
    let link = is_link(n) || doc.above(n.id).take(1).any(is_link);
    if link && !out.contains_key("title") && out.len() < 2 {
        return "title".into();
    }
    n.attr("class")
        .split_whitespace()
        .find_map(class_field)
        .unwrap_or_else(|| "text".to_owned())
}

/// A readable field name hidden in a class, as in `product__rating` or `author`.
fn class_field(class: &str) -> Option<String> {
    const STYLING: [&str; 30] = [
        "text",
        "font",
        "flex",
        "grid",
        "css",
        "col",
        "row",
        "inline",
        "block",
        "hidden",
        "rounded",
        "border",
        "shadow",
        "items",
        "justify",
        "truncate",
        "uppercase",
        "italic",
        "underline",
        "relative",
        "absolute",
        "leading",
        "tracking",
        "whitespace",
        "space",
        "mt",
        "mb",
        "px",
        "py",
        "sr",
    ];
    let last = class.rsplit("__").next().unwrap_or(class);
    if !last
        .chars()
        .all(|c| c.is_ascii_alphabetic() || c == '-' || c == '_')
    {
        return None;
    }
    let first = last.split(['-', '_']).next().unwrap_or_default();
    if last.len() < 3 || STYLING.contains(&first) {
        return None;
    }
    snake(last, 2)
}

/// Cuts long text into pieces of at most 280 characters, at sentence or word ends, losing nothing.
fn chunks(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut rest = text;
    while let Some((limit, _)) = rest.char_indices().nth(FIELD_CHARS) {
        let head = &rest[..limit];
        let cut = head
            .rfind(". ")
            .map(|p| p + 1)
            .filter(|&p| p * 2 > limit)
            .or_else(|| head.rfind(' '))
            .filter(|&p| p > 0)
            .unwrap_or(limit);
        out.push(rest[..cut].trim().to_owned());
        rest = rest[cut..].trim_start();
    }
    if !rest.is_empty() {
        out.push(rest.to_owned());
    }
    out
}
