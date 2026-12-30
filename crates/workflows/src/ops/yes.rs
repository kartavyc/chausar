//! What a person reads before a yes to a routine, a workflow, a run or a web call: read from what is
//! there and would run, never from what the asking agent says about it.

use super::library::{WorkflowPublish, meant, starts, step_lines};
use super::runs::WorkflowStart;
use crate::def::{CatchUp, Definition};
use crate::diff::diff;
use crate::engine::agent_review::{self, Review};
use crate::engine::store;
use crate::http::{WebCall, address};
use crate::library;
use crate::machines::{RoutineEvent, RoutineState};
use crate::routines::{OnlyIf, Routine, RoutineAction, RoutineBody, RoutineSave};
use crate::validate::Catalog;
use chausar_kernel::rusqlite::Connection;
use chausar_kernel::shown::{Shown, compared, ids_in};
use chausar_kernel::{Ctx, Error, Result, op::parse};
use serde_json::{Value, json};

/// Every id in a text becomes the name of what it stands for: an id tells a person nothing. One
/// that names nothing here stays as it is.
fn named(ctx: &Ctx, c: &Connection, from: &Value, text: String) -> Result<String> {
    let ws = ctx.workspace()?;
    let mut out = text;
    for id in ids_in(from) {
        if let Some(name) = ctx.k.stamp(c, ws, &id)?.and_then(|s| s.name) {
            out = out.replace(&id, &format!("\"{name}\""));
        }
    }
    Ok(out)
}
/// What a yes to something that runs does not cover.
fn still_asks() -> Shown {
    Shown::new(
        "Still asks you",
        "Before it sends, publishes, deletes, pays or changes what Chausar may do, unless a standing permission covers that.",
    )
}

// ---- routines -----------------------------------------------------------------------------------

/// When it runs, what it looks at first, who does what with which words.
async fn routine(ctx: &Ctx, title: &str, b: &RoutineBody) -> Result<Vec<Shown>> {
    let mut out = vec![Shown::new("Routine", title.trim()), Shown::new("When", b.schedule.review())];
    out.extend(b.deadline_line());
    out.extend(b.limit_line());
    out.push(match b.catch_up {
        CatchUp::Once | CatchUp::Each => {
            Shown::new("Missed times", "If times pass while Chausar is closed, it runs once when it opens.")
        }
        CatchUp::Skip => Shown::new("Missed times", "Times that pass while Chausar is closed are left out."),
    });
    if b.event_watch().is_some() {
        out.extend(
            ctx.read(|db| Ok(crate::routines::mcp_events::lines(ctx, db, b)))?
                .into_iter()
                .filter(|line| line.starts_with("It checks MCP connection "))
                .map(|line| Shown::new("It first looks", line)),
        );
    } else if let Some(k) = &b.check {
        out.extend(k.script_line());
    }
    if let Some(k) = b.check.as_ref().filter(|k| k.reads() || k.script.is_none() && k.mcp_event.is_none()) {
        let (op, input) = k.call()?;
        let what = ctx.k.ops().get(&op).map_or(op.clone(), |o| o.spec.title.clone());
        let with = input.as_object().map(crate::expr::listed).filter(|w| !w.is_empty());
        let looks = with.map_or_else(|| what.clone(), |w| format!("{what}: {w}"));
        out.push(Shown::new("It first looks", looks));
        out.extend(b.date_review());
        out.push(match k.only_if {
            _ if k.script.is_some() => Shown::new("It goes on only when", "The script says so"),
            OnlyIf::Changed => Shown::new("It goes on only when", "The answer is not the same as last time"),
            OnlyIf::NotEmpty => Shown::new("It goes on only when", "It finds something"),
            OnlyIf::Matches => Shown::new("It goes on only when", json!(k.filter).to_string()),
        });
    }
    let ws = ctx.workspace()?.to_string();
    let name = |id: &str, what: &str| -> Result<String> {
        let found = ctx.read(|c| ctx.k.stamp(c, &ws, id))?.and_then(|s| s.name);
        found.ok_or_else(|| Error::not_found(what, id))
    };
    match &b.action {
        RoutineAction::Agent { prompt, agent_id, conversation_id, choice } => {
            out.push(match agent_id {
                Some(a) => Shown::new("Who does it", name(a, "agent")?),
                None => Shown::new("Who does it", "The lead agent"),
            });
            out.push(Shown::new("What it is asked", prompt.trim()));
            if let Some(choice) = choice {
                out.push(crate::routines::ai::shown(choice));
            }
            if let Some(id) = conversation_id {
                out.push(match name(id, "conversation") {
                    Ok(place) => Shown::new("Reports in", place),
                    Err(_) => Shown::new("Reports in", "A conversation without a name"),
                });
            } else {
                out.push(Shown::new("Reports in", "A separate conversation for each run"));
            }
        }
        RoutineAction::Workflow { workflow_id, input } => {
            out.push(Shown::new("Runs the workflow", name(workflow_id, "workflow")?));
            if !input.is_empty() {
                out.push(Shown::new("With", crate::expr::listed(input)));
            }
            let live = ctx.read(|c| {
                let w = library::get(c, &ws, workflow_id)?;
                let def = w.live_version.map(|v| library::definition(c, &w.id, v)).transpose()?;
                def.map(|d| named(ctx, c, &json!(d), step_lines(&d).join("\n"))).transpose()
            })?;
            out.push(match live {
                Some(steps) => Shown::new("Its steps now", steps),
                None => Shown::new(
                    "Its steps now",
                    "It is not live yet. What it does is asked when it is published.",
                ),
            });
        }
        // What the operation itself would show, as if it were asked for on its own.
        RoutineAction::Operation { op, input } => {
            let o = ctx.k.ops().get(op).ok_or_else(|| Error::not_found("operation", op))?;
            out.push(Shown::new("What it does", format!("{} ({op})", o.spec.title)));
            out.extend(o.try_shown(ctx, &Value::Object(input.clone())).await?);
        }
    }
    out.push(match b.quiet {
        true => Shown::new("Tells you", "Only when there is something to say"),
        false => Shown::new("Tells you", "Every time"),
    });
    Ok(out)
}
fn by_itself(body: &RoutineBody) -> Shown {
    if body.ends_at.is_some() {
        return Shown::new("After your yes", "It runs by itself until it ends or you switch it off.");
    }
    Shown::new("After your yes", "It runs by itself from now on, until it is switched off.")
}

fn pause() -> Shown {
    Shown::new("After your yes", "Scheduled runs stop until the routine is switched on again.")
}

pub fn stop(r: &Routine, event: RoutineEvent) -> Vec<Shown> {
    // Stopping it does not run the action. It may itself refer to this routine.
    let after = if event == RoutineEvent::Remove {
        Shown::new("After your yes", "It stops and leaves the list. Its history is kept.")
    } else {
        pause()
    };
    vec![Shown::new("Routine", &r.title), Shown::new("When", r.body.schedule.review()), after]
}

pub async fn save(ctx: Ctx, v: Value) -> Result<Vec<Shown>> {
    let i: RoutineSave = parse(v)?;
    let mut out = routine(&ctx, &i.title, &i.body).await?;
    let mut already_paused = false;
    if let Some(id) = &i.id {
        let was = found(&ctx, &json!({ "id": id })).await?;
        already_paused = was.state == RoutineState::Paused;
        // What it was made with may be gone by now: then all of it is said as it will be.
        if let Ok(was) = routine(&ctx, &was.title, &was.body).await {
            out = compared(&was, out);
        }
    }
    if i.paused && i.id.is_some() && !already_paused {
        out.push(pause());
    } else if already_paused || i.paused {
        out.push(Shown::new("After your yes", "It stays switched off until somebody switches it on."));
    } else {
        out.extend([by_itself(&i.body), still_asks()]);
    }
    Ok(out)
}
pub async fn resume(ctx: Ctx, v: Value) -> Result<Vec<Shown>> {
    let r = found(&ctx, &v).await?;
    let mut out = routine(&ctx, &r.title, &r.body).await?;
    out.extend([by_itself(&r.body), still_asks()]);
    Ok(out)
}
pub async fn run_now(ctx: Ctx, v: Value) -> Result<Vec<Shown>> {
    let r = found(&ctx, &v).await?;
    let mut out = routine(&ctx, &r.title, &r.body).await?;
    out.retain(|s| !matches!(s.label.as_str(), "When" | "Missed times" | "Account usage limit"));
    out.push(Shown::new(
        "After your yes",
        "It runs once, now, whatever it finds first. Its next time stays the same.",
    ));
    out.push(still_asks());
    Ok(out)
}
async fn found(ctx: &Ctx, v: &Value) -> Result<Routine> {
    super::routines::find(ctx, v).await
}

// ---- workflows ----------------------------------------------------------------------------------

/// What sets it off, and every step with its settings.
async fn starts_and_steps(ctx: &Ctx, def: &Definition) -> Result<(Shown, Shown)> {
    let cat = Catalog::load(ctx).await?;
    let whole = json!(def);
    let words = |t: String| ctx.read(|c| named(ctx, c, &whole, t));
    let steps = step_lines(def);
    let steps = match steps.is_empty() {
        true => Shown::new("Its steps", "It does nothing."),
        false => Shown::new("Its steps", words(steps.join("\n"))?),
    };
    Ok((Shown::new("It starts", words(starts(def, Some(&cat)).join("\n"))?), steps))
}
pub async fn publish(ctx: Ctx, v: Value) -> Result<Vec<Shown>> {
    let i: WorkflowPublish = parse(v)?;
    let ws = ctx.workspace()?.to_string();
    let (w, version, def, by, live) = ctx.read(|c| {
        let (w, version, hash) = meant(c, &ws, &i)?;
        let by = library::version_author(c, &w.id, version)?;
        // "agent:agt_..." is the agent by its name.
        let by = named(&ctx, c, &json!(by.rsplit(':').next()), by.clone())?;
        let live = w.live_version.filter(|l| *l != version);
        let live = live.map(|l| library::definition(c, &w.id, l)).transpose()?;
        Ok((w, version, store::definition(c, &hash)?, by, live))
    })?;
    let (begins, steps) = starts_and_steps(&ctx, &def).await?;
    let mut out = vec![
        Shown::new("Workflow", w.title),
        Shown::new("Version", version.to_string()),
        Shown::new("Last changed by", by),
        begins,
        steps,
    ];
    if let Some(old) = live {
        let lines: Vec<String> = diff(&old, &def).into_iter().map(|c| c.text).collect();
        out.push(Shown::new("Changed since the version that is live", lines.join("\n")));
    }
    out.push(Shown::new("After your yes", "It runs by itself from now on, until it is paused."));
    out.push(still_asks());
    Ok(out)
}
pub async fn run(ctx: Ctx, v: Value) -> Result<Vec<Shown>> {
    let i: WorkflowStart = parse(v)?;
    let ws = ctx.workspace()?.to_string();
    let (title, def) = ctx.read(|c| {
        let w = i.id.as_deref().map(|id| library::get(c, &ws, id)).transpose()?;
        let title = match &w {
            Some(w) => Shown::new("Workflow", w.title.clone()),
            None => Shown::new("Workflow", "A trial of unsaved steps"),
        };
        let def = match (&i.definition, &w) {
            (Some(d), _) => d.clone(),
            (None, Some(w)) => {
                let live = if i.dry_run { None } else { w.live_version };
                library::definition(c, &w.id, i.version.or(live).unwrap_or(w.version))?
            }
            (None, None) => return Err(Error::invalid("Say which workflow to run.")),
        };
        Ok((title, def))
    })?;
    let mut out = vec![title];
    if !i.input.is_empty() {
        let whole = Value::Object(i.input.clone());
        out.push(Shown::new("With", ctx.read(|c| named(&ctx, c, &whole, crate::expr::listed(&i.input)))?));
    }
    let label = |id: &String| def.node(id).map_or(id.clone(), |n| n.label().to_string());
    out.extend(i.from_node.as_ref().map(|n| Shown::new("Begins at", label(n))));
    out.extend(i.until_node.as_ref().map(|n| Shown::new("Stops after", label(n))));
    out.push(starts_and_steps(&ctx, &def).await?.1);
    if i.dry_run {
        out.push(Shown::new("After your yes", "It is only tried: nothing is sent or changed."));
    } else {
        out.push(Shown::new("After your yes", "It runs once, now."));
        out.push(still_asks());
    }
    Ok(out)
}
pub async fn retry(ctx: Ctx, v: Value) -> Result<Vec<Shown>> {
    let ws = ctx.workspace()?.to_string();
    let (r, def) = ctx.read(|c| {
        let r = super::runs::mine(c, &ws, v["id"].as_str().unwrap_or_default())?;
        if let Review::Pending(pending) = agent_review::status(c, &r)? {
            return Err(pending.error());
        }
        let def = store::definition(c, &r.hash)?;
        Ok((r, def))
    })?;
    let mut out = vec![Shown::new("Run", r.title)];
    if let Some(e) = r.error {
        let at = e.node_id.as_deref().and_then(|n| def.node(n)).map(|n| n.label().to_string());
        out.extend(at.map(|a| Shown::new("Goes on at", a)));
        out.push(Shown::new("It had stopped because", e.error.message));
    }
    out.push(starts_and_steps(&ctx, &def).await?.1);
    out.push(Shown::new(
        "After your yes",
        "It goes on at the step that failed. Finished steps are not repeated.",
    ));
    out.push(still_asks());
    Ok(out)
}

// ---- web calls ----------------------------------------------------------------------------------

pub async fn web(_: Ctx, v: Value) -> Result<Vec<Shown>> {
    let i: WebCall = parse(v)?;
    let url = address(&i)?;
    let mut out = vec![
        Shown::new("To", url.host_str().unwrap_or_default()),
        Shown::new("Address", url.as_str()),
        Shown::new("How", json!(i.method).as_str().unwrap_or_default().to_string()),
    ];
    if !i.headers.is_empty() {
        out.push(Shown::new("Headers", crate::expr::listed(&i.headers)));
    }
    if !i.secrets.is_empty() {
        let saved = i.secrets.iter().map(|(k, v)| format!("{k}: {}", crate::expr::text(v)));
        out.push(Shown::new("Saved secrets", saved.collect::<Vec<_>>().join(", ")));
    }
    let body = crate::expr::text(&i.body);
    if !body.is_empty() {
        out.push(Shown::new("What it sends", body));
    }
    Ok(out)
}
