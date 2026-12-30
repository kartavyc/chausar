//! Optional identities on this engine. A session belongs to the authenticated owner device.
//! It is never a bearer credential, a device pairing, or a grant to a workspace.
mod codes;
mod deletion;
mod delivery;
mod handoff;
pub(super) use handoff::leave_device;
mod organization;
pub(crate) mod parity;
mod passkey;
#[cfg(test)]
mod tests;

use chausar_kernel::address::Address;
use chausar_kernel::rusqlite::{Connection, OptionalExtension, params};
use chausar_kernel::{
    Actor, Code, Ctx, DONE, Done, Effect, Empty, Error, Facts, Kernel, Op, Result, Secret, Setup, Tx, Vault,
    new_id,
};
use chausar_net::Url;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

const SERVICE: &str = "account:service";
const REVISION: &str = "account:configuration_revision";
const KEY: &str = "account:verifier";
const DESKTOP_REVISION: &str = "account:desktop_revision";

#[derive(Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct EmailService {
    sender: String,
    check_url: String,
    turnstile_secret: String,
    resend_key: String,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct ConfigureEmail {
    expected_revision: String,
    service: Option<EmailService>,
    // Omitting the service must never turn it off accidentally.
    disable: bool,
}

#[derive(Serialize, JsonSchema)]
struct EmailSession {
    account_id: String,
    email: String,
    expires_at: i64,
}

#[derive(Serialize, JsonSchema)]
struct EmailAccountStatus {
    can_configure: bool,
    configuration_revision: Option<String>,
    check_url: Option<String>,
    session: Option<EmailSession>,
}

fn denied() -> Error {
    Error::new(Code::Denied, "Use this computer or a securely connected owner device for email sign-in.")
}

fn device<'a>(c: &'a Ctx, db: &Connection) -> Result<&'a str> {
    if c.is_host_owner() {
        return Ok("host");
    }
    if c.actor == Actor::Owner
        && let Some(id) = c.protected_device()
        && db.query_row(
            "SELECT EXISTS(SELECT 1 FROM devices WHERE id=? AND role='owner' AND revoked_at IS NULL)",
            [id],
            |r| r.get::<_, bool>(0),
        )?
    {
        return Ok(id);
    }
    Err(denied())
}

fn address(raw: &str) -> Result<Address> {
    let text = raw.trim();
    let address = Address::parse(text, Some("email"))?;
    if text.len() > 254 || !address.text().eq_ignore_ascii_case(text) {
        return Err(Error::invalid("Enter just one email address."));
    }
    Ok(address)
}

fn service(c: &Ctx, db: &Connection) -> Result<Option<EmailService>> {
    c.k.vault()
        .versioned_in(db, SERVICE)?
        .map(|(s, _)| {
            serde_json::from_str(s.expose())
                .map_err(|_| Error::unavailable("Set up email sign-in again on this computer."))
        })
        .transpose()
}

// The public revision is independent of the credentials and of the vault's private
// fingerprint. Keep it across disable so an old first-time setup cannot silently win.
fn configuration(c: &Ctx, db: &Connection) -> Result<(Option<EmailService>, String)> {
    let service = service(c, db)?;
    let revision = match c.k.vault().versioned_in(db, REVISION)? {
        Some((id, _)) => id.expose().to_owned(),
        None if service.is_some() => "legacy".to_owned(),
        None => "initial".to_owned(),
    };
    Ok((service, revision))
}

fn configure(c: &Ctx, input: ConfigureEmail) -> Result<Done> {
    if !c.is_host_owner() {
        return Err(Error::new(Code::Denied, "Only the owner on this computer can set up email sign-in."));
    }
    let next = match (input.disable, input.service) {
        (true, None) => None,
        (false, Some(mut s)) => {
            s.sender = address(&s.sender)?.text();
            let valid =
                |key: &str| !key.is_empty() && key.len() <= 1024 && key.bytes().all(|b| b.is_ascii_graphic());
            if !valid(&s.turnstile_secret) || !valid(&s.resend_key) {
                return Err(Error::invalid("Enter both the Turnstile secret and the Resend key."));
            }
            if !Url::parse(&s.check_url).is_ok_and(|u| {
                u.scheme() == "https"
                    && u.domain().is_some()
                    && u.username().is_empty()
                    && u.password().is_none()
                    && u.query().is_none()
                    && u.fragment().is_none()
            }) {
                return Err(Error::invalid(
                    "Enter the HTTPS address of your Turnstile page without any parameters.",
                ));
            }
            Some(Secret::new(serde_json::to_string(&s)?))
        }
        _ => return Err(Error::invalid("Enter the email settings or turn off email sign-in.")),
    };
    c.write(|tx| {
        if input.expected_revision != configuration(c, tx)?.1 {
            return Err(Error::conflict("Email sign-in settings changed. Review them and try again."));
        }
        c.k.vault().put(tx, REVISION, &Secret::new(new_id("email_settings")))?;
        codes::close(tx, None)?;
        tx.execute("DELETE FROM account_sessions", [])?;
        if let Some(config) = next {
            c.k.vault().put(tx, SERVICE, &config)?;
            if c.k.vault().get_in(tx, KEY)?.is_none() {
                let mut bytes = [0; 32];
                getrandom::fill(&mut bytes).map_err(|_| Error::internal("account key unavailable"))?;
                c.k.vault().put(tx, KEY, &Secret::new(hex::encode(bytes)))?;
            }
        } else {
            Vault::remove_named(tx, SERVICE)?;
            Vault::remove_named(tx, KEY)?;
        }
        host_session_changed(tx)?;
        Ok(DONE)
    })
}

fn session(db: &Connection, device: &str, now: i64) -> Result<Option<EmailSession>> {
    Ok(db.query_row(
        "SELECT a.id,a.email,s.expires_at FROM account_sessions s JOIN email_accounts a ON a.id=s.account_id
         WHERE s.device=? AND s.started_at<=? AND s.expires_at>?",
        params![device, now, now],
        |r| Ok(EmailSession { account_id: r.get(0)?, email: r.get(1)?, expires_at: r.get(2)? }),
    ).optional()?)
}

pub(super) fn signed_in_reader(db: &Connection, device: &str, now: i64) -> Result<Option<String>> {
    Ok(session(db, device, now)?.map(|s| format!("account:{}", s.account_id)))
}

/// Management follows the host account. Access also follows the specific host login
/// and cannot survive sign-out, a later sign-in, or restoring an earlier engine.
pub fn desktop_scope(db: &Connection, now: i64) -> Result<(Value, Value)> {
    let (revision, account): (Option<String>, Option<String>) = db.query_row(
        "SELECT (SELECT value FROM settings WHERE key=?1),
                (SELECT a.id FROM account_sessions s JOIN email_accounts a ON a.id=s.account_id
                 WHERE s.device='host' AND s.started_at<=?2 AND s.expires_at>?2)",
        params![DESKTOP_REVISION, now],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?;
    let revision = revision.as_deref().map(serde_json::from_str::<Value>).transpose()?;
    let restored = chausar_kernel::mark::last_put_back(db)?.map(|p| p.noticed_at);
    let session = json!([revision, account.is_some(), restored]);
    let account = match account {
        Some(id) => json!(["account", id]),
        None => json!(["signed-out", revision, restored]),
    };
    Ok((account, session))
}

fn host_session_changed(tx: &Tx) -> Result<()> {
    // A desktop attachment can outlive the account session. Revoke its vault
    // access in the same commit that changes the host scope.
    tx.invalidate_host_saved_signins();
    tx.execute(
        "INSERT INTO settings(key,value,updated_at) VALUES(?1,?2,?3)
         ON CONFLICT(key) DO UPDATE SET value=excluded.value, updated_at=excluded.updated_at",
        params![DESKTOP_REVISION, json!(new_id("account_change")).to_string(), tx.now],
    )?;
    emit_update(tx, "account")
}

fn session_changed(tx: &Tx, host_changed: bool) -> Result<()> {
    if host_changed {
        host_session_changed(tx)
    } else {
        // Host windows use account.updated to reset desktop identity state.
        emit_update(tx, "account_sessions")
    }
}

// Tell other open windows to refresh without putting the identity on the event feed.
fn emit_update(tx: &Tx, topic: &str) -> Result<()> {
    tx.emit(chausar_kernel::NewEvent {
        workspace_id: None,
        topic: topic.into(),
        kind: "updated".into(),
        entity_id: "account".into(),
        data: serde_json::json!({}),
    })?;
    Ok(())
}

// Remove the binding on demotion too. A later promotion is a different grant.
pub(super) fn disconnect(tx: &Tx, device: &str) -> Result<()> {
    codes::close(tx, Some(device))?;
    if tx.execute("DELETE FROM account_sessions WHERE device=?", [device])? > 0 || device == "host" {
        session_changed(tx, device == "host")?;
    }
    Ok(())
}

fn install_session(tx: &Tx, device: &str, email: &str, lifetime: i64, generation: &str) -> Result<()> {
    let exists: bool =
        tx.query_row("SELECT EXISTS(SELECT 1 FROM email_accounts WHERE email=?)", [email], |r| r.get(0))?;
    if !exists {
        if let Some(limit) = chausar_kernel::provisioning::email_account_limit(tx)? {
            let count: i64 = tx.query_row("SELECT count(*) FROM email_accounts", [], |row| row.get(0))?;
            if count >= limit {
                return Err(Error::new(Code::Denied, "This server has reached its email account limit.")
                    .recovery("Ask the server owner to raise the email account limit."));
            }
        }
        tx.execute(
            "INSERT INTO email_accounts(id,email,created_at) VALUES(?,?,?)",
            params![new_id("acct"), email, tx.now],
        )?;
    }
    tx.execute(
        "INSERT OR REPLACE INTO account_sessions(device,account_id,started_at,expires_at,generation)
         SELECT ?,id,?,?,? FROM email_accounts WHERE email=?",
        params![device, tx.now, tx.now + lifetime, new_id(generation), email],
    )?;
    session_changed(tx, device == "host")
}

fn sign_out(c: &Ctx, tx: &Tx) -> Result<Done> {
    disconnect(tx, device(c, tx)?)?;
    Ok(DONE)
}

/// Discard account credentials and delegated authority on explicit restore, even when the
/// event sequence and lineage match the current database. Older backups may lack these tables.
pub fn clear_restored_account_credentials(db: &mut Connection) -> chausar_kernel::rusqlite::Result<()> {
    let tx = db.transaction()?;
    // A session contains any fresh email proof. Delete sessions first because they can reference a key.
    for table in [
        "account_sessions",
        "account_requests",
        "account_passkeys",
        "team_name_offers",
        "team_name_grants",
        "device_team_admins",
        "dashboard_page_fields",
    ] {
        let exists = tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM main.sqlite_master WHERE type='table' AND name=?)",
            [table],
            |r| r.get::<_, bool>(0),
        )?;
        if exists {
            tx.execute(&format!("DELETE FROM main.{table}"), [])?;
        }
    }
    let has_settings: bool = tx.query_row(
        "SELECT EXISTS(SELECT 1 FROM main.sqlite_master WHERE type='table' AND name='settings')",
        [],
        |r| r.get(0),
    )?;
    if has_settings {
        tx.execute("DELETE FROM main.settings WHERE key='account:machine-tokens'", [])?;
    }
    tx.commit()
}

// Keep the startup checks for a copy or rollback detected outside explicit restore.
pub(super) fn on_start(k: &Kernel) -> Result<()> {
    k.db().write(|tx| {
        if let Some(restore) = chausar_kernel::mark::last_put_back(tx)? {
            tx.execute("DELETE FROM account_sessions WHERE started_at<=?", [restore.noticed_at])?;
            tx.execute("DELETE FROM account_requests WHERE created_at<=?", [restore.noticed_at])?;
        }
        handoff::on_start(tx)?;
        passkey::on_start(tx)?;
        codes::prune(tx)
    })
}

pub(super) fn register(s: &mut Setup, sessions: std::sync::Arc<crate::devices::Sessions>) {
    s.machine::<codes::EmailCode>();
    deletion::register(s);
    handoff::register(s);
    organization::register(s);
    parity::register(s, sessions);
    passkey::register(s);
    s.ops.add(
        Op::read("account.status", "Check email sign-in on this device").ui_only(),
        |c: Ctx, _: Empty| async move {
            c.read(|db| {
                // Never pair an old setup screen with the revision of a newer configuration.
                let snapshot = db.unchecked_transaction()?;
                let device = device(&c, &snapshot)?;
                let (service, revision) = configuration(&c, &snapshot)?;
                Ok(EmailAccountStatus {
                    can_configure: c.is_host_owner(),
                    configuration_revision: c.is_host_owner().then_some(revision),
                    check_url: service.map(|s| s.check_url),
                    session: session(&snapshot, device, c.k.now())?,
                })
            })
        },
    );
    s.ops.add(
        Op::new(Effect::Admin, "account.configure", "Set up email sign-in").ui_only().shows(|_| vec![]),
        |c: Ctx, i: ConfigureEmail| async move { configure(&c, i) },
    );
    s.ops.add(
        Op::new(Effect::Send, "account.request_code", "Email a sign-in code")
            .ui_only()
            .facts(|i| Facts {
                recipient: i["email"].as_str().and_then(|s| address(s).ok()).map(|a| a.text()),
                ..Default::default()
            })
            .shows(|_| vec![]),
        codes::request,
    );
    s.ops.add(
        Op::new(Effect::Admin, "account.verify", "Sign in with an email code").ui_only().shows(|_| vec![]),
        |c: Ctx, i: codes::VerifyEmail| async move { codes::verify(&c, i) },
    );
    s.ops.add(
        Op::new(Effect::Admin, "account.sign_out", "Sign out of the email account on this device").ui_only(),
        |c: Ctx, _: Empty| async move {
            if c.is_host_owner() { organization::sign_out_host(&c) } else { c.write(|tx| sign_out(&c, tx)) }
        },
    );
}
