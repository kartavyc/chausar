use chausar_business::Business;
use chausar_kernel::approval::{self, Approval, ApprovalState};
use chausar_kernel::people::Theirs;
use chausar_kernel::{Actor, Autonomy, Code, Ctx, Error, Kernel, Module, Role, Setup, testkit};
use serde_json::{Value, json};

#[path = "crm/convert.rs"]
mod convert;
#[path = "crm/overlap.rs"]
mod overlap;

const EDIT: &str = "objects.customer_edit";
const SAVE: &str = "money.recurring_save";
const STEP: &str = "money.recurring_step";

struct Access(Autonomy);

#[async_trait::async_trait]
impl Module for Access {
    fn name(&self) -> &'static str {
        "crm_access_test"
    }

    fn register(&self, s: &mut Setup) {
        let level = self.0;
        s.autonomy(move |_, _, _| Ok(level));
        s.people(|db, device| {
            if device != "dev_viewer" {
                return Ok(None);
            }
            let ws: String =
                db.query_row("SELECT id FROM workspaces WHERE name='Cedar shop'", [], |r| r.get(0))?;
            Ok(Some(Theirs::These([ws].into())))
        });
    }
}

async fn ok(c: &Ctx, op: &str, input: Value) -> Value {
    c.call(op, input).await.unwrap_or_else(|e| panic!("{op}: {e:?}"))
}

async fn fails(c: &Ctx, op: &str, input: Value, expected: Code) -> Error {
    let error = c.call(op, input).await.expect_err(op);
    assert_eq!(error.code, expected, "{op}: {error:?}");
    error
}

fn saved(k: &Kernel, id: &str) -> Approval {
    k.db().read(|db| approval::get(db, id)).unwrap()
}

async fn request(c: &Ctx, op: &str, input: Value) -> Approval {
    let e = fails(c, op, input, Code::ApprovalRequired).await;
    saved(&c.k, e.data.unwrap()["approval_id"].as_str().unwrap())
}

fn answer(a: &Approval) -> Value {
    json!({"id":a.id, "approve":true, "seen":a.facts.bound})
}

async fn approve(owner: &Ctx, a: &Approval) -> Approval {
    ok(owner, "approvals.answer", answer(a)).await;
    testkit::eventually("reviewed CRM change to finish", || {
        matches!(saved(&owner.k, &a.id).state, ApprovalState::Done | ApprovalState::Failed)
    })
    .await;
    let out = saved(&owner.k, &a.id);
    assert_eq!(out.state, ApprovalState::Done, "{out:?}");
    out
}

async fn customer(c: &Ctx, name: &str, email: &str) -> Value {
    ok(c, "objects.create", json!({"type":"customer", "fields":{"name":name, "email":email, "tags":["new"]}}))
        .await
}

async fn get(c: &Ctx, id: &Value) -> Value {
    ok(c, "objects.get", json!({"id":id})).await
}

async fn allow_everything(c: &Ctx) {
    ok(
        c,
        "permissions.save",
        json!({"policy":{"title":"Ordinary work", "rule":"allow", "scope":{"tools":["*"]}}}),
    )
    .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn customer_and_lead_edits_require_one_exact_owner_approval_at_every_level() {
    for level in [Autonomy::Suggest, Autonomy::Prepare, Autonomy::WithinLimits, Autonomy::Autonomous] {
        let k = testkit::kernel(vec![Box::new(Business), Box::new(Access(level))]).await;
        let me = testkit::owner(&k);
        let bot = testkit::agent(&k, "agt_crm");
        let row = customer(&me, "Fern Fixtures", "desk@fern.example").await;
        let id = &row["id"];
        allow_everything(&me).await;
        let read = get(&bot, id).await;
        assert_eq!(read["fields"]["tags"], json!(["new"]));
        let input =
            json!({"id":id, "version":read["version"], "fields":{"tags":["repeat"]}, "event":"pause"});
        fails(&bot, "objects.update", json!({"id":id,"fields":{"tags":["repeat"]}}), Code::Denied).await;
        fails(&bot, "objects.move", json!({"id":id,"event":"pause"}), Code::Denied).await;
        let person =
            ok(&me, "objects.create", json!({"type":"person","fields":{"name":"Fern contact"}})).await;
        fails(&bot, "objects.link", json!({"from":id,"rel":"person","to":person["id"]}), Code::Denied).await;
        let req = request(&bot, "tools.call", json!({"name":EDIT, "input":input})).await;
        assert_eq!(req.tool, EDIT);
        let repeated = request(&bot, EDIT, input.clone()).await;
        assert_eq!(req.id, repeated.id);
        let preview = json!(req.facts.shown).to_string();
        for word in ["Fern Fixtures", "new", "repeat", "active", "paused"] {
            assert!(preview.contains(word), "{preview}");
        }
        assert_eq!(get(&me, id).await["state"], "active");
        assert_eq!(get(&me, id).await["fields"]["tags"], json!(["new"]));
        let mut changed = answer(&req);
        changed["input"] = json!({"id":id,"version":read["version"],"event":"churn"});
        fails(&me, "approvals.answer", changed, Code::InvalidInput).await;
        let mut standing = answer(&req);
        standing["remember"] = json!("tool");
        fails(&me, "approvals.answer", standing, Code::InvalidInput).await;
        approve(&me, &req).await;
        let after = get(&me, id).await;
        assert_eq!(after["state"], "paused");
        assert_eq!(after["fields"]["tags"], json!(["repeat"]));
        let history = ok(&me, "objects.history", json!({"id":id})).await;
        assert_eq!(history[0]["actor"], "agent:agt_crm");
        assert_eq!(history[1]["actor"], "agent:agt_crm");
        assert!(me.call("approvals.answer", answer(&req)).await.is_err());
        let e = bot.call_under(Some(&req.id), EDIT, input).await.unwrap_err();
        assert_eq!(e.code, Code::Conflict);
        let next = json!({"id":id,"version":after["version"],"event":"resume"});
        let e = bot.call_under(Some(&req.id), EDIT, next).await.unwrap_err();
        assert_eq!(e.code, Code::ApprovalRequired);
        assert_ne!(e.data.unwrap()["approval_id"], req.id);
        assert_eq!(get(&me, id).await["version"], after["version"]);

        let former = json!({"type":"customer","where":[
            {"field":"state","op":"eq","value":"churned"},
            {"field":"tags","op":"contains","value":"REPEAT"}
        ]});
        let req = request(&bot, EDIT, json!({"id":id,"version":after["version"],"event":"churn"})).await;
        assert_eq!(ok(&bot, "objects.query", former.clone()).await["total"], 0);
        approve(&me, &req).await;
        let found = ok(&bot, "objects.query", former.clone()).await;
        assert_eq!(&found["rows"][0]["id"], id);
        // An owner can reopen the customer and clear all tags from the UI's operations.
        let current = &found["rows"][0];
        ok(&me, "objects.move", json!({"id":id,"version":current["version"],"event":"win_back"})).await;
        let reopened = get(&me, id).await;
        assert_eq!(reopened["state"], "active");
        ok(&me, "objects.update", json!({"id":id,"version":reopened["version"],"fields":{"tags":[]}})).await;
        assert_eq!(get(&bot, id).await["fields"]["tags"], json!([]));
        assert_eq!(ok(&bot, "objects.query", former).await["total"], 0);

        let lead = ok(
            &me,
            "objects.create",
            json!({"type":"lead","fields":{"name":"Fern enquiry","source":"referral"}}),
        )
        .await;
        let find = json!({"type":"lead","where":[{"field":"source","op":"eq","value":"website"}]});
        fails(&bot, "objects.update", json!({"id":lead["id"],"fields":{"source":"website"}}), Code::Denied)
            .await;
        let req = request(
            &bot,
            EDIT,
            json!({"id":lead["id"],"version":lead["version"],"event":"contact",
            "fields":{"source":"website"}}),
        )
        .await;
        let preview = json!(req.facts.shown).to_string();
        assert!(preview.contains("referral") && preview.contains("website"), "{preview}");
        assert_eq!(ok(&bot, "objects.query", find.clone()).await["total"], 0);
        approve(&me, &req).await;
        let found = ok(&bot, "objects.query", find.clone()).await;
        let changed = &found["rows"][0];
        assert_eq!(changed["id"], lead["id"]);
        assert_eq!(changed["state"], "contacted");
        ok(
            &me,
            "objects.update",
            json!({"id":lead["id"],"version":changed["version"],"fields":{"source":null}}),
        )
        .await;
        assert_eq!(ok(&bot, "objects.query", find).await["total"], 0);
        k.shutdown().await;
    }
}

#[tokio::test]
async fn owner_viewer_and_agent_reads_and_edits_stay_in_the_selected_workspace() {
    let k = testkit::kernel(vec![Box::new(Business), Box::new(Access(Autonomy::Autonomous))]).await;
    let host = testkit::owner(&k);
    let left = ok(&host, "workspaces.create", json!({"name":"Cedar shop","kind":"business"})).await;
    let right = ok(&host, "workspaces.create", json!({"name":"Maple shop","kind":"business"})).await;
    let left = left["id"].as_str().unwrap();
    let right = right["id"].as_str().unwrap();
    let owner = k.ctx(Actor::Owner, Some(left));
    let other = k.ctx(Actor::Owner, Some(right));
    let viewer_actor = Actor::Person { device_id: "dev_viewer".into(), role: Role::Viewer };
    let viewer = k.ctx(viewer_actor.clone(), Some(left));
    let outside_viewer = k.ctx(viewer_actor, Some(right));
    let bot = k.ctx(testkit::agent(&k, "agt_search").actor, Some(left));
    let local = customer(&owner, "Same name", "desk@cedar.example").await;
    let private = customer(&other, "Same name", "desk@maple.example").await;
    let lead = ok(
        &owner,
        "objects.create",
        json!({"type":"lead","fields":{"name":"Cedar referral","source":"referral"}}),
    )
    .await;
    ok(&owner, "objects.link", json!({"from":lead["id"],"rel":"converted_to","to":local["id"]})).await;
    let contract = ok(
        &owner,
        "objects.create",
        json!({"type":"contract","fields":{"title":"Fixtures service","customer":local["id"]}}),
    )
    .await;
    let local_plan = ok(&owner, SAVE, plan(&local["id"])).await;
    let other_plan = ok(&other, SAVE, plan(&private["id"])).await;
    let payment = ok(
        &owner,
        "money.payment_record",
        json!({"customer":local["id"], "amount_minor":2500, "method":"cash"}),
    )
    .await;
    ok(&owner, "money.payment_step", json!({"id":payment["id"],"event":"reverse"})).await;
    let query = json!({"type":"customer","search":"Same name","where":[{"field":"state","op":"eq","value":"active"}]});
    for reader in [&owner, &viewer, &bot] {
        let found = ok(reader, "objects.query", query.clone()).await;
        assert_eq!(found["total"], 1);
        assert_eq!(found["rows"][0]["id"], local["id"]);
        let detail = ok(reader, "objects.get", json!({"id":local["id"],"links":true})).await;
        assert_eq!(detail["fields"]["tags"], json!(["new"]));
        assert!(detail["links"].as_array().unwrap().iter().any(|l| l["id"] == lead["id"]));
        assert_eq!(get(reader, &lead["id"]).await["fields"]["source"], "referral");
        for (kind, id) in [
            ("contract", &contract["id"]),
            ("recurring_plan", &local_plan["id"]),
            ("payment", &payment["id"]),
        ] {
            let records = ok(
                reader,
                "objects.query",
                json!({"type":kind,
                "where":[{"field":"customer","op":"eq","value":local["id"]}]}),
            )
            .await;
            assert_eq!(records["total"], 1);
            assert_eq!(&records["rows"][0]["id"], id);
            if kind == "payment" {
                assert_eq!(records["rows"][0]["state"], "reversed");
            }
        }
        fails(reader, "objects.get", json!({"id":private["id"]}), Code::NotFound).await;
    }
    fails(&outside_viewer, "objects.query", query.clone(), Code::NotFound).await;
    assert_eq!(ok(&other, "objects.query", query.clone()).await["rows"][0]["id"], private["id"]);

    let outside_edit = json!({"id":private["id"],"version":private["version"],"event":"pause"});
    fails(&bot, EDIT, outside_edit, Code::NotFound).await;
    fails(
        &bot,
        STEP,
        json!({"id":other_plan["id"],"version":other_plan["version"],"event":"pause"}),
        Code::NotFound,
    )
    .await;
    fails(
        &viewer,
        STEP,
        json!({"id":local_plan["id"],"version":local_plan["version"],"event":"pause"}),
        Code::Denied,
    )
    .await;
    let edit = json!({"id":local["id"],"version":local["version"],"event":"pause"});
    fails(&viewer, EDIT, edit.clone(), Code::Denied).await;
    fails(&viewer, "objects.update", json!({"id":local["id"],"fields":{"tags":[]}}), Code::Denied).await;
    let req = request(&bot, EDIT, edit.clone()).await;
    fails(&viewer, "approvals.answer", answer(&req), Code::Denied).await;
    ok(&owner, "permissions.save",
        json!({"policy":{"title":"Keep this record unchanged","rule":"deny","scope":{"tools":["objects.move"],"object_ids":[local["id"]]}}})).await;
    fails(&bot, EDIT, edit, Code::Denied).await;
    fails(&owner, "approvals.answer", answer(&req), Code::Denied).await;
    assert_eq!(get(&owner, &local["id"]).await["state"], "active");
    ok(&owner, "permissions.save",
        json!({"policy":{"title":"Limit the CRM reader","rule":"deny","scope":{"tools":["objects.get","objects.query"],"agent_ids":["agt_search"]}}})).await;
    fails(&bot, "objects.query", query, Code::Denied).await;
    fails(&bot, "objects.get", json!({"id":local["id"]}), Code::Denied).await;
    assert_eq!(get(&viewer, &local["id"]).await["id"], local["id"]);
    k.shutdown().await;
}

#[tokio::test]
async fn stale_or_erased_customer_edits_are_never_replayed() {
    let k = testkit::kernel(vec![Box::new(Business)]).await;
    let (me, bot) = (testkit::owner(&k), testkit::agent(&k, "agt_crm"));
    let row = customer(&me, "Sparrow Studio", "old@sparrow.example").await;
    let id = &row["id"];
    let input = json!({"id":id,"version":row["version"],"event":"churn"});
    let pending = request(&bot, EDIT, input.clone()).await;
    // The visible state comes back to the same value, but this is a different revision.
    ok(&me, "objects.move", json!({"id":id,"event":"pause"})).await;
    ok(&me, "objects.move", json!({"id":id,"event":"resume"})).await;
    fails(&me, "approvals.answer", answer(&pending), Code::Conflict).await;
    fails(&bot, EDIT, input, Code::Conflict).await;

    let now = get(&me, id).await;
    let input = json!({"id":id,"version":now["version"],"fields":{"email":"old@sparrow.example","tags":["priority"]}});
    let pending = request(&bot, EDIT, input.clone()).await;
    ok(&me, "objects.erase_fields", json!({"ids":[id],"fields":["email"]})).await;
    let erased = saved(&k, &pending.id);
    assert_eq!(erased.state, ApprovalState::Withdrawn);
    assert!(!json!(erased).to_string().contains("old@sparrow.example"));
    assert!(me.call("approvals.answer", answer(&pending)).await.is_err());
    fails(&bot, EDIT, input, Code::Conflict).await;
    let after = get(&me, id).await;
    assert!(after["fields"]["email"].is_null());
    assert_eq!(after["fields"]["tags"], json!(["new"]));
    k.shutdown().await;
}

fn plan(id: &Value) -> Value {
    json!({"customer":id,"title":"Seasonal maintenance","starts_on":"2026-01-31","every":"quarter",
        "lines":[{"description":"Maintenance","unit_minor":250_000}]})
}

#[tokio::test(flavor = "multi_thread")]
async fn recurring_plans_are_reviewed_and_stay_inert_after_forgetting_the_customer() {
    let k = testkit::kernel(vec![Box::new(Business), Box::new(Access(Autonomy::Autonomous))]).await;
    let me = testkit::owner(&k);
    let bot = testkit::agent(&k, "agt_crm");
    allow_everything(&me).await;
    let cu = customer(&me, "Aster Workshop", "billing@aster.example").await;
    let input = plan(&cu["id"]);
    let pending = request(&bot, SAVE, input.clone()).await;
    assert_eq!(request(&bot, SAVE, input.clone()).await.id, pending.id);
    assert_eq!(ok(&bot, "objects.query", json!({"type":"recurring_plan"})).await["total"], 0);
    let created = approve(&me, &pending).await.result.unwrap();
    let id = &created["id"];
    let records = ok(
        &bot,
        "objects.query",
        json!({"type":"recurring_plan","where":[{"field":"customer","op":"eq","value":cu["id"]}]}),
    )
    .await;
    assert_eq!(records["rows"][0]["id"], *id);
    assert_eq!(records["rows"][0]["fields"]["total"]["minor"], 250_000);
    assert!(me.call("approvals.answer", answer(&pending)).await.is_err());
    let query = json!({"type":"recurring_plan"});
    assert_eq!(ok(&bot, "objects.query", query.clone()).await["total"], 1);

    let pause = json!({"id":id,"event":"pause","version":created["version"]});
    fails(&bot, STEP, json!({"id":id,"event":"pause"}), Code::Conflict).await;
    let ask = request(&bot, STEP, pause.clone()).await;
    assert_eq!(get(&me, id).await["state"], "active");
    approve(&me, &ask).await;
    assert_eq!(get(&me, id).await["state"], "paused");
    fails(&bot, STEP, pause, Code::Conflict).await;

    let mut edit = input;
    edit["id"] = id.clone();
    edit["version"] = get(&bot, id).await["version"].clone();
    edit["every"] = json!("year");
    let ask = request(&bot, SAVE, edit.clone()).await;
    ok(&me, STEP, json!({"id":id,"event":"resume"})).await;
    fails(&me, "approvals.answer", answer(&ask), Code::Conflict).await;
    assert_eq!(get(&me, id).await["fields"]["every"], "quarter");

    // A recorded payment keeps a billing stub when the customer is forgotten.
    ok(&me, "money.payment_record", json!({"customer":cu["id"],"amount_minor":500,"method":"cash"})).await;
    edit["version"] = get(&bot, id).await["version"].clone();
    let ask = request(&bot, SAVE, edit.clone()).await;
    ok(&me, "privacy.forget", json!({"subject":cu["id"]})).await;
    assert!(me.call("approvals.answer", answer(&ask)).await.is_err());
    fails(&bot, SAVE, edit, Code::NotFound).await;
    let retained: String = me
        .read(|db| {
            Ok(db.query_row(
                "SELECT fields FROM objects WHERE workspace_id=? AND id=? AND archived_at IS NOT NULL",
                [me.workspace()?, cu["id"].as_str().unwrap()],
                |row| row.get(0),
            )?)
        })
        .unwrap();
    assert_eq!(serde_json::from_str::<Value>(&retained).unwrap(), json!({"name":"Aster Workshop"}));
    fails(&me, "objects.get", json!({"id":cu["id"]}), Code::NotFound).await;
    fails(&bot, "objects.get", json!({"id":cu["id"]}), Code::NotFound).await;
    fails(&me, "objects.restore", json!({"id":cu["id"]}), Code::NotFound).await;
    k.clock().advance(31 * chausar_kernel::DAY);
    assert_eq!(ok(&me, "money.recurring_run", json!({})).await["invoices"], json!([]));
    let drafts = json!({"type":"invoice","where":[{"field":"plan","op":"eq","value":id}]});
    assert_eq!(ok(&me, "objects.query", drafts).await["total"], 0);
    assert_eq!(
        ok(&bot, "objects.query", json!({"type":"customer","search":"Aster Workshop"})).await["total"],
        0
    );

    assert_eq!(
        ok(&bot, "objects.query", json!({"type":"customer","include_archived":true})).await["total"],
        0
    );
    let end =
        request(&bot, STEP, json!({"id":id,"event":"end","version":get(&bot,id).await["version"]})).await;
    approve(&me, &end).await;
    assert_eq!(get(&me, id).await["state"], "ended");
    k.shutdown().await;
}

#[tokio::test]
async fn recurring_approval_is_bound_to_the_workspace_currency_used_to_price_it() {
    let k = testkit::kernel(vec![Box::new(Business)]).await;
    let (me, bot) = (testkit::owner(&k), testkit::agent(&k, "agt_crm"));
    let cu = customer(&me, "Larch Workshop", "billing@larch.example").await;
    let ws = me.workspace().unwrap();
    ok(&me, "workspaces.update", json!({"id":ws,"currency":"INR"})).await;
    let req = request(&bot, SAVE, plan(&cu["id"])).await;
    assert!(req.facts.content.is_some());
    ok(&me, "workspaces.update", json!({"id":ws,"currency":"USD"})).await;
    fails(&me, "approvals.answer", answer(&req), Code::Conflict).await;
    assert_eq!(ok(&me, "objects.query", json!({"type":"recurring_plan"})).await["total"], 0);
    k.shutdown().await;
}
