//! Safety review, finding 14: a record action is a button that runs as whoever presses it. An agent
//! must not plant one that changes permissions, must ask the owner, at every level, before adding
//! or changing one, and a press that does more than change its own record says what it will do
//! before it runs.
use chausar_business::Business;
use chausar_kernel::testkit::{self, agent, owner};
use chausar_kernel::{Autonomy, Code, Ctx, Kernel, Module, Setup};
use serde_json::{Value, json};

struct Level(Autonomy);
#[async_trait::async_trait]
impl Module for Level {
    fn name(&self) -> &'static str {
        "level"
    }
    fn register(&self, s: &mut Setup) {
        let l = self.0;
        s.autonomy(move |_, _, _| Ok(l));
    }
}

const LEVELS: [Autonomy; 4] =
    [Autonomy::Suggest, Autonomy::Prepare, Autonomy::WithinLimits, Autonomy::Autonomous];

async fn at(level: Autonomy) -> Kernel {
    testkit::kernel(vec![Box::new(Business), Box::new(Level(level))]).await
}
async fn ok(c: &Ctx, op: &str, v: Value) -> Value {
    c.call(op, v).await.unwrap_or_else(|e| panic!("{op}: {e:?}"))
}
fn visit(actions: Value, version: Option<u64>) -> Value {
    json!({"name": "visit", "title": "Visit", "plural": "Visits", "title_field": "name", "version": version,
        "fields": [{"key": "name", "title": "Name", "kind": "text"}], "actions": actions})
}
fn anything() -> Value {
    json!({"policy": {"title": "Anything", "rule": "allow", "scope": {"effects": ["send", "spend", "admin"]}, "limits": {}, "enabled": true}})
}

#[tokio::test]
async fn a_button_never_changes_permissions() {
    for level in LEVELS {
        let k = at(level).await;
        let (me, bot) = (owner(&k), agent(&k, "agt_x"));
        for op in ["permissions.save", "approvals.answer", "tools.call", "objects.act", "objects.type_save"] {
            let plant = visit(
                json!([{"name": "mark_done", "title": "Mark done", "op": op, "input": anything()}]),
                None,
            );
            let e = bot.call("objects.type_save", plant.clone()).await.expect_err(op);
            assert_eq!(e.code, Code::Denied, "{level:?} agent planting {op}: {e:?}");
            let e = me.call("objects.type_save", plant).await.expect_err(op);
            assert_eq!(e.code, Code::Denied, "{level:?} owner adding {op}: {e:?}");
        }
        let e = bot
            .call(
                "objects.type_save",
                visit(json!([{"name": "x", "title": "X", "op": "nothing.here"}]), None),
            )
            .await
            .expect_err("unknown");
        assert_eq!(e.code, Code::InvalidInput);
        assert!(e.message.contains("not an operation here"), "{e:?}");
        // An operation that exists, with a field it does not have: the refusal names the field.
        let wrong = json!([{"name": "x", "title": "X", "op": "objects.update", "input": {"id": "{{id}}", "nonsense": 1}}]);
        let e = me.call("objects.type_save", visit(wrong, None)).await.expect_err("a wrong field");
        assert_eq!(e.code, Code::InvalidInput);
        assert!(e.message.contains("nonsense"), "{e:?}");
        let p = ok(&me, "permissions.list", json!({})).await;
        assert!(!p.to_string().contains("Anything"), "{p}");
        let n: i64 =
            k.db().read(|c| Ok(c.query_row("SELECT count(*) FROM approvals", [], |r| r.get(0))?)).unwrap();
        assert_eq!(n, 0, "a button that may never be is refused before anyone is asked");
    }
}

#[tokio::test]
async fn adding_or_changing_a_button_asks_the_owner() {
    for level in LEVELS {
        let k = at(level).await;
        let (me, bot) = (owner(&k), agent(&k, "agt_x"));
        let look = json!([{"name": "look", "title": "Look", "op": "objects.types"}]);
        let e = bot.call("objects.type_save", visit(look.clone(), None)).await.expect_err("new button");
        assert_eq!(e.code, Code::ApprovalRequired, "{level:?}: {e:?}");
        let id = e.data.unwrap()["approval_id"].clone();
        let said = ok(&me, "approvals.get", json!({"id": id})).await["summary"]
            .as_str()
            .unwrap_or_default()
            .to_string();
        assert!(said.contains("\"Look\" will") && said.contains("as themselves"), "{said}");

        // The owner adds it; an agent then changes what it runs, as in the review's routine attack.
        let t = ok(&me, "objects.type_save", visit(look.clone(), None)).await;
        let swap = json!([{"name": "look", "title": "Look", "op": "objects.create", "input": {"type": "visit", "fields": {"name": "x"}}}]);
        let e = bot
            .call("objects.type_save", visit(swap, t["version"].as_u64()))
            .await
            .expect_err("changed button");
        assert_eq!(e.code, Code::ApprovalRequired, "{level:?}: {e:?}");
        let renamed = json!([{"name": "look", "title": "Mark done", "op": "objects.types"}]);
        let e =
            bot.call("objects.type_save", visit(renamed, t["version"].as_u64())).await.expect_err("renamed");
        assert_eq!(e.code, Code::ApprovalRequired, "a new title is a change too: {e:?}");

        // Leaving the buttons as they are is ordinary work.
        if level >= Autonomy::Prepare {
            let mut same = visit(look, t["version"].as_u64());
            same["fields"]
                .as_array_mut()
                .unwrap()
                .push(json!({"key": "note", "title": "Note", "kind": "text"}));
            ok(&bot, "objects.type_save", same).await;
        }
    }
}

#[tokio::test]
async fn a_press_says_what_it_does_first() {
    let k = at(Autonomy::Prepare).await;
    let me = owner(&k);
    let actions = json!([
        {"name": "done", "title": "Done", "op": "objects.update", "input": {"id": "{{id}}", "fields": {"name": "Done"}}},
        {"name": "copy", "title": "Copy", "op": "objects.create", "input": {"type": "visit", "fields": {"name": "Copy of {{id}}"}}}
    ]);
    let t = ok(&me, "objects.type_save", visit(actions, None)).await;
    let v = ok(&me, "objects.create", json!({"type": "visit", "fields": {"name": "Sunday"}})).await;
    ok(&me, "objects.act", json!({"id": v["id"], "action": "done"})).await;

    let e = me.call("objects.act", json!({"id": v["id"], "action": "copy"})).await.expect_err("first press");
    assert_eq!(e.code, Code::NotAllowedNow);
    assert!(e.message.contains("\"Copy\" will"), "{}", e.message);
    let seen = e.data.unwrap()["seen"].clone();
    let e = me
        .call("objects.act", json!({"id": v["id"], "action": "copy", "seen": "0000"}))
        .await
        .expect_err("wrong");
    assert_eq!(e.code, Code::NotAllowedNow);

    // What was shown is what runs: once the action changes, the old mark no longer works.
    let other = json!([{"name": "copy", "title": "Copy", "op": "objects.create", "input": {"type": "visit", "fields": {"name": "Other"}}}]);
    let t2 = ok(&me, "objects.type_save", visit(other, t["version"].as_u64())).await;
    let e = me
        .call("objects.act", json!({"id": v["id"], "action": "copy", "seen": seen}))
        .await
        .expect_err("stale");
    assert_eq!(e.code, Code::NotAllowedNow);
    let seen = e.data.unwrap()["seen"].clone();
    ok(&me, "objects.act", json!({"id": v["id"], "action": "copy", "seen": seen})).await;
    assert!(t2["version"].as_u64() > t["version"].as_u64());
}

#[tokio::test]
async fn hiding_an_evidence_requirement_stays_an_owner_decision_at_every_level() {
    for level in LEVELS {
        let k = at(level).await;
        let (me, bot) = (owner(&k), agent(&k, "agt_x"));
        let mut guarded = visit(json!([]), None);
        guarded["fields"].as_array_mut().unwrap().push(json!({
            "key": "receipt", "title": "Receipt", "kind": "text", "required_unless_owner": true
        }));
        let saved = ok(&me, "objects.type_save", guarded).await;
        let without = visit(json!([]), saved["version"].as_u64());
        let e = bot.call("objects.type_save", without).await.expect_err("hide evidence");
        assert_eq!(e.code, Code::ApprovalRequired, "{level:?}: {e:?}");
        let after = ok(&me, "objects.type_get", json!({"name":"visit"})).await;
        assert_eq!(after, saved);
    }
}
