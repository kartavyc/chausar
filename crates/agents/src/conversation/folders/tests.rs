use super::{recorded_roots, roots};
use chausar_kernel::{Actor, Autonomy, Clock, Code, Ctx, Home, Module, Role, testkit};
use chausar_providers::testkit::Scripted;
use serde_json::{Value, json};
use std::{fs, path::PathBuf};

const GET: &str = "conversations.channel_folders";
const SET: &str = "conversations.set_channel_folders";

fn modules() -> Vec<Box<dyn Module>> {
    vec![
        Box::new(chausar_providers::testkit::module(Scripted::echo())),
        Box::new(crate::Agents),
        Box::new(chausar_files::FilesModule::default()),
    ]
}

struct Projects(Home);

impl Projects {
    fn new() -> Self {
        Self(testkit::temp_home())
    }

    fn dir(&self, name: &str) -> PathBuf {
        self.0.dir(name).unwrap().canonicalize().unwrap()
    }
}

impl Drop for Projects {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(self.0.root());
    }
}

async fn call(c: &Ctx, op: &str, input: Value) -> Value {
    c.call(op, input).await.unwrap_or_else(|e| panic!("{op}: {e:?}"))
}

async fn team(owner: &Ctx) -> (Value, Value, Value) {
    let a = call(owner, "agents.create", json!({"name":"Mira"})).await["id"].clone();
    let b = call(owner, "agents.create", json!({"name":"Ravi"})).await["id"].clone();
    let main = call(owner, "conversations.create", json!({"agent_ids":[a,b],"title":"Workshop"})).await;
    (main["id"].clone(), a, b)
}

#[tokio::test(flavor = "multi_thread")]
async fn only_the_direct_host_owner_can_see_or_change_grants() {
    let k = testkit::kernel(modules()).await;
    let owner = testkit::owner(&k);
    let (id, a, _) = team(&owner).await;
    let ws = owner.workspace().unwrap();
    let project = Projects::new();
    let path = project.dir("sample-private-project");
    let before = call(&owner, GET, json!({"id":id})).await;
    let saved = call(&owner, SET, json!({"id":id,"revision":before["revision"],"paths":[path]})).await;
    assert_eq!(saved["folders"][0]["path"], json!(path));
    assert_eq!(saved["folders"][0]["available"], true);
    assert!(saved["folders"][0].get("dev").is_none());
    assert!(saved["folders"][0].get("ino").is_none());
    let path = path.to_str().unwrap();
    let non_host = [
        owner.clone().with_device(Some("paired-owner"), true),
        owner.clone().with_remote_origin(true),
        owner.clone().with_model_request("synthetic-request".into()),
        k.ctx(Actor::Person { device_id: "paired-member".into(), role: Role::Member }, Some(ws)),
        k.ctx(Actor::Person { device_id: "paired-viewer".into(), role: Role::Viewer }, Some(ws)),
        k.ctx(Actor::System { name: "fixture".into() }, Some(ws)),
        k.ctx(
            Actor::Workflow {
                workflow_id: "workflow_fixture".into(),
                run_id: "run_fixture".into(),
                step: None,
                reach: None,
            },
            Some(ws),
        ),
    ];
    for c in non_host {
        for (op, input) in
            [(GET, json!({"id":id})), (SET, json!({"id":id,"revision":saved["revision"],"paths":[]}))]
        {
            let err = c.call(op, input).await.unwrap_err();
            assert!(!serde_json::to_string(&err).unwrap().contains(path));
        }
    }
    for autonomy in [Autonomy::Suggest, Autonomy::Prepare, Autonomy::WithinLimits, Autonomy::Autonomous] {
        call(&owner, "agents.update", json!({"id":a,"autonomy":autonomy})).await;
        let c = testkit::agent(&k, a.as_str().unwrap());
        assert_eq!(c.call(GET, json!({"id":id})).await.unwrap_err().code, Code::Denied);
        let edit = json!({"id":id,"revision":saved["revision"],"paths":[]});
        assert_eq!(c.call(SET, edit).await.unwrap_err().code, Code::Denied);
    }
    assert_eq!(call(&owner, GET, json!({"id":id})).await, saved);
    assert!(k.db().read(|db| roots(db, "another-workspace", id.as_str().unwrap())).unwrap().is_empty());
    k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn grants_persist_but_roster_change_and_archival_revoke_them() {
    let home = testkit::temp_home();
    let clock = Clock::manual(testkit::START);
    let k = testkit::open(home.clone(), clock.clone(), modules());
    k.start().await.unwrap();
    let owner = testkit::owner(&k);
    let (id, a, b) = team(&owner).await;
    let child = call(&owner, "conversations.discuss", json!({"channel_id":id,"title":"Planning"})).await;
    let direct = call(&owner, "conversations.create", json!({"agent_ids":[a]})).await;
    for chat in [&child, &direct] {
        let err = owner.call(GET, json!({"id":chat["id"]})).await.unwrap_err();
        assert_eq!(err.code, Code::InvalidInput);
    }
    let projects = Projects::new();
    let path = projects.dir("survey");
    let read = json!({"id":id});
    let before = call(&owner, GET, read.clone()).await;
    call(&owner, "conversations.update", json!({"id":id,"agent_ids":[b,a]})).await;
    let edit = |revision: &Value| json!({"id":id,"revision":revision,"paths":[path]});
    assert_eq!(owner.call(SET, edit(&before["revision"])).await.unwrap_err().code, Code::Conflict);
    let fresh = call(&owner, GET, read.clone()).await;
    let saved = call(&owner, SET, edit(&fresh["revision"])).await;
    call(&owner, "conversations.update", json!({"id":id,"title":"Updated","agent_ids":[b,a]})).await;
    assert_eq!(call(&owner, GET, read.clone()).await, saved);

    k.shutdown().await;
    drop(owner);
    drop(k);
    let k = testkit::open(home, clock, modules());
    k.start().await.unwrap();
    let owner = testkit::owner(&k);
    assert_eq!(call(&owner, GET, read.clone()).await, saved);
    call(&owner, "conversations.update", json!({"id":id,"agent_ids":[a,b]})).await;
    let reordered = call(&owner, GET, read.clone()).await;
    assert_eq!(reordered["folders"], json!([]));
    assert_ne!(reordered["revision"], saved["revision"]);
    let saved = call(&owner, SET, edit(&reordered["revision"])).await;
    call(&owner, "agents.archive", json!({"id":b})).await;
    let after = call(&owner, GET, read.clone()).await;
    assert_eq!(after["folders"], json!([]));
    assert_ne!(after["revision"], saved["revision"]);
    assert_eq!(owner.call(SET, edit(&saved["revision"])).await.unwrap_err().code, Code::Conflict);
    call(&owner, "agents.restore", json!({"id":b})).await;
    let restored = call(&owner, GET, read.clone()).await;
    assert_eq!(restored["folders"], json!([]));
    assert_ne!(restored["revision"], after["revision"]);

    let saved = call(&owner, SET, edit(&restored["revision"])).await;
    call(&owner, "conversations.archive", read.clone()).await;
    assert!(owner.call(GET, read.clone()).await.is_err());
    call(&owner, "conversations.restore", read.clone()).await;
    let after = call(&owner, GET, read).await;
    assert_eq!(after["folders"], json!([]));
    assert_ne!(after["revision"], saved["revision"]);
    assert_eq!(owner.call(SET, edit(&saved["revision"])).await.unwrap_err().code, Code::Conflict);
    k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn invalid_roots_cannot_be_saved_and_replaced_roots_require_fresh_consent() {
    let k = testkit::kernel(modules()).await;
    let owner = testkit::owner(&k);
    let (id, _, _) = team(&owner).await;
    let ws = owner.workspace().unwrap();
    let channel = id.as_str().unwrap();
    let projects = Projects::new();
    let path = projects.dir("survey");
    let sub = projects.dir("survey/samples");
    let private = projects.dir(".ssh/config");
    let missing = projects.0.root().join("missing");
    let read = json!({"id":id});
    let before = call(&owner, GET, read.clone()).await;
    let edit = |revision: &Value, paths: Value| json!({"id":id,"revision":revision,"paths":paths});
    for paths in [
        json!([path, path]),
        json!([path, sub]),
        json!([sub, path]),
        json!([private]),
        json!([missing]),
        json!(["relative"]),
        json!([path.join("../survey")]),
        json!(vec![&path; 9]),
        json!([k.home().root()]),
    ] {
        assert_eq!(
            owner.call(SET, edit(&before["revision"], paths)).await.unwrap_err().code,
            Code::InvalidInput
        );
    }
    assert_eq!(call(&owner, GET, read.clone()).await, before);

    // A Link created separately, even for another workspace, blocks both ancestors and descendants.
    k.db()
        .write(|tx| {
            tx.execute(
                "INSERT INTO file_links VALUES('another-workspace','fixture',?,0)",
                [sub.to_str().unwrap()],
            )?;
            Ok(())
        })
        .unwrap();
    let blocked = edit(&before["revision"], json!([path]));
    assert_eq!(owner.call(SET, blocked).await.unwrap_err().code, Code::InvalidInput);
    k.db()
        .write(|tx| {
            tx.execute("DELETE FROM file_links WHERE name='fixture'", [])?;
            Ok(())
        })
        .unwrap();

    let saved = call(&owner, SET, edit(&before["revision"], json!([path]))).await;
    let original_id = &saved["folders"][0]["id"];
    let open = k.db().read(|db| roots(db, ws, channel)).unwrap();
    assert_eq!(open[0].id, original_id.as_str().unwrap());
    assert_eq!(open[0].path, path);

    k.db()
        .write(|tx| {
            tx.execute(
                "INSERT INTO file_links VALUES('another-workspace','fixture',?,0)",
                [sub.to_str().unwrap()],
            )?;
            Ok(())
        })
        .unwrap();
    assert!(k.db().read(|db| roots(db, ws, channel)).unwrap().is_empty());
    let linked = call(&owner, GET, read.clone()).await;
    assert_ne!(linked["revision"], saved["revision"]);
    assert_eq!(linked["folders"][0]["available"], false);
    k.db()
        .write(|tx| {
            tx.execute("DELETE FROM file_links WHERE name='fixture'", [])?;
            Ok(())
        })
        .unwrap();

    let renamed = projects.0.root().join("old-survey");
    fs::rename(&path, renamed).unwrap();
    fs::create_dir(&path).unwrap();
    assert!(k.db().read(|db| roots(db, ws, channel)).unwrap().is_empty());
    assert_eq!(
        k.db().read(|db| recorded_roots(db, ws, channel)).unwrap()[0].id,
        original_id.as_str().unwrap()
    );
    let unavailable = call(&owner, GET, read).await;
    assert_ne!(unavailable["revision"], saved["revision"]);
    assert_eq!(unavailable["folders"][0]["path"], json!(path));
    assert_eq!(unavailable["folders"][0]["available"], false);

    for (revision, code) in
        [(&saved["revision"], Code::Conflict), (&unavailable["revision"], Code::InvalidInput)]
    {
        assert_eq!(owner.call(SET, edit(revision, json!([path]))).await.unwrap_err().code, code);
    }
    let cleared = call(&owner, SET, edit(&unavailable["revision"], json!([]))).await;
    let new = call(&owner, SET, edit(&cleared["revision"], json!([path]))).await;
    assert_ne!(new["folders"][0]["id"], *original_id);
    k.shutdown().await;
}
