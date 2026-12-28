use super::{recorded_roots, roots};
use chausar_kernel::{Actor, Autonomy, Clock, Code, Ctx, Home, Module, Role, testkit};
use chausar_providers::testkit::Scripted;
use serde_json::{Value, json};
use std::{fs, path::PathBuf};

mod blocked;
pub(super) use blocked::wait_at;

const GET: &str = "conversations.channel_folders";
const REVIEW: &str = "conversations.review_channel_folders";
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

fn edit(id: &Value, revision: &Value, paths: Value) -> Value {
    json!({"id":id,"revision":revision,"paths":paths})
}

async fn reviewed_edit(c: &Ctx, id: &Value, revision: &Value, paths: Value) -> Value {
    let review = call(c, REVIEW, edit(id, revision, paths)).await;
    let canonical: Vec<_> =
        review["folders"].as_array().unwrap().iter().map(|folder| &folder["path"]).collect();
    json!({"id":id,"revision":revision,"paths":canonical,"review":review["review"]})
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
    let pending = reviewed_edit(&owner, &id, &before["revision"], json!([path])).await;
    let saved = call(&owner, SET, pending).await;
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
        let review = edit(&id, &saved["revision"], json!([path]));
        let revoke = edit(&id, &saved["revision"], json!([]));
        for (op, input) in [(GET, json!({"id":id})), (REVIEW, review), (SET, revoke)] {
            let err = c.call(op, input).await.unwrap_err();
            assert!(!serde_json::to_string(&err).unwrap().contains(path));
        }
    }
    for autonomy in [Autonomy::Suggest, Autonomy::Prepare, Autonomy::WithinLimits, Autonomy::Autonomous] {
        call(&owner, "agents.update", json!({"id":a,"autonomy":autonomy})).await;
        let c = testkit::agent(&k, a.as_str().unwrap());
        assert_eq!(c.call(GET, json!({"id":id})).await.unwrap_err().code, Code::Denied);
        let review = edit(&id, &saved["revision"], json!([path]));
        assert_eq!(c.call(REVIEW, review).await.unwrap_err().code, Code::Denied);
        let revoke = edit(&id, &saved["revision"], json!([]));
        assert_eq!(c.call(SET, revoke).await.unwrap_err().code, Code::Denied);
    }
    assert_eq!(call(&owner, GET, json!({"id":id})).await, saved);
    assert!(k.db().read(|db| roots(db, "another-workspace", id.as_str().unwrap(), None)).unwrap().is_empty());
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
    assert_eq!(before["folders"], json!([]));
    let first = reviewed_edit(&owner, &id, &before["revision"], json!([path])).await;
    call(&owner, "conversations.update", json!({"id":id,"agent_ids":[b,a]})).await;
    assert_eq!(owner.call(SET, first.clone()).await.unwrap_err().code, Code::Conflict);
    assert_eq!(
        owner.call(REVIEW, edit(&id, &before["revision"], json!([path]))).await.unwrap_err().code,
        Code::Conflict
    );
    let fresh = call(&owner, GET, read.clone()).await;
    assert_eq!(fresh["folders"], json!([]));
    assert_ne!(fresh["revision"], before["revision"]);
    let mut replay = first;
    replay["revision"] = fresh["revision"].clone();
    assert_eq!(owner.call(SET, replay).await.unwrap_err().code, Code::Conflict);
    let saved = call(&owner, SET, reviewed_edit(&owner, &id, &fresh["revision"], json!([path])).await).await;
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
    let saved =
        call(&owner, SET, reviewed_edit(&owner, &id, &reordered["revision"], json!([path])).await).await;
    let pending = reviewed_edit(&owner, &id, &saved["revision"], json!([path])).await;
    call(&owner, "agents.archive", json!({"id":b})).await;
    let after = call(&owner, GET, read.clone()).await;
    assert_eq!(after["folders"], json!([]));
    assert_ne!(after["revision"], saved["revision"]);
    assert_eq!(owner.call(SET, pending).await.unwrap_err().code, Code::Conflict);
    call(&owner, "agents.restore", json!({"id":b})).await;
    let restored = call(&owner, GET, read.clone()).await;
    assert_eq!(restored["folders"], json!([]));
    assert_ne!(restored["revision"], after["revision"]);

    let saved =
        call(&owner, SET, reviewed_edit(&owner, &id, &restored["revision"], json!([path])).await).await;
    let pending = reviewed_edit(&owner, &id, &saved["revision"], json!([path])).await;
    call(&owner, "conversations.archive", read.clone()).await;
    assert!(owner.call(GET, read.clone()).await.is_err());
    call(&owner, "conversations.restore", read.clone()).await;
    let after = call(&owner, GET, read).await;
    assert_eq!(after["folders"], json!([]));
    assert_ne!(after["revision"], saved["revision"]);
    assert_eq!(owner.call(SET, pending).await.unwrap_err().code, Code::Conflict);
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
    for paths in [
        json!([path, path]),
        json!([path, sub]),
        json!([sub, path]),
        json!([private]),
        json!([projects.dir(".project")]),
        json!([projects.dir("Secrets")]),
        json!([missing]),
        json!(["relative"]),
        json!([path.join("../survey")]),
        json!(vec![&path; 9]),
        json!([k.home().root()]),
    ] {
        assert_eq!(
            owner.call(REVIEW, edit(&id, &before["revision"], paths)).await.unwrap_err().code,
            Code::InvalidInput
        );
    }
    assert_eq!(call(&owner, GET, read.clone()).await, before);

    // A Link created separately, even for another workspace, blocks both ancestors and descendants.
    let before_link = reviewed_edit(&owner, &id, &before["revision"], json!([path])).await;
    k.db()
        .write(|tx| {
            tx.execute(
                "INSERT INTO file_links VALUES('another-workspace','fixture',?,0)",
                [sub.to_str().unwrap()],
            )?;
            Ok(())
        })
        .unwrap();
    let blocked = edit(&id, &before["revision"], json!([path]));
    assert_eq!(owner.call(REVIEW, blocked).await.unwrap_err().code, Code::InvalidInput);
    assert_eq!(owner.call(SET, before_link).await.unwrap_err().code, Code::Conflict);
    k.db()
        .write(|tx| {
            tx.execute("DELETE FROM file_links WHERE name='fixture'", [])?;
            Ok(())
        })
        .unwrap();

    let saved = call(&owner, SET, reviewed_edit(&owner, &id, &before["revision"], json!([path])).await).await;
    let original_id = &saved["folders"][0]["id"];
    let open = k.db().read(|db| roots(db, ws, channel, None)).unwrap();
    assert_eq!(open[0].id, original_id.as_str().unwrap());
    assert_eq!(open[0].path, path);
    let pending = reviewed_edit(&owner, &id, &saved["revision"], json!([path])).await;

    k.db()
        .write(|tx| {
            tx.execute(
                "INSERT INTO file_links VALUES('another-workspace','fixture',?,0)",
                [sub.to_str().unwrap()],
            )?;
            Ok(())
        })
        .unwrap();
    assert!(k.db().read(|db| roots(db, ws, channel, None)).unwrap().is_empty());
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
    assert!(k.db().read(|db| roots(db, ws, channel, None)).unwrap().is_empty());
    assert_eq!(
        k.db().read(|db| recorded_roots(db, ws, channel)).unwrap()[0].id,
        original_id.as_str().unwrap()
    );
    let unavailable = call(&owner, GET, read).await;
    assert_ne!(unavailable["revision"], saved["revision"]);
    assert_eq!(unavailable["folders"][0]["path"], json!(path));
    assert_eq!(unavailable["folders"][0]["available"], false);

    assert_eq!(owner.call(SET, pending).await.unwrap_err().code, Code::Conflict);
    assert_eq!(
        owner.call(REVIEW, edit(&id, &unavailable["revision"], json!([path]))).await.unwrap_err().code,
        Code::InvalidInput
    );
    let cleared = call(&owner, SET, edit(&id, &unavailable["revision"], json!([]))).await;
    let new = call(&owner, SET, reviewed_edit(&owner, &id, &cleared["revision"], json!([path])).await).await;
    assert_ne!(new["folders"][0]["id"], *original_id);
    k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn swapping_any_proposed_directory_requires_another_review() {
    let k = testkit::kernel(modules()).await;
    let owner = testkit::owner(&k);
    let (id, _, _) = team(&owner).await;
    let projects = Projects::new();
    let retained = projects.dir("retained");
    let added = projects.dir("proposed");
    let read = json!({"id":id});
    let before = call(&owner, GET, read.clone()).await;
    let initial = reviewed_edit(&owner, &id, &before["revision"], json!([retained])).await;
    let saved = call(&owner, SET, initial).await;
    let pending = reviewed_edit(&owner, &id, &saved["revision"], json!([retained, added])).await;

    fs::rename(&added, projects.0.root().join("original")).unwrap();
    fs::create_dir(&added).unwrap();
    // The conflict must come from the proposed list, since the stored grant is still current.
    assert_eq!(call(&owner, GET, read.clone()).await, saved);
    let error = owner.call(SET, pending).await.unwrap_err();
    assert_eq!(error.code, Code::Conflict);
    assert_eq!(error.message, "The team or its folders changed. Review them and try again.");
    assert_eq!(call(&owner, GET, read).await, saved);

    let fresh = reviewed_edit(&owner, &id, &saved["revision"], json!([retained, added])).await;
    let changed = call(&owner, SET, fresh).await;
    assert_eq!(changed["folders"][0], saved["folders"][0]);
    assert_eq!(changed["folders"][1]["path"], json!(added));
    k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn review_is_bound_to_the_chat_revision_and_ordered_canonical_list() {
    let k = testkit::kernel(modules()).await;
    let owner = testkit::owner(&k);
    let (id, a, b) = team(&owner).await;
    let other = call(&owner, "conversations.create", json!({"agent_ids":[a,b],"title":"Second workshop"}))
        .await["id"]
        .clone();
    let projects = Projects::new();
    let first = projects.dir("first");
    let second = projects.dir("second");
    let alias = format!("{}/.", first.display());
    let before = call(&owner, GET, json!({"id":id})).await;
    let other_before = call(&owner, GET, json!({"id":other})).await;
    let revision = &before["revision"];
    let review = call(&owner, REVIEW, edit(&id, revision, json!([alias, second]))).await;
    assert_eq!(review["folders"][0]["path"], json!(first));
    assert_eq!(review["folders"][0]["name"], "first");
    assert_eq!(review["folders"][0]["available"], true);
    assert!(review["folders"][0].get("dev").is_none());
    assert!(review["folders"][0].get("ino").is_none());
    assert!(review["folders"][0].get("created").is_none());
    let token = &review["review"];
    assert!(token.as_str().is_some_and(|token| !token.is_empty()));
    let empty = call(&owner, REVIEW, edit(&id, revision, json!([]))).await;
    assert_eq!(empty["folders"], json!([]));
    assert!(empty["review"].as_str().is_some_and(|token| !token.is_empty()));
    assert_eq!(call(&owner, GET, json!({"id":id})).await, before);

    for invalid in [
        edit(&id, revision, json!([first, second])),
        json!({"id":id,"revision":revision,"paths":[first,second],"review":"unknown"}),
        json!({"id":id,"revision":revision,"paths":[first,second],"review":empty["review"]}),
        json!({"id":id,"revision":revision,"paths":[second,first],"review":token}),
        json!({"id":id,"revision":revision,"paths":[first],"review":token}),
        json!({"id":id,"revision":revision,"paths":[],"review":token}),
        json!({"id":id,"revision":revision,"paths":[alias,second],"review":token}),
        json!({"id":other,"revision":other_before["revision"],"paths":[first,second],"review":token}),
    ] {
        assert_eq!(owner.call(SET, invalid).await.unwrap_err().code, Code::Conflict);
    }
    let mut input = json!({"id":id,"revision":revision,"paths":[first,second],"review":token});
    let saved = call(&owner, SET, input.clone()).await;
    let wanted = saved["folders"][1]["id"].as_str().unwrap();
    let selected =
        k.db().read(|db| roots(db, owner.workspace().unwrap(), id.as_str().unwrap(), Some(wanted))).unwrap();
    assert_eq!(selected.len(), 1);
    assert_eq!(selected[0].path, second);
    assert_eq!(saved["folders"], review["folders"]);
    input["revision"] = saved["revision"].clone();
    assert_eq!(owner.call(SET, input).await.unwrap_err().code, Code::Conflict);
    let revoke = reviewed_edit(&owner, &id, &saved["revision"], json!([])).await;
    let cleared = call(&owner, SET, revoke).await;
    assert_eq!(cleared["folders"], json!([]));
    assert_ne!(cleared["revision"], saved["revision"]);
    assert_eq!(call(&owner, GET, json!({"id":other})).await, other_before);
    k.shutdown().await;
}
