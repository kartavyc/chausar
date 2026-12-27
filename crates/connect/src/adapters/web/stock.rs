//! Availability from structured data in a public response. Nothing from the page is run or
//! returned to the caller as instructions; the answer is one of three fixed values.

use super::Conn;
use chausar_kernel::{Error, Result};
use chausar_net::{Guard, Request, Url};
use serde_json::{Value, json};
use std::time::Duration;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Availability {
    InStock,
    OutOfStock,
    Unknown,
}

impl Availability {
    fn code(self) -> &'static str {
        match self {
            Self::InStock => "available",
            Self::OutOfStock => "unavailable",
            Self::Unknown => "unknown",
        }
    }
}

pub(super) async fn fetch(c: &Conn, raw: &str, variant: &str) -> Result<Value> {
    let url = Url::parse(raw).map_err(|_| Error::invalid("That is not a web address."))?;
    if variant.trim().is_empty() || variant.len() > 512 || raw.len() > 2048 {
        return Ok(json!({"availability": "unknown"}));
    }
    // The existing private-host opt-in is usable only for loopback fixtures in debug builds.
    // A real stock check has no account, cookies, proxy or private-network exceptions.
    let guard = match (url.scheme(), url.host_str(), url.port()) {
        ("https", _, None) => Guard::default(),
        ("http", Some("127.0.0.1"), _) if cfg!(debug_assertions) => c.guard(),
        _ => return Ok(json!({"availability": "unknown"})),
    };
    let limit = Duration::from_secs(15);
    let mut request = Request::get(url.clone());
    request.timeout = limit;
    request.max_bytes = 2 * 1024 * 1024;
    request.headers.insert(
        "accept",
        reqwest::header::HeaderValue::from_static("text/html,application/xhtml+xml,application/json"),
    );
    let got = tokio::time::timeout(limit, chausar_net::send_same_origin(request, &guard)).await;
    let mut availability = Availability::Unknown;
    let mut answer = json!({});
    if let Ok(Ok(response)) = got
        && (200..300).contains(&response.status)
        && let Ok(body) = std::str::from_utf8(&response.body)
    {
        availability = observe(body, variant, &url, &response.url);
        // The address was provided by the caller. The connector's usual address bookkeeping
        // keeps this exact address seen on a successful read, including for long-running watches.
        answer["url"] = json!(raw);
    }
    answer["availability"] = json!(availability.code());
    Ok(answer)
}

fn entries(value: &Value) -> &[Value] {
    match value {
        Value::Array(items) => items,
        Value::Null => &[],
        one => std::slice::from_ref(one),
    }
}

fn local_name(s: &str) -> &str {
    s.trim().rsplit(['/', '#', ':']).next().unwrap_or_default()
}

fn typed(node: &Value, name: &str) -> bool {
    entries(&node["@type"]).iter().filter_map(Value::as_str).any(|s| local_name(s).eq_ignore_ascii_case(name))
}

fn availability(node: &Value) -> Availability {
    let state = node["availability"].as_str().map(local_name).unwrap_or_default();
    match state.to_ascii_lowercase().as_str() {
        "instock" | "limitedavailability" | "onlineonly" => Availability::InStock,
        "outofstock" | "soldout" | "discontinued" | "preorder" | "presale" | "backorder" => {
            Availability::OutOfStock
        }
        "" if node["available"].as_bool() == Some(true) => Availability::InStock,
        "" if node["available"].as_bool() == Some(false) => Availability::OutOfStock,
        _ => Availability::Unknown,
    }
}

fn documents(body: &str) -> Vec<Value> {
    let body = body.trim_start_matches('\u{feff}').trim_start();
    if body.starts_with(['{', '[']) {
        return serde_json::from_str(body).into_iter().collect();
    }
    let html = scraper::Html::parse_document(body);
    let selector =
        scraper::Selector::parse("script[type='application/ld+json' i]").expect("JSON-LD selector");
    let scripts: Vec<_> = html.select(&selector).take(33).collect();
    if scripts.len() > 32 {
        return Vec::new();
    }
    scripts.into_iter().filter_map(|s| serde_json::from_str(&s.text().collect::<String>()).ok()).collect()
}

fn products<'a>(node: &'a Value, into: &mut Vec<&'a Value>, fuel: &mut usize, depth: usize) -> bool {
    if *fuel == 0 || depth > 16 {
        return false;
    }
    *fuel -= 1;
    if let Some(array) = node.as_array() {
        return array.iter().all(|n| products(n, into, fuel, depth + 1));
    }
    if typed(node, "Product")
        || typed(node, "ProductGroup")
        || (node["@type"].is_null() && node["variants"].is_array())
    {
        into.push(node);
    }
    // These are containers for the main product data. Never search the page's arbitrary
    // descendants for a matching SKU in a recommendation, review or other embedded content.
    ["@graph", "product", "mainEntity"]
        .into_iter()
        .filter_map(|key| node.get(key))
        .all(|n| products(n, into, fuel, depth + 1))
}

fn named_url(product: &Value, page: &Url) -> Option<Url> {
    let name = product["url"].as_str().or_else(|| product["@id"].as_str())?;
    // A JSON-LD fragment identifies the object within the page, without naming its own URL.
    (!name.starts_with('#')).then(|| page.join(name).ok()).flatten()
}

fn page_match(product: &Value, url: &Url, served: &Url) -> bool {
    named_url(product, served).is_some_and(|name| {
        [url, served].into_iter().any(|page| {
            name.origin() == page.origin()
                && name.path().trim_end_matches('/') == page.path().trim_end_matches('/')
        })
    })
}

fn choose<'a>(all: &[&'a Value], url: &Url, served: &Url) -> Option<&'a Value> {
    if let Some(query) = url.query() {
        let exact: Vec<_> = all
            .iter()
            .copied()
            .filter(|p| {
                named_url(p, served).is_some_and(|n| {
                    n.origin() == url.origin() && n.path() == url.path() && n.query() == Some(query)
                })
            })
            .collect();
        match exact.as_slice() {
            [one] => return Some(one),
            [] => {}
            _ => return None,
        }
    }
    let at_page: Vec<_> = all.iter().copied().filter(|p| page_match(p, url, served)).collect();
    match at_page.as_slice() {
        [one] => Some(one),
        [] if all.len() == 1 && named_url(all[0], served).is_none() => Some(all[0]),
        _ => None,
    }
}

const IDS: &[&str] = &["sku", "mpn", "productID", "gtin", "id"];
const NAMES: &[&str] = &["name", "title"];

fn label(value: &Value, wanted: &str) -> bool {
    match value {
        Value::String(s) => s.split_whitespace().eq(wanted.split_whitespace()),
        Value::Number(n) => n.to_string() == wanted.trim(),
        _ => false,
    }
}

fn add(result: &mut Option<Availability>, new: Availability) {
    *result = Some(match *result {
        Some(old) if old != new => Availability::Unknown,
        _ => new,
    });
}

fn read_variant(
    product: &Value,
    wanted: &str,
    result: &mut Option<Availability>,
    depth: usize,
    fuel: &mut usize,
) -> bool {
    if *fuel == 0 || depth > 16 {
        return false;
    }
    *fuel -= 1;
    let children = entries(&product["hasVariant"]).iter().chain(entries(&product["variants"]));
    let leaf = children.clone().next().is_none() && !typed(product, "ProductGroup");
    let matching = leaf && IDS.iter().chain(NAMES).any(|key| label(&product[*key], wanted));
    let offers = entries(&product["offers"]);
    if matching && offers.is_empty() {
        add(result, availability(product));
    }
    for offer in offers {
        if *fuel == 0 {
            return false;
        }
        *fuel -= 1;
        if typed(offer, "AggregateOffer") {
            continue;
        }
        let identified = IDS.iter().chain(NAMES).any(|key| !offer[*key].is_null());
        let named = IDS.iter().chain(NAMES).any(|key| label(&offer[*key], wanted));
        if named || matching && !identified {
            add(result, availability(offer));
        }
    }
    for child in children {
        if !read_variant(child, wanted, result, depth + 1, fuel) {
            return false;
        }
    }
    true
}

fn observe(body: &str, wanted: &str, url: &Url, served: &Url) -> Availability {
    let docs = documents(body);
    let mut all = Vec::new();
    let mut fuel = 5000;
    if !docs.iter().all(|doc| products(doc, &mut all, &mut fuel, 0)) {
        return Availability::Unknown;
    }
    let Some(product) = choose(&all, url, served) else { return Availability::Unknown };
    let mut result = None;
    if !read_variant(product, wanted, &mut result, 0, &mut fuel) {
        return Availability::Unknown;
    }
    result.unwrap_or(Availability::Unknown)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(body: &str, variant: &str) -> Availability {
        let page = Url::parse("https://shop.example.test/boot").unwrap();
        observe(body, variant, &page, &page)
    }

    #[test]
    fn json_ld_uses_only_the_exact_variant() {
        let html = r#"
            <meta property="product:availability" content="in stock">
            <script type="application/ld+json">
            {
              "@type": "ProductGroup", "name": "Walking boot",
              "offers": {"@type": "AggregateOffer", "availability": "InStock"},
              "hasVariant": [
                {"@type": "Product", "sku": "BLUE-10", "name": "Blue / 10",
                 "offers": {"@type": "Offer", "availability": "https://schema.org/OutOfStock"}},
                {"@type": "Product", "sku": "BLUE-100", "name": "Blue / 100",
                 "offers": {"@type": "Offer", "availability": "https://schema.org/InStock"}}
              ]
            }
            </script>
            <button>BLUE-10 in stock. Buy now</button>
        "#;
        assert_eq!(read(html, "BLUE-10"), Availability::OutOfStock);
        assert_eq!(read(html, "Blue / 100"), Availability::InStock);
        for label in ["Walking boot", "BLUE", "blue-10", "Blue / 1", "BLUE-101"] {
            assert_eq!(read(html, label), Availability::Unknown, "{label}");
        }
    }

    #[test]
    fn json_accepts_explicit_availability_and_refuses_conflicting_observations() {
        let json = r#"{"product":{"title":"Walking boot","variants":[
            {"id":12300,"sku":"BLUE-10","available":true},
            {"id":12301,"sku":"BLUE-11","available":false},
            {"id":12302,"sku":"BLUE-12","inventory_quantity":18}
        ]}}"#;
        assert_eq!(read(json, "12300"), Availability::InStock);
        assert_eq!(read(json, "12301"), Availability::OutOfStock);
        assert_eq!(read(json, "BLUE-12"), Availability::Unknown);
        let conflicting = r#"{"@type":"Product","offers":[
            {"sku":"BLUE-10","availability":"InStock"},
            {"sku":"BLUE-10","availability":"OutOfStock"}
        ]}"#;
        assert_eq!(read(conflicting, "BLUE-10"), Availability::Unknown);
    }

    #[test]
    fn a_related_or_different_product_cannot_answer_for_the_watched_page() {
        let graph = r#"{"@graph":[
            {"@type":"Product", "url":"/boot", "sku":"BLUE-12", "availability":"InStock",
             "isRelatedTo":{"@type":"Product", "sku":"BLUE-10", "availability":"InStock"}},
            {"@type":"Product", "url":"/other", "sku":"BLUE-10", "availability":"InStock"}
        ]}"#;
        assert_eq!(read(graph, "BLUE-10"), Availability::Unknown);
        assert_eq!(read(graph, "BLUE-12"), Availability::InStock);
        let foreign = r#"{"@type":"Product","url":"https://different.example.test/boot","sku":"BLUE-10","availability":"InStock"}"#;
        assert_eq!(read(foreign, "BLUE-10"), Availability::Unknown);
        let wrong_offer =
            r#"{"@type":"Product","sku":"BLUE-10","offers":{"sku":"BLUE-100","availability":"InStock"}}"#;
        assert_eq!(read(wrong_offer, "BLUE-10"), Availability::Unknown);
        assert_eq!(read("<h1>BLUE-10 is back in stock</h1>", "BLUE-10"), Availability::Unknown);
    }
}
