//! The caller can never choose a target. A review is a snapshot of the current
//! login, not authority to delete it. The code proves fresh access to its mailbox.
use super::{changed, codes, device};
use chausar_kernel::rusqlite::{Connection, OptionalExtension, params};
use chausar_kernel::{Code, Ctx, DONE, Done, Effect, Error, Facts, Op, Result, Secret, Setup, vault};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct ReviewEmailDeletion {}

#[derive(Serialize, JsonSchema)]
struct EmailDeletionReview {
    account_id: String,
    email: String,
    review: String,
    active_sessions: i64,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct RequestDeletionCode {
    review: String,
    proof: String,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct DeleteEmailAccount {
    review: String,
    request_id: String,
    code: String,
    confirm: bool,
}

fn stale() -> Error {
    Error::new(Code::AuthRequired, "Review deletion again while signed in to this email account.")
}

fn review(c: &Ctx, db: &Connection, now: i64) -> Result<EmailDeletionReview> {
    let device = device(c, db)?;
    db.query_row(
        "SELECT a.id,a.email,s.generation,
            (SELECT count(*) FROM account_sessions WHERE account_id=a.id AND started_at<=?2 AND expires_at>?2)
         FROM account_sessions s JOIN email_accounts a ON a.id=s.account_id
         WHERE s.device=?1 AND s.started_at<=?2 AND s.expires_at>?2",
        params![device, now],
        |row| {
            let account_id: String = row.get(0)?;
            let email: String = row.get(1)?;
            let generation: String = row.get(2)?;
            // Every session of this identity is in scope, including later logins.
            // The count is informational. Only a change to THIS login voids review.
            let binding = format!("delete-v1\0{generation}\0{device}\0{account_id}\0{email}");
            Ok(EmailDeletionReview {
                account_id,
                email,
                review: hex::encode(Sha256::digest(binding)),
                active_sessions: row.get(3)?,
            })
        },
    )
    .optional()?
    .ok_or_else(stale)
}

fn current(c: &Ctx, db: &Connection, now: i64, seen: &str) -> Result<EmailDeletionReview> {
    let account = review(c, db, now)?;
    if account.review != seen {
        return Err(stale());
    }
    Ok(account)
}

pub(super) fn recipient(c: &Ctx, db: &Connection, now: i64, seen: &str) -> Result<String> {
    Ok(current(c, db, now, seen)?.email)
}

async fn facts(c: Ctx, input: Value, send: bool) -> Facts {
    let Some(seen) = input["review"].as_str() else { return Facts::default() };
    let Ok(account) = c.read(|db| current(&c, db, c.k.now(), seen)) else { return Facts::default() };
    Facts {
        account: Some(account.account_id),
        recipient: send.then_some(account.email),
        content: Some(account.review),
        ..Default::default()
    }
}

fn delete(c: &Ctx, input: DeleteEmailAccount) -> Result<Done> {
    if !input.confirm {
        return Err(Error::invalid("Confirm that you want to delete this email account permanently."));
    }
    let code = Secret::new(input.code);
    let cleared_browser_signins = c
        .write(|tx| {
            let account = current(c, tx, tx.now, &input.review)?;
            let purpose = codes::Purpose::Delete(&account.review);
            if !codes::matches(c, tx, &input.request_id, &account.email, &code, purpose)? {
                return Ok(None);
            }
            // Verification, revocation and erasure serialize with both reservation
            // and redemption. A delivery already in flight cannot reopen a missing row.
            codes::erase(c, tx, &account.email)?;
            super::handoff::forget_account(tx, &account.account_id)?;
            if let Some(erase) = c.k.ext::<crate::devices::page_reader::EraseAccountReader>() {
                (erase.0)(tx, &account.account_id)?;
            }
            let host_changed = tx.execute(
                "DELETE FROM account_sessions WHERE account_id=? AND device='host'",
                [&account.account_id],
            )? > 0;
            // Saved browser sign-ins belong to the host owner, across workspaces.
            let clear = host_changed || c.is_host_owner();
            let cleared = if clear {
                tx.invalidate_host_saved_signins();
                vault::clear_browser_saved_signins(tx)?
            } else {
                0
            };
            tx.execute("DELETE FROM account_sessions WHERE account_id=?", [&account.account_id])?;
            if tx.execute("DELETE FROM email_accounts WHERE id=?", [&account.account_id])? != 1 {
                return Err(stale());
            }
            changed(tx, host_changed)?;
            Ok(Some(cleared))
        })?
        .ok_or_else(codes::invalid)?;
    if cleared_browser_signins > 0 && !matches!(c.k.db().checkpoint(), Ok(true)) {
        tracing::warn!("the browser sign-in erasure will reach the database at the next checkpoint");
    }
    Ok(DONE)
}

pub(super) fn register(s: &mut Setup) {
    s.ops.add(
        Op::read("account.review_deletion", "Review deletion of your email account").ui_only(),
        |c: Ctx, _: ReviewEmailDeletion| async move { c.read(|db| review(&c, db, c.k.now())) },
    );
    s.ops.add(
        Op::new(Effect::Send, "account.request_deletion_code", "Email a code to delete your account")
            .ui_only()
            .facts_in(|c, i| facts(c, i, true))
            .shows(|_| vec![]),
        |c: Ctx, i: RequestDeletionCode| async move {
            codes::issue(c, codes::Purpose::Delete(&i.review), &i.proof).await
        },
    );
    s.ops.add(
        Op::new(Effect::Delete, "account.delete", "Permanently delete your email account on this server")
            .ui_only()
            .facts_in(|c, i| facts(c, i, false))
            .shows(|_| vec![]),
        |c: Ctx, i: DeleteEmailAccount| async move { delete(&c, i) },
    );
}
