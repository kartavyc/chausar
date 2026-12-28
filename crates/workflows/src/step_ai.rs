//! A scheduled agent step uses the check-in resolver, never a chat preference.
//! A draft, even an old file containing this setting, is not permission to use it.
use crate::def::{Definition, Kind, Node, TriggerConfig};
use crate::engine::store::{self, Mode};
use crate::machines::RunState;
use crate::validate::{Problem, ProblemCode, Severity};
use crate::{expr, hands, library};
use chausar_kernel::check_in::{CheckInChoice, CheckInModel, StepAiRevision};
use chausar_kernel::rusqlite::{Connection, params};
use chausar_kernel::{Code, Ctx, Error, Result, Tx};
use serde_json::{Value, json};

pub(crate) fn configured(def: &Definition) -> bool {
    def.nodes.iter().any(|n| n.config.contains_key("step_ai"))
}

fn denied() -> Error {
    Error::new(Code::Denied, "Only the owner can change the AI for a workflow step.")
}

fn review() -> Error {
    Error::conflict("Review the AI settings and publish the workflow before running it.")
        .data(json!({"kind":"workflow_ai_review"}))
}

fn unavailable() -> Error {
    Error::conflict("The AI account, model or thinking level for this step is unavailable.")
        .recovery("Choose a connected account and a listed model, or follow the agent’s AI settings.")
}

pub(crate) fn selection(def: &Definition, node: &Node) -> Result<CheckInChoice> {
    let mut starts = def.nodes.iter().filter(|n| n.kind == Kind::Trigger).peekable();
    if node.kind != Kind::Agent
        || node.config.get("conversation_id").is_some_and(|v| !v.is_null())
        || starts.peek().is_none()
        || !starts.all(|n| matches!(n.config(), Ok(TriggerConfig::Schedule { .. })))
    {
        return Err(Error::invalid(
            "A separate AI needs an agent step outside a chat and only scheduled starts.",
        )
        .recovery("Remove the AI choice or check the workflow starts and chat settings."));
    }
    let pick: CheckInChoice =
        serde_json::from_value(node.config["step_ai"].clone()).map_err(|_| unavailable())?;
    if pick.provider_id.is_empty() && pick.model.is_empty() {
        return Err(
            Error::invalid("This step needs an account.").recovery("Choose an account in this workspace.")
        );
    }
    if [Some(&pick.provider_id), Some(&pick.model), pick.effort.as_ref()]
        .into_iter()
        .flatten()
        .any(|v| v.trim().is_empty() || expr::is_template(v))
    {
        return Err(unavailable());
    }
    Ok(pick)
}

pub(crate) fn editing(
    ctx: &Ctx,
    db: &Connection,
    id: Option<&str>,
    def: &Definition,
    origin: Option<&str>,
) -> Result<()> {
    if hands::read_it(ctx, true) && hands::package(origin).is_empty() {
        return Ok(());
    }
    if configured(def) {
        return Err(denied());
    }
    if let Some(id) = id {
        let w = library::get(db, ctx.workspace()?, id)?;
        if configured(&library::definition(db, id, w.version)?) {
            return Err(denied());
        }
    }
    Ok(())
}

// Only an owner can look up the workspace's connected accounts. A draft with
// a retired model must still be editable, and publication checks again under lock.
fn revision(ctx: &Ctx, db: &Connection, pick: &CheckInChoice) -> Result<String> {
    let check = ctx.k.ext::<StepAiRevision>().ok_or_else(unavailable)?;
    (check.0)(&ctx.k, db, ctx.workspace()?, pick).map_err(|_| unavailable())
}

fn proof(revisions: &Value) -> String {
    use sha2::{Digest, Sha256};
    hex::encode(Sha256::digest(revisions.to_string()))
}

pub(crate) fn problems(
    ctx: &Ctx,
    def: &Definition,
    live: Option<&str>,
    out: &mut Vec<Problem>,
) -> Result<Option<String>> {
    if !configured(def) || !hands::read_it(ctx, true) {
        return Ok(None);
    }
    ctx.read(|db| {
        let mut revisions = json!({});
        let seen = live.map(|id| bindings(db, ctx.workspace()?, id)).transpose()?;
        for n in def.nodes.iter().filter(|n| n.config.contains_key("step_ai")) {
            let Ok(pick) = selection(def, n) else { continue };
            let (severity, e) = match revision(ctx, db, &pick) {
                Err(e) => (Severity::Error, e),
                Ok(current) => {
                    revisions[n.id.as_str()] = json!(current);
                    if seen.as_ref().is_none_or(|v| v[n.id.as_str()] == current) {
                        continue;
                    }
                    (Severity::Warning, review())
                }
            };
            out.push(Problem {
                node: Some(n.id.clone()),
                field: Some("step_ai".into()),
                severity,
                code: ProblemCode::NotConnected,
                message: e.message,
                fix: e.recovery.unwrap_or_default(),
            });
        }
        Ok((!out.iter().any(|p| p.severity == Severity::Error)).then(|| proof(&revisions)))
    })
}

// All schedule starts for one version carry the same local bindings.
fn bindings(db: &Connection, ws: &str, id: &str) -> Result<Value> {
    let raw: Option<String> = db.query_row(
        "SELECT max(json_extract(config,'$._step_ai_reviewed')) FROM workflow_triggers
         WHERE workspace_id=? AND workflow_id=? AND on_kind='schedule'",
        [ws, id],
        |r| r.get(0),
    )?;
    Ok(raw.as_deref().map(serde_json::from_str).transpose()?.unwrap_or(Value::Null))
}

pub(crate) fn require_review(
    ctx: &Ctx,
    db: &Connection,
    id: &str,
    def: &Definition,
    read: bool,
) -> Result<()> {
    // Also protect switching a live step back to the agent's default.
    if configured(def) || !bindings(db, ctx.workspace()?, id)?.is_null() {
        if !hands::read_it(ctx, true) {
            return Err(denied());
        }
        if !read {
            return Err(review());
        }
    }
    Ok(())
}

/// Trigger installation serializes only typed settings and discards previous
/// marks. A file cannot supply this mark. A reviewed clock move preserves it.
pub(crate) fn bind(ctx: &Ctx, tx: &Tx, id: &str, def: &Definition, expected: Option<&str>) -> Result<()> {
    if !configured(def) {
        return Ok(());
    }
    let mut seen = json!({});
    for n in def.nodes.iter().filter(|n| n.config.contains_key("step_ai")) {
        seen[n.id.as_str()] = json!(revision(ctx, tx, &selection(def, n)?)?);
    }
    if expected != Some(proof(&seen).as_str()) {
        return Err(review());
    }
    tx.execute(
        "UPDATE workflow_triggers SET config=json_set(config,'$._step_ai_reviewed',json(?))
         WHERE workspace_id=? AND workflow_id=? AND on_kind='schedule' AND enabled=1",
        params![seen.to_string(), ctx.workspace()?, id],
    )?;
    Ok(())
}

fn reviewed(
    db: &Connection,
    ws: &str,
    workflow: Option<&str>,
    version: Option<u32>,
    hash: &str,
    start: Option<&str>,
) -> Result<()> {
    if !db.prepare_cached(
        "SELECT 1 FROM workflows w JOIN workflow_versions v ON v.workflow_id=w.id AND v.version=w.live_version
         JOIN workflow_triggers t ON t.workflow_id=w.id AND t.workspace_id=w.workspace_id
         WHERE w.workspace_id=? AND w.id=? AND w.state='live' AND v.version=? AND v.hash=?
           AND t.node_id=? AND t.on_kind='schedule' AND t.enabled=1
           AND json_type(t.config,'$._step_ai_reviewed')='object'"
    )?.exists(params![ws, workflow, version, hash, start])? {
        return Err(review());
    }
    Ok(())
}

/// Check before any preceding step can act, including a partial start or retry.
pub(crate) fn start(db: &Connection, n: &crate::engine::start::NewRun) -> Result<()> {
    if n.mode == Mode::Live && configured(&store::plan(db, &n.hash)?.def) {
        reviewed(
            db,
            &n.workspace_id,
            n.workflow_id.as_deref(),
            n.version,
            &n.hash,
            n.trigger_node.as_deref(),
        )?;
    }
    Ok(())
}

/// Called when the agent actually gets its first turn. Read only the exact
/// journalled step. A newer live version must never redirect queued work.
pub(crate) fn resolve(
    db: &Connection,
    ws: &str,
    workflow: &str,
    id: &str,
    tag: &str,
) -> Result<Option<CheckInModel>> {
    let run = store::run(db, id)?;
    if run.workspace_id != ws || run.workflow_id.as_deref() != Some(workflow) {
        return Err(review());
    }
    let plan = store::plan(db, &run.hash)?;
    let (step, iter) = tag.split_once('@').unwrap_or((tag, ""));
    let Some(n) = plan.def.node(step).filter(|n| n.kind == Kind::Agent && n.config.contains_key("step_ai"))
    else {
        return Ok(None);
    };
    if run.mode != Mode::Live
        || !matches!(run.state, RunState::Running | RunState::Waiting)
        || !db
            .prepare_cached(
                "SELECT 1 FROM workflow_steps WHERE workspace_id=? AND run_id=? AND node_id=? AND iter=?
            AND kind='agent' AND state IN ('running','waiting','ready')",
            )?
            .exists([ws, id, step, iter])?
    {
        return Err(review());
    }
    reviewed(db, ws, Some(workflow), run.version, &run.hash, run.trigger_node.as_deref())?;
    let seen = bindings(db, ws, workflow)?;
    let revision = seen[step].as_str().ok_or_else(review)?;
    Ok(Some(CheckInModel::ReviewedStep(selection(&plan.def, n)?, revision.to_string())))
}
