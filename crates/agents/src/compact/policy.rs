//! A connection follows its workspace, which in turn follows the host. All reads are local.
use chausar_kernel::{
    Actor, Code, Ctx, Effect, Error, NewEvent, Op, Result, Setup, Tx,
    base::{self, workspace},
    new_id,
};
use chausar_providers::{Choice, ProviderHub, Resolved};
use rusqlite::{Connection, params};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::json;
use sha2::{Digest, Sha256};

// This namespace is closed to generic settings operations.
pub(super) const SERVER: &str = "experiments.chat_summary_timing";

#[derive(Default, Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
enum Timing {
    Earlier,
    #[default]
    Standard,
    Later,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ContextPolicy {
    timing: Timing,
    pub percent: u64,
    pub history_tokens: usize,
}

impl ContextPolicy {
    pub(super) fn at_pressure(self, used: u64, window: u64) -> bool {
        window > 0 && u128::from(used) * 100 >= u128::from(window) * u128::from(self.percent)
    }
}

impl From<Timing> for ContextPolicy {
    fn from(timing: Timing) -> Self {
        // Stay below the 40k replay budget, even when the runtime gives no size.
        let (percent, history_tokens) = match timing {
            Timing::Earlier => (65, 24_000),
            Timing::Standard => (80, 36_000),
            Timing::Later => (90, 39_000),
        };
        Self { timing, percent, history_tokens }
    }
}

fn server(db: &Connection) -> Result<ContextPolicy> {
    Ok(base::setting(db, SERVER)?
        .and_then(|v| serde_json::from_value::<Timing>(v).ok())
        .unwrap_or_default()
        .into())
}

fn preference(db: &Connection, ws: &str) -> Result<Option<Timing>> {
    let settings = workspace(db, ws)?.settings;
    Ok(serde_json::from_value(settings["chat_summary_timing"].clone()).ok())
}

pub(super) fn read(db: &Connection, ws: &str) -> Result<ContextPolicy> {
    preference(db, ws)?.map_or_else(|| server(db), |timing| Ok(timing.into()))
}

// Keep these local to this engine. Workspace settings travel with exports and
// must not silently apply to an unrelated connection with the same name.
pub(super) fn provider_key(ws: &str, r: &Resolved) -> String {
    let id = hex::encode(Sha256::digest(json!([ws, r.provider_id]).to_string()));
    format!("{SERVER}.{id}")
}

pub(super) fn account_change(db: &Connection, ws: &str, r: &Resolved) -> Result<Option<i64>> {
    Ok(db.query_row(
        "SELECT max(seq) FROM events WHERE topic='providers' AND entity_id=?1
         AND (kind='review_account_changed' OR (kind='access_revoked' AND workspace_id=?2))",
        [r.provider_id.as_str(), ws],
        |row| row.get(0),
    )?)
}

#[derive(Serialize, Deserialize)]
struct Saved {
    account: String,
    timing: Option<Timing>,
    version: String,
}

fn account(db: &Connection, ws: &str, r: &Resolved) -> Result<String> {
    let parts = json!([ws, r.provider_id, r.client_id, account_change(db, ws, r)?]);
    Ok(hex::encode(Sha256::digest(parts.to_string())))
}

fn saved(db: &Connection, ws: &str, r: &Resolved) -> Result<Option<Saved>> {
    base::setting(db, &provider_key(ws, r))?.map(serde_json::from_value).transpose().map_err(Into::into)
}

pub(super) fn override_for(db: &Connection, ws: &str, r: &Resolved) -> Result<Option<ContextPolicy>> {
    let Some(Saved { account: owner, timing: Some(timing), .. }) = saved(db, ws, r)? else { return Ok(None) };
    Ok((owner == account(db, ws, r)?).then(|| timing.into()))
}

pub(super) fn effective(db: &Connection, ws: &str, r: &Resolved) -> Result<ContextPolicy> {
    override_for(db, ws, r)?.map_or_else(|| read(db, ws), Ok)
}

pub(super) fn still_applies(
    db: &Connection,
    ws: &str,
    r: &Resolved,
    expected: Option<ContextPolicy>,
) -> Result<bool> {
    Ok(match expected {
        Some(expected) => effective(db, ws, r)? == expected,
        None => true,
    })
}

// Keep the saved job policy independent of the settings screen. A workspace
// can deliberately pin the same value as the server, then rejoin it later.
#[derive(Clone, Copy, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
enum SummaryScope {
    Server,
    Inherited,
    Workspace,
    Provider,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct GetContextPolicy {
    provider_id: Option<String>,
}

#[derive(Serialize, Deserialize, PartialEq, JsonSchema)]
#[serde(deny_unknown_fields)]
struct ProviderTiming {
    id: String,
    revision: String,
    workspace_timing: Timing,
}

#[derive(Serialize, JsonSchema)]
struct SummaryTiming {
    #[serde(flatten)]
    policy: ContextPolicy,
    scope: SummaryScope,
    choices: Vec<ContextPolicy>,
    #[serde(skip_serializing_if = "Option::is_none")]
    server_timing: Option<Timing>,
    #[serde(skip_serializing_if = "Option::is_none")]
    provider: Option<ProviderTiming>,
}

fn choices() -> Vec<ContextPolicy> {
    [Timing::Earlier, Timing::Standard, Timing::Later].into_iter().map(Into::into).collect()
}

fn view(c: &Ctx, db: &Connection) -> Result<SummaryTiming> {
    if c.workspace_opt().is_none() && c.is_host_owner() {
        return Ok(SummaryTiming {
            policy: server(db)?,
            scope: SummaryScope::Server,
            choices: choices(),
            server_timing: None,
            provider: None,
        });
    }
    let own = preference(db, c.workspace()?)?;
    let default = server(db)?;
    Ok(SummaryTiming {
        policy: own.map_or(default, Into::into),
        choices: choices(),
        scope: if own.is_some() { SummaryScope::Workspace } else { SummaryScope::Inherited },
        server_timing: (c.actor == Actor::Owner).then_some(default.timing),
        provider: None,
    })
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct SetContextPolicy {
    /// Echo the connection and workspace default reviewed together.
    provider: Option<ProviderTiming>,
    previous: Timing,
    timing: Timing,
    // Older clients always set an explicit timing. Only a client that
    // reviewed both the scope and default can remove an override.
    expected_scope: Option<SummaryScope>,
    expected_server: Option<Timing>,
    #[serde(default)]
    inherit: bool,
}

fn resolve(c: &Ctx, db: &Connection, id: String) -> Result<Resolved> {
    if !c.is_host_owner() || c.approval().is_some() {
        return Err(Error::new(Code::Denied, "Only the owner can change when long chats are shortened."));
    }
    let ws = c.workspace()?;
    let hub =
        c.k.ext::<ProviderHub>()
            .ok_or_else(|| Error::new(Code::Missing, "Choose an AI that is ready to answer."))?;
    hub.resolve_in(db, ws, &Choice { provider_id: Some(id), ..Default::default() })
}

fn provider_view(db: &Connection, ws: &str, r: &Resolved) -> Result<SummaryTiming> {
    let default = read(db, ws)?;
    let identity = account(db, ws, r)?;
    let stored = saved(db, ws, r)?.filter(|s| s.account == identity);
    let own = stored.as_ref().and_then(|p| p.timing);
    let stamp = json!([identity, stored.map(|p| p.version)]);
    Ok(SummaryTiming {
        policy: own.map_or(default, Into::into),
        choices: choices(),
        scope: if own.is_some() { SummaryScope::Provider } else { SummaryScope::Inherited },
        server_timing: None,
        provider: Some(ProviderTiming {
            id: r.provider_id.clone(),
            revision: hex::encode(Sha256::digest(stamp.to_string())),
            workspace_timing: default.timing,
        }),
    })
}

fn save_provider(c: &Ctx, tx: &Tx, i: &SetContextPolicy, reviewed: &ProviderTiming) -> Result<SummaryTiming> {
    let r = resolve(c, tx, reviewed.id.clone())?;
    let ws = c.workspace()?;
    let current = provider_view(tx, ws, &r)?;
    if current.provider.as_ref() != Some(reviewed)
        || current.policy.timing != i.previous
        || i.expected_scope != Some(current.scope)
        || i.expected_server.is_some()
        || (i.inherit && (current.scope != SummaryScope::Provider || reviewed.workspace_timing != i.timing))
    {
        return Err(Error::conflict("The summary timing changed. Check the latest setting and try again."));
    }
    let key = provider_key(ws, &r);
    // Even a restore gets a new version. An earlier open editor must
    // not overwrite a newer choice that returned to the same timing.
    let pref = Saved {
        account: account(tx, ws, &r)?,
        timing: (!i.inherit).then_some(i.timing),
        version: new_id("summary"),
    };
    tx.execute(
        "INSERT INTO settings(key,value,updated_at) VALUES(?1,?2,?3)
         ON CONFLICT(key) DO UPDATE SET value=?2,updated_at=?3",
        params![key, serde_json::to_string(&pref)?, tx.now],
    )?;
    tx.emit(NewEvent::new(ws, "settings", "updated", &key, json!({})))?;
    provider_view(tx, ws, &r)
}

fn save(c: &Ctx, i: SetContextPolicy) -> Result<SummaryTiming> {
    if c.actor != Actor::Owner || c.approval().is_some() {
        return Err(Error::new(Code::Denied, "Only the owner can change when long chats are shortened."));
    }
    c.write(|tx| {
        if let Some(reviewed) = &i.provider {
            return save_provider(c, tx, &i, reviewed);
        }
        let current = view(c, tx)?;
        if current.policy.timing != i.previous
            || i.expected_scope.is_some_and(|s| s != current.scope)
            || i.expected_server.is_some_and(|t| Some(t) != current.server_timing)
            || (i.inherit && (i.expected_scope != Some(SummaryScope::Workspace)
                || i.expected_server != Some(i.timing)))
        {
            return Err(Error::conflict("The summary timing changed. Check the latest setting and try again."));
        }
        if current.scope == SummaryScope::Server {
            base::set_setting(tx, SERVER, &json!(i.timing))?;
        } else {
            let ws = c.workspace()?;
            if i.inherit {
                tx.execute(
                    "UPDATE workspaces SET settings=json_remove(settings,'$.chat_summary_timing'),updated_at=? WHERE id=?",
                    params![tx.now, ws],
                )?;
            } else {
                tx.execute(
                    "UPDATE workspaces SET settings=json_set(settings,'$.chat_summary_timing',json(?)),updated_at=? WHERE id=?",
                    params![json!(i.timing).to_string(), tx.now, ws],
                )?;
            }
            tx.emit(NewEvent::new(ws, "workspaces", "updated", ws, json!({})))?;
        }
        view(c, tx)
    })
}

pub(super) fn register(s: &mut Setup) {
    s.ops.add(
        Op::read("conversations.context_policy", "See when long chats are shortened").ui_only().for_team(),
        |c: Ctx, i: GetContextPolicy| async move {
            c.read(|db| match i.provider_id {
                Some(id) => provider_view(db, c.workspace()?, &resolve(&c, db, id)?),
                None => view(&c, db),
            })
        },
    );
    s.ops.add(
        Op::new(Effect::Admin, "conversations.set_context_policy", "Set when long chats are shortened")
            .ui_only(),
        |c: Ctx, i: SetContextPolicy| async move { save(&c, i) },
    );
}
