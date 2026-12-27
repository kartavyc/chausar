//! Employer letters must come from a ready email connection the owner assigned to this candidate.
//! Read the binding in the same database snapshot as the review or dispatch that relies on it.

use crate::db::opt;
use chausar_connect::connection::{self, ConnectionState};
use chausar_kernel::address::Address;
use chausar_kernel::rusqlite::{Connection, params};
use chausar_kernel::{Code, Error, Result};

pub(crate) fn required() -> Error {
    Error::new(
        Code::NotAllowedNow,
        "Assign a connected email account to this candidate before using it for employer emails.",
    )
}

pub(crate) fn owns(db: &Connection, ws: &str, candidate: &str, id: &str) -> Result<bool> {
    let record = opt(
        db,
        "SELECT o.id FROM careers_candidates c JOIN objects o ON o.id=c.record_id AND o.workspace_id=c.workspace_id
         WHERE c.id=? AND c.workspace_id=? AND o.type='candidate' AND o.project_key=c.id
           AND o.archived_at IS NULL AND o.merged_into IS NULL",
        params![candidate, ws],
        |r| r.get::<_, String>(0),
    )?;
    let Some(record) = record else { return Ok(false) };
    let mailbox = match connection::get(db, ws, id) {
        Ok(mailbox) => mailbox,
        Err(e) if e.code == Code::NotFound => return Ok(false),
        Err(e) => return Err(e),
    };
    Ok(mailbox.state == ConnectionState::Ready
        && !mailbox.orphaned
        && matches!(mailbox.connector.as_str(), "gmail" | "outlook" | "mail")
        && mailbox.belongs_to.is_some_and(|b| b.type_ == "candidate" && b.id == record)
        && mailbox
            .account
            .and_then(|a| a.email)
            .is_some_and(|email| Address::parse(&email, Some("email")).is_ok()))
}

pub(crate) fn require(db: &Connection, ws: &str, candidate: &str, id: &str) -> Result<()> {
    if owns(db, ws, candidate, id)? { Ok(()) } else { Err(required()) }
}
