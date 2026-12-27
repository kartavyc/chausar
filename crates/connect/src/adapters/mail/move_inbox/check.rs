//! What counts as proof of a move. A message is moved when the server maps its UID, or when it has
//! positively left Inbox and can be identified in the destination. A MOVE is never sent twice.
use super::*;
use std::collections::BTreeSet;

/// RFC 6154 and 8457 folders that show messages also filed elsewhere, so a message in Inbox may
/// already be in one and nothing new arrives when it is moved there.
const VIEWS: [&str; 3] = ["\\All", "\\Flagged", "\\Important"];

pub(super) struct Prepared {
    imap: Imap,
    dest_validity: u32,
    next: Option<u32>,
    /// Inbox UID to the copy of that same message a view already showed before the move.
    held: BTreeMap<u32, u32>,
}

impl Prepared {
    // A mapping must name a new UID, or the copy seen before the move.
    fn accepts(&self, uid: u32, dest: u32) -> bool {
        self.held.get(&uid) == Some(&dest) || self.next.is_none_or(|next| dest >= next)
    }
}

fn code(rows: &Lines, name: &str) -> Option<u32> {
    let mut result = None;
    for (line, _) in rows {
        let upper = line.to_ascii_uppercase();
        if let Some(rest) = upper.strip_prefix(&format!("* OK [{name} ")) {
            if result.is_some() {
                return None;
            }
            result = Some(number(rest.split_once(']')?.0)?);
        }
    }
    result
}

async fn matches(m: &mut Imap, uid: u32, item: &Item) -> bool {
    m.cmd(&format!("UID FETCH {uid} (UID FLAGS BODY.PEEK[HEADER.FIELDS (MESSAGE-ID)])"))
        .await
        .is_ok_and(|rows| exact_header(&rows, uid, &item.rfc))
}

// The one message with this Message-ID in the open folder.
async fn find(m: &mut Imap, item: &Item) -> Option<u32> {
    let rows = m.cmd(&format!("UID SEARCH HEADER Message-ID {}", quote(&item.rfc))).await.ok()?;
    let id = one_uid(rows)?;
    matches(m, id, item).await.then_some(id)
}

// Only a folder the server itself marks as a view. A name such as "All Mail" proves nothing.
async fn is_view(m: &mut Imap, folder: &str) -> bool {
    let Ok(rows) = m.cmd(&format!("LIST \"\" {}", quote(folder))).await else {
        return false;
    };
    let mut found = None;
    for (line, literal) in rows {
        if !line.to_ascii_uppercase().starts_with("* LIST (") {
            continue;
        }
        let Some((flags, rest)) = line.split_once(')') else { return false };
        if mailbox_name(rest, literal).as_deref() != Some(folder) {
            continue;
        }
        if found.is_some() {
            return false;
        }
        found = Some(
            flags[8..]
                .split_ascii_whitespace()
                .any(|f| VIEWS.iter().any(|view| f.eq_ignore_ascii_case(view))),
        );
    }
    found == Some(true)
}

// Size and arrival time, which stay the same for one message shown in two folders. Two different
// messages can carry one Message-ID, so the header alone does not identify a copy.
async fn stamp(m: &mut Imap, uid: u32) -> Option<(u32, String)> {
    let rows = m.cmd(&format!("UID FETCH {uid} (UID RFC822.SIZE INTERNALDATE)")).await.ok()?;
    let mut found = None;
    for (line, literal) in rows {
        let upper = line.to_ascii_uppercase();
        let Some((_, attrs)) = upper.strip_prefix("* ").and_then(|s| s.split_once(" FETCH (")) else {
            continue;
        };
        let mut rest = attrs.strip_suffix(')')?.trim();
        let (mut id, mut size, mut date) = (None, None, None);
        while !rest.is_empty() {
            if let Some(value) = rest.strip_prefix("UID ") {
                let (n, tail) = value.split_once(' ').unwrap_or((value, ""));
                id = number(n);
                rest = tail.trim_start();
            } else if let Some(value) = rest.strip_prefix("RFC822.SIZE ") {
                let (n, tail) = value.split_once(' ').unwrap_or((value, ""));
                size = number(n);
                rest = tail.trim_start();
            } else if let Some(value) = rest.strip_prefix("INTERNALDATE \"") {
                let (at, tail) = value.split_once('"')?;
                date = Some(at.to_string());
                rest = tail.trim_start();
            } else if let Some(value) = rest.strip_prefix("FLAGS (") {
                rest = value.split_once(')')?.1.trim_start();
            } else {
                return None;
            }
        }
        if id == Some(uid)
            && let (Some(size), Some(date)) = (size, date)
        {
            if literal.is_some() || found.is_some() {
                return None;
            }
            found = Some((size, date));
        }
    }
    found
}

pub(super) async fn prepare(k: &Cfg, p: &Plan) -> Result<Prepared> {
    let mut m = Imap::connect(&k.imap.0, k.imap.1, k.plain, &k.user, &k.pass).await?;
    let caps = m.cmd("CAPABILITY").await?;
    if !caps.iter().any(|(line, _)| {
        line.to_ascii_uppercase()
            .strip_prefix("* CAPABILITY ")
            .is_some_and(|s| s.split_ascii_whitespace().any(|v| matches!(v, "MOVE" | "IMAP4REV2")))
    }) {
        return Err(Error::new(Code::NotAllowedNow, "This mail server cannot move emails safely."));
    }
    // An ordinary destination already holding a copy is not proof of this move.
    let dest = m.cmd(&format!("EXAMINE {}", quote(&p.destination))).await?;
    let dest_validity = code(&dest, "UIDVALIDITY").ok_or_else(changed)?;
    let next = code(&dest, "UIDNEXT");
    let mut shown = BTreeMap::new();
    if is_view(&mut m, &p.destination).await {
        for (&uid, item) in &p.items {
            // Two selected messages with one Message-ID cannot be told apart here.
            if p.items.values().filter(|other| other.rfc == item.rfc).count() == 1
                && let Some(copy) = find(&mut m, item).await
                && let Some(seen) = stamp(&mut m, copy).await
            {
                shown.insert(uid, (copy, seen));
            }
        }
    }
    let (source, status) = m.command("SELECT INBOX").await?;
    if code(&source, "UIDVALIDITY") != Some(p.validity)
        || status.to_ascii_uppercase().starts_with("OK [READ-ONLY]")
    {
        return Err(changed());
    }
    for (&uid, item) in &p.items {
        if !matches(&mut m, uid, item).await {
            return Err(changed());
        }
    }
    let mut held = BTreeMap::new();
    for (uid, (copy, seen)) in shown {
        if stamp(&mut m, uid).await == Some(seen) {
            held.insert(uid, copy);
        }
    }
    Ok(Prepared { imap: m, dest_validity, next, held })
}

fn sequence(set: &str) -> Option<Vec<u32>> {
    let mut ids = vec![];
    for part in set.split(',') {
        let (first, last) = part.split_once(':').unwrap_or((part, part));
        let (a, b) = (number(first)?, number(last)?);
        if b < a || b - a >= LIMIT as u32 || ids.len() + (b - a) as usize >= LIMIT {
            return None;
        }
        ids.extend(a..=b);
    }
    (ids.iter().collect::<BTreeSet<_>>().len() == ids.len()).then_some(ids)
}

// Accept only an actual response code, with an exact one-to-one UID map.
fn mapping(rows: Lines, status: String, dest: u32, p: &Plan) -> Option<BTreeMap<u32, u32>> {
    let mut result = None;
    for (line, literal) in rows.into_iter().chain([(format!("* {status}"), None)]) {
        if literal.is_some() {
            return None;
        }
        let upper = line.to_ascii_uppercase();
        let Some(rest) = upper.strip_prefix("* OK [COPYUID") else { continue };
        if result.is_some() {
            return None;
        }
        let mut parts = rest.strip_prefix(' ')?.split_once(']')?.0.split_ascii_whitespace();
        if number(parts.next()?)? != dest {
            return None;
        }
        let from = sequence(parts.next()?)?;
        let to = sequence(parts.next()?)?;
        if parts.next().is_some() || from.len() != to.len() || from.iter().any(|id| !p.items.contains_key(id))
        {
            return None;
        }
        result = Some(from.into_iter().zip(to).collect());
    }
    Some(result.unwrap_or_default())
}

// Which of the selected UIDs are still in the open Inbox. Only one well-formed SEARCH answer
// counts; other untagged news, such as EXPUNGE, may arrive with it.
async fn still_there(m: &mut Imap, p: &Plan, uids: &str) -> Option<BTreeSet<u32>> {
    let rows = m.cmd(&format!("UID SEARCH UID {uids}")).await.ok()?;
    let mut answer = None;
    for (line, _) in rows {
        let upper = line.to_ascii_uppercase();
        if upper.starts_with("* ESEARCH") {
            return None;
        }
        let Some(rest) = upper.strip_prefix("* SEARCH") else { continue };
        if answer.is_some() || !(rest.is_empty() || rest.starts_with(' ')) {
            return None;
        }
        let mut found = BTreeSet::new();
        for word in rest.split_ascii_whitespace() {
            let uid = number(word)?;
            if !p.items.contains_key(&uid) || !found.insert(uid) {
                return None;
            }
        }
        answer = Some(found);
    }
    answer
}

// After a refusal or a lost answer, a fresh read-only session says what is left in Inbox.
async fn look_again(k: &Cfg, p: &Plan, uids: &str) -> Option<BTreeSet<u32>> {
    let mut m = Imap::connect(&k.imap.0, k.imap.1, k.plain, &k.user, &k.pass).await.ok()?;
    let rows = m.cmd("EXAMINE INBOX").await.ok()?;
    if code(&rows, "UIDVALIDITY") != Some(p.validity) {
        return None;
    }
    still_there(&mut m, p, uids).await
}

// For a message the server did not map. Call only once it has positively left Inbox: a vanished
// source alone cannot distinguish a move from another client's deletion.
async fn locate(m: &mut Prepared, p: &Plan, uid: u32, item: &Item) -> Option<u32> {
    let rows = m.imap.cmd(&format!("EXAMINE {}", quote(&p.destination))).await.ok()?;
    if code(&rows, "UIDVALIDITY") != Some(m.dest_validity) {
        return None;
    }
    let id = find(&mut m.imap, item).await?;
    let new = m.next.is_some_and(|next| id >= next);
    (new || m.held.get(&uid) == Some(&id)).then_some(id)
}

pub(super) async fn execute(k: &Cfg, mut m: Prepared, p: &Plan, uids: &str) -> Result<Value> {
    let mut moved = BTreeMap::new();
    let command = format!("UID MOVE {uids} {}", quote(&p.destination));
    let answer = m.imap.command(&command).await;
    let left = match answer {
        Ok((rows, status)) => {
            let map = mapping(rows, status, m.dest_validity, p)
                .filter(|map| map.iter().all(|(&uid, &dest)| m.accepts(uid, dest)));
            // Recheck every source, mapped or not: a server can copy and then fail to remove.
            let left = still_there(&mut m.imap, p, uids).await;
            if let Some(mut map) = map {
                let mut claimed = map.values().copied().collect::<BTreeSet<_>>();
                // With no answer about Inbox, the server's own mapping stands and nothing is added.
                if let Some(left) = &left {
                    map.retain(|uid, _| !left.contains(uid));
                    for (&uid, item) in &p.items {
                        if !map.contains_key(&uid)
                            && !left.contains(&uid)
                            && let Some(dest) = locate(&mut m, p, uid, item).await
                            && claimed.insert(dest)
                        {
                            map.insert(uid, dest);
                        }
                    }
                }
                moved = map;
            }
            left
        }
        // Some may have moved, but nothing is confirmed. Looking helps the owner check.
        Err(_) => {
            // Close the session that failed before opening another.
            drop(m.imap);
            look_again(k, p, uids).await
        }
    };
    let confirmed = moved
        .iter()
        .map(|(uid, dest)| {
            json!({
                "message_id":p.items[uid].id, "external_id":format!("{}:{dest}",m.dest_validity)
            })
        })
        .collect::<Vec<_>>();
    if moved.len() != p.items.len() {
        let unresolved = p
            .items
            .iter()
            .filter(|(uid, _)| !moved.contains_key(uid))
            .map(|(_, item)| &item.id)
            .collect::<Vec<_>>();
        let still = left.iter().flatten().map(|uid| &p.items[uid].id).collect::<Vec<_>>();
        return Err(Error::new(Code::Uncertain, format!("The mail server confirmed {} of {} moves.", moved.len(), p.items.len()))
            .recovery("Check Inbox and the destination folder before settling the receipt. Do not repeat the move.")
            .data(json!({"confirmed":confirmed,"unconfirmed":unresolved,"still_in_inbox":still,"destination":p.destination})));
    }
    Ok(json!({"moved":confirmed,"destination":p.destination}))
}
