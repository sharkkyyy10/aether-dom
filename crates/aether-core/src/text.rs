//! Small text helpers shared by every stage: folding, clipping, naming and value recognition.

/// Longest accessible name kept, in characters.
pub const NAME_CHARS: usize = 80;

/// Lower-cases and removes the accents used by western European languages, so that
/// "Déjà" and "deja" compare equal.
#[must_use]
pub fn fold(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars().flat_map(char::to_lowercase) {
        match c {
            'à' | 'á' | 'â' | 'ã' | 'ä' | 'å' => out.push('a'),
            'ç' => out.push('c'),
            'è' | 'é' | 'ê' | 'ë' => out.push('e'),
            'ì' | 'í' | 'î' | 'ï' => out.push('i'),
            'ñ' => out.push('n'),
            'ò' | 'ó' | 'ô' | 'õ' | 'ö' | 'ø' => out.push('o'),
            'ù' | 'ú' | 'û' | 'ü' => out.push('u'),
            'ý' | 'ÿ' => out.push('y'),
            'œ' => out.push_str("oe"),
            'æ' => out.push_str("ae"),
            'ß' => out.push_str("ss"),
            '’' | '‘' => out.push('\''),
            '\u{300}'..='\u{36f}' => {}
            _ => out.push(c),
        }
    }
    out
}

/// Collapses runs of white space to one space and trims both ends.
#[must_use]
pub fn squeeze(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for word in s.split_whitespace() {
        if !out.is_empty() {
            out.push(' ');
        }
        out.push_str(word);
    }
    out
}

/// `clip(&squeeze(s), max)` without reading more of `s` than needed. Pages nest, and the text of an outer
/// element is asked for as often as that of an inner one.
#[must_use]
pub fn squeeze_clip(s: &str, max: usize) -> String {
    let mut out = String::new();
    let mut left = max + 1;
    for word in s.split_whitespace() {
        if !out.is_empty() {
            out.push(' ');
            left -= 1;
        }
        for c in word.chars().take(left) {
            out.push(c);
            left -= 1;
        }
        if left == 0 {
            break;
        }
    }
    clip(&out, max)
}

/// Cuts a string to at most `max` characters, marking the cut with an ellipsis.
#[must_use]
pub fn clip(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        return s.to_owned();
    }
    let mut out: String = s.chars().take(max.saturating_sub(1)).collect();
    out.truncate(out.trim_end().len());
    out.push('…');
    out
}

/// Splits into folded words. Punctuation, underscores, hyphens and camelCase humps are boundaries.
#[must_use]
pub fn words(s: &str) -> Vec<String> {
    let mut spaced = String::with_capacity(s.len() + 8);
    let mut lower_before = false;
    for c in s.chars() {
        if c.is_uppercase() && lower_before {
            spaced.push(' ');
        }
        lower_before = c.is_lowercase() || c.is_ascii_digit();
        spaced.push(c);
    }
    fold(&spaced)
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(str::to_owned)
        .collect()
}

/// True when the folded words of `text` contain `phrase` as consecutive whole words.
#[must_use]
pub fn has_phrase(text: &[String], phrase: &str) -> bool {
    let want: Vec<&str> = phrase.split(' ').collect();
    text.windows(want.len())
        .any(|w| w.iter().zip(&want).all(|(a, b)| a == b))
}

/// True when any of the phrases occurs.
#[must_use]
pub fn has_any(text: &[String], phrases: &[&str]) -> bool {
    phrases.iter().any(|p| has_phrase(text, p))
}

/// A `snake_case` ASCII identifier made of at most `max_words` words, or `None` if nothing usable is left.
#[must_use]
pub fn snake(s: &str, max_words: usize) -> Option<String> {
    let parts: Vec<String> = words(s)
        .into_iter()
        .map(|w| {
            w.chars()
                .filter(char::is_ascii_alphanumeric)
                .collect::<String>()
        })
        .filter(|w| !w.is_empty())
        .take(max_words)
        .collect();
    let joined = parts.join("_");
    match joined.chars().next() {
        None => None,
        Some(c) if c.is_ascii_digit() => Some(format!("n{joined}")),
        Some(_) => Some(joined),
    }
}

fn numeric_core(s: &str) -> bool {
    let mut digits = 0;
    for c in s.chars() {
        match c {
            '0'..='9' => digits += 1,
            '.' | ',' | ' ' | '\u{a0}' | '\u{202f}' | '\'' => {}
            _ => return false,
        }
    }
    // With several separators, everything between the first and the last must be a thousands group.
    let groups: Vec<&str> = s.trim().split(|c: char| !c.is_ascii_digit()).collect();
    let grouped = groups.len() <= 2 || groups[1..groups.len() - 1].iter().all(|g| g.len() == 3);
    digits > 0 && digits <= 15 && grouped
}

fn signless(s: &str) -> &str {
    s.trim().trim_start_matches(['+', '-', '−']).trim_start()
}

/// Plain numbers, with thousands separators, a sign or a percent mark.
#[must_use]
pub fn is_number(s: &str) -> bool {
    numeric_core(signless(s).trim_end_matches('%').trim_end())
}

const CURRENCIES: [&str; 22] = [
    "£", "$", "€", "¥", "₹", "zł", "kr", "eur", "usd", "gbp", "chf", "sek", "nok", "dkk", "pln",
    "jpy", "inr", "cad", "aud", "us$", "ca$", "r$",
];

/// An amount with a currency sign or code on either side.
#[must_use]
pub fn is_money(s: &str) -> bool {
    let folded = s.trim().to_lowercase();
    let body = signless(&folded);
    CURRENCIES.iter().any(|c| {
        let rest = body.strip_prefix(c).or_else(|| body.strip_suffix(c));
        rest.is_some_and(|r| numeric_core(signless(r)))
    })
}

const MONTHS: [&str; 24] = [
    "jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov", "dec", "janv",
    "fevr", "mars", "avr", "mai", "juin", "juil", "aout", "sept", "octo", "nove", "dece",
];

/// ISO dates, `dd/mm/yyyy` style dates and dates with a month name.
#[must_use]
pub fn is_date(s: &str) -> bool {
    let s = s.trim();
    let day = s.split(['T', ' ']).next().unwrap_or(s);
    for sep in ['-', '/', '.'] {
        let parts: Vec<&str> = day.split(sep).collect();
        if parts.len() == 3 && parts.iter().all(|p| p.bytes().all(|b| b.is_ascii_digit())) {
            let lens = (parts[0].len(), parts[1].len(), parts[2].len());
            return matches!(lens, (4, 1..=2, 1..=2) | (1..=2, 1..=2, 2 | 4));
        }
    }
    let w = words(s);
    let month = w.iter().any(|w| {
        MONTHS
            .iter()
            .any(|m| w.starts_with(m) && w.len() <= 9 && w.chars().all(char::is_alphabetic))
    });
    let year = w.iter().any(|w| {
        w.len() == 4 && w.bytes().all(|b| b.is_ascii_digit()) && matches!(&w[..2], "19" | "20")
    });
    month && year && w.len() <= 4
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn folds_accents_and_quotes() {
        assert_eq!(fold("Déjà Œuvre l’été"), "deja oeuvre l'ete");
    }

    #[test]
    fn clips_on_character_boundaries() {
        assert_eq!(clip("élan", 4), "élan");
        assert_eq!(clip("élancé", 4), "éla…");
    }

    #[test]
    fn snake_names() {
        assert_eq!(snake("user[email]", 4).as_deref(), Some("user_email"));
        assert_eq!(snake("priceMax", 4).as_deref(), Some("price_max"));
        assert_eq!(
            snake("Créer un compte", 4).as_deref(),
            Some("creer_un_compte")
        );
        assert_eq!(snake("3 rooms", 4).as_deref(), Some("n3_rooms"));
        assert_eq!(snake("日本語", 4), None);
    }

    #[test]
    fn phrases_match_whole_words_only() {
        let w = words("Add to Cart");
        assert!(has_phrase(&w, "add to cart"));
        assert!(!has_phrase(&words("Add to cartography"), "add to cart"));
    }

    #[test]
    fn recognises_values() {
        for s in ["12", "-3%", "1,204", "+12%", "48 210", "0.1070"] {
            assert!(is_number(s), "{s}");
        }
        for s in ["£24.00", "8,50 €", "CHF 1,000.00", "$0.00", "-€5"] {
            assert!(is_money(s), "{s}");
            assert!(!is_number(s), "{s}");
        }
        for s in ["2026-12-01", "02/12/2026", "2 Nov 2026", "3 décembre 2026"] {
            assert!(is_date(s), "{s}");
        }
        for s in [
            "01530 555 101a",
            "yes",
            "",
            "marching 2020 with a band now",
            "1.2.3.4",
        ] {
            assert!(!is_number(s) && !is_money(s) && !is_date(s), "{s}");
        }
    }
}
