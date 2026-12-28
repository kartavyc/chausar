//! The actual message a candidate replied to, from local inbox and outbox records.

use super::{Direction, Message, OutboxState, message, person, thread};
use chausar_kernel::address::Address;
use chausar_kernel::rusqlite::{Connection, params};
use chausar_kernel::{Code, Ms, Result};
use serde_json::json;

pub fn recipient_hash(email: &str) -> Option<String> {
    Address::parse(email, Some("email")).ok().map(|a| crate::content_hash(&json!(a.key())))
}

pub(crate) fn mailbox_hash(row: &crate::connection::Connection) -> Option<String> {
    if !super::send::EMAIL.contains(&row.connector.as_str()) {
        return None;
    }
    let account = row.account.as_ref()?;
    let address = recipient_hash(account.email.as_deref()?)?;
    let imap = (row.connector == "mail").then(|| super::sent::mailbox_key(row));
    Some(crate::content_hash(&json!([row.connector, account.id, address, imap])))
}

type VerifySender = dyn Fn(&str, &str, &str, &str) -> Option<String> + Send + Sync;

/// An independent sender lookup supplied by the mail provider. Arguments are the workspace,
/// connector, receiving connection and provider message ID. The result is the authenticated
/// sender mailbox for that exact message. The lookup must be local and must not read MIME headers.
pub struct SenderAuthentication(pub Box<VerifySender>);

pub struct DirectReply {
    pub original: Message,
    pub answer: Message,
    pub received_at: Ms,
    pub rfc_id: String,
}

fn subject(words: &str) -> &str {
    let words = words.trim();
    let lead = words.get(..3);
    if lead.is_some_and(|s| s.eq_ignore_ascii_case("re:")) { words[3..].trim() } else { words }
}

/// The sender must be authenticated independently of MIME. The direct parent must be a confirmed outbound email to this address from this mailbox.
/// IMAP can file the reply under a separate thread when the client omits References.
pub fn reply(
    authentication: &SenderAuthentication,
    db: &Connection,
    ws: &str,
    thread_id: &str,
    message_id: &str,
    address: &str,
    now: Ms,
) -> Result<Option<DirectReply>> {
    let check = || -> Result<Option<DirectReply>> {
        let incoming = thread(db, ws, thread_id)?;
        let answer = message(db, ws, message_id)?;
        if answer.thread_id != incoming.id || answer.direction != Direction::In || incoming.group_chat {
            return Ok(None);
        }
        let (Some(account), Some(person_id), Some(identity), Some(to)) =
            (&incoming.connection_id, &incoming.person_id, &answer.identity_id, recipient_hash(address))
        else {
            return Ok(None);
        };
        if answer.author != *identity
            || !person(db, ws, person_id)?.identities.iter().any(|i| {
                i.id == *identity
                    && i.channel == incoming.channel
                    && recipient_hash(&i.address).as_ref() == Some(&to)
            })
        {
            return Ok(None);
        }
        let Some(external_id) = answer.external_id.as_deref().filter(|id| !id.is_empty()) else {
            return Ok(None);
        };
        let authenticated = (authentication.0)(ws, &incoming.channel, account, external_id);
        if authenticated.as_deref().and_then(recipient_hash).as_ref() != Some(&to) {
            return Ok(None);
        }
        // Mailbox receipt metadata constrains the reply's timing after the provider attests the sender.
        let received_at = match incoming.channel.as_str() {
            "gmail" if answer.meta["gmail_direct"] == true => Some(answer.sent_at),
            "mail" => answer.meta["imap_received_at"].as_i64(),
            _ => None,
        };
        let (Some(received_at), Some(written_at), Some(parent), Some(rfc_id)) = (
            received_at,
            answer.meta["written_at"].as_i64(),
            answer.meta["in_reply_to"].as_str(),
            answer.meta["message_id"].as_str(),
        ) else {
            return Ok(None);
        };
        if answer.meta["automatic"] == true
            || answer.meta["delivery_failure"] == true
            || !answer.attachments.is_empty()
            || rfc_id.is_empty()
            || rfc_id == parent
            || answer.meta["references"]
                .as_array()
                .is_none_or(|refs| refs.last().is_some_and(|last| last != parent))
            || received_at > answer.received_at
            || answer.received_at > now
            || written_at > received_at
        {
            return Ok(None);
        }
        let Some((local_id, _)) = parent.strip_prefix('<').and_then(|p| p.split_once('@')) else {
            return Ok(None);
        };
        let original = message(db, ws, local_id)?;
        if original.direction != Direction::Out
            || original.meta["message_id"] != parent
            || original.meta["sent_to"] != to
            || original.meta["approval_mailbox"].as_str().is_none_or(str::is_empty)
            || original.meta["approval_mailbox"] != answer.meta["approval_mailbox"]
            || original.external_id.as_deref().is_none_or(str::is_empty)
            || !matches!(
                original.delivery,
                Some(OutboxState::Sent | OutboxState::Delivered | OutboxState::Read)
            )
            || received_at <= original.sent_at
            || written_at < original.sent_at.div_euclid(1000) * 1000
            || !original
                .subject
                .as_deref()
                .zip(answer.subject.as_deref())
                .is_some_and(|(a, b)| a.eq_ignore_ascii_case(subject(b)))
        {
            return Ok(None);
        }
        let outgoing = thread(db, ws, &original.thread_id)?;
        if outgoing.group_chat
            || outgoing.channel != incoming.channel
            || outgoing.connection_id.as_ref() != Some(account)
        {
            return Ok(None);
        }
        // A copy can have its own local record or a second provider UID on this record.
        let duplicate: bool = db.query_row(
            "SELECT EXISTS(SELECT 1 FROM inbox_messages m JOIN inbox_threads t ON t.id=m.thread_id
             WHERE m.workspace_id=?1 AND t.workspace_id=m.workspace_id AND t.connection_id=?2
             AND m.direction='in' AND m.id<>?3 AND json_extract(m.meta,'$.message_id')=?4
             UNION ALL SELECT 1 FROM inbox_seen s WHERE s.workspace_id=?1 AND s.message_id=?3 AND s.external_id<>?5)",
            params![ws, account, message_id, rfc_id, external_id],
            |r| r.get(0),
        )?;
        Ok((!duplicate).then_some(DirectReply { rfc_id: rfc_id.into(), original, answer, received_at }))
    };
    match check() {
        Err(e) if e.code == Code::NotFound => Ok(None),
        other => other,
    }
}
