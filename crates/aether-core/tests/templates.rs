//! Template signatures and the site cache.

#![allow(clippy::unwrap_used, clippy::expect_used)] // This file is a test.

mod common;

use aether_core::estimate_tokens;
use aether_core::extract::Doc;
use aether_core::intents::graph;
use aether_core::signature::{MAX_DISTANCE, Sites, distance, simhash, url_pattern};
use common::{page, pages};
use serde_json::json;

fn hash(name: &str) -> u64 {
    simhash(&Doc::parse(&page(name)))
}

#[test]
fn products_share_a_template_and_other_pages_do_not() {
    assert!(distance(hash("shop-product-mug"), hash("shop-product-lamp")) <= MAX_DISTANCE);
    assert!(distance(hash("shop-cart-before"), hash("shop-cart-after")) <= MAX_DISTANCE);
    for other in [
        "docs-guide",
        "docs-api",
        "shop-category",
        "shop-checkout",
        "news-article",
    ] {
        let d = distance(hash("shop-product-mug"), hash(other));
        assert!(d > MAX_DISTANCE, "{other} is only {d} bits away");
    }
}

#[test]
fn unrelated_fixtures_never_share_a_template() {
    let same_template = [
        ("shop-cart-after", "shop-cart-before"),
        ("shop-product-lamp", "shop-product-mug"),
    ];
    let all: Vec<(String, u64)> = pages().keys().map(|n| (n.clone(), hash(n))).collect();
    for (i, (a, ha)) in all.iter().enumerate() {
        for (b, hb) in &all[i + 1..] {
            let close = distance(*ha, *hb) <= MAX_DISTANCE;
            assert_eq!(
                close,
                same_template.contains(&(a, b)),
                "{a} and {b}: {} bits",
                distance(*ha, *hb)
            );
        }
    }
}

#[test]
fn the_signature_ignores_text_ids_and_list_length() {
    let list = |n: usize| {
        let items: String = (0..n)
            .map(|i| format!("<li class='item v{i}'><a href=/{i}>Entry {i}</a></li>"))
            .collect();
        simhash(&Doc::parse(&format!(
            "<main class=shop><h1>{n}</h1><ul class=all>{items}</ul></main>"
        )))
    };
    assert!(distance(list(20), list(31)) <= MAX_DISTANCE);
}

#[test]
fn url_patterns() {
    let pattern = |u: &str| url_pattern(u).map(|(o, p)| format!("{o} {p}"));
    assert_eq!(
        pattern("https://a.example/p/blue-mug?x=1#y").as_deref(),
        Some("https://a.example /p/*")
    );
    assert_eq!(
        pattern("https://a.example/user/42/posts").as_deref(),
        Some("https://a.example /user/*/posts")
    );
    assert_eq!(
        pattern("http://a.example:8080").as_deref(),
        Some("http://a.example:8080 /")
    );
    assert_eq!(pattern("file:///etc/passwd"), None);
    assert_eq!(pattern("not a url"), None);
}

#[test]
fn the_second_product_page_sends_only_its_data() {
    let mut sites = Sites::default();
    let mut visit = |name: &str, url: &str| {
        let doc = Doc::parse(&page(name));
        let g = graph(&doc, url);
        sites.visit(&doc, &g)
    };
    assert_eq!(
        visit("shop-product-mug", "https://shop.example/p/stoneware-mug"),
        None
    );
    let hit = visit("shop-product-lamp", "https://shop.example/p/harbour-lamp").unwrap();
    assert_eq!(hit["template"], "t1");
    assert_eq!(hit["data"]["title"], "Harbour lamp");
    assert_eq!(hit["data"]["price"], "£142.00");
    assert_eq!(hit["data"]["availability"], "Ships in 3 weeks");
    assert_eq!(hit["data"]["table"][0], json!(["Height", "41 cm"]));
    assert_eq!(
        hit["fns"]["add_to_cart"]["finish"]["values"],
        json!(["brass", "black"])
    );
    let tokens = estimate_tokens(hit.to_string().len());
    let page_tokens = estimate_tokens(page("shop-product-lamp").len());
    println!("{tokens} tokens instead of {page_tokens}: {hit}");
    assert!(tokens * 5 < page_tokens, "{tokens} of {page_tokens}");

    // A page of another shape under the same address pattern gets its own template.
    assert_eq!(visit("docs-guide", "https://shop.example/p/a-guide"), None);
    // The first page again: the fields that vary are sent, although they equal the sample.
    let again = visit("shop-product-mug", "https://shop.example/p/stoneware-mug").unwrap();
    assert_eq!(again["data"]["title"], "Stoneware mug");
    assert!(again.get("fns").is_none());
}
