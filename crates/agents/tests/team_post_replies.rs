//! Replies and reviewed file revisions stay in human correspondence.
mod common;

use chausar_agents::message::{MessageState, NewMessage, insert, range};
use chausar_agents::types::{Part, Sender};
use chausar_kernel::{Actor, Clock, Code, Ctx, Role, testkit};
use chausar_providers::testkit::{Scripted, Step};
use common::{Desk, World, id, modules};
use serde_json::{Value, json};
use std::sync::Arc;

const POST: &str = "messages.post_to_team";
const PATH: &str = "meeting-swatches.txt";
const WORDS: &str = "@everyone Use the wool swatch. teamreplyfixture";

struct Team {
    desk: Desk,
    workspace: String,
    chat: String,
    agent: String,
}

impl Team {
    async fn start() -> Self {
        let (home, clock, brain, world) = (
            testkit::temp_home(),
            Clock::manual(testkit::START),
            Scripted::echo(),
            Arc::new(World::default()),
        );
        let mut all = modules(&brain, &world);
        all.push(Box::new(chausar_server::ServerModule::default()));
        all.push(Box::new(chausar_files::FilesModule::default()));
        let k = testkit::open(home.clone(), clock.clone(), all);
        k.start().await.unwrap();
        let workspace = testkit::first_workspace(&k);
        k.db()
            .write(|tx| {
                tx.execute("UPDATE workspaces SET kind='business' WHERE id=?", [&workspace])?;
                for (device, role) in [("Mina", "member"), ("Ravi", "viewer"), ("Tablet", "owner")] {
                    tx.execute(
                        "INSERT INTO devices(id,name,role,token_hash,created_at,workspaces) VALUES(?1,?1,?2,?1,0,?3)",
                        rusqlite::params![device, role, json!([workspace]).to_string()],
                    )?;
                }
                Ok(())
            })
            .unwrap();
        let desk = Desk { k, home, clock, brain, world };
        let agent = id(&desk.lead().await);
        let chat = id(&desk.ok("conversations.create", json!({"kind":"group","agent_ids":[agent]})).await);
        Self { desk, workspace, chat, agent }
    }

    fn person(&self, device: &str, role: Role) -> Ctx {
        self.desk.k.ctx(Actor::Person { device_id: device.into(), role }, Some(&self.workspace))
    }

    fn member(&self) -> Ctx {
        self.person("Mina", Role::Member)
    }

    async fn access(&self) -> Value {
        self.desk.ok("people.audiences", json!({"for_post":true})).await[0]["review"]["revision"].clone()
    }

    async fn draft(&self, text: &str) -> Value {
        json!({"conversation_id":self.chat, "expected_agents":[self.agent], "expected_access":self.access().await,
            "text":text, "request_id":uuid::Uuid::new_v4().to_string()})
    }

    async fn quote(&self, draft: &mut Value, id: &str) {
        let message = self.desk.ok("messages.get", json!({"id":id})).await;
        draft["reply_to"] = json!(id);
        draft["expected_reply_updated_at"] = message["updated_at"].clone();
    }

    async fn file(&self, path: &str, text: &str) -> Value {
        self.desk.ok("files.write", json!({"path":path,"text":text})).await
    }

    async fn messages(&self) -> Value {
        self.desk.ok("messages.list", json!({"conversation_id":self.chat})).await
    }

    fn seed(&self, chat: &str, sender: &Sender, state: MessageState, parts: Vec<Part>) -> String {
        self.desk
            .k
            .db()
            .write(|tx| {
                let mut m = NewMessage::new(&self.workspace, chat, sender, parts);
                m.state = state;
                insert(tx, m)
            })
            .unwrap()
    }
}

fn attach(draft: &mut Value, files: &[&Value]) {
    draft["files"] = json!(files.iter().map(|f| &f["id"]).collect::<Vec<_>>());
    draft["expect_files"] = json!(
        files
            .iter()
            .map(|f| { json!({"id":f["id"],"version":f["version"],"sha256":f["sha256"],"name":f["name"]}) })
            .collect::<Vec<_>>()
    );
}

async fn race(member: Ctx, first: Value, second: Value) -> [chausar_kernel::Result<Value>; 2] {
    let barrier = Arc::new(tokio::sync::Barrier::new(2));
    let [a, b] = [first, second].map(|draft| {
        let (member, barrier) = (member.clone(), barrier.clone());
        tokio::spawn(async move {
            barrier.wait().await;
            member.call(POST, draft).await
        })
    });
    [a.await.unwrap(), b.await.unwrap()]
}

#[tokio::test(flavor = "multi_thread")]
async fn a_file_only_reply_preserves_the_exact_order_and_never_enters_model_history() {
    let t = Team::start().await;
    let origin = t.desk.ok(POST, t.draft(WORDS).await).await;
    let wool = t.file(PATH, "Wool.").await;
    let linen = t.file("linen-swatches.txt", "Linen.").await;
    let mut draft = t.draft("   ").await;
    attach(&mut draft, &[&linen, &wool]);
    draft["reply_to"] = origin["id"].clone();
    draft["expected_reply_updated_at"] = origin["updated_at"].clone();
    let [a, b] = race(t.member(), draft.clone(), draft).await;
    let reply = a.unwrap();
    assert_eq!(reply, b.unwrap());
    assert_eq!(reply["reply_to"], origin["id"]);
    assert_eq!(reply["sender"], json!({"kind":"person","device_id":"Mina"}));
    assert_eq!(
        reply["parts"],
        json!([{
            "type":"team_post", "text":"", "attachments":[
                {"file_id":linen["id"],"version":linen["version"],"sha256":linen["sha256"],
                 "name":linen["name"],"mime":linen["mime"],"size":linen["size"]},
                {"file_id":wool["id"],"version":wool["version"],"sha256":wool["sha256"],
                 "name":wool["name"],"mime":wool["mime"],"size":wool["size"]}
            ]
        }])
    );
    let viewer = t.person("Ravi", Role::Viewer);
    assert_eq!(viewer.call("messages.get", json!({"id":reply["id"]})).await.unwrap(), reply);
    let replacement = t.file(PATH, "The newer swatch is cotton.").await;
    assert_ne!(replacement["version"], wool["version"]);
    assert_eq!(
        viewer.call("files.read", json!({"id":wool["id"],"version":wool["version"]})).await.unwrap()["text"],
        "Wool."
    );
    assert_eq!(t.messages().await, json!([reply, origin]));
    assert!(reply["run_id"].is_null());
    assert_eq!(t.desk.ok("conversations.get", json!({"id":t.chat})).await["queued"], 0);
    assert_eq!(t.desk.ok("runs.list", json!({})).await, json!([]));
    assert!(t.desk.brain.seen().is_empty());
    assert!(t.desk.k.db().read(|db| range(db, &t.chat, 0, i64::MAX, 10)).unwrap().is_empty());
    let model = testkit::agent(&t.desk.k, &t.agent);
    assert_eq!(model.call("messages.list", json!({"conversation_id":t.chat})).await.unwrap(), json!([]));
    assert!(model.call("messages.get", json!({"id":reply["id"]})).await.is_err());
    assert_eq!(model.call("messages.search", json!({"query":"teamreplyfixture"})).await.unwrap(), json!([]));
}

#[tokio::test(flavor = "multi_thread")]
async fn invalid_or_inaccessible_quote_targets_are_refused_including_erased_messages() {
    let t = Team::start().await;
    let other = id(&t.desk.ok("conversations.create", json!({"kind":"group","agent_ids":[t.agent]})).await);
    let wrong_chat = t.seed(&other, &Sender::Owner, MessageState::Complete, vec![Part::text("Other room")]);
    let writing = t.seed(&t.chat, &Sender::Owner, MessageState::Writing, vec![Part::text("Working")]);
    let sys = t.seed(&t.chat, &Sender::Chausar, MessageState::Complete, vec![Part::ContextReset]);
    let erased = t.seed(&t.chat, &Sender::Owner, MessageState::Complete, vec![Part::text("Erase me")]);
    t.desk.ok("messages.remove", json!({"id":erased})).await;
    let mut draft = t.draft("My human reply").await;
    for invalid in [wrong_chat.as_str(), &writing, &sys, &erased, "msg_missing", ""] {
        draft["reply_to"] = json!(invalid);
        assert!(t.member().call(POST, draft.clone()).await.is_err(), "{invalid}");
    }
    let agent = Sender::Agent { agent_id: t.agent.clone() };
    let visible = t.seed(&t.chat, &agent, MessageState::Complete, vec![Part::text("The sample is ready")]);
    t.quote(&mut draft, &visible).await;
    let mut missing = draft.clone();
    missing["expected_reply_updated_at"] = Value::Null;
    assert!(t.member().call(POST, missing).await.is_err());
    let mut orphan = draft.clone();
    orphan["reply_to"] = Value::Null;
    assert!(t.member().call(POST, orphan).await.is_err());
    let reply = t.member().call(POST, draft.clone()).await.unwrap();
    assert_eq!(reply["reply_to"], visible);
    t.desk.ok("messages.remove", json!({"id":visible})).await;
    assert!(t.member().call(POST, draft).await.is_err());
    assert_eq!(t.messages().await.as_array().unwrap().len(), 3);
}

#[tokio::test(flavor = "multi_thread")]
async fn an_edited_quote_needs_a_new_reply_request() {
    let t = Team::start().await;
    let target = t.seed(&t.chat, &Sender::Owner, MessageState::Complete, vec![Part::text("Wool")]);
    let mut reply = t.draft("I will bring the swatch.").await;
    t.quote(&mut reply, &target).await;
    t.member().call(POST, reply.clone()).await.unwrap();
    t.desk.ok("messages.edit", json!({"id":target,"text":"Linen"})).await;
    assert!(t.member().call(POST, reply.clone()).await.is_err());
    reply["request_id"] = json!(uuid::Uuid::new_v4().to_string());
    // Even a fresh request must not accept a quote changed during composition.
    assert!(t.member().call(POST, reply.clone()).await.is_err());
    t.quote(&mut reply, &target).await;
    assert_eq!(t.member().call(POST, reply).await.unwrap()["reply_to"], target);
}

#[tokio::test(flavor = "multi_thread")]
async fn each_attachment_needs_an_exact_current_workspace_revision() {
    let t = Team::start().await;
    let before = t.file(PATH, "Original swatches.").await;
    let second = t.file("labels.txt", "Labels.").await;
    let mut reviewed = t.draft(WORDS).await;
    attach(&mut reviewed, &[&before, &second]);
    let mut bad = reviewed.clone();
    bad.as_object_mut().unwrap().remove("expect_files");
    assert!(t.member().call(POST, bad).await.is_err());
    let mut bad = reviewed.clone();
    bad["expect_files"].as_array_mut().unwrap().reverse();
    assert!(t.member().call(POST, bad).await.is_err());
    let mut bad = reviewed.clone();
    bad["expect_files"][1]["sha256"] = before["sha256"].clone();
    assert!(t.member().call(POST, bad).await.is_err());
    let mut bad = reviewed.clone();
    bad["expect_files"][0]["version"] = json!(before["version"].as_u64().unwrap() + 1);
    assert!(t.member().call(POST, bad).await.is_err());
    let mut bad = reviewed.clone();
    attach(&mut bad, &[&before, &before]);
    assert!(t.member().call(POST, bad).await.is_err());
    let mut bad = reviewed.clone();
    attach(&mut bad, &[&before; 21]);
    assert!(t.member().call(POST, bad).await.is_err());

    let outside = t.desk.ok("workspaces.create", json!({"name":"Synthetic outside","kind":"business"})).await;
    let outside = t.desk.k.ctx(Actor::Owner, outside["id"].as_str());
    let outside =
        outside.call("files.write", json!({"path":PATH,"text":"Original swatches."})).await.unwrap();
    let mut bad = reviewed.clone();
    attach(&mut bad, &[&outside]);
    assert!(t.desk.call(POST, bad).await.is_err());

    let current = t.file(PATH, "Revised swatches.").await;
    assert!(t.member().call(POST, reviewed.clone()).await.is_err());
    attach(&mut reviewed, &[&current, &second]);
    t.desk.ok("files.mark", json!({"id":second["id"],"draft":true})).await;
    assert!(t.member().call(POST, reviewed.clone()).await.is_err());
    t.desk.ok("files.mark", json!({"id":second["id"],"withheld":"Awaiting review."})).await;
    assert!(t.member().call(POST, reviewed.clone()).await.is_err());
    t.desk.ok("files.mark", json!({"id":second["id"]})).await;
    std::fs::write(
        t.desk.home.root().join("files").join(&t.workspace).join(PATH),
        b"Changed outside Files after selection.",
    )
    .unwrap();
    assert!(t.member().call(POST, reviewed).await.is_err());
    assert_eq!(t.messages().await, json!([]));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_lost_receipt_cannot_rebind_the_request_or_recreate_an_erased_post() {
    let t = Team::start().await;
    let target = t.seed(&t.chat, &Sender::Owner, MessageState::Complete, vec![Part::text("First swatch")]);
    let second = t.seed(&t.chat, &Sender::Owner, MessageState::Complete, vec![Part::text("Second swatch")]);
    let file = t.file(PATH, "File before.").await;
    let mut draft = t.draft(WORDS).await;
    t.quote(&mut draft, &target).await;
    attach(&mut draft, &[&file]);
    let mut competitor = draft.clone();
    t.quote(&mut competitor, &second).await;
    let [a, b] = race(t.member(), draft.clone(), competitor.clone()).await;
    let (message, winning, rejected) = match (a, b) {
        (Ok(m), Err(_)) => (m, draft, competitor),
        (Err(_), Ok(m)) => (m, competitor, draft),
        results => panic!("one draft should win: {results:?}"),
    };
    assert_eq!(t.member().call(POST, winning.clone()).await.unwrap(), message);
    assert!(t.member().call(POST, rejected).await.is_err());

    let mut fresh = winning.clone();
    let next = t.file(PATH, "File later.").await;
    attach(&mut fresh, &[&next]);
    assert!(t.member().call(POST, fresh.clone()).await.is_err());
    assert!(t.member().call(POST, winning).await.is_err());

    fresh["request_id"] = json!(uuid::Uuid::new_v4().to_string());
    let removable = t.member().call(POST, fresh.clone()).await.unwrap();
    assert_eq!(
        t.member().call("messages.remove", json!({"id":removable["id"]})).await.unwrap(),
        json!({"ok":true})
    );
    assert!(t.member().call(POST, fresh).await.is_err());

    let plain = t.draft("A text-only post").await;
    t.member().call(POST, plain.clone()).await.unwrap();
    t.desk
        .ok("devices.pair_start", json!({"name":"Another reader","role":"viewer","workspaces":[t.workspace]}))
        .await;
    let mut refreshed = plain.clone();
    refreshed["expected_access"] = t.access().await;
    assert_ne!(refreshed["expected_access"], plain["expected_access"]);
    assert!(t.member().call(POST, plain).await.is_err());
    assert!(t.member().call(POST, refreshed).await.is_err());
    assert_eq!(t.messages().await.as_array().unwrap().len(), 4);
}

#[tokio::test(flavor = "multi_thread")]
async fn member_deletion_checks_the_saved_author_and_current_access() {
    let t = Team::start().await;
    let member = t.member();
    let owner_post = t.desk.ok(POST, t.draft("A note from the owner").await).await;
    let own = member.call(POST, t.draft("Memberdeletefixture").await).await.unwrap();
    let target = json!({"id":own["id"]});
    let set_access =
        |level: &str| json!({"id":"Mina","workspace_id":t.workspace,"agents":{(t.agent.clone()):level}});
    t.desk.ok("devices.set_agents", set_access("view")).await;
    assert_eq!(member.call("messages.remove", target.clone()).await.unwrap_err().code, Code::Denied);
    t.desk.ok("devices.set_agents", set_access("manage")).await;
    assert_eq!(
        member.call("messages.remove", json!({"id":owner_post["id"]})).await.unwrap_err().code,
        Code::Denied
    );
    assert!(
        member.call("messages.remove", json!({"id":owner_post["id"],"sender":own["sender"]})).await.is_err()
    );
    let viewer = t.person("Ravi", Role::Viewer);
    assert_eq!(viewer.call("messages.remove", target.clone()).await.unwrap_err().code, Code::Denied);
    let agent = testkit::agent(&t.desk.k, &t.agent);
    assert!(agent.call("messages.remove", target.clone()).await.is_err());

    t.desk.ok("devices.set_agents", set_access("chat")).await;
    assert!(
        member.call("people.me", json!({})).await.unwrap()["may"]
            .as_array()
            .unwrap()
            .contains(&json!("messages.remove"))
    );
    member.call("messages.remove", target.clone()).await.unwrap();
    assert_eq!(member.call("messages.get", target).await.unwrap_err().code, Code::NotFound);
    assert_eq!(t.desk.ok("messages.search", json!({"query":"Memberdeletefixture"})).await, json!([]));
    assert_eq!(t.messages().await, json!([owner_post]));

    let replacement = member.call(POST, t.draft("A new post").await).await.unwrap();
    let target = json!({"id":replacement["id"]});
    t.desk.ok("devices.set_role", json!({"id":"Mina","role":"viewer"})).await;
    // A role downgrade is denied before looking up the post.
    assert_eq!(member.call("messages.remove", target.clone()).await.unwrap_err().code, Code::NotFound);
    assert_eq!(
        member.call("messages.remove", json!({"id":"msg_unknown"})).await.unwrap_err().code,
        Code::NotFound
    );
    let paired_owner = t.desk.owner().with_device(Some("Tablet"), true);
    paired_owner.call("messages.remove", target).await.unwrap();
    t.desk.ok("devices.revoke", json!({"id":"Tablet"})).await;
    assert_eq!(
        paired_owner.call("messages.remove", json!({"id":owner_post["id"]})).await.unwrap_err().code,
        Code::NotFound
    );
    assert_eq!(t.messages().await, json!([owner_post]));
    t.desk.k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn busy_requests_stay_until_stopped_and_their_ids_cannot_be_reinserted() {
    let t = Team::start().await;
    let member = t.member();
    t.desk.brain.then([Step::Hang]);
    let sent = member
        .call("messages.send", json!({"conversation_id":t.chat,"text":"Prepare a paper sample"}))
        .await
        .unwrap();
    let run = sent["run_id"].as_str().unwrap();
    let message = sent["message_id"].as_str().unwrap();
    let target = json!({"id":message});
    t.desk.turns(1).await;
    for actor in [&member, &t.desk.owner()] {
        assert_eq!(actor.call("messages.remove", target.clone()).await.unwrap_err().code, Code::Conflict);
    }
    assert_eq!(t.desk.run(run).await["state"], "working");
    let busy = t.desk.k.ext::<chausar_kernel::kernel::BrowserRunBusy>().unwrap();
    let still_busy = || {
        t.desk
            .k
            .db()
            .read(|db| {
                let agent: String =
                    db.query_row("SELECT agent_id FROM runs WHERE id=?", [run], |r| r.get(0))?;
                assert!(!(busy.0)(db, &t.workspace, "unrelated", &agent)?);
                assert!(!(busy.0)(db, &t.workspace, run, "unrelated")?);
                assert!(!(busy.0)(db, "unrelated", run, &agent)?);
                (busy.0)(db, &t.workspace, run, &agent)
            })
            .unwrap()
    };
    assert!(still_busy());
    assert!(member.call("messages.get", target.clone()).await.is_ok());
    t.desk.ok("runs.stop", json!({"id":run})).await;
    assert!(!still_busy());
    member.call("messages.remove", target.clone()).await.unwrap();
    assert_eq!(member.call("messages.get", target).await.unwrap_err().code, Code::NotFound);
    let retry = t.desk.k.db().write(|tx| {
        let sender = Sender::of(&member.actor);
        let mut retried = NewMessage::new(&t.workspace, &t.chat, &sender, vec![Part::text("Late delivery")]);
        retried.id = Some(message.to_owned());
        insert(tx, retried)
    });
    assert_eq!(retry.unwrap_err().code, Code::NotFound);
    t.desk.k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn author_and_reader_access_are_checked_again_before_saving_or_returning_a_receipt() {
    let t = Team::start().await;
    let file = t.file(PATH, "Only workspace readers may open this.").await;
    let mut draft = t.draft(WORDS).await;
    attach(&mut draft, &[&file]);
    let agent = testkit::agent(&t.desk.k, &t.agent);
    assert!(agent.call(POST, draft.clone()).await.is_err());
    assert!(t.person("Ravi", Role::Viewer).call(POST, draft.clone()).await.is_err());
    let paired_owner = t.desk.owner().with_device(Some("Tablet"), true);
    paired_owner.call(POST, draft.clone()).await.unwrap();
    let member = t.member();
    member.call(POST, draft.clone()).await.unwrap();
    t.desk
        .ok(
            "devices.set_agents",
            json!({"id":"Ravi","workspace_id":t.workspace,"agents":{(t.agent.clone()):"view"}}),
        )
        .await;
    assert!(member.call(POST, draft.clone()).await.is_err());
    draft["expected_access"] = t.access().await;
    draft["request_id"] = json!(uuid::Uuid::new_v4().to_string());
    assert!(member.call(POST, draft.clone()).await.is_err());

    let mut plain = t.draft("Workspace access is still required.").await;
    plain["reply_to"] = Value::Null;
    member.call(POST, plain.clone()).await.unwrap();
    paired_owner.call(POST, plain.clone()).await.unwrap();
    t.desk
        .k
        .db()
        .write(|tx| {
            tx.execute("UPDATE devices SET role='viewer' WHERE id='Tablet'", [])?;
            tx.execute("UPDATE devices SET revoked_at=1 WHERE id='Mina'", [])?;
            Ok(())
        })
        .unwrap();
    plain["expected_access"] = t.access().await;
    assert!(member.call(POST, plain.clone()).await.is_err());
    assert!(paired_owner.call(POST, plain).await.is_err());
    assert_eq!(t.messages().await.as_array().unwrap().len(), 4);
}

#[tokio::test(flavor = "multi_thread")]
async fn rename_before_post_requires_review_but_does_not_change_an_existing_receipt() {
    let t = Team::start().await;
    let file = t.file(PATH, "A swatch").await;
    let mut first = t.draft("").await;
    attach(&mut first, &[&file]);
    let published = t.member().call(POST, first.clone()).await.unwrap();
    t.desk.ok("files.move", json!({"from": PATH, "to":"renamed.txt"})).await;
    assert_eq!(t.member().call(POST, first.clone()).await.unwrap(), published);
    let mut stale = first.clone();
    stale["request_id"] = json!(uuid::Uuid::new_v4().to_string());
    assert_eq!(t.member().call(POST, stale.clone()).await.unwrap_err().code, chausar_kernel::Code::Conflict);
    first["expect_files"][0]["name"] = json!("renamed.txt");
    assert!(t.member().call(POST, first).await.is_err());
    stale["expect_files"][0]["name"] = json!("renamed.txt");
    let posted = t.member().call(POST, stale).await.unwrap();
    assert_eq!(posted["parts"][0]["attachments"][0]["name"], "renamed.txt");
    assert_eq!(t.messages().await.as_array().unwrap().len(), 2);
}
