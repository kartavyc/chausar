//! Host settings for new email identities and workspaces.

use crate::{Code, Ctx, Error, Result, Tx, base};
use rusqlite::Connection;
use serde::Deserialize;
use serde_json::Value;

pub(crate) const KEY: &str = "server.provisioning";

#[derive(Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub(crate) struct Provisioning {
    max_email_accounts: Option<i64>,
    max_workspaces: Option<i64>,
    pub(crate) workspace_defaults: WorkspaceDefaults,
}

#[derive(Deserialize)]
#[serde(default, deny_unknown_fields)]
pub(crate) struct WorkspaceDefaults {
    pub(crate) currency: String,
    pub(crate) timezone: String,
    pub(crate) language: String,
}

impl Default for WorkspaceDefaults {
    fn default() -> Self {
        Self { currency: "INR".into(), timezone: "Asia/Kolkata".into(), language: "en".into() }
    }
}

pub(crate) fn require_operator(c: &Ctx) -> Result<()> {
    if !c.is_host_owner() {
        return Err(Error::new(Code::Denied, "Manage provisioning settings on the host computer."));
    }
    Ok(())
}

pub(crate) fn parse(value: Value) -> Result<Provisioning> {
    if value.is_null() {
        return Ok(Provisioning::default());
    }
    let invalid = || Error::invalid("Enter valid provisioning settings.");
    if !value.is_object() || value.get("workspace_defaults").is_some_and(|v| !v.is_object()) {
        return Err(invalid());
    }
    let mut config: Provisioning = serde_json::from_value(value).map_err(|e| invalid().detail(e))?;
    if config.max_email_accounts.is_some_and(|n| n < 0) || config.max_workspaces.is_some_and(|n| n < 1) {
        return Err(Error::invalid(
            "Use zero or more accounts and at least one workspace, or leave the limits unset.",
        ));
    }
    let defaults = &mut config.workspace_defaults;
    defaults.currency = defaults.currency.trim().to_ascii_uppercase();
    base::check_place(&defaults.currency, &defaults.timezone, &defaults.language)?;
    Ok(config)
}

pub(crate) fn read(db: &Connection) -> Result<Provisioning> {
    parse(base::setting(db, KEY)?.unwrap_or(Value::Null))
}

pub fn email_account_limit(tx: &Tx) -> Result<Option<i64>> {
    Ok(read(tx)?.max_email_accounts)
}

impl Provisioning {
    pub(crate) fn admit_workspace(&self, tx: &Tx) -> Result<()> {
        if let Some(limit) = self.max_workspaces {
            let count: i64 = tx.query_row("SELECT count(*) FROM workspaces", [], |row| row.get(0))?;
            if count >= limit {
                return Err(Error::conflict("This server has reached its workspace limit.")
                    .recovery("Ask the server owner to raise the workspace limit."));
            }
        }
        Ok(())
    }
}

/// A transfer that adds a local workspace uses the same capacity as ordinary creation.
pub fn admit_workspace(tx: &Tx) -> Result<()> {
    read(tx)?.admit_workspace(tx)
}
