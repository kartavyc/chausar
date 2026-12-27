//! Making one part through the operation that owns it, finding it again after a crash, taking it
//! back, and stopping or letting go on what starts by itself.

use super::parts::{Kind, Make, Step, named};
use super::{Activation, Made};
use crate::plan::{body, week};
use chausar_kernel::{Code, Ctx, Error, Result};
use serde_json::{Value, json};

/// Written on everything that is made, so that what a crash left behind is found and not made twice.
fn origin(a: &Activation, s: &Step) -> String {
    format!("plan:{}:{}", a.id, s.key)
}
fn id_of(v: &Value) -> Result<String> {
    v["id"].as_str().map(str::to_string).ok_or_else(|| Error::internal("a part was made without an id"))
}
/// The id of an agent of the plan, or of the lead.
async fn agent(c: &Ctx, made: &[Made], who: Option<&str>) -> Result<String> {
    let lead = async || id_of(&c.call("agents.lead", json!({})).await?);
    match who.filter(|w| !w.eq_ignore_ascii_case("chausar")) {
        None => lead().await,
        Some(w) => {
            let key = super::parts::key("agent", w);
            made.iter().find(|m| m.key == key).map(|m| m.id.clone()).ok_or_else(|| {
                Error::conflict(format!("{w} is no longer there, so nobody would do its work."))
            })
        }
    }
}

/// What an earlier try already made, if it got that far.
async fn found(c: &Ctx, a: &Activation, s: &Step) -> Result<Option<String>> {
    let mark = origin(a, s);
    let by_mark = |v: &Value| -> Option<String> {
        v.as_array()?.iter().find(|x| x["origin"] == json!(mark))?["id"].as_str().map(str::to_string)
    };
    Ok(match &s.make {
        Make::Agent(_) => by_mark(&c.call("agents.list", json!({})).await?),
        Make::Workflow(_) => by_mark(&c.call("workflows.list", json!({})).await?),
        Make::Routine(_) => by_mark(&c.call("routines.list", json!({})).await?),
        Make::Task(_) | Make::FirstTask(_) => by_mark(&c.call("tasks.list", json!({ "limit": 500 })).await?),
        // A dashboard keeps no origin: the one with this name, made since we began.
        Make::Dashboard(d) => {
            let all = c.call("dashboards.list", json!({})).await?;
            let ours = |x: &&Value| {
                x["title"] == json!(d.title.trim()) && x["created_at"].as_i64() >= Some(a.created_at)
            };
            all.as_array().into_iter().flatten().find(ours).and_then(|x| x["id"].as_str().map(str::to_string))
        }
        Make::Playbook { id, .. } => {
            let all = c.call("playbooks.installed", json!({})).await?;
            let it = all["installations"]
                .as_array()
                .into_iter()
                .flatten()
                .find(|x| x["playbook"] == json!(id) && x["state"] != "removed");
            let Some(it) = it else { return Ok(None) };
            let installation = it["installation"].as_str().unwrap_or_default().to_string();
            if matches!(it["state"].as_str(), Some("installing" | "failed")) {
                whole(&c.call("playbooks.resume", json!({ "installation": installation })).await?)?;
            }
            Some(installation)
        }
    })
}
/// A playbook that got stuck half-way is not there.
fn whole(v: &Value) -> Result<()> {
    match v["state"].as_str() {
        Some("installing" | "failed") => Err(Error::conflict(
            v["error"]
                .as_str()
                .map_or_else(|| "The playbook could not be added.".to_string(), str::to_string),
        )),
        _ => Ok(()),
    }
}

/// Make it, or find it made. Nothing made here starts yet.
pub async fn make(c: &Ctx, a: &Activation, s: &Step, made: &[Made]) -> Result<String> {
    if let Some(id) = found(c, a, s).await? {
        return Ok(id);
    }
    let origin = origin(a, s);
    match &s.make {
        Make::Playbook { path, answers, fingerprint, .. } => {
            let v = c
                .call(
                    "playbooks.install",
                    json!({ "path": path, "answers": answers, "fingerprint": fingerprint }),
                )
                .await?;
            whole(&v)?;
            v["installation"]
                .as_str()
                .map(str::to_string)
                .ok_or_else(|| Error::internal("no installation id"))
        }
        Make::Agent(p) => {
            let mut i = super::read::agent_input(p);
            i["origin"] = json!(origin);
            id_of(&c.call("agents.create", i).await?)
        }
        Make::Dashboard(p) => {
            let all = c.call("dashboards.templates", json!({})).await?;
            let t = all.as_array().into_iter().flatten().find(|t| t["id"] == json!(p.template));
            let t = t.ok_or_else(|| Error::not_found("template", &p.template))?;
            let i = json!({ "title": p.title.trim(), "pages": t["doc"]["pages"] });
            id_of(&c.call("dashboards.save", i).await?)
        }
        Make::Workflow(p) => {
            let lead = agent(c, made, None).await?;
            let put = |n: &str| {
                if n.eq_ignore_ascii_case("chausar") {
                    return Some(lead.clone());
                }
                let key = super::parts::key("agent", n);
                made.iter().find(|m| m.key == key).map(|m| m.id.clone())
            };
            let def = named(&Value::Object(p.definition.clone()), &put);
            let i = json!({ "title": p.title.trim(), "description": p.does, "definition": def, "origin": origin });
            id_of(&c.call("workflows.save", i).await?)
        }
        Make::Routine(p) => {
            let who = agent(c, made, p.agent.as_deref()).await?;
            let i = json!({
                "title": p.title.trim(), "schedule": { "cron": p.cron }, "do": { "prompt": p.asks, "agent_id": who },
                "paused": true, "origin": origin,
            });
            id_of(&c.call("routines.save", i).await?)
        }
        // On the board without anybody on it: `begin` gives it to its agent when all else is there.
        Make::FirstTask(p) => {
            let i = json!({ "title": p.title.trim(), "brief": p.brief, "outcome": p.outcome, "priority": 1, "origin": origin });
            id_of(&c.call("tasks.create", i).await?)
        }
        Make::Task(p) => {
            let due = match p.by.as_deref().and_then(body::day) {
                Some(d) => Some(week::evening(c, d)?),
                None => None,
            };
            let mut i = json!({ "title": p.title.trim(), "brief": p.brief, "due_at": due, "origin": origin });
            if p.who != "you" {
                i["agent_id"] = json!(agent(c, made, Some(&p.who)).await?);
                // Its agent starts when the first piece of work is done.
                let first = made.iter().find(|m| m.kind == Kind::FirstTask);
                i["depends_on"] = json!(first.map(|m| vec![m.id.clone()]).unwrap_or_default());
            }
            id_of(&c.call("tasks.create", i).await?)
        }
    }
}

/// Somebody was at it between the yes and now: what was read is not what would start.
fn changed(s: &Step) -> Error {
    Error::conflict(format!("\"{}\" was changed while the plan was being switched on.", s.title))
        .recovery("Look at the list again.")
}
/// Everything is there: what the person said yes to starts now, and only if it is still that. Doing
/// it twice changes nothing.
pub async fn begin(c: &Ctx, steps: &[Step], made: &[Made]) -> Result<()> {
    for s in steps {
        let Some(m) = made.iter().find(|m| m.key == s.key) else { continue };
        match &s.make {
            Make::Routine(p) => {
                let now = c.call("routines.get", json!({ "id": m.id })).await?;
                if now["state"] != "paused" {
                    continue;
                }
                let who = agent(c, made, p.agent.as_deref()).await?;
                let same = now["do"] == json!({ "prompt": p.asks, "agent_id": who })
                    && now["schedule"]["cron"] == json!(p.cron)
                    && now["check"].is_null();
                if !same {
                    return Err(changed(s));
                }
                turn(c, m, true, now["hash"].as_str()).await?;
            }
            Make::FirstTask(p) => {
                // Only one that nobody has begun, so that a second time starts nothing twice.
                let t = c.call("tasks.get", json!({ "id": m.id })).await?;
                if t["state"] == "todo" {
                    let is = |k: &str, v: &str| t[k].as_str().unwrap_or_default().trim() == v.trim();
                    if !is("title", &p.title) || !is("brief", &p.brief) || !is("outcome", &p.outcome) {
                        return Err(changed(s));
                    }
                    let who = agent(c, made, p.agent.as_deref()).await?;
                    c.call("tasks.update", json!({ "id": m.id, "agent_id": who, "event": "start" })).await?;
                }
            }
            _ => {}
        }
    }
    Ok(())
}

/// Let it go on, or stop it. Only what starts by itself is touched. A routine goes on only as it
/// was read (`hash`).
pub async fn turn(c: &Ctx, m: &Made, on: bool, hash: Option<&str>) -> Result<()> {
    let r = match m.kind {
        Kind::Routine if on => c.call("routines.resume", json!({ "id": m.id, "hash": hash })).await,
        Kind::Routine => c.call("routines.pause", json!({ "id": m.id })).await,
        Kind::Agent if on => c.call("agents.resume", json!({ "id": m.id })).await,
        Kind::Agent => c.call("agents.pause", json!({ "id": m.id })).await,
        // A playbook is switched on at its own place, where its powers are shown.
        Kind::Playbook if !on => c.call("playbooks.pause", json!({ "installation": m.id })).await,
        _ => return Ok(()),
    };
    match r {
        Ok(_) => Ok(()),
        // Gone, or as it should be already.
        Err(e) if matches!(e.code, Code::NotFound | Code::NotAllowedNow) => Ok(()),
        Err(e) => Err(e),
    }
}

/// Take back what was made. Nobody has used it yet.
pub async fn undo(c: &Ctx, m: &Made) -> Result<()> {
    let r = match m.kind {
        Kind::Agent => c.call("agents.remove", json!({ "id": m.id })).await,
        Kind::Dashboard => c.call("dashboards.archive", json!({ "id": m.id })).await,
        Kind::Routine => c.call("routines.remove", json!({ "id": m.id })).await,
        Kind::Playbook => match c.call("playbooks.remove", json!({ "installation": m.id })).await {
            Ok(v) if v["error"].is_string() => Err(Error::conflict(v["error"].as_str().unwrap_or_default())),
            other => other,
        },
        Kind::Workflow => {
            let _ = c.call("workflows.archive", json!({ "id": m.id })).await;
            c.call("workflows.remove", json!({ "id": m.id })).await
        }
        Kind::Task | Kind::FirstTask => {
            c.call("tasks.update", json!({ "id": m.id, "event": "cancel" })).await
        }
    };
    match r {
        Ok(_) => Ok(()),
        Err(e) if e.code == Code::NotFound => Ok(()),
        Err(e) => Err(e),
    }
}
