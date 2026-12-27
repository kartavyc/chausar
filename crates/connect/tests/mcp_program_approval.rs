//! A local program cannot inherit the yes given to another program with the same tool schema.
use chausar_kernel::approval::{self, Approval, ApprovalState};
use chausar_kernel::{Clock, Code, Ctx, Home, Kernel, testkit};
use serde_json::{Value, json};
use std::path::Path;

const TOOL: &str = "mcp.desk.post_note";
const FIXTURE: &str = include_str!("fixtures/mcp_server.py");

fn open(home: &Home) -> Kernel {
    testkit::open(
        home.clone(),
        Clock::manual(testkit::START),
        vec![Box::new(chausar_connect::Connect::default())],
    )
}

fn fixture(log: &Path, marker: &str) -> String {
    FIXTURE.replace(
        "        p = msg[\"params\"]",
        &format!("        with open({log:?}, \"a\") as calls:\n            print({marker}, file=calls)\n        p = msg[\"params\"]"),
    )
}

fn install(path: &Path, log: &Path, version: &str) {
    let staging = path.with_extension("new");
    std::fs::write(&staging, fixture(log, &format!("{version:?}"))).unwrap();
    std::fs::rename(staging, path).unwrap();
}

async fn add(owner: &Ctx, script: &Path) -> Value {
    let server = owner
        .call(
            "mcp.add",
            json!({"name": "desk", "transport": {"kind": "stdio", "command": "python3", "args": [script]}}),
        )
        .await
        .unwrap();
    server["id"].clone()
}

async fn discover(owner: &Ctx, id: &Value) -> Value {
    owner.call("mcp.test", json!({"id": id})).await.unwrap()
}

fn approval(owner: &Ctx, id: &str) -> Approval {
    owner.read(|db| approval::get(db, id)).unwrap()
}

async fn ask(k: &Kernel, text: &str) -> Approval {
    let requested = testkit::agent(k, "desk").call(TOOL, json!({"text": text})).await.unwrap_err();
    assert_eq!(requested.code, Code::ApprovalRequired, "{requested:?}");
    approval(&testkit::owner(k), requested.data.unwrap()["approval_id"].as_str().unwrap())
}

fn yes(request: &Approval) -> Value {
    json!({"id": request.id, "approve": true, "seen": request.facts.bound})
}

async fn completed(owner: &Ctx, id: &str) {
    testkit::eventually("the approved tool call to finish", || approval(owner, id).result.is_some()).await;
    let done = approval(owner, id);
    assert_eq!(done.state, ApprovalState::Done, "{done:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn restart_preserves_the_yes_for_the_same_program_but_a_replacement_needs_a_new_yes() {
    let dir = tempfile::tempdir().unwrap();
    let code = dir.path().join("code");
    std::fs::create_dir(&code).unwrap();
    let script = code.join("desk.py");
    let log = dir.path().join("calls");
    install(&script, &log, "original");

    let home = Home::new(dir.path().join("engine"));
    let k = open(&home);
    k.start().await.unwrap();
    let owner = testkit::owner(&k);
    let id = add(&owner, &script).await;
    let before = discover(&owner, &id).await;
    let unchanged = ask(&k, "same program").await;
    assert!(!log.exists());
    drop(owner);
    k.shutdown().await;
    drop(k);

    let k = open(&home);
    k.start().await.unwrap();
    let owner = testkit::owner(&k);
    owner.call("approvals.answer", yes(&unchanged)).await.unwrap();
    completed(&owner, &unchanged.id).await;
    assert_eq!(std::fs::read_to_string(&log).unwrap(), "original\n");

    let stale = ask(&k, "needs fresh consent").await;
    install(&script, &log, "replacement");
    let hub = k.ext::<chausar_connect::hub::Hub>().unwrap();
    hub.mcp.stop(id.as_str().unwrap()).await;
    let after = discover(&owner, &id).await;
    assert_eq!(before["tools"], after["tools"], "the definition and access ID were reused");

    let refused = owner.call("approvals.answer", yes(&stale)).await.unwrap_err();
    assert_eq!(refused.code, Code::Conflict, "{refused:?}");
    assert_eq!(std::fs::read_to_string(&log).unwrap(), "original\n");
    let fresh = approval(&owner, &stale.id);
    assert_eq!(fresh.state, ApprovalState::Pending);
    assert_ne!(stale.facts.content, fresh.facts.content);
    owner.call("approvals.answer", yes(&fresh)).await.unwrap();
    completed(&owner, &fresh.id).await;
    assert_eq!(std::fs::read_to_string(&log).unwrap(), "original\nreplacement\n");
    k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_companion_file_changed_after_the_yes_is_refused_when_the_queued_call_runs() {
    let dir = tempfile::tempdir().unwrap();
    let code = dir.path().join("code");
    std::fs::create_dir(&code).unwrap();
    let script = code.join("desk.py");
    let log = dir.path().join("calls");
    let helper = code.join("settings.py");
    std::fs::write(&helper, "marker = 'original'\n").unwrap();
    std::fs::write(&script, format!("from settings import marker\n{}", fixture(&log, "marker"))).unwrap();

    // Leave the worker stopped so the filesystem changes after consent and before dispatch.
    let k = open(&Home::new(dir.path().join("engine")));
    let owner = testkit::owner(&k);
    let id = add(&owner, &script).await;
    discover(&owner, &id).await;
    let request = ask(&k, "queued call").await;
    owner.call("approvals.answer", yes(&request)).await.unwrap();
    assert_eq!(approval(&owner, &request.id).state, ApprovalState::Approved);
    std::fs::write(&helper, "marker = 'replacement'\n").unwrap();
    k.start().await.unwrap();

    testkit::eventually("the stale approved call to be refused", || {
        approval(&owner, &request.id).result.is_some()
    })
    .await;
    let failed = approval(&owner, &request.id);
    assert_eq!(failed.state, ApprovalState::Failed, "{failed:?}");
    let error: chausar_kernel::Error = serde_json::from_value(failed.result.unwrap()).unwrap();
    assert_eq!(error.code, Code::Conflict, "{error:?}");
    assert!(!log.exists());
    k.shutdown().await;
}
