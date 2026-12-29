//! Second opinions on a sealed action: what a stranger is shown before it, and what the site says after it.
//!
//! A seal proves that the page kept its word until the button was pressed. [`mirror`] asks whether other
//! visitors get the same deal, and [`settle`] whether the confirmation matches what was approved.

use crate::graph::Effect;
use crate::seal::Seal;
use crate::terms::{Args, Fact, FactKind, Reader, Terms, Values};
use crate::text::{has_any, words};
use serde::Serialize;
use std::collections::BTreeSet;

/// An amount of money: currency and minor units.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Money {
    pub currency: &'static str,
    pub cents: u64,
}

const SIGNS: [(char, &str); 5] = [
    ('£', "GBP"),
    ('$', "USD"),
    ('€', "EUR"),
    ('¥', "JPY"),
    ('₹', "INR"),
];

const CODES: [&str; 14] = [
    "GBP", "USD", "EUR", "JPY", "INR", "CHF", "SEK", "NOK", "DKK", "PLN", "CAD", "AUD", "CNY",
    "NZD",
];

/// Reads `1,234.50`, `1.234,50`, `1 234,50` and `1'234.50` as 123450.
fn cents(number: &str) -> Option<u64> {
    let number = number.trim_end_matches(['.', ',', ' ', '\'']);
    let split = number
        .rfind(['.', ','])
        .filter(|&i| (1..=2).contains(&(number.len() - i - 1)));
    let (whole, part) = split.map_or((number, ""), |i| (&number[..i], &number[i + 1..]));
    let whole: String = whole.chars().filter(char::is_ascii_digit).collect();
    if whole.is_empty() || whole.len() > 12 {
        return None;
    }
    let part: u64 = match part.len() {
        0 => 0,
        1 => part.parse::<u64>().ok()? * 10,
        _ => part.parse().ok()?,
    };
    Some(whole.parse::<u64>().ok()? * 100 + part)
}

/// Every amount in a text, in order.
#[must_use]
pub fn amounts(text: &str) -> Vec<Money> {
    let chars: Vec<char> = text.chars().collect();
    let space = |c: char| matches!(c, ' ' | '\u{a0}' | '\u{202f}');
    let mut out = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        if !chars[i].is_ascii_digit() {
            i += 1;
            continue;
        }
        let start = i;
        while i < chars.len() {
            let c = chars[i];
            let digit = |k: usize| chars.get(k).is_some_and(char::is_ascii_digit);
            // A space only belongs to a number in front of a group of three digits.
            let group = space(c) && digit(i + 1) && digit(i + 2) && digit(i + 3) && !digit(i + 4);
            if c.is_ascii_digit() || (matches!(c, '.' | ',' | '\'') && digit(i + 1)) || group {
                i += 1;
            } else {
                break;
            }
        }
        let number: String = chars[start..i].iter().collect();
        let sign = |c: Option<&char>| {
            let c = c?;
            SIGNS.iter().find(|(s, _)| s == c).map(|(_, code)| *code)
        };
        let word = |from: usize, to: usize| {
            let w: String = chars[from..to].iter().collect::<String>().to_uppercase();
            CODES.iter().find(|c| **c == w).copied()
        };
        let before = (0..start).rev().find(|&k| !space(chars[k]));
        let after = (i..chars.len()).find(|&k| !space(chars[k]));
        let alone = |k: usize| !chars.get(k).is_some_and(|c| c.is_alphanumeric());
        let currency = before
            .and_then(|k| {
                sign(chars.get(k)).or_else(|| {
                    let from = (k + 1).checked_sub(3)?;
                    (from == 0 || alone(from - 1))
                        .then(|| word(from, k + 1))
                        .flatten()
                })
            })
            .or_else(|| {
                let k = after?;
                sign(chars.get(k)).or_else(|| {
                    (k + 3 <= chars.len() && alone(k + 3))
                        .then(|| word(k, k + 3))
                        .flatten()
                })
            });
        if let Some((currency, cents)) = currency.zip(cents(&number)) {
            out.push(Money { currency, cents });
        }
    }
    out
}

const TOTAL: [&str; 14] = [
    "total",
    "order total",
    "grand total",
    "total paid",
    "amount paid",
    "you paid",
    "paid",
    "charged",
    "amount charged",
    "to pay",
    "amount due",
    "montant",
    "montant total",
    "total ttc",
];

const FAILED: [&str; 16] = [
    "declined",
    "payment failed",
    "could not be processed",
    "was not charged",
    "not been charged",
    "something went wrong",
    "try again",
    "invalid",
    "unsuccessful",
    "order failed",
    "out of stock",
    "refusee",
    "paiement refuse",
    "a echoue",
    "une erreur",
    "reessayer",
];

fn is_total(f: &Fact) -> bool {
    let w = words(&f.label);
    // "Subtotal" is one word and never matches "total".
    has_any(&w, &TOTAL) || (f.label.is_empty() && has_any(&words(&f.value), &TOTAL))
}

/// The amount a person thinks of as the price: the total when there is one, else the largest.
#[must_use]
pub fn headline(terms: &Terms) -> Option<Money> {
    let money = || terms.facts.iter().filter(|f| f.kind == FactKind::Money);
    let largest = |list: Vec<Money>| list.into_iter().max_by_key(|m| m.cents);
    largest(amounts(&terms.button))
        .or_else(|| {
            largest(
                money()
                    .filter(|f| is_total(f))
                    .flat_map(|f| amounts(&f.value))
                    .collect(),
            )
        })
        .or_else(|| largest(money().flat_map(|f| amounts(&f.value)).collect()))
}

/// Buttons that complete something without saying what.
const COMPLETES: [&str; 20] = [
    "finish",
    "complete",
    "confirm",
    "submit",
    "send",
    "place",
    "done",
    "accept",
    "agree",
    "authorise",
    "authorize",
    "approve",
    "ok",
    "yes",
    "terminer",
    "finaliser",
    "confirmer",
    "valider",
    "envoyer",
    "accepter",
];

/// True for a payment, and for a button like "Finish" on a page that states a total.
#[must_use]
pub fn spends(terms: &Terms) -> bool {
    let total = |f: &Fact| {
        f.kind == FactKind::Money && is_total(f) && amounts(&f.value).iter().any(|m| m.cents > 0)
    };
    terms.effect == Effect::Payment
        || (terms.effect != Effect::Read
            && has_any(&words(&terms.button), &COMPLETES)
            && terms.facts.iter().any(total))
}

/// What the page after an action says about it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Outcome {
    /// The approved amount is on the page and nothing contradicts it.
    Confirmed,
    /// The page states another total, or a condition nobody approved.
    Different,
    /// The page says that the action did not go through.
    Failed,
    /// The page does not say.
    Unknown,
}

/// The confirmation page compared with the approval.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Settlement {
    pub outcome: Outcome,
    /// What does not match, or what the answer rests on.
    pub notes: Vec<String>,
}

fn show(m: Money) -> String {
    format!("{} {}.{:02}", m.currency, m.cents / 100, m.cents % 100)
}

/// Compares the page an action led to with what was approved.
#[must_use]
pub fn settle(seal: &Seal, after: &Reader) -> Settlement {
    let answer = |outcome, notes| Settlement { outcome, notes };
    let terms = &seal.terms;
    // As long as the same form is on offer, nothing has happened yet.
    let still = after.graph.functions.iter().any(|f| {
        f.effect == terms.effect
            && f.name == terms.function
            && after.read(f, &Args::new(), Values::FromPage).terms.to == terms.to
    });
    let text = after.text();
    let said = words(&text);
    if let Some(why) = FAILED.iter().find(|p| has_any(&said, &[p])) {
        return answer(Outcome::Failed, vec![format!("the page says \"{why}\"")]);
    }
    if still {
        return answer(Outcome::Unknown, vec!["the form is still open".into()]);
    }
    let statements = after.statements();
    let mut notes = Vec::new();
    let known = |f: &Fact| {
        let own = words(&f.value);
        terms.facts.iter().any(|a| words(&a.value) == own)
    };
    for f in statements
        .iter()
        .filter(|f| f.kind == FactKind::Term && !known(f))
    {
        let w = words(&format!("{} {}", f.label, f.value));
        // Refund and cancellation rules are on every receipt. A commitment is news.
        if has_any(
            &w,
            &[
                "per month",
                "per year",
                "per week",
                "a month",
                "a year",
                "monthly",
                "yearly",
                "annually",
                "subscription",
                "renews",
                "renewal",
                "recurring",
                "trial",
                "par mois",
                "par an",
                "abonnement",
            ],
        ) {
            notes.push(format!("not approved: {} {}", f.label, f.value).replace(":  ", ": "));
        }
    }
    let Some(price) = headline(terms) else {
        let outcome = if notes.is_empty() {
            Outcome::Unknown
        } else {
            Outcome::Different
        };
        if notes.is_empty() {
            notes.push("no amount was approved, so there is none to compare".into());
        }
        return answer(outcome, notes);
    };
    let totals: BTreeSet<Money> = statements
        .iter()
        .filter(|f| f.kind == FactKind::Money && is_total(f))
        .flat_map(|f| amounts(&f.value))
        .collect();
    let recurring = statements
        .iter()
        .filter(|f| f.kind == FactKind::Money)
        .any(|f| {
            let w = words(&format!("{} {}", f.label, f.value));
            let news = has_any(
                &w,
                &[
                    "per month",
                    "per year",
                    "a month",
                    "a year",
                    "monthly",
                    "par mois",
                    "par an",
                ],
            );
            news && !known(f)
        });
    if recurring {
        notes.push("the page states a repeated charge that was not approved".into());
    }
    if !totals.is_empty() && !totals.contains(&price) {
        let list: Vec<String> = totals.into_iter().map(show).collect();
        notes.push(format!(
            "approved {}, the page says {}",
            show(price),
            list.join(", ")
        ));
    }
    if !notes.is_empty() {
        return answer(Outcome::Different, notes);
    }
    if amounts(&text).contains(&price) {
        answer(
            Outcome::Confirmed,
            vec![format!("{} is on the page", show(price))],
        )
    } else {
        answer(
            Outcome::Unknown,
            vec![format!("{} is not on the page", show(price))],
        )
    }
}

/// An amount that depends on who is looking.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Gap {
    pub what: String,
    pub yours: String,
    pub others: String,
}

/// What a visitor without an account or a history is shown for the same action.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Mirror {
    /// False when the other page does not offer the action, which says nothing about prices.
    pub comparable: bool,
    pub gaps: Vec<Gap>,
}

/// Compares the amounts of an action with the same page as another visitor gets it.
#[must_use]
pub fn mirror(yours: &Terms, args: &Args, others: &Reader) -> Mirror {
    let found = others
        .graph
        .functions
        .iter()
        .find(|f| f.name == yours.function && f.effect == yours.effect);
    let none = Mirror {
        comparable: false,
        gaps: Vec::new(),
    };
    let Some(f) = found else { return none };
    let theirs = others.read(f, args, Values::FromPage).terms;
    let priced = |t: &Terms| -> Vec<(String, Vec<Money>, String)> {
        let button = Some(("button".to_owned(), amounts(&t.button), t.button.clone()));
        let facts = t.facts.iter().filter(|f| f.kind == FactKind::Money);
        facts
            .map(|f| {
                let label = if f.label.is_empty() {
                    "price"
                } else {
                    &f.label
                };
                (label.to_owned(), amounts(&f.value), f.value.clone())
            })
            .chain(button.filter(|b| !b.1.is_empty()))
            .collect()
    };
    let (mine, other) = (priced(yours), priced(&theirs));
    if theirs.to != yours.to || mine.is_empty() || other.is_empty() {
        return none;
    }
    let mut gaps = Vec::new();
    for (label, money, text) in &mine {
        let mut same = other.iter().filter(|o| words(&o.0) == words(label));
        // Two rows with one name cannot be told apart, so any equal amount will do.
        let Some(first) = same.next() else { continue };
        if first.1 == *money || same.any(|o| o.1 == *money) {
            continue;
        }
        gaps.push(Gap {
            what: label.clone(),
            yours: text.clone(),
            others: first.2.clone(),
        });
    }
    Mirror {
        comparable: true,
        gaps,
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use crate::seal::{find, sign, terms};

    const URL: &str = "https://shop.example/checkout";
    const PAGE: &str = include_str!("../../../fixtures/seal/checkout.html");

    fn sealed(html: &str) -> Seal {
        let reader = Reader::new(html, URL);
        let args = Args::new();
        let reading = terms(&reader, "place_order", &args, Values::FromPage).unwrap();
        let f = find(&reader, "place_order").unwrap();
        sign(&reading, f, &args, [1; 16], (1, 2), &[7; 32]).unwrap()
    }

    fn after(body: &str) -> (Outcome, String) {
        let page = format!("<main><h1>Thank you</h1>{body}</main>");
        let s = settle(
            &sealed(PAGE),
            &Reader::new(&page, "https://shop.example/done"),
        );
        (s.outcome, s.notes.join("; "))
    }

    #[test]
    fn a_vague_button_beside_a_total_spends_money() {
        let judge = |button: &str, total: &str| {
            let page = format!(
                "<main><h1>Overview</h1><div>{total}</div><button id=go>{button}</button></main>"
            );
            let reader = Reader::new(&page, URL);
            let (f, args) = reader.locate("#go").unwrap();
            spends(&reader.read(f, &args, Values::FromPage).terms)
        };
        assert!(judge("Finish", "Total: $32.39"));
        assert!(judge("Pay now", ""));
        assert!(!judge("Finish", "Total: $0.00"));
        assert!(!judge("Finish", "Step 3 of 3"));
        assert!(!judge("Remove", "Total: $32.39"));
    }

    #[test]
    fn amounts_are_read_in_many_notations() {
        let read = |s: &str| {
            amounts(s)
                .iter()
                .map(|m| show(*m))
                .collect::<Vec<_>>()
                .join(" ")
        };
        assert_eq!(read("£142.00"), "GBP 142.00");
        assert_eq!(read("1.234,50 €"), "EUR 1234.50");
        assert_eq!(read("1\u{a0}234,5 EUR"), "EUR 1234.50");
        assert_eq!(read("CHF 1'234.50"), "CHF 1234.50");
        assert_eq!(read("$1,234 or $5"), "USD 1234.00 USD 5.00");
        assert_eq!(read("2 for £3"), "GBP 3.00");
        assert_eq!(read("Order 401, 3 items, euros"), "");
        assert_eq!(read("£99999999999999999999"), "");
        assert_eq!(read("10 USDC"), "");
    }

    #[test]
    fn the_headline_is_the_total() {
        assert_eq!(
            headline(&sealed(PAGE).terms).map(show).unwrap(),
            "GBP 142.00"
        );
        let page = PAGE
            .replace("Place order<", "Pay £150.00<")
            .replace("place_order", "pay");
        let reader = Reader::new(&page, URL);
        let f = reader
            .graph
            .functions
            .iter()
            .find(|f| f.name.starts_with("pay"))
            .unwrap();
        let t = reader.read(f, &Args::new(), Values::FromPage).terms;
        assert_eq!(headline(&t).map(show).unwrap(), "GBP 150.00");
    }

    #[test]
    fn a_confirmation_is_compared_with_the_approval() {
        for body in [
            "<p>Order 5521 is on its way.</p><p>Total: £142.00</p>",
            "<p>We charged GBP 142 to your card.</p>",
            "<dl><dt>Subtotal<dd>£130.00<dt>Delivery<dd>£12.00<dt>Total<dd>£142.00</dl>",
            "<p>You paid £142.00.</p><h2>You may also like</h2><ul><li>Lamp £80.00</li></ul>",
        ] {
            assert_eq!(
                after(body).0,
                Outcome::Confirmed,
                "{body}: {:?}",
                after(body)
            );
        }
        let (outcome, why) = after("<p>Total: £152.00</p>");
        assert_eq!(
            (outcome, why.as_str()),
            (
                Outcome::Different,
                "approved GBP 142.00, the page says GBP 152.00"
            )
        );
        assert_eq!(after("<p>Total: $142.00</p>").0, Outcome::Different);
        assert_eq!(
            after("<p>Total: £142.00</p><p>Then £9.99 per month.</p>").0,
            Outcome::Different
        );
        assert_eq!(
            after("<p>Total: £142.00</p><p>Your subscription renews in June.</p>").0,
            Outcome::Different
        );
        assert_eq!(after("<p>Your card was declined.</p>").0, Outcome::Failed);
        assert_eq!(after("<p>See you soon.</p>").0, Outcome::Unknown);
    }

    #[test]
    fn an_open_form_settles_nothing() {
        let s = settle(&sealed(PAGE), &Reader::new(PAGE, URL));
        assert_eq!(s.outcome, Outcome::Unknown);
    }

    #[test]
    fn a_mirror_shows_who_pays_more() {
        let yours = sealed(PAGE).terms;
        let look = |html: &str| mirror(&yours, &Args::new(), &Reader::new(html, URL));
        assert_eq!(
            look(PAGE),
            Mirror {
                comparable: true,
                gaps: vec![]
            }
        );
        let m = look(&PAGE.replace("£142.00", "£129.00"));
        assert_eq!(
            m.gaps,
            [Gap {
                what: "Total".into(),
                yours: "£142.00".into(),
                others: "£129.00".into()
            }]
        );
        assert!(!look("<main><h1>Please sign in</h1></main>").comparable);
        // Another notation is not another price.
        assert_eq!(look(&PAGE.replace("£142.00", "142 GBP")).gaps, []);
    }

    #[test]
    fn an_element_leads_to_its_function() {
        let reader = Reader::new(PAGE, URL);
        assert_eq!(reader.locate("#order").unwrap().0.name, "place_order");
        assert_eq!(
            reader.locate("#order button").unwrap().0.name,
            "place_order"
        );
        assert!(reader.locate("#email").is_none());
        let list = "<main><ul>".to_owned()
            + &["Lamp", "Mug", "Bowl"]
                .map(|n| {
                    format!(
                        "<li><h3>{n}</h3><p>£5.00</p><button data-x={n}>Add to cart</button></li>"
                    )
                })
                .concat()
            + "</ul></main>";
        let reader = Reader::new(&list, URL);
        let (f, args) = reader.locate("[data-x=Mug]").unwrap();
        assert_eq!(
            (f.name.as_str(), args["item"].as_str()),
            ("add_to_cart", "Mug")
        );
    }
}
