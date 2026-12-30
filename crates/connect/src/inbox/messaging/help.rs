//! A review is for one arrival and one audience. An answer has no editable
//! destination. Both directions resolve the originals under the write lock.
use super::*;
use crate::content_hash;
use chausar_kernel::{
    ById, Op, Tx,
    team_help::{HelpPost, HelpRoom, TeamHelp},
};

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct ReviewedHelp {
    id: String,
    revision: String,
}

#[derive(Serialize, JsonSchema)]
struct TeamHelpReview {
    thread_id: String,
    message_id: String,
    origin: MessagingScope,
    group: bool,
    post: String,
    rooms: Vec<HelpRoom>,
    #[serde(skip)]
    route: String,
    #[serde(skip)]
    reply_revision: String,
}

#[derive(Serialize, JsonSchema)]
struct TeamReplyReview {
    thread_id: String,
    origin: MessagingScope,
    group: bool,
    room: HelpRoom,
    post: String,
    text: String,
    revision: String,
    #[serde(skip)]
    attempt: Attempt,
    #[serde(skip)]
    route: String,
    #[serde(skip)]
    reply_revision: String,
}

fn changed() -> Error {
    Error::conflict(
        "Check the latest message and who has access. In a team chat with a member, choose Link messaging apps. Only new messages without files can be shared.",
    )
}

fn owner(c: &Ctx) -> Result<()> {
    if !c.is_host_owner() || c.approval().is_some() || c.model_request().is_some() {
        return Err(chausar_kernel::people::nothing_here());
    }
    Ok(())
}

fn team(c: &Ctx) -> Result<Arc<TeamHelp>> {
    owner(c)?;
    c.k.ext::<TeamHelp>().ok_or_else(changed)
}

fn origin(c: &Ctx, db: &Db, t: &Thread, m: &Message, route: &str) -> Result<MessagingScope> {
    let ws = c.workspace()?;
    let entity = match t.channel.as_str() {
        "telegram" if t.group_chat => {
            if m.meta["telegram_topic"].as_str().is_some_and(|v| !v.is_empty()) {
                return Err(Error::invalid(
                    "This Telegram reply would go to the whole group. Reply in the original topic in Telegram.",
                ));
            }
            db.query_row("SELECT sender FROM inbox_telegram_routes WHERE workspace_id=? AND message_id=? AND sender=recipient",
                params![ws,m.id],|r|r.get::<_,String>(0)).optional()?.ok_or_else(changed)?
        }
        "slack" | "discord" => t.id.clone(),
        _ => return Err(changed()),
    };
    let mut choices = select(c, db, None, Some((&m.id, &entity)), None)?;
    if choices.len() != 1 {
        return Err(changed());
    }
    let scope = choices.remove(0);
    if t.channel == "slack"
        && !db
            .prepare_cached(
                "SELECT 1 FROM events WHERE workspace_id=? AND seq=? AND data->>'$.reply_route'=?
         AND data->>'$.group'=? AND data->>'$.identity_id'=? AND data->>'$.external_id'=?",
            )?
            .exists(params![ws, scope.seq, route, t.group_chat, m.identity_id, m.external_id])?
    {
        return Err(changed());
    }
    if m.meta["automatic"] == true
        || assist::automatic(&m.meta, &scope.sender)
        || rules::is_opt_out(&m.text)
        || m.meta["body_incomplete"] == true
        || !m.attachments.is_empty()
        || m.text.trim().is_empty()
        || m.text.contains("<!--")
        || facts::credential(&m.text)
        || t.external_thread.is_empty()
        || t.external_thread.starts_with("new:")
    {
        return Err(changed());
    }
    pairing::leave_out(&m.text)?;
    Ok(scope)
}

fn review(c: &Ctx, db: &Db, id: &str, sending: Option<&str>) -> Result<TeamHelpReview> {
    let api = team(c)?;
    let ws = c.workspace()?;
    let t = thread(db, ws, id)?;
    if t.state != ThreadState::Open
        || chausar_kernel::hold::is_held(db, ws)?
        || db
            .prepare_cached(
                "SELECT 1 FROM inbox_outbox WHERE workspace_id=? AND thread_id=? AND id IS NOT ?
             AND state IN ('queued','uncertain','sending')",
            )?
            .exists(params![ws, id, sending])?
    {
        return Err(changed());
    }
    // An old sender in a busy channel must never stand in for the latest arrival.
    let last: String = db.query_row(
        "SELECT m.id FROM inbox_messages m LEFT JOIN inbox_outbox o ON o.id=m.id
         WHERE m.workspace_id=? AND m.thread_id=? AND (m.direction='in' OR o.state IN ('sent','delivered','read'))
         ORDER BY m.received_at DESC,m.rowid DESC LIMIT 1",
        params![ws,id], |r|r.get(0),
    ).optional()?.ok_or_else(changed)?;
    let m = message(db, ws, &last)?;
    if m.direction != Direction::In {
        return Err(changed());
    }
    let route = routing::check(db, &t, None)?;
    let origin = origin(c, db, &t, &m, &route)?;
    let service = match origin.channel.as_str() {
        "slack" => "Slack",
        "telegram" => "Telegram",
        "discord" => "Discord",
        _ => return Err(changed()),
    };
    let post = format!("{service} · {} · {}\n\n{}", origin.thread, origin.sender, m.text);
    if post.encode_utf16().count() > 4000 {
        return Err(changed());
    }
    let reply_revision = assist::help_revision(db, &t, sending)?;
    let mut rooms = (api.rooms)(c, db, &origin)?;
    if rooms.is_empty() {
        return Err(changed());
    }
    for room in &mut rooms {
        room.revision = content_hash(&json!([
            ws,
            id,
            last,
            m.external_id,
            origin,
            origin.seq,
            route,
            reply_revision,
            post,
            room
        ]));
    }
    Ok(TeamHelpReview {
        thread_id: id.into(),
        message_id: last,
        origin,
        group: t.group_chat,
        post,
        rooms,
        route,
        reply_revision,
    })
}

fn ask(c: &Ctx, i: ReviewedHelp) -> Result<ById> {
    let api = team(c)?;
    c.write(|tx| {
        let r = review(c, tx, &i.id, None)?;
        let room = r.rooms.into_iter().find(|v| v.revision == i.revision).ok_or_else(changed)?;
        (api.post)(
            tx,
            HelpPost {
                workspace: c.workspace()?,
                room: &room.id,
                id: &format!("msg_help_{}", r.message_id),
                text: &r.post,
                revision: &room.revision,
            },
        )?;
        Ok(ById { id: room.id })
    })
}

fn stale() -> Error {
    Error::conflict(
        "This review is out of date. Check the latest customer message in Inbox and review the team answer again.",
    )
}

fn prepared() -> Error {
    Error::conflict(
        "A team reply is already prepared. Review it in Inbox or discard it there before preparing another answer.",
    )
}

struct Attempt {
    key: String,
    existing: Option<String>,
}

// Keep the original key and review valid for existing drafts. A discard is
// final. Bind every later preview and its new outbox key to the discarded IDs,
// even when two reviews have identical words or the clock hasn't advanced.
fn attempt(db: &Db, ws: &str, source: &str, revision: &mut String, sending: Option<&str>) -> Result<Attempt> {
    // Only local message IDs may enter the key pattern.
    if !source.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_') {
        return Err(stale());
    }
    let mut key = format!("team-help:{source}");
    let mut query = db.prepare_cached(
        "SELECT id, key, state FROM inbox_outbox WHERE workspace_id=?1 AND (key=?2 OR key GLOB ?3) ORDER BY id",
    )?;
    let mut rows = query.query(params![ws, key, format!("{key}/*")])?;
    let mut discarded = vec![];
    let mut existing = None;
    while let Some(row) = rows.next()? {
        let id: String = row.get("id")?;
        if !id.starts_with("msg_team_") {
            return Err(stale());
        }
        match enum_col(row, "state")? {
            OutboxState::Discarded => {
                discarded.push(id);
                continue;
            }
            OutboxState::Sent | OutboxState::Delivered | OutboxState::Read => {
                return Err(Error::conflict(
                    "A reply was already sent. Check the conversation in Inbox before following up.",
                ));
            }
            OutboxState::Draft => {}
            OutboxState::Sending | OutboxState::Failed if sending == Some(&id) => {}
            OutboxState::Failed => return Err(prepared()),
            OutboxState::Queued | OutboxState::Sending | OutboxState::Uncertain => {
                return Err(Error::conflict(
                    "A reply may still be on its way. Check delivery in Inbox before preparing another answer.",
                ));
            }
        }
        if existing.replace((id, row.get::<_, String>("key")?)).is_some() {
            return Err(stale());
        }
    }
    if !discarded.is_empty() {
        key = format!("{key}/{}", content_hash(&json!(discarded)));
        *revision = content_hash(&json!([revision, key]));
    }
    if existing.as_ref().is_some_and(|(_, saved)| saved != &key) {
        return Err(stale());
    }
    let existing = existing.map(|(id, _)| id);
    if sending.is_some() && existing.as_deref() != sending {
        return Err(stale());
    }
    Ok(Attempt { key, existing })
}

fn reply(c: &Ctx, db: &Db, id: &str, sending: Option<&str>) -> Result<TeamReplyReview> {
    let mut a = (team(c)?.answer)(c, db, id).map_err(|_| stale())?;
    let attempt = attempt(db, c.workspace()?, &a.source, &mut a.revision, sending)?;
    let original = message(db, c.workspace()?, &a.source)?;
    let r = review(c, db, &original.thread_id, sending)?;
    let room = r.rooms.into_iter().find(|v| v.id == a.room).ok_or_else(changed)?;
    if original.id != r.message_id
        || facts::credential(&a.text)
        || content_hash(&json!([room.revision, r.post])) != a.post_revision
        || (r.origin.channel == "discord" && a.text.encode_utf16().count() > 2000)
    {
        return Err(changed());
    }
    // A group destination has a different address from the customer. Check
    // both, including the parent Slack channel of a thread, on every review
    // and again under the delivery lock. Normal send preflight still applies.
    let t = thread(db, c.workspace()?, &r.thread_id)?;
    let to = routing::recipient(db, &t)?;
    let mut recipients = vec![r.origin.sender.as_str(), to.as_str()];
    if t.channel == "slack"
        && let Some((channel, _)) = t.external_thread.split_once(':')
    {
        recipients.push(channel);
    }
    recipients.sort_unstable();
    recipients.dedup();
    for recipient in recipients {
        guard::last_look(c, db, &t.channel, recipient, Some("reply"), None)?;
    }
    pairing::leave_out(&a.text)?;
    Ok(TeamReplyReview {
        thread_id: r.thread_id,
        origin: r.origin,
        group: r.group,
        room,
        post: r.post,
        text: a.text,
        revision: a.revision,
        attempt,
        route: r.route,
        reply_revision: r.reply_revision,
    })
}

fn prepare(c: &Ctx, i: ReviewedHelp) -> Result<ById> {
    let ws = c.workspace()?;
    c.write(|tx| {
        let r = reply(c, tx, &i.id, None)?;
        if r.revision != i.revision {
            return Err(stale());
        }
        if let Some(id) = r.attempt.existing {
            let m = message(tx, ws, &id)?;
            if m.meta["team_answer"] != i.id || m.meta["team_review"] != i.revision {
                return Err(prepared());
            }
            if m.text != r.text
                || m.thread_id != r.thread_id
                || m.meta["reply_route"] != r.route
                || m.meta["reply_revision"] != r.reply_revision
            {
                return Err(stale());
            }
            return Ok(ById { id: r.thread_id });
        }
        let input: send::SendInput = serde_json::from_value(json!({
            "key":r.attempt.key,"text":r.text,"thread_id":r.thread_id
        }))?;
        let meta = json!({
            "purpose":"reply","attachments":[],"files":[],"expect":[],
            "reply_route":r.route,"reply_revision":r.reply_revision,
            "team_answer":i.id,"team_review":i.revision
        });
        send::save_draft(tx, ws, &r.thread_id, &chausar_kernel::new_id("msg_team"), &input, None, &meta)?;
        Ok(ById { id: r.thread_id })
    })
}

pub(in crate::inbox) fn marked(m: &Message) -> bool {
    m.id.starts_with("msg_team_") || (m.direction == Direction::Out && m.meta.get("team_review").is_some())
}

pub(in crate::inbox) fn keyed(c: &Ctx, i: &send::SendInput, m: &Message) -> Result<()> {
    if !marked(m) {
        return Ok(());
    }
    owner(c)?;
    if m.delivery == Some(OutboxState::Discarded) {
        return Err(stale());
    }
    if i.draft_id.as_ref() != Some(&m.id)
        || i.thread_id.as_ref() != Some(&m.thread_id)
        || i.text.as_ref() != Some(&m.text)
        || i.route.as_deref() != m.meta["reply_route"].as_str()
        || i.reply_revision.as_deref() != m.meta["reply_revision"].as_str()
    {
        return Err(changed());
    }
    Ok(())
}

/// Also called after preflight and at the delivery boundary. Never queue an
/// owner-only review to run under a different actor.
pub(in crate::inbox) fn guard(c: &Ctx, tx: &Tx, t: &Thread, m: &Message) -> Result<()> {
    if !marked(m) {
        return Ok(());
    }
    check_draft(c, tx, t, m)?;
    reviewed_quiet_hours(tx, t, tx.now)
}

pub(in crate::inbox) fn check_draft(c: &Ctx, db: &Db, t: &Thread, m: &Message) -> Result<()> {
    owner(c)?;
    let id = m.meta["team_answer"].as_str().ok_or_else(changed)?;
    let r = reply(c, db, id, Some(&m.id))?;
    if r.thread_id != t.id
        || r.text != m.text
        || m.meta["team_review"] != r.revision
        || m.meta["reply_route"] != r.route
        || m.meta["reply_revision"] != r.reply_revision
        || !m.meta["template"].is_null()
        || m.meta["attachments"] != json!([])
        || m.meta["files"] != json!([])
    {
        return Err(changed());
    }
    Ok(())
}

pub(super) fn register(s: &mut Setup) {
    s.ops.add(
        Op::read("inbox.team_help_preview", "Review a customer message for the team").ui_only().owner_only(),
        |c: Ctx, i: ById| async move {
            c.read(|db| {
                let tx = db.unchecked_transaction()?;
                review(&c, &tx, &i.id, None)
            })
        },
    );
    s.ops.add(
        Op::write("inbox.ask_team", "Ask the team about a customer message").ui_only().owner_only(),
        |c: Ctx, i: ReviewedHelp| async move { ask(&c, i) },
    );
    s.ops.add(
        Op::read("inbox.team_reply_preview", "Review a team answer for a customer").ui_only().owner_only(),
        |c: Ctx, i: ById| async move {
            c.read(|db| {
                let tx = db.unchecked_transaction()?;
                let r = reply(&c, &tx, &i.id, None)?;
                if r.attempt.existing.is_some() {
                    return Err(prepared());
                }
                Ok(r)
            })
        },
    );
    s.ops.add(
        Op::write("inbox.team_reply", "Save a team answer as an Inbox draft").ui_only().owner_only(),
        |c: Ctx, i: ReviewedHelp| async move { prepare(&c, i) },
    );
}
