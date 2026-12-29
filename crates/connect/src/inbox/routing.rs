//! The destination is a property of this conversation. Merging two contacts must
//! never make a mail reply use an older address from a different thread.
use super::*;
use chausar_kernel::Code;
use serde_json::json;

pub(super) fn recipient(db: &rusqlite::Connection, t: &Thread) -> Result<String> {
    if t.group_chat || t.person_id.is_none() {
        return Ok(t.external_thread.clone());
    }
    let chat = matches!(t.channel.as_str(), "telegram" | "whatsapp" | "slack" | "discord")
        && !t.external_thread.starts_with("new:");
    let address: Option<String> = db
        .query_row(
            "SELECT i.address FROM inbox_identities i JOIN inbox_threads t ON t.reply_identity=i.id
         WHERE t.id=? AND i.workspace_id=? AND i.person_id=t.person_id AND i.channel=t.channel",
            params![t.id, t.workspace_id],
            |r| r.get(0),
        )
        .optional()?;
    if !chat {
        return address.ok_or_else(|| Error::invalid("There is no address for this person on that channel."));
    }
    let dest = match t.channel.as_str() {
        "slack" => t.external_thread.split(':').next().unwrap_or_default().to_string(),
        "whatsapp" => format!("+{}", t.external_thread.trim_start_matches('+')),
        _ => t.external_thread.clone(),
    };
    Ok(address.filter(|p| send::same_address(&t.channel, p, &dest)).unwrap_or(dest))
}

/// Bind the reviewed sender and recipient even for an owner-initiated message, where
/// there may be no separate approval. Names, credential rotation and sync times may change.
pub(super) fn check(db: &rusqlite::Connection, t: &Thread, expected: Option<&str>) -> Result<String> {
    if t.channel == crate::adapters::whatsapp_device::ID {
        return Err(crate::adapters::whatsapp_device::read_only());
    }
    if t.channel == crate::adapters::teams::ID {
        return Err(crate::adapters::teams::read_only());
    }
    if t.channel == crate::adapters::lark::ID {
        return Err(crate::adapters::lark::review_only());
    }
    let dest = recipient(db, t)?;
    let account = if let Some(cid) = &t.connection_id {
        crate::connection::get(db, &t.workspace_id, cid)?.account
    } else {
        None
    };
    let account = account.map(|a| (a.id, a.email, a.handle));
    let route = if t.channel == crate::adapters::linq::ID {
        send::linq::route(db, t, &dest)?
    } else {
        crate::content_hash(&json!([
            t.workspace_id,
            t.id,
            t.person_id,
            t.channel,
            t.group_chat,
            t.connection_id,
            account,
            dest
        ]))
    };
    if expected.is_some_and(|v| v != route) {
        return Err(Error::new(
            Code::NotAllowedNow,
            "The recipient or sending account changed. Check this conversation before sending.",
        ));
    }
    Ok(route)
}

pub(super) fn verify(db: &rusqlite::Connection, t: &Thread, m: &Message) -> Result<()> {
    let route = m.meta.get("reply_route").and_then(Value::as_str).ok_or_else(|| {
        Error::new(
            Code::NotAllowedNow,
            "This older message has no confirmed sending account. Check the recipient and write a new reply.",
        )
    })?;
    check(db, t, Some(route))?;
    // An IMAP username or SMTP endpoint can change independently of From.
    // Keep the old route format for existing histories and Sent checks.
    if t.channel == "mail"
        && let Some(binding) = m.meta.get("mail_binding")
    {
        let row = crate::connection::get(
            db,
            &t.workspace_id,
            t.connection_id.as_deref().ok_or_else(super::sent::changed)?,
        )?;
        if binding != &crate::adapters::email::binding(&row) {
            return Err(Error::conflict("Check the original email account."));
        }
    }
    super::assist::guard_delivery(db, t, m)
}
