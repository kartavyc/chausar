//! Prompt cache choices are local to the engine. Native Anthropic API choices
//! belong to one account in one workspace, and Claude Code has one host choice.

use super::Desk;
use super::roster::{Listed, Make};
use super::store::{self, Provider};
use crate::{claude, fault, models::Kind};
use chausar_kernel::rusqlite::{Connection, OptionalExtension, params};
use chausar_kernel::{Code, Ctx, Effect, Error, Kernel, NewEvent, Op, Result, Setup, Tx, enum_str, new_id};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::json;
use sha2::{Digest, Sha256};
use std::sync::Arc;

#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Eq, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub(crate) enum CacheMode {
    #[default]
    Default,
    OneHour,
    NoRequest,
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub(crate) enum CacheKind {
    AnthropicApi,
    ClaudeCode,
    Automatic,
    Unspecified,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Eq, Serialize, JsonSchema)]
pub(crate) struct PromptCache {
    pub kind: CacheKind,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mode: Option<CacheMode>,
    /// Present only when the caller can change the setting. Pass back unchanged.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub revision: Option<String>,
}

#[derive(Deserialize, JsonSchema)]
struct SetPromptCache {
    id: String,
    revision: String,
    mode: CacheMode,
}

pub(super) fn kind(listed: &Listed, p: &Provider) -> CacheKind {
    match listed.make {
        Make::Claude => CacheKind::ClaudeCode,
        Make::Codex(_) => CacheKind::Automatic,
        Make::Api(_) => match listed.native_api(&p.reach) {
            Some(Kind::Anthropic) => CacheKind::AnthropicApi,
            Some(Kind::OpenAi | Kind::Gemini) => CacheKind::Automatic,
            _ => CacheKind::Unspecified,
        },
        _ => CacheKind::Unspecified,
    }
}

fn saved(db: &Connection, id: &str, workspace: Option<&str>) -> Result<(CacheMode, String)> {
    let row: Option<(String, String)> = db
        .query_row(
            "SELECT mode, version FROM provider_prompt_cache WHERE provider_id=? AND workspace_id IS ?",
            params![id, workspace],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?;
    let Some((mode, version)) = row else { return Ok((CacheMode::Default, String::new())) };
    Ok((serde_json::from_value(mode.into())?, version))
}

fn available(db: &Connection, p: &Provider, workspace: &str) -> Result<bool> {
    let allowed = if p.reach.scoped {
        store::granted(db, &p.id, workspace)?
    } else {
        db.query_row("SELECT EXISTS(SELECT 1 FROM workspaces WHERE id=?)", [workspace], |r| r.get(0))?
    };
    Ok(p.connected && !p.disabled && allowed)
}

fn view(
    db: &Connection,
    kind: CacheKind,
    p: &Provider,
    workspace: Option<&str>,
    host_owner: bool,
) -> Result<PromptCache> {
    let mut cache = PromptCache { kind, mode: None, revision: None };
    let scope = match kind {
        CacheKind::ClaudeCode => None,
        CacheKind::AnthropicApi => match workspace {
            Some(w) if available(db, p, w)? => Some(w),
            _ => return Ok(cache),
        },
        _ => return Ok(cache),
    };
    let (mode, version) = saved(db, &p.id, scope)?;
    cache.mode = Some(mode);
    if host_owner {
        cache.revision = Some(if kind == CacheKind::ClaudeCode {
            // One program can change sign-in without changing client id. Bind the
            // revision to the account shown, including a list racing a new check.
            let identity = (&p.id, &p.reach.client_id, p.connected, &p.known_as, version);
            hex::encode(Sha256::digest(serde_json::to_vec(&identity)?))
        } else {
            json!([p.id, scope, p.reach.client_id, version]).to_string()
        });
    }
    Ok(cache)
}

pub(super) fn show(desk: &Desk, c: &Ctx, p: &Provider) -> Result<PromptCache> {
    let kind = desk.listed(p).map_or(CacheKind::Unspecified, |l| kind(&l, p));
    let workspace = c.workspace().ok();
    c.read(|db| view(db, kind, p, workspace, c.is_host_owner()))
}

pub(super) fn register(s: &mut Setup, desk: Desk) {
    s.ops.add(
        Op::new(Effect::Admin, "providers.set_prompt_cache", "Change a provider's prompt cache settings")
            .ui_only(),
        move |c: Ctx, i: SetPromptCache| {
            let d = desk.clone();
            async move { change(&d, &c, i) }
        },
    );
}

fn change(desk: &Desk, c: &Ctx, i: SetPromptCache) -> Result<PromptCache> {
    if !c.is_host_owner() {
        return Err(Error::new(Code::Denied, "Only the host owner can change prompt cache settings."));
    }
    let workspace = c.workspace().ok();
    c.write(|tx| {
        let p = store::get(tx, &i.id)?;
        let kind = desk.listed(&p).map_or(CacheKind::Unspecified, |l| kind(&l, &p));
        let scope = match kind {
            CacheKind::ClaudeCode if i.mode != CacheMode::NoRequest => None,
            CacheKind::AnthropicApi => match workspace {
                Some(w) if available(tx, &p, w)? => Some(w),
                _ => return Err(fault::no_access(&p.id)),
            },
            _ => return Err(Error::invalid("This connection does not support that prompt cache setting.")),
        };
        let before = view(tx, kind, &p, scope, true)?;
        if before.revision.as_deref() != Some(i.revision.as_str()) {
            return Err(Error::conflict(
                "Prompt cache settings changed. Review the current setting and try again.",
            ));
        }
        if before.mode != Some(i.mode) {
            write(tx, &p.id, scope, i.mode)?;
            tx.emit(NewEvent {
                workspace_id: scope.map(str::to_string),
                topic: "providers".into(),
                kind: "prompt_cache_changed".into(),
                entity_id: p.id.clone(),
                data: json!({}),
            })?;
        }
        view(tx, kind, &p, scope, true)
    })
}

fn write(tx: &Tx, id: &str, workspace: Option<&str>, mode: CacheMode) -> Result<()> {
    tx.execute(
        "INSERT INTO provider_prompt_cache(provider_id, workspace_id, mode, version) VALUES(?,?,?,?)
         ON CONFLICT DO UPDATE SET mode=excluded.mode, version=excluded.version",
        params![id, workspace, enum_str(&mode)?, new_id("cache")],
    )?;
    Ok(())
}

/// Removing access retires the setting and invalidates any edit already open in that workspace.
pub(super) fn revoke(tx: &Tx, p: &Provider, workspace: &str) -> Result<()> {
    if p.reach.scoped && p.service == Some(super::service::AccountService::Anthropic) {
        write(tx, &p.id, Some(workspace), CacheMode::Default)?;
    }
    Ok(())
}

pub(super) fn reset_account(tx: &Tx, id: &str, keep_workspace: Option<&str>) -> Result<()> {
    if id == claude::ID {
        // Rotate even a never-edited default so an open editor cannot opt the
        // next sign-in into longer retention, including after switching back.
        return write(tx, id, None, CacheMode::Default);
    }
    let version = new_id("cache");
    tx.execute(
        "UPDATE provider_prompt_cache SET mode='default', version=? WHERE provider_id=?
         AND workspace_id IS NOT NULL AND workspace_id IS NOT ?",
        params![version, id, keep_workspace],
    )?;
    // A read of the default also carries a revision. Retire it for named Anthropic grants
    // that are about to be removed even when the old connection never saved a preference.
    tx.execute(
        "INSERT INTO provider_prompt_cache(provider_id, workspace_id, mode, version)
         SELECT a.provider_id, a.workspace_id, 'default', ?1 FROM provider_allowed a
         JOIN providers p ON p.id=a.provider_id
         WHERE a.provider_id=?2 AND a.workspace_id IS NOT ?3 AND json_extract(p.setup, '$.service')='anthropic'
         ON CONFLICT DO UPDATE SET mode=excluded.mode, version=excluded.version",
        params![version, id, keep_workspace],
    )?;
    Ok(())
}

pub(crate) type HostMode = Arc<dyn Fn() -> Result<CacheMode> + Send + Sync>;
pub(crate) type WorkspaceMode = Arc<dyn Fn(&str) -> Result<CacheMode> + Send + Sync>;

pub(super) fn host_mode(k: &Kernel) -> HostMode {
    let db = k.db().clone();
    Arc::new(move || db.read(|c| Ok(saved(c, claude::ID, None)?.0)))
}

pub(super) fn workspace_mode(k: &Kernel, id: &str, client: &str) -> WorkspaceMode {
    let (db, id, client) = (k.db().clone(), id.to_string(), client.to_string());
    Arc::new(move |workspace| {
        db.read(|c| {
            let p = store::get(c, &id)?;
            if p.reach.client_id != client || !available(c, &p, workspace)? {
                return Err(fault::no_access(&id));
            }
            Ok(saved(c, &id, Some(workspace))?.0)
        })
    })
}

#[cfg(test)]
mod tests;
