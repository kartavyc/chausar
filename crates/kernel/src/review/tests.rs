use super::*;
use crate::{Actor, DONE, Effect, Empty, Facts, Module, Op, Setup, testkit};
use schemars::JsonSchema;
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

const TOOL: &str = "sample.store";
const INPUT: &str = "synthetic private marker";

#[derive(Deserialize, JsonSchema)]
struct Proposed {
    path: String,
    #[serde(default)]
    raises_effect: bool,
}

#[derive(Default)]
struct Fixture {
    checked: Mutex<Vec<String>>,
    changes: AtomicUsize,
}

#[async_trait]
impl Module for Arc<Fixture> {
    fn name(&self) -> &'static str {
        "model_review_test"
    }

    fn register(&self, setup: &mut Setup) {
        setup.provide(Arc::new(ReviewService(self.clone())));
        let fixture = self.clone();
        setup.ops.add(
            Op::write(TOOL, "Make a sample folder")
                .model_review(Work::FolderCreate)
                .input_says("The path is the entire local change.")
                .facts(|v| Facts {
                    summary: v["path"].as_str().map(str::to_owned),
                    effect: (v["raises_effect"] == true).then_some(Effect::Admin),
                    ..Default::default()
                }),
            move |_: Ctx, i: Proposed| {
                let fixture = fixture.clone();
                async move {
                    assert_eq!(i.path, INPUT);
                    assert!(!i.raises_effect);
                    fixture.changes.fetch_add(1, Ordering::SeqCst);
                    Ok(DONE)
                }
            },
        );
        setup.ops.add(
            Op::write("sample.fixed", "Make a separately protected change")
                .model_review(Work::FolderCreate)
                .owners_yes("The owner decides every time."),
            |_: Ctx, _: Empty| async { Err::<crate::Done, _>(Error::internal("unexpected dispatch")) },
        );
    }
}

#[async_trait]
impl ReviewModel for Fixture {
    async fn decide(
        &self,
        c: &Ctx,
        _: &ReviewSettings,
        model: &Reviewer,
        request: Request,
        _: CancellationToken,
    ) -> Verdict {
        assert!(!serde_json::to_string(&request).unwrap().contains(INPUT));
        self.checked.lock().unwrap().push(model.model.clone());
        match model.model.as_str() {
            "unavailable" | "also-unavailable" => Verdict::Unavailable,
            "cannot-parse" => Verdict::Malformed,
            "needs-owner" => Verdict::Ask,
            "owner-changed-setting" => {
                let owner = testkit::owner(&c.k);
                save(&owner, &[]).await.unwrap();
                // Restoring an identical chain still changes its revision.
                save(&owner, &["owner-changed-setting"]).await.unwrap();
                Verdict::Allow
            }
            _ => Verdict::Allow,
        }
    }
}

async fn save(owner: &Ctx, models: &[&str]) -> Result<Value> {
    let reviewers: Vec<_> = models.iter().map(|m| json!({"provider_id": "fixture", "model": m})).collect();
    let value =
        if models.is_empty() { Value::Null } else { json!({"reviewers": reviewers, "daily_limit_cents": 1}) };
    owner.call("settings.set", json!({"key": KEY, "value": value})).await
}

async fn policy(owner: &Ctx, rule: &str, count: Option<u32>) -> String {
    owner
        .call(
            "permissions.save",
            json!({
                "policy": { "title": "Folder rule", "rule": rule, "scope": { "tools": [TOOL] },
                    "limits": {"count_per_day": count} }
            }),
        )
        .await
        .unwrap()["id"]
        .as_str()
        .unwrap()
        .into()
}

#[tokio::test]
async fn ordered_review_stops_at_first_valid_answer_and_dispatches_only_once() {
    let fixture = Arc::new(Fixture::default());
    let kernel = testkit::kernel(vec![Box::new(fixture.clone())]).await;
    let owner = testkit::owner(&kernel);
    let agent = testkit::agent(&kernel, "agt_folder");
    save(&owner, &["unavailable", "allow", "never"]).await.unwrap();
    let rule_id = policy(&owner, "allow", Some(1)).await;
    agent.call(TOOL, json!({"path": INPUT})).await.unwrap();
    assert_eq!(*fixture.checked.lock().unwrap(), ["unavailable", "allow"]);
    assert_eq!(fixture.changes.load(Ordering::SeqCst), 1);

    let decisions = owner.call("permissions.decisions", json!({})).await.unwrap();
    let d = &decisions[0];
    assert_eq!(d["review"]["attempts"], json!(["unavailable", "allow"]));
    assert_eq!(d["review"]["outcome"], "allowed");
    assert!(d["review"]["configuration_revision"].as_i64().unwrap() > 0);
    assert_eq!(d["policy_id"], rule_id);
    assert!(!d.to_string().contains(INPUT));
    assert!(!d.to_string().contains("fixture"));
    let used: i64 = owner
        .read(|db| {
            Ok(db.query_row("SELECT count(*) FROM policy_uses WHERE policy_id=?", [&rule_id], |r| r.get(0))?)
        })
        .unwrap();
    assert_eq!(used, 1);
    assert_eq!(agent.call(TOOL, json!({"path": INPUT})).await.unwrap_err().code, Code::ApprovalRequired);
    assert_eq!(*fixture.checked.lock().unwrap(), ["unavailable", "allow"]);
    assert_eq!(fixture.changes.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn human_malformed_and_exhausted_outcomes_ask_without_dispatch_or_using_an_allowance() {
    let fixture = Arc::new(Fixture::default());
    let kernel = testkit::kernel(vec![Box::new(fixture.clone())]).await;
    let owner = testkit::owner(&kernel);
    policy(&owner, "allow", Some(1)).await;
    for (models, attempted, outcome) in [
        (["needs-owner", "allow"], vec!["needs-owner"], "asked"),
        (["cannot-parse", "allow"], vec!["cannot-parse"], "malformed"),
        (["unavailable", "also-unavailable"], vec!["unavailable", "also-unavailable"], "exhausted"),
    ] {
        let agent = testkit::agent(&kernel, &format!("agt_{outcome}"));
        save(&owner, &models).await.unwrap();
        fixture.checked.lock().unwrap().clear();
        let err = agent.call(TOOL, json!({"path": INPUT})).await.unwrap_err();
        assert_eq!(err.code, Code::ApprovalRequired);
        let id = err.data.unwrap()["approval_id"].clone();
        assert!(id.is_string());
        let repeated = agent.call(TOOL, json!({"path": INPUT})).await.unwrap_err();
        assert_eq!(repeated.code, Code::ApprovalRequired);
        assert_eq!(repeated.data.unwrap()["approval_id"], id);
        let decisions = owner.call("permissions.decisions", json!({})).await.unwrap();
        assert_eq!(decisions[0]["review"]["outcome"], outcome);
        assert!(!decisions[0].to_string().contains(INPUT));
        assert_eq!(*fixture.checked.lock().unwrap(), attempted);
    }
    assert_eq!(fixture.changes.load(Ordering::SeqCst), 0);
    save(&owner, &["allow"]).await.unwrap();
    let agent = testkit::agent(&kernel, "agt_new");
    agent.call(TOOL, json!({"path": INPUT})).await.unwrap();
    assert_eq!(fixture.changes.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn policy_owner_only_checks_and_settings_changes_keep_their_authority() {
    let fixture = Arc::new(Fixture::default());
    let kernel = testkit::kernel(vec![Box::new(fixture.clone())]).await;
    let owner = testkit::owner(&kernel);
    let agent = testkit::agent(&kernel, "agt_folder");
    assert_eq!(save(&agent, &["allow"]).await.unwrap_err().code, Code::Denied);
    let ws = testkit::first_workspace(&kernel);
    let viewer =
        kernel.ctx(Actor::Person { device_id: "viewer".into(), role: crate::Role::Viewer }, Some(&ws));
    assert_eq!(viewer.call("settings.get", json!({"key": KEY})).await.unwrap_err().code, Code::Denied);
    assert_eq!(save(&owner, &["allow", "allow"]).await.unwrap_err().code, Code::InvalidInput);
    assert_eq!(save(&owner, &["a", "b", "c", "d"]).await.unwrap_err().code, Code::InvalidInput);
    save(&owner, &["owner-changed-setting"]).await.unwrap();
    assert_eq!(
        agent.call(TOOL, json!({"path": INPUT, "raises_effect": true})).await.unwrap_err().code,
        Code::ApprovalRequired
    );
    assert_eq!(agent.call("sample.fixed", json!({})).await.unwrap_err().code, Code::ApprovalRequired);
    assert!(fixture.checked.lock().unwrap().is_empty());
    assert_eq!(agent.call(TOOL, json!({"path": INPUT})).await.unwrap_err().code, Code::ApprovalRequired);
    let decisions = owner.call("permissions.decisions", json!({})).await.unwrap();
    assert_eq!(decisions[0]["review"]["outcome"], "changed");
    policy(&owner, "deny", None).await;
    assert_eq!(agent.call(TOOL, json!({"path": INPUT})).await.unwrap_err().code, Code::Denied);
    assert_eq!(*fixture.checked.lock().unwrap(), ["owner-changed-setting"]);
    assert_eq!(fixture.changes.load(Ordering::SeqCst), 0);
}
