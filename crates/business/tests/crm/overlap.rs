use super::*;

async fn deny(owner: &Ctx, tools: &[&str], id: &Value) {
    ok(
        owner,
        "permissions.save",
        json!({"policy":{"title":"Private shop records", "rule":"deny",
        "scope":{"agent_ids":["agt_desk"],"tools":tools,"object_ids":[id]}}}),
    )
    .await;
}

#[tokio::test]
async fn a_restricted_contact_is_absent_from_search_counts_csv_links_and_edit_reviews() {
    for level in [Autonomy::Suggest, Autonomy::Prepare, Autonomy::WithinLimits, Autonomy::Autonomous] {
        let k = testkit::kernel(vec![Box::new(Business), Box::new(Access(level))]).await;
        let me = testkit::owner(&k);
        let bot = testkit::agent(&k, "agt_desk");
        allow_everything(&me).await;
        let private = customer(&me, "Aspen Studio", "office@aspen.example").await;
        let public = customer(&me, "Beech Studio", "office@beech.example").await;
        let id = &private["id"];
        let lead = ok(&me, "objects.create", json!({"type":"lead","fields":{"name":"Studio lead"}})).await;
        ok(&me, "objects.link", json!({"from":lead["id"],"rel":"converted_to","to":id})).await;
        let edit =
            json!({"id":id,"version":private["version"],"fields":{"phone":"+919800000011"},"event":"pause"});
        let pending = request(&bot, EDIT, edit.clone()).await;
        deny(&me, &["objects.get"], id).await;
        for op in ["objects.get", "objects.related", "objects.history", "objects.whose"] {
            fails(&bot, op, json!({"id":id}), Code::Denied).await;
        }
        fails(&bot, EDIT, edit, Code::Denied).await;
        fails(&me, "approvals.answer", answer(&pending), Code::Denied).await;
        let links = ok(&bot, "objects.get", json!({"id":lead["id"], "links":true})).await;
        assert_eq!(links["links"], json!([]));
        assert_eq!(ok(&bot, "objects.related", json!({"id":lead["id"]})).await, json!([]));
        let query = json!({"type":"customer","search":"Studio","sort":[{"field":"name"}],"limit":1});
        let rows = ok(&bot, "objects.query", query.clone()).await;
        assert_eq!(rows["total"], 1);
        assert_eq!(rows["rows"][0]["id"], public["id"]);
        let groups = ok(
            &bot,
            "objects.query",
            json!({"type":"customer","group_by":[{"field":"state"}],"with_ids":true}),
        )
        .await;
        assert_eq!(groups["groups"][0]["ids"], json!([public["id"]]));
        let csv = ok(&bot, "objects.export", query.clone()).await;
        assert_eq!(csv["rows"], 1);
        assert!(!csv["csv"].as_str().unwrap().contains("Aspen"));
        assert_eq!(ok(&me, "objects.query", query).await["total"], 2);
        assert_eq!(get(&me, id).await["state"], "active");
        k.shutdown().await;
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn replacing_a_contact_reviews_both_people_and_rechecks_each_at_commit() {
    let k = testkit::kernel(vec![Box::new(Business)]).await;
    let me = testkit::owner(&k);
    let bot = testkit::agent(&k, "agt_desk");
    let old = ok(&me, "objects.create", json!({"type":"person","fields":{"name":"Mina"}})).await;
    let new = ok(&me, "objects.create", json!({"type":"person","fields":{"name":"Ravi"}})).await;
    let row =
        ok(&me, "objects.create", json!({"type":"customer","fields":{"name":"Elm","person":old["id"]}}))
            .await;
    let edit = json!({"id":row["id"],"version":row["version"],"fields":{"person":new["id"]},"event":"pause"});
    let pending = request(&bot, EDIT, edit.clone()).await;
    assert!(pending.facts.shown.iter().any(|s| s.before.as_deref() == Some("Mina") && s.text == "Ravi"));
    // The old contact isn't named in the input. Even a change and reversal invalidates the review.
    for name in ["Mira", "Mina"] {
        ok(&me, "objects.update", json!({"id":old["id"],"fields":{"name":name}})).await;
    }
    fails(&me, "approvals.answer", answer(&pending), Code::Conflict).await;
    let pending = request(&bot, EDIT, edit.clone()).await;
    deny(&me, &["objects.unlink"], &old["id"]).await;
    fails(&me, "approvals.answer", answer(&pending), Code::Denied).await;
    fails(&bot, EDIT, edit, Code::Denied).await;
    deny(&me, &["objects.get"], &new["id"]).await;
    fails(
        &bot,
        "objects.customer_create",
        json!({"type":"customer","fields":{"name":"Another","person":new["id"]}}),
        Code::Denied,
    )
    .await;
    let current = get(&me, &row["id"]).await;
    assert_eq!(current["fields"]["person"], old["id"]);
    assert_eq!(current["state"], "active");
    k.shutdown().await;
}

struct ShopAccess;

#[async_trait::async_trait]
impl Module for ShopAccess {
    fn name(&self) -> &'static str {
        "shop_access"
    }
    fn register(&self, s: &mut Setup) {
        s.people(|db, _| {
            let mut q = db.prepare("SELECT id FROM workspaces WHERE name IN ('Writing', 'Viewing')")?;
            let rows = q.query_map([], |r| r.get::<_, String>(0))?;
            Ok(Some(Theirs::These(rows.collect::<rusqlite::Result<_>>()?)))
        });
        s.member_write(|db, _, ws| {
            Ok(db.prepare("SELECT 1 FROM workspaces WHERE id=? AND name='Writing'")?.exists([ws])?)
        });
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn two_editors_share_one_revision_and_an_old_member_session_cannot_keep_writing() {
    let k = testkit::kernel(vec![Box::new(Business), Box::new(ShopAccess)]).await;
    let host = testkit::owner(&k);
    let workspace = ok(&host, "workspaces.create", json!({"name":"Writing","kind":"business"})).await;
    let ws = workspace["id"].as_str().unwrap();
    let owner = k.ctx(Actor::Owner, Some(ws));
    let member = k.ctx(Actor::Person { device_id: "dev_shop".into(), role: Role::Member }, Some(ws));
    let row = customer(&owner, "Birch", "front@birch.example").await;
    let id = &row["id"];
    let seen = get(&member, id).await;
    let edit = json!({"id":id,"version":seen["version"],"fields":{"email":"desk@birch.example"}});
    let status = json!({"id":id,"version":row["version"],"event":"pause"});
    let (a, b) =
        tokio::join!(owner.call("objects.move", status.clone()), member.call("objects.update", edit.clone()));
    match (a, b) {
        (Ok(_), Err(e)) | (Err(e), Ok(_)) => assert_eq!(e.code, Code::Conflict),
        other => panic!("expected one change and one conflict: {other:?}"),
    }
    let current = get(&member, id).await;
    assert_eq!(current["version"].as_u64(), Some(row["version"].as_u64().unwrap() + 1));
    fails(&owner, "objects.move", status, Code::Conflict).await;
    fails(&member, "objects.update", edit, Code::Conflict).await;
    let latest = json!({"id":id,"version":current["version"],"fields":{"city":"Surat"}});
    for name in ["Viewing", "Removed"] {
        owner
            .write(|tx| {
                tx.execute("UPDATE workspaces SET name=? WHERE id=?", [name, ws])?;
                Ok(())
            })
            .unwrap();
        fails(&member, "objects.update", latest.clone(), Code::NotFound).await;
    }
    fails(&member, "objects.get", json!({"id":id}), Code::NotFound).await;
    assert_eq!(get(&owner, id).await, current);
    k.shutdown().await;
}

#[tokio::test]
async fn a_customer_update_waits_for_review_of_the_active_record_and_never_changes_workspace() {
    let k = testkit::kernel(vec![Box::new(Business)]).await;
    let me = testkit::owner(&k);
    let workspace = ok(&me, "workspaces.create", json!({"name":"Other shop","kind":"business"})).await;
    let other = k.ctx(Actor::Owner, workspace["id"].as_str());
    let row = customer(&me, "Fir", "office@fir.example").await;
    let id = &row["id"];
    let note = json!({"type":"note","fields":{"title":"Paper choice","about":[id]},"customer_version":row["version"]});
    let mut task = json!({"type":"commitment","fields":{"title":"Bring samples","to":id,"due_on":"2027-01-04"},"customer_version":row["version"]});
    ok(&me, "objects.move", json!({"id":id,"event":"pause","version":row["version"]})).await;
    let bot = testkit::agent(&k, "agt_updates");
    for input in [note, task.clone()] {
        fails(&bot, "objects.create", input.clone(), Code::Denied).await;
        fails(&me, "objects.create", input.clone(), Code::Conflict).await;
        fails(&other, "objects.create", input, Code::NotFound).await;
    }
    task["customer_version"] = get(&me, id).await["version"].clone();
    fails(&me, "objects.create", task.clone(), Code::NotAllowedNow).await;
    ok(&me, "objects.move", json!({"id":id,"event":"resume","version":task["customer_version"]})).await;
    fails(&me, "objects.create", task.clone(), Code::Conflict).await;
    for kind in ["note", "commitment"] {
        assert_eq!(ok(&me, "objects.query", json!({"type":kind})).await["total"], 0);
    }
    task["customer_version"] = get(&me, id).await["version"].clone();
    assert_eq!(ok(&me, "objects.create", task).await["fields"]["to"], *id);
    k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn an_approved_contact_and_status_change_rejects_both_stale_owner_writes() {
    let k = testkit::kernel(vec![Box::new(Business)]).await;
    let me = testkit::owner(&k);
    let bot = testkit::agent(&k, "agt_desk");
    let row = customer(&me, "Rowan Studio", "desk@rowan.example").await;
    let id = &row["id"];
    let person = ok(&me, "objects.create", json!({"type":"person","fields":{"name":"Rae"}})).await;
    let read = get(&bot, id).await;
    let edit = json!({"id":id, "version":read["version"],"fields":{"person":person["id"],"email":"studio@rowan.example"}, "event":"pause"});
    let request = request(&bot, EDIT, edit).await;
    approve(&me, &request).await;
    let stale = json!({"id":id,"version":row["version"],"fields":{"email":"owner@rowan.example"}});
    let conflict = fails(&me, "objects.update", stale, Code::Conflict).await;
    assert!(conflict.recovery.is_some());
    fails(&me, "objects.move", json!({"id":id,"version":row["version"],"event":"churn"}), Code::Conflict)
        .await;
    let latest = get(&me, id).await;
    assert_eq!(latest["state"], "paused");
    assert_eq!(latest["fields"]["email"], "studio@rowan.example");
    assert_eq!(latest["fields"]["person"], person["id"]);
    let retry =
        ok(&me, "objects.update", json!({"id":id,"version":latest["version"],"fields":{"city":"Surat"}}))
            .await;
    assert_eq!(retry["fields"]["person"], person["id"]);
    assert_eq!(get(&bot, id).await["fields"]["city"], "Surat");
    k.shutdown().await;
}
