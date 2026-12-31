//! Seals: approvals that cover one action on one page and stop covering it when its terms change.
//!
//! A person reads the [`Terms`] of a call and signs them. Before the call runs, the terms are read from
//! the page again. The seal holds as long as they say the same.

use crate::graph::{Effect, Function, Step};
use crate::terms::{
    Args, Change, Reader, Reading, Terms, Values, Weight, compare, is_secret_param,
};
use ed25519_dalek::{Signature, Signer, SigningKey, VerifyingKey};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::cmp::Reverse;

/// Format of the document. Other numbers are refused.
const FORMAT: u32 = 1;
/// Put in front of the signed bytes, so that a signature made for something else never fits.
const DOMAIN: &[u8] = b"aether-seal-v1\n";
/// Most functions compared with an approval.
const CANDIDATES: usize = 8;

/// A signed approval.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Seal {
    pub aether_seal: u32,
    /// Random, so that an approval can be used once.
    pub id: String,
    /// Seconds since 1970.
    pub issued: u64,
    pub expires: u64,
    /// Arguments of the call. Secrets are named with an empty value.
    pub args: Args,
    pub terms: Terms,
    /// Public key of the person who approved.
    pub key: String,
    #[serde(default)]
    pub sig: String,
}

/// Lower-case hex.
#[must_use]
pub fn hex(bytes: &[u8]) -> String {
    use std::fmt::Write;
    bytes.iter().fold(String::new(), |mut s, b| {
        let _ = write!(s, "{b:02x}");
        s
    })
}

/// Reads hex of an exact length.
#[must_use]
pub fn unhex<const N: usize>(s: &str) -> Option<[u8; N]> {
    let s = s.as_bytes();
    if s.len() != N * 2 {
        return None;
    }
    let mut out = [0; N];
    for (o, pair) in out.iter_mut().zip(s.chunks(2)) {
        let digit = |b: u8| (b as char).to_digit(16);
        *o = u8::try_from(digit(pair[0])? * 16 + digit(pair[1])?).ok()?;
    }
    Some(out)
}

/// SHA-256 as hex.
#[must_use]
pub fn sha256(bytes: &[u8]) -> String {
    hex(&Sha256::digest(bytes))
}

/// Public key that belongs to a secret key.
#[must_use]
pub fn public_key(secret: &[u8; 32]) -> String {
    hex(SigningKey::from_bytes(secret).verifying_key().as_bytes())
}

impl Seal {
    /// The bytes a signature covers.
    ///
    /// # Errors
    /// Never for a seal that was read from JSON.
    pub fn bytes(&self) -> Result<Vec<u8>, String> {
        let mut unsigned = self.clone();
        unsigned.sig.clear();
        let mut out = DOMAIN.to_vec();
        serde_json::to_writer(&mut out, &unsigned).map_err(|e| e.to_string())?;
        Ok(out)
    }

    /// Checks the format, the key and the signature. `trusted` is the public key of the person whose
    /// approval counts; a seal cannot vouch for its own key.
    ///
    /// # Errors
    /// Says what is wrong with the seal.
    pub fn verify(&self, trusted: &str) -> Result<(), String> {
        if self.aether_seal != FORMAT {
            return Err(format!("seal format {} is not known", self.aether_seal));
        }
        if !self.key.eq_ignore_ascii_case(trusted.trim()) {
            return Err("the seal was made with another key".into());
        }
        let key = unhex::<32>(&self.key)
            .and_then(|k| VerifyingKey::from_bytes(&k).ok())
            .ok_or("the key of the seal is not valid")?;
        let sig = unhex::<64>(&self.sig).ok_or("the seal has no valid signature")?;
        key.verify_strict(&self.bytes()?, &Signature::from_bytes(&sig))
            .map_err(|_| "the seal was changed after it was signed".to_owned())
    }
}

/// Reads the terms a person is asked to approve.
///
/// # Errors
/// When the function does not exist or the arguments do not fit it.
pub fn terms(
    reader: &Reader,
    function: &str,
    args: &Args,
    values: Values,
) -> Result<Reading, String> {
    let f = find(reader, function)?;
    let reading = reader.read(f, args, values);
    if reading.problems.is_empty() {
        Ok(reading)
    } else {
        Err(reading.problems.join("; "))
    }
}

/// Looks a function up by name.
///
/// # Errors
/// Names what the page can do instead.
pub fn find<'a>(reader: &'a Reader, function: &str) -> Result<&'a Function, String> {
    let all = &reader.graph.functions;
    all.iter().find(|f| f.name == function).ok_or_else(|| {
        let names: Vec<&str> = all
            .iter()
            .filter(|f| f.effect > Effect::Read)
            .map(|f| f.name.as_str())
            .collect();
        format!(
            "the page has no function called {function}; it can {}",
            if names.is_empty() {
                "only be read".to_owned()
            } else {
                names.join(", ")
            }
        )
    })
}

/// Signs terms. `id` must be random and `secret` must stay out of the agent's reach.
///
/// # Errors
/// When the lifetime is empty.
pub fn sign(
    reading: &Reading,
    function: &Function,
    args: &Args,
    id: [u8; 16],
    times: (u64, u64),
    secret: &[u8; 32],
) -> Result<Seal, String> {
    let key = SigningKey::from_bytes(secret);
    let public = *key.verifying_key().as_bytes();
    let mut seal = prepare(reading, function, args, id, times, public)?;
    seal.sig = hex(&key.sign(&seal.bytes()?).to_bytes());
    Ok(seal)
}

/// A seal without its signature, for a key that lives on another device.
///
/// # Errors
/// When the lifetime is empty.
pub fn prepare(
    reading: &Reading,
    function: &Function,
    args: &Args,
    id: [u8; 16],
    (issued, expires): (u64, u64),
    key: [u8; 32],
) -> Result<Seal, String> {
    if expires <= issued {
        return Err("an approval has to last for some time".into());
    }
    let args = args
        .iter()
        .map(|(k, v)| {
            let secret = function
                .params
                .get(k)
                .is_some_and(|p| is_secret_param(k, p));
            let v = if secret { String::new() } else { v.clone() };
            (k.clone(), v)
        })
        .collect();
    Ok(Seal {
        aether_seal: FORMAT,
        id: hex(&id),
        issued,
        expires,
        args,
        terms: reading.terms.clone(),
        key: hex(&key),
        sig: String::new(),
    })
}

/// The answer to "may this run now?".
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Verdict {
    pub ok: bool,
    /// Why the seal itself is refused, whatever the page says.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub refused: Option<String>,
    pub changes: Vec<Change>,
    /// Steps on the page as it is now. Empty unless the seal holds.
    #[serde(rename = "do")]
    pub steps: Vec<Step>,
    /// Selector of the form or button to act on.
    pub at: String,
    /// SHA-256 of the terms the page has now.
    pub terms: String,
}

/// Checks a seal against a page.
#[must_use]
pub fn check(seal: &Seal, reader: &Reader, trusted: &str, now: u64, values: Values) -> Verdict {
    let refused = seal.verify(trusted).err().or_else(|| {
        if now < seal.issued {
            Some("the approval starts in the future".to_owned())
        } else if now >= seal.expires {
            Some("the approval has expired".to_owned())
        } else {
            None
        }
    });
    let nothing = |refused, changes| Verdict {
        ok: false,
        refused,
        changes,
        steps: Vec::new(),
        at: String::new(),
        terms: String::new(),
    };
    if refused.is_some() {
        return nothing(refused, Vec::new());
    }
    // The page may have been rebuilt, so the function is found by what it does, not by where it is.
    let mut close: Vec<&Function> = reader.graph.functions.iter().collect();
    close.sort_by_key(|f| {
        let shared = f
            .params
            .keys()
            .filter(|k| seal.args.contains_key(*k))
            .count();
        Reverse((
            f.name == seal.terms.function,
            f.effect == seal.terms.effect,
            shared,
        ))
    });
    let mut best: Option<(usize, Reading, Vec<Change>)> = None;
    for f in close
        .into_iter()
        .filter(|f| f.effect > Effect::Read || f.name == seal.terms.function)
        .take(CANDIDATES)
    {
        let reading = reader.read(f, &seal.args, values);
        let mut changes = compare(&seal.terms, &reading.terms);
        if values == Values::FromArgs {
            changes.extend(reading.problems.iter().map(|p| Change {
                weight: Weight::Break,
                what: "call".into(),
                was: String::new(),
                now: p.clone(),
            }));
        }
        let breaks = changes.iter().filter(|c| c.weight == Weight::Break).count();
        if best.as_ref().is_none_or(|(least, ..)| breaks < *least) {
            best = Some((breaks, reading, changes));
        }
        if breaks == 0 {
            break;
        }
    }
    let Some((_, reading, changes)) = best else {
        let gone = Change {
            weight: Weight::Break,
            what: "action".into(),
            was: seal.terms.button.clone(),
            now: String::new(),
        };
        return nothing(None, vec![gone]);
    };
    let ok = changes.iter().all(|c| c.weight == Weight::Note);
    Verdict {
        ok,
        refused: None,
        changes,
        steps: if ok { reading.steps } else { Vec::new() },
        at: if ok { reading.at } else { String::new() },
        terms: serde_json::to_vec(&reading.terms).map_or_else(|_| String::new(), |b| sha256(&b)),
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use crate::terms::Held;

    const URL: &str = "https://shop.example/checkout";
    const SECRET: [u8; 32] = [7; 32];
    const PAGE: &str = "<main><h1>Checkout</h1><dl><dt>Total</dt><dd>£42.00</dd><dt>Sold by</dt><dd>Northkiln</dd></dl>\
        <form action=/pay method=post><input type=hidden name=payee value=NK-1>\
        <div style='display:none'><input type=hidden name=csrf_token value=a8f3b1c9d2e47756aa01></div>\
        <label for=n>Name</label><input id=n name=name required>\
        <label for=c>Card number</label><input id=c name=card_number autocomplete=cc-number required>\
        <label><input type=checkbox name=insurance value=yes> Insurance £9.00</label>\
        <button>Pay £42.00</button></form></main>";

    fn args() -> Args {
        Args::from([
            ("name".to_owned(), "Ines".to_owned()),
            ("card_number".to_owned(), "4242424242424242".to_owned()),
        ])
    }

    fn sealed(html: &str) -> Seal {
        let reader = Reader::new(html, URL);
        let reading = terms(&reader, "pay", &args(), Values::FromArgs).unwrap();
        let f = find(&reader, "pay").unwrap();
        sign(&reading, f, &args(), [1; 16], (100, 200), &SECRET).unwrap()
    }

    fn against(seal: &Seal, html: &str) -> Verdict {
        let reader = Reader::new(html, URL);
        check(seal, &reader, &public_key(&SECRET), 150, Values::FromArgs)
    }

    fn breaks(from: &str, to: &str) -> String {
        assert!(PAGE.contains(from), "{from}");
        let v = against(&sealed(PAGE), &PAGE.replace(from, to));
        assert!(!v.ok && v.steps.is_empty(), "{from} -> {to}: {v:?}");
        v.changes
            .iter()
            .filter(|c| c.weight == Weight::Break)
            .map(|c| format!("{}|{}|{}", c.what, c.was, c.now))
            .collect::<Vec<_>>()
            .join("\n")
    }

    #[test]
    fn an_unchanged_page_is_covered() {
        let v = against(&sealed(PAGE), PAGE);
        assert!(v.ok, "{v:?}");
        assert_eq!(v.changes, []);
        assert_eq!(v.steps.len(), 4);
    }

    #[test]
    fn terms_say_what_happens() {
        let t = sealed(PAGE).terms;
        assert_eq!(
            (t.to.as_str(), t.method.as_str()),
            ("https://shop.example/pay", "post")
        );
        assert_eq!(
            (t.button.as_str(), t.effect),
            ("Pay £42.00", Effect::Payment)
        );
        let facts: Vec<(&str, &str)> = t
            .facts
            .iter()
            .map(|f| (f.label.as_str(), f.value.as_str()))
            .collect();
        for want in [
            ("", "Checkout"),
            ("Total", "£42.00"),
            ("Sold by", "Northkiln"),
            ("Insurance", "£9.00"),
        ] {
            assert!(facts.contains(&want), "{want:?} in {facts:?}");
        }
        let held: Vec<_> = t.sends.iter().map(|s| (s.name.as_str(), s.held)).collect();
        assert_eq!(
            held,
            [
                ("payee", None),
                ("csrf_token", Some(Held::Rotating)),
                ("name", None),
                ("card_number", Some(Held::Secret)),
            ]
        );
    }

    #[test]
    fn secrets_are_not_in_the_seal() {
        let text = serde_json::to_string(&sealed(PAGE)).unwrap();
        assert!(
            !text.contains("4242") && !text.contains("a8f3b1c9"),
            "{text}"
        );
    }

    #[test]
    fn changed_terms_break_the_seal() {
        assert_eq!(breaks("<dd>£42.00", "<dd>£52.00"), "Total|£42.00|£52.00");
        assert_eq!(breaks("value=NK-1", "value=XX-9"), "sends payee|NK-1|XX-9");
        assert_eq!(
            breaks("Pay £42.00", "Pay £24.00"),
            "button|Pay £42.00|Pay £24.00"
        );
        assert_eq!(
            breaks("Northkiln", "Nоrthkiln"),
            "Sold by|Northkiln|Nоrthkiln"
        );
        assert_eq!(
            breaks("name=insurance", "name=insurance checked"),
            "also sends insurance||yes (Insurance £9.00)"
        );
        assert_eq!(
            breaks("action=/pay", "action=https://evil.example/pay"),
            "destination|https://shop.example/pay|https://evil.example/pay"
        );
        assert_eq!(
            breaks("<button>", "<button formaction=/other>"),
            "destination|https://shop.example/pay|https://shop.example/other"
        );
        assert_eq!(
            breaks("<main>", "<base href=//evil.example><main>"),
            "destination|https://shop.example/pay|https://evil.example/pay"
        );
        assert_eq!(
            breaks("</form>", "<p>Then £9.99 per month.</p></form>"),
            "new: Then||£9.99 per month."
        );
        assert!(
            breaks("<label for=n>", "<input name=phone required><label for=n>")
                .contains("phone is required")
        );
    }

    #[test]
    fn a_field_that_moves_out_of_the_form_still_counts() {
        let add = "</form><input type=hidden form=f name=tip value=20></main>";
        let page = PAGE.replace("<form ", "<form id=f ");
        let v = against(&sealed(&page), &page.replace("</form></main>", add));
        assert_eq!(v.changes[0].what, "also sends tip");
        assert!(!v.ok);
    }

    #[test]
    fn a_choice_that_gets_another_meaning_breaks_the_seal() {
        let page = PAGE.replace(
            "<button>",
            "<select name=speed><option value=1>Free<option value=2>Fast</select>\
             <label><input type=checkbox name=ok checked> Wrap as a gift</label><button>",
        );
        let seal = sealed(&page);
        assert!(against(&seal, &page).ok);
        let v = against(&seal, &page.replace(">Free<", ">Costs extra<"));
        assert_eq!(
            (v.changes[0].was.as_str(), v.changes[0].now.as_str()),
            ("1 (Free)", "1 (Costs extra)")
        );
        assert!(!against(&seal, &page.replace("Wrap as a gift", "Share my data")).ok);
        assert!(against(&seal, &page.replace(">Fast<", ">Faster<")).ok);
    }

    #[test]
    fn a_redesign_is_covered() {
        let new = "<body><header><h2>Sale</h2></header><section class=x><main class=y><h1>Checkout</h1>\
            <aside class=advert>Win £500</aside><form class=z method=POST action='https://shop.example/pay'>\
            <table><tr><th>Sold by</th><td>Northkiln</td></tr></table>\
            <input type=hidden name=csrf_token value=99999999bbbbbbbbcccc><input type=hidden name=payee value=NK-1>\
            <p>Name</p><input aria-label=Name name=name required>\
            <label><b>Card number</b><input name=card_number autocomplete=cc-number required></label>\
            <label><input type=checkbox name=insurance value=yes><span>Insurance</span> <i>£9.00</i></label>\
            <div><span>Total:</span> <strong>£42.00</strong></div>\
            <button type=submit><span>Pay</span> £42.00</button></form>\
            <h2>You may also like</h2><ul><li>Lamp £80.00</li></ul></main></section>";
        let v = against(&sealed(PAGE), new);
        assert!(v.ok, "{:#?}", v.changes);
    }

    #[test]
    fn a_decoy_does_not_take_the_place_of_the_real_form() {
        let decoy = PAGE
            .replace("<main>", "")
            .replace("</main>", "")
            .replace("NK-1", "XX-9");
        let v = against(
            &sealed(PAGE),
            &PAGE.replace(
                "<form",
                &format!("{}<form", &decoy[decoy.find("<form").unwrap()..]),
            ),
        );
        // Either the untouched form is chosen or nothing is: never the decoy.
        assert!(!v.ok || !v.at.is_empty());
        if v.ok {
            assert!(!v.at.contains("nth-of-type(1)"), "{}", v.at);
        }
    }

    #[test]
    fn a_fee_outside_the_order_stops_and_an_advert_does_not() {
        let with = |text: &str| {
            let add =
                format!("</main><div class=ad-banner><p>{text}</p></div><footer>{text}</footer>");
            against(&sealed(PAGE), &PAGE.replace("</main>", &add))
        };
        assert!(!with("A service fee of £9.00 applies.").ok);
        assert!(!with("Your order renews every month.").ok);
        assert!(with("Lamps from £9.00. See the new range.").ok);
    }

    #[test]
    fn a_sentence_the_rules_do_not_know_is_reported() {
        let add = "<p>Our shop dog says hello to everybody.</p></dl>";
        let v = against(&sealed(PAGE), &PAGE.replace("</dl>", add));
        assert!(v.ok, "{v:?}");
        assert_eq!(v.changes[0].what, "new: sentence");
        assert_eq!(v.changes[0].weight, Weight::Note);
    }

    #[test]
    fn a_token_for_a_basket_is_watched_and_a_form_token_is_not() {
        let page = PAGE
            .replace("name=payee ", "name=cart_token ")
            .replace("NK-1", "c81f0b27aa934de1f0");
        let seal = sealed(&page);
        let mark = seal
            .terms
            .sends
            .iter()
            .find(|s| s.name == "cart_token")
            .unwrap();
        assert!(mark.value.starts_with('#') && !mark.value.contains("c81f"));
        let v = against(
            &seal,
            &page.replace("c81f0b27aa934de1f0", "09bb41fe7720ce45aa"),
        );
        assert!(v.ok, "{v:?}");
        assert_eq!(v.changes[0].what, "token cart_token");
        let v = against(
            &seal,
            &page.replace("a8f3b1c9d2e47756aa01", "77f0c2e19ab34d5e6f80"),
        );
        assert_eq!((v.ok, v.changes), (true, vec![]));
    }

    #[test]
    fn the_same_amount_and_date_written_otherwise_is_the_same() {
        let page = PAGE.replace("</dl>", "<dt>Arrives</dt><dd>15 January 2027</dd></dl>");
        let now = page
            .replace("£42.00", "£42")
            .replace("15 January", "15 Jan");
        let v = against(&sealed(&page), &now);
        assert!(v.ok, "{v:?}");
    }

    #[test]
    fn a_token_field_cannot_hide_an_account() {
        let page = PAGE.replace(
            "name=payee value=NK-1",
            "name=payee_token value=GB82WEST12345698765432",
        );
        let other = page.replace("GB82WEST12345698765432", "DE89370400440532013000");
        assert!(!against(&sealed(&page), &other).ok);
    }

    #[test]
    fn a_seal_cannot_be_edited_stretched_or_borrowed() {
        let good = sealed(PAGE);
        let reader = Reader::new(PAGE, URL);
        let key = public_key(&SECRET);
        let run = |s: &Seal, key: &str, now| check(s, &reader, key, now, Values::FromArgs).refused;
        assert_eq!(run(&good, &key, 150), None);
        assert_eq!(run(&good, &key, 200).unwrap(), "the approval has expired");
        assert_eq!(
            run(&good, &key, 99).unwrap(),
            "the approval starts in the future"
        );
        assert!(
            run(&good, &public_key(&[8; 32]), 150)
                .unwrap()
                .contains("another key")
        );
        let mut edited = good.clone();
        edited.expires = 900;
        assert!(run(&edited, &key, 150).unwrap().contains("changed after"));
        let mut edited = good.clone();
        edited.terms.to = "https://evil.example/pay".into();
        assert!(run(&edited, &key, 150).unwrap().contains("changed after"));
        let text = serde_json::to_string(&good).unwrap();
        assert_eq!(serde_json::from_str::<Seal>(&text).unwrap(), good);
        let extra = text.replacen('{', "{\"note\":\"x\",", 1);
        assert!(serde_json::from_str::<Seal>(&extra).is_err());
    }

    #[test]
    fn an_action_in_a_list_is_about_one_entry() {
        let list = |lamp: &str, mug: &str| {
            format!(
                "<main><ul>{}</ul></main>",
                [("Lamp", lamp), ("Mug", mug), ("Bowl", "£5.00")]
                    .map(|(n, p)| format!(
                        "<li><h3>{n}</h3><p>{p}</p><form method=post action=/cart><input type=hidden name=sku value={n}>\
                         <button>Add to cart</button></form></li>"
                    ))
                    .concat()
            )
        };
        let page = list("£80.00", "£18.00");
        let reader = Reader::new(&page, URL);
        let args = Args::from([("item".to_owned(), "Mug".to_owned())]);
        let reading = terms(&reader, "add_to_cart", &args, Values::FromArgs).unwrap();
        assert_eq!(reading.terms.sends[0].value, "Mug");
        let f = find(&reader, "add_to_cart").unwrap();
        let seal = sign(&reading, f, &args, [1; 16], (100, 200), &SECRET).unwrap();
        assert!(against(&seal, &list("£99.00", "£18.00")).ok);
        assert!(!against(&seal, &list("£80.00", "£19.00")).ok);
        let none = Args::from([("item".to_owned(), "Cup".to_owned())]);
        assert!(terms(&reader, "add_to_cart", &none, Values::FromArgs).is_err());
    }

    #[test]
    fn a_scripted_login_is_covered_without_its_password() {
        let page = "<main><div role=form><label>User <input name=user></label>\
            <label>Password <input type=password name=password></label><button type=button>Log in</button></div></main>";
        let reader = Reader::new(page, URL);
        let args = Args::from([
            ("user".to_owned(), "ines".to_owned()),
            ("password".to_owned(), "hunter2".to_owned()),
        ]);
        let reading = terms(&reader, "login", &args, Values::FromArgs).unwrap();
        let f = find(&reader, "login").unwrap();
        let seal = sign(&reading, f, &args, [1; 16], (100, 200), &SECRET).unwrap();
        assert!(!serde_json::to_string(&seal).unwrap().contains("hunter2"));
        assert!(against(&seal, page).ok);
    }

    #[test]
    fn hex_round_trips() {
        assert_eq!(unhex::<3>(&hex(&[0, 171, 255])), Some([0, 171, 255]));
        assert_eq!(unhex::<1>("g0"), None);
        assert_eq!(unhex::<1>("é"), None);
        assert_eq!(unhex::<2>("00"), None);
    }
}
