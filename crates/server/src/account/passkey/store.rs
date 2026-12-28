use super::{Intent, Mode, PasskeyInfo, Status, Verified, proof_required, stale};
use chausar_kernel::rusqlite::{Connection, OptionalExtension, params};
use chausar_kernel::{Error, HOUR, MINUTE, Result, Tx, mark, new_id};
use serde_json::Value;
use uuid::Uuid;
use webauthn_rs::prelude::{AuthenticationResult, Passkey};

pub(super) const LIMIT: usize = 12;

pub(in crate::account) fn email_proved(tx: &Tx) -> Result<()> {
    tx.execute(
        "UPDATE account_sessions SET passkey_email_proof_until=? WHERE device='host'",
        [tx.now + 5 * MINUTE],
    )?;
    Ok(())
}

pub(in crate::account) fn on_start(tx: &Tx) -> Result<()> {
    // Also discard keys when the kernel detects a copy or rollback and changes the lineage.
    tx.execute("DELETE FROM account_passkeys WHERE lineage IS NOT ?", [mark::lineage(tx)?])?;
    Ok(())
}

struct HostLogin {
    account_id: String,
    generation: String,
    email_proof: Option<i64>,
}

fn host_login(db: &Connection, now: i64) -> Result<Option<HostLogin>> {
    Ok(db
        .query_row(
            "SELECT account_id,generation,passkey_email_proof_until FROM account_sessions
             WHERE device='host' AND started_at<=?1 AND expires_at>?1",
            [now],
            |r| Ok(HostLogin { account_id: r.get(0)?, generation: r.get(1)?, email_proof: r.get(2)? }),
        )
        .optional()?)
}

#[derive(PartialEq)]
struct Binding {
    lineage: String,
    host: Value,
    login: Option<String>,
}

impl Binding {
    fn read(db: &Connection, now: i64, host: Option<&HostLogin>) -> Result<Self> {
        Ok(Self {
            lineage: mark::lineage(db)?.ok_or_else(stale)?,
            host: crate::account::desktop_scope(db, now)?.1,
            login: host.map(|s| s.generation.clone()),
        })
    }
}

pub(super) struct BoundIntent {
    pub intent: Intent,
    pub account_id: String,
    pub handle: Uuid,
    pub email: String,
    pub email_proof: bool,
    binding: Binding,
}

impl BoundIntent {
    pub fn new(db: &Connection, now: i64, intent: Intent) -> Result<Self> {
        let host = host_login(db, now)?;
        let (account_id, email, email_proof) = match (&intent, &host) {
            (Intent::SignIn { email }, None) => {
                let email = crate::account::address(email)?.text();
                let account_id = db
                    .query_row("SELECT id FROM email_accounts WHERE email=?", [&email], |r| r.get(0))
                    .optional()?
                    .ok_or_else(super::no_passkey)?;
                (account_id, email, false)
            }
            (Intent::SignIn { .. }, Some(_)) => {
                return Err(Error::conflict("Sign out of the current account first."));
            }
            (
                Intent::Enroll { account_id, session, .. } | Intent::Remove { account_id, session, .. },
                Some(host),
            ) => {
                if account_id != &host.account_id || session != &host.generation {
                    return Err(stale());
                }
                let email =
                    db.query_row("SELECT email FROM email_accounts WHERE id=?", [&host.account_id], |r| {
                        r.get(0)
                    })?;
                (host.account_id.clone(), email, host.email_proof.is_some_and(|until| until > now))
            }
            (_, None) => return Err(proof_required()),
        };
        // Account IDs are minted as "acct_" followed by the engine's UUID.
        let handle =
            Uuid::parse_str(account_id.strip_prefix("acct_").ok_or_else(stale)?).map_err(|_| stale())?;
        let binding = Binding::read(db, now, host.as_ref())?;
        Ok(Self { intent, account_id, handle, email, email_proof, binding })
    }

    pub fn valid(&self, db: &Connection, now: i64) -> Result<bool> {
        let host = host_login(db, now)?;
        Ok(Binding::read(db, now, host.as_ref())? == self.binding
            && db.query_row(
                "SELECT EXISTS(SELECT 1 FROM email_accounts WHERE id=? AND email=?)",
                params![self.account_id, self.email],
                |r| r.get::<_, bool>(0),
            )?)
    }

    pub fn credentials(&self, db: &Connection) -> Result<Vec<(String, Passkey)>> {
        db.prepare("SELECT id,credential FROM account_passkeys WHERE account_id=? AND lineage=? ORDER BY id")?
            .query_map(params![self.account_id, self.binding.lineage], |r| {
                Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
            })?
            .map(|row| {
                let (id, key) = row?;
                Ok((id, serde_json::from_str(&key)?))
            })
            .collect::<Result<_>>()
    }

    fn use_email_proof(&self, tx: &Tx) -> Result<bool> {
        Ok(self.email_proof
            && tx.execute(
                "UPDATE account_sessions SET passkey_email_proof_until=NULL
                 WHERE device='host' AND account_id=? AND generation=? AND passkey_email_proof_until>?",
                params![self.account_id, self.binding.login, tx.now],
            )? == 1)
    }

    fn use_passkey(
        &self,
        tx: &Tx,
        proof: &AuthenticationResult,
        except: Option<&str>,
    ) -> Result<Option<String>> {
        let key: Option<(String, String)> = tx
            .query_row(
                "SELECT id,credential FROM account_passkeys
                 WHERE account_id=? AND lineage=? AND credential_id=? AND id IS NOT ?",
                params![self.account_id, self.binding.lineage, proof.cred_id().as_slice(), except],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?;
        let Some((id, serialized)) = key else { return Ok(None) };
        let mut passkey: Passkey = serde_json::from_str(&serialized)?;
        match passkey.update_credential(proof) {
            None => return Ok(None),
            Some(true) => {
                tx.execute(
                    "UPDATE account_passkeys SET credential=? WHERE id=?",
                    params![serde_json::to_string(&passkey)?, id],
                )?;
            }
            Some(false) => {}
        }
        Ok(Some(id))
    }

    fn authorize_change(
        &self,
        tx: &Tx,
        assertion: Option<AuthenticationResult>,
        except: Option<&str>,
    ) -> Result<bool> {
        match assertion {
            Some(proof) => Ok(self.use_passkey(tx, &proof, except)?.is_some()),
            None => self.use_email_proof(tx),
        }
    }

    pub fn apply(&self, tx: &Tx, verified: Verified) -> Result<Status> {
        if !self.valid(tx, tx.now)? {
            return Ok(Status::Expired);
        }
        let mode = match (&self.intent, verified) {
            (Intent::SignIn { .. }, Verified::Asserted(proof)) => {
                let Some(id) = self.use_passkey(tx, &proof, None)? else { return Ok(Status::Expired) };
                crate::account::codes::close(tx, Some("host"))?;
                tx.execute(
                    "INSERT OR REPLACE INTO account_sessions(device,account_id,started_at,expires_at,generation,passkey_id)
                     VALUES('host',?,?,?,?,?)",
                    params![self.account_id, tx.now, tx.now + HOUR, new_id("passkey_login"), id],
                )?;
                Mode::SignIn
            }
            (Intent::Enroll { label, .. }, Verified::Registered { passkey, proof }) => {
                let full: bool = tx.query_row(
                    "SELECT count(*)>=?3 FROM account_passkeys WHERE account_id=?1 AND lineage=?2",
                    params![self.account_id, self.binding.lineage, LIMIT as i64],
                    |r| r.get(0),
                )?;
                if full || !self.authorize_change(tx, proof, None)? {
                    return Ok(Status::Expired);
                }
                tx.execute(
                    "INSERT INTO account_passkeys(id,account_id,lineage,label,credential_id,credential,created_at)
                     VALUES(?,?,?,?,?,?,?)",
                    params![
                        new_id("passkey"),
                        self.account_id,
                        self.binding.lineage,
                        label,
                        passkey.cred_id().as_slice(),
                        serde_json::to_string(&passkey)?,
                        tx.now,
                    ],
                )?;
                Mode::Enroll
            }
            (Intent::Remove { id, .. }, Verified::Asserted(proof)) => {
                if !self.remove(tx, id, Some(proof))? {
                    return Ok(Status::Expired);
                }
                Mode::Remove
            }
            (Intent::Remove { id, .. }, Verified::Email) => {
                if !self.remove(tx, id, None)? {
                    return Ok(Status::Expired);
                }
                Mode::Remove
            }
            _ => return Ok(Status::Expired),
        };
        match mode {
            Mode::Enroll => crate::account::emit_update(tx, "account")?,
            Mode::SignIn | Mode::Remove => crate::account::host_session_changed(tx)?,
        }
        Ok(Status::Complete { mode })
    }

    fn remove(&self, tx: &Tx, id: &str, proof: Option<AuthenticationResult>) -> Result<bool> {
        let exists: bool = tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM account_passkeys WHERE id=? AND account_id=? AND lineage=?)",
            params![id, self.account_id, self.binding.lineage],
            |r| r.get(0),
        )?;
        if !exists || !self.authorize_change(tx, proof, Some(id))? {
            return Ok(false);
        }
        tx.execute(
            "DELETE FROM account_passkeys WHERE id=? AND account_id=? AND lineage=?",
            params![id, self.account_id, self.binding.lineage],
        )?;
        Ok(true)
    }
}

pub(super) fn status(db: &Connection, now: i64) -> Result<super::PasskeySetup> {
    let lineage = mark::lineage(db)?;
    let host = host_login(db, now)?;
    let Some(host) = host else {
        let can_sign_in =
            db.query_row("SELECT EXISTS(SELECT 1 FROM account_passkeys WHERE lineage=?)", [lineage], |r| {
                r.get(0)
            })?;
        return Ok(super::PasskeySetup {
            account_id: None,
            session: None,
            keys: Vec::new(),
            email_proof: false,
            can_sign_in,
            limit: LIMIT,
        });
    };
    let keys = db
        .prepare(
            "SELECT id,label,created_at FROM account_passkeys
             WHERE account_id=? AND lineage=? ORDER BY created_at,id",
        )?
        .query_map(params![host.account_id, lineage], |r| {
            Ok(PasskeyInfo { id: r.get(0)?, label: r.get(1)?, created_at: r.get(2)? })
        })?
        .collect::<chausar_kernel::rusqlite::Result<_>>()?;
    Ok(super::PasskeySetup {
        account_id: Some(host.account_id),
        session: Some(host.generation),
        keys,
        email_proof: host.email_proof.is_some_and(|until| until > now),
        can_sign_in: false,
        limit: LIMIT,
    })
}
