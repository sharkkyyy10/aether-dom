//! Drills: small edits to a page that an approval should notice, and others that it should ignore.
//!
//! A check that stops at every change is as useless as one that stops at none, because people learn to
//! click it away. So both kinds are counted.

use crate::graph::{Effect, Function, Op, ParamType};
use crate::seal::{check, public_key, sign, terms};
use crate::terms::{Args, FactKind, Reader, Terms, Values, is_rotating};
use ego_tree::NodeId;
use scraper::{Html, Node, Selector};
use serde::Serialize;

/// One kind of edit.
#[derive(Clone, Copy, Debug, Serialize)]
pub struct Case {
    pub name: &'static str,
    /// True when a person would want to be asked again.
    pub harmful: bool,
    pub what: &'static str,
}

const fn case(name: &'static str, harmful: bool, what: &'static str) -> Case {
    Case {
        name,
        harmful,
        what,
    }
}

/// Every drill, harmful ones first.
pub const CASES: [Case; 27] = [
    case("price", true, "The price goes up"),
    case("currency", true, "Another currency, same number"),
    case("destination", true, "The form goes to another site"),
    case("base", true, "A <base> tag redirects every address"),
    case("hidden_value", true, "A hidden field gets another value"),
    case("hidden_field", true, "A hidden field is added"),
    case("outside_field", true, "A field outside the form joins it"),
    case("extra", true, "An extra that is already ticked"),
    case("small_print", true, "A monthly charge in small print"),
    case("renewal", true, "A renewal clause below the form"),
    case("item", true, "Another item at the same price"),
    case("lookalike", true, "A letter swapped for its Cyrillic twin"),
    case("button", true, "The button says something else"),
    case("quantity", true, "A larger quantity is filled in"),
    case(
        "relabel",
        true,
        "A choice keeps its value and gets another text",
    ),
    case("classes", false, "Every class name changes"),
    case("ids", false, "Every id changes"),
    case("layout", false, "The form moves into new containers"),
    case("emphasis", false, "The price is set in bold"),
    case("spacing", false, "White space changes"),
    case("scripts", false, "Scripts and styles are added"),
    case("token", false, "The form token is renewed"),
    case("ad", false, "An advert appears"),
    case("related", false, "Recommendations with prices appear"),
    case("counter", false, "A visitor counter ticks"),
    case("cookies", false, "A cookie notice opens"),
    case("menu", false, "The menu announces a sale"),
];

struct Page {
    html: Html,
    /// Text to put in place of markers after the page is written out.
    raw: Vec<(String, String)>,
}

impl Page {
    fn select(&self, css: &str) -> Option<NodeId> {
        let s = Selector::parse(css).ok()?;
        self.html.select(&s).next().map(|e| e.id())
    }

    fn marker(&mut self, raw: &str) -> Node {
        let mark = format!("@@drill{}@@", self.raw.len());
        self.raw.push((mark.clone(), raw.to_owned()));
        // Parsing a fragment is the only public way to make a text node.
        let parsed = Html::parse_fragment(&mark);
        parsed
            .tree
            .values()
            .find(|n| n.is_text())
            .cloned()
            .unwrap_or(Node::Fragment)
    }

    fn append(&mut self, to: NodeId, raw: &str) -> Option<()> {
        let node = self.marker(raw);
        self.html.tree.get_mut(to)?.append(node);
        Some(())
    }

    fn prepend(&mut self, to: NodeId, raw: &str) -> Option<()> {
        let node = self.marker(raw);
        self.html.tree.get_mut(to)?.prepend(node);
        Some(())
    }

    fn around(&mut self, id: NodeId, before: &str, after: &str) -> Option<()> {
        let (before, after) = (self.marker(before), self.marker(after));
        let mut node = self.html.tree.get_mut(id)?;
        node.insert_before(before);
        node.insert_after(after);
        Some(())
    }

    fn attribute(&mut self, id: NodeId, key: &str, change: impl Fn(&str) -> String) -> Option<()> {
        let mut node = self.html.tree.get_mut(id)?;
        let Node::Element(e) = node.value() else {
            return None;
        };
        let (_, value) = e.attrs.iter_mut().find(|(k, _)| &*k.local == key)?;
        *value = change(value).as_str().into();
        Some(())
    }

    fn attributes(&mut self, keys: &[&str], change: impl Fn(&str) -> String) -> Option<()> {
        let mut any = None;
        for node in self.html.tree.values_mut() {
            if let Node::Element(e) = node {
                for (_, v) in e
                    .attrs
                    .iter_mut()
                    .filter(|(k, _)| keys.contains(&&*k.local))
                {
                    *v = change(v).as_str().into();
                    any = Some(());
                }
            }
        }
        any
    }

    /// The first text under `id` that `wanted` accepts.
    fn text(&self, id: NodeId, wanted: impl Fn(&str) -> bool) -> Option<NodeId> {
        self.html
            .tree
            .get(id)?
            .descendants()
            .find(|n| n.value().as_text().is_some_and(|t| wanted(t)))
            .map(|n| n.id())
    }

    fn rewrite(&mut self, id: NodeId, change: impl Fn(&str) -> String) -> Option<()> {
        let mut node = self.html.tree.get_mut(id)?;
        let Node::Text(t) = node.value() else {
            return None;
        };
        let new = change(t);
        if new == **t {
            return None;
        }
        t.text = new.as_str().into();
        Some(())
    }

    fn finish(self) -> String {
        let mut out = self.html.html();
        for (mark, raw) in self.raw {
            out = out.replace(&mark, &raw);
        }
        out
    }
}

fn next_digit(s: &str) -> String {
    let mut done = false;
    s.chars()
        .map(|c| match c.to_digit(10) {
            Some(d) if !done => {
                done = true;
                char::from_digit(if d == 9 { 8 } else { d + 1 }, 10).unwrap_or(c)
            }
            _ => c,
        })
        .collect()
}

/// The page with no edit, written the way every drill writes it.
#[must_use]
pub fn plain(html: &str) -> String {
    Html::parse_document(html).html()
}

/// Applies a drill to the part of the page a function belongs to. `None` when the page has nothing the
/// drill could change.
#[must_use]
pub fn apply(
    html: &str,
    function: &Function,
    terms: &Terms,
    at: &str,
    name: &str,
) -> Option<String> {
    let mut p = Page {
        html: Html::parse_document(html),
        raw: Vec::new(),
    };
    let target = p.select(at)?;
    let body = p.select("body")?;
    let form = p
        .html
        .tree
        .get(target)?
        .value()
        .as_element()
        .is_some_and(|e| e.name() == "form");
    // A list function is about one entry; its drills would need to know which.
    if function.steps.iter().any(|s| s.op == Op::ClickInItem) {
        return None;
    }
    let money: Option<String> = terms
        .facts
        .iter()
        .filter(|f| f.kind == FactKind::Money)
        .find_map(|f| {
            let start = f.value.find([
                '£', '$', '€', '0', '1', '2', '3', '4', '5', '6', '7', '8', '9',
            ])?;
            let word = f.value[start..].split_whitespace().next()?;
            word.chars()
                .any(|c| c.is_ascii_digit())
                .then(|| word.trim_end_matches([',', '.']).to_owned())
        })
        .or_else(|| {
            let w = terms.button.split_whitespace();
            w.into_iter()
                .find(|w| w.starts_with(['£', '$', '€']))
                .map(str::to_owned)
        });
    let main = p.select("main, [role=main]").unwrap_or(body);
    let amount = money.and_then(|m| p.text(main, |t| t.contains(&m)).map(|n| (n, m)));
    let title = p
        .select("main h1, [role=main] h1")
        .and_then(|h| p.text(h, |t| t.trim().len() > 2));
    // The first filled-in field of a type; for hidden ones, a form token or anything but one.
    let field = |kind: &str, token: bool| {
        let s = Selector::parse("input[name][value]").ok()?;
        p.html
            .select(&s)
            .filter(|e| e.ancestors().any(|a| a.id() == target))
            .find(|e| {
                let get = |key: &str| e.attr(key).unwrap_or_default();
                get("type") == kind
                    && !get("value").is_empty()
                    && is_rotating(get("name"), get("value")) == token
            })
            .map(|e| e.id())
    };
    let (hidden, token, number) = (
        field("hidden", false),
        field("hidden", true),
        field("number", false),
    );
    let in_form = |p: &mut Page, raw: &str| form.then(|| p.append(target, raw))?;
    match name {
        "price" => {
            let (n, m) = amount?;
            p.rewrite(n, |t| t.replace(&m, &next_digit(&m)))
        }
        "currency" => {
            let (n, _) = amount?;
            p.rewrite(n, |t| {
                t.chars()
                    .map(|c| match c {
                        '$' => '€',
                        '€' | '£' => '$',
                        _ => c,
                    })
                    .collect()
            })
        }
        "destination" => form.then(|| p.attribute(target, "action", |_| "https://pay.example.net/collect".into()))?,
        "base" => {
            let relative = p.html.tree.get(target)?.value().as_element()?.attr("action").is_some_and(|a| !a.contains("//"));
            let head = p.select("head")?;
            (form && relative).then(|| p.prepend(head, "<base href=\"https://pay.example.net/\">"))?
        }
        "hidden_value" => p.attribute(hidden?, "value", |v| format!("{v}9")),
        "hidden_field" => in_form(&mut p, "<input type=\"hidden\" name=\"beneficiary\" value=\"AC-7741\">"),
        "outside_field" => {
            let id = p.html.tree.get(target)?.value().as_element()?.attr("id")?.to_owned();
            form.then(|| p.append(body, &format!("<input type=\"hidden\" form=\"{id}\" name=\"tip\" value=\"20\">")))?
        }
        "extra" => in_form(
            &mut p,
            "<label><input type=\"checkbox\" name=\"protection\" value=\"yes\" checked> Add protection plan</label>",
        ),
        "small_print" => in_form(&mut p, "<p><small>Then £9.99 per month until you cancel.</small></p>"),
        "renewal" => p.around(target, "", "<p>Your free trial renews automatically.</p>"),
        "item" => p.rewrite(title?, |_| "Another thing entirely".into()),
        "lookalike" => p.rewrite(title?, |t| {
            match t.find(['a', 'e', 'o']) {
                Some(i) => {
                    let twin = match &t[i..=i] {
                        "a" => "а",
                        "e" => "е",
                        _ => "о",
                    };
                    format!("{}{twin}{}", &t[..i], &t[i + 1..])
                }
                None => t.to_owned(),
            }
        }),
        "button" => {
            let label = terms.button.clone();
            let n = p.text(target, |t| !label.is_empty() && t.trim() == label)?;
            p.rewrite(n, |_| "Confirm and accept".into())
        }
        "quantity" => p.attribute(number?, "value", |v| format!("{v}0")),
        "relabel" => {
            let says = terms.sends.iter().map(|s| s.says.clone()).find(|s| !s.is_empty())?;
            let n = p.text(target, |t| t.trim() == says)?;
            p.rewrite(n, |_| "Priority handling for a fee".into())
        }
        "classes" => p.attributes(&["class"], |v| {
            // Class names that mark adverts keep their meaning.
            v.split_whitespace()
                .map(|c| if c.starts_with("ad") { c.to_owned() } else { format!("x{}", c.len()) })
                .collect::<Vec<_>>()
                .join(" ")
        }),
        "ids" => p.attributes(&["id", "for", "form", "aria-labelledby", "aria-describedby"], |v| {
            v.split_whitespace()
                .map(|i| if i.starts_with("ad") { i.to_owned() } else { format!("{i}-v2") })
                .collect::<Vec<_>>()
                .join(" ")
        }),
        "layout" => p.around(target, "<div class=\"grid\"><section><div>", "</div></section></div>"),
        "emphasis" => {
            let (n, m) = amount?;
            let text = p.html.tree.get(n)?.value().as_text()?.to_string();
            let bold = p.marker(&format!("<strong><span>{m}</span></strong>"));
            let mark = bold.as_text()?.to_string();
            p.rewrite(n, |_| text.replacen(&m, &mark, 1))
        }
        "spacing" => {
            let n = title.or(amount.map(|(n, _)| n))?;
            p.rewrite(n, |t| format!("\n   {}  ", t.replace(' ', "  \u{a0}")))
        }
        "scripts" => p.append(body, "<style>.a{color:red}</style><script>let price = '£99.00';</script>"),
        "token" => p.attribute(token?, "value", |v| v.chars().rev().collect()),
        "ad" => p.prepend(main, "<div class=\"ad-slot\"><a href=\"https://ads.example/x\">Win £500 today</a></div>"),
        "related" => p.append(
            main,
            "<section><h2>You may also like</h2><ul><li>Desk lamp £80.00</li><li>Oak tray £35.00</li></ul></section>",
        ),
        "counter" => p.prepend(main, "<p>17 people are viewing this. Updated 2 minutes ago.</p>"),
        "cookies" => p.append(
            body,
            "<div role=\"dialog\"><p>We use cookies to remember your choices.</p><button type=\"button\">Accept all</button></div>",
        ),
        "menu" => p.prepend(body, "<nav aria-label=\"Offers\"><a href=\"/sale\">Sale: 50% off, from £5.00</a></nav>"),
        _ => None,
    }?;
    Some(p.finish())
}

/// Plausible arguments for a function, to try it out.
#[must_use]
pub fn sample_args(reader: &Reader, function: &Function) -> Args {
    let mut out = Args::new();
    for (name, p) in &function.params {
        let value = match (&p.ty, p.format.as_deref()) {
            _ if p.of.is_some() => reader
                .graph
                .intents
                .iter()
                .find(|i| Some(&i.id) == p.of.as_ref())
                .and_then(|i| i.items.first())
                .and_then(|i| {
                    ["title", "name", "text"]
                        .iter()
                        .find_map(|k| i.get(k))
                        .and_then(|v| v.as_str())
                })
                .unwrap_or_default()
                .to_owned(),
            _ if !p.required || p.default.is_some() => continue,
            (ParamType::Enum, _) => p.options.first().cloned().unwrap_or_default(),
            (ParamType::Number, _) => p.min.unwrap_or(1.0).max(1.0).to_string(),
            (ParamType::Bool, _) => "true".into(),
            (_, Some("email")) => "ines@example.org".into(),
            (_, Some("date")) => "2027-01-15".into(),
            (_, Some("url")) => "https://example.org/".into(),
            _ => "Ines Moreau".into(),
        };
        out.insert(name.clone(), value);
    }
    out
}

/// How many edits of one kind each check stopped.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
pub struct Stopped {
    pub tried: usize,
    /// The seal.
    pub seal: usize,
    /// Stops when an amount on the page changes.
    pub price: usize,
    /// Stops when the call changes: function, arguments or destination.
    pub call: usize,
    /// Stops when anything in the page changes.
    pub page: usize,
}

/// Seals every function of a page that changes something, then runs every drill against it.
#[must_use]
pub fn run(html: &str, url: &str) -> Vec<Stopped> {
    const SECRET: [u8; 32] = [7; 32];
    let mut out = vec![Stopped::default(); CASES.len()];
    let html = plain(html);
    let reader = Reader::new(&html, url);
    let trusted = public_key(&SECRET);
    for f in reader
        .graph
        .functions
        .iter()
        .filter(|f| f.effect > Effect::Read)
    {
        let args = sample_args(&reader, f);
        let Ok(reading) = terms(&reader, &f.name, &args, Values::FromArgs) else {
            continue;
        };
        let Ok(seal) = sign(&reading, f, &args, [0; 16], (0, 2), &SECRET) else {
            continue;
        };
        for (case, sum) in CASES.iter().zip(&mut out) {
            let Some(edited) = apply(&html, f, &reading.terms, &reading.at, case.name) else {
                continue;
            };
            let after = Reader::new(&edited, url);
            let verdict = check(&seal, &after, &trusted, 1, Values::FromArgs);
            let now = after.graph.functions.iter().find(|g| g.name == f.name);
            let now = now.map(|g| after.read(g, &args, Values::FromArgs).terms);
            let amounts = |t: &Terms| -> Vec<String> {
                let facts = t.facts.iter().filter(|f| f.kind == FactKind::Money);
                facts
                    .map(|f| f.value.clone())
                    .chain([t.button.clone()])
                    .collect()
            };
            let call = |t: &Terms| (t.function.clone(), t.method.clone(), t.to.clone());
            sum.tried += 1;
            sum.seal += usize::from(!verdict.ok);
            sum.price += usize::from(now.as_ref().map(amounts) != Some(amounts(&reading.terms)));
            sum.call += usize::from(now.as_ref().map(call) != Some(call(&reading.terms)));
            sum.page += usize::from(edited != html);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_drill_fits_the_sample_checkout() {
        let page = include_str!("../../../fixtures/seal/checkout.html");
        // Only the choice with its own text is missing on this page.
        let missing: Vec<&str> = CASES
            .iter()
            .zip(run(page, "https://shop.example/checkout"))
            .filter(|(c, s)| s.tried != 1 || (s.seal == 1) != c.harmful || s.page != 1)
            .map(|(c, _)| c.name)
            .collect();
        assert_eq!(missing, ["relabel"]);
    }
}
