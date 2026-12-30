//! Local, explicitly reviewed copies for the two native skills.read adapters.
//! Never expose a folder to native discovery: that would bypass run pins,
//! policy, assignment changes and the owner's decision to turn a skill off.
use super::{Skill, SkillState, SkillVersion, get, given};
use crate::{
    agent::{self, Agent, AgentState},
    run::{self, Run},
    skill_md,
};
use chausar_kernel::{Code, Ctx, Effect, Error, Ms, NewEvent, Op, Result, Setup, Tx, forget::Who, new_id};
use chausar_providers::{ProviderHub, claude, codex};
use rusqlite::{Connection, params};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::path::Path;

#[cfg(any(target_os = "macos", target_os = "linux"))]
mod disk;
#[cfg(not(any(target_os = "macos", target_os = "linux")))]
mod disk {
    use super::Receipt;
    use std::{io, path::Path};
    pub(super) fn read(_: &Path, _: &Receipt, _: &str) -> io::Result<String> {
        Err(io::ErrorKind::Unsupported.into())
    }
    pub(super) fn publish(_: &Path, _: &Receipt, _: &str, _: &str) -> io::Result<()> {
        Err(io::ErrorKind::Unsupported.into())
    }
    pub(super) fn remove(_: &Path, _: &Receipt, _: &str) -> io::Result<()> {
        Err(io::ErrorKind::Unsupported.into())
    }
}
const PROVIDERS: [&str; 2] = [codex::ID, claude::ID];

#[derive(Serialize)]
struct Receipt {
    id: String,
    workspace_id: String,
    agent_id: String,
    skill_id: String,
    version_id: String,
    sha256: String,
    created_at: Ms,
}

fn receipts(db: &Connection, ws: &str, agent: Option<&str>, skill: Option<&str>) -> Result<Vec<Receipt>> {
    let mut q = db.prepare_cached(
        "SELECT id,workspace_id,agent_id,skill_id,version_id,sha256,created_at FROM skill_folders
         WHERE workspace_id=?1 AND (?2 IS NULL OR agent_id=?2) AND (?3 IS NULL OR skill_id=?3)",
    )?;
    Ok(q.query_map(params![ws, agent, skill], |r| {
        Ok(Receipt {
            id: r.get(0)?,
            workspace_id: r.get(1)?,
            agent_id: r.get(2)?,
            skill_id: r.get(3)?,
            version_id: r.get(4)?,
            sha256: r.get(5)?,
            created_at: r.get(6)?,
        })
    })?
    .collect::<rusqlite::Result<_>>()?)
}

fn hash(text: &str) -> String {
    hex::encode(Sha256::digest(text.as_bytes()))
}

// No source-supplied header keys, executable bits, paths or bundled files.
// Resources keep their separate access checks, including script marking.
fn document(s: &Skill, v: &SkillVersion) -> String {
    skill_md::write(&s.name, &v.description, &Value::Null, &v.body)
}

fn copies(root: &Path, r: &Receipt, text: &str) -> Option<[String; 2]> {
    if hash(text) != r.sha256 {
        return None;
    }
    let [a, b] = PROVIDERS.map(|p| disk::read(root, r, p).ok().filter(|t| t == text));
    Some([a?, b?])
}

/// Called only after ordinary access, policy, usage and pinned-version checks.
/// The actual turn can use a backup, so never use the profile's preferred AI.
pub(super) fn read(c: &Ctx, tx: &Tx, run: &Run, s: &Skill, v: &SkillVersion) -> Result<Option<String>> {
    let Some(r) = receipts(tx, &s.workspace_id, Some(&run.agent_id), Some(&s.id))?.pop() else {
        return Ok(None);
    };
    let Some(provider) = run::opened_provider(tx, run)? else { return Ok(None) };
    let index = if provider == claude::ID {
        1
    } else if provider == codex::ID || c.k.ext::<ProviderHub>().is_some_and(|hub| hub.is_codex(&provider)) {
        0
    } else {
        return Ok(None);
    };
    let checked = (r.version_id == v.id).then(|| copies(c.k.home().root(), &r, &document(s, v))).flatten();
    let kind = if checked.is_some() { "folder_read" } else { "folder_skipped" };
    tx.emit(NewEvent::new(
        &s.workspace_id,
        "skills",
        kind,
        &s.id,
        json!({"agent_id":run.agent_id, "provider":PROVIDERS[index], "receipt":r.id}),
    ))?;
    // Return only the approved steps. Do not interpret Markdown or expand commands.
    Ok(checked.and_then(|pair| {
        let (_, steps) = pair[index].split_once("\n---\n\n")?;
        steps.strip_suffix('\n').filter(|text| *text == v.body).map(str::to_owned)
    }))
}

fn discard(tx: &Tx, r: &Receipt) -> Result<()> {
    if let Some(root) = agent::dirs::database_home(tx) {
        for p in PROVIDERS.into_iter().rev() {
            // A missing, edited or replaced file never blocks revocation.
            let _ = disk::remove(&root, r, p);
        }
    }
    tx.execute("DELETE FROM skill_folders WHERE id=?", [&r.id])?;
    Ok(())
}

pub(crate) fn remove(tx: &Tx, ws: &str, agent: Option<&str>, skill: Option<&str>) -> Result<()> {
    for r in receipts(tx, ws, agent, skill)? {
        discard(tx, &r)?;
    }
    Ok(())
}

pub(crate) fn revoke(tx: &Tx, a: &Agent) -> Result<()> {
    for r in receipts(tx, &a.workspace_id, Some(&a.id), None)? {
        if !given(a, &get(tx, &a.workspace_id, &r.skill_id)?) {
            discard(tx, &r)?;
        }
    }
    Ok(())
}

pub(crate) fn forget(tx: &Tx, ws: &str, who: &Who) -> Result<()> {
    for r in receipts(tx, ws, None, None)? {
        let s = get(tx, ws, &r.skill_id)?;
        if s.current
            .as_ref()
            .is_none_or(|v| who.is_in(&v.body) || who.is_in(&v.description) || who.is_in(&s.name))
        {
            discard(tx, &r)?;
        }
    }
    Ok(())
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct SkillFolderRequest {
    agent_id: String,
    skill_id: String,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct SetSkillFolders {
    target: SkillFolderRequest,
    review: String,
    install: bool,
}

#[derive(Serialize, JsonSchema)]
struct SkillFolders {
    version_id: String,
    text: String,
    sha256: String,
    review: String,
    receipt: Option<String>,
    created_at: Option<Ms>,
    intact: bool,
    enabled: bool,
}

fn changed() -> Error {
    Error::conflict("This skill or its access changed. Review it again.")
}

fn view(c: &Ctx, db: &Connection, target: &SkillFolderRequest) -> Result<SkillFolders> {
    if !c.is_host_owner() || c.approval().is_some() || c.is_local_script() || c.model_request().is_some() {
        return Err(Error::new(Code::Denied, "Only the owner on this computer can manage skill copies."));
    }
    let ws = c.workspace()?;
    let a = agent::in_workspace(db, ws, &target.agent_id)?;
    let s = get(db, ws, &target.skill_id)?;
    if a.state == AgentState::Archived || s.id != target.skill_id || !given(&a, &s) || s.proposed.is_some() {
        return Err(changed());
    }
    let v = s.current.as_ref().ok_or_else(changed)?;
    let text = document(&s, v);
    if s.name.is_empty()
        || !s.name.chars().all(|ch| ch.is_alphanumeric() || ch == '-')
        || text.len() > 256_000
        || !crate::redact::safe_to_share(&text)
        || text.chars().any(|ch| ch.is_control() && !matches!(ch, '\n' | '\t' | '\r'))
    {
        return Err(Error::invalid("Use plain text without hidden controls, passwords or keys."));
    }
    let sha256 = hash(&text);
    let receipt = receipts(db, ws, Some(&a.id), Some(&s.id))?.pop();
    let intact = receipt
        .as_ref()
        .is_some_and(|r| r.version_id == v.id && copies(c.k.home().root(), r, &text).is_some());
    let enabled = s.state == SkillState::Active;
    let review = hash(
        &json!([ws, a.id, a.name, a.profile.skills, s.id, v.id, sha256, receipt, intact, enabled])
            .to_string(),
    );
    Ok(SkillFolders {
        version_id: v.id.clone(),
        text,
        sha256,
        review,
        intact,
        enabled,
        created_at: receipt.as_ref().map(|r| r.created_at),
        receipt: receipt.map(|r| r.id),
    })
}

fn set(c: &Ctx, i: SetSkillFolders) -> Result<SkillFolders> {
    let ws = c.workspace()?;
    let t = &i.target;
    // This reservation survives a power cut between the two publications.
    // A repair always uses fresh names, leaving unverified files untouched.
    let reserved = c.write(|tx| {
        let before = view(c, tx, t)?;
        if i.review != before.review || (i.install && !before.enabled) {
            return Err(changed());
        }
        remove(tx, ws, Some(&t.agent_id), Some(&t.skill_id))?;
        if !i.install {
            tx.emit(NewEvent::new(
                ws,
                "skills",
                "folders_removed",
                &t.skill_id,
                json!({"agent_id":t.agent_id}),
            ))?;
            return Ok(None);
        }
        let id = new_id("copy");
        tx.execute(
            "INSERT INTO skill_folders(id,workspace_id,agent_id,skill_id,version_id,sha256,created_at)
            VALUES(?,?,?,?,?,?,?)",
            params![id, ws, t.agent_id, t.skill_id, before.version_id, before.sha256, tx.now],
        )?;
        Ok(Some(id))
    })?;
    let Some(id) = reserved else { return c.read(|db| view(c, db, t)) };
    c.write(|tx| {
        let current = view(c, tx, t)?;
        let r = receipts(tx, ws, Some(&t.agent_id), Some(&t.skill_id))?.pop().ok_or_else(changed)?;
        if !current.enabled || r.id != id || r.version_id != current.version_id || r.sha256 != current.sha256
        {
            return Err(changed());
        }
        let incomplete =
            || Error::unavailable("The skill copies are incomplete. Check them and choose Repair copies.");
        for p in PROVIDERS {
            disk::publish(c.k.home().root(), &r, p, &current.text).map_err(|e| incomplete().detail(e))?;
        }
        let result = view(c, tx, t)?;
        if !result.intact {
            return Err(incomplete());
        }
        tx.emit(NewEvent::new(
            ws,
            "skills",
            "folders_installed",
            &t.skill_id,
            json!({
                "agent_id":t.agent_id, "receipt":id, "sha256":r.sha256, "version_id":r.version_id
            }),
        ))?;
        Ok(result)
    })
}

pub(super) fn register(s: &mut Setup) {
    if !cfg!(any(target_os = "macos", target_os = "linux")) {
        return;
    }
    s.ops.add(
        Op::read("skills.folders", "Check local skill copies").ui_only().owner_only(),
        |c: Ctx, i: SkillFolderRequest| async move { c.read(|db| view(&c, db, &i)) },
    );
    s.ops.add(
        Op::new(Effect::Admin, "skills.set_folders", "Manage local skill copies").ui_only().owner_only(),
        |c: Ctx, i: SetSkillFolders| async move { set(&c, i) },
    );
}
