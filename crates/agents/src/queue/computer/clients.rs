//! A paired client can originate a chat and answer a one-file request. Neither
//! proves that the agent ran on the client. The server connection and the work
//! have independent lifetimes. A read here must never refresh either one.
use crate::run::{RunState, live::Live};
use chausar_kernel::{Code, Ctx, DAY, Error, MINUTE, Ms, Op, Result, Setup};
use chausar_server::{MODEL_CHAT_PREFIX, devices::Sessions, teammates};
use rusqlite::{Connection, params};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

const PAGE: usize = 12;
const RECENT: usize = 5;
const LOOKBACK: Ms = 30 * DAY;

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct ClientActivityQuery {
    before: Option<String>,
    history: Option<ClientHistoryCursor>,
}

#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct ClientHistoryCursor {
    device_id: String,
    at: Ms,
    key: String,
}

#[derive(Serialize, JsonSchema)]
struct ClientActivityReport {
    clients: Vec<LinkedClient>,
    before: Option<String>,
    checked_at: Ms,
}

#[derive(Serialize, JsonSchema)]
struct LinkedClient {
    device_id: String,
    invitation: Option<String>,
    connected: bool,
    disconnected_at: Option<Ms>,
    last_seen_at: Option<Ms>,
    current: Vec<ClientOpenWork>,
    older: Option<ClientHistoryCursor>,
    work: Vec<ClientWork>,
    more: bool,
}

#[derive(Serialize, JsonSchema)]
struct ClientOpenWork {
    work: ClientWork,
    requests: usize,
}

#[derive(Clone, Serialize, JsonSchema)]
struct ClientWork {
    agent_id: String,
    state: ClientWorkState,
    file: Option<ClientFileState>,
    updated_at: Ms,
}

#[derive(Clone, Copy, PartialEq, Eq, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
enum ClientWorkState {
    Queued,
    Active,
    Waiting,
    Stale,
    Ended,
    Stopped,
    Failed,
    OverBudget,
}

#[derive(Clone, Copy, PartialEq, Eq, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
enum ClientFileState {
    Requested,
    Submitted,
    Declined,
    Expired,
    Closed,
}

fn identifier(value: &str, prefix: &str) -> bool {
    value.strip_prefix(prefix).is_some_and(|s| s.len() == 32 && s.bytes().all(|b| b.is_ascii_hexdigit()))
}

// A device can suggest any name or platform at redemption. Only use a label
// from the issuing invitation, still current and safe to display beside its ID.
fn label(name: &str) -> bool {
    !name.trim().is_empty()
        && name.chars().count() <= 40
        && name.chars().all(|c| c.is_alphanumeric() || matches!(c, ' ' | '-' | '_' | '\u{0900}'..='\u{097f}'))
}

fn clients(
    db: &Connection,
    sessions: &Sessions,
    ws: &str,
    before: Option<&str>,
    now: Ms,
) -> Result<Vec<LinkedClient>> {
    let mut q = db.prepare(
        "SELECT d.id, (SELECT p.name FROM pairings p WHERE p.device_id=d.id
           AND p.used_at IS NOT NULL AND p.name=d.name AND p.role=d.role LIMIT 1),d.last_seen_at
         FROM devices d WHERE d.revoked_at IS NULL AND (?1 IS NULL OR d.id<?1) ORDER BY d.id DESC",
    )?;
    let mut rows = q.query([before])?;
    let mut clients = vec![];
    while let Some(row) = rows.next()? {
        let id: String = row.get(0)?;
        if !identifier(&id, "dev_") || !teammates::theirs(db, &id)?.is_some_and(|scope| scope.contains(ws)) {
            continue;
        }
        let (connections, closed) = sessions.presence(&id);
        clients.push(LinkedClient {
            connected: connections > 0,
            disconnected_at: closed.filter(|t| (1..=now).contains(t)),
            last_seen_at: row.get::<_, Option<Ms>>(2)?.filter(|t| (1..=now).contains(t)),
            current: vec![],
            older: None,
            device_id: id,
            invitation: row.get::<_, Option<String>>(1)?.filter(|name| label(name)),
            work: vec![],
            more: false,
        });
        if clients.len() > PAGE {
            break;
        }
    }
    Ok(clients)
}

// Require the first message, the original actor and this engine's creation
// events to agree. Imported runs, later steering, branches and private client
// chats cannot establish a link. Rank separately so one busy client cannot
// crowd out the others. No prompt, file name, answer text or tool input.
const WORK: &str = "
WITH origins AS (
 SELECT r.id,r.agent_id,r.state,r.updated_at,r.conversation_id,r.turn,
   r.state IN ('working','checking','waiting','queued','blocked') AS pending,
   CASE WHEN m.sender='person' THEN m.device_id ELSE o.devices->>0 END AS device
 FROM runs r JOIN conversations c ON c.id=r.conversation_id AND c.workspace_id=?1
 JOIN agents a ON a.id=r.agent_id AND a.workspace_id=?1 AND a.hidden=0
 JOIN run_inputs i ON i.id=(SELECT min(id) FROM run_inputs WHERE run_id=r.id AND kind='message')
 JOIN messages m ON m.id=i.ref AND m.workspace_id=?1 AND m.conversation_id=c.id
 LEFT JOIN channel_owner_origins o ON o.message_id=m.id
 WHERE r.workspace_id=?1 AND r.updated_at>=?5 AND r.kind='chat' AND r.parent_run_id IS NULL AND r.task_id IS NULL
   AND c.kind='direct' AND c.parent_id IS NULL AND c.channel_id IS NULL AND c.origin NOT GLOB ?2
   AND m.state='complete' AND m.edited_at IS NULL AND m.created_at=r.created_at
   AND ((m.sender='person' AND r.actor->>'$.kind'='person' AND r.actor->>'$.role'='member'
         AND r.actor->>'$.device_id'=m.device_id)
     OR (m.sender='owner' AND r.actor->>'$.kind'='owner' AND json_array_length(o.devices)=1))
   AND EXISTS (SELECT 1 FROM events e WHERE e.entity_id=m.id AND e.workspace_id=?1
     AND e.topic='messages' AND e.kind='created' AND e.data->>'$.conversation_id'=c.id
     AND e.actor=CASE WHEN m.sender='person' THEN 'person:'||m.device_id ELSE 'owner' END)
   AND EXISTS (SELECT 1 FROM events e WHERE e.entity_id=r.id AND e.workspace_id=?1
     AND e.topic='runs' AND e.kind='created' AND e.data->>'$.conversation_id'=c.id
     AND e.data->>'$.agent_id'=a.id
     AND e.actor=CASE WHEN m.sender='person' THEN 'person:'||m.device_id ELSE 'owner' END)
), ranked AS (
 SELECT *,row_number() OVER (PARTITION BY device,pending,(device=?6 AND updated_at=?7)
   ORDER BY updated_at DESC,id DESC) AS position
 FROM origins WHERE device IN (SELECT value FROM json_each(?3))
   AND (pending OR device IS NOT ?6 OR updated_at<=?7)
), page AS (
 SELECT * FROM ranked WHERE pending OR position<=?4 OR (device=?6 AND updated_at=?7)
), files AS (
 SELECT w.run_id,w.state,w.until,w.updated_at,w.key,
   row_number() OVER (PARTITION BY w.run_id ORDER BY w.state='open' DESC,w.updated_at DESC,w.id DESC) AS n
 FROM run_waits w JOIN page r ON w.run_id=r.id
 WHERE w.workspace_id=?1 AND w.kind='owner' AND w.key GLOB 'question:lfr_*'
 AND EXISTS (SELECT 1 FROM events e WHERE e.entity_id=substr(w.key,10) AND e.workspace_id=?1
   AND e.topic='messages' AND e.kind='question' AND e.data->>'$.run_id'=r.id
   AND e.data->>'$.agent_id'=r.agent_id AND e.data->>'$.conversation_id'=r.conversation_id)
)
SELECT r.device,r.conversation_id,r.agent_id,r.state,r.updated_at,
 w.state AS file_state,w.until,w.updated_at AS file_at,
 (SELECT kind FROM run_inputs WHERE run_id=r.id AND ref=w.key AND kind IN ('local_file','news','status') LIMIT 1),
 r.id,r.turn
FROM page r LEFT JOIN files w ON w.run_id=r.id AND w.n=1
ORDER BY r.device,r.pending DESC,r.updated_at DESC,r.id DESC";

// A cursor identifies the first unseen closed request, including ties on the
// server clock. Neither a run ID nor a global sequence number leaves this read.
fn key(ws: &str, device: &str, id: &str, at: Ms) -> String {
    hex::encode(Sha256::digest(format!("{ws}/{device}/{id}/{at}")))
}

fn work(row: &rusqlite::Row<'_>, run: RunState, live: &Live, now: Ms) -> Result<ClientWork> {
    let mut updated_at = row.get::<_, Ms>(4)?.max(row.get::<_, Option<Ms>>(7)?.unwrap_or_default());
    let state = match run {
        RunState::Done => ClientWorkState::Ended,
        RunState::Stopped => ClientWorkState::Stopped,
        RunState::Failed => ClientWorkState::Failed,
        RunState::OverBudget => ClientWorkState::OverBudget,
        RunState::Waiting | RunState::Blocked => ClientWorkState::Waiting,
        RunState::Queued => ClientWorkState::Queued,
        RunState::Working | RunState::Checking => {
            let id: String = row.get(9)?;
            // A stream can advance while this snapshot is being read.
            if let Some(at) = live.heard_at(&id, row.get(10)?).filter(|t| *t <= now) {
                updated_at = updated_at.max(at);
            }
            if live.is_driving(&id) && (0..10 * MINUTE).contains(&now.saturating_sub(updated_at)) {
                ClientWorkState::Active
            } else {
                ClientWorkState::Stale
            }
        }
    };
    let until: Option<Ms> = row.get(6)?;
    let decision: Option<String> = row.get(8)?;
    let file = match (row.get::<_, Option<String>>(5)?.as_deref(), decision.as_deref()) {
        (None, _) => None,
        (Some("met"), Some("local_file")) => Some(ClientFileState::Submitted),
        (Some("met"), Some("news")) => Some(ClientFileState::Declined),
        (Some("dropped"), Some("status")) => Some(ClientFileState::Expired),
        (Some("open"), _) if until.is_some_and(|t| t <= now) => Some(ClientFileState::Expired),
        (Some("open"), _) if run.is_open() && until.is_some() => Some(ClientFileState::Requested),
        _ => Some(ClientFileState::Closed),
    };
    Ok(ClientWork { agent_id: row.get(2)?, state, file, updated_at })
}

impl LinkedClient {
    fn include_open(&mut self, item: &ClientWork) {
        if let Some(group) = self.current.iter_mut().find(|g| {
            g.work.agent_id == item.agent_id && g.work.state == item.state && g.work.file == item.file
        }) {
            group.requests += 1;
            group.work.updated_at = group.work.updated_at.max(item.updated_at);
        } else {
            self.current.push(ClientOpenWork { work: item.clone(), requests: 1 });
        }
    }
}

fn activity(c: &Ctx, db: &Connection, query: ClientActivityQuery) -> Result<ClientActivityReport> {
    let ws = c.workspace()?;
    chausar_kernel::base::workspace(db, ws)?;
    let now = c.k.now();
    let sessions = c.k.ext::<Sessions>().ok_or_else(|| Error::internal("missing device sessions"))?;
    let live = c.k.ext::<Live>().ok_or_else(|| Error::internal("missing run sessions"))?;
    let mut clients = clients(db, &sessions, ws, query.before.as_deref(), now)?;
    let more = clients.len() > PAGE;
    clients.truncate(PAGE);
    let before = clients.last().filter(|_| more).map(|d| d.device_id.clone());
    if !clients.is_empty() {
        let devices = serde_json::to_string(&clients.iter().map(|d| &d.device_id).collect::<Vec<_>>())?;
        let history = query.history.as_ref();
        let mut q = db.prepare(WORK)?;
        let mut rows = q.query(params![
            ws,
            format!("{MODEL_CHAT_PREFIX}*"),
            devices,
            RECENT as i64 + 1,
            now.saturating_sub(LOOKBACK),
            history.map(|h| &h.device_id),
            history.map(|h| h.at),
        ])?;
        let mut reached = false;
        while let Some(row) = rows.next()? {
            let device: String = row.get(0)?;
            let Some(client) = clients.iter_mut().find(|d| d.device_id == device) else { continue };
            if client.older.is_some() {
                continue;
            }
            let run: RunState = chausar_kernel::enum_col(row, "state")?;
            let cursor = history.filter(|h| h.device_id == device);
            let at: Ms = row.get(4)?;
            if !run.is_open()
                && let Some(h) = cursor
                && !reached
            {
                let id: String = row.get(9)?;
                if at == h.at && key(ws, &device, &id, at) != h.key {
                    continue;
                }
                reached = true;
            }
            let chat: String = row.get(1)?;
            let item = work(row, run, &live, now)?;
            if !identifier(&item.agent_id, "agt_") || !c.k.reader_can_see(db, &c.actor, &chat)? {
                continue;
            }
            if run.is_open() {
                client.include_open(&item);
                if cursor.is_some() {
                    continue;
                }
            }
            if client.work.len() < RECENT {
                client.work.push(item);
            } else {
                client.more = true;
                if !run.is_open() {
                    let id: String = row.get(9)?;
                    client.older =
                        Some(ClientHistoryCursor { key: key(ws, &device, &id, at), device_id: device, at });
                }
            }
        }
    }
    for client in &mut clients {
        client.current.sort_by_key(|group| {
            (group.work.state != ClientWorkState::Active, std::cmp::Reverse(group.work.updated_at))
        });
    }
    Ok(ClientActivityReport { clients, before, checked_at: now })
}

pub(super) fn register(s: &mut Setup) {
    s.ops.add(
        Op::read("computer.client_activity", "Review work from linked devices").ui_only().owner_only(),
        |c: Ctx, i: ClientActivityQuery| async move {
            if !c.is_host_owner() || c.approval().is_some() {
                return Err(Error::new(
                    Code::Denied,
                    "Only the owner on this computer can review linked device activity.",
                ));
            }
            c.read(|db| {
                let snapshot = db.unchecked_transaction()?;
                activity(&c, &snapshot, i)
            })
        },
    );
}
