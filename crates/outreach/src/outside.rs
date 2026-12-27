//! What outreach needs from other modules, always through their operations.

use crate::address::{Address, Family, family};
use crate::sequence::authority;
use crate::sequence::store::Seq;
use crate::{About, From, Sender, reply};
use chausar_kernel::{Code, Ctx, Error, Result};
use serde_json::{Value, json};

/// A connected account messages can go out from.
#[derive(Debug, Clone, PartialEq)]
pub struct Account {
    pub id: String,
    pub connector: String,
    /// What the recipient sees, as far as we know: the address, else the name.
    pub label: String,
    /// The address or name alone, without whose it is.
    pub plain: String,
    pub usable: bool,
    pub problem: Option<String>,
    /// Addresses this account is reached at, as compared.
    pub keys: Vec<String>,
    /// The record the owner said it belongs to (`connections.belongs`), such as a client.
    pub whose: Option<About>,
}

/// Every connected account. Empty when nothing is connected, or connections are not installed.
pub async fn accounts(c: &Ctx) -> Result<Vec<Account>> {
    if c.k.ops().get("connections.list").is_none() {
        return Ok(vec![]);
    }
    let v = authority::system(c)?.call("connections.list", json!({})).await?;
    let s = |v: &Value| v.as_str().map(str::trim).filter(|s| !s.is_empty()).map(str::to_string);
    let mut all: Vec<Account> = v
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|x| {
            let a = &x["account"];
            let connector = s(&x["connector"])?;
            let found = [s(&a["email"]), s(&a["handle"]), s(&a["id"])];
            let plain = s(&a["email"])
                .or_else(|| s(&a["handle"]))
                .or_else(|| s(&a["name"]))
                .or_else(|| s(&x["label"]))
                .unwrap_or_else(|| connector.clone());
            Some(Account {
                id: s(&x["id"])?,
                label: plain.clone(),
                plain,
                // The inbox refuses to send from anything else, so do we.
                // One whose record was archived, merged or forgotten sends nothing until it is set again.
                usable: x["state"] == "ready" && x["orphaned"] != true,
                problem: s(&x["problem"]),
                whose: match (s(&x["belongs_to"]["type"]), s(&x["belongs_to"]["id"])) {
                    (Some(kind), Some(id)) => Some(About { kind, id }),
                    _ => None,
                },
                keys: found
                    .iter()
                    .flatten()
                    .filter_map(|t| Address::parse(t, Some(&connector)).ok())
                    .map(|a| a.key())
                    .collect(),
                connector,
            })
        })
        .collect();
    // A client's mailbox is shown, and approved, as theirs.
    for a in all.iter_mut() {
        if let Some(w) = a.whose.clone() {
            a.label = format!("{}, {}'s mailbox", a.plain, title_of(c, &w).await);
        }
    }
    Ok(all)
}

/// Whether an account can carry a message on this channel. `email` means any mailbox.
fn carries(a: &Account, channel: &str) -> bool {
    a.connector == channel || (matches!(channel, "email" | "mail") && family(&a.connector) == Family::Email)
}

/// The account a message goes out from. It is never guessed: one that is missing, gone or unclear
/// is refused with what to do next.
pub fn choose<'a>(
    all: &'a [Account],
    channel: &str,
    from: Option<&From>,
    for_someone: bool,
) -> Result<&'a Account> {
    if let Some(f) = from {
        let a = all.iter().find(|a| a.id == f.connection_id).ok_or_else(|| {
            Error::new(Code::AuthRequired, "The account this should go out from is no longer connected.")
                .recovery("Connect it again, or choose another account (connections.list) and have the message approved again.")
        })?;
        if !a.usable {
            return Err(Error::new(
                Code::AuthRequired,
                format!("{} needs signing in again before it can send.", a.label),
            )
            .recovery("Repair the connection, then try again.")
            .data(json!({ "connector": a.connector })));
        }
        if !carries(a, channel) {
            return Err(Error::invalid(format!("{} cannot send on {channel}.", a.label))
                .recovery("Choose an account for that channel from connections.list."));
        }
        return Ok(a);
    }
    if for_someone {
        return Err(Error::invalid("Say which account this goes out from.").recovery("It is written on someone's behalf, so the account is never guessed. Pass from with a connection_id from connections.list."));
    }
    // An account that is a client's is never taken because nobody said otherwise.
    let mut fit = all.iter().filter(|a| a.usable && a.whose.is_none() && carries(a, channel));
    match (fit.next(), fit.next()) {
        (Some(a), None) => Ok(a),
        (Some(_), Some(_)) => Err(Error::invalid("More than one account could send this.")
            .recovery("Pass from with a connection_id from connections.list.")),
        (None, _) => Err(Error::new(Code::AuthRequired, format!("No account is connected for {channel}."))
            .recovery("Connect one first.")
            .data(json!({ "connector": channel }))),
    }
}

/// What the record is called, for words a person reads.
async fn title_of(c: &Ctx, rec: &About) -> String {
    match authority::system(c) {
        Ok(k) => k
            .call("objects.get", json!({ "id": rec.id }))
            .await
            .ok()
            .and_then(|v| v["title"].as_str().map(str::to_string)),
        Err(_) => None,
    }
    .filter(|t| !t.trim().is_empty())
    .unwrap_or_else(|| "That client".into())
}

/// Whether a message about `about` is for `client`: it is that record, or points at it with a relation
/// field.
pub async fn serves(c: &Ctx, about: &About, client: &About) -> Result<bool> {
    if about == client {
        return Ok(true);
    }
    // Connect owns this question: the same answer as when it checks a send itself.
    if c.k.ops().get("connections.record_belongs").is_some() {
        let v = authority::system(c)?
            .call("connections.record_belongs", json!({ "record_id": about.id, "client_id": client.id }))
            .await?;
        return Ok(v["belongs"] == true);
    }
    if c.k.ops().get("objects.related").is_none() {
        return Ok(false);
    }
    let v = authority::system(c)?.call("objects.related", json!({ "id": about.id })).await?;
    Ok(v.as_array()
        .into_iter()
        .flatten()
        .any(|l| l["direction"] == "out" && l["id"] == client.id && l["type"] == client.kind))
}

fn others(a: &Account, who: &str) -> Error {
    Error::invalid(format!("{} is {who}'s mailbox, so it is only used for messages about {who}.", a.plain))
        .recovery(
            "Choose a mailbox that is not a client's, or the one that belongs to the client this is about.",
        )
}

/// The account a message is to go out from, and the client it is bound to. `whose` is resolved here, in
/// code, to the one usable account that belongs to that record and carries the channel; nothing else
/// is ever used instead. An account that is a client's is refused for a message about anyone else.
pub async fn sender(
    c: &Ctx,
    all: &[Account],
    channel: &str,
    from: Option<&Sender>,
    about: Option<&About>,
) -> Result<(Account, Option<About>)> {
    sender_in(c, all, channel, from, about, None).await
}

/// Whether `to` is somebody who is already in conversation `thread`, and that conversation is in
/// this very account: an answer in it goes from there. A conversation that has not started yet
/// (`new:`), one in another account, a group chat, and anybody who is not in it are not.
pub async fn is_answer(c: &Ctx, a: &Account, channel: &str, thread: &str, to: &str) -> bool {
    let Ok(k) = authority::system(c) else { return false };
    let Ok(v) = k.call("inbox.thread", json!({ "id": thread })).await else { return false };
    let t = &v["thread"];
    let ext = t["external_thread"].as_str().unwrap_or_default();
    if t["connection_id"].as_str() != Some(a.id.as_str())
        || ext.starts_with("new:")
        || t["group_chat"] == true
        || !t["channel"].as_str().is_some_and(|x| x == a.connector || x == channel)
    {
        return false;
    }
    let key = |s: &str| {
        crate::address::Address::parse(s, Some(channel))
            .map(|a| a.key())
            .unwrap_or_else(|_| s.trim().to_lowercase())
    };
    let want = key(to);
    let mut people: Vec<String> = v["person"]["identities"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|i| i["channel"].as_str().is_none_or(|ch| ch == t["channel"].as_str().unwrap_or_default()))
        .filter_map(|i| i["address"].as_str().map(key))
        .collect();
    // A chat is reached by the chat's own address.
    if matches!(channel, "telegram" | "whatsapp" | "slack" | "discord") {
        people.push(key(ext));
        people.push(key(ext.split(':').next().unwrap_or_default()));
    }
    people.contains(&want)
}

/// The same, and when the message answers an existing conversation (`reply`: its id and who it is
/// for), a client's account may also be used for it without a record: the conversation is the
/// client's already.
pub async fn sender_in(
    c: &Ctx,
    all: &[Account],
    channel: &str,
    from: Option<&Sender>,
    about: Option<&About>,
    reply: Option<(&str, &str)>,
) -> Result<(Account, Option<About>)> {
    let chosen = match from {
        Some(Sender { connection_id: Some(_), whose: Some(_) })
        | Some(Sender { connection_id: None, whose: None }) => {
            return Err(Error::invalid("Say which account to send from in one way only.").recovery(
                "Pass from as {connection_id} or as {whose: {type, id}}, not both and not neither.",
            ));
        }
        Some(Sender { whose: Some(w), .. }) => {
            if !record_exists(c, &w.kind, &w.id).await? {
                return Err(Error::invalid("The record named in from.whose does not exist.")
                    .recovery("Name the client the mailbox was said to belong to."));
            }
            let name = title_of(c, w).await;
            let mine: Vec<&Account> =
                all.iter().filter(|a| a.whose.as_ref() == Some(w) && carries(a, channel)).collect();
            let usable: Vec<&Account> = mine.iter().copied().filter(|a| a.usable).collect();
            match (usable.as_slice(), mine.first()) {
                ([a], _) => (*a).clone(),
                ([], None) => {
                    return Err(Error::invalid(format!("{name} has no mailbox connected yet."))
                        .recovery("Connect one on that channel and say it is theirs with connections.belongs. Another account is never used instead."));
                }
                ([], Some(a)) => {
                    return Err(Error::new(
                        Code::AuthRequired,
                        format!("{} ({name}'s mailbox) needs signing in again before it can send.", a.plain),
                    )
                    .recovery("Repair the connection, then try again."));
                }
                _ => {
                    return Err(Error::invalid(format!("{name} has more than one mailbox on {channel}."))
                        .recovery("Pass from with the connection_id of the one to use."));
                }
            }
        }
        _ => {
            let f = from.and_then(|f| f.connection_id.as_ref()).map(|id| From { connection_id: id.clone() });
            choose(all, channel, f.as_ref(), about.is_some())?.clone()
        }
    };
    let Some(client) = chosen.whose.clone() else { return Ok((chosen, None)) };
    let name = title_of(c, &client).await;
    match about {
        Some(a) if serves(c, a, &client).await? => Ok((chosen, Some(client))),
        _ => match reply {
            Some((thread, to)) if is_answer(c, &chosen, channel, thread, to).await => {
                Ok((chosen, Some(client)))
            }
            _ => Err(others(&chosen, &name)),
        },
    }
}

/// The same question again when the message is due, without asking anyone: what the account belongs
/// to now against the client it was checked for. An account that has become another client's holds
/// the message.
pub fn belongs_now(a: &Account, checked: Option<&About>, about: Option<&About>) -> Option<String> {
    let now = a.whose.as_ref()?;
    if Some(now) == checked || Some(now) == about {
        return None;
    }
    Some(format!(
        "{} now belongs to another client, so this message is held. Check whose it is (connections.belongs), then approve it again.",
        a.plain
    ))
}

/// Whether a record exists, so a message that claims to be about an order really is.
pub async fn record_exists(c: &Ctx, kind: &str, id: &str) -> Result<bool> {
    if c.k.ops().get("objects.get").is_none() {
        return Err(Error::missing("objects.get", "Records cannot be looked up, so this cannot be checked."));
    }
    match authority::system(c)?.call("objects.get", json!({ "id": id })).await {
        Ok(v) => Ok(v["type"] == kind || v["object"]["type"] == kind),
        Err(e) if e.code == Code::NotFound => Ok(false),
        Err(e) => Err(e),
    }
}

/// Look at the conversation itself just before sending. Anything from them we have not dealt with
/// is put in line, and the message waits for it.
pub async fn unseen_replies(c: &Ctx, s: &Seq) -> Result<bool> {
    let Some(thread) = &s.thread_id else { return Ok(false) };
    let v = c.call("inbox.thread", json!({ "id": thread })).await?;
    let messages =
        v["messages"].as_array().ok_or_else(|| Error::internal("inbox.thread gave no messages"))?;
    let identities = v["person"]["identities"].as_array().cloned().unwrap_or_default();
    let came: Vec<reply::Incoming> = messages
        .iter()
        .filter(|m| m["direction"] == "in" && m["received_at"].as_i64().unwrap_or(i64::MAX) >= s.created_at)
        .filter_map(|m| {
            let from = identities
                .iter()
                .find(|i| i["id"] == m["identity_id"])
                .and_then(|i| i["address"].as_str())
                .unwrap_or(&s.address);
            Some(reply::Incoming {
                id: m["id"].as_str()?.into(),
                thread_id: Some(thread.clone()),
                channel: s.channel.clone(),
                address: from.into(),
                subject: m["subject"].as_str().map(Into::into),
                text: m["text"].as_str().unwrap_or_default().into(),
                headers: m["meta"].clone(),
                received_at: m["received_at"].as_i64().unwrap_or(0),
            })
        })
        .collect();
    if came.is_empty() {
        return Ok(false);
    }
    c.write(|tx| {
        let mut waiting = false;
        for m in &came {
            waiting |= reply::record(tx, &s.workspace_id, m)?;
        }
        Ok(waiting)
    })
}
