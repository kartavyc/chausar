mod support;

use chausar_kernel::{Code, testkit::owner};
use serde_json::json;
use support::*;

#[tokio::test(flavor = "multi_thread")]
async fn an_approved_walkthrough_cannot_be_exported_or_replaced_from_a_stale_screen() {
    let k = kernel().await;
    let c = owner(&k);
    let image =
        import(&c, "Room.jpg", &photo(160, 80, 42), json!({"rights": {"licence":"owned", "uses":["web"]}}))
            .await;
    let tour = call(&c, "content.project_save", json!({
        "kind":"walkthrough", "title":"Oak Court", "body":{
            "property":"Oak Court", "rooms":[{"id":"room", "name":"Sun room", "photos":[image["asset"]["id"]]}]
        }
    })).await;
    let id = &tour["id"];
    let approve = |v| json!({"id":id,"action":"approve","expected_version":v,"expected_state":"draft"});
    call(&c, "content.review", approve(1)).await;
    let mut body = tour["body"].clone();
    body["rooms"][0]["name"] = json!("Roof garden");
    call(&c, "content.project_save", json!({"id":id, "version":1, "body":body})).await;
    let latest = call(&c, "content.review", approve(2)).await;

    for (op, input) in [
        ("content.walkthrough_export", json!({"id":id,"expected_version":1})),
        ("content.project_restore", json!({"id":id,"version":1,"expected_version":1})),
    ] {
        let error = c.call(op, input).await.unwrap_err();
        assert_eq!(error.code, Code::Conflict, "{op}");
    }
    assert_eq!(call(&c, "content.project_get", json!({"id":id})).await, latest);
    assert_eq!(call(&c, "content.assets", json!({"kind":"document"})).await["total"], 0);

    let page = call(&c, "content.walkthrough_export", json!({"id":id,"expected_version":2})).await;
    let html = chausar_content::store::get(&k, page["asset"]["sha256"].as_str().unwrap()).unwrap();
    let html = String::from_utf8(html).unwrap();
    assert!(html.contains("Roof garden") && !html.contains("Sun room"));
    // Older clients still export the approved tour. Re-exporting reuses the same page.
    assert_eq!(call(&c, "content.walkthrough_export", json!({"id":id})).await, page);

    // Two clients choose the same target on version 2. Only one can create version 3.
    let restore = json!({"id":id,"version":1,"expected_version":2});
    let (a, b) = tokio::join!(
        c.call("content.project_restore", restore.clone()),
        c.call("content.project_restore", restore),
    );
    let (ok, stale) = if a.is_ok() { (a, b) } else { (b, a) };
    let restored = ok.unwrap();
    assert_eq!(stale.unwrap_err().code, Code::Conflict);
    assert_eq!(restored["version"], 3);
    assert_eq!(restored["state"], "draft");
    assert_eq!(restored["body"], tour["body"]);
    assert_eq!(
        c.call("content.walkthrough_export", json!({"id":id, "expected_version":3})).await.unwrap_err().code,
        Code::NotAllowedNow,
    );
    let legacy = call(&c, "content.project_restore", json!({"id":id,"version":2})).await;
    assert_eq!(legacy["version"], 4);
    assert_eq!(legacy["body"], body);
}
