//! A Settings offer is a reference to one reviewed copy. A repair, key change or
//! revoked grant must not silently switch accounts while the form is open.
use super::*;
use crate::adapters::studio;
use crate::connector::Identity;
use chausar_kernel::{Code, rusqlite};

pub(super) fn local_owner(ctx: &Ctx) -> bool {
    ctx.is_host_owner() && !ctx.is_local_script() && ctx.approval().is_none()
}

fn changed() -> Error {
    Error::conflict("This sign-in changed. Open the connection again before entering a key.")
}

fn source_allowed(db: &rusqlite::Connection, provider: &str, ws: &str) -> Result<bool> {
    // Connect can run without a provider registry. A leftover vault slot
    // alone is never proof of a connected, permitted key.
    let registered: bool = db.query_row(
        "SELECT EXISTS(SELECT 1 FROM sqlite_schema WHERE type='table' AND name='providers')",
        [],
        |r| r.get(0),
    )?;
    if !registered {
        return Ok(false);
    }
    Ok(db.query_row(
        "SELECT EXISTS(SELECT 1 FROM providers p WHERE id=?1 AND connected_at IS NOT NULL AND disabled=0
           AND coalesce(json_extract(setup,'$.base_url'),'')=''
           AND coalesce(json_extract(setup,'$.custom'),0)=0
           AND json_extract(setup,'$.key_id') IS NULL
           AND (coalesce(json_extract(setup,'$.scoped'),0)=0 OR EXISTS(
             SELECT 1 FROM provider_allowed WHERE provider_id=?1 AND workspace_id=?2)))",
        params![provider, ws],
        |r| r.get(0),
    )?)
}

pub(super) fn fixed_destination(db: &rusqlite::Connection, provider: &str, base: &str) -> Result<bool> {
    let origin = match provider {
        "openai" => "https://api.openai.com",
        "gemini" => "https://generativelanguage.googleapis.com",
        _ => return Ok(false),
    };
    let setting = format!("content.provider.{provider}_images.base_url");
    Ok(base == origin && chausar_kernel::base::setting(db, &setting)?.is_none())
}

fn choice(
    ctx: &Ctx,
    hub: &Hub,
    db: &rusqlite::Connection,
    row: &Connection,
    provider: &str,
) -> Result<Option<String>> {
    let ws = ctx.workspace()?;
    if !local_owner(ctx)
        || ctx.cancel.is_cancelled()
        || row.workspace_id != ws
        || row.connector != provider
        || row.state != ConnectionState::SigningIn
        || row.method != SignInKind::ApiKey
        || !connection::free(row)
        || row.config != json!({})
        || hub.base_override(provider).is_some()
        || crate::mcp::restrictions::require_personal(db, ws).is_err()
        || !source_allowed(db, provider, ws)?
    {
        return Ok(None);
    }
    let (_, manifest) = hub.connector(provider)?;
    let origin = &manifest.base_url;
    if !fixed_destination(db, provider, origin)? {
        return Ok(None);
    }
    let name: Option<String> = db.query_row(
        "SELECT CASE WHEN state='active' THEN name END FROM workspaces WHERE id=?",
        [ws],
        |r| r.get(0),
    )?;
    let Some(name) = name else { return Ok(None) };
    let vault = ctx.k.vault();
    let Some(source) = vault.revision_in(db, &format!("provider:{provider}:key"))? else {
        return Ok(None);
    };
    let destination = vault.revision_in(db, &secret_name(&row.id, "token"))?;
    Ok(Some(crate::content_hash(&json!([
        "settings_key",
        ws,
        name,
        provider,
        origin,
        row.id,
        row.updated_at,
        row.account,
        source,
        destination
    ]))))
}

pub(super) fn offer(ctx: &Ctx, hub: &Hub, row: &Connection) -> Result<Option<String>> {
    let Some(provider) = studio::settings_provider(&row.connector) else { return Ok(None) };
    ctx.read(|db| choice(ctx, hub, db, row, provider))
}

pub(super) async fn finish(ctx: &Ctx, hub: &Hub, input: ConnectionFinish) -> Result<Step> {
    if !local_owner(ctx) || !input.use_settings_key || !input.values.is_empty() {
        return Err(Error::new(Code::Denied, "Only the owner can reuse a key saved in Settings."));
    }
    let reviewed = input.settings_choice.as_deref().ok_or_else(changed)?;
    let id = &input.connection_id;
    let ws = ctx.workspace()?;
    let lock = hub.sign_in_lock(id);
    let _attempt = lock.lock().await;
    let checked = |db: &rusqlite::Connection| {
        let row = connection::get(db, ws, id)?;
        let provider = studio::settings_provider(&row.connector).ok_or_else(changed)?;
        if choice(ctx, hub, db, &row, provider)?.as_deref() != Some(reviewed) {
            return Err(changed());
        }
        Ok(row)
    };
    // Use a transaction for a consistent snapshot of the review and credential.
    let (row, key) = ctx.write(|tx| {
        let row = checked(tx)?;
        let key = ctx
            .k
            .vault()
            .get_in(tx, &format!("provider:{}:key", row.connector))?
            .filter(|key| !key.expose().trim().is_empty())
            .ok_or_else(|| {
                let name = hub.service_name(&row.connector);
                Error::invalid(format!("There is no {name} key saved in Settings."))
                    .recovery("Paste a key instead.")
            })?;
        Ok((row, key))
    })?;
    let who = check_studio_key(hub, &row.connector, &key).await?;
    ctx.write(|tx| {
        let row = checked(tx)?;
        ctx.k.vault().put(tx, &secret_name(id, "token"), &key)?;
        let connection = connection::ready(tx, &row, &who, None)?;
        Ok(Step::Done { connection_id: row.id, connection, ask_allowance: false })
    })
}

// Both native entry and Settings use the same fixed connector. Neither model
// list identifies an account, and a provider reply might quote the submitted key.
pub(super) async fn check_studio_key(hub: &Hub, id: &str, key: &Secret) -> Result<Identity> {
    let (adapter, manifest) = hub.connector(id)?;
    adapter.check_studio_key(key).await.map_err(|code| {
        if code == Code::AuthRequired {
            Error::new(
                Code::AuthRequired,
                "The service did not accept this key. Check that it belongs to this service.",
            )
        } else {
            Error::new(Code::Unavailable, "Could not check this key. Try again later.")
        }
    })?;
    Ok(Identity { id: id.to_owned(), name: format!("{} key", manifest.name), ..Default::default() })
}
