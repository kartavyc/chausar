use super::*;
use axum::http::Uri;

pub(super) fn index(q: &HashMap<String, String>) -> usize {
    q.get("page").map_or(0, |value| value.parse().unwrap())
}

pub(super) fn response(
    headers: &HeaderMap,
    uri: &Uri,
    q: &HashMap<String, String>,
    rows: Value,
    last_page: usize,
) -> Json<Value> {
    let page = index(q);
    if page == last_page {
        return Json(json!({"value":rows}));
    }
    let host = headers["host"].to_str().unwrap();
    let mut next = url::Url::parse(&format!("http://{host}{}", uri.path())).unwrap();
    next.query_pairs_mut()
        .extend_pairs(q.iter().filter(|(key, _)| key.as_str() != "page"))
        .append_pair("page", &(page + 1).to_string());
    Json(json!({"value":rows,"@odata.nextLink":next.as_str()}))
}

#[tokio::test]
async fn resumes_listing_and_messages_across_page_limits_without_replaying_history() {
    let (k, c, g, _) = fixture().await;
    let (id, step) = start(&c).await;
    callback(step).await;
    let before = k.now();
    sync(&c, &id, true).await;
    review_changes::poll_through(&k, &c, &id, before).await;

    let at = k.now() + 3 * SECOND;
    let newest = incoming("newest", PEER, at, "First page");
    *g.messages.lock().unwrap() = vec![
        newest.clone(),
        newest,
        incoming("tail", PEER, at - SECOND, "After the page limit"),
        review_changes::edited(&incoming("history", PEER, before - SECOND, "Old chat"), at, "Old edit"),
    ];
    g.paged_scan.store(true, Ordering::SeqCst);
    review_changes::poll_through(&k, &c, &id, at).await;
    assert_eq!(*g.listing_pages.lock().unwrap(), (0..=160).collect::<Vec<_>>());
    assert_eq!(*g.message_pages.lock().unwrap(), (0..=161).collect::<Vec<_>>());
    assert_eq!(inbound_count(&c), 2);
    assert!(
        view(&c).await["messages"].as_array().unwrap().iter().any(|m| m["text"] == "After the page limit")
    );

    review_changes::poll_through(&k, &c, &id, k.now() + SECOND).await;
    assert_eq!(inbound_count(&c), 2);
    k.shutdown().await;
}
