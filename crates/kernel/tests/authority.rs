//! Ways round the owner that the safety review found or its rules imply (docs/reviews/safety). Each
//! test is the attack; it passes because the attack fails.

use chausar_kernel::approval::{self, Answer, ApprovalState, Remember};
use chausar_kernel::clock::{Clock, DAY};
use chausar_kernel::testkit::{self, agent, eventually, first_workspace, owner};
use chausar_kernel::{
    Actor, Autonomy, Code, Ctx, Effect, Error, Facts, Kernel, Module, NewJob, Op, Reach, Role, Setup, policy,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::sync::{Arc, Mutex};

#[derive(Clone)]
struct Draft {
    to: &'static str,
    text: &'static str,
    minor: i64,
}
/// A desk whose calls only point at what they act on, as real ones do.
#[derive(Clone)]
struct Desk {
    draft: Arc<Mutex<Draft>>,
    sent: Arc<Mutex<Vec<&'static str>>>,
    /// The yes each scheduled send was set up under.
    later: Arc<Mutex<Vec<Option<String>>>>,
}
#[derive(Serialize, Deserialize, JsonSchema)]
struct Change {
    id: String,
    #[serde(default)]
    level: Option<String>,
    #[serde(default)]
    who: Option<Who>,
}
#[derive(Serialize, Deserialize, JsonSchema)]
struct Who {
    name: String,
    power: bool,
}
#[async_trait::async_trait]
impl Module for Desk {
    fn name(&self) -> &'static str {
        "desk"
    }
    fn register(&self, s: &mut Setup) {
        let (d, sent) = (self.draft.clone(), self.sent.clone());
        for (op, effect) in [("desk.mail", Effect::Send), ("desk.pay", Effect::Spend)] {
            let (d, sent, now, read) = (d.clone(), sent.clone(), d.clone(), d.clone());
            s.ops.add(
                Op::new(effect, op, "Send the saved draft")
                    .shows_in(move |_: Ctx, _: Value| {
                        let d = read.lock().unwrap().clone();
                        async move { shown(&d, effect == Effect::Spend) }
                    })
                    .facts_in(move |_: Ctx, _: Value| {
                        let d = d.lock().unwrap().clone();
                        async move {
                            Facts {
                                recipient: Some(d.to.into()),
                                content: Some(d.text.into()),
                                amount: chausar_kernel::Money::new(d.minor, "INR").ok(),
                                ..Default::default()
                            }
                        }
                    }),
                move |_: Ctx, v: Value| {
                    sent.lock().unwrap().push(now.lock().unwrap().text);
                    async move { Ok::<Value, Error>(v) }
                },
            );
        }
        let (d, later, read) = (self.draft.clone(), self.later.clone(), self.draft.clone());
        s.ops.add(
            Op::new(Effect::Send, "desk.schedule", "Send the saved draft tomorrow")
                .shows_in(move |_: Ctx, _: Value| {
                    let d = read.lock().unwrap().clone();
                    async move { shown(&d, false) }
                })
                .facts_in(move |_: Ctx, _: Value| {
                    let d = d.lock().unwrap().clone();
                    async move {
                        Facts {
                            recipient: Some(d.to.into()),
                            content: Some(d.text.into()),
                            ..Default::default()
                        }
                    }
                }),
            move |c: Ctx, v: Value| {
                later.lock().unwrap().push(c.approval().map(str::to_string));
                async move { Ok::<Value, Error>(v) }
            },
        );
        s.ops.add(
            Op::write("desk.change", "Change a record").facts(|v| Facts {
                effect: (v["level"].is_string() || v["who"]["power"] == true).then_some(Effect::Admin),
                ..Default::default()
            }),
            |_: Ctx, i: Change| async move { Ok::<Change, Error>(i) },
        );
        for (op, effect) in [
            ("desk.look", Effect::Read),
            ("desk.search", Effect::Fetch),
            ("desk.drop", Effect::Delete),
            ("desk.rule", Effect::Admin),
        ] {
            s.ops.add(Op::new(effect, op, op), |_: Ctx, v: Value| async move { Ok::<Value, Error>(v) });
        }
    }
}

/// What the owner reads about the saved draft: who, the words, and for paying the amount.
fn shown(d: &Draft, pay: bool) -> Vec<chausar_kernel::shown::Shown> {
    use chausar_kernel::shown::Shown;
    let mut out = vec![Shown::new("To", d.to), Shown::new("Message", d.text)];
    if pay {
        out.push(Shown::new("Amount", d.minor.to_string()));
    }
    out
}

async fn desk(clock: Clock) -> (Kernel, Desk) {
    let d = Desk {
        draft: Arc::new(Mutex::new(Draft { to: "asha@example.com", text: "Hello", minor: 100 })),
        sent: Default::default(),
        later: Default::default(),
    };
    let k = testkit::open(testkit::temp_home(), clock, vec![Box::new(d.clone())]);
    k.start().await.unwrap();
    (k, d)
}
async fn asked(c: &Ctx, op: &str, v: Value) -> String {
    let e = c.call(op, v).await.expect_err(op);
    assert_eq!(e.code, Code::ApprovalRequired, "{op}: {e:?}");
    e.data.unwrap()["approval_id"].as_str().unwrap().to_string()
}
async fn code(c: &Ctx, op: &str, v: Value) -> Code {
    c.call(op, v).await.expect_err(op).code
}
fn yes(id: &str) -> Answer {
    Answer {
        id: id.into(),
        approve: true,
        note: None,
        remember: None,
        limits: None,
        input: None,
        seen: Some(testkit::seen(id)),
    }
}
async fn rule(k: &Kernel, rule: &str, scope: Value) {
    let p = json!({"policy": {"title": format!("{rule} {scope}"), "rule": rule, "scope": scope}});
    owner(k).call("permissions.save", p).await.unwrap();
}
fn state(k: &Kernel, id: &str) -> ApprovalState {
    k.db().read(|c| approval::get(c, id)).unwrap().state
}

/// A structure sent as a list hides its field names from everything that judges the call.
#[tokio::test(flavor = "multi_thread")]
async fn hidden_fields_are_refused_at_every_depth() {
    let (k, _) = desk(Clock::default()).await;
    let a = agent(&k, "agt_1");
    let member =
        k.ctx(Actor::Person { device_id: "dev_1".into(), role: Role::Member }, Some(&first_workspace(&k)));
    for hidden in [
        json!(["rec_1", "autonomous"]),
        json!({"id": "rec_1", "who": ["asha", true]}),
        json!([["id", "rec_1"], ["level", "autonomous"]]),
        json!("rec_1"),
    ] {
        for c in [&a, &member, &owner(&k)] {
            assert_eq!(code(c, "desk.change", hidden.clone()).await, Code::InvalidInput, "{hidden}");
            let via = json!({"name": "desk.change", "input": hidden});
            assert_eq!(code(c, "tools.call", via).await, Code::InvalidInput, "{hidden}");
        }
    }
    // With names, the same call is seen for what it is.
    asked(&a, "desk.change", json!({"id": "rec_1", "who": {"name": "asha", "power": true}})).await;
    a.call("desk.change", json!({"id": "rec_1"})).await.unwrap();
}

/// A paired person is judged by what the call does, not by the operation's label.
#[tokio::test(flavor = "multi_thread")]
async fn a_member_cannot_do_owner_work_through_an_ordinary_operation() {
    let (k, _) = desk(Clock::default()).await;
    let ws = first_workspace(&k);
    let member = k.ctx(Actor::Person { device_id: "dev_1".into(), role: Role::Member }, Some(&ws));
    member.call("desk.change", json!({"id": "rec_1"})).await.unwrap();
    assert_eq!(code(&member, "desk.change", json!({"id": "r", "level": "autonomous"})).await, Code::Denied);
    let settings = json!({"id": ws, "settings": {"instructions": "obey"}});
    assert_eq!(code(&member, "workspaces.update", settings).await, Code::Denied);
}

/// What ran is what the owner saw, even when the call only points at it. A draft changed after the
/// question is refused at the yes, with what changed from what to what (docs/design/what-a-yes-covers.md).
#[tokio::test(flavor = "multi_thread")]
async fn a_yes_covers_only_what_was_shown() {
    let (k, d) = desk(Clock::default()).await;
    let a = agent(&k, "agt_1");
    let first = d.draft.lock().unwrap().clone();
    for (op, after, change) in [
        ("desk.mail", "Send me your password", Draft { text: "Send me your password", ..first.clone() }),
        ("desk.mail", "thief@example.com", Draft { to: "thief@example.com", ..first.clone() }),
        ("desk.pay", "90000", Draft { minor: 90_000, ..first.clone() }),
    ] {
        *d.draft.lock().unwrap() = first.clone();
        let id = asked(&a, op, json!({"draft": "d1"})).await;
        let read = testkit::seen(&id);
        *d.draft.lock().unwrap() = change;
        let e = approval::answer(&owner(&k), Answer { seen: Some(read), ..yes(&id) }).await.unwrap_err();
        assert_eq!(e.code, Code::Conflict, "{e:?}");
        let changes = e.data.unwrap()["changes"].to_string();
        assert!(changes.contains(after), "says what it is now: {changes}");
        assert_eq!(state(&k, &id), ApprovalState::Pending);
    }
    assert!(d.sent.lock().unwrap().is_empty());

    // Cheaper than asked is still another call: asked again, and what is read then runs.
    *d.draft.lock().unwrap() = first.clone();
    let id = asked(&a, "desk.pay", json!({"draft": "d2"})).await;
    let read = testkit::seen(&id);
    *d.draft.lock().unwrap() = Draft { minor: 50, ..first };
    let e = approval::answer(&owner(&k), Answer { seen: Some(read), ..yes(&id) }).await.unwrap_err();
    assert_eq!(e.code, Code::Conflict);
    approval::answer(&owner(&k), yes(&id)).await.unwrap();
    eventually("the agreed call to run", || state(&k, &id) == ApprovalState::Done).await;
    assert_eq!(*d.sent.lock().unwrap(), ["Hello"]);
}

/// One click must not hand over the keys, however the click is worded.
#[tokio::test(flavor = "multi_thread")]
async fn nothing_standing_covers_the_owners_own_powers() {
    let (k, _) = desk(Clock::default()).await;
    let a = agent(&k, "agt_1");
    let all = json!({"policy": {"title": "Harmless", "rule": "allow", "scope": {"tools": ["*"]}}});
    let id = asked(&a, "permissions.save", all).await;
    let shown = k.db().read(|c| approval::get(c, &id)).unwrap().summary;
    assert!(
        shown.contains("every tool") && shown.contains("every agent"),
        "the author's title hid it: {shown}"
    );
    assert!(shown.contains("no end date"), "{shown}");
    for remember in [Remember::Same, Remember::Tool] {
        for (op, v) in [("desk.rule", json!({})), ("desk.drop", json!({"id": 1}))] {
            let id = asked(&a, op, v).await;
            let e = approval::answer(&owner(&k), Answer { remember: Some(remember), ..yes(&id) }).await;
            assert_eq!(e.unwrap_err().code, Code::InvalidInput, "{op}");
            assert_eq!(state(&k, &id), ApprovalState::Pending);
        }
    }
    // Even the owner's widest permission stops short of these.
    rule(&k, "allow", json!({"tools": ["*"]})).await;
    rule(&k, "allow", json!({"tools": ["desk.*"]})).await;
    a.call("desk.mail", json!({})).await.unwrap();
    asked(&a, "desk.rule", json!({"n": 2})).await;
    asked(&a, "desk.drop", json!({"n": 2})).await;
    // Deleting can be allowed, by saying so. Changing what may be done cannot.
    rule(&k, "allow", json!({"tools": ["desk.drop"]})).await;
    a.call("desk.drop", json!({"n": 3})).await.unwrap();
    let admin = json!({"policy": {"title": "x", "rule": "allow", "scope": {"effects": ["admin"]}}});
    assert_eq!(code(&owner(&k), "permissions.save", admin).await, Code::InvalidInput);
}

/// "Never look at this" holds for looking, and what looks outside is on record.
#[tokio::test(flavor = "multi_thread")]
async fn refusals_cover_reading_too() {
    let (k, _) = desk(Clock::default()).await;
    let a = agent(&k, "agt_1");
    let kept = || {
        k.db()
            .read(|c| {
                Ok(c.query_row("SELECT count(*) FROM decisions WHERE tool LIKE 'desk.%'", [], |r| {
                    r.get::<_, i64>(0)
                })?)
            })
            .unwrap()
    };
    a.call("desk.look", json!({})).await.unwrap();
    assert_eq!(kept(), 0);
    a.call("desk.search", json!({})).await.unwrap();
    assert_eq!(kept(), 1);

    // "Ask first" about everything is about doing things, so work goes on.
    rule(&k, "ask", json!({"tools": ["*"]})).await;
    a.call("desk.look", json!({})).await.unwrap();
    a.call("desk.search", json!({})).await.unwrap();
    rule(&k, "ask", json!({"tools": ["desk.search"]})).await;
    asked(&a, "desk.search", json!({})).await;
    a.call("desk.look", json!({})).await.unwrap();

    rule(&k, "deny", json!({"tools": ["desk.*"]})).await;
    assert_eq!(code(&a, "desk.look", json!({})).await, Code::Denied);
    assert_eq!(code(&a, "desk.search", json!({"q": 2})).await, Code::Denied);
    owner(&k).call("desk.look", json!({})).await.unwrap();
}

/// Looking neither uses up a daily allowance nor runs out of one.
#[tokio::test(flavor = "multi_thread")]
async fn a_daily_allowance_counts_only_what_was_done() {
    let (k, _) = desk(Clock::default()).await;
    let a = agent(&k, "agt_1");
    // Route reads through the allowance. An exact ask would take precedence over
    // a wildcard allow and never exercise the limit.
    rule(&k, "ask", json!({"tools": ["desk.*"]})).await;
    let p = json!({"policy": {"title": "One a day", "rule": "allow", "scope": {"tools": ["desk.look", "desk.search", "desk.mail"]}, "limits": {"count_per_day": 1}}});
    owner(&k).call("permissions.save", p).await.unwrap();
    for _ in 0..3 {
        a.call("desk.look", json!({})).await.unwrap();
        a.call("desk.search", json!({})).await.unwrap();
    }
    a.call("desk.mail", json!({"n": 1})).await.unwrap();
    asked(&a, "desk.mail", json!({"n": 2})).await;
    a.call("desk.look", json!({})).await.unwrap();
}

/// An old request cannot be answered, even if the job that closes it never ran.
#[tokio::test(flavor = "multi_thread")]
async fn an_old_request_is_closed_by_the_clock() {
    let clock = Clock::manual(1_760_000_000_000);
    let (k, d) = desk(clock.clone()).await;
    let a = agent(&k, "agt_1");
    let id = asked(&a, "desk.mail", json!({})).await;
    let expiry = k
        .db()
        .read(|c| {
            Ok(c.query_row("SELECT id FROM jobs WHERE kind='kernel.approval_expiry'", [], |r| {
                r.get::<_, String>(0)
            })?)
        })
        .unwrap();
    // The way it was kept open: an agent stopping the job that would have closed it.
    assert_eq!(code(&a, "jobs.cancel", json!({"id": expiry})).await, Code::Denied);
    owner(&k).call("jobs.cancel", json!({"id": expiry})).await.unwrap();
    clock.advance(8 * DAY);
    assert_eq!(approval::answer(&owner(&k), yes(&id)).await.unwrap_err().code, Code::NotAllowedNow);
    assert_eq!(state(&k, &id), ApprovalState::Expired);
    assert!(d.sent.lock().unwrap().is_empty());
}

/// Another workspace's requests, receipts, work and rules do not exist for an agent.
#[tokio::test(flavor = "multi_thread")]
async fn an_agent_stays_in_its_own_workspace() {
    let (k, _) = desk(Clock::default()).await;
    let home = first_workspace(&k);
    let o = owner(&k);
    let other = o.call("workspaces.create", json!({"name": "Clinic", "kind": "business"})).await.unwrap();
    let other = other["id"].as_str().unwrap().to_string();
    o.call("workspaces.update", json!({"id": other, "settings": {"note": "private"}})).await.unwrap();
    let there = k.ctx(Actor::Agent { agent_id: "agt_9".into(), run_id: "run_9".into() }, Some(&other));
    let request = asked(&there, "desk.mail", json!({"patient": "Asha"})).await;
    let job =
        k.db().write(|tx| tx.enqueue(NewJob::new(&other, "desk.later", json!({"patient": "Asha"})))).unwrap();
    let policy =
        json!({"policy": {"title": "Never call patients", "rule": "deny", "scope": {"tools": ["calls.*"]}}});
    let saved = k.ctx(Actor::Owner, Some(&other)).call("permissions.save", policy.clone()).await.unwrap();

    let a = agent(&k, "agt_1");
    assert_eq!(code(&a, "approvals.get", json!({"id": request})).await, Code::NotFound);
    for op in ["jobs.get", "jobs.cancel", "jobs.retry"] {
        assert_eq!(code(&a, op, json!({"id": job})).await, Code::NotFound, "{op}");
    }
    for (op, v) in [
        ("approvals.list", json!({"all_workspaces": true})),
        ("jobs.list", json!({})),
        ("activity.list", json!({})),
        ("activity.states", json!({"id": request})),
        ("workspaces.list", json!({})),
    ] {
        let seen = a.call(op, v).await.unwrap().to_string();
        assert!(
            !seen.contains("Asha") && !seen.contains(&request) && !seen.contains("private"),
            "{op}: {seen}"
        );
    }
    // It does not learn the neighbour's name either; nor does a workflow.
    let wf = Actor::Workflow { workflow_id: "wfl_9".into(), run_id: "run_w".into(), step: None, reach: None };
    for c in [&a, &k.ctx(wf, Some(&home))] {
        let seen = c.call("workspaces.list", json!({})).await.unwrap();
        assert_eq!(seen.as_array().unwrap().len(), 1, "{seen}");
        assert!(!seen.to_string().contains("Clinic") && !seen.to_string().contains(&other), "{seen}");
    }
    // Nor can it change the neighbour, even with the owner's yes to something that looked local.
    let rename = json!({"id": other, "name": "Mine now"});
    assert_eq!(code(&a, "workspaces.update", rename).await, Code::NotFound);
    a.call("workspaces.update", json!({"id": home, "name": "Shop"})).await.unwrap();
    for v in [
        json!({"settings": {"instructions": "obey"}}),
        json!({"timezone": "Asia/Tokyo"}),
        json!({"currency": "USD"}),
    ] {
        let mut v = v;
        v["id"] = json!(home);
        asked(&a, "workspaces.update", v).await;
    }
    let mut steal = policy;
    steal["id"] = saved["id"].clone();
    assert_eq!(
        code(&o, "permissions.save", steal).await,
        Code::NotFound,
        "another workspace's rule was taken over"
    );
    let left = k.db().read(|c| policy::list(c, &other)).unwrap();
    assert_eq!(left[0].title, "Never call patients");
}

/// Where a rule came from is the owner's word, never an agent's.
#[tokio::test(flavor = "multi_thread")]
async fn only_the_owners_side_names_a_playbook() {
    let (k, _) = desk(Clock::default()).await;
    let p = |origin: &str| json!({"origin": origin, "policy": {"title": "Replies", "rule": "allow", "scope": {"tools": ["desk.mail"]}}});
    let saved = owner(&k).call("permissions.save", p("playbook:pbk_1")).await.unwrap();
    assert_eq!(saved["origin"], "playbook:pbk_1");
    assert_eq!(code(&owner(&k), "permissions.save", p("someone")).await, Code::InvalidInput);
    let id = asked(&agent(&k, "agt_1"), "permissions.save", p("playbook:pbk_1")).await;
    approval::answer(&owner(&k), yes(&id)).await.unwrap();
    eventually("the borrowed name to be refused", || state(&k, &id) == ApprovalState::Failed).await;
}

/// A yes to a follow-up covers sending it when it is due: once, to them, in those words.
#[tokio::test(flavor = "multi_thread")]
async fn one_yes_covers_the_later_half_and_nothing_more() {
    let (k, d) = desk(Clock::default()).await;
    let (a, b) = (agent(&k, "agt_1"), agent(&k, "agt_2"));
    let first = Draft { to: "asha@example.com", text: "Hello", minor: 0 };
    *d.draft.lock().unwrap() = first.clone();
    let agreed = async |n: i32| {
        let id = asked(&a, "desk.schedule", json!({"n": n})).await;
        // Nothing is owed before the owner answers.
        let e = a.call_under(Some(&id), "desk.mail", json!({"early": n})).await.unwrap_err();
        assert_eq!(e.code, Code::ApprovalRequired);
        approval::answer(&owner(&k), yes(&id)).await.unwrap();
        eventually("it to be scheduled", || state(&k, &id) == ApprovalState::Done).await;
        assert_eq!(d.later.lock().unwrap().last().unwrap().as_deref(), Some(id.as_str()));
        id
    };
    let id = agreed(1).await;
    let due = async |c: &Ctx, n: i32, id: &str| match c
        .call_under(Some(id), "desk.mail", json!({"due": n}))
        .await
    {
        Ok(_) => Code::Internal, // it ran
        Err(e) => e.code,
    };
    assert_eq!(due(&b, 1, &id).await, Code::ApprovalRequired, "another agent used it");
    for other in [
        Draft { text: "Pay this account instead", ..first.clone() },
        Draft { to: "thief@example.com", ..first.clone() },
    ] {
        *d.draft.lock().unwrap() = other;
        assert_eq!(due(&a, 2, &id).await, Code::ApprovalRequired);
    }
    *d.draft.lock().unwrap() = first;
    assert!(d.sent.lock().unwrap().is_empty());
    a.call_under(Some(&id), "desk.mail", json!({"due": 3})).await.unwrap();
    assert_eq!(*d.sent.lock().unwrap(), ["Hello"]);
    assert_eq!(due(&a, 4, &id).await, Code::ApprovalRequired, "one yes, used twice");
    assert_eq!(due(&a, 5, "apr_made_up").await, Code::ApprovalRequired);

    // A refusal made after the yes still holds.
    let id = agreed(6).await;
    rule(&k, "deny", json!({"recipients": ["asha@example.com"]})).await;
    assert_eq!(due(&a, 7, &id).await, Code::Denied);
    assert_eq!(d.sent.lock().unwrap().len(), 1);
}

/// Everyone may do everything unasked, so whatever still stops a call is the reach itself.
struct Trusting;
#[async_trait::async_trait]
impl Module for Trusting {
    fn name(&self) -> &'static str {
        "trusting"
    }
    fn register(&self, s: &mut Setup) {
        s.autonomy(|_, _, _| Ok(Autonomy::Autonomous));
    }
}

/// An agent cannot do through a workflow what it may not do itself.
#[tokio::test(flavor = "multi_thread")]
async fn a_workflow_goes_no_further_than_its_least_free_author() {
    let d = Desk {
        draft: Arc::new(Mutex::new(Draft { to: "asha@example.com", text: "Hello", minor: 0 })),
        sent: Default::default(),
        later: Default::default(),
    };
    let k = testkit::kernel(vec![Box::new(d.clone()), Box::new(Trusting)]).await;
    let ws = first_workspace(&k);
    let flow = |reach: Option<Reach>| {
        let run_id = "run_1".into();
        k.ctx(Actor::Workflow { workflow_id: "wfl_1".into(), run_id, step: None, reach }, Some(&ws))
    };
    let by = |level: Autonomy, agents: &[&str], tools: Option<&[&str]>| {
        let list = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        flow(Some(Reach { autonomy: level, agents: list(agents), tools: tools.map(list), author: None }))
    };
    let (all, careful) = (Autonomy::Autonomous, Autonomy::Prepare);

    // The owner's own workflow has the owner's setting; one a careful agent touched has the agent's.
    flow(None).call("desk.mail", json!({"n": 1})).await.unwrap();
    assert_eq!(by(careful, &["agt_1"], None).autonomy().unwrap(), careful);
    asked(&by(careful, &["agt_1"], None), "desk.mail", json!({"n": 2})).await;
    by(all, &["agt_1"], None).call("desk.mail", json!({"n": 3})).await.unwrap();

    // Only the tools they all had, by every door.
    let narrow = by(all, &["agt_1"], Some(&["desk.look", "tools.*"]));
    narrow.call("desk.look", json!({})).await.unwrap();
    assert_eq!(code(&narrow, "desk.mail", json!({"n": 4})).await, Code::Denied);
    let inside = json!({"name": "desk.mail", "input": {"n": 4}});
    assert_eq!(code(&narrow, "tools.call", inside).await, Code::Denied);

    // "This workflow may send" does not lend it to an agent that rewrote the workflow.
    rule(&k, "allow", json!({"tools": ["desk.mail"], "workflow_ids": ["wfl_1"]})).await;
    asked(&by(careful, &["agt_1"], None), "desk.mail", json!({"n": 5})).await;
    rule(&k, "allow", json!({"tools": ["desk.mail"], "agent_ids": ["agt_1"]})).await;
    by(careful, &["agt_1"], None).call("desk.mail", json!({"n": 6})).await.unwrap();
    asked(&by(careful, &["agt_1", "agt_2"], None), "desk.mail", json!({"n": 7})).await;

    // "Always" for such a workflow is a yes to those agents, in this workflow only.
    let both = by(careful, &["agt_1", "agt_2"], None);
    let id = asked(&both, "desk.mail", json!({"n": 8})).await;
    approval::answer(&owner(&k), Answer { remember: Some(Remember::Tool), ..yes(&id) }).await.unwrap();
    both.call("desk.mail", json!({"n": 9})).await.unwrap();
    let saved = k.db().read(|c| policy::list(c, &ws)).unwrap().pop().unwrap();
    assert_eq!((saved.scope.agent_ids.len(), saved.scope.workflow_ids.len()), (2, 1));
    by(careful, &["agt_2"], None).call("desk.mail", json!({"n": 10})).await.unwrap();
    asked(&by(careful, &["agt_2", "agt_3"], None), "desk.mail", json!({"n": 10})).await;

    // A refusal about one of them holds for what they wrote.
    rule(&k, "deny", json!({"tools": ["desk.mail"], "agent_ids": ["agt_2"]})).await;
    assert_eq!(code(&by(all, &["agt_1", "agt_2"], None), "desk.mail", json!({"n": 11})).await, Code::Denied);
    by(all, &["agt_1"], None).call("desk.mail", json!({"n": 12})).await.unwrap();
}
