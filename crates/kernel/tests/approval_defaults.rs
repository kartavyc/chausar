//! Defaults can add questions, never grants. All actions here are synthetic kernel calls.

use chausar_kernel::policy::{self, Question, Rule};
use chausar_kernel::testkit::{self, first_workspace, owner};
use chausar_kernel::{Actor, Autonomy, Code, Ctx, Effect, Empty, Error, Facts, Module, Op, Role, Setup};
use serde_json::{Value, json};

const GET: &str = "permissions.approval_defaults";
const SET: &str = "permissions.set_approval_defaults";

struct Fixture;
#[async_trait::async_trait]
impl Module for Fixture {
    fn name(&self) -> &'static str {
        "fixture"
    }

    fn register(&self, s: &mut Setup) {
        s.autonomy(|_, actor, _| {
            Ok(match actor.agent_id() {
                Some("suggest") => Autonomy::Suggest,
                Some("prepare") => Autonomy::Prepare,
                Some("limited") => Autonomy::WithinLimits,
                _ => Autonomy::Autonomous,
            })
        });
        for op in [
            Op::write("demo.edit", "Edit"),
            Op::write("demo.review", "Review").owners_yes("Needs review.").fixed_approval(),
        ] {
            s.ops.add(op, |_: Ctx, _: Empty| async move { Ok::<_, Error>(true) });
        }
    }
}

fn request(seen: &Value, action: &str, mode: Option<&str>) -> Value {
    let mut input = json!({
        "workspace_id":seen["workspace_id"], "revision":seen["revision"], "action":action
    });
    if let Some(mode) = mode {
        input["mode"] = json!(mode);
    }
    input
}

async fn change(c: &Ctx, action: &str, mode: Option<&str>) -> Value {
    let seen = c.call(GET, json!({})).await.unwrap();
    c.call(SET, request(&seen, action, mode)).await.unwrap()
}

async fn another(c: &Ctx) -> Ctx {
    let row = c.call("workspaces.create", json!({"name":"Studio","kind":"business"})).await.unwrap();
    c.k.ctx(Actor::Owner, row["id"].as_str())
}

fn recheck(c: &Ctx, autonomy: Autonomy, effect: Effect) -> Rule {
    let q = Question {
        workspace_id: c.workspace().unwrap(),
        agent_id: Some("demo"),
        workflow_id: None,
        authors: &[],
        tool: "demo.work",
        usual: effect,
        effect,
        facts: &Facts::default(),
        autonomy,
        timezone: "Asia/Kolkata",
    };
    c.read(|db| policy::recheck(db, c.k.now(), &q)).unwrap().rule
}

#[tokio::test]
async fn customize_copies_once_and_rejoin_tracks_the_live_default_without_replacing_local_rules() {
    let k = testkit::kernel(vec![Box::new(Fixture)]).await;
    let a = owner(&k);
    let b = another(&a).await;
    let agent = testkit::agent(&k, "auto");
    assert_eq!(a.call(GET, json!({})).await.unwrap()["effective"], "standard");
    assert!(agent.call("demo.edit", json!({})).await.is_ok());

    change(&a, "set_default", Some("ask_external")).await;
    assert_eq!(b.call(GET, json!({})).await.unwrap()["effective"], "ask_external");
    let snapshot = change(&a, "customize", None).await;
    assert_eq!(snapshot["customized"], true);
    assert_eq!(snapshot["effective"], "ask_external");
    change(&b, "set_default", Some("ask_changes")).await;
    assert_eq!(another(&b).await.call(GET, json!({})).await.unwrap()["effective"], "ask_changes");
    assert!(agent.call("demo.edit", json!({})).await.is_ok());
    assert_eq!(recheck(&a, Autonomy::Autonomous, Effect::Send), Rule::Ask);
    assert_eq!(recheck(&b, Autonomy::Autonomous, Effect::Write), Rule::Ask);

    let local = change(&a, "set_workspace", Some("standard")).await;
    assert_eq!(change(&a, "customize", None).await, local);
    assert_eq!(recheck(&a, Autonomy::Autonomous, Effect::Send), Rule::Allow);
    assert_eq!(recheck(&b, Autonomy::Autonomous, Effect::Send), Rule::Ask);
    a.call(
        "permissions.save",
        json!({"policy":{
            "title":"Local block","rule":"deny","scope":{"tools":["demo.work"]}
        }}),
    )
    .await
    .unwrap();
    let rules = a.call("permissions.list", json!({})).await.unwrap();
    let joined = change(&a, "rejoin", None).await;
    assert_eq!(joined["customized"], false);
    assert_eq!(joined["effective"], "ask_changes");
    assert_eq!(agent.call("demo.edit", json!({})).await.unwrap_err().code, Code::ApprovalRequired);
    change(&b, "set_default", Some("standard")).await;
    assert_eq!(a.call(GET, json!({})).await.unwrap()["effective"], "standard");
    assert_eq!(recheck(&a, Autonomy::Autonomous, Effect::Send), Rule::Deny);
    assert_eq!(a.call("permissions.list", json!({})).await.unwrap(), rules);
    assert_eq!(b.call("permissions.list", json!({})).await.unwrap(), json!([]));
    k.shutdown().await;
}

#[tokio::test]
async fn defaults_can_only_tighten_autonomy_and_never_bypass_a_fixed_approval() {
    use Effect::*;
    let k = testkit::kernel(vec![Box::new(Fixture)]).await;
    let c = owner(&k);
    c.call(
        "permissions.save",
        json!({"policy":{
            "title":"Local grants","rule":"allow","scope":{"tools":["demo.edit","demo.review"]}
        }}),
    )
    .await
    .unwrap();
    for mode in ["standard", "ask_external", "ask_changes"] {
        change(&c, "set_default", Some(mode)).await;
        for level in [Autonomy::Suggest, Autonomy::Prepare, Autonomy::WithinLimits, Autonomy::Autonomous] {
            for effect in [Read, Fetch, Write, Act, Delete, Send, Publish, Spend, Admin] {
                let extra = (mode == "ask_changes" && effect > Fetch)
                    || (mode == "ask_external" && matches!(effect, Send | Publish));
                let expected = if extra { Rule::Ask } else { policy::by_level(level, effect) };
                assert_eq!(recheck(&c, level, effect), expected, "{mode} {level:?} {effect:?}");
            }
        }
        let agent = testkit::agent(&k, "auto");
        assert_eq!(agent.call("demo.edit", json!({})).await.unwrap(), true);
        assert_eq!(agent.call("demo.review", json!({})).await.unwrap_err().code, Code::ApprovalRequired);
    }
    k.shutdown().await;
}

#[tokio::test]
async fn stale_or_misdirected_changes_do_not_replace_another_choice() {
    let k = testkit::kernel(vec![]).await;
    let a = owner(&k);
    let b = another(&a).await;
    let initial = a.call(GET, json!({})).await.unwrap();
    let edit = request(&initial, "set_workspace", Some("standard"));
    assert_eq!(a.call(SET, edit).await.unwrap_err().code, Code::InvalidInput);
    let copy = request(&initial, "customize", None);
    assert_eq!(b.call(SET, copy.clone()).await.unwrap_err().code, Code::Conflict);
    let snapshot = a.call(SET, copy).await.unwrap();
    let stale = request(&snapshot, "rejoin", None);
    // Even changing back to the reviewed value without advancing the clock invalidates it.
    change(&b, "set_default", Some("ask_changes")).await;
    change(&b, "set_default", Some("standard")).await;
    assert_eq!(a.call(SET, stale).await.unwrap_err().code, Code::Conflict);
    let last = change(&a, "set_workspace", Some("ask_external")).await;
    for (action, mode) in [
        ("rejoin", Some("standard")),
        ("customize", Some("ask_changes")),
        ("set_default", None),
        ("set_workspace", Some("never_ask")),
    ] {
        assert_eq!(a.call(SET, request(&last, action, mode)).await.unwrap_err().code, Code::InvalidInput);
    }
    assert_eq!(a.call(GET, json!({})).await.unwrap(), last);
    k.shutdown().await;
}

#[tokio::test]
async fn only_the_host_owner_can_read_or_change_defaults() {
    let k = testkit::kernel(vec![Box::new(Fixture)]).await;
    let c = owner(&k);
    let ws = first_workspace(&k);
    let initial = change(&c, "set_default", Some("ask_changes")).await;
    let edit = request(&initial, "set_default", Some("standard"));
    let person = |role| c.clone().with_actor(Actor::Person { device_id: "paired".into(), role });
    for other in [
        person(Role::Viewer),
        person(Role::Member),
        person(Role::Owner),
        c.clone().with_remote_origin(true),
        c.clone().with_device(Some("paired"), true),
        c.clone().with_actor(Actor::system("fixture")),
        c.clone().with_actor(Actor::Workflow {
            workflow_id: "flow".into(),
            run_id: "run".into(),
            step: None,
            reach: None,
        }),
        testkit::agent(&k, "suggest"),
        testkit::agent(&k, "prepare"),
        testkit::agent(&k, "limited"),
        testkit::agent(&k, "auto"),
    ] {
        assert_eq!(other.call(GET, json!({})).await.unwrap_err().code, Code::Denied);
        assert_eq!(other.call(SET, edit.clone()).await.unwrap_err().code, Code::Denied);
    }
    let key = "account:approval_defaults";
    assert_eq!(c.call("settings.get", json!({"key":key})).await.unwrap_err().code, Code::NotFound);
    assert_eq!(
        c.call("settings.set", json!({"key":key,"value":null})).await.unwrap_err().code,
        Code::NotFound
    );
    assert!(k.ctx(Actor::Owner, None).call(GET, json!({})).await.is_err());
    assert_eq!(c.call(GET, json!({})).await.unwrap(), initial);
    c.call("workspaces.archive", json!({"id":ws})).await.unwrap();
    assert_eq!(c.call(SET, edit).await.unwrap_err().code, Code::NotFound);
    k.shutdown().await;
}
