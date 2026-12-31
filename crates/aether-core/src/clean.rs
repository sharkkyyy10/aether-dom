//! Decides which elements a reader or an agent should never see.

use scraper::node::Element;

const NEVER: [&str; 9] = [
    "script", "style", "noscript", "iframe", "template", "head", "object", "embed", "datalist",
];

const AD_TOKENS: [&str; 16] = [
    "ad",
    "ads",
    "advert",
    "adverts",
    "advertisement",
    "adsbygoogle",
    "adbox",
    "adslot",
    "sponsored",
    "doubleclick",
    "taboola",
    "outbrain",
    "gtm",
    "tracker",
    "tracking-pixel",
    "google-ads",
];

const AD_PREFIXES: [&str; 6] = ["ad-", "ads-", "ad_", "ads_", "div-gpt-ad", "google_ads"];

/// True when the element and everything inside it is left out of the graph.
#[must_use]
pub fn is_dropped(el: &Element) -> bool {
    let tag = el.name();
    if NEVER.contains(&tag) {
        return true;
    }
    // Some pages hide the whole document until a script runs. That is a loading trick, not a choice to
    // hide the page, so the two root elements are never dropped.
    if matches!(tag, "html" | "body") {
        return false;
    }
    is_hidden(el) || (tag != "main" && is_ad(el))
}

/// True when a visitor sees nothing of the element. An advert is seen, although the graph leaves it out.
#[must_use]
pub fn is_unseen(el: &Element) -> bool {
    NEVER.contains(&el.name()) || (!matches!(el.name(), "html" | "body") && is_hidden(el))
}

fn is_hidden(el: &Element) -> bool {
    if el.attr("hidden").is_some() || (el.name() == "dialog" && el.attr("open").is_none()) {
        return true;
    }
    if el
        .attr("aria-hidden")
        .is_some_and(|v| v.trim().eq_ignore_ascii_case("true"))
    {
        return true;
    }
    el.attr("style").is_some_and(|style| {
        style
            .split(';')
            .filter_map(|rule| rule.split_once(':'))
            .any(|(key, value)| {
                let value = value.to_ascii_lowercase();
                let value = value.trim_end_matches("!important").trim();
                match key.trim().to_ascii_lowercase().as_str() {
                    "display" => value == "none",
                    "visibility" => value == "hidden",
                    _ => false,
                }
            })
    })
}

fn is_ad(el: &Element) -> bool {
    let id = el.attr("id").unwrap_or_default();
    let class = el.attr("class").unwrap_or_default();
    class.split_whitespace().chain([id]).any(|token| {
        let token = token.to_ascii_lowercase();
        AD_TOKENS.contains(&token.as_str()) || AD_PREFIXES.iter().any(|p| token.starts_with(p))
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use scraper::{Html, Selector};

    fn dropped(html: &str) -> bool {
        let doc = Html::parse_fragment(html);
        let any = Selector::parse("[data-x]").unwrap();
        is_dropped(doc.select(&any).next().unwrap().value())
    }

    #[test]
    fn hidden_elements_go() {
        for s in [
            "<div data-x hidden>",
            "<div data-x aria-hidden=TRUE>",
            "<div data-x style='color:red; Display : none !important'>",
            "<div data-x style='visibility:hidden'>",
            "<dialog data-x>",
            "<iframe data-x></iframe>",
            "<div data-x class='box ad-slot'>",
            "<div data-x id='google_ads_1'>",
        ] {
            assert!(dropped(s), "{s}");
        }
    }

    #[test]
    fn visible_elements_stay() {
        for s in [
            "<div data-x aria-hidden=false>",
            "<div data-x style='display:grid'>",
            "<div data-x class='add header shadow'>",
            "<main data-x class='ads'>",
            "<dialog data-x open>",
        ] {
            assert!(!dropped(s), "{s}");
        }
    }

    #[test]
    fn a_hidden_body_is_a_loading_trick() {
        let doc = Html::parse_document("<body style='display:none'><p>x");
        let body = Selector::parse("body").unwrap();
        assert!(!is_dropped(doc.select(&body).next().unwrap().value()));
    }
}
