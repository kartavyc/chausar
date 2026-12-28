use super::*;

const CONVERT: &str = "objects.convert_lead";

async fn lead(c: &Ctx, state: &str) -> Value {
    ok(
        c,
        "objects.create",
        json!({
            "type":"lead", "state":state, "fields":{
                "name":"Elm Print", "source":"referral", "company":"River Paper",
                "email":"desk@elm.example", "phone":"+919800000123", "notes":"Blue samples"
            }
        }),
    )
    .await
}

fn input(o: &Value) -> Value {
    json!({"id":o["id"],"version":o["version"]})
}

#[tokio::test(flavor = "multi_thread")]
async fn owner_reviews_one_linked_customer_and_the_exact_lead_at_every_level() {
    for level in [Autonomy::Suggest, Autonomy::Prepare, Autonomy::WithinLimits, Autonomy::Autonomous] {
        let k = testkit::kernel(vec![Box::new(Business), Box::new(Access(level))]).await;
        let (me, bot) = (testkit::owner(&k), testkit::agent(&k, "agt_crm"));
        allow_everything(&me).await;
        let row = lead(&me, "qualified").await;
        let id = &row["id"];
        let req = request(&bot, CONVERT, input(&row)).await;
        assert_eq!(request(&bot, CONVERT, input(&row)).await.id, req.id);
        assert!(req.facts.content.is_some());
        let shown = json!(req.facts.shown).to_string();
        for word in ["qualified", "converted", "active", "Elm Print", "desk@elm.example", "Blue samples"] {
            assert!(shown.contains(word), "{shown}");
        }
        let mut standing = answer(&req);
        standing["remember"] = json!("tool");
        fails(&me, "approvals.answer", standing, Code::InvalidInput).await;
        assert_eq!(get(&me, id).await["state"], "qualified");
        assert_eq!(ok(&me, "objects.query", json!({"type":"customer"})).await["total"], 0);

        let cu = approve(&me, &req).await.result.unwrap();
        assert_eq!(cu["state"], "active");
        assert_eq!(
            cu["fields"],
            json!({
                "name":"Elm Print", "email":"desk@elm.example", "phone":"+919800000123", "notes":"Blue samples"
            })
        );
        let changed = ok(&me, "objects.get", json!({"id":id, "links":true})).await;
        assert_eq!(changed["state"], "converted");
        assert_eq!(changed["fields"], row["fields"]);
        assert_eq!(changed["links"][0]["rel"], "converted_to");
        assert_eq!(changed["links"][0]["id"], cu["id"]);
        let back = ok(&me, "objects.related", json!({"id":cu["id"]})).await;
        assert_eq!(&back[0]["id"], id);
        fails(&me, CONVERT, input(&row), Code::Conflict).await;
        fails(&me, CONVERT, input(&changed), Code::NotAllowedNow).await;
        assert!(me.call("approvals.answer", answer(&req)).await.is_err());
        assert_eq!(ok(&me, "objects.query", json!({"type":"customer"})).await["total"], 1);
        k.shutdown().await;
    }
}

#[tokio::test]
async fn stale_denied_archived_and_already_linked_leads_create_nothing() {
    let k = testkit::kernel(vec![Box::new(Business), Box::new(Access(Autonomy::Autonomous))]).await;
    let (me, bot) = (testkit::owner(&k), testkit::agent(&k, "agt_crm"));
    let row = lead(&me, "qualified").await;
    let id = &row["id"];
    let other = ok(&me, "workspaces.create", json!({"name":"Other shop","kind":"business"})).await;
    let outside = k.ctx(Actor::Owner, other["id"].as_str());
    fails(&outside, CONVERT, input(&row), Code::NotFound).await;
    for role in [Role::Viewer, Role::Member] {
        let paired = me.clone().with_actor(Actor::Person { device_id: "dev_viewer".into(), role });
        fails(&paired, CONVERT, input(&row), Code::Denied).await;
    }
    let new = lead(&me, "new").await;
    fails(&me, CONVERT, input(&new), Code::NotAllowedNow).await;
    ok(&me, "objects.archive", json!({"id":new["id"]})).await;
    fails(&me, CONVERT, input(&new), Code::NotFound).await;

    let stale = request(&bot, CONVERT, input(&row)).await;
    let changed = ok(&me, "objects.update", json!({"id":id,"fields":{"notes":"Green samples"}})).await;
    fails(&me, "approvals.answer", answer(&stale), Code::Conflict).await;
    fails(&me, CONVERT, input(&row), Code::Conflict).await;
    let pending = request(&bot, CONVERT, input(&changed)).await;
    ok(&me, "permissions.save",
        json!({"policy":{"title":"No new links","rule":"deny","scope":{"tools":["objects.link"],"object_ids":[id]}}})).await;
    fails(&me, "approvals.answer", answer(&pending), Code::Denied).await;
    fails(&bot, CONVERT, input(&changed), Code::Denied).await;
    assert_eq!(ok(&me, "objects.query", json!({"type":"customer"})).await["total"], 0);
    let existing = customer(&me, "Elm Print", "other@elm.example").await;
    ok(&me, "objects.link", json!({"from":existing["id"],"rel":"lead","to":id})).await;
    fails(&me, CONVERT, input(&changed), Code::Conflict).await;
    assert_eq!(get(&me, id).await["state"], "qualified");
    assert_eq!(ok(&me, "objects.query", json!({"type":"customer"})).await["total"], 1);
    k.shutdown().await;
}

#[tokio::test]
async fn failed_link_rolls_back_customer_transition_and_history_before_retry() {
    let k = testkit::kernel(vec![Box::new(Business)]).await;
    let me = testkit::owner(&k);
    let row = lead(&me, "qualified").await;
    let history = json!({"id":row["id"]});
    let before = ok(&me, "objects.history", history.clone()).await;
    me.write(|tx| {
        tx.execute_batch(
            "CREATE TRIGGER reject_conversion BEFORE INSERT ON object_links
            WHEN NEW.rel='converted_to' BEGIN SELECT RAISE(ABORT, 'fixture: could not link'); END;",
        )?;
        Ok(())
    })
    .unwrap();
    assert!(me.call(CONVERT, input(&row)).await.is_err());
    assert_eq!(ok(&me, "objects.history", history).await, before);
    assert_eq!(get(&me, &row["id"]).await["state"], "qualified");
    assert_eq!(ok(&me, "objects.query", json!({"type":"customer"})).await["total"], 0);
    me.write(|tx| {
        tx.execute_batch("DROP TRIGGER reject_conversion")?;
        Ok(())
    })
    .unwrap();
    let cu = ok(&me, CONVERT, input(&row)).await;
    assert_eq!(cu["type"], "customer");
    assert_eq!(get(&me, &row["id"]).await["state"], "converted");
    k.shutdown().await;
}

#[tokio::test]
async fn a_new_creation_denial_or_erasure_invalidates_an_open_conversion() {
    let k = testkit::kernel(vec![Box::new(Business)]).await;
    let (me, bot) = (testkit::owner(&k), testkit::agent(&k, "agt_intake"));
    let row = lead(&me, "qualified").await;
    let pending = request(&bot, CONVERT, input(&row)).await;
    ok(
        &me,
        "permissions.save",
        json!({"policy":{"title":"Stop customer intake","rule":"deny",
        "scope":{"tools":["objects.create"],"agent_ids":["agt_intake"]}}}),
    )
    .await;
    fails(&me, "approvals.answer", answer(&pending), Code::Denied).await;
    fails(&bot, CONVERT, input(&row), Code::Denied).await;

    let other = testkit::agent(&k, "agt_sales");
    let pending = request(&other, CONVERT, input(&row)).await;
    ok(&me, "privacy.forget", json!({"subject":row["id"]})).await;
    assert!(me.call("approvals.answer", answer(&pending)).await.is_err());
    fails(&me, CONVERT, input(&row), Code::NotFound).await;
    assert_eq!(ok(&me, "objects.query", json!({"type":"customer"})).await["total"], 0);
    k.shutdown().await;
}
