//! Who a rule is about. A rule that quietly stops matching is worse than no rule.

use chausar_kernel::policy::{self, Autonomy, Policy, PolicyInput, Question, Rule, Scope};
use chausar_kernel::testkit::{self, first_workspace};
use chausar_kernel::{Actor, Effect, Facts, Kernel, address, forget};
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
        let p = PolicyInput {
            title: format!("{rule:?}"),
            rule,
            scope,
            limits: Default::default(),
            enabled: true,
        };
        self.k.db().write(|tx| policy::save(tx, &self.ws, None, p, origin)).unwrap()
    }
    fn send(&self, to: &[&str]) -> Rule {
        let mut to = to.iter().map(|s| (*s).to_string());
        let facts = Facts { recipient: to.next(), recipients: to.collect(), ..Default::default() };
        let q = Question {
            workspace_id: &self.ws,
            agent_id: Some("agt_1"),
            workflow_id: None,
            authors: &[],
            tool: "inbox.send",
            usual: Effect::Send,
            effect: Effect::Send,
            facts: &facts,
            autonomy: Autonomy::Prepare,
            timezone: "Asia/Kolkata",
        };
        self.k.db().write(|tx| policy::decide(tx, &q)).unwrap().rule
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
