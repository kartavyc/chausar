//! The last reported subscription sign-in and whether its warning was shown.
//! This is installation data, kept with the other engine-only settings.

use super::{Look, Provider, ProviderKind, ProviderState, store};
use crate::backend::{Found, Health, SignInExpiry};
use chausar_kernel::check_in::SIGN_IN_EXPIRY_PREFIX;
use chausar_kernel::rusqlite::{Connection, params};
use chausar_kernel::{DAY, Ms, Result, Tx, base, new_id};
use serde::{Deserialize, Serialize};

const ADVANCE: Ms = 7 * DAY;

#[derive(PartialEq, Eq, Serialize, Deserialize)]
struct Reading {
    stamp: SignInExpiry,
    account: Option<String>,
    client: String,
    revision: String,
    current: bool,
    shown: bool,
}

pub(crate) struct Warning {
    pub revision: String,
    pub expires_at: Ms,
    pub from: Ms,
}

fn key(id: &str) -> String {
    format!("{SIGN_IN_EXPIRY_PREFIX}{id}")
}

fn reading(db: &Connection, id: &str) -> Result<Option<Reading>> {
    base::setting(db, &key(id))?.map(serde_json::from_value).transpose().map_err(Into::into)
}

fn save(tx: &Tx, id: &str, reading: &Reading) -> Result<()> {
    // A successful repeated check needs no event and the public settings
    // surface never carries the private delivery record.
    tx.execute(
        "INSERT INTO settings(key,value,updated_at) VALUES(?1,?2,?3)
         ON CONFLICT(key) DO UPDATE SET value=?2,updated_at=?3",
        params![key(id), serde_json::to_string(reading)?, tx.now],
    )?;
    Ok(())
}

pub(super) fn forget(tx: &Tx, id: &str) -> Result<()> {
    tx.execute("DELETE FROM settings WHERE key=?", [key(id)])?;
    Ok(())
}

pub(super) fn suspend(tx: &Tx, id: &str) -> Result<()> {
    if let Some(mut r) = reading(tx, id)?.filter(|r| r.current) {
        r.current = false;
        save(tx, id, &r)?;
    }
    Ok(())
}

/// Reconfirm a login after the engine was away. Keep the previous delivery
/// mark so the same login can return without raising another notification.
pub(super) fn recheck(tx: &Tx) -> Result<()> {
    tx.execute(
        "UPDATE settings SET value=json_set(value,'$.current',json('false'))
         WHERE substr(key,1,length(?1))=?1 AND json_extract(value,'$.current')=1",
        params![SIGN_IN_EXPIRY_PREFIX],
    )?;
    Ok(())
}

pub(super) fn observe(tx: &Tx, p: &Provider, h: &Health, how: Look) -> Result<()> {
    if p.kind != ProviderKind::Program || !p.connected {
        return Ok(());
    }
    let signed_in = matches!(h.found, Found::Proven | Found::Unproven);
    if how == Look::Glance && signed_in {
        return Ok(()); // finding a program says nothing about its sign-in
    }
    let stamp = h.sign_in_expiry.filter(|s| how == Look::Check && signed_in && s.is_current(tx.now));
    let Some(stamp) = stamp else {
        return suspend(tx, &p.id);
    };
    let mut previous = reading(tx, &p.id)?;
    let account = h.account.as_deref().map(store::mark);
    if let Some(r) = previous
        .as_mut()
        .filter(|r| r.stamp == stamp && r.account == account && r.client == p.reach.client_id)
    {
        if !r.current {
            r.current = true;
            save(tx, &p.id, r)?;
        }
        return Ok(());
    }
    // Renewal may change only the deadline. Refresh an open settings row even
    // when the account, model list and connection state are otherwise identical.
    store::told(tx, &p.id)?;
    save(
        tx,
        &p.id,
        &Reading {
            stamp,
            account,
            client: p.reach.client_id.clone(),
            revision: new_id("sign_in"),
            current: true,
            shown: false,
        },
    )
}

pub(crate) fn warning(db: &Connection, p: &Provider, now: Ms) -> Result<Option<Warning>> {
    Ok(current(db, p, now)?.filter(|w| now >= w.from))
}

pub(super) fn current(db: &Connection, p: &Provider, now: Ms) -> Result<Option<Warning>> {
    if p.kind != ProviderKind::Program
        || !p.connected
        || p.disabled
        || matches!(p.state, ProviderState::NeedsSignIn | ProviderState::NotInstalled)
    {
        return Ok(None);
    }
    Ok(reading(db, &p.id)?.and_then(|r| {
        let from = r.stamp.expires_at.saturating_sub(ADVANCE);
        (r.current && r.client == p.reach.client_id && r.account == p.known_as && r.stamp.is_current(now))
            .then_some(Warning { revision: r.revision, expires_at: r.stamp.expires_at, from })
    }))
}

pub(crate) fn claim(tx: &Tx, id: &str, revision: &str) -> Result<bool> {
    let Some(mut r) = reading(tx, id)?.filter(|r| r.revision == revision && r.current && !r.shown) else {
        return Ok(false);
    };
    r.shown = true;
    save(tx, id, &r)?;
    Ok(true)
}
