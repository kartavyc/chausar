//! What wakes a run up: timers, answers, apps that are back, events and runs that ended. Each one
//! reads the journal first and does nothing when its moment has passed.

use super::flow::{Flow, Signal};
use super::perform::{Turn, knock_after};
use super::store::{self, WaitKind};
use crate::compare;
use crate::def::Match;
use crate::machines::{RunState, StepState};
use chausar_kernel::event::{Event, NewEvent};
use chausar_kernel::job::{JobCtx, JobHandler, Outcome};
use chausar_kernel::{Actor, ById, Code, Error, Kernel, Result, Setup, Subscriber, Tx};
use serde::Deserialize;
use serde_json::{Map, Value, json};

const ME: &str = "system:workflows";

/// Work on a run in one transaction, then let it go as far as it can.
pub fn touch<T>(k: &Kernel, run_id: &str, f: impl FnOnce(&mut Flow) -> Result<T>) -> Result<T> {
    k.db().write_as(ME, |tx| touch_in(tx, run_id, f))
}
pub fn touch_in<T>(tx: &Tx, run_id: &str, f: impl FnOnce(&mut Flow) -> Result<T>) -> Result<T> {
    let mut flow = Flow::open(tx, run_id)?;
    let out = f(&mut flow)?;
    flow.pump()?;
    Ok(out)
}
/// Tell every step waiting for `key` to look again.
pub fn heard(k: &Kernel, key: &str) -> Result<()> {
    for id in waiting_for(k, key)? {
        k.db().write_as(ME, |tx| {
            let s = store::step(tx, &id)?;
            if s.wait.as_ref().is_none_or(|w| w.key != key) {
                return Ok(());
            }
            touch_in(tx, &s.run_id.clone(), |f| f.hear(s, Signal::Look))
        })?;
    }
    Ok(())
}
/// An agent at work for a step began to wait, or went on. The step stays as it is, but says what
/// the owner has to do.
pub async fn agent_asks(k: &Kernel, ws: &str, id: &str) -> Result<()> {
    let key = format!("agent_run:{id}");
    let steps = waiting_for(k, &key)?;
    if steps.is_empty() {
        return Ok(());
    }
    let house = k.ctx(Actor::system("workflows"), Some(ws));
    let run = match house.call("runs.get", json!({"id": id})).await {
        Err(e) if e.code == Code::NotFound => return Ok(()),
        r => r?,
    };
    let asks = run["waiting"].as_array().and_then(|l| l.iter().find(|w| for_owner(w)));
    let asks = asks.and_then(|w| w["title"].as_str()).map(str::to_string);
    k.db().write_as(ME, |tx| {
        for s in &steps {
            let mut s = store::step(tx, s)?;
            let run_id = s.run_id.clone();
            let Some(w) = s.wait.as_mut().filter(|w| w.key == key && w.asks != asks) else { continue };
            w.asks = asks.clone();
            store::put_step(tx, &s)?;
            tx.emit(NewEvent::new(ws, "workflow_steps", "asks", &s.id, json!({"run_id": run_id})))?;
        }
        Ok(())
    })
}
/// An AI that is used up until a known time goes on by itself.
fn for_owner(w: &Value) -> bool {
    match w["kind"].as_str().unwrap_or_default() {
        "approval" | "owner" | "connection" => true,
        "provider" => w["until"].is_null(),
        _ => false,
    }
}
fn waiting_for(k: &Kernel, key: &str) -> Result<Vec<String>> {
    k.db().read(|c| {
        let mut q = c.prepare_cached("SELECT id FROM workflow_steps WHERE wait_key=? AND state='waiting'")?;
        Ok(q.query_map([key], |r| r.get(0))?.collect::<chausar_kernel::rusqlite::Result<_>>()?)
    })
}
/// A run or step that is gone needs nothing more.
fn gone(r: Result<()>) -> Result<Outcome> {
    match r {
        Err(e) if e.code != Code::NotFound => Err(e),
        _ => Outcome::done(),
    }
}

struct Advance;
#[async_trait::async_trait]
impl JobHandler for Advance {
    async fn run(&self, job: JobCtx) -> Result<Outcome> {
        gone(touch(&job.k, &job.payload::<ById>()?.id, |_| Ok(())))
    }
}
struct Expire;
#[async_trait::async_trait]
impl JobHandler for Expire {
    async fn run(&self, job: JobCtx) -> Result<Outcome> {
        gone(touch(&job.k, &job.payload::<ById>()?.id, |f| f.expire()))
    }
}
struct Admit;
#[async_trait::async_trait]
impl JobHandler for Admit {
    async fn run(&self, job: JobCtx) -> Result<Outcome> {
        let id = job.payload::<ById>()?.id;
        job.k.db().write_as(ME, |tx| super::start::admit(tx, &id))?;
        Outcome::done()
    }
}
fn at_turn(k: &Kernel, t: &Turn, signal: Signal) -> Result<()> {
    k.db().write_as(ME, |tx| {
        let s = store::step(tx, &t.step_id)?;
        if s.turn != t.turn {
            return Ok(());
        }
        touch_in(tx, &s.run_id.clone(), |f| f.hear(s, signal))
    })
}
/// A moment has come: the end of a pause, a deadline, another try.
struct Wake;
#[async_trait::async_trait]
impl JobHandler for Wake {
    async fn run(&self, job: JobCtx) -> Result<Outcome> {
        gone(at_turn(&job.k, &job.payload()?, Signal::Timer))
    }
}
/// Waits in line for an app to come back. `Tx::wake_jobs("connection:…")` reaches it.
struct Knock;
#[async_trait::async_trait]
impl JobHandler for Knock {
    async fn run(&self, job: JobCtx) -> Result<Outcome> {
        let t: Turn = job.payload()?;
        let mut first = false;
        job.step("waiting", || {
            first = true;
            async { Ok(true) }
        })
        .await?;
        if first {
            let step = job.read(|c| store::step(c, &t.step_id));
            let Ok(s) = step else { return Outcome::done() };
            let Some(w) = s.wait.filter(|_| s.turn == t.turn && s.state == StepState::Waiting) else {
                return Outcome::done();
            };
            let knocks = w.data["knocks"].as_u64().unwrap_or(0);
            return Ok(Outcome::Wait { key: w.key, until: Some(job.k.now() + knock_after(knocks)) });
        }
        gone(at_turn(&job.k, &t, Signal::Look))
    }
}
/// A workflow started by a step has ended.
struct ChildEnded;
#[derive(Deserialize)]
struct Ended {
    step_id: String,
    run_id: String,
}
#[async_trait::async_trait]
impl JobHandler for ChildEnded {
    async fn run(&self, job: JobCtx) -> Result<Outcome> {
        let e: Ended = job.payload()?;
        gone(job.k.db().write_as(ME, |tx| {
            let child = store::run(tx, &e.run_id)?;
            let result = match child.state {
                RunState::Done => Ok(child.output.clone().unwrap_or(Value::Null)),
                RunState::Cancelled => {
                    Err(Error::new(Code::Cancelled, format!("\"{}\" was stopped.", child.title)))
                }
                RunState::Failed => {
                    Err(child.error.map_or_else(|| Error::internal("no reason kept"), |x| x.error))
                }
                _ => return Ok(()),
            };
            let s = store::step(tx, &e.step_id)?;
            if s.wait.as_ref().is_none_or(|w| w.key != format!("run:{}", e.run_id)) {
                return Ok(());
            }
            touch_in(tx, &s.run_id.clone(), |f| f.hear(s, Signal::Child(result)))
        }))
    }
}
/// The run stopped while an agent was working for it.
struct StopAgent;
#[async_trait::async_trait]
impl JobHandler for StopAgent {
    async fn run(&self, job: JobCtx) -> Result<Outcome> {
        let id = job.payload::<ById>()?.id;
        let house = job.k.ctx(Actor::system("workflows"), job.workspace_opt().as_deref());
        if !super::perform::agent_settled(&job.k, job.workspace()?, &id).await {
            house.call("runs.stop", json!({"id": id})).await?;
        }
        Outcome::done()
    }
}

pub fn register(s: &mut Setup) {
    s.job("workflows.step", super::perform::StepJob);
    s.job("workflows.advance", Advance);
    s.job("workflows.expire", Expire);
    s.job("workflows.admit", Admit);
    s.job("workflows.wake", Wake);
    s.job("workflows.knock", Knock);
    s.job("workflows.child", ChildEnded);
    s.job("workflows.stop_agent", StopAgent);
    s.subscribe("workflows", &[], Listener);
}

/// An event as triggers, waits and templates see it.
pub fn event_value(e: &Event) -> Value {
    json!({"topic": e.topic, "event": e.kind, "entity_id": e.entity_id, "data": e.data, "at": e.at})
}
/// What a filter on an event may look at: its data, then the event itself.
pub fn event_fields(e: &Event) -> Value {
    let mut v = e.data.as_object().cloned().unwrap_or_else(Map::new);
    for (k, x) in [("topic", &e.topic), ("event", &e.kind), ("entity_id", &e.entity_id)] {
        v.entry(k).or_insert_with(|| json!(x));
    }
    Value::Object(v)
}

/// Reader-only events cannot be copied into shared workflow jobs or results.
pub(crate) fn private_event(k: &Kernel, e: &Event) -> Result<bool> {
    // A one-time page permission covers only the local cell. Its audit and
    // refresh events may neither start a workflow nor satisfy a waiting step.
    if (e.topic == "objects" && e.kind == "updated" && e.data["page_field"] == true)
        || (e.topic == "dashboards" && e.kind == "field_access")
        || e.topic == "chat_follow_ups"
        || (e.topic == "conversations"
            && e.kind == "deleted"
            && (e.data["model_client"] == true || e.data["side_reader"].is_string()))
        || (e.topic == "messages"
            && (e.data["team_post"] == true
                || e.data["side_result"] == true
                || e.data["reader_update"] == true))
    {
        return Ok(true);
    }
    let Some(work) = k.ext::<chausar_server::ModelClientWork>() else { return Ok(false) };
    if (work.owns_event)(k, e)? {
        return Ok(true);
    }
    if !matches!(e.topic.as_str(), "messages" | "runs" | "usage") || e.data["conversation_id"].is_string() {
        return Ok(false);
    }
    // Replayed state changes can outlive their records. Reader access can resolve the chat
    // from the creation event. The shared workflow audience has no personal reader grant.
    let audience =
        Actor::Workflow { workflow_id: String::new(), run_id: String::new(), step: None, reach: None };
    k.db().read(|c| Ok(!k.reader_can_see(c, &audience, &e.entity_id)?))
}

struct Listener;
#[async_trait::async_trait]
impl Subscriber for Listener {
    async fn on_event(&self, k: &Kernel, e: &Event) -> Result<()> {
        if cfg!(debug_assertions) {
            let new = crate::events::surprises(e);
            if !new.is_empty() {
                tracing::warn!(
                    topic = e.topic,
                    event = e.kind,
                    ?new,
                    "workflows/src/events.rs does not list these"
                );
            }
        }
        let to = e.data.get("to").and_then(Value::as_str).unwrap_or_default();
        if e.topic == "runs" && e.kind == "state" {
            crate::ops::draft::heard(k, &e.entity_id)?;
        }
        match (e.topic.as_str(), e.kind.as_str()) {
            ("jobs", _) => return Ok(()),
            ("workflow_steps", _) => return live(k, e),
            ("approvals", "state") => {
                heard(k, &format!("approval:{}", e.entity_id))?;
                if to == "done" {
                    gone(k.db().write_as(ME, |tx| super::agent_approval::stop_late_agent(tx, &e.entity_id)))?;
                }
            }
            ("receipts", "state") => {
                heard(k, &format!("receipt:{}", e.entity_id))?;
                if !matches!(to, "sending" | "uncertain")
                    && let Some(ws) = &e.workspace_id
                {
                    // A signed echo of a newly opened issue can be waiting in
                    // another item's queue, even if the sending run was stopped.
                    let waiting = k.db().read(|db| {
                        let mut q = db.prepare_cached(
                            "SELECT DISTINCT workflow_id FROM workflow_runs WHERE workspace_id=?1
                             AND state='queued' AND options->>'$.github_receipt[0]'=?2
                             AND EXISTS (SELECT 1 FROM receipts WHERE id=?2 AND tool LIKE 'github.%')",
                        )?;
                        Ok(q.query_map([ws, &e.entity_id], |r| r.get::<_, String>(0))?
                            .collect::<chausar_kernel::rusqlite::Result<Vec<_>>>()?)
                    })?;
                    for id in waiting {
                        k.db().write_as(ME, |tx| {
                            tx.enqueue(
                                chausar_kernel::NewJob::new(ws, "workflows.admit", json!({"id":id}))
                                    .attempts(10),
                            )
                        })?;
                    }
                }
            }
            ("runs", "state") if !matches!(to, "queued" | "working" | "waiting" | "checking") => {
                heard(k, &format!("agent_run:{}", e.entity_id))?;
            }
            ("runs", "state") => {
                if let Some(ws) = &e.workspace_id {
                    agent_asks(k, ws, &e.entity_id).await?;
                }
            }
            _ => {}
        }
        if private_event(k, e)? {
            return Ok(());
        }
        let shared = k.shared_event(e)?;
        awaited(k, &shared)?;
        crate::trigger::on_shared_event(k, &shared)
    }
}
/// Steps waiting for something to happen.
fn awaited(k: &Kernel, e: &Event) -> Result<()> {
    let ids = waiting_for(k, &format!("event:{}", e.topic))?;
    if ids.is_empty() {
        return Ok(());
    }
    let fields = event_fields(e);
    for id in ids {
        let r = k.db().write_as(ME, |tx| {
            let s = store::step(tx, &id)?;
            let Some(w) = s.wait.as_ref().filter(|w| w.kind == WaitKind::Event) else { return Ok(()) };
            let run = store::run(tx, &s.run_id)?;
            let want = |key: &str| w.data[key].as_str().map(str::to_string);
            let filter: Vec<Match> = serde_json::from_value(w.data["where"].clone()).unwrap_or_default();
            let fits = e.workspace_id.as_ref() == Some(&run.workspace_id)
                && want("event").is_none_or(|x| x == e.kind)
                && want("entity_id").is_none_or(|x| x == e.entity_id)
                && compare::matches(&filter, &fields, tx.now);
            if !fits {
                return Ok(());
            }
            touch_in(tx, &run.id, |f| f.hear(s, Signal::Event(event_value(e))))
        });
        gone(r)?;
    }
    Ok(())
}
/// Show a step's new state to whoever is watching the run.
fn live(k: &Kernel, e: &Event) -> Result<()> {
    if !matches!(e.kind.as_str(), "state" | "asks") {
        return Ok(());
    }
    let s = match k.db().read(|c| store::step(c, &e.entity_id)) {
        Ok(s) => s,
        Err(e) if e.code == Code::NotFound => return Ok(()),
        Err(e) => return Err(e),
    };
    let data = json!({
        "step_id": s.id, "node_id": s.node_id, "iter": s.iter, "state": s.state, "ports": s.ports,
        "wait": s.wait.map(|w| json!({"kind": w.kind, "because": w.because, "asks": w.asks, "until": w.until})), "progress": s.progress,
    });
    k.signal(e.workspace_id.as_deref(), &s.run_id, "step", data);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn page_review_refreshes_never_reach_triggers_or_waiting_steps() {
        let k = chausar_kernel::testkit::kernel(vec![]).await;
        let mut event = Event {
            seq: 1,
            workspace_id: Some(chausar_kernel::testkit::first_workspace(&k)),
            topic: "objects".into(),
            kind: "updated".into(),
            entity_id: "parcel".into(),
            data: json!({"source":"page:foo"}),
            actor: "person:tablet".into(),
            at: k.now(),
        };
        // Free-form source text in an ordinary update cannot suppress a workflow.
        assert!(!private_event(&k, &event).unwrap());
        event.data["page_field"] = json!(true);
        assert!(private_event(&k, &event).unwrap());
        event.topic = "dashboards".into();
        event.kind = "field_access".into();
        event.data = json!({});
        assert!(private_event(&k, &event).unwrap());
    }
}
