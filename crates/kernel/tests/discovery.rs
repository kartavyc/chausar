use chausar_kernel::{Actor, Code, Ctx, DONE, Empty, Error, Module, Op, Result, Setup, base, testkit};
use serde_json::{Value, json};

const PROJECT: &str = "discovery.project";
const ALWAYS: &str = "discovery.always";
const CLIENT: &str = "discovery.client";

fn grant_key(workspace: &str) -> String {
    format!("discovery.project.{workspace}")
}

fn granted(ctx: &Ctx) -> Result<bool> {
    let key = grant_key(ctx.workspace()?);
    ctx.read(|db| Ok(base::setting(db, &key)?.and_then(|value| value.as_bool()) == Some(true)))
}

struct Project;
impl Module for Project {
    fn name(&self) -> &'static str {
        "discovery"
    }

    fn register(&self, setup: &mut Setup) {
        setup.ops.add(
            Op::read(PROJECT, "Read a project")
                .discover_when(|ctx| {
                    matches!(ctx.actor, Actor::Agent { .. }) && granted(ctx).unwrap_or(false)
                })
                .shows_or(|_, _| async {
                    Err(Error::new(Code::NotAllowedNow, "This project cannot be put in an approval."))
                }),
            |ctx: Ctx, _: Value| async move {
                if !granted(&ctx)? {
                    return Err(Error::new(Code::Denied, "This workspace has no project grant."));
                }
                Ok(DONE)
            },
        );
        setup.ops.add(Op::read(ALWAYS, "Read a note"), |_: Ctx, _: Empty| async { Ok::<_, Error>(DONE) });
        setup.ops.add(
            Op::read(CLIENT, "Read client state").ui_only().discover_when(|_| true),
            |_: Ctx, _: Empty| async { Ok::<_, Error>(DONE) },
        );
    }
}

#[tokio::test]
async fn ask_on_the_wrapper_respects_the_inner_preview() {
    let k = testkit::kernel(vec![Box::new(Project)]).await;
    let owner = testkit::owner(&k);
    let agent = testkit::agent(&k, "agt_project");
    set_grant(&owner, true).await;
    owner
        .call(
            "permissions.save",
            json!({"policy": {"title": "Ask about wrappers", "rule": "ask", "scope": {"tools": ["tools.call"]}}}),
        )
        .await
        .unwrap();

    let wrapped = json!({"name": PROJECT, "input": {"path": "private-project/notes.txt"}});
    let error = agent.call("tools.call", wrapped.clone()).await.unwrap_err();
    assert_eq!(error.code, Code::NotAllowedNow);
    assert_eq!(error.message, "This project cannot be put in an approval.");
    assert!(error.data.is_none());
    assert!(agent.call(PROJECT, wrapped["input"].clone()).await.is_ok());
    let nested = json!({"name": "tools.call", "input": wrapped.clone()});
    assert_eq!(agent.call("tools.call", nested).await.unwrap_err().code, Code::InvalidInput);
    assert_eq!(owner.call("approvals.list", json!({})).await.unwrap(), json!([]));

    let ordinary = json!({"name": ALWAYS, "input": {}});
    let error = agent.call("tools.call", ordinary.clone()).await.unwrap_err();
    assert_eq!(error.code, Code::ApprovalRequired);
    let id = error.data.as_ref().unwrap()["approval_id"].as_str().unwrap();
    let approval = owner.call("approvals.get", json!({"id": id})).await.unwrap();
    assert_eq!(approval["input"], ordinary);

    owner
        .call(
            "permissions.save",
            json!({"policy": {"title": "Deny wrappers", "rule": "deny", "scope": {"tools": ["tools.call"]}}}),
        )
        .await
        .unwrap();
    assert_eq!(agent.call("tools.call", wrapped).await.unwrap_err().code, Code::Denied);
}

async fn set_grant(owner: &Ctx, allowed: bool) {
    let key = grant_key(owner.workspace().unwrap());
    owner.call("settings.set", json!({"key": key, "value": allowed})).await.unwrap();
}

async fn search(ctx: &Ctx) -> Vec<String> {
    let hits = ctx.call("tools.search", json!({"query": "discovery"})).await.unwrap();
    hits.as_array().unwrap().iter().map(|hit| hit["name"].as_str().unwrap().to_string()).collect()
}

#[tokio::test]
async fn discovery_uses_current_caller_and_workspace() {
    let k = testkit::kernel(vec![Box::new(Project)]).await;
    let agent = testkit::agent(&k, "agt_project");
    let owner = testkit::owner(&k);
    let other = owner.call("workspaces.create", json!({"name": "Other", "kind": "business"})).await.unwrap();
    let elsewhere = k.ctx(agent.actor.clone(), other["id"].as_str());

    assert_eq!(search(&agent).await, [ALWAYS]);
    assert_eq!(agent.tool(PROJECT).await.unwrap_err().code, Code::NotFound);
    set_grant(&owner, true).await;

    let fresh_agent = k.ctx(agent.actor.clone(), Some(agent.workspace().unwrap()));
    assert!(k.tools(&fresh_agent).await.unwrap().iter().any(|tool| tool.name == PROJECT));
    assert!(!fresh_agent.asked_for_workspace());
    assert_eq!(search(&agent).await, [ALWAYS, PROJECT]);
    assert_eq!(search(&elsewhere).await, [ALWAYS]);
    assert_eq!(search(&owner).await, [ALWAYS]);
    assert_eq!(agent.tool(PROJECT).await.unwrap().name, PROJECT);
    assert_eq!(elsewhere.tool(PROJECT).await.unwrap_err().code, Code::NotFound);

    set_grant(&owner, false).await;
    assert_eq!(search(&agent).await, [ALWAYS]);
    assert_eq!(agent.tool(PROJECT).await.unwrap_err().code, Code::NotFound);
}

#[tokio::test]
async fn direct_calls_follow_the_handler_even_when_hidden() {
    let k = testkit::kernel(vec![Box::new(Project)]).await;
    let owner = testkit::owner(&k);
    let agent = testkit::agent(&k, "agt_project");

    set_grant(&owner, true).await;
    assert_eq!(owner.tool(PROJECT).await.unwrap_err().code, Code::NotFound);
    assert_eq!(owner.call(PROJECT, json!({})).await.unwrap(), json!({"ok": true}));
    assert!(agent.call(PROJECT, json!({})).await.is_ok());

    set_grant(&owner, false).await;
    for (name, input) in [(PROJECT, json!({})), ("tools.call", json!({"name": PROJECT, "input": {}}))] {
        let error = agent.call(name, input).await.unwrap_err();
        assert_eq!(error.code, Code::Denied);
        assert_eq!(error.message, "This workspace has no project grant.");
    }
}
