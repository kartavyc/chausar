//! A named account is a separate installation at the same remote address. It has
//! its own client, grants, Vault entries, and an unguessable tool namespace. No
//! "current account" switch can change a scheduled workflow's meaning. A label
//! belongs to the owner. It says nothing about a mailbox inside a provider.
use super::*;
use chausar_kernel::Actor;

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct McpAddAccount {
    /// The original HTTP server. Its address and transport mode are reused.
    id: String,
    /// A name the owner recognises, not provider-verified identity.
    label: String,
    /// Supply a fresh bearer token or sign in separately in the browser.
    token: Option<String>,
}

/// slug() always collapses repeated underscores, so a normal install or import
/// cannot revive an old workflow by choosing a removed account's name.
pub(crate) fn namespace() -> String {
    format!("a__{}", &uuid::Uuid::new_v4().simple().to_string()[..20])
}

pub(super) fn parent(name: &str, origin: &str) -> Option<String> {
    name.starts_with("a__").then(|| origin.strip_prefix("account:").map(str::to_owned)).flatten()
}

impl McpServer {
    pub(crate) fn account_key(&self) -> bool {
        (self.account_of.is_some() || self.origin == super::plugin::ORIGIN)
            && matches!(&self.transport, Transport::Http { headers, .. } if !headers.is_empty())
    }
    pub(crate) fn require_sign_in(&self) -> Error {
        Error::new(Code::AuthRequired, format!("{} needs you to sign in.", self.title))
            .data(json!({"mcp_server": self.id}))
    }
    pub(crate) fn token_sign_in_error(&self) -> Error {
        Error::invalid("Remove this token account and add another to change its sign-in.")
    }
    pub(crate) fn check_login_method(&self) -> Result<()> {
        if self.account_key() {
            return Err(self.token_sign_in_error());
        }
        if self.account_of.is_some() && self.signed_in {
            return Err(Error::conflict("Sign out of this account before signing in again."));
        }
        Ok(())
    }
}

fn add_account(ctx: &Ctx, i: McpAddAccount) -> Result<McpServer> {
    let ws = ctx.workspace()?;
    if !matches!(ctx.actor, Actor::Owner) {
        return Err(Error::new(Code::Denied, "Only the owner can add a tool account."));
    }
    let base = ctx.read(|db| get(db, ws, &i.id))?;
    base.ensure_offered()?;
    let Transport::Http { url, legacy_sse, .. } = base.transport else {
        return Err(Error::invalid("Only a remote tool server can have another account."));
    };
    if base.account_of.is_some() {
        return Err(Error::invalid("Add the account to the original tool server."));
    }
    chausar_net::secret::may_carry_text(&url)?;
    let label = i.label.trim();
    if label.is_empty() || label.chars().count() > 64 || label.chars().any(char::is_control) {
        return Err(Error::invalid("Give this account a label of 1 to 64 characters."));
    }
    let mut headers = BTreeMap::new();
    if let Some(token) = i.token {
        let token = token.trim();
        if token.is_empty() || token.len() > 8192 || !token.bytes().all(|b| b.is_ascii_graphic()) {
            return Err(Error::invalid("Enter only the token, without spaces or the word Bearer."));
        }
        headers.insert("Authorization".into(), format!("Bearer {token}"));
    }
    let entry = McpAdd {
        name: format!("{} · {label}", base.title),
        transport: Transport::Http { url, headers, legacy_sse },
        origin: Some(format!("account:{}", i.id)),
    };
    insert_as(ctx, entry, true, super::Source::Account(&i.id))?
        .ok_or_else(|| Error::conflict("An account already uses that label. Choose another."))
}

pub(super) fn register(s: &mut Setup) {
    s.ops.add(
        Op::new(Effect::Admin, "mcp.add_account", "Add a named tool account").ui_only(),
        |c: Ctx, i: McpAddAccount| async move { add_account(&c, i) },
    );
}
