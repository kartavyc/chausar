mod common;
use chausar_kernel::{Actor, Code, Ctx, Role, testkit};
use common::*;
use serde_json::{Value, json};

const PUBLISHED: i64 = testkit::START - 8 * 24 * HOUR;
const SAVE: &str = "social.save_result";
const REMOVE: &str = "social.remove_result";
const READ: &str = "social.results";

async fn draft(c: &Ctx, connection: Option<&str>) -> Value {
    c.call(
        "social.schedule",
        json!({"channel":"facebook_page","connection_id":connection,
        "text":"Fitting guide","due_at":testkit::START}),
    )
    .await
    .unwrap()["id"]
        .clone()
}

async fn posted(c: &Ctx, connection: Option<&str>) -> Value {
    let id = draft(c, connection).await;
    c.call("social.done", json!({"id":id,"posted_at":PUBLISHED})).await.unwrap();
    id
}

async fn get(c: &Ctx, id: &Value, days: u8) -> Value {
    c.call(READ, json!({"month":"2026-01","days":days}))
        .await
        .unwrap()
        .as_array()
        .unwrap()
        .iter()
        .find(|v| v["post"]["id"] == *id)
        .unwrap()
        .clone()
}

fn entry(row: &Value, days: u8) -> Value {
    json!({"key":{"id":row["post"]["id"],"revision":row["revision"],"days":days},
        "reading":{"published":PUBLISHED,"days":days,"account":row["post"]["connection_id"].as_str().unwrap_or("pune"),
        "offer":"uniform","format":"reel","delivery":"organic","source":"both","tag":"guide",
        "counts":{"enquiries":8,"views":1200,"shares":0}}})
}

#[tokio::test]
async fn restart_correction_retries_and_removal_preserve_the_other_window() {
    let modules = || vec![Box::new(chausar_social::Social) as Box<dyn chausar_kernel::Module>];
    let k = testkit::kernel(modules()).await;
    let c = testkit::owner(&k);
    let id = posted(&c, None).await;
    let first = entry(&get(&c, &id, 7).await, 7);
    c.call(SAVE, first.clone()).await.unwrap();
    let day = entry(&get(&c, &id, 1).await, 1);
    c.call(SAVE, day).await.unwrap();
    let home = testkit::power_cut(&k).home(&k).await;
    let k = testkit::open(home, k.clock().clone(), modules());
    k.start().await.unwrap();
    let c = testkit::owner(&k);
    let row = get(&c, &id, 7).await;
    assert_eq!(c.call(READ, json!({"id":id,"days":7})).await.unwrap(), json!([row]));
    assert_eq!(row["owner_entered"], true);
    assert_eq!(row["reading"]["counts"]["shares"], 0);
    assert!(row["reading"]["counts"]["saves"].is_null());
    assert_eq!(row["ambiguous_tag"], false);
    c.call(SAVE, first.clone()).await.unwrap();
    assert_eq!(get(&c, &id, 7).await, row);
    let mut edit = entry(&row, 7);
    edit["reading"]["account"] = json!("different");
    assert!(c.call(SAVE, edit.clone()).await.is_err());
    edit["reading"]["account"] = json!("pune");
    edit["reading"]["counts"]["enquiries"] = json!(6);
    c.call(SAVE, edit.clone()).await.unwrap();
    assert_eq!(c.call(SAVE, first.clone()).await.unwrap_err().code, Code::Conflict);
    let saved = get(&c, &id, 7).await;
    assert_eq!(saved["reading"]["counts"]["enquiries"], 6);
    let removal = entry(&saved, 7)["key"].clone();
    assert!(c.call(REMOVE, edit["key"].clone()).await.is_err());
    c.call(REMOVE, removal.clone()).await.unwrap();
    c.call(REMOVE, removal.clone()).await.unwrap();
    assert!(c.call(SAVE, first).await.is_err());
    assert!(c.call(SAVE, edit).await.is_err());
    let removed = get(&c, &id, 7).await;
    assert_eq!(removed["owner_entered"], false);
    assert!(removed["reading"].is_null());
    assert_eq!(get(&c, &id, 1).await["reading"]["counts"]["enquiries"], 8);
    c.call(SAVE, entry(&removed, 7)).await.unwrap();
    assert!(c.call(REMOVE, removal).await.is_err());
    assert_eq!(state_of(&c, id.as_str().unwrap()).await["state"], "done");
}

#[tokio::test]
async fn only_the_direct_owner_can_read_write_or_remove_in_the_original_workspace() {
    for level in LEVELS {
        let w = world(level).await;
        let c = &w.owner;
        let id = posted(c, None).await;
        let save = entry(&get(c, &id, 7).await, 7);
        c.call(SAVE, save.clone()).await.unwrap();
        let row = get(c, &id, 7).await;
        let input = entry(&row, 7);
        let ws = testkit::first_workspace(&w.k);
        let person = |role| w.k.ctx(Actor::Person { device_id: "other".into(), role }, Some(&ws));
        for actor in [
            testkit::agent(&w.k, "agt_test"),
            person(Role::Member),
            person(Role::Viewer),
            c.clone().with_paired(true),
            c.clone().with_remote_origin(true),
            c.clone().with_local_script(),
            c.clone().with_model_request("model".into()),
            w.k.ctx(
                Actor::Workflow { workflow_id: "flow".into(), run_id: "run".into(), step: None, reach: None },
                Some(&ws),
            ),
        ] {
            for (op, args) in [
                (READ, json!({"month":"2026-01","days":7})),
                (SAVE, input.clone()),
                (REMOVE, input["key"].clone()),
            ] {
                let err = actor.call(op, args).await.unwrap_err();
                assert!(matches!(err.code, Code::Denied | Code::NotFound), "{op}: {err:?}");
            }
        }
        let other =
            c.call("workspaces.create", json!({"name":"Other shop","kind":"business"})).await.unwrap();
        let out = w.k.ctx(Actor::Owner, other["id"].as_str());
        assert_eq!(out.call(READ, json!({"month":"2026-01","days":7})).await.unwrap(), json!([]));
        assert_eq!(out.call(READ, json!({"id":id,"days":7})).await.unwrap_err().code, Code::NotFound);
        assert!(out.call(SAVE, input.clone()).await.is_err());
        assert!(out.call(REMOVE, input["key"].clone()).await.is_err());
        assert_eq!(get(c, &id, 7).await, row);
        for result in [
            c.call("social.month", json!({})).await.unwrap(),
            state_of(c, id.as_str().unwrap()).await,
            c.call("activity.list", json!({})).await.unwrap(),
        ] {
            assert!(!result.to_string().contains("uniform"));
        }
        assert!(w.meta.up().is_empty());
    }
}

#[tokio::test]
async fn no_forged_provenance_contacts_invalid_counts_or_duplicate_credit() {
    let k = testkit::kernel(vec![Box::new(chausar_social::Social)]).await;
    let c = testkit::owner(&k);
    let id = posted(&c, None).await;
    let row = get(&c, &id, 7).await;
    let valid = entry(&row, 7);
    for change in [
        json!({"published":testkit::START}),
        json!({"published":PUBLISHED-1}),
        json!({"days":1}),
        json!({"account":"name@example.test"}),
        json!({"tag":"shop1234567890"}),
        json!({"offer":"personal notes"}),
        json!({"source":"platform_verified"}),
        json!({"verified":true}),
        json!({"counts":{"sales":10}}),
        json!({"counts":{}}),
        json!({"counts":{"views":-1}}),
        json!({"counts":{"views":1.25}}),
        json!({"counts":{"views":9007199254740992_u64}}),
        json!({"tag":""}),
    ] {
        let mut bad = valid.clone();
        bad["reading"].as_object_mut().unwrap().extend(change.as_object().unwrap().clone());
        assert!(c.call(SAVE, bad).await.is_err(), "{change}");
    }
    let mut bad = valid.clone();
    bad["key"]["id"] = draft(&c, None).await;
    assert!(c.call(SAVE, bad).await.is_err());
    let other = posted(&c, None).await;
    let mut wrong = valid.clone();
    wrong["key"]["id"] = other.clone();
    assert!(c.call(SAVE, wrong).await.is_err());
    c.call(SAVE, valid).await.unwrap();
    c.call(SAVE, entry(&get(&c, &other, 1).await, 1)).await.unwrap();
    assert_eq!(get(&c, &id, 7).await["ambiguous_tag"], true);
    assert_eq!(get(&c, &other, 1).await["ambiguous_tag"], true);
    assert_eq!(
        c.read(|db| Ok(db.query_row("SELECT count(*) FROM social_numbers", [], |r| r.get::<_, i64>(0))?))
            .unwrap(),
        0
    );
}

#[tokio::test]
async fn account_identity_is_bound_even_before_first_save_and_stale_data_can_be_erased() {
    for level in LEVELS {
        let w = world(level).await;
        let c = &w.owner;
        let id = posted(c, Some(&w.page)).await;
        let before = get(c, &id, 7).await;
        let mut wrong = entry(&before, 7);
        wrong["reading"]["account"] = json!(w.ig);
        assert!(c.call(SAVE, wrong).await.is_err());
        c.call(SAVE, entry(&before, 7)).await.unwrap();
        let saved = get(c, &id, 7).await;
        let pending = entry(&get(c, &id, 1).await, 1);
        c.write(|tx| {
            tx.execute(
                "UPDATE connections SET account=json_set(account,'$.id','different') WHERE id=?",
                [&w.page],
            )?;
            Ok(())
        })
        .unwrap();
        assert!(c.call(SAVE, pending).await.is_err());
        assert!(get(c, &id, 7).await["reading"].is_null());
        c.call("connections.remove", json!({"id":w.page})).await.unwrap();
        let stale = get(c, &id, 7).await;
        assert_eq!(stale["blocked"], true);
        assert!(stale["reading"].is_null());
        assert!(c.call(SAVE, entry(&stale, 7)).await.is_err());
        assert!(c.call(REMOVE, entry(&saved, 7)["key"].clone()).await.is_err());
        c.call(REMOVE, entry(&stale, 7)["key"].clone()).await.unwrap();
        assert_eq!(get(c, &id, 7).await["owner_entered"], false);
        assert!(w.meta.up().is_empty());
    }
}

#[tokio::test]
async fn incomplete_periods_and_corrupt_records_are_never_presented_as_new_or_verified() {
    let k = testkit::kernel(vec![Box::new(chausar_social::Social)]).await;
    let c = testkit::owner(&k);
    let id = draft(&c, None).await;
    c.call("social.done", json!({"id":id, "posted_at":testkit::START})).await.unwrap();
    let mut input = entry(&get(&c, &id, 1).await, 1);
    input["reading"]["published"] = json!(testkit::START);
    k.clock().advance(24 * HOUR - 1);
    assert!(c.call(SAVE, input.clone()).await.is_err());
    k.clock().advance(1);
    c.call(SAVE, input).await.unwrap();
    let first = get(&c, &id, 1).await;
    let mut a = entry(&first, 1);
    a["reading"]["published"] = json!(testkit::START);
    let mut b = a.clone();
    a["reading"]["counts"]["enquiries"] = json!(3);
    b["reading"]["counts"]["enquiries"] = json!(4);
    let (a, b) = tokio::join!(c.call(SAVE, a), c.call(SAVE, b));
    assert!(a.is_ok() ^ b.is_ok());
    c.write(|tx| {
        tx.execute(
            "UPDATE social_results SET reading=json_set(reading,'$.counts.views',-1) WHERE post_id=?",
            [id.as_str().unwrap()],
        )?;
        Ok(())
    })
    .unwrap();
    let blocked = get(&c, &id, 1).await;
    assert_eq!(blocked["owner_entered"], true);
    assert_eq!(blocked["blocked"], true);
    assert!(blocked["reading"].is_null());
    c.call(REMOVE, entry(&blocked, 1)["key"].clone()).await.unwrap();
    assert_eq!(get(&c, &id, 1).await["owner_entered"], false);
}
