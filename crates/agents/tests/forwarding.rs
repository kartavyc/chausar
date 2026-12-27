mod common;

use chausar_agents::message::{NewMessage, insert, range};
use chausar_agents::types::{Part, Sender};
use chausar_kernel::{Actor, Clock, Ctx, Role, testkit};
use chausar_providers::testkit::Scripted;
use common::{Desk, World, id, modules};
use serde_json::{Value, json};
use std::sync::Arc;

const PREVIEW: &str = "messages.forward_preview";
const FORWARD: &str = "messages.forward";
const WORDS: &str = "Put the swatches on the table. @everyone";

struct Chats {
    desk: Desk,
    workspace: String,
    target: String,
    origin: String,
    file: Value,
    source: Value,
}

impl Chats {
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
                for (name, role) in [("Mina", "member"), ("Ravi", "viewer")] {
                    tx.execute(
                        "INSERT INTO devices(id,name,role,token_hash,created_at,workspaces) VALUES(?1,?1,?2,?1,0,?3)",
                        rusqlite::params![name, role, json!([workspace]).to_string()],
                    )?;
                }
                Ok(())
            })
            .unwrap();
        let desk = Desk { k, home, clock, brain, world };
        let origin =
            id(&desk.ok("conversations.create", json!({"title":"Cutting table","kind":"direct"})).await);
        let agent = desk.agent("Ila").await;
        let target = id(&desk
            .ok("conversations.create", json!({"title":"Sewing room","kind":"group","agent_ids":[agent]}))
            .await);
        let file = desk.ok("files.write", json!({"path":"swatches.txt","text":"Linen and wool."})).await;
        let attachment: Part = serde_json::from_value(json!({
            "type":"file","file_id":file["id"],"version":file["version"],"sha256":file["sha256"],
            "name":file["name"],"mime":file["mime"],"size":file["size"],
        }))
        .unwrap();
        let source = desk
            .k
            .db()
            .write(|tx| {
                let source = insert(
                    tx,
                    NewMessage::new(
                        &workspace,
                        &origin,
                        &Sender::Owner,
                        vec![
                            Part::text(format!("{WORDS} <!-- hidden note -->")),
                            Part::Thinking { text: "hidden reasoning".into() },
                            Part::note("hidden extra"),
                            attachment,
                        ],
                    ),
                )?;
                Ok(json!({"source_id":source,"source_updated_at":tx.now,"conversation_id":target}))
            })
            .unwrap();
        Self { desk, workspace, target, origin, file, source }
    }

    fn member(&self) -> Ctx {
        self.desk.k.ctx(Actor::Person { device_id: "Mina".into(), role: Role::Member }, Some(&self.workspace))
    }

    async fn reviewed_by(&self, c: &Ctx) -> (Value, Value) {
        let review = c.call(PREVIEW, self.source.clone()).await.unwrap();
        let request = json!({"source":self.source,"revision":review["revision"],"request_id":uuid::Uuid::new_v4().to_string()});
        (review, request)
    }

    async fn empty(&self) {
        assert_eq!(self.desk.ok("messages.list", json!({"conversation_id":self.target})).await, json!([]));
        assert_eq!(self.desk.ok("runs.list", json!({})).await, json!([]));
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_reviewed_forward_posts_only_its_human_text_and_exact_existing_file_once() {
    let f = Chats::start().await;
    let member = f.member();
    let (review, request) = f.reviewed_by(&member).await;
    assert_eq!(review["text"], WORDS);
    assert_eq!(review["destination"], json!({"id":f.target,"title":"Sewing room"}));
    assert_eq!(review["readers"].as_array().unwrap().len(), 2);
    assert_eq!(
        review["attachments"],
        json!([{
            "file_id":f.file["id"],"version":f.file["version"],"sha256":f.file["sha256"],
            "name":f.file["name"],"mime":f.file["mime"],"size":f.file["size"],
        }])
    );
    assert!(!review.to_string().contains("hidden"));
    f.empty().await;

    let (a, b) = tokio::join!(member.call(FORWARD, request.clone()), member.call(FORWARD, request.clone()));
    let message = a.unwrap();
    assert_eq!(message, b.unwrap());
    assert_eq!(
        message["parts"],
        json!([{"type":"team_post","text":WORDS,"attachments":review["attachments"]}])
    );
    assert_eq!(message["sender"], json!({"kind":"person","device_id":"Mina"}));
    assert!(message["run_id"].is_null() && message["reply_to"].is_null());
    assert_eq!(f.desk.ok("messages.list", json!({"conversation_id":f.target})).await, json!([message]));
    assert_eq!(
        f.desk.ok("files.read", json!({"id":f.file["id"],"version":f.file["version"]})).await["text"],
        "Linen and wool."
    );
    assert!(f.desk.brain.seen().is_empty());
    assert!(f.desk.k.db().read(|db| range(db, &f.target, 0, i64::MAX, 10)).unwrap().is_empty());

    f.desk.ok("messages.remove", json!({"id":message["id"]})).await;
    assert!(member.call(FORWARD, request).await.is_err());
    f.empty().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn stale_reviews_cannot_publish_after_file_source_or_destination_changes() {
    let f = Chats::start().await;
    let member = f.member();
    let (_, request) = f.reviewed_by(&member).await;
    let mut forged = request.clone();
    forged["revision"] = json!("forged");
    assert!(member.call(FORWARD, forged).await.is_err());
    f.desk.ok("conversations.update", json!({"id":f.target,"title":"New channel name"})).await;
    assert!(member.call(FORWARD, request).await.is_err());

    let (_, request) = f.reviewed_by(&member).await;
    let ws = &f.workspace;
    f.desk.ok("devices.pair_start", json!({"role":"viewer","workspaces":[ws]})).await;
    assert!(member.call(FORWARD, request).await.is_err());

    let (_, request) = f.reviewed_by(&member).await;
    f.desk.ok("files.write", json!({"path":"swatches.txt","text":"Replacement."})).await;
    assert!(member.call(FORWARD, request).await.is_err());
    assert!(member.call(PREVIEW, f.source.clone()).await.is_err());
    f.empty().await;

    f.desk.ok("messages.edit", json!({"id":f.source["source_id"],"text":"Corrected."})).await;
    assert!(member.call(PREVIEW, f.source.clone()).await.is_err());
}

#[tokio::test(flavor = "multi_thread")]
async fn forwarding_cannot_bypass_origin_channels_or_file_access() {
    let f = Chats::start().await;
    let member = f.member();
    let (_, request) = f.reviewed_by(&member).await;
    let target = f.desk.ok("conversations.get", json!({"id":f.target})).await;
    let agent = target["agent_ids"][0].as_str().unwrap();
    let original = f.desk.ok("conversations.get", json!({"id":f.origin})).await;
    let lead = original["agent_ids"][0].as_str().unwrap();
    f.desk
        .ok(
            "devices.set_agents",
            json!({
                "id":"Ravi","workspace_id":f.workspace,"agents":{(lead):"view"}
            }),
        )
        .await;
    let (review, _) = f.reviewed_by(&member).await;
    assert_eq!(review["readers"].as_array().unwrap().len(), 1);
    f.desk
        .ok(
            "devices.set_agents",
            json!({
                "id":"Ravi","workspace_id":f.workspace,"agents":{(agent):"view"}
            }),
        )
        .await;
    assert!(member.call(PREVIEW, f.source.clone()).await.is_err());
    assert!(member.call(FORWARD, request).await.is_err());

    f.desk
        .ok(
            "devices.set_agents",
            json!({
                "id":"Ravi","workspace_id":f.workspace,"agents":{(agent):"view",(lead):"view"}
            }),
        )
        .await;
    assert!(member.call(PREVIEW, f.source.clone()).await.is_err());
    f.desk.ok("devices.set_agents", json!({"id":"Ravi","workspace_id":f.workspace,"agents":null})).await;

    let (review, request) = f.reviewed_by(&member).await;
    let discussion =
        f.desk.ok("conversations.discuss", json!({"channel_id":f.target,"title":"Discussion"})).await;
    let other = f.desk.ok("workspaces.create", json!({"name":"Another workspace","kind":"business"})).await;
    let cross = f
        .desk
        .k
        .ctx(Actor::Owner, Some(id(&other).as_str()))
        .call("conversations.create", json!({"kind":"group","title":"External workspace"}))
        .await
        .unwrap();
    for id in [&discussion["id"], &cross["id"]] {
        let mut source = f.source.clone();
        source["conversation_id"] = id.clone();
        assert!(member.call(PREVIEW, source).await.is_err());
    }
    let viewer =
        f.desk.k.ctx(Actor::Person { device_id: "Ravi".into(), role: Role::Viewer }, Some(&f.workspace));
    assert!(viewer.call(PREVIEW, f.source.clone()).await.is_err());
    assert!(viewer.call(FORWARD, request.clone()).await.is_err());

    f.desk
        .k
        .db()
        .write(|tx| {
            tx.execute("UPDATE files SET withheld='pending' WHERE id=?", [id(&f.file)])?;
            Ok(())
        })
        .unwrap();
    assert!(member.call(FORWARD, request).await.is_err());
    assert_eq!(review["attachments"][0]["name"], "swatches.txt");
    f.empty().await;
}
