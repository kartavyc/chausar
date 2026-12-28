//! Who a rule is about. A rule that quietly stops matching is worse than no rule.

use chausar_kernel::policy::{self, Autonomy, Decision, Limits, Policy, PolicyInput, Question, Rule, Scope};
use chausar_kernel::testkit::{self, first_workspace};
use chausar_kernel::{
    Actor, Code, Ctx, Effect, Empty, Error, Facts, Kernel, Module, Op, Setup, address, forget,
};
use serde_json::json;

struct World {
    k: Kernel,
    ws: String,
}
impl World {
    async fn new() -> Self {
        let k = testkit::kernel(vec![]).await;
        let ws = first_workspace(&k);
        Self { k, ws }
    }
    fn rule(&self, rule: Rule, who: &[&str], origin: &str) -> Policy {
        let scope = Scope {
            effects: vec![Effect::Send],
            recipients: who.iter().map(|s| (*s).to_string()).collect(),
            ..Default::default()
        };
        self.save(rule, scope, Limits::default(), origin)
    }
    fn save(&self, rule: Rule, scope: Scope, limits: Limits, origin: &str) -> Policy {
        let p = PolicyInput { title: format!("{rule:?}"), rule, scope, limits, enabled: true };
        self.k.db().write(|tx| policy::save(tx, &self.ws, None, p, origin)).unwrap()
    }
    fn question<'a>(&'a self, tool: &'a str, effect: Effect, facts: &'a Facts) -> Question<'a> {
        Question {
            workspace_id: &self.ws,
            agent_id: Some("agt_1"),
            workflow_id: None,
            authors: &[],
            tool,
            usual: effect,
            effect,
            facts,
            autonomy: Autonomy::Prepare,
            timezone: "Asia/Kolkata",
        }
    }
    fn decide(&self, q: &Question) -> Decision {
        self.k.db().write(|tx| policy::decide(tx, q)).unwrap()
    }
    fn send(&self, to: &[&str]) -> Rule {
        let mut to = to.iter().map(|s| (*s).to_string());
        let facts = Facts { recipient: to.next(), recipients: to.collect(), ..Default::default() };
        self.decide(&self.question("inbox.send", Effect::Send, &facts)).rule
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_refusal_holds_however_the_address_is_written_or_hidden_among_others() {
    let w = World::new().await;
    w.rule(Rule::Allow, &[], "owner");
    w.rule(Rule::Deny, &["+91 98000 00142", "asha@x.in"], "owner");
    for to in ["+919800000142", "919800000142", "+91-98000-00142", "ASHA@x.in ", "Asha Traders <asha@x.in>"] {
        assert_eq!(w.send(&[to]), Rule::Deny, "{to}");
    }
    assert_eq!(w.send(&["ravi@y.in", "asha@x.in"]), Rule::Deny, "one guest among several");
    assert_eq!(w.send(&["ravi@y.in"]), Rule::Allow);
}

#[tokio::test(flavor = "multi_thread")]
async fn permission_needs_everyone_to_be_named() {
    let w = World::new().await;
    w.rule(Rule::Allow, &["asha@x.in", "@team.in"], "owner");
    assert_eq!(w.send(&["asha@x.in", "a@team.in"]), Rule::Allow);
    assert_eq!(w.send(&["asha@x.in", "ravi@y.in"]), Rule::Ask);
    assert_eq!(w.send(&["a@notteam.in"]), Rule::Ask, "a domain is matched from its @");
    assert_eq!(w.send(&[]), Rule::Ask);
}

#[tokio::test]
async fn object_rules_cover_every_record_for_an_allow_and_any_record_for_a_restriction() {
    let w = World::new().await;
    let save = |rule, objects: &[&str]| {
        let scope = Scope {
            tools: vec!["records.update".into()],
            object_ids: objects.iter().map(|id| (*id).into()).collect(),
            ..Default::default()
        };
        let p = PolicyInput {
            title: format!("{rule:?}"),
            rule,
            scope,
            limits: Default::default(),
            enabled: true,
        };
        w.k.db().write(|tx| policy::save(tx, &w.ws, None, p, "owner")).unwrap();
    };
    let decide = |primary: &str, secondary: &str| {
        let facts = Facts {
            object_id: Some(primary.into()),
            object_ids: vec![secondary.into()],
            ..Default::default()
        };
        let q = Question {
            workspace_id: &w.ws,
            agent_id: Some("agt_1"),
            workflow_id: None,
            authors: &[],
            tool: "records.update",
            usual: Effect::Write,
            effect: Effect::Write,
            facts: &facts,
            autonomy: Autonomy::Suggest,
            timezone: "Asia/Kolkata",
        };
        w.k.db().write(|tx| policy::decide(tx, &q)).unwrap().rule
    };

    save(Rule::Allow, &["a"]);
    assert_eq!(decide("a", "b"), Rule::Ask);
    assert_eq!(decide("b", "a"), Rule::Ask);
    save(Rule::Allow, &["a", "b"]);
    assert_eq!(decide("a", "b"), Rule::Allow);
    save(Rule::Allow, &[]);
    save(Rule::Ask, &["b"]);
    assert_eq!(decide("c", "d"), Rule::Allow);
    assert_eq!(decide("c", "b"), Rule::Ask);
    assert_eq!(decide("b", "c"), Rule::Ask);
    save(Rule::Deny, &["b"]);
    assert_eq!(decide("a", "b"), Rule::Deny);
    assert_eq!(decide("b", "a"), Rule::Deny);
}

#[tokio::test(flavor = "multi_thread")]
async fn asking_about_someone_beats_a_wider_yes() {
    let w = World::new().await;
    w.rule(Rule::Allow, &[], "owner");
    w.rule(Rule::Ask, &["@x.in"], "owner");
    assert_eq!(w.send(&["asha@x.in"]), Rule::Ask);
    assert_eq!(w.send(&["ravi@y.in"]), Rule::Allow);
    w.rule(Rule::Allow, &["asha@x.in"], "owner");
    assert_eq!(w.send(&["asha@x.in"]), Rule::Allow, "the owner said yes to her in particular");
    assert_eq!(w.send(&["other@x.in"]), Rule::Ask);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_playbook_cannot_answer_for_the_owner() {
    let w = World::new().await;
    w.rule(Rule::Allow, &["asha@x.in"], "playbook:reminders");
    assert_eq!(w.send(&["asha@x.in"]), Rule::Allow);
    w.rule(Rule::Ask, &[], "owner");
    assert_eq!(w.send(&["asha@x.in"]), Rule::Ask);
}

#[tokio::test]
async fn equal_specificity_asks_win_in_both_save_orders_without_spending_quota() {
    let w = World::new().await;
    let facts = Facts::default();
    for (tool, order) in
        [("fixture.first", [Rule::Allow, Rule::Ask]), ("fixture.second", [Rule::Ask, Rule::Allow])]
    {
        let scope = Scope { tools: vec![tool.into()], ..Default::default() };
        let rules = order.map(|rule| {
            let limits = Limits { count_per_day: (rule == Rule::Allow).then_some(1), ..Default::default() };
            w.save(rule, scope.clone(), limits, "owner")
        });
        let ask = rules.iter().find(|p| p.rule == Rule::Ask).unwrap();
        let q = w.question(tool, Effect::Write, &facts);
        let d = w.decide(&q);
        assert_eq!((d.rule, d.policy_id.as_deref()), (Rule::Ask, Some(ask.id.as_str())));
        assert_eq!(w.k.db().read(|db| policy::recheck(db, w.k.now(), &q)).unwrap(), d);
    }
    let uses: u32 =
        w.k.db().read(|db| Ok(db.query_row("SELECT count(*) FROM policy_uses", [], |r| r.get(0))?)).unwrap();
    assert_eq!(uses, 0);
}

#[tokio::test]
async fn a_named_tool_allow_can_answer_a_broader_ask_and_still_yields_to_a_deny() {
    let w = World::new().await;
    let tool = "fixture.update";
    let group = Scope { tools: vec!["fixture.*".into()], ..Default::default() };
    w.save(Rule::Ask, group.clone(), Limits::default(), "owner");
    let allow = w.save(
        Rule::Allow,
        Scope { tools: vec![tool.into()], ..Default::default() },
        Limits::default(),
        "owner",
    );
    let facts = Facts::default();
    let q = w.question(tool, Effect::Write, &facts);
    assert_eq!(w.decide(&q).policy_id.as_deref(), Some(allow.id.as_str()));
    assert_eq!(w.decide(&w.question("fixture.other", Effect::Write, &facts)).rule, Rule::Ask);
    w.save(Rule::Deny, group, Limits::default(), "owner");
    assert_eq!(w.decide(&q).rule, Rule::Deny);
}

const MCP_TOOL: &str = "mcp.fixture.update";

fn mcp_facts(access: Option<&str>) -> Facts {
    Facts { connector: Some("mcp".into()), object_id: access.map(str::to_owned), ..Default::default() }
}

fn mcp_scope(access: &str, effect: Effect) -> Scope {
    Scope {
        tools: vec![MCP_TOOL.into()],
        effects: vec![effect],
        object_ids: vec![access.into()],
        agent_ids: vec!["agt_1".into()],
        ..Default::default()
    }
}

#[tokio::test]
async fn a_stale_mcp_grant_requires_review_even_with_other_allows_and_yields_to_deny() {
    let w = World::new().await;
    let limits = Limits { count_per_day: Some(1), ..Default::default() };
    let old = w.save(Rule::Allow, mcp_scope("access_old", Effect::Write), limits, "owner");
    let original = mcp_facts(Some("access_old"));
    let q = w.question(MCP_TOOL, Effect::Write, &original);
    assert_eq!(w.decide(&q).policy_id.as_deref(), Some(old.id.as_str()));
    assert_eq!(w.decide(&q).rule, Rule::Ask, "the original grant still has a quota");
    let changed = mcp_facts(Some("access_new"));
    let q = w.question(MCP_TOOL, Effect::Write, &changed);
    let assert_stale = || {
        let d = w.decide(&q);
        assert_eq!((d.rule, d.policy_id.as_deref()), (Rule::Ask, Some(old.id.as_str())));
        assert_eq!(w.k.db().read(|db| policy::recheck(db, w.k.now(), &q)).unwrap(), d);
    };
    assert_stale();
    let group = Scope { tools: vec!["mcp.fixture.*".into()], ..Default::default() };
    w.save(Rule::Allow, group.clone(), Limits::default(), "owner");
    w.save(Rule::Allow, mcp_scope("access_new", Effect::Write), Limits::default(), "owner");
    assert_stale();
    w.save(Rule::Deny, group, Limits::default(), "owner");
    assert_eq!(w.decide(&q).rule, Rule::Deny);
}

#[tokio::test]
async fn stale_mcp_review_applies_only_to_the_live_grants_tool_actor_and_effect() {
    let w = World::new().await;
    let old = w.save(Rule::Allow, mcp_scope("access_old", Effect::Write), Limits::default(), "owner");
    let no_access = mcp_facts(None);
    let q = w.question(MCP_TOOL, Effect::Write, &no_access);
    assert_eq!(w.decide(&q).rule, Rule::Ask);
    assert_eq!(w.decide(&Question { tool: "mcp.fixture.other", ..q }).rule, Rule::Allow);
    assert_eq!(w.decide(&Question { agent_id: Some("agt_2"), ..q }).rule, Rule::Allow);
    assert_eq!(w.decide(&w.question(MCP_TOOL, Effect::Act, &no_access)).rule, Rule::Allow);
    let ordinary = Facts::default();
    assert_eq!(w.decide(&Question { facts: &ordinary, ..q }).rule, Rule::Allow);
    w.k.db()
        .write(|tx| {
            policy::save(
                tx,
                &w.ws,
                Some(&old.id),
                PolicyInput {
                    title: old.title,
                    rule: old.rule,
                    scope: old.scope,
                    limits: Limits { expires_at: Some(tx.now), ..Default::default() },
                    enabled: true,
                },
                "owner",
            )
        })
        .unwrap();
    assert_eq!(w.decide(&q).rule, Rule::Allow);
}

struct McpRead;
impl Module for McpRead {
    fn name(&self) -> &'static str {
        "mcp_read_fixture"
    }
    fn register(&self, s: &mut Setup) {
        s.ops.add(
            Op::read(MCP_TOOL, "Read fixture").facts(|_| mcp_facts(Some("access_new"))),
            |_: Ctx, _: Empty| async { Ok::<_, Error>(true) },
        );
    }
}

#[tokio::test]
async fn a_stale_allow_alone_sends_an_mcp_read_through_review() {
    let k = testkit::kernel(vec![Box::new(McpRead)]).await;
    let w = World { ws: first_workspace(&k), k };
    let a = testkit::agent(&w.k, "agt_1");
    assert_eq!(a.call(MCP_TOOL, json!({})).await.unwrap(), json!(true));
    w.save(Rule::Allow, mcp_scope("access_old", Effect::Read), Limits::default(), "owner");
    assert_eq!(a.call(MCP_TOOL, json!({})).await.unwrap_err().code, Code::ApprovalRequired);
}

#[tokio::test(flavor = "multi_thread")]
async fn nobody_named_means_the_owner_looks_when_a_rule_is_about_someone() {
    let w = World::new().await;
    w.rule(Rule::Allow, &[], "owner");
    assert_eq!(w.send(&[]), Rule::Allow);
    w.rule(Rule::Deny, &["asha@x.in"], "owner");
    assert_eq!(w.send(&[]), Rule::Ask);
}

/// Somebody in Britain whose clock is set to India dials British numbers. The country they chose is
/// the workspace's; its time zone only stands in when none is set.
#[tokio::test(flavor = "multi_thread")]
async fn a_number_written_as_at_home_is_read_in_the_country_the_owner_chose() {
    let w = World::new().await;
    let o = w.k.ctx(Actor::Owner, Some(&w.ws));
    w.rule(Rule::Allow, &[], "owner");
    w.rule(Rule::Deny, &["+44 7700 900142"], "owner");
    let gone = address::key("+44 7700 900155").unwrap();
    w.k.db().write(|tx| forget::mark(tx, &w.ws, &[gone])).unwrap();
    assert_eq!(w.send(&["07700 900142"]), Rule::Allow, "an Indian number, as far as anyone can tell");

    let britain = json!({ "id": w.ws, "settings": { "country": "GB" } });
    o.call("workspaces.update", britain).await.unwrap();
    for to in ["07700 900142", "7700900142", "+44 7700 900142", "0044 7700 900142"] {
        assert_eq!(w.send(&[to]), Rule::Deny, "{to} is refused by the owner's rule");
    }
    assert_eq!(w.send(&["07700 900155"]), Rule::Deny, "somebody who asked to be forgotten");
    assert_eq!(w.send(&["07700 900143"]), Rule::Allow, "somebody else");
}

#[tokio::test(flavor = "multi_thread")]
async fn workspace_settings_cannot_save_a_rejected_tax_number() {
    let w = World::new().await;
    let owner = w.k.ctx(Actor::Owner, Some(&w.ws));
    let patch = |settings: serde_json::Value| json!({"id": w.ws,"settings":settings});
    owner.call("workspaces.update", patch(json!({"gstin":" 29zzzzz9999z1z4 "}))).await.unwrap();
    for rejected in [json!("27AAPFU0939F1ZX"), json!(123), json!("bad")] {
        assert!(
            owner
                .call("workspaces.update", patch(json!({"address":"wrong", "gstin": rejected})))
                .await
                .is_err()
        );
    }
    let saved = owner.call("workspaces.update", patch(json!({"legal_name":"Studio"}))).await.unwrap();
    assert_eq!(saved["settings"]["gstin"], "29ZZZZZ9999Z1Z4");
    assert!(saved["settings"]["address"].is_null());
    let cleared = owner.call("workspaces.update", patch(json!({"gstin":null}))).await.unwrap();
    assert!(cleared["settings"]["gstin"].is_null());
}
