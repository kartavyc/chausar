//! Personal Linq texting. Only an owner-reviewed Inbox reply may use the API.
mod api;
mod webhook;
pub(crate) use api::{post, prepare, verify_chat};
pub(crate) use webhook::routes;

use super::*;
use crate::connection::{self, Connection, ConnectionState};
use base64::{Engine, engine::general_purpose::STANDARD};
use chausar_kernel::{
    Ctx, Kernel,
    kernel::SharedWorkspace,
    rusqlite::{Connection as Db, params},
};

pub(crate) const ID: &str = "linq";
const KEY: &str = "api_key";
const HOOK: &str = "signing_secret";

pub struct Linq(Manifest);
impl Linq {
    pub fn new() -> Self {
        Self(Manifest {
            id: ID.into(),
            name: "Linq".into(),
            enables: "Assign direct iMessage, RCS and SMS texts on your Linq number to one agent. Review replies in Inbox.".into(),
            category: "messaging".into(),
            sign_in: vec![key_sign_in(SignInKind::ApiKey, "Linq", vec![
                Field::text("agent_id", "Agent for this line", "This agent can help draft replies. Only you can send them."),
                Field::text("line", "Linq number", "Include + and the country code, without spaces."),
                Field::text("base_url", "Linq texting API address", "Use the HTTPS address from Linq for texting, up to and including /v3."),
                Field::secret(KEY, "API key", "Copy the API key for this Linq line."),
                Field::secret(HOOK, "Signing secret", "Copy the whsec_ secret for this webhook from Linq."),
            ])],
            scopes: vec![],
            cost: "Your Linq plan and carrier charges apply.".into(),
            setup: strings(&[
                "Choose an active agent in a private workspace. Messages are saved in this workspace’s Inbox.",
                "Use the callback shown during setup to create a Linq V3 webhook. Send a direct text to the line to check that it arrives.",
                "Only direct text replies are supported. To change the number or agent, disconnect and set up a new line.",
            ]),
            capabilities: strings(&["Receive direct text", "Review and send a direct text reply"]),
            triggers: strings(&["message received"]),
            keywords: strings(&["linq", "imessage", "rcs", "sms"]),
            alternatives: vec![],
            verification: Verification::Unverified,
            verification_note: Some("Setup checks the fields locally. Each reply checks the chat and both numbers with Linq before sending.".into()),
            docs_url: "https://linqapp.com".into(),
            base_url: String::new(),
            verbs: vec![],
        })
    }
}

pub(crate) fn owner(ctx: &Ctx) -> Result<()> {
    if !ctx.is_host_owner() {
        return Err(Error::new(
            Code::Denied,
            "Only the owner on this computer can manage or reply through Linq.",
        ));
    }
    Ok(())
}

pub(crate) fn setup() -> Error {
    Error::invalid("Use the Linq connection form. Disconnect first to change the line, agent or API address.")
}

pub(crate) fn changed() -> Error {
    Error::conflict(
        "Check the Linq line and its agent in Connections, then review the latest direct message in Inbox.",
    )
}

pub(crate) fn private(k: &Kernel, db: &Db, ws: &str) -> Result<()> {
    crate::mcp::restrictions::require_personal(db, ws)?;
    if let Some(check) = k.ext::<SharedWorkspace>()
        && (check.0)(db, ws, k.now())?
    {
        return Err(Error::new(Code::Denied, "Use a private workspace for your Linq number."));
    }
    if chausar_kernel::hold::is_held(db, ws)? {
        return Err(changed());
    }
    Ok(())
}

fn phone(value: &str) -> Option<String> {
    let n: String = value
        .trim()
        .strip_prefix('+')?
        .chars()
        .filter(|c| !matches!(c, ' ' | '.' | '-' | '(' | ')'))
        .collect();
    ((8..=15).contains(&n.len()) && !n.starts_with('0') && n.bytes().all(|c| c.is_ascii_digit()))
        .then(|| format!("+{n}"))
}

fn identifier(v: &Value) -> Option<&str> {
    v.as_str().filter(|s| {
        !s.is_empty()
            && s.len() <= 256
            && s.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
    })
}

fn signing_key(secret: &str) -> Option<Vec<u8>> {
    if secret.len() > 16384 {
        return None;
    }
    STANDARD.decode(secret.strip_prefix("whsec_")?).ok().filter(|k| k.len() >= 16)
}

// The adapter reference delegates the default API origin to its SDK. Require the
// provider's V3 address explicitly. Never follow a stored address off Linq.
fn base(value: &str) -> Result<&str> {
    let bad = || Error::invalid("Enter the Linq HTTPS texting API address ending in /v3.");
    let url = url::Url::parse(value).map_err(|_| bad())?;
    let host = url.host_str().ok_or_else(bad)?;
    if url.scheme() != "https"
        || !(host == "api.linqapp.com" || host.ends_with(".api.linqapp.com"))
        || host == "whatsapp.messages.api.linqapp.com"
        || !url.username().is_empty()
        || url.password().is_some()
        || url.port().is_some()
        || url.query().is_some()
        || url.fragment().is_some()
        || url.as_str() != value
        || !url.path().trim_end_matches('/').ends_with("/v3")
        || !url.path().bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'/' | b'-' | b'_'))
    {
        return Err(bad());
    }
    chausar_net::secret::may_carry(&url)?;
    Ok(value.trim_end_matches('/'))
}

pub(crate) fn agent<'a>(db: &Db, row: &'a Connection) -> Result<&'a str> {
    let agent = row.config["agent_id"].as_str().ok_or_else(changed)?;
    crate::mcp::restrictions::require_personal(db, &row.workspace_id)?;
    if !db.query_row(
        "SELECT EXISTS(SELECT 1 FROM agents WHERE workspace_id=? AND id=? AND state='active' AND hidden=0)",
        params![row.workspace_id, agent],
        |r| r.get::<_, bool>(0),
    )? {
        return Err(Error::invalid("Choose an active agent in this workspace."));
    }
    Ok(agent)
}

pub(crate) fn line(row: &Connection) -> Result<&str> {
    let line = row.config["line"].as_str().ok_or_else(changed)?;
    if row.connector != ID
        || row.state != ConnectionState::Ready
        || !connection::free(row)
        || row.account.as_ref().is_none_or(|a| a.id != line)
        || phone(line).as_deref() != Some(line)
    {
        return Err(changed());
    }
    Ok(line)
}

pub(crate) fn configure(ctx: &Ctx, db: &Db, row: &Connection, config: &mut Value) -> Result<()> {
    owner(ctx)?;
    private(&ctx.k, db, &row.workspace_id)?;
    if row.account.is_some() && ["agent_id", "base_url", "line"].iter().any(|&k| config[k] != row.config[k]) {
        return Err(setup());
    }
    let line = config["line"].as_str().unwrap_or_default();
    if phone(line).as_deref() != Some(line) {
        return Err(Error::invalid("Enter your Linq number with + and the country code, without spaces."));
    }
    base(config["base_url"].as_str().unwrap_or_default())?;
    let new = Connection { config: config.clone(), ..row.clone() };
    agent(db, &new)?;
    if db.query_row(
        "SELECT EXISTS(SELECT 1 FROM connections WHERE connector='linq' AND id<>?
         AND state<>'removed' AND json_extract(config,'$.line')=?)",
        params![row.id, line],
        |r| r.get::<_, bool>(0),
    )? {
        return Err(Error::conflict(
            "This Linq number already has a connection. Repair or disconnect it first.",
        ));
    }
    // A repair invalidates every outstanding draft, even for the same account.
    config["linq_revision"] = json!(chausar_kernel::new_id("rev"));
    Ok(())
}

#[async_trait::async_trait]
impl Connector for Linq {
    fn manifest(&self) -> &Manifest {
        &self.0
    }
    async fn identify(&self, c: &Conn) -> Result<Identity> {
        owner(&c.ctx)?;
        let line = c.config_str("line").ok_or_else(changed)?;
        c.ctx.read(|db| {
            private(&c.ctx.k, db, &c.row.workspace_id)?;
            agent(db, &c.row)?;
            Ok(())
        })?;
        Ok(Identity { id: line.clone(), name: "Linq".into(), handle: Some(line), email: None })
    }
    async fn call(&self, _: &Conn, verb: &str, _: Value) -> Result<Value> {
        Err(unknown_verb("Linq", verb))
    }
}

pub(crate) fn credentials(values: &std::collections::BTreeMap<String, String>) -> Result<()> {
    let key = values.get(KEY).map(|s| s.trim()).unwrap_or_default();
    if key.is_empty()
        || key.len() > 16384
        || !key.bytes().all(|b| b.is_ascii_graphic())
        || values.get(HOOK).and_then(|s| signing_key(s.trim())).is_none()
    {
        return Err(Error::invalid("Check the Linq API key and webhook signing secret."));
    }
    Ok(())
}
