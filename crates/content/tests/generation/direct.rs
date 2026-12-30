//! Use the same loopback adapters as the order and receipt tests. A review is a read,
//! including when the editor has forgotten the submitted key.
use super::*;

const CHECK: &str = "content.generation_review";

async fn priced(c: &Ctx, provider: &str) -> Value {
    let mut i = json!({"kind":"image","prompt":"Woven cloth","provider":provider,"count":1});
    i["expected_quote"] = call(c, "content.generate_quote", i.clone()).await;
    i
}

fn confirm(i: &Value, review: &Value) -> Value {
    let mut input = i.clone();
    assert!(review["order_key"].as_str().unwrap().starts_with("direct:"));
    input["order_key"] = review["order_key"].clone();
    input["confirm_cost"] = json!(true);
    input
}

#[tokio::test(flavor = "multi_thread")]
async fn a_lost_reply_and_a_new_editor_recover_one_order_and_receipt_even_after_restart() {
    let home = testkit::temp_home();
    let f = serve().await;
    let (request, submitted, id) = {
        let k = open(home.clone());
        connect(&k, "openai", &f.base(), "openai_images");
        let c = owner(&k);
        limit(&c, 1).await;
        let request = priced(&c, "openai_images").await;
        let review = call(&c, CHECK, request.clone()).await;
        assert!(review["previous"].is_null());
        let submitted = confirm(&request, &review);
        assert!(call(&c, CHECK, submitted.clone()).await["previous"].is_null());
        assert_eq!(call(&c, CHECK, request.clone()).await, review);
        assert_eq!(spend(&c).await["open_units"], 0);
        let (a, b) = race(&c, submitted.clone(), submitted.clone()).await;
        let first = a.unwrap();
        assert_eq!(first, b.unwrap());
        assert_eq!(spend(&c).await["open_units"], 1);
        (request, submitted, first["generation"]["id"].as_str().unwrap().to_owned())
    };
    let k = open(home);
    let c = owner(&k);
    let found = call(&c, CHECK, request.clone()).await;
    assert_eq!(found["previous"]["id"], id);
    assert!(found["order_key"].is_null());
    assert_eq!(call(&c, CHECK, submitted.clone()).await, found);
    assert_eq!(call(&c, "content.generate", submitted.clone()).await["generation"], found["previous"]);
    assert_eq!(f.hits("openai"), 0);
    k.start().await.unwrap();
    let done = settle(&k, &c, &id).await;
    assert_eq!(done["state"], "done");
    assert!(done["receipt_id"].is_string());
    let mut explicit = request.clone();
    explicit["model"] = done["model"].clone();
    let again = call(&c, CHECK, explicit).await;
    assert_eq!(again["previous"], done);
    assert_ne!(again["order_key"], submitted["order_key"]);
    assert_eq!(call(&c, "content.generate", submitted.clone()).await["generation"], done);
    assert_eq!(call(&c, "content.generations", json!({})).await, json!([done]));
    let receipts: i64 = c
        .read(|db| {
            Ok(db.query_row(
                "SELECT count(*) FROM receipts WHERE workspace_id=? AND tool='content.generate'",
                [c.workspace()?],
                |r| r.get(0),
            )?)
        })
        .unwrap();
    assert_eq!(receipts, 1);
    assert_eq!(f.hits("openai"), 1);

    // A second purchase needs its own explicit confirmation. An old status check
    // still names the first receipt, even with two matching requests on file.
    let next = confirm(&request, &again);
    let second = call(&c, "content.generate", next).await;
    assert_ne!(second["generation"]["id"], id);
    assert_eq!(call(&c, CHECK, request).await["previous"]["id"], second["generation"]["id"]);
    assert_eq!(call(&c, CHECK, submitted).await["previous"]["receipt_id"], done["receipt_id"]);
    k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn direct_review_does_not_repeat_an_ambiguous_job_or_lose_it_after_account_changes() {
    let f = serve().await;
    f.hit("missing-id");
    let k = kernel().await;
    connect(&k, "fal", &f.base(), "fal");
    let c = owner(&k);
    let i = priced(&c, "fal").await;
    let submitted = confirm(&i, &call(&c, CHECK, i.clone()).await);
    let placed = call(&c, "content.generate", submitted.clone()).await;
    let id = placed["generation"]["id"].as_str().unwrap();
    let uncertain = wait_state(&c, id, "uncertain").await;
    let found = call(&c, CHECK, i.clone()).await;
    assert_eq!(found["previous"], uncertain);
    assert!(found["order_key"].is_null());
    assert_eq!(call(&c, "content.generate", submitted.clone()).await["generation"], uncertain);
    let shop = call(&c, "workspaces.create", json!({"name":"Shop","kind":"business","timezone":"UTC"})).await;
    let other = k.ctx(Actor::Owner, shop["id"].as_str());
    assert!(call(&other, CHECK, submitted.clone()).await["previous"].is_null());
    assert!(agent(&k, "artist").call(CHECK, submitted.clone()).await.is_err());
    call(&c, "content.record_charge", json!({"id":id,"amount":"0.09","currency":"USD"})).await;
    let reviewed = call(&c, CHECK, i.clone()).await;
    assert!(reviewed["order_key"].is_string());
    k.db().write(|tx| k.vault().put(tx, "connection:con_fal:token", &Secret::new("replacement"))).unwrap();
    let changed = call(&c, CHECK, i.clone()).await;
    assert!(changed["previous"].is_null());
    assert_ne!(changed["order_key"], reviewed["order_key"]);
    assert_eq!(c.call("content.generate", confirm(&i, &reviewed)).await.unwrap_err().code, Code::Conflict);
    assert_eq!(call(&c, CHECK, submitted).await["previous"]["id"], id);
    assert_eq!(f.hits("fal"), 1);
    k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn direct_confirmation_covers_price_contents_and_the_bytes_that_leave() {
    let f = serve().await;
    let k = open(testkit::temp_home());
    connect(&k, "gemini", &f.base(), "gemini_images");
    let c = owner(&k);
    let a = import(&c, "Cup.jpg", &photo(300, 200, 1), json!({})).await["asset"]["id"].clone();
    let b = import(&c, "Scarf.jpg", &photo(300, 200, 2), json!({})).await["asset"]["id"].clone();
    let mut i = priced(&c, "gemini_images").await;
    i["refs"] = json!([a, b]);
    let review = call(&c, CHECK, i.clone()).await;
    let submitted = confirm(&i, &review);
    for (field, value) in [
        ("prompt", json!("Different cloth")),
        ("refs", json!([b, a])),
        ("aspect", json!("9:16")),
        ("model", json!("gemini-2.5-flash-image")),
    ] {
        let mut changed = i.clone();
        changed[field] = value;
        changed["expected_quote"] = call(&c, "content.generate_quote", changed.clone()).await;
        assert_ne!(call(&c, CHECK, changed.clone()).await["order_key"], review["order_key"]);
        assert_eq!(
            c.call("content.generate", confirm(&changed, &review)).await.unwrap_err().code,
            Code::Conflict
        );
    }
    let mut stale = submitted.clone();
    stale["expected_quote"]["amount"]["minor"] = json!(99);
    assert_eq!(call(&c, "content.generate", stale).await["needs_confirmation"], true);
    assert_eq!(call(&c, "content.generations", json!({})).await, json!([]));
    let placed = call(&c, "content.generate", submitted).await;
    let (_, path) = chausar_content::assets::path(&c, a.as_str().unwrap()).unwrap();
    std::fs::write(path, photo(300, 200, 77)).unwrap();
    k.start().await.unwrap();
    let done = settle(&k, &c, placed["generation"]["id"].as_str().unwrap()).await;
    assert_eq!(done["state"], "failed");
    assert_eq!(f.hits("gemini"), 0);
    k.shutdown().await;
}
