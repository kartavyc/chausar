use super::{EmailService, EmailSession, KEY, address, deletion, delivery, device, service};
use chausar_kernel::address::Address;
use chausar_kernel::rusqlite::{OptionalExtension, params};
use chausar_kernel::{Code, Ctx, DAY, Error, HOUR, MINUTE, Result, Secret, Tx, new_id};
use hmac::{Hmac, KeyInit, Mac};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

const LIFETIME: i64 = 10 * MINUTE;
const ATTEMPTS: i64 = 5;

chausar_kernel::machine! {
    EmailCode: "email_code" on "account_requests";
    states EmailCodeState {
        Sending = "sending" ("Checking the request and sending the code."),
        Open = "open" ("Waiting for the email code."),
        Used = "used" final ("Signed in with this code."),
        Closed = "closed" final ("This code can no longer be used."),
    }
    events CodeEvent { Sent = "sent", Use = "use", Close = "close" }
    Sending: Sent => Open, Close => Closed;
    Open: Use => Used, Close => Closed;
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(super) struct RequestEmailCode {
    email: String,
    proof: String,
}

#[derive(Serialize, JsonSchema)]
pub(super) struct EmailChallenge {
    request_id: String,
    expires_at: i64,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(super) struct VerifyEmail {
    email: String,
    request_id: String,
    code: String,
}

fn code() -> Result<Secret> {
    let mut digits = String::with_capacity(8);
    while digits.len() < 8 {
        let mut bytes = [0; 8];
        getrandom::fill(&mut bytes).map_err(|_| Error::internal("random code unavailable"))?;
        // Discard the partial last group so every digit has the same chance.
        for b in bytes.into_iter().filter(|b| *b < 250).take(8 - digits.len()) {
            digits.push(char::from(b'0' + b % 10));
        }
    }
    Ok(Secret::new(digits))
}

fn mac(c: &Ctx, tx: &Tx, fields: &[&str]) -> Result<Hmac<Sha256>> {
    let key = c.k.vault().get_in(tx, KEY)?.ok_or_else(missing)?;
    let mut tag = Hmac::<Sha256>::new_from_slice(key.expose().as_bytes())
        .map_err(|_| Error::internal("invalid account key"))?;
    for field in fields {
        tag.update(&(field.len() as u64).to_be_bytes());
        tag.update(field.as_bytes());
    }
    Ok(tag)
}

fn missing() -> Error {
    Error::missing("account", "Set up email sign-in on this computer first.")
}

pub(super) fn invalid() -> Error {
    Error::new(Code::AuthRequired, "This code is incorrect or no longer valid.")
        .recovery("Use the latest email on the device that requested it, or ask for a new code.")
}

pub(super) fn close(tx: &Tx, device: Option<&str>) -> Result<()> {
    let ids = tx
        .prepare(
            "SELECT id FROM account_requests WHERE (?1 IS NULL OR device=?1) AND state IN ('sending','open')",
        )?
        .query_map([device], |r| r.get::<_, String>(0))?
        .collect::<chausar_kernel::rusqlite::Result<Vec<_>>>()?;
    for id in ids {
        tx.advance::<EmailCode>(&id, CodeEvent::Close, None)?;
    }
    Ok(())
}

fn naming_namespace(offer: &str) -> String {
    format!("name_code_{}", crate::devices::hash(offer))
}

pub(super) fn close_naming(tx: &Tx, offer: &str) -> Result<()> {
    // Existing challenges also require the live offer when verified. New IDs let us
    // close its challenges immediately without touching a device's other email proofs.
    let ids = tx
        .prepare(
            "SELECT id FROM account_requests
             WHERE substr(id,1,length(?1)+1)=(?1 || '_') AND state IN ('sending','open')",
        )?
        .query_map([naming_namespace(offer)], |r| r.get::<_, String>(0))?
        .collect::<chausar_kernel::rusqlite::Result<Vec<_>>>()?;
    for id in ids {
        tx.advance::<EmailCode>(&id, CodeEvent::Close, None)?;
    }
    Ok(())
}

pub(super) fn prune(tx: &Tx) -> Result<()> {
    tx.execute(
        "DELETE FROM account_requests WHERE created_at<=? OR state IN ('used','closed')",
        [tx.now - LIFETIME],
    )?;
    tx.execute("DELETE FROM account_rate_limits WHERE created_at<=?", [tx.now - HOUR])?;
    tx.execute("DELETE FROM account_sessions WHERE expires_at<=?", [tx.now])?;
    Ok(())
}

#[derive(Clone, Copy)]
pub(super) enum Purpose<'a> {
    Login(&'a Address),
    Delete(&'a str),
    TeamName(&'a str),
}

impl Purpose<'_> {
    pub(super) fn operation(self) -> &'static str {
        match self {
            Self::Login(_) => "account.request_code",
            Self::Delete(_) => "account.request_deletion_code",
            Self::TeamName(_) => "team_names.request_code",
        }
    }

    fn name(self) -> &'static str {
        match self {
            // The handoff uses the existing code lifecycle and rate limits. Its MAC
            // binds a distinct purpose and offer, and cannot be used for normal sign-in.
            Self::Login(_) | Self::TeamName(_) => "login",
            Self::Delete(_) => "delete",
        }
    }

    fn device(self, c: &Ctx, db: &chausar_kernel::rusqlite::Connection, now: i64) -> Result<String> {
        match self {
            Self::TeamName(id) => {
                super::handoff::recipient_email(c, db, now, id).map(|(device, _, _)| device)
            }
            _ => Ok(device(c, db)?.to_owned()),
        }
    }

    fn verifier(self, c: &Ctx, tx: &Tx, id: &str, email: &str, code: &Secret) -> Result<Hmac<Sha256>> {
        let device = self.device(c, tx, tx.now)?;
        let device = device.as_str();
        match self {
            Self::Login(_) => mac(c, tx, &["code", id, device, email, code.expose()]),
            Self::Delete(review) => mac(c, tx, &["delete", id, device, email, review, code.expose()]),
            Self::TeamName(offer) => mac(c, tx, &["team_name", id, device, email, offer, code.expose()]),
        }
    }
}

fn destination(c: &Ctx, tx: &Tx, email: &str) -> Result<Vec<u8>> {
    Ok(mac(c, tx, &["destination", email])?.finalize().into_bytes().to_vec())
}

pub(super) fn erase(c: &Ctx, tx: &Tx, email: &str) -> Result<()> {
    let tag = destination(c, tx, email)?;
    if tx.execute("DELETE FROM account_requests WHERE destination=?", [tag])? == 0 {
        return Err(invalid());
    }
    Ok(())
}

fn reserve(
    c: &Ctx,
    tx: &Tx,
    purpose: Purpose<'_>,
    proof: &Secret,
    code: &Secret,
) -> Result<(EmailChallenge, EmailService, String)> {
    let device = purpose.device(c, tx, tx.now)?;
    let device = device.as_str();
    let config = service(c, tx)?.ok_or_else(missing)?;
    prune(tx)?;
    let expires_at = tx.now + LIFETIME;
    let (address, expires_at) = match purpose {
        Purpose::Login(email) => {
            if super::session(tx, device, tx.now)?.is_some() {
                return Err(Error::conflict("Sign out of the current email account first."));
            }
            (email.clone(), expires_at)
        }
        Purpose::Delete(seen) => (address(&deletion::recipient(c, tx, tx.now, seen)?)?, expires_at),
        Purpose::TeamName(id) => {
            let (_, email, deadline) = super::handoff::recipient_email(c, tx, tx.now, id)?;
            (address(&email)?, expires_at.min(deadline))
        }
    };
    let email = address.text();
    let mailbox = mac(c, tx, &["mailbox", &address.key()])?.finalize().into_bytes().to_vec();
    if matches!(purpose, Purpose::Delete(_))
        && tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM account_requests WHERE legacy_mailbox=?)",
            [&mailbox],
            |r| r.get::<_, bool>(0),
        )?
    {
        return Err(Error::conflict("An earlier sign-in code may still work. Try again in ten minutes."));
    }
    let proof = Sha256::digest(proof.expose().as_bytes()).to_vec();
    let new_address: bool =
        tx.query_row("SELECT NOT EXISTS(SELECT 1 FROM email_accounts WHERE email=?)", [&email], |r| {
            r.get(0)
        })?;
    // Check and reserve together, before either network call. Include failed attempts and
    // aliases in the limits, but always verify the exact address the code went to.
    // Use a separate device tag in the rate history. During the first hour
    // after upgrade, include any legacy entries that still name this device.
    let device_tag = hex::encode(mac(c, tx, &["device", device])?.finalize().into_bytes());
    let busy: bool = tx.query_row(
        "SELECT count(*)>=30 OR count(*) FILTER(WHERE device IN (?1,?6))>=10
            OR count(*) FILTER(WHERE mailbox=?2)>=5
            OR count(*) FILTER(WHERE (mailbox=?2 OR device IN (?1,?6)) AND created_at>?3)>0
            OR (?4 AND count(*) FILTER(WHERE new_address=1)>=5)
            OR count(*) FILTER(WHERE proof=?5)>0 FROM account_rate_limits",
        params![device_tag, mailbox, tx.now - MINUTE, new_address, proof, device],
        |r| r.get(0),
    )?;
    if busy {
        return Err(Error::new(Code::RateLimited, "Wait before requesting another email code.")
            .recovery("Do a fresh person check in a minute. Hourly limits also apply."));
    }
    close(tx, Some(device))?;
    let id = match purpose {
        Purpose::TeamName(offer) => new_id(&naming_namespace(offer)),
        _ => new_id("email"),
    };
    let verifier = purpose.verifier(c, tx, &id, &email, code)?.finalize().into_bytes().to_vec();
    let destination = destination(c, tx, &email)?;
    tx.execute(
        "INSERT INTO account_rate_limits(device,mailbox,proof,new_address,created_at) VALUES(?,?,?,?,?)",
        params![device_tag, mailbox, proof, new_address, tx.now],
    )?;
    tx.execute(
        "INSERT INTO account_requests(id,device,destination,purpose,verifier,state,created_at,updated_at)
         VALUES(?,?,?,?,?,'sending',?,?)",
        params![id, device, destination, purpose.name(), verifier, tx.now, tx.now],
    )?;
    Ok((EmailChallenge { request_id: id, expires_at }, config, email))
}

pub(super) async fn request(c: Ctx, input: RequestEmailCode) -> Result<EmailChallenge> {
    let email = address(&input.email)?;
    issue(c, Purpose::Login(&email), &input.proof).await
}

pub(super) async fn issue(c: Ctx, purpose: Purpose<'_>, proof: &str) -> Result<EmailChallenge> {
    let proof = Secret::new(proof.trim());
    if proof.expose().is_empty() || proof.expose().len() > 2048 {
        return Err(delivery::check_failed());
    }
    let code = code()?;
    let (challenge, config, email) = c.write(|tx| reserve(&c, tx, purpose, &proof, &code))?;
    let id = &challenge.request_id;
    let active = |db: &chausar_kernel::rusqlite::Connection| {
        if let Purpose::Delete(seen) = purpose {
            deletion::recipient(&c, db, c.k.now(), seen)?;
        }
        let open: bool = db.query_row(
            "SELECT EXISTS(SELECT 1 FROM account_requests WHERE id=? AND device=? AND state='sending')",
            params![id, purpose.device(&c, db, c.k.now())?],
            |r| r.get(0),
        )?;
        if !open || c.k.now() >= challenge.expires_at {
            return Err(invalid());
        }
        Ok(())
    };
    let delivered = async {
        delivery::check(&c, &config, id, &proof, purpose).await?;
        c.read(active)?;
        if let Some(ws) = c.workspace_opt()
            && c.k.is_forgotten(&ws, std::slice::from_ref(&email), None)?.contains(&true)
        {
            return Err(Error::new(
                Code::Denied,
                "This person asked to be forgotten, so Chausar does not contact them.",
            ));
        }
        delivery::send(&c, &config, id, &email, &code, purpose, || c.read(active)).await?;
        c.write(|tx| {
            active(tx)?;
            tx.advance::<EmailCode>(id, CodeEvent::Sent, None)?;
            Ok(())
        })
    }
    .await;
    if let Err(e) = delivered {
        c.write(|tx| {
            if tx.query_row(
                "SELECT EXISTS(SELECT 1 FROM account_requests WHERE id=? AND state='sending')",
                [id],
                |r| r.get::<_, bool>(0),
            )? {
                tx.advance::<EmailCode>(id, CodeEvent::Close, None)?;
            }
            Ok(())
        })?;
        return Err(e);
    }
    Ok(challenge)
}

// Return false on a miss: an error inside the transaction would roll back the attempt.
pub(super) fn matches(
    c: &Ctx,
    tx: &Tx,
    id: &str,
    email: &str,
    code: &Secret,
    purpose: Purpose<'_>,
) -> Result<bool> {
    let device = purpose.device(c, tx, tx.now)?;
    let row = tx
        .query_row(
            "SELECT verifier,attempts,created_at FROM account_requests
             WHERE id=? AND device=? AND purpose=? AND state='open'",
            params![id, device, purpose.name()],
            |r| Ok((r.get::<_, Vec<u8>>(0)?, r.get::<_, i64>(1)?, r.get::<_, i64>(2)?)),
        )
        .optional()?;
    let Some((verifier, attempts, created)) = row else { return Ok(false) };
    if tx.now < created || tx.now >= created + LIFETIME {
        tx.advance::<EmailCode>(id, CodeEvent::Close, None)?;
        return Ok(false);
    }
    if code.expose().len() != 8 || purpose.verifier(c, tx, id, email, code)?.verify_slice(&verifier).is_err()
    {
        tx.execute("UPDATE account_requests SET attempts=attempts+1 WHERE id=?", [id])?;
        if attempts + 1 >= ATTEMPTS {
            tx.advance::<EmailCode>(id, CodeEvent::Close, None)?;
        }
        return Ok(false);
    }
    Ok(true)
}

#[cfg(test)]
pub(super) fn open_login_fixture(c: &Ctx, email: &str, proof: &str) -> Result<(String, Secret)> {
    let email = address(email)?;
    let code = code()?;
    c.write(|tx| {
        let (challenge, _, _) = reserve(c, tx, Purpose::Login(&email), &Secret::new(proof), &code)?;
        tx.advance::<EmailCode>(&challenge.request_id, CodeEvent::Sent, None)?;
        Ok((challenge.request_id, code))
    })
}

#[cfg(test)]
pub(super) fn open_deletion_fixture(c: &Ctx, review: &str, code: &Secret) -> Result<String> {
    c.write(|tx| {
        let id = "synthetic_deletion_request";
        let email = deletion::recipient(c, tx, tx.now, review)?;
        let tag = destination(c, tx, &email)?;
        let purpose = Purpose::Delete(review);
        let verifier = purpose.verifier(c, tx, id, &email, code)?.finalize().into_bytes().to_vec();
        tx.execute(
            "INSERT INTO account_requests(id,device,destination,purpose,verifier,state,created_at,updated_at)
             VALUES(?,?,?,?,?,'open',?,?)",
            params![id, device(c, tx)?, tag, purpose.name(), verifier, tx.now, tx.now],
        )?;
        Ok(id.to_owned())
    })
}

pub(super) fn verify(c: &Ctx, input: VerifyEmail) -> Result<EmailSession> {
    let address = address(&input.email)?;
    let email = address.text();
    let code = Secret::new(input.code);
    let result = c.write(|tx| {
        let device = device(c, tx)?;
        if !matches(c, tx, &input.request_id, &email, &code, Purpose::Login(&address))? {
            return Ok(None);
        }
        tx.advance::<EmailCode>(&input.request_id, CodeEvent::Use, None)?;
        super::install_session(tx, device, &email, 30 * DAY, "login")?;
        if device == "host" {
            super::passkey::email_proved(tx)?;
        }
        super::session(tx, device, tx.now)
    })?;
    result.ok_or_else(invalid)
}
