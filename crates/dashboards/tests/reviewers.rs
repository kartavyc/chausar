//! Real paired identities and operation boundaries, with fictional dashboard data.
use chausar_dashboards::{Dashboards, hash};
use chausar_kernel::{
    Actor, Autonomy, Code, Ctx, Kernel, Migration, Module, Op, Role, Setup, base, hold,
    kernel::SharedPage,
    testkit::{self, agent, first_workspace, owner},
};
use chausar_server::ServerModule;
use rusqlite::params;
use serde_json::{Value, json};
use std::sync::Arc;
use tokio::sync::Notify;

const SETTINGS: &str = "dashboards.page_reviewers";
const SET: &str = "dashboards.set_page_reviewer";
const READ: &str = "dashboards.page_review";

async fn ok(c: &Ctx, op: &str, input: Value) -> Value {
    c.call(op, input).await.unwrap_or_else(|e| panic!("{op}: {e:?}"))
}

async fn kernel() -> Kernel {
    testkit::kernel(vec![Box::new(Dashboards), Box::new(ServerModule::default())]).await
}

fn pair(k: &Kernel, id: &str, role: Role) -> Ctx {
    let ws = first_workspace(k);
    k.db()
        .write(|tx| {
            tx.execute(
                "INSERT INTO devices(id,name,role,token_hash,created_at,workspaces)
         VALUES(?1,'Same name',?2,?1,?3,?4)",
                params![id, json!(role).as_str().unwrap(), tx.now, json!([ws]).to_string()],
            )?;
            Ok(())
        })
        .unwrap();
    k.ctx(Actor::Person { device_id: id.into(), role }, Some(&ws)).with_device(Some(id), true)
}

async fn save(c: &Ctx, prior: Option<&Value>, text: &str) -> Value {
    let mut input = json!({"title":"Instructions","pages":[
        {"id":"summary","title":"Review","widgets":[{"id":"notice","kind":"text","title":"Changes","options":{"text":text}}]},
        {"id":"private","title":"Confidential","widgets":[{"id":"cost","kind":"text","title":"Secret","options":{"text":"Other page"}}]}
    ]});
    if let Some(d) = prior {
        input["id"] = d["id"].clone();
        input["version"] = d["version"].clone();
    }
    ok(c, "dashboards.save", input).await
}

fn target(d: &Value) -> Value {
    json!({"id":d["id"],"page":"summary","version":d["version"]})
}

async fn edit(c: &Ctx, d: &Value, device: &str, first: Option<u32>) -> Value {
    let mut input = target(d);
    input["revision"] = ok(c, SETTINGS, input.clone()).await["revision"].clone();
    input["device_id"] = json!(device);
    input["first_version"] = json!(first);
    input
}

#[tokio::test]
async fn named_review_starts_at_the_chosen_version_and_never_delivers_siblings_or_board_history() {
    let k = kernel().await;
    let me = owner(&k);
    let reader = pair(&k, "tablet", Role::Viewer);
    let other = pair(&k, "other", Role::Viewer);
    let first = save(&me, None, "Before grant").await;
    let id = json!({"id":first["id"]});
    ok(&me, "dashboards.snapshot", id.clone()).await;
    ok(&me, "dashboards.comment", json!({"id":first["id"],"text":"Private notes","version":1})).await;
    let second = save(&me, Some(&first), "For review").await;
    let d = save(&me, Some(&second), "Newest").await;
    assert_eq!(ok(&other, "dashboards.get", id.clone()).await["pages"].as_array().unwrap().len(), 2);
    let preview = ok(&me, "dashboards.publish_preview", id.clone()).await;
    let publish = json!({"id":d["id"],"content":preview["content"]});
    let link = ok(&me, "dashboards.publish", publish.clone()).await;
    let share = json!({"token":link["token"],"page":hash("summary")});
    ok(&reader, "dashboards.reader_state", share.clone()).await;
    let watch =
        json!({"id":d["id"],"alert":{"widget_id":"notice","title":"Private watch","op":"gt","value":1}});
    ok(&me, "dashboards.alert_save", watch.clone()).await;
    let grant = edit(&me, &d, "tablet", Some(2)).await;
    let result = ok(&me, SET, grant.clone()).await;
    assert_eq!(result["restricted"], true);
    assert_eq!(ok(&me, "dashboards.alerts", id.clone()).await[0]["enabled"], false);
    assert!(me.call("dashboards.alert_save", watch).await.is_err());
    assert_eq!(result["versions"], json!([3, 2, 1]));
    assert_eq!(me.call(SET, grant).await.unwrap_err().code, Code::Conflict);
    assert!(reader.call("dashboards.reader_state", share).await.is_err());
    assert!(me.call("dashboards.publish", publish).await.is_err());
    assert!(me.call("dashboards.publish_preview", id.clone()).await.is_err());
    assert_eq!(ok(&me, "dashboards.get", id.clone()).await["published"], false);
    let shared = k.ext::<SharedPage>().unwrap();
    let ws = first_workspace(&k);
    assert!(!k.db().read(|db| (shared.0)(db, &ws, d["id"].as_str().unwrap(), "summary", 3)).unwrap());
    assert_eq!(ok(&other, "dashboards.list", json!({})).await, json!([]));
    for op in ["dashboards.get", "dashboards.data", "dashboards.comments", "dashboards.export"] {
        assert!(other.call(op, id.clone()).await.is_err(), "{op}");
    }
    for got in [
        ok(&reader, "dashboards.list", json!({})).await[0].clone(),
        ok(&reader, "dashboards.get", id.clone()).await,
    ] {
        assert_eq!(got["pages"], json!([d["pages"][0]]));
        assert_eq!(got["restricted"], true);
        assert!(!got.to_string().contains("Other page"));
    }
    assert_eq!(ok(&reader, "dashboards.data", id.clone()).await, json!({"notice":{"text":"Newest"}}));
    assert!(reader.call("dashboards.data", json!({"id":d["id"],"page":"private"})).await.is_err());
    let past = ok(&reader, READ, target(&second)).await;
    assert_eq!(past["page"], second["pages"][0]);
    assert_eq!(past["first_version"], 2);
    assert_eq!(past["current"], 3);
    for input in [
        target(&first),
        json!({"id":d["id"],"page":"private"}),
        json!({"id":d["id"],"page":"summary","version":4}),
    ] {
        assert!(reader.call(READ, input).await.is_err());
    }
    for op in [
        "dashboards.export",
        "dashboards.publish_preview",
        "dashboards.versions",
        "dashboards.snapshots",
        "dashboards.alerts",
        "dashboards.comments",
        "dashboards.page_routines",
    ] {
        assert!(reader.call(op, id.clone()).await.is_err(), "{op}");
    }
    let next = save(&me, Some(&d), "Future").await;
    assert_eq!(ok(&reader, READ, json!({"id":d["id"],"page":"summary"})).await["page"], next["pages"][0]);
    let remove = edit(&me, &next, "tablet", None).await;
    let after = ok(&me, SET, remove.clone()).await;
    assert_eq!(after["restricted"], true);
    assert!(reader.call(READ, target(&second)).await.is_err());
    assert!(reader.call("dashboards.get", id.clone()).await.is_err());
    assert_eq!(ok(&reader, "dashboards.list", json!({})).await, json!([]));
    ok(&me, SET, edit(&me, &next, "tablet", Some(4)).await).await;
    assert!(me.call(SET, remove).await.is_err());
    assert!(reader.call(READ, target(&second)).await.is_err());
    assert_eq!(ok(&reader, READ, target(&next)).await["first_version"], 4);
    assert_eq!(ok(&me, "dashboards.versions", id).await.as_array().unwrap().len(), 4);
}

#[tokio::test]
async fn a_claimed_identity_stale_edit_or_replaced_workspace_grant_cannot_confer_access() {
    let k = kernel().await;
    let me = owner(&k);
    let member = pair(&k, "member", Role::Member);
    let d = save(&me, None, "One").await;
    let stale = edit(&me, &d, "member", Some(1)).await;
    let d = save(&me, Some(&d), "Two").await;
    assert_eq!(me.call(SET, stale).await.unwrap_err().code, Code::Conflict);
    let grant = edit(&me, &d, "member", Some(2)).await;
    let remote = me.clone().with_remote_origin(true);
    for caller in [&member, &remote] {
        assert!(caller.call(SETTINGS, target(&d)).await.is_err());
        assert!(caller.call(SET, grant.clone()).await.is_err());
    }
    for (field, value) in [
        ("email", json!("verified@example.test")),
        ("device_id", json!("unknown")),
        ("page", json!("private")),
        ("first_version", json!(0)),
        ("first_version", json!(3)),
    ] {
        let mut invalid = grant.clone();
        invalid[field] = value;
        assert!(me.call(SET, invalid).await.is_err(), "{field}");
    }
    let mut missing = grant.clone();
    missing.as_object_mut().unwrap().remove("first_version");
    assert!(me.call(SET, missing).await.is_err());
    ok(&me, SET, grant).await;
    ok(&member, READ, target(&d)).await;
    let ws = first_workspace(&k);
    let forged = k.ctx(member.actor.clone(), Some(&ws));
    for caller in [
        forged.clone(),
        forged.clone().with_device(Some("member"), false),
        forged.with_device(Some("other"), true),
    ] {
        assert!(caller.call(READ, target(&d)).await.is_err());
        assert!(caller.call("dashboards.get", json!({"id":d["id"]})).await.is_err());
    }
    let mut claim = target(&d);
    claim["email"] = json!("verified@example.test");
    assert!(member.call(READ, claim).await.is_err());
    for (op, input) in [
        ("dashboards.restore", json!({"id":d["id"],"version":1})),
        ("dashboards.save", json!({"id":d["id"],"title":"Overwrite","pages":[{"title":"New"}]})),
        ("dashboards.hold", json!({"id":d["id"],"take":true})),
        ("dashboards.comment", json!({"id":d["id"],"text":"See notes"})),
        ("dashboards.snapshot", json!({"id":d["id"]})),
        ("dashboards.page_question", target(&d)),
        ("dashboards.archive", json!({"id":d["id"]})),
    ] {
        assert!(member.call(op, input).await.is_err(), "{op}");
    }
    let before = edit(&me, &d, "member", Some(1)).await;
    let other = ok(&me, "workspaces.create", json!({"name":"Other","kind":"business"})).await;
    ok(&me, "devices.set_workspaces", json!({"id":"member","workspaces":[other["id"]]})).await;
    assert!(member.call(READ, target(&d)).await.is_err());
    let wrong = k.ctx(Actor::Owner, Some(other["id"].as_str().unwrap()));
    assert!(wrong.call(SETTINGS, target(&d)).await.is_err());
    ok(&me, "devices.set_workspaces", json!({"id":"member","workspaces":[ws]})).await;
    assert!(me.call(SET, before).await.is_err());
    assert!(member.call(READ, target(&d)).await.is_err());
    ok(&me, SET, edit(&me, &d, "member", Some(2)).await).await;
    ok(&member, READ, target(&d)).await;
    ok(&me, "devices.revoke", json!({"id":"member"})).await;
    assert!(member.call(READ, target(&d)).await.is_err());
}

#[tokio::test]
async fn matching_email_labels_never_identify_a_reader_and_owner_session_changes_require_a_new_review() {
    let k = kernel().await;
    let me = owner(&k);
    let a = pair(&k, "a", Role::Member);
    let b = pair(&k, "b", Role::Member);
    let d = save(&me, None, "Private draft").await;
    let latest = save(&me, Some(&d), "Ready").await;
    let email = "reader@example.test";
    k.db()
        .write(|tx| {
            tx.execute("UPDATE devices SET name=? WHERE id IN ('a','b')", [email])?;
            tx.execute("INSERT INTO email_accounts VALUES ('reader',?,?)", params![email, tx.now])?;
            Ok(())
        })
        .unwrap();
    let login = |revision: &str| {
        k.db()
            .write(|tx| {
                tx.execute(
                    "INSERT OR REPLACE INTO account_sessions
                     (device,account_id,started_at,expires_at,generation) VALUES('host','reader',?,?,?)",
                    params![tx.now, tx.now + 60_000, revision],
                )?;
                base::set_setting(tx, "account:desktop_revision", &json!(revision))
            })
            .unwrap();
    };
    login("one");
    let stale = edit(&me, &latest, "a", Some(2)).await;
    let by_email = edit(&me, &latest, email, Some(2)).await;
    assert_eq!(me.call(SET, by_email).await.unwrap_err().code, Code::Conflict);
    ok(&me, "account.sign_out", json!({})).await;
    login("two");
    assert_eq!(me.call(SET, stale).await.unwrap_err().code, Code::Conflict);
    assert_eq!(ok(&me, SETTINGS, target(&latest)).await["restricted"], false);
    ok(&me, SET, edit(&me, &latest, "a", Some(2)).await).await;
    let revoke = edit(&me, &latest, "a", None).await;
    k.clock().advance(60_000);
    assert_eq!(me.call(SET, revoke).await.unwrap_err().code, Code::Conflict);
    ok(&a, READ, target(&latest)).await;
    assert!(a.call(READ, target(&d)).await.is_err());
    assert!(b.call(READ, target(&latest)).await.is_err());
    ok(&me, SET, edit(&me, &latest, "a", None).await).await;
    assert!(a.call(READ, target(&latest)).await.is_err());
}

#[tokio::test]
async fn updating_an_existing_link_invalidates_a_pending_grant_that_would_close_it() {
    let k = kernel().await;
    let me = owner(&k);
    pair(&k, "a", Role::Member);
    let d = save(&me, None, "First copy").await;
    let id = json!({"id":d["id"]});
    let preview = ok(&me, "dashboards.publish_preview", id.clone()).await;
    ok(&me, "dashboards.publish", json!({"id":d["id"],"content":preview["content"]})).await;
    let next = save(&me, Some(&d), "New copy").await;
    let grant = edit(&me, &next, "a", Some(2)).await;
    let update = ok(&me, "dashboards.update_link_preview", id.clone()).await;
    ok(&me, "dashboards.update_link", json!({"id":d["id"],"content":update["content"]})).await;
    assert_eq!(me.call(SET, grant).await.unwrap_err().code, Code::Conflict);
    assert_eq!(ok(&me, "dashboards.get", id.clone()).await["published"], true);
    ok(&me, SET, edit(&me, &next, "a", Some(2)).await).await;
    assert_eq!(ok(&me, "dashboards.get", id).await["published"], false);
}

#[tokio::test]
async fn edits_cannot_cross_an_alert_replacement_or_a_workspace_hold() {
    let k = kernel().await;
    let me = owner(&k);
    let ws = first_workspace(&k);
    let a = pair(&k, "a", Role::Viewer);
    let d = save(&me, None, "Ready").await;
    let id = json!({"id":d["id"]});
    let mut watch = json!({"id":d["id"],"alert":{
        "id":"watch","widget_id":"notice","title":"Threshold","op":"gt","value":1
    }});
    ok(&me, "dashboards.alert_save", watch.clone()).await;
    let grant = edit(&me, &d, "a", Some(1)).await;
    watch["alert"]["value"] = json!(2);
    ok(&me, "dashboards.alert_save", watch).await;
    assert_eq!(me.call(SET, grant).await.unwrap_err().code, Code::Conflict);
    assert_eq!(ok(&me, "dashboards.alerts", id.clone()).await[0]["enabled"], true);
    let grant = edit(&me, &d, "a", Some(1)).await;
    ok(&me, "dashboards.hold", json!({"id":d["id"], "take":true})).await;
    assert_eq!(me.call(SET, grant).await.unwrap_err().code, Code::Conflict);
    ok(&me, SET, edit(&me, &d, "a", Some(1)).await).await;
    let revoke = edit(&me, &d, "a", None).await;
    k.db().write(|tx| hold::put(tx, &ws, hold::Why::Leaving)).unwrap();
    assert!(me.call(SETTINGS, target(&d)).await.is_err());
    assert!(me.call(SET, revoke.clone()).await.is_err());
    assert!(a.call(READ, target(&d)).await.is_err());
    assert!(a.call("dashboards.get", id).await.is_err());
    k.db().write(|tx| hold::lift(tx, &ws)).unwrap();
    assert_eq!(me.call(SET, revoke).await.unwrap_err().code, Code::Conflict);
    ok(&a, READ, target(&d)).await;
    ok(&me, SET, edit(&me, &d, "a", None).await).await;
    assert!(a.call(READ, target(&d)).await.is_err());
}

#[tokio::test]
async fn each_page_and_device_has_its_own_floor_and_revocation() {
    let k = kernel().await;
    let me = owner(&k);
    let a = pair(&k, "a", Role::Member);
    let b = pair(&k, "b", Role::Viewer);
    let first = save(&me, None, "Draft").await;
    let d = save(&me, Some(&first), "Approved").await;
    ok(&me, SET, edit(&me, &d, "a", Some(1)).await).await;
    ok(&me, SET, edit(&me, &d, "b", Some(2)).await).await;
    let mut second_page = target(&d);
    second_page["page"] = json!("private");
    let info = ok(&me, SETTINGS, second_page.clone()).await;
    let mut add = second_page.clone();
    add["revision"] = info["revision"].clone();
    add["device_id"] = json!("a");
    add["first_version"] = json!(2);
    ok(&me, SET, add).await;
    ok(&a, READ, target(&first)).await;
    assert!(b.call(READ, target(&first)).await.is_err());
    assert!(b.call(READ, second_page.clone()).await.is_err());
    ok(&me, SET, edit(&me, &d, "a", None).await).await;
    assert!(a.call(READ, target(&d)).await.is_err());
    ok(&a, READ, second_page.clone()).await;
    ok(&b, READ, target(&d)).await;
    assert_eq!(ok(&a, "dashboards.data", json!({"id":d["id"]})).await, json!({"cost":{"text":"Other page"}}));
    ok(&me, "devices.set_role", json!({"id":"a","role":"viewer"})).await;
    ok(&me, "devices.set_role", json!({"id":"a","role":"member"})).await;
    assert!(a.call(READ, second_page).await.is_err());
    ok(&b, READ, target(&d)).await;
}

#[tokio::test]
async fn restoring_older_content_or_reusing_a_removed_page_id_needs_a_new_grant() {
    let k = kernel().await;
    let me = owner(&k);
    let reader = pair(&k, "tablet", Role::Viewer);
    let first = save(&me, None, "Sensitive").await;
    let second = save(&me, Some(&first), "Redacted").await;
    ok(&me, SET, edit(&me, &second, "tablet", Some(2)).await).await;
    let restored = ok(&me, "dashboards.restore", json!({"id":first["id"],"version":1,"current":2})).await;
    assert!(reader.call(READ, target(&restored)).await.is_err());
    ok(&me, SET, edit(&me, &restored, "tablet", Some(3)).await).await;
    let removed = ok(
        &me,
        "dashboards.save",
        json!({"id":first["id"],"version":3,"title":"Changed","pages":[first["pages"][1]]}),
    )
    .await;
    let replaced = save(&me, Some(&removed), "Replacement").await;
    assert!(reader.call(READ, target(&replaced)).await.is_err());
    assert_eq!(ok(&me, SETTINGS, target(&replaced)).await["versions"], json!([5]));
    assert!(me.call(SET, edit(&me, &replaced, "tablet", Some(3)).await).await.is_err());
    ok(&me, SET, edit(&me, &replaced, "tablet", Some(5)).await).await;
    ok(&reader, READ, target(&replaced)).await;
    ok(&me, "dashboards.archive", json!({"id":first["id"]})).await;
    assert!(reader.call(READ, target(&replaced)).await.is_err());
}

struct Figures(Autonomy, Arc<Notify>, Arc<Notify>);
#[async_trait::async_trait]
impl Module for Figures {
    fn name(&self) -> &'static str {
        "review_figures"
    }
    fn migrations(&self) -> Vec<Migration> {
        vec![]
    }
    fn register(&self, s: &mut Setup) {
        let level = self.0;
        s.autonomy(move |_, _, _| Ok(level));
        let (start, finish) = (self.1.clone(), self.2.clone());
        s.ops.add(Op::read("money.summary", "Test figures"), move |c: Ctx, _: Value| {
            let (start, finish) = (start.clone(), finish.clone());
            async move {
                if matches!(c.actor, Actor::Person { .. }) {
                    start.notify_one();
                    finish.notified().await;
                }
                Ok(json!({"total":47}))
            }
        });
    }
}

#[tokio::test]
async fn revocation_during_live_reads_and_agent_attempts_fail_closed_at_every_autonomy() {
    for level in [Autonomy::Suggest, Autonomy::Prepare, Autonomy::WithinLimits, Autonomy::Autonomous] {
        let (start, finish) = (Arc::new(Notify::new()), Arc::new(Notify::new()));
        let k = testkit::kernel(vec![
            Box::new(Dashboards),
            Box::new(ServerModule::default()),
            Box::new(Figures(level, start.clone(), finish.clone())),
        ])
        .await;
        let me = owner(&k);
        let viewer = pair(&k, "tablet", Role::Viewer);
        let d = ok(
            &me,
            "dashboards.save",
            json!({"title":"Read","pages":[{"id":"summary","title":"Figures",
            "widgets":[{"kind":"stat","title":"Total","query":{"op":"money.summary"}}]}]}),
        )
        .await;
        let grant = edit(&me, &d, "tablet", Some(1)).await;
        let bot = agent(&k, "test");
        assert!(bot.call(SET, grant.clone()).await.is_err());
        ok(&me, SET, grant).await;
        let id = json!({"id":d["id"]});
        assert!(bot.call("dashboards.get", id.clone()).await.is_err());
        assert!(bot.call(READ, target(&d)).await.is_err());
        assert!(bot.call("dashboards.restore", json!({"id":d["id"],"version":1})).await.is_err());
        let revoke = edit(&me, &d, "tablet", None).await;
        let work = async {
            let (result, ()) = tokio::join!(viewer.call("dashboards.data", id), async {
                start.notified().await;
                ok(&me, SET, revoke).await;
                finish.notify_one();
            });
            assert!(result.is_err());
        };
        tokio::time::timeout(std::time::Duration::from_secs(10), work).await.unwrap();
    }
}

#[path = "reviewers/list_edits.rs"]
mod list_edits;

#[tokio::test]
async fn narrowing_one_of_two_reviewers_keeps_the_other_history_and_rejects_open_confirmations() {
    let k = kernel().await;
    let me = owner(&k);
    let phone = pair(&k, "phone", Role::Viewer);
    let tablet = pair(&k, "tablet", Role::Viewer);
    let first = save(&me, None, "First copy").await;
    let second = save(&me, Some(&first), "Second copy").await;
    for id in ["phone", "tablet"] {
        ok(&me, SET, edit(&me, &second, id, Some(1)).await).await;
    }
    let pending = edit(&me, &second, "phone", Some(2)).await;
    let latest = save(&me, Some(&second), "Third copy").await;
    assert!(me.call(SET, pending).await.is_err());
    ok(&me, SET, edit(&me, &latest, "phone", Some(2)).await).await;
    assert!(phone.call(READ, target(&first)).await.is_err());
    assert_eq!(ok(&phone, READ, target(&second)).await["page"], second["pages"][0]);
    ok(&me, SET, edit(&me, &latest, "phone", None).await).await;
    assert!(phone.call(READ, target(&latest)).await.is_err());
    assert_eq!(ok(&tablet, READ, target(&first)).await["page"], first["pages"][0]);
    assert_eq!(ok(&tablet, READ, target(&latest)).await["page"], latest["pages"][0]);
}
