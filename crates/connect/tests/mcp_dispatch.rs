//! Permission changes while a synthetic child prepares or responds to an MCP call.

use chausar_connect::{Connect, hub::Hub};
use chausar_kernel::approval::{self, Approval, ApprovalState, TOOL_REVOKED_WHILE_RUNNING};
use chausar_kernel::external::{self, Receipt, ReceiptState};
use chausar_kernel::rusqlite::params;
use chausar_kernel::{Code, Ctx, Error, Kernel, testkit};
use serde_json::{Value, json};
use std::fs;

const TOOL: &str = "mcp.desk.record_note";

struct Fixture {
    k: Kernel,
    owner: Ctx,
    agent: Ctx,
    files: tempfile::TempDir,
    server: Value,
}

impl Fixture {
    async fn new() -> Self {
        let k = testkit::kernel(vec![Box::new(chausar_agents::Agents), Box::new(Connect::default())]).await;
        let owner = testkit::owner(&k);
        let profile = owner
            .call(
                "agents.create",
                json!({"name":"Fixture agent", "autonomy":"suggest", "plan_first":false, "tools":[TOOL]}),
            )
            .await
            .unwrap();
        let agent = testkit::agent(&k, profile["id"].as_str().unwrap());
        let files = tempfile::tempdir().unwrap();
        let code = files.path().join("code");
        let control = files.path().join("control");
        fs::create_dir(&code).unwrap();
        fs::create_dir(&control).unwrap();
        let script = code.join("mcp_dispatch.py");
        fs::write(&script, include_str!("fixtures/mcp_dispatch.py")).unwrap();
        let added = owner
            .call(
                "mcp.add",
                json!({"name":"desk", "transport":{"kind":"stdio", "command":"python3", "args":[script, control]}}),
            )
            .await
            .unwrap();
        let server = owner.call("mcp.test", json!({"id": added["id"]})).await.unwrap();
        Self { k, owner, agent, files, server }
    }

    fn touch(&self, file: &str) {
        fs::write(self.files.path().join("control").join(file), "").unwrap();
    }

    async fn wait_at(&self, stage: &str) {
        let marker = self.files.path().join("control").join(format!("at-{stage}"));
        testkit::eventually(stage, || marker.is_file()).await;
        assert_eq!(self.receipt().state, ReceiptState::Sending);
    }

    async fn pause_catalogue(&self) {
        self.touch("pause-catalogue");
        self.k.ext::<Hub>().unwrap().mcp.stop(self.server["id"].as_str().unwrap()).await;
    }

    fn receipt(&self) -> Receipt {
        self.owner
            .read(|db| {
                let id: String =
                    db.query_row("SELECT id FROM receipts WHERE tool=?", [TOOL], |r| r.get(0))?;
                external::get(db, &id)
            })
            .unwrap()
    }

    fn calls(&self) -> String {
        let path = self.files.path().join("control/calls");
        if path.is_file() { fs::read_to_string(path).unwrap() } else { String::new() }
    }

    fn approval(&self, id: &str) -> Approval {
        self.owner.read(|db| approval::get(db, id)).unwrap()
    }

    async fn ask(&self) -> Approval {
        let error = self.agent.call(TOOL, input()).await.unwrap_err();
        assert_eq!(error.code, Code::ApprovalRequired);
        self.approval(error.data.unwrap()["approval_id"].as_str().unwrap())
    }

    async fn approve(&self, request: &Approval) {
        self.owner
            .call("approvals.answer", json!({"id":request.id, "approve":true, "seen":request.facts.bound}))
            .await
            .unwrap();
    }

    async fn revoke_tool(&self, request: &Approval) {
        self.owner
            .call("agents.update", json!({"id":self.agent.actor.agent_id(), "tools":["tools.search"]}))
            .await
            .unwrap();
        let revoked: bool = self
            .owner
            .read(|db| {
                Ok(db.query_row(
                    "SELECT EXISTS(SELECT 1 FROM events WHERE topic='approvals' AND entity_id=? AND kind=?)",
                    params![request.id, TOOL_REVOKED_WHILE_RUNNING],
                    |row| row.get(0),
                )?)
            })
            .unwrap();
        assert!(revoked);
    }

    async fn approval_error(&self, id: &str) -> Error {
        testkit::eventually("approval to finish", || self.approval(id).result.is_some()).await;
        let approval = self.approval(id);
        assert_eq!(approval.state, ApprovalState::Failed, "{approval:?}");
        serde_json::from_value(approval.result.unwrap()).unwrap()
    }
}

fn input() -> Value {
    json!({"text":"Synthetic note"})
}

#[tokio::test(flavor = "multi_thread")]
async fn removing_a_standing_permission_during_catalogue_setup_sends_no_tool_call() {
    let f = Fixture::new().await;
    let policy = f
        .owner
        .call(
            "permissions.save",
            json!({"policy":{
                "title":"Fixture grant", "rule":"allow", "scope":{
                    "tools":[TOOL], "object_ids":[f.server["tools"][0]["access_id"]],
                }, "limits":{"count_per_day":1},
            }}),
        )
        .await
        .unwrap();
    f.pause_catalogue().await;
    let agent = f.agent.clone();
    let call = tokio::spawn(async move { agent.call(TOOL, input()).await });
    f.wait_at("catalogue").await;
    f.owner.call("permissions.remove", json!({"id":policy["id"]})).await.unwrap();
    f.touch("resume-catalogue");

    let error = call.await.unwrap().unwrap_err();
    assert_eq!(error.code, Code::Denied, "{error:?}");
    assert_eq!(f.receipt().state, ReceiptState::Failed);
    assert!(f.calls().is_empty());
    f.k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn revoking_an_approved_tool_during_catalogue_setup_sends_no_tool_call() {
    let f = Fixture::new().await;
    let request = f.ask().await;
    f.pause_catalogue().await;
    f.approve(&request).await;
    f.wait_at("catalogue").await;
    f.revoke_tool(&request).await;
    f.touch("resume-catalogue");

    let error = f.approval_error(&request.id).await;
    assert_eq!(error.code, Code::Denied, "{error:?}");
    assert_eq!(f.receipt().state, ReceiptState::Failed);
    assert!(f.calls().is_empty());
    f.k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn revoking_an_approved_tool_after_handoff_keeps_a_lost_reply_uncertain() {
    let f = Fixture::new().await;
    let request = f.ask().await;
    f.touch("pause-reply");
    f.approve(&request).await;
    f.wait_at("reply").await;
    f.revoke_tool(&request).await;
    f.touch("resume-reply");

    let error = f.approval_error(&request.id).await;
    assert_eq!(error.code, Code::Uncertain, "{error:?}");
    assert_eq!(f.receipt().state, ReceiptState::Uncertain);
    assert_eq!(f.owner.call(TOOL, input()).await.unwrap_err().code, Code::Uncertain);
    assert_eq!(f.calls(), "record_note\n");
    f.k.shutdown().await;
}
