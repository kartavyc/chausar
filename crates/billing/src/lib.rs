//! One optional billing connection per engine. Only the owner can connect it or ask
//! for figures. Managed orders require a separate explicit review and credential.
mod managed;
mod provider;
#[cfg(test)]
mod tests;

use chausar_kernel::{
    Actor, Code, Ctx, DONE, Done, Effect, Empty, Error, Forget, Kept, Module, NewEvent, Op, Result, Secret,
    Setup, Tx, Vault,
    forget::{Held, ReadOnly},
    hold::Waking,
    kernel::OwnerDevices,
    new_id,
    rusqlite::Connection,
};
use provider::{BillingActionKind, BillingSnapshot, fetch, identifier, origin};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

const CONNECTION: &str = "billing:connection";
// Separate by connection, so a concurrent reconnect between two reads cannot
// send the new provider's token to the old provider's address.
fn token_name(id: &str) -> String {
    format!("billing:{id}:token")
}

pub struct Billing;

#[derive(Serialize, Deserialize, JsonSchema)]
struct BillingConnection {
    id: String,
    origin: String,
    account: String,
    server: String,
    /// Hint from the last verified snapshot. Review always reads fresh terms.
    #[serde(default)]
    commercial_plans: bool,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct BillingSetup {
    origin: String,
    account: String,
    server: String,
    token: String,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct BillingRead {
    connection: String,
    after: Option<i64>,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct BillingReview {
    connection: String,
    revision: i64,
    kind: BillingActionKind,
    plan: Option<String>,
}

#[derive(Serialize, Deserialize)]
struct Saved {
    connection: BillingConnection,
    revision: i64,
    fingerprint: [u8; 32],
}

fn changed() -> Error {
    Error::conflict("The billing account or its details have changed.")
        .recovery("Refresh billing and review the current details.")
}

fn denied() -> Error {
    Error::new(Code::Denied, "Only the owner can use billing.")
}

// A paired owner has the same actor as the host. The server rotates the
// device grant on promotion, even if the device has already regained access.
#[derive(PartialEq)]
enum OwnerGrant {
    Host,
    Device(String),
}

impl OwnerGrant {
    fn current(c: &Ctx, db: &Connection) -> Result<Self> {
        if c.is_host_owner() {
            return Ok(Self::Host);
        }
        if c.actor == Actor::Owner
            && let Some(id) = c.protected_device()
            && let Some(devices) = c.k.ext::<OwnerDevices>()
            && let Some(device) = (devices.0)(db, id)?
        {
            return Ok(Self::Device(device.grant));
        }
        Err(denied())
    }

    fn check(&self, c: &Ctx, db: &Connection) -> Result<()> {
        if *self != Self::current(c, db)? {
            return Err(denied());
        }
        Ok(())
    }
}

// Read credentials and device authority from one SQLite snapshot, without
// holding the writer while opening the vault or waiting for the provider.
fn read_as_owner<T>(c: &Ctx, read: impl FnOnce(&Connection, OwnerGrant) -> Result<T>) -> Result<T> {
    c.read(|db| {
        let tx = db.unchecked_transaction()?;
        read(&tx, OwnerGrant::current(c, &tx)?)
    })
}

fn saved(c: &Ctx, db: &Connection) -> Result<Option<Saved>> {
    c.k.vault()
        .versioned_in(db, CONNECTION)?
        .map(|(v, _)| {
            serde_json::from_str(v.expose()).map_err(|_| Error::internal("invalid billing connection"))
        })
        .transpose()
}

fn current(c: &Ctx, db: &Connection, id: &str) -> Result<Saved> {
    saved(c, db)?.filter(|s| s.connection.id == id).ok_or_else(changed)
}

fn save(c: &Ctx, tx: &Tx, s: &Saved) -> Result<()> {
    c.k.vault().put(tx, CONNECTION, &Secret::new(serde_json::to_string(s)?))
}

fn notify(tx: &Tx) -> Result<Done> {
    tx.emit(NewEvent {
        workspace_id: None,
        topic: "billing".into(),
        kind: "updated".into(),
        entity_id: "billing".into(),
        data: serde_json::Value::Null,
    })?;
    Ok(DONE)
}

fn valid_token(token: &str) -> bool {
    (12..=4096).contains(&token.len())
        && token.bytes().all(|b| b.is_ascii_alphanumeric() || b"-._~+/=".contains(&b))
}

async fn connect(c: Ctx, i: BillingSetup) -> Result<Done> {
    let grant = read_as_owner(&c, |db, grant| {
        if saved(&c, db)?.is_some() {
            return Err(changed());
        }
        Ok(grant)
    })?;
    if !identifier(&i.account) || !identifier(&i.server) {
        return Err(Error::invalid("Use the account and server IDs from your billing provider.")
            .recovery("Use letters, numbers, hyphens or underscores."));
    }
    if !valid_token(&i.token) || [&i.origin, &i.account, &i.server].iter().any(|s| s.contains(&i.token)) {
        return Err(Error::invalid("Enter a separate read-only billing token."));
    }
    let url = origin(&i.origin)?;
    if chausar_net::secret::this_computer(&url) && !c.is_host_owner() {
        return Err(Error::new(Code::Denied, "Connect a local billing provider on this computer."));
    }
    let token = Secret::new(i.token);
    let mut connection = BillingConnection {
        id: new_id("billing"),
        origin: url.origin().ascii_serialization(),
        account: i.account,
        server: i.server,
        commercial_plans: false,
    };
    let reply = fetch(&c, &grant, &connection, &token, None).await;
    c.write(|tx| {
        grant.check(&c, tx)?;
        if saved(&c, tx)?.is_some() {
            return Err(changed());
        }
        let mut snapshot = reply?;
        snapshot.verify(&connection, tx.now)?;
        connection.commercial_plans = snapshot.commercial_plans();
        let s = Saved { connection, revision: snapshot.revision, fingerprint: snapshot.fingerprint()? };
        save(&c, tx, &s)?;
        c.k.vault().put(tx, &token_name(&s.connection.id), &token)?;
        notify(tx)
    })
}

async fn snapshot(c: &Ctx, id: &str, after: Option<i64>) -> Result<(BillingConnection, BillingSnapshot)> {
    let (grant, before, token) = read_as_owner(c, |db, grant| {
        let s = current(c, db, id)?;
        let (token, _) = c.k.vault().versioned_in(db, &token_name(id))?.ok_or_else(changed)?;
        Ok((grant, s, token))
    })?;
    if after.is_some_and(|n| n > before.revision || n < 0) {
        return Err(changed());
    }
    let wait = after.filter(|n| *n == before.revision);
    let reply = fetch(c, &grant, &before.connection, &token, wait).await;
    // Re-read under the write lock. A slower response cannot replace a newer one,
    // even across a restart or a disconnect and reconnect of the same account.
    c.write(|tx| {
        grant.check(c, tx)?;
        let mut latest = current(c, tx, id)?;
        let mut view = reply?;
        view.verify(&before.connection, tx.now)?;
        let fingerprint = view.fingerprint()?;
        if view.revision < latest.revision
            || (view.revision == latest.revision && fingerprint != latest.fingerprint)
        {
            return Err(changed());
        }
        if let Some(managed) = &mut view.managed {
            managed.local = Some(managed::status(c, tx, &latest.connection)?);
        }
        if view.revision > latest.revision {
            let available = view.commercial_plans();
            if available != latest.connection.commercial_plans {
                latest.connection.commercial_plans = available;
                notify(tx)?;
            }
            latest.revision = view.revision;
            latest.fingerprint = fingerprint;
            save(c, tx, &latest)?;
        }
        Ok((before.connection, view))
    })
}

async fn review(c: Ctx, i: BillingReview) -> Result<String> {
    let (connection, view) = snapshot(&c, &i.connection, None).await?;
    if chausar_net::secret::this_computer(&origin(&connection.origin)?) && !c.is_host_owner() {
        return Err(Error::new(Code::Denied, "Open a local billing page on the server itself."));
    }
    if i.revision != view.revision {
        return Err(changed());
    }
    let action = view.actions.iter().find(|a| a.kind == i.kind && a.plan == i.plan).ok_or_else(changed)?;
    let mut url = origin(&connection.origin)?;
    url.set_path(&action.path);
    url.query_pairs_mut()
        .append_pair("account", &view.account)
        .append_pair("server", &view.server)
        .append_pair("revision", &view.revision.to_string());
    if let Some(plan) = i.plan {
        url.query_pairs_mut().append_pair("plan", &plan);
    }
    Ok(url.to_string())
}

impl Module for Billing {
    fn name(&self) -> &'static str {
        "billing"
    }

    fn register(&self, s: &mut Setup) {
        managed::register(s);
        s.ops.add(
            Op::read("billing.connection", "Check the billing connection").ui_only(),
            |c: Ctx, _: Empty| async move {
                read_as_owner(&c, |db, _| Ok(saved(&c, db)?.map(|s| s.connection)))
            },
        );
        s.ops.add(Op::new(Effect::Admin, "billing.connect", "Connect a billing provider").ui_only(), connect);
        s.ops.add(
            Op::new(Effect::Admin, "billing.disconnect", "Disconnect billing on this server").ui_only(),
            |c: Ctx, i: chausar_kernel::ById| async move {
                c.write(|tx| {
                    OwnerGrant::current(&c, tx)?;
                    current(&c, tx, &i.id)?;
                    Vault::remove_named(tx, &token_name(&i.id))?;
                    Vault::remove_named(tx, CONNECTION)?;
                    notify(tx)
                })
            },
        );
        s.ops.add(Op::new(Effect::Fetch, "billing.snapshot", "Check plans, usage and credits").ui_only(),
            |c: Ctx, i: BillingRead| async move {
                snapshot(&c, &i.connection, i.after).await.map(|(_, v)| v)
            });
        s.ops.add(Op::new(Effect::Fetch, "billing.review", "Check a billing review page").ui_only(), review);
    }

    // Only engine credentials and a revision watermark stay in the vault. There
    // are no workspace records to move, wake, forget or export.
    fn waking(&self, _: &Connection, _: &str) -> Result<Option<Vec<Waking>>> {
        Ok(Some(vec![]))
    }
    fn forget(&self, _: &Tx, _: &Forget) -> Result<Option<Vec<Kept>>> {
        Ok(Some(vec![]))
    }
    fn held(&self, _: &ReadOnly<'_>, _: &Forget) -> Result<Option<Held>> {
        Ok(Some(Held::default()))
    }
}
