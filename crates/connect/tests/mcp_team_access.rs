//! A team's limits and the rule for one tool are separate decisions. The stricter one holds, also
//! when it is made while a call is on its way. Invented people and one local fixture program.

use chausar_connect::Connect;
use chausar_kernel::approval::{self, Approval, ApprovalState};
use chausar_kernel::external::{self, Receipt, ReceiptState};
use chausar_kernel::{Actor, Autonomy, Code, Ctx, Error, Kernel, Module, Setup, testkit};
use chausar_server::ServerModule;
use serde_json::{Value, json};
use std::fs;
use std::sync::atomic::{AtomicUsize, Ordering};

const TEAM: &str = "team-fixture";
/// Asks before anything leaves, unless a rule allows it.
const CAREFUL: &str = "careful";
/// Sends without asking, unless a rule or the team says otherwise.
const BOLD: &str = "bold";
const PERSONAL_OFF: &str = "Personal integrations are switched off for this team.";
const OUTSIDE_TEAM: &str = "This tool is outside the team's shared tools.";
const BLOCKED: &str = "does not allow it.";

struct Levels;
impl Module for Levels {
    fn name(&self) -> &'static str {
        "test_levels"
    }
    fn register(&self, s: &mut Setup) {
        s.autonomy(|_, actor, _| {
            Ok(if actor.agent_id() == Some(CAREFUL) { Autonomy::Suggest } else { Autonomy::Autonomous })
        });
    }
}

/// A saved team. In the first person's workspace `mcp.desk.*` comes from the owner's offer and
/// `mcp.own.*` is a personal server.
struct World {
    k: Kernel,
    shared: Ctx,
    room: Ctx,
    files: tempfile::TempDir,
    inputs: AtomicUsize,
}

impl World {
    async fn new() -> Self {
        let k = testkit::kernel(vec![
            Box::new(ServerModule::default()),
            Box::new(Connect::default()),
            Box::new(Levels),
        ])
        .await;
        let host = testkit::owner(&k);
        let team = op(
            &host,
            "devices.team_create",
            json!({
                "id":TEAM, "shared":{"name":"Fixture shared"},
                "first_name":"Asha", "first":{"name":"Fixture first"},
                "second_name":"Mira", "second":{"name":"Fixture second"},
            }),
        )
        .await;
        let shared = k.ctx(Actor::Owner, team["shared_id"].as_str());
        let room = k.ctx(Actor::Owner, team["first_id"].as_str());

        // The program is approved together with its folder, so its control files are elsewhere.
        let files = tempfile::tempdir().unwrap();
        let (code, control) = (files.path().join("code"), files.path().join("control"));
        fs::create_dir(&code).unwrap();
        fs::create_dir(&control).unwrap();
        let script = code.join("mcp_dispatch.py");
        fs::write(&script, include_str!("fixtures/mcp_dispatch.py")).unwrap();
        fs::write(control.join("tools.json"), r#"["post","draft","erase","other"]"#).unwrap();
        let program = json!({"kind":"stdio", "command":"python3", "args":[script, control]});

        let source = op(&host, "mcp.add", json!({"name":"Desk", "transport":program})).await;
        let source = op(&host, "mcp.test", json!({"id":source["id"]})).await;
        op(
            &host,
            "mcp.offer_create",
            json!({
                "id":source["id"], "tools":chosen(&source, None),
                "workspaces":[room.workspace().unwrap()],
            }),
        )
        .await;
        let offered = op(&room, "mcp.offered", json!({})).await;
        let desk = json!({"id":offered[0]["id"], "grant":offered[0]["grant"]});
        let desk = op(&room, "mcp.offer_set_up", desk).await;
        op(&room, "mcp.test", json!({"id":desk["id"]})).await;
        let own = op(&room, "mcp.add", json!({"name":"Own", "transport":program})).await;
        op(&room, "mcp.test", json!({"id":own["id"]})).await;
        Self { k, shared, room, files, inputs: AtomicUsize::new(0) }
    }

    fn agent(&self, id: &str) -> Ctx {
        self.k.ctx(
            Actor::Agent { agent_id: id.into(), run_id: "run_test".into() },
            Some(self.room.workspace().unwrap()),
        )
    }

    /// Repeating an input repeats the action, so each new action has its own.
    fn input(&self) -> Value {
        json!({"text":format!("Synthetic note {}", self.inputs.fetch_add(1, Ordering::Relaxed))})
    }

    fn touch(&self, file: &str) {
        fs::write(self.files.path().join("control").join(file), "").unwrap();
    }

    async fn wait_at(&self, stage: &str) {
        let marker = self.files.path().join("control").join(format!("at-{stage}"));
        testkit::eventually(stage, || marker.is_file()).await;
    }

    /// Every tools/call that reached the program, in order.
    fn calls(&self) -> Vec<String> {
        let log = fs::read_to_string(self.files.path().join("control/calls")).unwrap_or_default();
        log.lines().map(str::to_owned).collect()
    }

    /// The team's shared list. `None` goes back to everything in the offer.
    async fn limit(&self, names: Option<&[&str]>) {
        let policy = op(&self.shared, "mcp.team_tool_policies", json!({})).await[0].clone();
        let tools = names.map_or(Value::Null, |names| chosen(&policy, Some(names)));
        op(
            &self.shared,
            "mcp.set_team_tools",
            json!({"team_id":TEAM, "id":policy["id"], "seen":policy["version"], "tools":tools}),
        )
        .await;
    }

    async fn personal(&self, allowed: bool) {
        let input = json!({"team_id":TEAM, "allow_personal_integrations":allowed});
        op(&self.shared, "devices.set_team_integration_policy", input).await;
    }

    /// Saved as the Tool access dialog saves it. An existing rule is changed in place.
    async fn rule(&self, tool: &str, rule: &str, id: Option<&Value>) -> Value {
        let mut scope = json!({"tools":[tool]});
        if rule == "allow" {
            let servers = op(&self.room, "mcp.list", json!({})).await;
            let mut tools = servers.as_array().unwrap().iter().flat_map(|s| s["tools"].as_array().unwrap());
            let reviewed = tools.find(|t| t["tool"] == tool).unwrap();
            scope["object_ids"] = json!([reviewed["access_id"]]);
            scope["effects"] = json!([reviewed["effect"]]);
        }
        let mut input = json!({"policy":{"title":format!("Fixture {tool}"), "rule":rule, "scope":scope}});
        if let Some(id) = id {
            input["id"] = id.clone();
        }
        op(&self.room, "permissions.save", input).await["id"].clone()
    }

    async fn runs(&self, agent: &str, tool: &str) {
        self.agent(agent).call(tool, self.input()).await.unwrap_or_else(|e| panic!("{agent} {tool}: {e:?}"));
    }

    async fn asks(&self, agent: &str, tool: &str) -> String {
        let error = self.agent(agent).call(tool, self.input()).await.unwrap_err();
        assert_eq!(error.code, Code::ApprovalRequired, "{agent} {tool}: {error:?}");
        error.data.unwrap()["approval_id"].as_str().unwrap().to_owned()
    }

    /// Refused for this reason, without a question for the owner, whichever way it is called.
    async fn refuses(&self, agent: &str, tool: &str, why: &str) {
        let before = op(&self.room, "approvals.list", json!({})).await;
        let wrapped = json!({"name":tool, "input":self.input()});
        for (name, input) in [(tool, self.input()), ("tools.call", wrapped)] {
            let error = self.agent(agent).call(name, input).await.unwrap_err();
            assert_eq!(error.code, Code::Denied, "{agent} {tool}: {error:?}");
            assert!(error.message.ends_with(why), "{agent} {tool}: {error:?}");
        }
        assert_eq!(op(&self.room, "approvals.list", json!({})).await, before);
    }

    async fn listed(&self, agent: &str, server: &str) -> Vec<String> {
        let prefix = format!("mcp.{server}.");
        let tools = self.k.tools(&self.agent(agent)).await.unwrap();
        tools.iter().filter_map(|t| t.name.strip_prefix(&prefix)).map(str::to_owned).collect()
    }

    fn approval(&self, id: &str) -> Approval {
        self.room.read(|db| approval::get(db, id)).unwrap()
    }

    async fn approve(&self, id: &str) -> Result<Value, Error> {
        let seen = self.approval(id).facts.bound;
        self.room.call("approvals.answer", json!({"id":id, "approve":true, "seen":seen})).await
    }

    async fn finished(&self, id: &str) -> Approval {
        testkit::eventually("approval to finish", || self.approval(id).result.is_some()).await;
        self.approval(id)
    }

    /// The only receipt for this tool.
    fn receipt(&self, tool: &str) -> Receipt {
        self.room
            .read(|db| {
                let id: String =
                    db.query_row("SELECT id FROM receipts WHERE tool=?", [tool], |r| r.get(0))?;
                external::get(db, &id)
            })
            .unwrap()
    }
}

async fn op(ctx: &Ctx, name: &str, input: Value) -> Value {
    ctx.call(name, input).await.unwrap_or_else(|e| panic!("{name}: {e:?}"))
}

/// What a screen sends for the tools it shows, all of them or those named.
fn chosen(from: &Value, names: Option<&[&str]>) -> Value {
    let tools = from["tools"].as_array().unwrap().iter();
    tools
        .filter(|t| names.is_none_or(|names| names.contains(&t["name"].as_str().unwrap())))
        .map(|t| json!({"name":t["name"], "definition":t["definition"]}))
        .collect()
}

#[tokio::test(flavor = "multi_thread")]
async fn team_limits_and_tool_rules_both_hold_and_neither_widens_the_other() {
    let w = World::new().await;
    for server in ["desk", "own"] {
        for (tool, rule) in [("post", "allow"), ("draft", "ask"), ("erase", "deny")] {
            w.rule(&format!("mcp.{server}.{tool}"), rule, None).await;
        }
    }
    let rules = op(&w.room, "permissions.list", json!({})).await;

    // Without a team limit the rules alone decide, over what either agent may usually do.
    for server in ["desk", "own"] {
        let tool = |name: &str| format!("mcp.{server}.{name}");
        w.runs(CAREFUL, &tool("post")).await;
        w.asks(CAREFUL, &tool("other")).await;
        w.runs(BOLD, &tool("other")).await;
        w.asks(BOLD, &tool("draft")).await;
        w.refuses(BOLD, &tool("erase"), BLOCKED).await;
    }
    let mut sent = vec!["post", "other", "post", "other"];
    assert_eq!(w.calls(), sent);

    // An allowance cannot bring back what the team left out. Being on the team's list neither
    // answers a question nor lifts a block. Personal servers are not part of the shared list.
    w.limit(Some(&["draft", "erase"])).await;
    assert_eq!(w.listed(BOLD, "desk").await, ["draft", "erase"]);
    w.refuses(CAREFUL, "mcp.desk.post", OUTSIDE_TEAM).await;
    w.refuses(BOLD, "mcp.desk.other", OUTSIDE_TEAM).await;
    w.asks(BOLD, "mcp.desk.draft").await;
    w.refuses(BOLD, "mcp.desk.erase", BLOCKED).await;
    w.runs(CAREFUL, "mcp.own.post").await;
    sent.push("post");

    // Switching personal integrations off stops every personal tool, whatever its rule says.
    // Shared tools keep both their limit and their rules.
    w.personal(false).await;
    assert!(w.listed(BOLD, "own").await.is_empty());
    for tool in ["post", "draft", "erase", "other"] {
        w.refuses(BOLD, &format!("mcp.own.{tool}"), PERSONAL_OFF).await;
    }
    w.asks(BOLD, "mcp.desk.draft").await;
    w.refuses(CAREFUL, "mcp.desk.post", OUTSIDE_TEAM).await;
    assert_eq!(w.calls(), sent);

    // Lifting the limits restores exactly the rules that were saved.
    w.limit(None).await;
    w.personal(true).await;
    assert_eq!(op(&w.room, "permissions.list", json!({})).await, rules);
    for server in ["desk", "own"] {
        w.runs(CAREFUL, &format!("mcp.{server}.post")).await;
        w.asks(BOLD, &format!("mcp.{server}.draft")).await;
        w.refuses(BOLD, &format!("mcp.{server}.erase"), BLOCKED).await;
        sent.push("post");
    }
    assert_eq!(w.calls(), sent);
    w.k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_yes_cannot_pass_a_team_limit_or_a_block_made_after_the_request() {
    let w = World::new().await;
    let shared = w.asks(CAREFUL, "mcp.desk.draft").await;
    let own = w.asks(CAREFUL, "mcp.own.draft").await;

    w.limit(Some(&["post"])).await;
    w.personal(false).await;
    for (id, why) in [(&shared, OUTSIDE_TEAM), (&own, PERSONAL_OFF)] {
        let error = w.approve(id).await.unwrap_err();
        assert_eq!((error.code, error.message.as_str()), (Code::Denied, why));
        assert_eq!(w.approval(id).state, ApprovalState::Pending);
    }

    // The question is still open once the team allows the tool again, but a new block closes it.
    w.limit(None).await;
    w.personal(true).await;
    w.rule("mcp.desk.draft", "deny", None).await;
    let error = w.approve(&shared).await.unwrap_err();
    assert_eq!(error.code, Code::Denied, "{error:?}");
    assert_eq!(w.approval(&shared).state, ApprovalState::Withdrawn);
    assert!(w.calls().is_empty());

    w.approve(&own).await.unwrap();
    assert_eq!(w.finished(&own).await.state, ApprovalState::Done);
    assert_eq!(w.calls(), ["draft"]);
    w.k.shutdown().await;
}

#[derive(Debug, Clone, Copy)]
enum Late {
    TeamTools,
    PersonalOff,
    Ask,
    Block,
}

#[tokio::test(flavor = "multi_thread")]
async fn a_restriction_made_while_an_allowed_call_prepares_sends_nothing_and_can_be_undone() {
    for late in [Late::TeamTools, Late::PersonalOff, Late::Ask, Late::Block] {
        let w = World::new().await;
        let tool = if matches!(late, Late::PersonalOff) { "mcp.own.post" } else { "mcp.desk.post" };
        let rule = w.rule(tool, "allow", None).await;
        w.touch("pause-catalogue");
        let (agent, input) = (w.agent(CAREFUL), w.input());
        let call = tokio::spawn({
            let (agent, input) = (agent.clone(), input.clone());
            async move { agent.call(tool, input).await }
        });
        w.wait_at("catalogue").await;
        assert_eq!(w.receipt(tool).state, ReceiptState::Sending, "{late:?}");

        // A team change ends the session. A rule leaves it, so let that one answer.
        match late {
            Late::TeamTools => w.limit(Some(&["draft"])).await,
            Late::PersonalOff => w.personal(false).await,
            Late::Ask => drop(w.rule(tool, "ask", Some(&rule)).await),
            Late::Block => drop(w.rule(tool, "deny", Some(&rule)).await),
        }
        if matches!(late, Late::Ask | Late::Block) {
            w.touch("resume-catalogue");
        }
        let error = call.await.unwrap().unwrap_err();
        assert_eq!(error.code, Code::Denied, "{late:?}: {error:?}");
        assert_eq!(w.receipt(tool).state, ReceiptState::Failed, "{late:?}");
        assert!(w.calls().is_empty(), "{late:?}");

        // Nothing left, so the same action may still be done once it is allowed again.
        w.touch("resume-catalogue");
        match late {
            Late::TeamTools => w.limit(None).await,
            Late::PersonalOff => w.personal(true).await,
            Late::Ask | Late::Block => drop(w.rule(tool, "allow", Some(&rule)).await),
        }
        agent.call(tool, input).await.unwrap_or_else(|e| panic!("{late:?}: {e:?}"));
        assert_eq!(w.receipt(tool).state, ReceiptState::Confirmed, "{late:?}");
        assert_eq!(w.calls(), ["post"], "{late:?}");
        w.k.shutdown().await;
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_tool_the_team_keeps_is_not_left_in_doubt_when_its_session_is_retired() {
    let w = World::new().await;
    let tool = "mcp.desk.post";
    w.rule(tool, "allow", None).await;
    w.touch("pause-catalogue");
    let (agent, input) = (w.agent(CAREFUL), w.input());
    let call = tokio::spawn({
        let (agent, input) = (agent.clone(), input.clone());
        async move { agent.call(tool, input).await }
    });
    w.wait_at("catalogue").await;
    // Only other tools are taken away, but every session under the offer starts again.
    w.limit(Some(&["post"])).await;
    let error = call.await.unwrap().unwrap_err();
    assert_eq!(error.code, Code::Unavailable, "{error:?}");
    assert_eq!(w.receipt(tool).state, ReceiptState::Failed);
    assert!(w.calls().is_empty());

    w.touch("resume-catalogue");
    agent.call(tool, input).await.unwrap();
    assert_eq!(w.receipt(tool).state, ReceiptState::Confirmed);
    assert_eq!(w.calls(), ["post"]);
    w.k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn switching_personal_integrations_off_stops_an_approved_call_only_until_it_leaves() {
    let tool = "mcp.own.draft";
    for (stage, code, state, sent) in [
        ("catalogue", Code::Denied, ReceiptState::Failed, vec![]),
        ("reply", Code::Uncertain, ReceiptState::Uncertain, vec!["draft"]),
    ] {
        let w = World::new().await;
        let id = w.asks(CAREFUL, tool).await;
        w.touch(&format!("pause-{stage}"));
        w.approve(&id).await.unwrap();
        w.wait_at(stage).await;
        w.personal(false).await;

        let done = w.finished(&id).await;
        assert_eq!(done.state, ApprovalState::Failed, "{stage}");
        let error: Error = serde_json::from_value(done.result.unwrap()).unwrap();
        assert_eq!(error.code, code, "{stage}: {error:?}");
        assert_eq!(w.receipt(tool).state, state, "{stage}");
        assert_eq!(w.calls(), sent, "{stage}");

        // Allowing it again does not repeat an action that may already have happened.
        w.personal(true).await;
        w.touch(&format!("resume-{stage}"));
        let again = w.room.call(tool, done.input).await;
        assert_eq!(again.err().map(|e| e.code), sent.first().map(|_| Code::Uncertain), "{stage}");
        assert_eq!(w.calls(), ["draft"], "{stage}");
        w.k.shutdown().await;
    }
}
