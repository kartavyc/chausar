//! An owner can review a saved connection without starting a program or asking a model.
//! Only report whether the client is in use, never the chats, jobs or workspace names.
use super::{Desk, Provider, sign_in_expiry, store};
use chausar_kernel::{Ctx, Error, Ms, Result, rusqlite::Connection};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub(crate) struct ConnectionReview {
    pub revision: String,
    /// Identity for viewing an account as its usage changes. Changing the
    /// connection still requires the full impact revision above.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub account_revision: Option<String>,
    /// A caller holds this client for work. Copies of the same handle count only once.
    pub in_use: bool,
    /// Work parked specifically on this connection, including its plan limit.
    pub waiting: bool,
    pub backup: bool,
    pub expires_soon: bool,
    /// The current subscription deadline, never a quota or token refresh time.
    pub expires_at: Option<Ms>,
}

impl Desk {
    pub(super) fn continuity(&self, db: &Connection, p: &Provider, c: &Ctx) -> Result<ConnectionReview> {
        let id = &p.id;
        let in_use = self.hub.entry(id).is_some_and(|e| e.in_use());
        let waiting = db.query_row(
            "SELECT EXISTS(SELECT 1 FROM jobs WHERE state='waiting' AND wait_for IN (?1,?2))",
            [format!("provider:{id}"), format!("provider-limit:{id}")],
            |r| r.get(0),
        )?;
        let backup = store::choices(db)?.fallback.iter().any(|c| c.provider_id.as_ref() == Some(id));
        let now = c.k.now();
        let warning = sign_in_expiry::current(db, p, now)?;
        let expires_soon = warning.as_ref().is_some_and(|w| now >= w.from);
        let expires_at = warning.as_ref().map(|w| w.expires_at);
        // A switch back to the same login or a revoke/regrant must also end a review.
        let last: Option<i64> = db.query_row(
            "SELECT max(seq) FROM events WHERE topic='providers' AND entity_id=?
             AND kind IN ('review_account_changed','access_revoked')",
            [id],
            |r| r.get(0),
        )?;
        let identity = (c.workspace().ok(), id, &p.name, &p.reach, &p.account, &p.known_as, &p.version, last);
        let account_revision = Some(hex::encode(Sha256::digest(serde_json::to_vec(&identity)?)));
        let impact = (
            p.state,
            p.connected,
            p.disabled,
            p.default,
            backup,
            in_use,
            waiting,
            expires_soon,
            warning.map(|w| w.revision),
        );
        let revision = hex::encode(Sha256::digest(serde_json::to_vec(&(identity, impact))?));
        Ok(ConnectionReview { revision, account_revision, in_use, waiting, backup, expires_soon, expires_at })
    }

    // Older callers may omit this optimistic concurrency check. It never grants access.
    pub(super) fn reviewed_connection(
        &self,
        db: &Connection,
        id: &str,
        reviewed: Option<&str>,
        c: &Ctx,
    ) -> Result<()> {
        let p = store::get(db, id)?;
        let stale = match reviewed {
            None => p.codex_account.is_some() && p.connected,
            Some(revision) => !p.connected || self.continuity(db, &p, c)?.revision != revision,
        };
        if stale {
            return Err(Error::conflict(
                "The model, server or usual AI changed. Refresh the list and choose again.",
            )
            .data(serde_json::json!({"need":"connection_review"})));
        }
        Ok(())
    }
}
