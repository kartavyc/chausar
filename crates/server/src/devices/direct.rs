//! Text between two people. Never use workspace messages, activities or
//! signals here. They are available to agents and other workspace members.
//! A host can still read its own database. This is not end-to-end encryption.
use super::task_people;
use chausar_kernel::base::{WorkspaceKind, WorkspaceState, workspace};
use chausar_kernel::kernel::{SharedMessage, SharedPage, TaskPerson};
use chausar_kernel::rusqlite::{Connection, OptionalExtension, params};
use chausar_kernel::{Actor, Code, Ctx, DONE, Empty, Error, Op, Result, Role, Setup};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::sync::{Arc, Mutex};

fn unavailable() -> Error {
    Error::new(Code::Denied, "This direct chat is unavailable. Check the workspace and who has access.")
}

// Re-resolve *both* identities inside every transaction. Regranting access,
// reusing a display name or changing workspace never restores a former key.
fn members(c: &Ctx, db: &Connection) -> Result<(String, Vec<TaskPerson>)> {
    let ws = c.workspace()?;
    if !matches!(c.actor, Actor::Owner | Actor::Person { role: Role::Member, .. }) {
        return Err(unavailable());
    }
    let w = workspace(db, ws)?;
    if w.kind != WorkspaceKind::Business || w.state != WorkspaceState::Active {
        return Err(unavailable());
    }
    let mut everyone = task_people::list(db, ws, &c.actor)?;
    let me = everyone.iter().position(|p| p.mine).ok_or_else(unavailable)?;
    let mine = everyone.remove(me);
    Ok((mine.key, everyone))
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct DirectPair {
    me: String,
    peer: String,
}

impl DirectPair {
    fn check<'a>(&'a self, c: &Ctx, db: &Connection) -> Result<(&'a str, &'a str)> {
        let (mine, peers) = members(c, db)?;
        if mine != self.me || !peers.iter().any(|p| p.key == self.peer) {
            return Err(unavailable());
        }
        Ok(order(&self.me, &self.peer))
    }
}

fn order<'a>(a: &'a str, b: &'a str) -> (&'a str, &'a str) {
    if a < b { (a, b) } else { (b, a) }
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct DirectPost {
    pair: DirectPair,
    client_id: String,
    text: String,
    reply_to: Option<i64>,
}
#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
enum DirectTarget {
    Message { conversation_id: String, message_id: String, updated_at: i64 },
    Dashboard { dashboard_id: String, page_id: String, version: u32 },
}

fn changed() -> Error {
    Error::conflict("This shared item changed or is unavailable. Check the original before sharing again.")
}

impl DirectTarget {
    fn check(&self, c: &Ctx, db: &Connection) -> Result<()> {
        let ws = c.workspace()?;
        use chausar_kernel::people::agents::AgentLevel;
        let can_view = |id| c.k.check_agent_access(db, &c.actor, ws, id, AgentLevel::View);
        let ok = match self {
            Self::Message { conversation_id, message_id, updated_at } => {
                can_view(conversation_id)?;
                can_view(message_id)?;
                let check = c.k.ext::<SharedMessage>().ok_or_else(changed)?;
                (check.0)(db, ws, conversation_id, message_id, *updated_at)?
            }
            Self::Dashboard { dashboard_id, page_id, version } => {
                if c.k.agent_scope(&c.actor, Some(ws))?.is_some() {
                    return Err(chausar_kernel::people::nothing_here());
                }
                let check = c.k.ext::<SharedPage>().ok_or_else(changed)?;
                (check.0)(db, ws, dashboard_id, page_id, *version)?
            }
        };
        if ok { Ok(()) } else { Err(changed()) }
    }
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct DirectShare {
    pair: DirectPair,
    client_id: String,
    text: String,
    target: DirectTarget,
}
#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct DirectResolve {
    pair: DirectPair,
    seq: i64,
}
#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
enum DirectItemKind {
    Message,
    Dashboard,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct DirectPageRequest {
    pair: DirectPair,
    before: Option<i64>,
    after: Option<i64>,
}
#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct DirectRead {
    pair: DirectPair,
    through: i64,
}
#[derive(Serialize, JsonSchema)]
struct DirectReceipt {
    seq: i64,
}
#[derive(Serialize, JsonSchema)]
struct DirectQuote {
    seq: i64,
    mine: bool,
    text: String,
}
#[derive(Serialize, JsonSchema)]
struct DirectLine {
    seq: i64,
    mine: bool,
    text: String,
    at: i64,
    reply: Option<DirectQuote>,
    /// No target ID, page title, message text or figures in the thread.
    #[serde(skip_serializing_if = "Option::is_none")]
    shared: Option<DirectItemKind>,
}
#[derive(Serialize, JsonSchema)]
struct DirectPage {
    lines: Vec<DirectLine>,
    more: bool,
}
#[derive(Serialize, JsonSchema)]
struct DirectPeer {
    key: String,
    name: String,
    owner: bool,
    unread: i64,
    latest: i64,
    online: bool,
    typing: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    chat_colour: Option<String>,
}
#[derive(Serialize, JsonSchema)]
struct DirectPeople {
    me: String,
    peers: Vec<DirectPeer>,
    #[serde(skip_serializing_if = "Option::is_none")]
    chat_colour: Option<String>,
}

fn token(id: &str) -> bool {
    (16..=64).contains(&id.len()) && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
}

fn post(c: &Ctx, i: DirectPost, target: Option<DirectTarget>) -> Result<DirectReceipt> {
    let ws = c.workspace()?;
    let body = i.text.trim();
    if !token(&i.client_id) || body.is_empty() || body.chars().count() > 8000 {
        return Err(Error::invalid("Write a direct message of up to 8,000 characters."));
    }
    // People::door and keep_theirs protect cross-workspace links, including
    // pasted ids. Never silently replace text or lose a row on its way back.
    if !chausar_kernel::people::ids_in(body).is_empty() {
        return Err(Error::invalid("Remove internal record links and IDs before sending a direct message."));
    }
    c.write(|tx|{
        let (a,b)=i.pair.check(c,tx)?;
        let me=&i.pair.me;
        let encoded=target.as_ref().map(serde_json::to_string).transpose()?;
        let prior = tx.query_row(
            "SELECT seq,first_key=? AND second_key=? AND body=? AND reply_to IS ? AND target IS ?
             FROM direct_messages WHERE workspace_id=? AND sender=? AND client_id=?",
            params![a,b,body,i.reply_to,encoded,ws,me,i.client_id],
            |row|Ok((row.get(0)?,row.get::<_,bool>(1)?)),
        ).optional()?;
        if let Some((seq,same))=prior {
            if !same { return Err(Error::conflict("This direct message was already sent with a different recipient or text. Check the conversation.")); }
            return Ok(DirectReceipt {seq});
        }
        // A new message cannot reach another grant, a later version or a
        // different page. Replays above return the original receipt only.
        if let Some(item) = &target { item.check(c, tx)?; }
        let seq:i64=tx.query_row(
            "SELECT coalesce(max(seq),0)+1 FROM direct_messages WHERE workspace_id=? AND first_key=? AND second_key=?",
            [ws,a,b], |r|r.get(0))?;
        // Pair sequences are contiguous and cannot refer to another chat.
        if i.reply_to.is_some_and(|n| n<1 || n>=seq) {return Err(unavailable());}
        tx.execute(
            "INSERT INTO direct_messages(workspace_id,first_key,second_key,seq,sender,client_id,body,reply_to,sent_at,target)
             VALUES (?,?,?,?,?,?,?,?,?,?)",
            params![ws,a,b,seq,me,i.client_id,body,i.reply_to,tx.now,encoded])?;
        Ok(DirectReceipt{seq})
    })
}

fn page(c: &Ctx, i: DirectPageRequest) -> Result<DirectPage> {
    let ws = c.workspace()?;
    if i.after.is_some() && i.before.is_some() {
        return Err(unavailable());
    }
    c.read(|db| {
        let (a, b) = i.pair.check(c, db)?;
        let forward = i.after.is_some();
        let direction = if forward { "ASC" } else { "DESC" };
        let mut q = db.prepare_cached(&format!(
            "SELECT d.seq,d.sender=?1,d.body,d.sent_at,r.seq,r.sender=?1,substr(r.body,1,200),json_extract(d.target,'$.kind')
             FROM direct_messages d LEFT JOIN direct_messages r ON r.workspace_id=d.workspace_id
             AND r.first_key=d.first_key AND r.second_key=d.second_key AND r.seq=d.reply_to
             WHERE d.workspace_id=?2 AND d.first_key=?3 AND d.second_key=?4
             AND d.seq>?5 AND d.seq<?6 ORDER BY d.seq {direction} LIMIT 51"
        ))?;
        let mut lines = q
            .query_map(
                params![i.pair.me, ws, a, b, i.after.unwrap_or(0), i.before.unwrap_or(i64::MAX)],
                |row| {
                    let reply = if let Some(seq) = row.get::<_, Option<i64>>(4)? {
                        Some(DirectQuote { seq, mine: row.get(5)?, text: row.get(6)? })
                    } else {
                        None
                    };
                    Ok(DirectLine {
                        seq: row.get(0)?,
                        mine: row.get(1)?,
                        text: row.get(2)?,
                        at: row.get(3)?,
                        reply,
                        shared: match row.get::<_, Option<String>>(7)?.as_deref() {
                            Some("message") => Some(DirectItemKind::Message),
                            Some("dashboard") => Some(DirectItemKind::Dashboard),
                            _ => None,
                        },
                    })
                },
            )?
            .collect::<chausar_kernel::rusqlite::Result<Vec<_>>>()?;
        let more = lines.len() > 50;
        lines.truncate(50);
        if !forward {
            lines.reverse();
        }
        Ok(DirectPage { lines, more })
    })
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct DirectPulse {
    pair: DirectPair,
    tab: String,
    active: bool,
    typing: bool,
}
struct Pulse {
    who: String,
    peer: String,
    tab: String,
    at: i64,
    typing: bool,
}
type Live = Arc<Mutex<Vec<Pulse>>>;

fn people(c: &Ctx, live: &Live) -> Result<DirectPeople> {
    let ws = c.workspace()?;
    c.read(|db|{
        let db=db.unchecked_transaction()?;
        let (me,others)=members(c,&db)?;
        let mut colours=super::chat_colours::chosen(&db,ws)?;
        let chat_colour=colours.remove(&me);
        let now=c.k.now();
        let mut latest=db.prepare_cached("SELECT coalesce(max(seq),0) FROM direct_messages WHERE workspace_id=? AND first_key=? AND second_key=?")?;
        let mut unread=db.prepare_cached("SELECT count(*) FROM direct_messages WHERE workspace_id=? AND first_key=? AND second_key=? AND sender=? AND seen=0")?;
        let mut peers=Vec::new();
        for p in others {
            let (a,b)=order(&me,&p.key);
            peers.push(DirectPeer{
                latest:latest.query_row([ws,a,b],|r|r.get(0))?,
                unread:unread.query_row([ws,a,b,&p.key],|r|r.get(0))?,
                chat_colour:colours.remove(&p.key),
                key:p.key,name:p.name,owner:p.owner,online:false,typing:false,
            });
        }
        let mut pulses=live.lock().unwrap_or_else(|e|e.into_inner());
        pulses.retain(|p| p.at>now-10_000);
        for peer in &mut peers {
            // Show activity only to the other participant of this exact pair.
            for p in pulses.iter().filter(|p|p.who==peer.key && p.peer==me) {
                peer.online=true;
                peer.typing |= p.typing && p.at>now-4_000;
            }
        }
        Ok(DirectPeople{me,peers,chat_colour})
    })
}

pub(super) fn register(s: &mut Setup) {
    let live = Live::default();
    let inbox = live.clone();
    s.ops.add(
        Op::read("direct.people", "See people and unread direct messages").ui_only().for_team(),
        move |c: Ctx, _: Empty| {
            let inbox = inbox.clone();
            async move { people(&c, &inbox) }
        },
    );
    s.ops.add(
        Op::read("direct.page", "Read my direct messages").ui_only().for_team(),
        |c: Ctx, i: DirectPageRequest| async move { page(&c, i) },
    );
    s.ops.add(
        Op::write("direct.send", "Send a direct message to a teammate").ui_only().for_team(),
        |c: Ctx, i: DirectPost| async move { post(&c, i, None) },
    );
    // A separate operation ensures an older engine cannot silently send just the note.
    s.ops.add(
        Op::write("direct.share", "Send a workspace item to a teammate").ui_only().for_team(),
        |c: Ctx, i: DirectShare| async move {
            let p = DirectPost { pair: i.pair, client_id: i.client_id, text: i.text, reply_to: None };
            post(&c, p, Some(i.target))
        },
    );
    s.ops.add(
        Op::read("direct.resolve", "Open an item from a direct message").ui_only().for_team(),
        |c: Ctx, i: DirectResolve| async move {
            let ws = c.workspace()?;
            c.read(|db| {
                let (a, b) = i.pair.check(&c, db)?;
                let raw: String = db.query_row(
                    "SELECT target FROM direct_messages WHERE workspace_id=? AND first_key=? AND second_key=?
                     AND seq=? AND target IS NOT NULL",
                    params![ws,a,b,i.seq], |r| r.get(0),
                ).optional()?.ok_or_else(changed)?;
                let item: DirectTarget = serde_json::from_str(&raw).map_err(|_| changed())?;
                item.check(&c, db)?;
                Ok(item)
            })
        },
    );
    s.ops.add(Op::write("direct.read","Mark my direct messages as read").ui_only().for_team(),
        |c:Ctx,i:DirectRead| async move{
            let ws=c.workspace()?;
            c.write(|tx|{
                let (a,b)=i.pair.check(&c,tx)?;
                // Do not accept a future sequence or mark a concurrently arrived message.
                tx.execute("UPDATE direct_messages SET seen=1
                 WHERE workspace_id=?1 AND first_key=?2 AND second_key=?3 AND sender=?4 AND seen=0 AND seq<=?5
                 AND EXISTS(SELECT 1 FROM direct_messages WHERE workspace_id=?1 AND first_key=?2 AND second_key=?3 AND sender=?4 AND seq=?5)",
                 params![ws,a,b,i.pair.peer,i.through])?;
                Ok(DONE)
            })
        });
    s.ops.add(
        Op::write("direct.pulse", "Show activity to this chat partner").ui_only().for_team(),
        move |c: Ctx, i: DirectPulse| {
            let live = live.clone();
            async move {
                if !token(&i.tab) {
                    return Err(unavailable());
                }
                c.read(|db| i.pair.check(&c, db).map(|_| ()))?;
                let now = c.k.now();
                let mut pulses = live.lock().unwrap_or_else(|e| e.into_inner());
                pulses.retain(|p| p.at > now - 10_000 && !(p.who == i.pair.me && p.tab == i.tab));
                if i.active
                    && pulses.len() < 4096
                    && pulses.iter().filter(|p| p.who == i.pair.me).count() < 20
                {
                    pulses.push(Pulse {
                        who: i.pair.me,
                        peer: i.pair.peer,
                        at: now,
                        tab: i.tab,
                        typing: i.typing,
                    });
                }
                Ok(DONE)
            }
        },
    );
}
