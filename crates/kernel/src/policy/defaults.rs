//! The host owner's approval preference. Only the fallback after standing rules may become
//! stricter. Workspace grants, quotas and agent profiles are never copied between workspaces.

use crate::{Code, Ctx, Effect, Empty, Error, Op, Result, Setup, base, new_id};
use rusqlite::Connection;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

// The private account namespace is inaccessible to settings.get/set. A single value gives us
// one consistent read and keeps workspace IDs out of machine-wide settings events.
const KEY: &str = "account:approval_defaults";

#[derive(Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
enum ApprovalDefaultMode {
    #[default]
    Standard,
    AskExternal,
    AskChanges,
}

#[derive(Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Saved {
    revision: String,
    account: ApprovalDefaultMode,
    overrides: BTreeMap<String, ApprovalDefaultMode>,
}

#[derive(Serialize, JsonSchema)]
struct ApprovalDefaults {
    workspace_id: String,
    revision: String,
    account: ApprovalDefaultMode,
    effective: ApprovalDefaultMode,
    customized: bool,
}

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
enum ApprovalDefaultAction {
    SetDefault,
    Customize,
    SetWorkspace,
    Rejoin,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct SetApprovalDefaults {
    workspace_id: String,
    revision: String,
    action: ApprovalDefaultAction,
    mode: Option<ApprovalDefaultMode>,
}

impl Saved {
    fn load(db: &Connection) -> Result<Self> {
        // Only an absent preference uses the original behavior. Never silently discard a broken
        // or newer setting and start granting permission again.
        match base::setting(db, KEY)? {
            None => Ok(Self::default()),
            Some(value) => Ok(serde_json::from_value(value)?),
        }
    }

    fn effective(&self, ws: &str) -> ApprovalDefaultMode {
        self.overrides.get(ws).copied().unwrap_or(self.account)
    }

    fn view(&self, ws: &str) -> ApprovalDefaults {
        ApprovalDefaults {
            workspace_id: ws.into(),
            revision: format!("{ws}:{}", self.revision),
            account: self.account,
            effective: self.effective(ws),
            customized: self.overrides.contains_key(ws),
        }
    }
}

pub(super) fn asks(db: &Connection, ws: &str, effect: Effect) -> Result<bool> {
    if effect <= Effect::Fetch {
        return Ok(false);
    }
    Ok(match Saved::load(db)?.effective(ws) {
        ApprovalDefaultMode::Standard => false,
        ApprovalDefaultMode::AskExternal => matches!(effect, Effect::Send | Effect::Publish),
        ApprovalDefaultMode::AskChanges => true,
    })
}

fn workspace(c: &Ctx) -> Result<&str> {
    if !c.is_host_owner() || c.approval().is_some() {
        return Err(Error::new(Code::Denied, "Only the owner can use this."));
    }
    c.workspace()
}

fn current(db: &Connection, ws: &str) -> Result<Saved> {
    if base::workspace(db, ws)?.state != base::WorkspaceState::Active {
        return Err(Error::not_found("workspace", ws));
    }
    Saved::load(db)
}

pub(crate) fn register(s: &mut Setup) {
    s.ops.add(
        Op::read("permissions.approval_defaults", "See approval defaults").ui_only().owner_only(),
        |c: Ctx, _: Empty| async move {
            let ws = workspace(&c)?;
            c.read(|db| Ok(current(db, ws)?.view(ws)))
        },
    );
    s.ops.add(
        Op::new(Effect::Admin, "permissions.set_approval_defaults", "Change approval defaults").ui_only(),
        |c: Ctx, i: SetApprovalDefaults| async move {
            use ApprovalDefaultAction::*;
            let ws = workspace(&c)?;
            c.write(|tx| {
                let mut saved = current(tx, ws)?;
                let before = saved.view(ws);
                if i.workspace_id != ws || i.revision != before.revision {
                    return Err(Error::conflict("Approval defaults changed. Reload them before saving."));
                }
                match (i.action, i.mode) {
                    (SetDefault, Some(mode)) => saved.account = mode,
                    (Customize, None) => {
                        saved.overrides.entry(ws.into()).or_insert(saved.account);
                    }
                    (SetWorkspace, Some(mode)) if before.customized => {
                        saved.overrides.insert(ws.into(), mode);
                    }
                    (Rejoin, None) => {
                        saved.overrides.remove(ws);
                    }
                    _ => return Err(Error::invalid("Choose a valid approval setting for this workspace.")),
                }
                if before.account == saved.account
                    && before.effective == saved.effective(ws)
                    && before.customized == saved.overrides.contains_key(ws)
                {
                    return Ok(before);
                }
                saved.revision = new_id("defaults");
                base::set_setting(tx, KEY, &serde_json::to_value(&saved)?)?;
                Ok(saved.view(ws))
            })
        },
    );
}
