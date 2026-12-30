//! A script from the workspace that decides whether a routine has anything to do.
//!
//! The script is a plain JavaScript file. It runs in the same closed room as a workflow's code step,
//! so it has no files, network, timers, imports or way back into Chausar: all it knows is `input`.
//! What it may be given is read beforehand by the engine, with the read-only gate of every other
//! check. It answers `{ wake: true }` or `{ wake: false }`. Anything else counts as a failure, and a
//! failure never starts the work.
//!
//! It runs only as the owner approved it. The approval names the exact bytes of the file and the
//! whole check, so another file, another edit or another thing to read each need a new look. It is
//! kept sealed on this engine and does not travel with a copied or moved workspace.

use super::{OnlyIf, Routine, RoutineCheck, checker, get, script_access, tick};
use crate::code;
use crate::machines::{RoutineEvent, RoutineState};
use chausar_kernel::event::NewEvent;
use chausar_kernel::rusqlite::Connection;
use chausar_kernel::shown::Shown;
use chausar_kernel::vault::Vault;
use chausar_kernel::{ById, Code, Ctx, Effect, Error, Kernel, Ms, Op, Result, Secret, Setup, Tx};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use sha2::{Digest, Sha256};

const READ: &str = "files.read";
/// A decision is a few lines. More than this is hard to review.
const SCRIPT: usize = 64 * 1024;
/// What a script may hand to the work it starts.
const RESULT: usize = 64 * 1024;
const PATH: usize = 1024;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(rename = "RoutineScript")]
pub struct Script {
    /// A `.js` file in the workspace's files. It decides with `return { wake: true, result? }`.
    pub path: String,
}

/// The owner's yes to one script in one check. `sha256` is of the file, `check` of everything the
/// check does.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(super) struct Approval {
    workspace: String,
    check: String,
    sha256: String,
    by: String,
    at: Ms,
    #[serde(default)]
    revision: String,
}

impl Approval {
    pub(super) fn fingerprint(&self) -> Result<String> {
        Ok(sha(&serde_json::to_vec(self)?))
    }
}

pub(super) struct Decision {
    pub approval: Approval,
    pub binding: Option<chausar_server::script_access::Binding>,
}

pub(super) fn check_queued(k: &Kernel, tx: &Tx, r: &Routine, expected: &str) -> Result<()> {
    let current = approved(r, parse(k.vault().get_in(tx, &key(&r.id))?))?;
    if current.fingerprint()? != expected {
        return Err(changed());
    }
    Ok(())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
#[schemars(rename = "RoutineScriptState")]
pub enum ScriptState {
    /// Nobody approved it, or the approval was withdrawn.
    Unreviewed,
    /// The file or the check is not what was approved.
    Changed,
    Approved,
}
/// The script as it is in the file now, for the owner to read.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[schemars(rename = "RoutineScriptReview")]
pub struct ScriptReview {
    pub path: String,
    pub text: String,
    /// Send it back when approving, so the yes is for this text.
    pub sha256: String,
    /// Revision of the routine this was read for.
    pub revision: String,
    pub state: ScriptState,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub approved_at: Option<Ms>,
    /// What the script is given, in words. Empty when it is given only the time.
    pub reads: Vec<String>,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(rename = "RoutineScriptApprove")]
pub struct ScriptApprove {
    pub id: String,
    /// `revision` of the review that was read.
    pub expected: String,
    /// `sha256` of the review that was read.
    pub sha256: String,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(rename = "RoutineScriptWithdraw")]
pub struct ScriptWithdraw {
    pub id: String,
    pub expected: String,
}

fn key(id: &str) -> String {
    format!("routine:{id}:script_check")
}
fn sha(bytes: &[u8]) -> String {
    hex::encode(Sha256::digest(bytes))
}
fn unreviewed() -> Error {
    Error::conflict("The check script is not approved.")
        .recovery("Open the routine, read the script and approve it.")
}
fn changed() -> Error {
    Error::conflict("The check script changed since it was approved.")
        .recovery("Open the routine, read the script again and approve it.")
}

impl RoutineCheck {
    /// Whether the engine reads something for the script. Without it the script knows only the time.
    pub(crate) fn reads(&self) -> bool {
        self.query.is_some() || self.op.is_some()
    }
    fn fingerprint(&self) -> Result<String> {
        Ok(sha(serde_json::to_string(self)?.as_bytes()))
    }
    pub(crate) fn script_line(&self) -> Option<Shown> {
        // Both routine summaries and owner approvals use this decision line.
        let Some(script) = &self.script else { return self.tracking_line() };
        let path = script.path.trim();
        Some(Shown::new(
            "Decided by a script",
            format!("The script {path} decides whether to go on. It has no files, network or accounts."),
        ))
    }
}
impl super::RoutineBody {
    pub(crate) fn script(&self) -> Option<&Script> {
        self.check.as_ref()?.script.as_ref()
    }
}

/// The shape of the check. What it reads is judged where every other check is.
pub(super) fn validate(check: &RoutineCheck, script: &Script) -> Result<()> {
    let path = script.path.trim();
    if path.len() > PATH || path.chars().any(char::is_control) || !path.to_ascii_lowercase().ends_with(".js")
    {
        return Err(Error::invalid("Choose a JavaScript file from this workspace.")
            .recovery("Its name ends in .js, such as Scripts/check.js."));
    }
    if check.only_if != OnlyIf::Changed || !check.filter.is_empty() {
        return Err(Error::invalid("The script decides alone. Remove the other conditions."));
    }
    if !check.reads()
        && (!check.input.is_empty() || !check.relative_dates.is_empty() || check.look_at.is_some())
    {
        return Err(Error::invalid("Choose what the script is given first."));
    }
    Ok(())
}

/// One read through the gate of every check. A script never causes a call to another service, so
/// what it is given has to come from this engine.
pub(super) async fn read(ctx: &Ctx, check: &RoutineCheck, op: &str, input: Value) -> Result<Value> {
    if check.only_reads(ctx, op, &input).await? != Effect::Read {
        return Err(Error::invalid("A check script can only be given what this engine already holds.")
            .recovery("Choose something that does not contact another service."));
    }
    ctx.call(op, input).await
}

/// The file's text and fingerprint. The files module resolves the path, so it cannot leave the
/// workspace or follow a symbolic link.
pub(super) async fn load(ctx: &Ctx, script: &Script) -> Result<(String, String)> {
    let mut input = Map::new();
    input.insert("path".into(), json!(script.path.trim()));
    let file = RoutineCheck { op: Some(READ.into()), input: input.clone(), ..Default::default() };
    let out = read(ctx, &file, READ, Value::Object(input)).await?;
    let size = out["file"]["size"].as_u64().unwrap_or(u64::MAX);
    if size > SCRIPT as u64 {
        return Err(Error::invalid("The check script is too large.").recovery("Keep it under 64 KB."));
    }
    let text = out["text"].as_str().unwrap_or_default();
    let sha256 = sha(text.as_bytes());
    // Text that had to be repaired is not what is in the file, so nobody could review it.
    if text.trim().is_empty() || out["file"]["sha256"].as_str() != Some(sha256.as_str()) {
        return Err(Error::invalid("The check script cannot be read as text.")
            .recovery("Save it as a plain UTF-8 file with some code in it."));
    }
    Ok((text.into(), sha256))
}

/// One that cannot be read is no approval.
fn parse(saved: Option<Secret>) -> Option<Approval> {
    serde_json::from_str(saved?.expose()).ok()
}
/// The approval, when it is for this very check.
fn approved(r: &Routine, saved: Option<Approval>) -> Result<Approval> {
    let saved = saved.ok_or_else(unreviewed)?;
    let check = r.body.check.as_ref().ok_or_else(unreviewed)?;
    if saved.workspace != r.workspace_id || saved.check != check.fingerprint()? {
        return Err(changed());
    }
    Ok(saved)
}
fn state(r: &Routine, saved: Option<Approval>, sha256: &str) -> (ScriptState, Option<Ms>) {
    if saved.is_none() {
        return (ScriptState::Unreviewed, None);
    }
    match approved(r, saved) {
        Ok(a) if a.sha256 == sha256 => (ScriptState::Approved, Some(a.at)),
        _ => (ScriptState::Changed, None),
    }
}

/// Under the writer lock, just before the work starts: the approval the script ran under still
/// stands. Withdrawing it while the script runs stops the start.
pub(super) fn standing(k: &Kernel, tx: &Tx, r: &Routine, ran: Option<&Decision>) -> Result<()> {
    if r.body.script().is_none() {
        return Ok(());
    }
    let now = approved(r, parse(k.vault().get_in(tx, &key(&r.id))?))?;
    let decision = ran.ok_or_else(changed)?;
    if decision.approval != now || decision.binding != script_access::target(k, tx, r)? {
        return Err(changed());
    }
    Ok(())
}
/// Switching on needs an approval that fits. The file itself is compared before every run.
pub(crate) fn ready(k: &Kernel, tx: &Tx, r: &Routine) -> Result<()> {
    if r.body.script().is_some() {
        approved(r, parse(k.vault().get_in(tx, &key(&r.id))?))?;
        script_access::target(k, tx, r)?;
    }
    Ok(())
}
pub(super) fn forget(tx: &Tx, id: &str) -> Result<()> {
    Vault::remove_named(tx, &key(id))?;
    Ok(())
}

pub(super) struct Decided {
    pub wake: bool,
    /// What the work is told.
    pub result: Value,
    /// A fingerprint of what the script was given.
    pub mark: String,
    pub approval: Decision,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Answer {
    wake: bool,
    #[serde(default)]
    result: Value,
}
fn answer(out: Value, found: Value) -> Result<(bool, Value)> {
    let odd = || {
        Error::invalid("The check script did not give a clear answer.")
            .recovery("It has to return an object with wake set to true or false. It may add a result.")
    };
    // A list would otherwise be taken for the fields in order.
    if !out.is_object() {
        return Err(odd());
    }
    let a: Answer = serde_json::from_value(out).map_err(|_| odd())?;
    if !a.result.is_null() && a.result.to_string().len() > RESULT {
        return Err(Error::invalid("The check script returned too much.").recovery("Return less than 64 KB."));
    }
    Ok((a.wake, if a.result.is_null() { found } else { a.result }))
}

/// What a script says when it breaks can quote what it was given, so only the start of it is kept.
fn stopped(mut e: Error) -> Error {
    if e.code == Code::Timeout {
        return Error::new(Code::Timeout, "The check script ran for too long and was stopped.").recovery(
            "It has five seconds. Shorten it or give it less to go through, then approve it again.",
        );
    }
    e.recovery = e.recovery.map(|why| why.chars().take(300).collect());
    e
}

/// Read, then let the approved script decide. Every way this can go wrong is an error, and an error
/// starts nothing.
pub(super) async fn decide(
    k: &Kernel,
    r: &Routine,
    check: &RoutineCheck,
    script: &Script,
    at: Ms,
    zone: chrono_tz::Tz,
) -> Result<Decided> {
    validate(check, script)?;
    let approval = approved(r, parse(k.vault().get(&key(&r.id))?))?;
    let binding = k.db().read(|db| script_access::target(k, db, r))?;
    let ctx = checker(k, &r.workspace_id, &r.id, &r.hands);
    let (text, sha256) = load(&ctx, script).await?;
    if sha256 != approval.sha256 {
        return Err(changed());
    }
    let found = if check.reads() {
        let (op, input) = check.resolved(at, zone)?;
        tick::part(read(&ctx, check, &op, input).await?, check.look_at.as_deref())
    } else {
        Value::Null
    };
    let mark = sha(found.to_string().as_bytes());
    let input = json!({
        "found": found,
        "changed": check.reads() && r.seen.as_deref() != Some(mark.as_str()),
        "scheduled_for": crate::engine::data::iso(at, zone),
        "timezone": zone.name(),
    });
    let approval = Decision { approval, binding };
    // A busy worker pool or a slow preliminary read can outlive a change to access.
    let (k, r) = (k.clone(), r.clone());
    let (out, approval) = tokio::task::spawn_blocking(move || {
        k.db().write(|tx| {
            let current = get(tx, &r.workspace_id, &r.id)?;
            // Manual checks can carry additional callers in r.hands. Compare the saved work.
            if current.hash != r.hash || current.updated_at != r.updated_at || current.state != r.state {
                return Err(super::changed());
            }
            standing(&k, tx, &current, Some(&approval))
        })?;
        code::decide(&text, &input).map(|out| (out, approval)).map_err(stopped)
    })
    .await??;
    let (wake, result) = answer(out, found)?;
    Ok(Decided { wake, result, mark, approval })
}

/// The owner's own screen only: not an agent, and not under a yes to something else.
fn owner(ctx: &Ctx) -> Result<()> {
    super::deadline::owner(ctx)
}
fn open(ctx: &Ctx, id: &str) -> Result<(Routine, Script)> {
    let r = ctx.read(|db: &Connection| get(db, ctx.workspace()?, id))?;
    if r.state == RoutineState::Removed {
        return Err(Error::not_found("routine", id));
    }
    let script =
        r.body.script().cloned().ok_or_else(|| Error::invalid("This routine has no check script."))?;
    Ok((r, script))
}

/// Shows the file. It is never run for this.
async fn review(ctx: Ctx, i: ById) -> Result<ScriptReview> {
    owner(&ctx)?;
    let (r, script) = open(&ctx, &i.id)?;
    let (text, sha256) = load(&ctx, &script).await?;
    let (state, approved_at) = state(&r, parse(ctx.k.vault().get(&key(&r.id))?), &sha256);
    let reads = r.body.check.as_ref().and_then(RoutineCheck::read_line).into_iter().collect();
    Ok(ScriptReview { path: script.path, text, sha256, revision: r.revision()?, state, approved_at, reads })
}

async fn approve(ctx: Ctx, i: ScriptApprove) -> Result<Routine> {
    owner(&ctx)?;
    let (r, script) = open(&ctx, &i.id)?;
    r.check_revision(Some(&i.expected))?;
    validate(r.body.check.as_ref().ok_or_else(unreviewed)?, &script)?;
    let (_, sha256) = load(&ctx, &script).await?;
    if sha256 != i.sha256 {
        return Err(Error::conflict("The check script changed while you were reading it.")
            .recovery("Read it again before you approve it."));
    }
    ctx.write(|tx| {
        let now = get(tx, ctx.workspace()?, &i.id)?;
        now.check_revision(Some(&i.expected))?;
        let check = now.body.check.as_ref().ok_or_else(unreviewed)?.fingerprint()?;
        script_access::target(&ctx.k, tx, &now)?;
        let yes = Approval {
            revision: chausar_kernel::new_id("script_review"),
            workspace: now.workspace_id.clone(),
            check,
            sha256: sha256.clone(),
            by: ctx.actor.to_string(),
            at: tx.now,
        };
        ctx.k.vault().put(tx, &key(&now.id), &Secret::new(serde_json::to_string(&yes)?))?;
        tx.emit(NewEvent::new(
            &now.workspace_id,
            "routines",
            "script_approved",
            &now.id,
            json!({"path": script.path, "sha256": sha256}),
        ))?;
        reviewed(tx, &now)
    })
}

// A paused routine stays paused when consent changes. Advance its edit revision even
// with a frozen clock, so another open review cannot replay the previous decision.
fn reviewed(tx: &Tx, r: &Routine) -> Result<Routine> {
    tx.execute(
        "UPDATE routines SET updated_at=MAX(?,?) WHERE id=? AND workspace_id=?",
        chausar_kernel::rusqlite::params![tx.now, r.updated_at.saturating_add(1), r.id, r.workspace_id],
    )?;
    get(tx, &r.workspace_id, &r.id)
}

/// Take the approval back. A routine that is on stops with it, so it does not fail at every turn.
fn withdraw(ctx: &Ctx, i: &ScriptWithdraw) -> Result<Routine> {
    owner(ctx)?;
    ctx.write(|tx| {
        let r = get(tx, ctx.workspace()?, &i.id)?;
        r.check_revision(Some(&i.expected))?;
        forget(tx, &r.id)?;
        tx.emit(NewEvent::new(&r.workspace_id, "routines", "script_withdrawn", &r.id, json!({})))?;
        if matches!(r.state, RoutineState::Active | RoutineState::Failing) {
            super::switch(tx, &r, RoutineEvent::Pause)?;
        }
        reviewed(tx, &r)
    })
}

/// Only the owner switches it on, after reading what it does, and with the script as approved.
pub(crate) async fn check_resume(ctx: &Ctx, r: &Routine) -> Result<()> {
    let Some(script) = r.body.script() else { return Ok(()) };
    owner(ctx)?;
    let saved = approved(r, parse(ctx.k.vault().get(&key(&r.id))?))?;
    if load(ctx, script).await?.1 != saved.sha256 {
        return Err(changed());
    }
    Ok(())
}
pub(crate) fn refuse_unread(r: &Routine, read: bool, seen: Option<&str>) -> Result<()> {
    if r.body.script().is_some() && (!read || seen != Some(r.hash.as_str())) {
        return Err(Error::new(Code::Denied, "Review this routine before switching it on."));
    }
    Ok(())
}

pub(crate) fn register(s: &mut Setup) {
    s.ops.add(
        Op::read("routines.script_review", "Read a routine's check script").ui_only().owner_only(),
        review,
    );
    s.ops.add(
        Op::new(Effect::Admin, "routines.script_approve", "Approve a routine's check script")
            .ui_only()
            .owner_only()
            .idempotent(),
        approve,
    );
    s.ops.add(
        Op::write("routines.script_withdraw", "Withdraw approval of a check script").ui_only().owner_only(),
        |c: Ctx, i: ScriptWithdraw| async move { withdraw(&c, &i) },
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_clear_answer_counts() {
        let found = json!({"n": 1});
        assert_eq!(answer(json!({"wake": true}), found.clone()).unwrap(), (true, found.clone()));
        assert_eq!(answer(json!({"wake": false, "result": 3}), found.clone()).unwrap(), (false, json!(3)));
        for odd in [
            Value::Null,
            json!(true),
            json!("wake"),
            json!([true, null]),
            json!({}),
            json!({"wake": "true"}),
            json!({"wake": 1}),
            json!({"wake": null}),
            json!({"wakeAgent": false}),
            json!({"wake": true, "op": "files.write"}),
        ] {
            assert_eq!(answer(odd.clone(), found.clone()).unwrap_err().code, Code::InvalidInput, "{odd}");
        }
        assert!(answer(json!({"wake": true, "result": "x".repeat(RESULT + 1)}), Value::Null).is_err());
    }

    #[test]
    fn a_check_names_one_script_and_no_other_condition() {
        let script = |path: &str| Script { path: path.into() };
        let plain = RoutineCheck::default();
        assert!(validate(&plain, &script("Scripts/check.js")).is_ok());
        for path in ["", "check.sh", "check.js/run.py", "Scripts/a\n.js"] {
            assert!(validate(&plain, &script(path)).is_err(), "{path:?}");
        }
        let other = RoutineCheck { only_if: OnlyIf::NotEmpty, ..Default::default() };
        assert!(validate(&other, &script("check.js")).is_err());
        let stray = RoutineCheck { look_at: Some("rows".into()), ..Default::default() };
        assert!(validate(&stray, &script("check.js")).is_err());
    }

    #[test]
    fn everything_the_check_does_is_in_its_fingerprint() {
        let check = RoutineCheck {
            script: Some(Script { path: "check.js".into() }),
            op: Some("files.read".into()),
            ..Default::default()
        };
        let mut other = check.clone();
        other.input.insert("path".into(), json!("Private/notes.md"));
        assert_ne!(check.fingerprint().unwrap(), other.fingerprint().unwrap());
        let moved = RoutineCheck { script: Some(Script { path: "other.js".into() }), ..check.clone() };
        assert_ne!(check.fingerprint().unwrap(), moved.fingerprint().unwrap());
    }
}
