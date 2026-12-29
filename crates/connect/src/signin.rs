//! Connecting, checking, repairing and removing accounts: `connectors.*` and `connections.*`.

mod native;
mod settings_key;
mod yes;
use crate::adapters::{lark, linq, sendblue, teams, whatsapp_device};
use crate::connection::{self, Connection, ConnectionEvent, ConnectionMachine, ConnectionState, secret_name};
use crate::hub::Hub;
use crate::manifest::{Field, Manifest, SignIn, SignInKind};
use chausar_kernel::rusqlite::params;
use chausar_kernel::{
    ById, Ctx, DONE, Done, Effect, Error, JobCtx, JobHandler, Ms, NewEvent, Op, Outcome, Result, SECOND,
    Secret, Setup,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::sync::Arc;

pub const DEVICE_JOB: &str = "connect.device_poll";

/// What the owner does next to finish connecting.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "step", rename_all = "snake_case")]
#[allow(clippy::large_enum_variant)]
#[schemars(rename = "ConnectStep")]
pub enum Step {
    /// Fill in these fields, then call `connections.finish` with `values`.
    Form {
        connection_id: String,
        title: String,
        fields: Vec<Field>,
        setup: Vec<String>,
        /// When the same key is already saved for chat under Settings: the words for the offer.
        /// Copying it requires the owner to confirm the matching settings_choice.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        reuse: Option<String>,
        /// Opaque review reference for this key and connection.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        settings_choice: Option<String>,
    },
    /// Open this address in a browser. The connection becomes ready by itself when you return.
    OpenUrl { connection_id: String, url: String },
    /// Open the address and type the code. The connection becomes ready by itself.
    Device { connection_id: String, verification_uri: String, user_code: String, expires_at: Ms },
    /// The image is requested separately and is never saved with this step.
    Qr { connection_id: String, expires_at: Ms, removal_review: String },
    Done {
        connection_id: String,
        connection: Connection,
        /// The service charges per call: ask the owner for a monthly allowance
        /// (`connections.allowance_set`). Until one is set, every call is asked about.
        #[serde(default)]
        ask_allowance: bool,
    },
}

#[derive(Debug, Clone, Deserialize, JsonSchema)]
pub struct ConnectionStart {
    /// Connector id from `connectors.list`, such as `gmail`.
    pub connector: String,
    #[serde(default)]
    pub label: Option<String>,
    /// Which way to sign in, when the connector offers several.
    #[serde(default)]
    pub method: Option<SignInKind>,
    /// Settings that are not secret, such as `base_url` for a self-hosted service.
    #[serde(default)]
    pub config: Option<Value>,
    /// Form values, if already known. Secret fields go straight to the vault.
    #[serde(default)]
    pub values: Option<BTreeMap<String, String>>,
    /// The record this account belongs to, usually a client. Only a person may say so.
    #[serde(default)]
    pub belongs_to: Option<crate::belongs::RecordRef>,
}
#[derive(Debug, Clone, Deserialize, JsonSchema)]
pub struct ConnectionFinish {
    pub connection_id: String,
    #[serde(default)]
    pub values: BTreeMap<String, String>,
    /// Use the key already saved for this provider under Settings, AI. Only the owner may.
    #[serde(default)]
    pub use_settings_key: bool,
    /// Required when using a saved key. Return the reference from the reviewed form.
    #[serde(default)]
    pub settings_choice: Option<String>,
}
#[derive(Debug, Clone, Deserialize, JsonSchema)]
pub struct ConnectionsList {
    #[serde(default)]
    pub connector: Option<String>,
}
#[derive(Debug, Clone, Deserialize, JsonSchema)]
pub struct ConnectionSettings {
    pub id: String,
    /// Keys to change. `null` removes a key. Secrets cannot be set here.
    pub config: serde_json::Map<String, Value>,
}

fn method(m: &Manifest, want: Option<SignInKind>) -> Result<&SignIn> {
    match want {
        Some(k) => m.sign_in.iter().find(|s| s.kind == k),
        None => m.sign_in.first(),
    }
    .ok_or_else(|| Error::invalid(format!("{} cannot be connected that way.", m.name)))
}

fn hub(ctx: &Ctx) -> Result<Arc<Hub>> {
    ctx.k.ext::<Hub>().ok_or_else(|| Error::internal("connect hub missing"))
}

pub async fn start(ctx: &Ctx, i: ConnectionStart) -> Result<Step> {
    let ws = ctx.workspace()?.to_string();
    let hub = hub(ctx)?;
    let (_, m) = hub.connector(&i.connector)?;
    let how = method(&m, i.method)?.clone();
    if m.id == linq::ID {
        linq::owner(ctx)?;
        if i.belongs_to.is_some() || i.config.as_ref().is_some_and(|config| config != &json!({})) {
            return Err(linq::setup());
        }
    }
    if m.id == sendblue::ID {
        if !ctx.is_host_owner() {
            return Err(sendblue::owner_required());
        }
        if i.belongs_to.is_some() || i.config.as_ref().is_some_and(|config| config != &json!({})) {
            return Err(Error::invalid("Set up Sendblue using its connection form."));
        }
    }
    if m.id == whatsapp_device::ID {
        whatsapp_device::owner(ctx)?;
        if i.config.as_ref().is_some_and(|config| config != &json!({})) {
            return Err(Error::invalid("Set up WhatsApp using the local WAHA form."));
        }
    }
    if m.id == teams::ID {
        teams::owner(ctx)?;
        if i.belongs_to.is_some() || i.config.as_ref().is_some_and(|config| config != &json!({})) {
            return Err(Error::invalid("Set up Teams using the Microsoft sign-in form."));
        }
        ctx.read(|db| crate::mcp::restrictions::require_personal(db, &ws))?;
    }
    if m.id == lark::ID {
        lark::owner(ctx)?;
        if i.belongs_to.is_some() || i.config.as_ref().is_some_and(|config| config != &json!({})) {
            return Err(Error::invalid("Set up a personal Feishu or Lark bot using its connection form."));
        }
    }
    if i.belongs_to.is_some() {
        crate::belongs::require_person(ctx)?;
    }
    let mut config = i.config.unwrap_or_else(|| json!({}));
    if !config.is_object() {
        return Err(Error::invalid("Settings must be a set of named values."));
    }
    // Secret-looking keys never go into the database, even by mistake.
    if let Some(o) = config.as_object_mut() {
        o.retain(|k, _| !how.fields.iter().any(|f| f.secret && &f.name == k));
        if m.id == "discord" {
            o.remove(crate::adapters::chat::discord::MODE);
        }
    }
    crate::hub::carries_secrets(&config, how.kind, None)?;
    // The ordinary Gmail setup is reachable from Inbox and Connections.
    // Two open windows must not create two sign-in flows for the same step.
    let first_gmail = m.id == "gmail" && i.belongs_to.is_none() && i.label.is_none() && config == json!({});
    let label = i.label.unwrap_or_else(|| m.name.clone());
    let c = ctx.write(|tx| {
        if m.id == linq::ID {
            linq::private(&ctx.k, tx, &ws)?;
        }
        if m.id == lark::ID {
            crate::mcp::restrictions::require_personal(tx, &ws)?;
            lark::owner_grant(ctx, tx)?;
        }
        if first_gmail
            && tx.query_row(
                "SELECT EXISTS(SELECT 1 FROM connections WHERE workspace_id=? AND connector='gmail'
                    AND state='signing_in' AND belongs_id IS NULL AND label=?)",
                params![ws, label],
                |row| row.get::<_, bool>(0),
            )?
        {
            return Err(Error::conflict("This connection changed during the check. Review it again."));
        }
        let c = connection::create(tx, &ws, &m.id, &label, how.kind, &config)?;
        tx.advance::<ConnectionMachine>(&c.id, ConnectionEvent::Start, None)?;
        connection::get(tx, &ws, &c.id)
    })?;
    if let Some(to) = &i.belongs_to {
        crate::belongs::set(ctx, &c.id, Some(to)).await?;
    }
    proceed(ctx, &hub, c, &how, i.values.unwrap_or_default()).await
}

pub async fn finish(ctx: &Ctx, i: ConnectionFinish) -> Result<Step> {
    let ws = ctx.workspace()?;
    let hub = hub(ctx)?;
    let c = ctx.read(|db| connection::get(db, ws, &i.connection_id))?;
    if c.state != ConnectionState::SigningIn {
        return Err(Error::new(
            chausar_kernel::Code::NotAllowedNow,
            "This connection is not waiting for a sign-in.",
        )
        .recovery("Use repair to sign in again."));
    }
    if c.connector == teams::ID {
        teams::owner(ctx)?;
    }
    let (_, m) = hub.connector(&c.connector)?;
    let how = method(&m, Some(c.method))?.clone();
    if i.use_settings_key || i.settings_choice.is_some() {
        return settings_key::finish(ctx, &hub, i).await;
    }
    proceed(ctx, &hub, c, &how, i.values).await
}

async fn proceed(
    ctx: &Ctx,
    hub: &Arc<Hub>,
    c: Connection,
    how: &SignIn,
    values: BTreeMap<String, String>,
) -> Result<Step> {
    if c.connector == lark::ID {
        lark::owner(ctx)?;
    }
    if c.connector == linq::ID {
        linq::owner(ctx)?;
        ctx.read(|db| linq::private(&ctx.k, db, &c.workspace_id))?;
    }
    if c.connector == sendblue::ID && !ctx.is_host_owner() {
        return Err(sendblue::owner_required());
    }
    let lock = hub.sign_in_lock(&c.id);
    let _attempt = lock.lock().await;
    let lark_ctx =
        (c.connector == lark::ID).then(|| lark::sign_in_context(ctx, &c.workspace_id)).transpose()?;
    let ctx = lark_ctx.as_ref().unwrap_or(ctx);
    let previous = &c;
    let c = ctx.read(|db| connection::get(db, &c.workspace_id, &c.id))?;
    if c.state != ConnectionState::SigningIn
        || c.config != previous.config
        || c.updated_at != previous.updated_at
    {
        return Err(Error::new(
            chausar_kernel::Code::NotAllowedNow,
            "This connection is not waiting for a sign-in.",
        ));
    }
    let (_, m) = hub.connector(&c.connector)?;
    if c.connector == whatsapp_device::ID {
        whatsapp_device::owner(ctx)?;
        if c.expires_at.is_some() {
            return whatsapp_device::begin(ctx, &c, &values).await;
        }
    }
    let have = |f: &Field| {
        values.get(&f.name).is_some_and(|v| !v.trim().is_empty())
            || (!f.secret && c.config.get(&f.name).and_then(Value::as_str).is_some_and(|v| !v.is_empty()))
    };
    if how.fields.iter().any(|f| f.required && !have(f)) {
        let mut fields = how.fields.clone();
        if matches!(c.connector.as_str(), lark::ID | linq::ID | sendblue::ID) {
            for field in fields.iter_mut().filter(|f| !f.secret) {
                field.default = c.config[&field.name].as_str().map(str::to_owned);
            }
        }
        let settings_choice = settings_key::offer(ctx, hub, &c)?;
        return Ok(Step::Form {
            connection_id: c.id.clone(),
            title: how.title.clone(),
            fields,
            setup: m.setup.clone(),
            reuse: settings_choice
                .as_ref()
                .map(|_| format!("Use the {} key already saved in Settings, AI", m.name)),
            settings_choice,
        });
    }
    let unknown: Vec<_> =
        values.keys().filter(|k| !how.fields.iter().any(|f| &f.name == *k)).cloned().collect();
    if !unknown.is_empty() {
        return Err(Error::invalid(format!(
            "These fields are not part of this sign-in: {}.",
            unknown.join(", ")
        )));
    }
    if c.connector == whatsapp_device::ID {
        return whatsapp_device::begin(ctx, &c, &values).await;
    }
    if c.connector == lark::ID {
        lark::check_form(&c, &values)?;
    }
    if c.connector == sendblue::ID
        && let Some(account) = &c.account
        && values.get("line").is_some_and(|line| line.trim() != account.id)
    {
        return Err(sendblue::auth());
    }
    if c.connector == linq::ID {
        linq::credentials(&values)?;
    }
    // Store what was given: secrets in the vault, the rest in config.
    let c = ctx.write(|tx| {
        let now = connection::get(tx, &c.workspace_id, &c.id)?;
        if now.config != c.config || now.updated_at != c.updated_at || now.state != c.state {
            return Err(Error::conflict(
                "This sign-in changed. Open the connection again before entering a key.",
            ));
        }
        let mut config = c.config.clone();
        for f in &how.fields {
            let v =
                values.get(&f.name).map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).or_else(|| {
                    (!f.secret && config.get(&f.name).is_none()).then(|| f.default.clone()).flatten()
                });
            let Some(v) = v else { continue };
            if f.secret {
                ctx.k.vault().put(tx, &secret_name(&c.id, &f.name), &Secret::new(v))?;
            } else {
                config[&f.name] = Value::String(v);
            }
        }
        if c.connector == linq::ID {
            linq::configure(ctx, tx, &now, &mut config)?;
        }
        // A saved secret belongs to the address it was given for: one not given again here stays
        // behind when the address changes.
        if moved(&c.config, &config) {
            for f in how.fields.iter().filter(|f| f.secret && !values.contains_key(&f.name)) {
                ctx.k.vault().remove_prefix(tx, &secret_name(&c.id, &f.name))?;
            }
        }
        tx.execute("UPDATE connections SET config=? WHERE id=?", params![config.to_string(), c.id])?;
        connection::get(tx, &c.workspace_id, &c.id)
    })?;
    match how.kind {
        SignInKind::Oauth => {
            let spec = hub.oauth_spec(&c)?;
            let url = crate::oauth::begin_browser(ctx, hub, &c, &spec).await?;
            Ok(Step::OpenUrl { connection_id: c.id, url })
        }
        SignInKind::DeviceCode => {
            let (verification_uri, user_code, expires_at, _) =
                crate::oauth::begin_device(ctx, hub, &c).await?;
            Ok(Step::Device { connection_id: c.id, verification_uri, user_code, expires_at })
        }
        _ => {
            let done = complete(ctx, hub, &c.id).await?;
            Ok(Step::Done {
                connection_id: done.id.clone(),
                ask_allowance: crate::allowance::priced(&m),
                connection: done,
            })
        }
    }
}

/// Credentials are in place: check them with the provider and mark the connection ready.
pub async fn complete(ctx: &Ctx, hub: &Arc<Hub>, id: &str) -> Result<Connection> {
    let row = ctx.read(|db| connection::get_any(db, id))?;
    let (adapter, _) = hub.connector(&row.connector)?;
    let conn = hub.conn(ctx, row.clone())?;
    match adapter.identify(&conn).await {
        Ok(who) => connection::checked(ctx, &row, &who),
        Err(e) => {
            let auth = e.code == chausar_kernel::Code::AuthRequired;
            connection::mark_problem(ctx, id, &e.message, auth && row.state != ConnectionState::SigningIn);
            Err(e)
        }
    }
}

pub async fn test(ctx: &Ctx, id: &str) -> Result<Connection> {
    let ws = ctx.workspace()?;
    let hub = hub(ctx)?;
    let row = ctx.read(|db| connection::get(db, ws, id))?;
    if row.connector == sendblue::ID && !ctx.is_host_owner() {
        return Err(sendblue::owner_required());
    }
    if row.connector == whatsapp_device::ID {
        whatsapp_device::owner(ctx)?;
    }
    if row.connector == teams::ID {
        teams::owner(ctx)?;
    }
    if row.connector == linq::ID {
        linq::owner(ctx)?;
        return Err(Error::invalid("Each reply checks the chat and both numbers with Linq before sending."));
    }
    if row.connector == sendblue::ID {
        return Err(Error::invalid("Sendblue checks these credentials when you send a reply from Inbox."));
    }
    let _bot = if row.connector == lark::ID {
        lark::owner(ctx)?;
        Some(hub.sign_in_lock(id).lock_owned().await)
    } else {
        None
    };
    let lark_ctx = (row.connector == lark::ID).then(|| lark::sign_in_context(ctx, ws)).transpose()?;
    let ctx = lark_ctx.as_ref().unwrap_or(ctx);
    let check_token = matches!(row.connector.as_str(), "telegram" | "discord");
    let (row, revision) = ctx.read(|db| {
        let row = connection::get(db, ws, id)?;
        let revision =
            if check_token { ctx.k.vault().revision_in(db, &secret_name(id, "token"))? } else { None };
        Ok((row, revision))
    })?;
    if !matches!(row.state, ConnectionState::Ready | ConnectionState::NeedsAttention) {
        return Err(Error::new(
            chausar_kernel::Code::NotAllowedNow,
            "Sign in before checking this connection.",
        )
        .recovery("Use repair to sign in again."));
    }
    let (adapter, _) = hub.connector(&row.connector)?;
    let conn = hub.conn(ctx, row.clone())?;
    match adapter.identify(&conn).await {
        Ok(who) => connection::checked(ctx, &row, &who),
        // A failed check can arrive after a repair, even with the same account and timestamp.
        // Only the credentials we checked may be marked as needing attention.
        Err(e) if check_token => ctx.write(|tx| {
            let current = connection::get(tx, ws, id)?;
            if current.state != row.state
                || current.updated_at != row.updated_at
                || current.config != row.config
                || ctx.k.vault().revision_in(tx, &secret_name(id, "token"))? != revision
            {
                return Ok(current);
            }
            connection::record_problem(
                tx,
                &current,
                &e.message,
                e.code == chausar_kernel::Code::AuthRequired,
            )?;
            connection::get(tx, ws, id)
        }),
        Err(e) => {
            connection::mark_problem(ctx, id, &e.message, e.code == chausar_kernel::Code::AuthRequired);
            ctx.read(|db| connection::get(db, ws, id))
        }
    }
}

pub async fn repair(ctx: &Ctx, id: &str) -> Result<Step> {
    let ws = ctx.workspace()?.to_string();
    let hub = hub(ctx)?;
    let row = ctx.read(|db| connection::get(db, &ws, id))?;
    if row.connector == sendblue::ID && !ctx.is_host_owner() {
        return Err(sendblue::owner_required());
    }
    if row.connector == whatsapp_device::ID {
        whatsapp_device::owner(ctx)?;
        if row.state != ConnectionState::SigningIn {
            return Err(Error::invalid("Unlink this device before linking a new one."));
        }
    }
    {
        let _guard = if row.connector == teams::ID {
            teams::owner(ctx)?;
            let guard = hub.sign_in_lock(id).lock_owned().await;
            hub.pending().retain(|_, p| p.connection_id != id);
            Some(guard)
        } else if row.connector == linq::ID {
            linq::owner(ctx)?;
            Some(hub.sign_in_lock(id).lock_owned().await)
        } else if row.connector == lark::ID {
            lark::owner(ctx)?;
            Some(hub.sign_in_lock(id).lock_owned().await)
        } else {
            None
        };
        ctx.write(|tx| {
            let current = connection::get(tx, &ws, id)?;
            if current.connector == linq::ID {
                linq::private(&ctx.k, tx, &ws)?;
            }
            if current.connector == lark::ID {
                crate::mcp::restrictions::require_personal(tx, &ws)?;
                lark::owner_grant(ctx, tx)?;
            }
            if current.state != ConnectionState::SigningIn {
                tx.advance::<ConnectionMachine>(id, ConnectionEvent::Repair, Some("owner asked"))?;
            }
            if current.connector == teams::ID {
                crate::poll::teams::clear(tx, id)?;
                for field in ["access_token", "refresh_token"] {
                    ctx.k.vault().remove_prefix(tx, &secret_name(id, field))?;
                }
                tx.execute("UPDATE connections SET scopes='[]',expires_at=NULL WHERE id=?", [id])?;
            }
            Ok(())
        })?;
    }
    let row = ctx.read(|db| connection::get(db, &ws, id))?;
    let (_, m) = hub.connector(&row.connector)?;
    let how = method(&m, Some(row.method))?.clone();
    // OAuth keeps the client the owner already pasted; keys must be entered again.
    let values = BTreeMap::new();
    if matches!(how.kind, SignInKind::Oauth | SignInKind::DeviceCode) {
        let client_secret_needed = how.fields.iter().any(|f| f.secret && f.required);
        if !client_secret_needed || ctx.k.vault().get(&secret_name(id, "client_secret"))?.is_some() {
            let mut light = how.clone();
            light.fields.retain(|f| !f.secret);
            return proceed(ctx, &hub, row, &light, values).await;
        }
    }
    proceed(ctx, &hub, row, &how, values).await
}

async fn remove(ctx: &Ctx, id: &str, review: Option<&str>) -> Result<Done> {
    let ws = ctx.workspace()?;
    let hub = hub(ctx)?;
    let _guard = hub.sign_in_lock(id).lock_owned().await;
    let (unlink, cleanup) = ctx.write(|tx| {
        let row = connection::get(tx, ws, id)?;
        row.check_removal(ctx, tx, review)?;
        if row.connector == sendblue::ID && !ctx.is_host_owner() {
            return Err(sendblue::owner_required());
        }
        if row.connector == linq::ID {
            linq::owner(ctx)?;
        }
        let (adapter, _) = hub.connector(&row.connector)?;
        let cleanup = if row.connector == whatsapp_device::ID {
            tx.execute("UPDATE connections SET expires_at=NULL WHERE id=?", [id])?;
            (whatsapp_device::unlink(ctx, tx, row)?, None)
        } else if matches!(row.state, ConnectionState::Ready | ConnectionState::NeedsAttention) {
            (None, Some((adapter, hub.conn(ctx, row)?)))
        } else {
            (None, None)
        };
        ctx.k.vault().remove_prefix(tx, &format!("connection:{id}:"))?;
        tx.execute("UPDATE connections SET account=NULL, cursor=NULL WHERE id=?", [id])?;
        tx.execute("DELETE FROM inbox_reply_facts WHERE id=?", [id])?;
        tx.execute("DELETE FROM inbox_reply_library WHERE id=?", [id])?;
        tx.execute("DELETE FROM mail_folder_sync WHERE connection_id=?", [id])?;
        tx.execute("DELETE FROM mail_filing_rules WHERE connection_id=?", [id])?;
        tx.advance::<ConnectionMachine>(id, ConnectionEvent::Remove, Some("owner removed it"))?;
        Ok(cleanup)
    })?;
    // Even pending sign-ins and in-memory listener state stay intact on a stale review.
    hub.pending().retain(|_, p| p.connection_id != id);
    if let Some(unlink) = unlink {
        unlink.finish(ctx).await?;
    }
    if let Some((adapter, conn)) = cleanup
        && let Err(e) = adapter.revoke(&conn).await
    {
        tracing::warn!(connection = id, error = ?e, "could not revoke at the provider");
    }
    Ok(DONE)
}

pub fn settings(ctx: &Ctx, i: ConnectionSettings) -> Result<Connection> {
    let ws = ctx.workspace()?.to_string();
    let hub = hub(ctx)?;
    ctx.write(|tx| {
        let c = connection::get(tx, &ws, &i.id)?;
        let (_, m) = hub.connector(&c.connector)?;
        if c.connector == teams::ID {
            return Err(Error::invalid("Set up Teams using the Microsoft sign-in form."));
        }
        if c.connector == whatsapp_device::ID {
            return Err(Error::invalid("Unlink this device before linking a new one."));
        }
        if c.connector == lark::ID {
            return Err(Error::invalid(
                "Disconnect this bot before changing its service, app or personal account.",
            ));
        }
        if c.connector == linq::ID {
            return Err(linq::setup());
        }
        if c.connector == sendblue::ID {
            return Err(Error::invalid("Set up Sendblue using its connection form."));
        }
        let secret = |k: &str| m.sign_in.iter().flat_map(|s| &s.fields).any(|f| f.secret && f.name == k);
        let mut config = c.config.clone();
        for (k, v) in i.config {
            if c.connector == "discord" && k == crate::adapters::chat::discord::MODE {
                return Err(Error::invalid("Change Discord listening from Discord access in the inbox."));
            }
            if secret(&k) {
                return Err(Error::invalid(format!("\"{k}\" is a secret. Use repair to change it.")));
            }
            match v {
                Value::Null => {
                    config.as_object_mut().map(|o| o.remove(&k));
                }
                v => config[&k] = v,
            }
        }
        crate::hub::carries_secrets(&config, c.method, None)?;
        // Settings never carry a saved key or password to another address: it is taken off, and the
        // connection asks to be signed in again there.
        if moved(&c.config, &config) {
            ctx.k.vault().remove_prefix(tx, &format!("connection:{}:", c.id))?;
        }
        tx.execute("UPDATE connections SET config=? WHERE id=?", params![config.to_string(), c.id])?;
        tx.emit(NewEvent::new(&ws, "connections", "updated", &c.id, json!({})))?;
        connection::get(tx, &ws, &c.id)
    })
}

struct DevicePoller;
#[async_trait::async_trait]
impl JobHandler for DevicePoller {
    async fn run(&self, job: JobCtx) -> Result<Outcome> {
        #[derive(Deserialize)]
        struct P {
            connection_id: String,
            interval: i64,
            until: Ms,
        }
        let p: P = job.payload()?;
        let hub = hub(&job)?;
        let row = job.read(|db| connection::get_any(db, &p.connection_id))?;
        if row.state != ConnectionState::SigningIn {
            return Outcome::done();
        }
        if job.k.now() > p.until {
            connection::mark_problem(&job, &row.id, "The code expired before the sign-in finished.", false);
            return Outcome::done();
        }
        match crate::oauth::poll_device(&job, &hub, &p.connection_id).await? {
            crate::oauth::DevicePoll::Done => Outcome::done(),
            crate::oauth::DevicePoll::Pending { slow_down } => {
                let wait = if slow_down { p.interval + 5 } else { p.interval };
                if slow_down {
                    let payload =
                        json!({ "connection_id": p.connection_id, "interval": wait, "until": p.until });
                    job.write(|tx| {
                        tx.execute(
                            "UPDATE jobs SET payload=? WHERE id=?",
                            params![payload.to_string(), job.job.id],
                        )?;
                        Ok(())
                    })?;
                }
                Ok(Outcome::Again { at: job.k.now() + wait * SECOND })
            }
            crate::oauth::DevicePoll::Refused(why) => {
                connection::mark_problem(
                    &job,
                    &row.id,
                    &format!("The sign-in was not completed ({why})."),
                    false,
                );
                Outcome::done()
            }
        }
    }
}

pub fn register(s: &mut Setup) {
    s.job(DEVICE_JOB, DevicePoller);
    whatsapp_device::register(s);
    let o = &mut s.ops;
    o.add(
        Op::new(Effect::Admin, "connections.start", "Connect an account")
            .ready(|c: Ctx, v: Value| async move {
                if v["connector"] == whatsapp_device::ID {
                    whatsapp_device::owner(&c)?;
                }
                if v["connector"] == teams::ID {
                    teams::owner(&c)?;
                }
                if v["connector"] == linq::ID {
                    linq::owner(&c)?;
                }
                if v["connector"] == lark::ID {
                    lark::owner(&c)?;
                }
                // Nobody is asked to agree to what only a person may do.
                if v.get("belongs_to").is_some_and(|b| !b.is_null()) {
                    crate::belongs::require_person(&c)?;
                }
                Ok(())
            })
            .describe("Begin connecting a service. Returns the next step: a form to fill, a web address to open, a code to type, or done. Only the owner can complete a sign-in; agents should offer it and continue when the connection is ready.")
            .shows_or(yes::start),
        |c: Ctx, i: ConnectionStart| async move { start(&c, i).await },
    );
    o.add(
        Op::new(Effect::Admin, "connections.belongs", "Say whose an account is")
            .describe("An account can belong to one record, usually a client (their mailbox or WhatsApp number). It is then never chosen by guessing, and a new message from it has to be about that client. Only a person may say so; null makes it nobody's.")
            .ui_only(),
        |c: Ctx, i: crate::belongs::BelongsInput| async move {
            crate::belongs::set(&c, &i.id, i.to.as_ref()).await
        },
    );
    o.add(
        Op::read("connections.record_belongs", "Does this record belong to that client")
            .describe("True when the record is the client, or its type declares a relation field that holds the client now. Other services use it to check that something about a record may leave from a client's account."),
        |c: Ctx, i: crate::belongs::RecordBelongs| async move {
            crate::belongs::record_belongs(&c, &i.record_id, &i.client_id).await
        },
    );
    o.add(
        Op::read("connections.moved_waiting", "Records moved to another client that wait for a person")
            .describe("Records an agent or workflow moved from one client to another, for which a message was refused and which nobody has settled yet. The owner confirms (`connections.confirm_record`) or puts the record back.")
            .ui_only(),
        |c: Ctx, _: chausar_kernel::Empty| async move { crate::belongs::waiting(&c).await },
    );
    o.add(
        Op::new(Effect::Write, "connections.confirm_record", "Confirm whose a moved record is")
            .describe("An agent or workflow moved a record from one client to another, so it is nobody's for sending until a person says so. This is that person's yes that the record belongs to the client it holds now. It is kept with who and when, and stops covering the record as soon as its client field changes again. Only a person may say it.")
            .ui_only()
            .for_team(),
        |c: Ctx, i: crate::belongs::ConfirmRecord| async move {
            crate::belongs::confirm(&c, &i.record_id, &i.client_id).await
        },
    );
    o.add(
        Op::new(Effect::Admin, "connections.native_key", "Check a key from the Mac secure field").ui_only(),
        native::finish,
    );
    o.add(
        Op::new(Effect::Admin, "connections.finish", "Finish connecting an account").ui_only(),
        |c: Ctx, i: ConnectionFinish| async move { finish(&c, i).await },
    );
    o.add(
        Op::read("connections.list", "List connected accounts")
            .describe("Connected accounts with their health, who they are signed in as, what they were granted, and when they last worked."),
        |c: Ctx, i: ConnectionsList| async move {
            let ws = c.workspace()?;
            c.read(|db| {
                let snapshot = db.unchecked_transaction()?;
                let mut rows = connection::list(&snapshot, ws, i.connector.as_deref())?;
                if let Some(review) = crate::removal::Review::current(&c, &snapshot)? {
                    for row in &mut rows {
                        row.removal_review = Some(review.connection(row)?);
                    }
                }
                Ok(rows)
            })
        },
    );
    o.add(Op::read("connections.get", "Look at one connection"), |c: Ctx, i: ById| async move {
        let ws = c.workspace()?;
        c.read(|db| {
            let snapshot = db.unchecked_transaction()?;
            let mut row = connection::get(&snapshot, ws, &i.id)?;
            if row.state != ConnectionState::Removed
                && let Some(review) = crate::removal::Review::current(&c, &snapshot)?
            {
                row.removal_review = Some(review.connection(&row)?);
            }
            Ok(row)
        })
    });
    o.add(
        Op::new(Effect::Fetch, "connections.test", "Check a connection")
            .ready(|c: Ctx, v: Value| async move {
                let ws = c.workspace()?;
                let id = v["id"].as_str().unwrap_or_default();
                if c.read(|db| connection::get(db, ws, id))?.connector == lark::ID {
                    lark::owner(&c)?;
                }
                Ok(())
            })
            .describe("Ask the provider whether the connection still works and who it belongs to."),
        |c: Ctx, i: ById| async move { test(&c, &i.id).await },
    );
    o.add(
        Op::new(Effect::Admin, "connections.repair", "Sign in again").ui_only(),
        |c: Ctx, i: ById| async move { repair(&c, &i.id).await },
    );
    o.add(
        Op::new(Effect::Admin, "connections.remove", "Disconnect an account")
            .describe("Revoke the grant at the provider where possible and delete the stored credentials.")
            .ui_only()
            .owner_only()
            // Which account, on which service, with what it was allowed; read from the connection.
            .shows_or(|c: Ctx, v: Value| async move {
                let ws = c.workspace()?.to_string();
                let id = v.get("id").and_then(Value::as_str).unwrap_or_default().to_string();
                let conn = c.read(|db| connection::get(db, &ws, &id))?;
                let mut out = vec![
                    chausar_kernel::shown::Shown::new("Account", crate::who::account_name(&conn)),
                    chausar_kernel::shown::Shown::new("Service", conn.connector.clone()),
                ];
                if !conn.scopes.is_empty() {
                    out.push(chausar_kernel::shown::Shown::new("It could", conn.scopes.join(", ")));
                }
                out.push(chausar_kernel::shown::Shown::new(
                    "Goes",
                    "Its stored sign-in, and its access at the service where that can be taken back",
                ));
                Ok(out)
            }),
        |c: Ctx, i: crate::removal::RemoveAccount| async move { remove(&c, &i.id, i.review.as_deref()).await },
    );
    o.add(
        Op::new(Effect::Admin, "connections.settings", "Change a connection's settings").ui_only(),
        |c: Ctx, i: ConnectionSettings| async move { settings(&c, i) },
    );
}

/// Whether where a connection connects has changed: an address, a host, a port or plain text.
fn moved(before: &Value, after: &Value) -> bool {
    let place = |k: &str| k.ends_with("_url") || k.ends_with("_host") || k.ends_with("_port") || k == "plain";
    let keys = before.as_object().into_iter().chain(after.as_object()).flat_map(|o| o.keys());
    keys.filter(|k| place(k)).any(|k| before.get(k) != after.get(k))
}
