//! Filing what arrives: once per (source, external id), in the sender's order, with opt-outs
//! honoured in the same transaction.

use super::rules;
use super::{OutboxEvent, OutboxMachine, ThreadEvent, ThreadMachine};
use crate::connection::Connection;
use crate::connector::Inbound;
use chausar_kernel::forget;
use chausar_kernel::rusqlite::{Connection as Db, OptionalExtension, params};
use chausar_kernel::{
    Actor, Code, Ctx, Error, JobCtx, JobHandler, NewEvent, NewJob, Outcome, Result, Setup, Tx, new_id,
};
use serde::Deserialize;
use serde_json::{Value, json};

mod mail_copies;

pub const RESOLVE_JOB: &str = "inbox.resolve";
pub const CONSENT_JOB: &str = "inbox.consent";

#[derive(Debug, Default)]
pub struct Filed {
    pub new_messages: Vec<String>,
    pub duplicates: usize,
    pub statuses: usize,
}

/// The source that external ids are unique within: the account, not the connection row, so a
/// reconnected account does not file its history twice.
pub fn source(c: &Connection) -> String {
    match &c.account {
        Some(a) if !a.id.is_empty() => format!("{}:{}", c.connector, a.id),
        _ => format!("{}:{}", c.connector, c.id),
    }
}

pub fn file(tx: &Tx, c: &Connection, items: &[Inbound]) -> Result<Filed> {
    file_items(tx, c, items, None, Source { polled: false, verified: false })
}

/// Messages the service signed for this account. They prove who wrote, and nothing about folders.
pub(crate) fn file_signed(tx: &Tx, c: &Connection, items: &[Inbound]) -> Result<Filed> {
    file_items(tx, c, items, None, Source { polled: false, verified: true })
}

/// The webhook checked this account's signature and credential revision inside this write.
pub(crate) fn file_whatsapp(ctx: &Ctx, tx: &Tx, c: &Connection, items: &[Inbound]) -> Result<Filed> {
    file_items(tx, c, items, Some(ctx), Source { polled: false, verified: true })
}

// Only the polling transaction rechecks the connection and cursor after a
// provider read. Metadata carried by a generic import is never proof of that.
pub(crate) fn file_poll(tx: &Tx, c: &Connection, items: &[Inbound]) -> Result<Filed> {
    file_items(tx, c, items, None, Source { polled: true, verified: true })
}

/// Only the poller that checked the original credential can establish personal group routes.
pub(crate) fn file_telegram(ctx: &Ctx, tx: &Tx, c: &Connection, items: &[Inbound]) -> Result<Filed> {
    file_items(tx, c, items, Some(ctx), Source { polled: true, verified: true })
}

pub(crate) fn file_discord(ctx: &Ctx, tx: &Tx, c: &Connection, items: &[Inbound]) -> Result<Filed> {
    file_items(tx, c, items, Some(ctx), Source { polled: true, verified: true })
}

/// How the items came to us. An import is neither.
#[derive(Clone, Copy)]
struct Source {
    polled: bool,
    /// Came straight from the service, so it vouches for the sender.
    verified: bool,
}

fn file_items(
    tx: &Tx,
    c: &Connection,
    items: &[Inbound],
    service: Option<&Ctx>,
    from: Source,
) -> Result<Filed> {
    chausar_kernel::hold::require_running(tx, &c.workspace_id)?;
    let Source { polled, verified } = from;
    let poll = service.filter(|_| polled);
    // Only a receive webhook authenticated for this line can end the hold.
    if matches!(c.connector.as_str(), crate::adapters::sendblue::ID | crate::adapters::linq::ID)
        && (!verified || polled)
    {
        return Ok(Filed::default());
    }
    let ws = c.workspace_id.as_str();
    let src = source(c);
    let mailbox = polled.then(|| super::direct_email::mailbox_hash(c)).flatten();
    let mode = c.config.get("group_mode").and_then(Value::as_str).unwrap_or("mentions").to_string();
    let discord_mode =
        (c.connector == "discord").then(|| c.config[crate::adapters::chat::discord::MODE].as_str()).flatten();
    if discord_mode == Some("off") {
        return Ok(Filed::default());
    }
    let discord_scoped = discord_mode == Some("scoped");
    let mut out = Filed::default();
    for it in items {
        let discord_grant = if discord_scoped {
            let Some(ctx) = poll.filter(|_| polled && verified && tx.actor() == "system:connect.poll") else {
                continue;
            };
            let Some(grant) = super::discord::admit(ctx, tx, c, it)? else { continue };
            Some(grant)
        } else {
            None
        };
        // First of all, so a pairing code reaches no message, name, event or address memory.
        let (it, pairing) = super::pairing::take_out(it);
        let it = &*it;
        if it.external_id.is_empty() || (!polled && c.connector == crate::adapters::teams::ID) {
            continue;
        }
        if let Some(status) = &it.status {
            out.statuses += delivery(tx, c, &it.external_id, status, &it.meta)? as usize;
            continue;
        }
        if polled && c.connector == "slack" && !super::slack::accepts(tx, c, it)? {
            pairing.revoke();
            continue;
        }
        let first = tx.execute(
            "INSERT OR IGNORE INTO inbox_seen(workspace_id,source,external_id,at) VALUES(?,?,?,?)",
            params![ws, src, it.external_id, tx.now],
        )?;
        if first == 0 {
            pairing.revoke();
            if !polled
                || c.connector != crate::adapters::teams::ID
                || !super::teams::file_edit(tx, c, &src, it)?
            {
                out.duplicates += 1;
            }
            continue;
        }
        if it.ours {
            pairing.revoke();
            continue;
        }
        if verified && pairing.is_attempt(c, it) {
            // Used up or refused, it is never a message, and the sender is told nothing.
            pairing.identify(tx, c, it, service)?;
            continue;
        }
        // Said anywhere else, a code has been seen by others and stops working.
        pairing.revoke();
        if verified
            && let Some(ctx) = service
            && super::pairing::confirm(ctx, tx, c, it)?
        {
            continue;
        }
        let telegram_group = c.connector == "telegram" && (it.group || it.thread.starts_with('-'));
        if telegram_group
            && poll.is_some()
            && let Some(left) = it.meta["telegram_left"].as_str()
        {
            super::pairing::telegram::departure(tx, c, &it.thread, left)?;
            continue;
        }
        if let Some(previous) =
            mailbox.as_deref().map(|key| mail_copies::previous(tx, c, it, key)).transpose()?.flatten()
        {
            tx.execute(
                "UPDATE inbox_seen SET message_id=? WHERE workspace_id=? AND source=? AND external_id=?",
                params![previous, ws, src, it.external_id],
            )?;
            out.duplicates += 1;
            continue;
        }
        let (person_id, identity_id, new_person) =
            identity(tx, ws, &c.connector, &it.from, it.from_name.as_deref())?;
        let linked = if polled { super::watch::imap::thread_for(tx, c, it)? } else { None };
        let thread_id = match linked {
            Some(id) => id,
            None => thread_for(tx, c, it, (!it.group).then_some(person_id.as_str()))?,
        };
        if c.connector == crate::adapters::linq::ID {
            let agent = crate::adapters::linq::agent(tx, c)?;
            if tx.execute(
                "UPDATE inbox_threads SET assigned_agent=? WHERE id=? AND workspace_id=? AND person_id=?
                 AND group_chat=0 AND (assigned_agent IS NULL OR assigned_agent=?1)",
                params![agent, thread_id, ws, person_id],
            )? != 1
            {
                return Err(crate::adapters::linq::changed());
            }
        }
        let account_addressed = rules::addressed(it.group, it.mentioned, &mode);
        let addressed = if polled && c.connector == "slack" && it.group {
            super::slack::channel::arriving(tx, c, &it.thread, &thread_id, it.mentioned, account_addressed)?
        } else {
            account_addressed
        };
        let id = new_id("msg");
        let author = identity_id.clone();
        let mut meta = it.meta.clone();
        // A later Slack review may have a narrower listening rule. Only a
        // verified arrival can attest that this message mentioned the bot.
        if polled && c.connector == "slack" && it.group && addressed {
            if !meta.is_object() {
                meta = json!({});
            }
            meta["slack_mentioned"] = json!(it.mentioned);
        }
        if let Some(fields) = meta.as_object_mut() {
            fields.remove("approval_mailbox");
            if c.connector != "mail" || mailbox.is_none() {
                fields.remove("imap_visible");
            }
            // Only the voice note job's own record counts, never one that arrived with the message.
            fields.remove("voice_note");
            if let Some(mailbox) = &mailbox {
                fields.insert("approval_mailbox".into(), json!(mailbox));
            }
        }
        tx.execute(
            "UPDATE inbox_threads SET reply_identity=? WHERE id=? AND person_id=? AND reply_identity IS NULL",
            params![identity_id, thread_id, person_id],
        )?;
        tx.execute(
            "INSERT INTO inbox_messages(id,workspace_id,thread_id,direction,author,identity_id,text,subject,attachments,external_id,sent_at,received_at,meta) VALUES(?,?,?,'in',?,?,?,?,?,?,?,?,?)",
            params![id, ws, thread_id, author, identity_id, it.text, it.subject, serde_json::to_string(&it.attachments)?, it.external_id, it.sent_at, tx.now, meta.to_string()],
        )?;
        // Addresses people wrote to us are ones Chausar saw (see `chausar_net::seen`).
        if !discord_scoped {
            chausar_net::seen::remember_text(tx, ws, &it.text, tx.now)?;
        }
        tx.execute(
            "UPDATE inbox_seen SET message_id=? WHERE workspace_id=? AND source=? AND external_id=?",
            params![id, ws, src, it.external_id],
        )?;
        let candidate = polled && !super::watch::imap::duplicate(c, it, items);
        let keep = super::watch::keep_reminder(tx, c, &thread_id, candidate.then_some(it), &id)?;
        // Out-of-order arrivals keep the latest times; the list is ordered by when they wrote.
        tx.execute(
            "UPDATE inbox_threads SET last_message_at=max(last_message_at,?1), last_inbound_at=max(coalesce(last_inbound_at,0),?1), unread=unread+1,
             waiting_on=CASE WHEN ?3 THEN waiting_on END, remind_at=CASE WHEN ?3 THEN remind_at END WHERE id=?2",
            params![it.sent_at, thread_id, keep],
        )?;
        if !keep {
            tx.advance::<ThreadMachine>(&thread_id, ThreadEvent::Received, None)?;
        }
        // Any inbound message still cancels a scheduled send, even when a watch ignores it.
        stop_follow_ups(tx, &thread_id, "They replied.")?;
        // A personal text alone does not create a business contact.
        if new_person && c.connector != crate::adapters::linq::ID && !discord_scoped {
            tx.enqueue(
                NewJob::new(ws, RESOLVE_JOB, json!({ "person_id": person_id }))
                    .dedupe(format!("resolve:{person_id}")),
            )?;
        }
        let opted_out =
            !it.group && rules::is_opt_out(&it.text) && record_opt_out(tx, c, it, &person_id, &id)?;
        // Personal routes are the only automatic destination for Telegram groups. Keep one
        // human inbox copy even when there is no proof or nobody has accepted an invitation.
        if telegram_group
            && mode != "off"
            && let Some(ctx) = poll
        {
            super::pairing::telegram::arrived(ctx, tx, c, it, &thread_id, &id, addressed)?;
        }
        // A voice note the owner asked to have written down is announced once it has been.
        let written_first = polled
            && addressed
            && c.connector == "telegram"
            && !is_held(tx, &person_id)
            && super::voice_note::begin(tx, c, it, &id, &thread_id, opted_out)?;
        if is_held(tx, &person_id) {
            // Their own new act, kept. Nothing wakes an agent or a workflow: the owner is told.
            if addressed {
                tx.emit(NewEvent::new(
                    ws,
                    "inbox",
                    "held",
                    &thread_id,
                    json!({
                        "message_id": id, "thread_id": thread_id, "channel": c.connector, "person_id": person_id,
                        "why": "asked_to_be_forgotten",
                    }),
                ))?;
            }
        } else if let Some(grant) = discord_grant {
            tx.emit(NewEvent::new(ws, "inbox", "discord_message", &thread_id, json!({"message_id":id})))?;
            super::discord::enqueue(tx, c, grant, &thread_id, &id, &person_id)?;
        } else if addressed && !written_first && !telegram_group {
            let h = |k: &str| it.meta.get(k).cloned().unwrap_or(Value::Null);
            // Bind account-specific workflow starts to this exact route. No mailbox address
            // or access token is copied into the event.
            // Imports may carry arbitrary metadata. Only a poll that rechecked this account
            // can attest to a message's folder membership at arrival.
            let folder_ids = if polled { it.meta["folder_ids"].as_array() } else { None };
            let thread = super::thread(tx, ws, &thread_id)?;
            let route = super::routing::check(tx, &thread, None).ok();
            let personal = c.connector == crate::adapters::linq::ID;
            let seq = tx.emit(NewEvent::new(
                ws,
                "inbox",
                "received",
                &thread_id,
                json!({
                    "message_id": id, "thread_id": thread_id, "channel": c.connector, "person_id": person_id,
                    "identity_id": identity_id,
                    "connection_id": c.id, "reply_route": route, "has_files": !it.attachments.is_empty(),
                    "from": (!personal).then(||rules_address(&c.connector, &it.from)), "subject": it.subject,
                    "external_id": it.external_id, "rfc_message_id": h("message_id"),
                    "in_reply_to": h("in_reply_to"), "references": h("references"),
                    "auto_submitted": h("auto_submitted"), "precedence": h("precedence"), "x_autoreply": h("x_autoreply"),
                    "folder_ids": folder_ids, "automatic": it.meta["automatic"] == true,
                    "delivery_failure": is_bounce(it),
                    "group": it.group, "opted_out": opted_out, "untrusted": true,
                    "preview": if personal { String::new() } else { it.text.chars().take(200).collect::<String>() },
                }),
            ))?;
            if polled && c.connector == "mail" && tx.actor() == "system:connect.poll" {
                crate::adapters::mail::filing::enqueue(tx, c, it, &id)?;
            }
            if polled && c.connector == "slack" && !opted_out {
                // Listening to extra messages for review cannot expand a workflow trigger.
                super::slack::enqueue(tx, c, &thread, &id, &person_id, seq, !account_addressed)?;
            }
        }
        out.new_messages.push(id);
    }
    Ok(out)
}

/// Apply delivery news. Old news (delivered after read) is ignored, not an error.
fn delivery(tx: &Tx, c: &Connection, external_id: &str, status: &str, meta: &Value) -> Result<bool> {
    let ws = &c.workspace_id;
    let id: Option<String> = tx
        .query_row(
            "SELECT m.id FROM inbox_messages m JOIN inbox_threads t ON m.thread_id=t.id AND m.workspace_id=t.workspace_id
             WHERE m.workspace_id=? AND m.external_id=? AND m.direction='out'
             AND ((t.channel<>'linq' AND ?3<>'linq') OR (t.channel='linq' AND ?3='linq' AND t.connection_id=?4))",
            params![ws, external_id, c.connector, c.id],
            |r| r.get(0),
        )
        .optional()?;
    let Some(id) = id else { return Ok(false) };
    let ev = match status {
        "delivered" => OutboxEvent::Deliver,
        "read" => OutboxEvent::See,
        "failed" | "undelivered" | "bounced" => OutboxEvent::Fail,
        _ => return Ok(false),
    };
    match tx.advance::<OutboxMachine>(&id, ev, Some(status)) {
        Ok(_) => {
            let thread: String =
                tx.query_row("SELECT thread_id FROM inbox_messages WHERE id=?", [&id], |r| r.get(0))?;
            let failed = ev == OutboxEvent::Fail;
            let error = if failed { why(meta) } else { Value::Null };
            if let Some(title) = error["title"].as_str() {
                tx.execute("UPDATE inbox_outbox SET error=? WHERE id=?", params![title, id])?;
            }
            tx.emit(NewEvent::new(
                ws,
                "inbox",
                "delivery",
                &thread,
                json!({
                    "message_id": id, "thread_id": thread, "external_id": external_id, "status": status,
                    "delivery_failure": failed,
                    // The other side's own reason, so whoever sent it can tell a limit from a wrong number.
                    "error": error,
                }),
            ))?;
            Ok(true)
        }
        Err(e) if e.code == Code::NotAllowedNow => Ok(false),
        Err(e) => Err(e),
    }
}

/// The first reason a service gave for a message that did not arrive: its code and its words.
fn why(meta: &Value) -> Value {
    let e = &meta["errors"][0];
    let title = ["title", "message"]
        .iter()
        .find_map(|k| e[*k].as_str())
        .map(|t| t.chars().take(200).collect::<String>());
    if e["code"].is_null() && title.is_none() {
        Value::Null
    } else {
        json!({ "code": e["code"], "title": title })
    }
}

/// Find or create the person behind an address on a channel.
pub fn identity(
    tx: &Tx,
    ws: &str,
    channel: &str,
    address: &str,
    name: Option<&str>,
) -> Result<(String, String, bool)> {
    let address = normalise(channel, address);
    if let Some((pid, iid)) = tx
        .query_row(
            "SELECT person_id, id FROM inbox_identities WHERE workspace_id=? AND channel=? AND address=?",
            params![ws, channel, address],
            |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)),
        )
        .optional()?
    {
        return Ok((pid, iid, false));
    }
    let pid = new_id("prs");
    let iid = new_id("idn");
    let display = name.filter(|n| !n.trim().is_empty()).unwrap_or(&address).trim().to_string();
    tx.execute(
        "INSERT INTO inbox_people(id,workspace_id,name,created_at,updated_at) VALUES(?,?,?,?,?)",
        params![pid, ws, display, tx.now, tx.now],
    )?;
    tx.execute(
        "INSERT INTO inbox_identities(id,workspace_id,person_id,channel,address,name,created_at) VALUES(?,?,?,?,?,?,?)",
        params![iid, ws, pid, channel, address, name, tx.now],
    )?;
    // Someone who asked to be forgotten starts again as a new record, marked as such.
    if keys_of(channel, &address)
        .is_some_and(|k| matches!(forget::forgotten(tx, ws, &k), Ok(v) if v.contains(&true)))
    {
        tx.execute("UPDATE inbox_people SET forgotten_at=? WHERE id=?", params![tx.now, pid])?;
    }
    Ok((pid, iid, true))
}

/// The keys an address is known by to the kernel's forgotten list: the address itself and, for a
/// chat account, `channel:id`. `None` when none can be read.
pub(crate) fn keys_of(channel: &str, address: &str) -> Option<Vec<String>> {
    let k: Vec<String> = [address.to_string(), format!("{channel}:{}", address.trim())]
        .iter()
        .filter_map(|a| chausar_kernel::address::key_in(a, None).ok())
        .collect();
    (!k.is_empty()).then_some(k)
}

/// Whether this person asked to be forgotten, wrote again, and the owner has not lifted it.
pub fn is_held(c: &Db, person_id: &str) -> bool {
    c.query_row(
        "SELECT forgotten_at IS NOT NULL AND lifted_at IS NULL FROM inbox_people WHERE id=?",
        [person_id],
        |r| r.get(0),
    )
    .unwrap_or(false)
}

/// Nothing goes to someone held, whoever asks, until the owner lifts it.
pub fn deny_while_held(c: &Db, person_id: Option<&str>) -> Result<()> {
    match person_id {
        Some(p) if is_held(c, p) => Err(Error::new(
            Code::Denied,
            "This person asked to be forgotten, so Chausar does not contact them. Answering needs their new agreement.",
        )
        .recovery("If they have clearly asked to be in touch again, the owner can allow it on their page.")),
        _ => Ok(()),
    }
}

/// Only the owner may touch a conversation with someone held: no agent, workflow or system job.
pub fn deny_unless_owner(actor: &Actor, c: &Db, person_id: Option<&str>) -> Result<()> {
    match person_id {
        Some(p) if !matches!(actor, Actor::Owner) && is_held(c, p) => Err(Error::new(
            Code::Denied,
            "This person asked to be forgotten. Answering them needs their new agreement, and only the owner can decide that.",
        )),
        _ => Ok(()),
    }
}

fn rules_address(channel: &str, a: &str) -> String {
    normalise(channel, a)
}

/// A bounce or delivery report rather than a person writing.
pub fn is_bounce(it: &Inbound) -> bool {
    let f = it.from.to_lowercase();
    f.contains("mailer-daemon")
        || f.contains("postmaster@")
        || it.meta.get("report_type").and_then(Value::as_str) == Some("delivery-status")
}

/// Email addresses are case-insensitive; phone numbers lose spaces and dashes.
pub fn normalise(channel: &str, address: &str) -> String {
    let a = address.trim();
    if a.contains('@') && !a.starts_with('@') {
        // `Name <a@b>` to `a@b`.
        let inner = a.rsplit_once('<').map(|(_, r)| r.trim_end_matches('>')).unwrap_or(a);
        return inner.trim().to_lowercase();
    }
    if channel == "whatsapp" || a.starts_with('+') {
        return a.chars().filter(|c| c.is_ascii_digit() || *c == '+').collect();
    }
    a.to_string()
}

fn thread_for(tx: &Tx, c: &Connection, it: &Inbound, person: Option<&str>) -> Result<String> {
    let ws = &c.workspace_id;
    let key = if it.thread.is_empty() { it.from.clone() } else { it.thread.clone() };
    if let Some(id) = tx
        .query_row(
            "SELECT id FROM inbox_threads WHERE workspace_id=? AND channel=? AND connection_id IS ? AND external_thread=?",
            params![ws, c.connector, (!c.id.starts_with("builtin_")).then_some(&c.id), key],
            |r| r.get::<_, String>(0),
        )
        .optional()?
    {
        return Ok(id);
    }
    let id = new_id("thr");
    tx.execute(
        "INSERT INTO inbox_threads(id,workspace_id,channel,connection_id,external_thread,subject,person_id,group_chat,state,last_message_at,unread,created_at,updated_at) VALUES(?,?,?,?,?,?,?,?,'open',?,0,?,?)",
        params![id, ws, c.connector, (!c.id.starts_with("builtin_")).then_some(&c.id), key, it.subject, person, it.group, it.sent_at, tx.now, tx.now],
    )?;
    tx.emit(NewEvent::new(ws, "inbox", "thread_created", &id, json!({ "channel": c.connector })))?;
    Ok(id)
}

pub fn stop_follow_ups(tx: &Tx, thread_id: &str, why: &str) -> Result<usize> {
    let ids: Vec<String> = {
        let mut q =
            tx.prepare_cached("SELECT id FROM inbox_followups WHERE thread_id=? AND state='waiting'")?;
        q.query_map([thread_id], |r| r.get(0))?.collect::<chausar_kernel::rusqlite::Result<_>>()?
    };
    for id in &ids {
        super::timer::stop(tx, id, why)?;
    }
    Ok(ids.len())
}

pub(super) fn record_opt_out(
    tx: &Tx,
    c: &Connection,
    it: &Inbound,
    person_id: &str,
    message_id: &str,
) -> Result<bool> {
    let ws = &c.workspace_id;
    let note =
        format!("They wrote \"{}\" on {}.", it.text.trim().chars().take(40).collect::<String>(), c.connector);
    if !opt_out(tx, ws, person_id, &note)? {
        return Ok(false);
    }
    if c.connector == crate::adapters::teams::ID {
        // Another edit can land before the consent job reads the evidence.
        let evidence: String = it.text.chars().take(500).collect();
        tx.execute(
            "UPDATE inbox_messages SET meta=json_set(meta,'$.teams_opt_out_text',?) WHERE id=?",
            params![evidence, message_id],
        )?;
    }
    tx.enqueue(NewJob::new(
        ws,
        CONSENT_JOB,
        json!({
            "person_id": person_id, "channel": c.connector, "address": it.from, "message_id": message_id,
        }),
    ))?;
    Ok(true)
}

/// Stop all contact with a person at once: follow-ups stop and queued messages are discarded.
/// Returns false when they had already opted out.
pub fn opt_out(tx: &Tx, ws: &str, person_id: &str, note: &str) -> Result<bool> {
    let n = tx.execute(
        "UPDATE inbox_people SET opted_out_at=?, opt_out_note=?, updated_at=? WHERE id=? AND workspace_id=? AND opted_out_at IS NULL",
        params![tx.now, note, tx.now, person_id, ws],
    )?;
    if n == 0 {
        return Ok(false);
    }
    let threads: Vec<String> = {
        let mut q = tx.prepare_cached("SELECT id FROM inbox_threads WHERE person_id=?")?;
        q.query_map([person_id], |r| r.get(0))?.collect::<chausar_kernel::rusqlite::Result<_>>()?
    };
    for t in &threads {
        stop_follow_ups(tx, t, "They opted out.")?;
        let queued: Vec<String> = {
            let mut q = tx.prepare_cached(
                "SELECT id FROM inbox_outbox WHERE thread_id=? AND state IN ('queued','draft')",
            )?;
            q.query_map([t], |r| r.get(0))?.collect::<chausar_kernel::rusqlite::Result<_>>()?
        };
        for id in &queued {
            tx.execute("UPDATE inbox_outbox SET error='They opted out.' WHERE id=?", [id])?;
            tx.advance::<OutboxMachine>(id, OutboxEvent::Discard, Some("opted out"))?;
        }
    }
    tx.emit(NewEvent::new(ws, "inbox", "opted_out", person_id, json!({ "note": note })))?;
    Ok(true)
}

/// Match a new person to a business object, creating one when the business module is present.
struct Resolve;
#[async_trait::async_trait]
impl JobHandler for Resolve {
    async fn run(&self, job: JobCtx) -> Result<Outcome> {
        #[derive(Deserialize)]
        struct P {
            person_id: String,
        }
        let p: P = job.payload()?;
        let ws = job.workspace()?.to_string();
        let person = job.read(|c| super::person(c, &ws, &p.person_id))?;
        // Someone held gets no record in the business until the owner lifts it.
        if person.asked_forgotten || person.object_id.is_some() || job.k.ops().get("objects.create").is_none()
        {
            return Outcome::done();
        }
        let ctx = job.k.ctx(Actor::system("inbox"), Some(&ws));
        let mut fields = json!({ "name": person.name });
        for i in &person.identities {
            if i.address.contains('@') {
                fields["email"] = json!(i.address);
            } else if i.address.starts_with('+') {
                fields["phone"] = json!(i.address);
            }
        }
        // Reuse an existing person with the same email before creating one.
        let mut object_id = None;
        if let Some(email) = fields.get("email").cloned()
            && job.k.ops().get("objects.query").is_some()
        {
            let q = ctx
                .call("objects.query", json!({ "type": "person", "where": [{ "field": "email", "op": "eq", "value": email }], "limit": 1 }))
                .await;
            if let Ok(v) = q {
                object_id = v.pointer("/rows/0/id").and_then(Value::as_str).map(str::to_string);
            }
        }
        if object_id.is_none() {
            let v = job
                .step("create", || {
                    ctx.call(
                        "objects.create",
                        json!({ "type": "person", "fields": fields, "origin": "inbox" }),
                    )
                })
                .await?;
            object_id = v.get("id").and_then(Value::as_str).map(str::to_string);
        }
        if let Some(oid) = object_id {
            job.write(|tx| {
                tx.execute(
                    "UPDATE inbox_people SET object_id=?, updated_at=? WHERE id=?",
                    params![oid, tx.now, p.person_id],
                )?;
                tx.emit(NewEvent::new(
                    &ws,
                    "inbox",
                    "person_linked",
                    &p.person_id,
                    json!({ "object_id": oid }),
                ))?;
                Ok(())
            })?;
        }
        Outcome::done()
    }
}

/// Hand an opt-out to the outreach module, which owns consent and the do-not-contact list.
/// The inbox has already stopped its own follow-ups and queued messages for this person.
struct Consent;
#[async_trait::async_trait]
impl JobHandler for Consent {
    async fn run(&self, job: JobCtx) -> Result<Outcome> {
        #[derive(Deserialize)]
        struct P {
            person_id: String,
            channel: String,
            address: String,
            message_id: String,
        }
        let p: P = job.payload()?;
        let ws = job.workspace()?.to_string();
        let text: String = job.read(|c| {
            Ok(c.query_row(
                "SELECT CASE ?2
                        WHEN 'teams' THEN coalesce(json_extract(meta,'$.teams_opt_out_text'),text)
                        WHEN 'whatsapp_device' THEN coalesce(json_extract(meta,'$.whatsapp_opt_out_text'),text)
                        ELSE text END FROM inbox_messages WHERE id=?1",
                params![p.message_id, p.channel],
                |r| r.get(0),
            )?)
        })?;
        let ctx: Ctx = job.k.ctx(Actor::system("inbox"), Some(&ws));
        let address = normalise(&p.channel, &p.address);
        if job.k.ops().get("consent.record").is_some() {
            job.step("consent", || async {
                ctx.call("consent.record", json!({
                    "address": address, "purpose": "messages", "channel": p.channel, "granted": false,
                    "evidence": { "source": format!("inbox:{}", p.message_id), "given_by": "person", "text": text.chars().take(500).collect::<String>() },
                }))
                .await
            })
            .await?;
        }
        if job.k.ops().get("suppression.add").is_some() {
            job.step("suppression", || async {
                ctx.call("suppression.add", json!({ "value": address, "channel": p.channel, "reason": "They asked not to be contacted.", "source": format!("inbox:{}", p.message_id) })).await
            })
            .await?;
        }
        let _ = p.person_id;
        Outcome::done()
    }
}

pub fn register(s: &mut Setup) {
    s.job(RESOLVE_JOB, Resolve);
    s.job(CONSENT_JOB, Consent);
}

pub fn unknown_channel(channel: &str) -> Error {
    Error::invalid(format!("There is no channel called \"{channel}\"."))
}
