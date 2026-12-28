//! A saved MCP catalogue and scripted chats exercise decisions without an MCP transport.
use chausar_connect::Connect;
use chausar_kernel::approval::{self, ApprovalState, BindSource};
use chausar_kernel::rusqlite::{Connection, params};
use chausar_kernel::shown::Stamp;
use chausar_kernel::testkit::{self, eventually};
use chausar_kernel::{Actor, Clock, Code, Ctx, Kernel, Module, Result, Role, Setup};
use chausar_providers::testkit::{Scripted, answer, call};
use serde_json::{Value, json};
use std::sync::{Arc, Mutex, mpsc};
use std::time::Duration;
use tokio::sync::Notify;

const TOOL: &str = "mcp.desk.post_note";

async fn op(ctx: &Ctx, name: &str, input: Value) -> Value {
    ctx.call(name, input).await.unwrap_or_else(|e| panic!("{name}: {e:?}"))
}

async fn install(ctx: &Ctx, name: &str) -> Value {
    let s = op(
        ctx,
        "mcp.add",
        json!({"name": name, "transport": {"kind": "http", "url": "http://127.0.0.1:1/mcp"}}),
    )
    .await;
    ready(ctx, &s);
    s
}

fn ready(ctx: &Ctx, server: &Value) {
    let tool = json!({
        "name": "post_note", "tool": format!("mcp.{}.post_note", server["name"].as_str().unwrap()),
        "description": "Post a test note", "input_schema": {"type": "object"},
        "effect": "send", "classified": false, "model_visibility_version": 1,
        "access_id": format!("access_{}", server["id"].as_str().unwrap()),
    });
    ctx.k
        .db()
        .write(|tx| {
            tx.execute(
                "UPDATE mcp_servers SET state='ready', tools=? WHERE id=?",
                params![json!([tool]).to_string(), server["id"].as_str().unwrap()],
            )?;
            Ok(())
        })
        .unwrap();
}

async fn request(ctx: &Ctx, name: &str, input: Value) -> String {
    let e = ctx.call(name, input).await.unwrap_err();
    assert_eq!(e.code, Code::ApprovalRequired, "{name}: {e:?}");
    e.data.unwrap()["approval_id"].as_str().unwrap().to_owned()
}

fn state(k: &Kernel, id: &str) -> ApprovalState {
    k.db().read(|db| approval::get(db, id)).unwrap().state
}

#[tokio::test]
async fn removal_dismisses_only_the_installation_and_rejects_stale_actions() {
    let k = testkit::open(
        testkit::temp_home(),
        Clock::manual(testkit::START),
        vec![Box::new(Connect::with(vec![]))],
    );
    let owner = testkit::owner(&k);
    let ws = owner.workspace().unwrap();
    let original = install(&owner, "Desk").await;
    let actor = testkit::agent(&k, "agent_first");
    let old = request(&actor, TOOL, json!({"text":"Old installation"})).await;
    k.db()
        .write(|tx| {
            // Simulate an outstanding request from a build before removal dismissed it.
            tx.execute(
                "UPDATE mcp_servers SET state='removed' WHERE id=?",
                [original["id"].as_str().unwrap()],
            )?;
            tx.execute(
                "UPDATE events SET data=json_remove(data,'$.source_id') WHERE entity_id=? AND kind='created'",
                [&old],
            )?;
            Ok(())
        })
        .unwrap();
    let target = install(&owner, "Desk").await;
    let same_address =
        op(&owner, "mcp.add_account", json!({"id":target["id"],"label":"Test account","token":"synthetic"}))
            .await;
    ready(&owner, &same_address);
    let sibling =
        request(&actor, &format!("mcp.{}.post_note", same_address["name"].as_str().unwrap()), json!({}))
            .await;
    let elsewhere = op(&owner, "workspaces.create", json!({"name":"Elsewhere","kind":"business"})).await;
    let other_ws = elsewhere["id"].as_str();
    install(&k.ctx(Actor::Owner, other_ws), "Desk").await;
    let outside = request(&k.ctx(actor.actor.clone(), other_ws), TOOL, json!({})).await;
    let pending = request(&actor, TOOL, json!({"text":"Current installation"})).await;
    let legacy = request(&testkit::agent(&k, "agent_second"), TOOL, json!({})).await;
    op(
        &owner,
        "permissions.save",
        json!({"policy":{"title":"Review wrappers","rule":"ask","scope":{"tools":["tools.call","mcp.resources"]}}}),
    )
    .await;
    let library = request(&actor, "mcp.resources", json!({"id":target["id"]})).await;
    let wrapped = request(&actor, "tools.call", json!({"name":TOOL,"input":{}})).await;
    let queued = request(&actor, TOOL, json!({"text":"Approved and waiting to run"})).await;
    op(&owner, "approvals.answer", json!({"id":queued,"seen":testkit::seen(&queued),"approve":true})).await;
    let stale_facts = actor.facts(TOOL, &json!({})).await.unwrap().1;
    let seen = testkit::seen(&pending);
    k.db()
        .write(|tx| {
            tx.execute(
                "UPDATE events SET data=json_remove(data,'$.source_id') WHERE entity_id=? AND kind='created'",
                [&legacy],
            )?;
            tx.execute("UPDATE mcp_servers SET tools='[]' WHERE id=?", [target["id"].as_str().unwrap()])?;
            Ok(())
        })
        .unwrap();
    op(&owner, "mcp.remove", json!({"id":target["id"]})).await;
    for id in [&pending, &legacy, &library, &wrapped] {
        assert_eq!(state(&k, id), ApprovalState::Withdrawn, "{id}");
    }
    assert_eq!(state(&k, &queued), ApprovalState::Failed);
    for id in [&old, &sibling, &outside] {
        assert_eq!(state(&k, id), ApprovalState::Pending, "{id}");
    }
    assert_ne!(install(&owner, "Desk").await["id"], target["id"]);
    let bind = k.ext::<BindSource>().unwrap();
    assert_eq!(
        k.db().write(|tx| (bind.bind)(tx, ws, TOOL, &json!({}), &stale_facts)).unwrap_err().code,
        Code::NotFound
    );
    assert_eq!(
        owner
            .call("approvals.answer", json!({"id":old,"approve":true,"seen":testkit::seen(&old)}))
            .await
            .unwrap_err()
            .code,
        Code::Conflict
    );
    for approve in [true, false] {
        assert!(
            owner
                .call(
                    "approvals.answer",
                    json!({"id":pending,"seen":seen,"approve":approve,"note":"Stale click"})
                )
                .await
                .is_err()
        );
    }
    let withdrawn = op(&owner, "approvals.get", json!({"id":pending})).await;
    assert_eq!(withdrawn["state"], "withdrawn");
    assert!(withdrawn["answer_note"].is_null());
    let fresh = request(&actor, TOOL, json!({"text":"Old installation"})).await;
    assert_ne!(fresh, old);
    assert_eq!(state(&k, &old), ApprovalState::Withdrawn);
    assert_eq!(state(&k, &fresh), ApprovalState::Pending);
    k.shutdown().await;
}

struct PauseApproval {
    entered: Arc<Notify>,
    release: Mutex<Option<mpsc::Receiver<()>>>,
}

#[async_trait::async_trait]
impl Module for PauseApproval {
    fn name(&self) -> &'static str {
        "pause_mcp_approval_test"
    }
    fn register(&self, _: &mut Setup) {}

    fn stamp(&self, db: &Connection, _workspace: &str, id: &str) -> Result<Option<Stamp>> {
        if id == "pause-claim"
            && db.query_row(
                "SELECT EXISTS(SELECT 1 FROM jobs WHERE kind='kernel.approved_call' AND state='running')",
                [],
                |r| r.get::<_, bool>(0),
            )?
            && let Some(release) = self.release.lock().unwrap().take()
        {
            self.entered.notify_one();
            release.recv_timeout(Duration::from_secs(15)).expect("release the claimed approval");
        }
        Ok(None)
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_claimed_approval_keeps_its_outcome_and_cannot_dispatch_to_a_replacement() {
    let entered = Arc::new(Notify::new());
    let (release, receive) = mpsc::channel();
    let k = testkit::kernel(vec![
        Box::new(Connect::with(vec![])),
        Box::new(PauseApproval { entered: entered.clone(), release: Mutex::new(Some(receive)) }),
    ])
    .await;
    let owner = testkit::owner(&k);
    let s = install(&owner, "Desk").await;
    let id = request(&testkit::agent(&k, "agent_fixture"), TOOL, json!({"id":"pause-claim"})).await;
    op(&owner, "approvals.answer", json!({"id":id,"approve":true,"seen":testkit::seen(&id)})).await;
    tokio::time::timeout(Duration::from_secs(10), entered.notified())
        .await
        .expect("worker claimed the approval");
    op(&owner, "mcp.remove", json!({"id":s["id"]})).await;
    assert_eq!(state(&k, &id), ApprovalState::Approved);
    assert_ne!(install(&owner, "Desk").await["id"], s["id"]);
    release.send(()).unwrap();
    eventually("claimed approval finishes", || state(&k, &id) == ApprovalState::Failed).await;
    let failed = op(&owner, "approvals.get", json!({"id":id})).await;
    assert_eq!(failed["result"]["code"], "denied");
    k.db()
        .read(|db| {
            assert!(
                db.prepare("SELECT 1 FROM events WHERE entity_id=?1 AND kind=?2")?
                    .exists(params![id, approval::TOOL_REVOKED_WHILE_RUNNING])?
            );
            assert!(
                !db.prepare("SELECT 1 FROM events WHERE entity_id=?1 AND kind=?2")?
                    .exists(params![id, approval::TOOL_DISPATCHED])?
            );
            assert!(!db.prepare("SELECT 1 FROM receipts WHERE tool=?")?.exists([TOOL])?);
            Ok(())
        })
        .unwrap();
    k.shutdown().await;
}

fn chat_modules(brain: Arc<Scripted>) -> Vec<Box<dyn Module>> {
    vec![
        Box::new(Connect::with(vec![])),
        Box::new(chausar_agents::Agents),
        Box::new(chausar_providers::testkit::module(brain)),
        Box::new(chausar_server::ServerModule::default()),
    ]
}

fn member(k: &Kernel, workspace: &str, device: &str) -> Ctx {
    k.ctx(Actor::Person { device_id: device.into(), role: Role::Member }, Some(workspace))
}

async fn room_card(ctx: &Ctx, chat: &Value) -> Option<String> {
    let messages = op(ctx, "messages.list", json!({"conversation_id":chat["id"]})).await;
    messages
        .as_array()?
        .iter()
        .flat_map(|m| m["parts"].as_array().into_iter().flatten())
        .find(|p| p["type"] == "card" && p["kind"] == "approval")?["id"]
        .as_str()
        .map(str::to_owned)
}

#[tokio::test(flavor = "multi_thread")]
async fn recovered_chats_keep_their_cards_and_release_both_waits() {
    let brain = Scripted::new([]);
    let k = testkit::kernel(chat_modules(brain.clone())).await;
    let owner = testkit::owner(&k);
    let workspace = owner.workspace().unwrap().to_owned();
    let s = install(&owner, "Desk").await;
    let mut rooms = Vec::new();
    for (device, name) in [("dev_north", "North reviewer"), ("dev_south", "South reviewer")] {
        k.db().write(|tx| {
            tx.execute("INSERT INTO devices(id,name,role,token_hash,created_at,workspaces) VALUES(?,?,'member',?,0,?)", params![device, name, device, json!([workspace]).to_string()])?;
            Ok(())
        }).unwrap();
        let member = member(&k, &workspace, device);
        let a = op(&owner, "agents.create", json!({"name":name,"tools":[TOOL],"autonomy":"suggest"})).await;
        let chat = op(&owner, "conversations.create", json!({"agent_ids":[a["id"]]})).await;
        brain.then([call(TOOL, json!({})), answer("Waiting for review.")]);
        let sent = op(
            &member,
            "messages.send",
            json!({"conversation_id":chat["id"],"text":"Prepare a sample note"}),
        )
        .await;
        let id = tokio::time::timeout(Duration::from_secs(15), async {
            loop {
                if let Some(id) = room_card(&member, &chat).await {
                    break id;
                }
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
        })
        .await
        .expect("the request appears in chat");
        assert_eq!(state(&k, &id), ApprovalState::Pending);
        rooms.push((device, chat, sent["run_id"].as_str().unwrap().to_owned(), id));
    }
    // Commit removal before any subscriber can process it. A shut-down kernel cancels
    // operation contexts, so use a fresh kernel without starting its event workers.
    let home = testkit::power_cut(&k).home(&k).await;
    let offline = testkit::open(home, Clock::manual(testkit::START), chat_modules(Scripted::echo()));
    op(&testkit::owner(&offline), "mcp.remove", json!({"id":s["id"]})).await;
    for (_, _, _, id) in &rooms {
        assert_eq!(state(&offline, id), ApprovalState::Withdrawn);
    }
    let home = testkit::power_cut(&offline).home(&offline).await;
    let restarted = testkit::open(home, Clock::manual(testkit::START), chat_modules(Scripted::echo()));
    restarted.start().await.unwrap();
    for (device, chat, run, id) in rooms {
        let member = member(&restarted, &workspace, device);
        assert_eq!(room_card(&member, &chat).await.as_deref(), Some(id.as_str()));
        assert_eq!(op(&member, "approvals.get", json!({"id":id})).await["state"], "withdrawn");
        eventually("recovered approval wait is met", || {
            restarted
                .db()
                .read(|db| {
                    let key = format!("approval:{id}");
                    Ok(db
                        .prepare("SELECT 1 FROM run_waits WHERE run_id=? AND key=? AND state='met'")?
                        .exists(params![run, key])?)
                })
                .unwrap()
        })
        .await;
    }
    restarted.shutdown().await;
}
