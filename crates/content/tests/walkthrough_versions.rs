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

#[tokio::test(flavor = "multi_thread")]
async fn a_generated_panorama_on_its_own_gets_a_disclosure_and_an_inert_credit() {
    let k = kernel().await;
    let c = owner(&k);
    let credit = "Sample </script><script>throw 42</script>";
    let image = import(
        &c,
        "Virtual.jpg",
        &photo(300, 150, 16),
        json!({"rights":{"licence":"owned","uses":["web"],"attribution":credit},
            "provenance":{"origin":"generated"}}),
    )
    .await;
    let tour = call(
        &c,
        "content.project_save",
        json!({
            "kind":"walkthrough","title":"Fictional property","body":{
                "property":"{{DATA}} </title><script>throw 42</script>",
                "disclosure":" ",
                "rooms":[{"id":"room","name":"<!-- <script>","panorama":image["asset"]["id"]}]
            }
        }),
    )
    .await;
    let id = &tour["id"];
    call(&c, "content.review", json!({"id":id,"action":"approve","expected_version":1})).await;
    let page = call(&c, "content.walkthrough_export", json!({"id":id,"expected_version":1})).await;
    let html = String::from_utf8(
        chausar_content::store::get(&k, page["asset"]["sha256"].as_str().unwrap()).unwrap(),
    )
    .unwrap();
    assert!(html.contains("script-src 'sha256-"));
    assert!(!html.contains("<script>throw"));
    assert_eq!(html.matches("data:image/jpeg;base64,").count(), 1);
    let raw = html.split_once("id=\"data\">").unwrap().1.split_once("</script>").unwrap().0;
    assert!(!raw.contains('<'));
    let data: serde_json::Value = serde_json::from_str(raw).unwrap();
    assert!(data["disclosure"].as_str().unwrap().contains("made with AI"));
    let info = &data["rooms"][0]["panorama_info"];
    assert_eq!(info["generated"], true);
    assert_eq!(info["credit"], credit);
    assert_eq!(data["property"], tour["body"]["property"]);
}

#[tokio::test(flavor = "multi_thread")]
async fn walkthrough_reuse_needs_current_rights_and_a_live_output() {
    let k = kernel().await;
    let c = owner(&k);
    let owned = json!({"licence":"owned","uses":["web"]});
    let photo = import(&c, "Porch.jpg", &photo(200, 100, 5), json!({"rights":owned})).await;
    let source = &photo["asset"]["id"];
    let tour = call(
        &c,
        "content.project_save",
        json!({"kind":"walkthrough","title":"A small home",
        "body":{"property":"A small home","rooms":[{"id":"p","name":"Porch","panorama":source}]}}),
    )
    .await;
    let id = &tour["id"];
    call(&c, "content.review", json!({"id":id,"action":"approve"})).await;
    let input = json!({"id":id,"expected_version":1});
    // An existing project can still render after the source photo has been put away.
    call(&c, "content.asset_archive", json!({"id":source})).await;
    let page = call(&c, "content.walkthrough_export", input.clone()).await;
    let output = &page["asset"]["id"];
    let saved = chausar_content::store::get(&k, page["asset"]["sha256"].as_str().unwrap()).unwrap();
    // The identical bytes would reuse an archived *page*. Do not offer its dead download.
    call(&c, "content.asset_archive", json!({"id":output})).await;
    assert_eq!(c.call("content.walkthrough_export", input.clone()).await.unwrap_err().code, Code::Conflict);
    call(&c, "content.asset_restore", json!({"id":output})).await;
    assert_eq!(call(&c, "content.walkthrough_export", input.clone()).await["asset"]["id"], *output);
    // The page still exists, but every request to make it again rechecks consent.
    call(
        &c,
        "content.asset_update",
        json!({"id":source,"rights":{"licence":"owned","uses":["web"],"people":[{"consent":"refused"}]}}),
    )
    .await;
    assert_eq!(c.call("content.walkthrough_export", json!({"id":id})).await.unwrap_err().code, Code::Denied);
    assert_eq!(chausar_content::store::get(&k, page["asset"]["sha256"].as_str().unwrap()).unwrap(), saved);
    call(&c, "content.asset_update", json!({"id":source,"rights":owned})).await;
    assert_eq!(call(&c, "content.walkthrough_export", input).await["asset"]["id"], *output);
}
