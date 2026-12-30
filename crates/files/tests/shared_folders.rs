//! Tests use the real policy and operations. Only the agent directory is a fixture.
use chausar_files::FilesModule;
use chausar_kernel::{Actor, Autonomy, Clock, Code, Ctx, Kernel, Migration, Module, Role, Setup, testkit};
use serde_json::{Value, json};
struct People(Autonomy);

#[async_trait::async_trait]
impl Module for People {
    fn name(&self) -> &'static str {
        "people"
    }
    fn migrations(&self) -> Vec<Migration> {
        vec![Migration {
            module: "people",
            version: 1,
            sql: "CREATE TABLE agents(id TEXT PRIMARY KEY,workspace_id TEXT,name TEXT,state TEXT,hidden INTEGER) STRICT;",
        }]
    }
    fn register(&self, s: &mut Setup) {
        let level = self.0;
        s.autonomy(move |_, _, _| Ok(level));
    }
}
fn open(home: chausar_kernel::Home, level: Autonomy) -> Kernel {
    testkit::open(
        home,
        Clock::manual(testkit::START),
        vec![Box::new(FilesModule::default()), Box::new(People(level))],
    )
}
async fn setup(level: Autonomy) -> (Kernel, String, String) {
    let k = open(testkit::temp_home(), level);
    let ws = testkit::first_workspace(&k);
    let other = testkit::owner(&k)
        .call("workspaces.create", json!({"name":"Other","kind":"business"}))
        .await
        .unwrap()["id"]
        .as_str()
        .unwrap()
        .to_string();
    k.db()
        .write(|tx| {
            for (id, name, space) in [
                ("agt_1", "Meena", &ws),
                ("agt_2", "Ira", &ws),
                ("agt_3", "Ira", &ws),
                ("agt_4", "Meena", &other),
            ] {
                tx.execute("INSERT INTO agents VALUES(?,?,?,'active',0)", [id, space, name])?;
            }
            Ok(())
        })
        .unwrap();
    (k, ws, other)
}
const LIST: &str = "files.shared_folders";
const SAVE: &str = "files.set_shared_folder";
const DIR: &str = "Shared:/दुकान";
const PATH: &str = "Shared:/दुकान/orders.txt";
async fn request(c: &Ctx, grants: Value) -> Value {
    let v = c.call(LIST, json!({})).await.unwrap();
    json!({"name":"दुकान","workspace_id":v["workspace_id"],"revision":v["revision"],"create":v["folders"]==json!([]),"grants":grants})
}

#[tokio::test]
async fn one_review_changes_several_agents_and_revocation_survives_restart() {
    let (k, ws, other) = setup(Autonomy::Autonomous).await;
    let home = k.home().clone();
    let owner = k.ctx(Actor::Owner, Some(&ws));
    let agent = |id: &str| k.ctx(Actor::Agent { agent_id: id.into(), run_id: "run_test".into() }, Some(&ws));
    let (writer, reader, stranger) = (agent("agt_1"), agent("agt_2"), agent("agt_3"));
    let input = request(&owner, json!({"agt_1":"write","agt_2":"read"})).await;
    let saved = owner.call(SAVE, input.clone()).await.unwrap();
    assert_eq!(saved["folders"][0]["grants"], input["grants"]);
    assert_eq!(saved["agents"].as_array().unwrap().len(), 3);
    assert_eq!(owner.call(SAVE, input).await.unwrap_err().code, Code::Conflict);
    assert!(
        writer
            .call("files.list", json!({}))
            .await
            .unwrap()
            .as_array()
            .unwrap()
            .iter()
            .any(|e| e["path"] == DIR)
    );
    let f = writer.call("files.write", json!({"path":PATH,"text":"चाय"})).await.unwrap();
    assert_eq!(reader.call("files.list", json!({"path":DIR})).await.unwrap()[0]["file"], f);
    assert_eq!(reader.call("files.read", json!({"id":f["id"]})).await.unwrap()["text"], "चाय");
    assert!(reader.call("files.write", json!({"path":PATH,"text":"x","expect_version":1})).await.is_err());
    assert_eq!(stranger.call("files.list", json!({"path":"Shared:/"})).await.unwrap(), json!([]));
    let elsewhere = k.ctx(Actor::Owner, Some(&other));
    for c in [&stranger, &elsewhere] {
        for (op, input) in [
            ("files.list", json!({"path":DIR})),
            ("files.read", json!({"path":PATH})),
            ("files.get", json!({"id":f["id"]})),
            ("files.read", json!({"id":f["id"],"version":1})),
            ("files.copy", json!({"from":PATH,"to":"copy.txt"})),
            ("files.write", json!({"path":PATH,"text":"x","expect_version":1})),
        ] {
            assert!(c.call(op, input).await.is_err(), "{op}");
        }
    }
    let invalid = request(&owner, json!({"agt_2":"write","agt_4":"read"})).await;
    assert!(owner.call(SAVE, invalid.clone()).await.is_err());
    assert!(elsewhere.call(SAVE, invalid).await.is_err());
    assert_eq!(owner.call(LIST, json!({})).await.unwrap(), saved);
    let edit = request(&owner, json!({"agt_2":"write","agt_3":"read"})).await;
    owner.call(SAVE, edit.clone()).await.unwrap();
    assert!(owner.call(SAVE, edit).await.is_err());
    assert!(writer.call("files.read", json!({"id":f["id"]})).await.is_err());
    assert!(writer.call("files.write", json!({"path":PATH,"text":"x","expect_version":1})).await.is_err());
    reader.call("files.write", json!({"path":PATH,"text":"tea","expect_version":1})).await.unwrap();
    assert_eq!(stranger.call("files.read", json!({"path":PATH,"version":1})).await.unwrap()["text"], "चाय");
    assert_eq!(owner.call("files.usage", json!({})).await.unwrap()["stored_bytes"], 12);
    k.shutdown().await;
    let k = open(home, Autonomy::Autonomous);
    let owner = k.ctx(Actor::Owner, Some(&ws));
    let writer = k.ctx(writer.actor.clone(), Some(&ws));
    let reader = k.ctx(reader.actor.clone(), Some(&ws));
    assert!(writer.call("files.read", json!({"id":f["id"]})).await.is_err());
    assert_eq!(reader.call("files.read", json!({"id":f["id"]})).await.unwrap()["text"], "tea");
    owner.call(SAVE, request(&owner, json!({})).await).await.unwrap();
    assert!(reader.call("files.read", json!({"id":f["id"]})).await.is_err());
    assert_eq!(owner.call("files.read", json!({"path":PATH})).await.unwrap()["text"], "tea");
}

#[tokio::test]
async fn only_owner_can_manage_and_only_live_members_can_use_it() {
    for level in [Autonomy::Suggest, Autonomy::Prepare, Autonomy::WithinLimits, Autonomy::Autonomous] {
        let (k, ws, _) = setup(level).await;
        let owner = k.ctx(Actor::Owner, Some(&ws));
        let agent = k.ctx(Actor::Agent { agent_id: "agt_1".into(), run_id: "run_1".into() }, Some(&ws));
        let member = k.ctx(Actor::Person { device_id: "dev_1".into(), role: Role::Member }, Some(&ws));
        let input = request(&owner, json!({"agt_1":"read"})).await;
        for c in [&agent, &member] {
            assert!(c.call(LIST, json!({})).await.is_err());
            assert!(c.call(SAVE, input.clone()).await.is_err());
        }
        for bad in ["", "/", "~/Downloads", "../Other", "C:\\Windows", "Linked/Project", "a/b", ".ssh"] {
            let mut bad_input = input.clone();
            bad_input["name"] = json!(bad);
            assert!(owner.call(SAVE, bad_input).await.is_err());
        }
        owner.call(SAVE, input).await.unwrap();
        owner.call("files.write", json!({"path":PATH,"text":"orders"})).await.unwrap();
        assert!(
            agent.call("files.write", json!({"path":"Shared:/दुकान/extra.txt","text":"extra"})).await.is_err()
        );
        assert!(member.call("files.read", json!({"path":PATH})).await.is_err());
        let stale = request(&owner, json!({"agt_1":"write"})).await;
        k.db()
            .write(|tx| {
                tx.execute("UPDATE agents SET state='archived' WHERE id='agt_1'", [])?;
                Ok(())
            })
            .unwrap();
        assert!(owner.call(SAVE, stale).await.is_err());
        assert!(agent.call("files.read", json!({"path":PATH})).await.is_err());
        assert!(owner.call(SAVE, request(&owner, json!({"agt_1":"write"})).await).await.is_err());
        owner.call(SAVE, request(&owner, json!({})).await).await.unwrap();
    }
}

#[tokio::test]
async fn an_approval_cannot_publish_to_a_different_group_and_legacy_paths_stay_separate() {
    let (k, ws, _) = setup(Autonomy::Suggest).await;
    let owner = k.ctx(Actor::Owner, Some(&ws));
    let agent = k.ctx(Actor::Agent { agent_id: "agt_1".into(), run_id: "run_1".into() }, Some(&ws));
    let legacy =
        owner.call("files.write", json!({"path":"Shared/दुकान/orders.txt","text":"ordinary"})).await.unwrap();
    owner.call(SAVE, request(&owner, json!({"agt_1":"write"})).await).await.unwrap();
    assert_eq!(owner.call("files.list", json!({"path":DIR})).await.unwrap(), json!([]));
    let input = json!({"path":PATH,"text":"only Meena"});
    let ask = agent.call("files.write", input).await.unwrap_err();
    assert_eq!(ask.code, Code::ApprovalRequired, "{ask:?}");
    let id = ask.data.unwrap()["approval_id"].clone();
    let q = owner.call("approvals.get", json!({"id":id})).await.unwrap();
    assert!(q["facts"]["shown"].to_string().contains("Meena"));
    owner.call(SAVE, request(&owner, json!({"agt_1":"write","agt_2":"read"})).await).await.unwrap();
    assert!(
        owner
            .call("approvals.answer", json!({"id":id,"approve":true,"seen":q["facts"]["bound"]}))
            .await
            .is_err()
    );
    assert!(owner.call("files.read", json!({"path":PATH})).await.is_err());
    assert_eq!(owner.call("files.read", json!({"id":legacy["id"]})).await.unwrap()["text"], "ordinary");
}

#[tokio::test]
async fn identical_names_in_two_businesses_never_join_and_shared_bytes_count_toward_quota() {
    let (k, ws, other) = setup(Autonomy::Autonomous).await;
    let here = k.ctx(Actor::Owner, Some(&ws));
    let there = k.ctx(Actor::Owner, Some(&other));
    here.call(SAVE, request(&here, json!({"agt_1":"write"})).await).await.unwrap();
    there.call(SAVE, request(&there, json!({"agt_4":"write"})).await).await.unwrap();
    let one = here.call("files.write", json!({"path":PATH,"text":"private order"})).await.unwrap();
    let two = there.call("files.write", json!({"path":PATH,"text":"different order"})).await.unwrap();
    let agent = k.ctx(Actor::Agent { agent_id: "agt_1".into(), run_id: "run_1".into() }, Some(&ws));
    assert_ne!(one["id"], two["id"]);
    assert_eq!(agent.call("files.read", json!({"path":PATH})).await.unwrap()["text"], "private order");
    assert!(agent.call("files.read", json!({"id":two["id"],"path":PATH})).await.is_err());
    assert!(k.ctx(agent.actor.clone(), Some(&other)).call("files.read", json!({"path":PATH})).await.is_err());
    let size = 1024 * 1024;
    here.call("files.set_quota", json!({"bytes":size})).await.unwrap();
    for path in ["ordinary.txt", "Shared:/दुकान/large.txt"] {
        let error = here.call("files.write", json!({"path":path,"text":"a".repeat(size)})).await.unwrap_err();
        assert_eq!(error.code, Code::BudgetExceeded);
    }
    assert_eq!(there.call("files.read", json!({"path":PATH})).await.unwrap()["text"], "different order");
}
