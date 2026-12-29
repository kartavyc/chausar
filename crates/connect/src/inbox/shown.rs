//! What the owner reads before a message leaves (docs/design/what-a-yes-covers.md): who it goes to,
//! from which account, and every part that leaves, read from the draft and the conversation as
//! they are, made from the same pieces as `ops::send_facts`. What cannot be read is refused.

use super::outgoing::parts_for;
use super::send::{self, SendInput};
use base64::Engine;
use chausar_kernel::shown::Shown;
use chausar_kernel::{Ctx, Error, Result};
use serde_json::Value;
use sha2::Digest;

/// `inbox.send`: to, from, subject, the words or the template filled in, and every file.
pub async fn send(ctx: Ctx, v: Value) -> Result<Vec<Shown>> {
    let ws = ctx.workspace()?.to_string();
    let i: SendInput = serde_json::from_value(v).map_err(|e| Error::invalid(e.to_string()))?;
    let existing = send::keyed(&ctx, &i)?;
    let thread_id = existing.as_ref().map(|m| m.thread_id.clone()).or_else(|| i.thread_id.clone());
    let thread = match &thread_id {
        Some(id) => Some(ctx.read(|c| super::thread(c, &ws, id))?),
        None => None,
    };
    let (channel, to, account) = match &thread {
        Some(t) => (
            t.channel.clone(),
            send::recipient(&ctx, t)?,
            t.connection_id.as_deref().and_then(|id| crate::who::account(&ctx, id)),
        ),
        None => {
            let channel = i.channel.clone().unwrap_or_else(|| "message".into());
            let account = match i.from.as_ref().map(|f| f.connection_id.as_str()) {
                Some(id) => crate::who::account(&ctx, id),
                None => crate::who::only_account(&ctx, &channel),
            };
            let to = i.to.clone().ok_or_else(|| Error::invalid("Say who the message is for."))?;
            (channel, to, account)
        }
    };
    let parts = parts_for(&ctx, existing.as_ref(), &i, thread.as_ref())?;
    let loaded = parts.load(&ctx).await?;
    let group = if thread.as_ref().is_some_and(|t| t.group_chat) { ", a group chat" } else { "" };
    let mut out = vec![Shown::new("To", format!("{to} on {channel}{group}"))];
    let mut from = Shown::new(
        "From",
        account.as_ref().map_or_else(|| "No account chosen yet".to_string(), crate::who::account_name),
    );
    if let Some(row) = account.as_ref().filter(|row| channel == "mail" && row.connector == "mail") {
        from.digest = Some(crate::adapters::email::binding(row));
    }
    out.push(from);
    if let Some(cc) = existing.as_ref().and_then(|m| m.meta["owner_cc"]["addresses"].as_str()) {
        out.push(Shown::new("Cc", cc));
    }
    if let Some(s) = parts.subject.as_ref().filter(|s| !s.trim().is_empty()) {
        out.push(Shown::new("Subject", s.clone()));
    }
    if let Some(t) = &parts.template {
        out.push(Shown::new("Template", format!("{} ({})", t.name, t.language)));
        for (n, p) in t.params.iter().enumerate() {
            out.push(Shown::new(format!("Template value {}", n + 1), p.clone()));
        }
    }
    // What leaves: for a template, the words it says once filled in, read from the account.
    if !loaded.text.trim().is_empty() {
        out.push(Shown::new("Message", loaded.text.clone()));
    }
    for (index, f) in loaded.files.iter().enumerate() {
        let bytes = base64::engine::general_purpose::STANDARD.decode(&f.base64).map_err(|_| {
            Error::new(
                chausar_kernel::Code::Conflict,
                format!("The file \"{}\" cannot be read, so nobody was asked.", f.name),
            )
        })?;
        let name = match parts.expect.get(index).and_then(|e| e.version) {
            Some(version) => format!("{} · v{version}", f.name),
            None => f.name.clone(),
        };
        out.push(Shown::file(&name, bytes.len() as u64, &hex::encode(sha2::Sha256::digest(&bytes))));
    }
    Ok(out)
}

/// `inbox.forget_threads`: every conversation that would go, with how many messages, follow-ups and
/// files; each tied to the ids of everything in it, so a message that arrives after the question
/// makes it a different question. Group chats and ids not here are said to stay.
pub fn forget_threads(
    c: &chausar_kernel::rusqlite::Connection,
    ws: &str,
    ids: &[String],
) -> Result<Vec<Shown>> {
    let (items, stays) = threads(c, ws, ids)?;
    let mut out = chausar_kernel::shown::all_of("Conversations removed for good", &items, None)?;
    out.extend(stays.into_iter().map(|s| Shown::new("Stays", s)));
    Ok(out)
}
/// The conversations among `ids` that would go, as items, and what stays, in words.
pub fn threads(
    c: &chausar_kernel::rusqlite::Connection,
    ws: &str,
    ids: &[String],
) -> Result<(Vec<chausar_kernel::shown::Item>, Vec<String>)> {
    use chausar_kernel::rusqlite::OptionalExtension;
    let (mut items, mut stays) = (vec![], vec![]);
    let ids: std::collections::BTreeSet<&String> = ids.iter().collect();
    for id in ids {
        let row: Option<(String, String, bool, Option<String>)> = c
            .query_row(
                "SELECT t.channel, t.external_thread, t.group_chat, p.name FROM inbox_threads t
                 LEFT JOIN inbox_people p ON p.id=t.person_id WHERE t.workspace_id=? AND t.id=?",
                [ws, id.as_str()],
                |r| Ok((r.get(0)?, r.get(1)?, r.get::<_, i64>(2)? != 0, r.get(3)?)),
            )
            .optional()?;
        let Some((channel, address, group, name)) = row else {
            stays.push(format!("Conversation {id}: it is not in this inbox"));
            continue;
        };
        let who = match name.filter(|n| !n.trim().is_empty()) {
            Some(n) => format!("{n} ({address}) on {channel}"),
            None => format!("{address} on {channel}"),
        };
        if group {
            stays.push(format!("{who}: a group chat, shared with other people"));
            continue;
        }
        let list = |sql: &str| -> Result<Vec<String>> {
            Ok(c.prepare(sql)?
                .query_map([id.as_str()], |r| r.get(0))?
                .collect::<chausar_kernel::rusqlite::Result<_>>()?)
        };
        let msgs = list("SELECT id FROM inbox_messages WHERE thread_id=? ORDER BY id")?;
        let fups = list("SELECT id FROM inbox_followups WHERE thread_id=? ORDER BY id")?;
        let watches =
            list("SELECT id || ':' || state FROM inbox_reply_watches WHERE thread_id=? ORDER BY id")?;
        let mut version = format!("{}|{}", msgs.join(","), fups.join(","));
        if !watches.is_empty() {
            version.push('|');
            version.push_str(&watches.join(","));
        }
        items.push(chausar_kernel::shown::Item {
            id: id.to_string(),
            version,
            name: who,
            detail: format!("{} messages, {} follow-ups", msgs.len(), fups.len()),
            ..Default::default()
        });
    }
    Ok((items, stays))
}
