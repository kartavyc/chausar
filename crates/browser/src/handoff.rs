//! The chat only receives the identity and phase of a browser request.
use crate::hub::Hub;
use crate::model::TabState;
use chausar_kernel::kernel::BrowserChatOrigin;
use chausar_kernel::{Actor, Code, Ctx, Error, NewEvent, Op, Result, Setup, Tx, new_id};
use rusqlite::{Connection, params};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::json;

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct HandoffExpected {
    pub conversation_id: String,
    pub request: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct HandoffTabIn {
    pub tab: String,
    /// Require this exact current request in the originating chat.
    pub handoff: Option<HandoffExpected>,
}

#[derive(Deserialize, JsonSchema)]
struct ChatHandoffsIn {
    conversation_id: String,
}

#[derive(Serialize, JsonSchema)]
struct ChatHandoff {
    tab: String,
    request: String,
    state: TabState,
    live: bool,
    clear_checkout: bool,
}

/// Record the binding alongside the Ask transition. An already-held tab cannot
/// be claimed by another run, even when two runs use the same agent.
pub(crate) fn bind(k: &chausar_kernel::Kernel, tx: &Tx, ws: &str, tab: &str, actor: &Actor) -> Result<()> {
    let Actor::Agent { agent_id, run_id } = actor else { return Ok(()) };
    let Some(chat) = k.ext::<BrowserChatOrigin>() else { return Ok(()) };
    let Some(conversation) = (chat.0)(tx, ws, run_id, agent_id)? else { return Ok(()) };
    let transition: i64 = tx.query_row(
        "SELECT id FROM transitions WHERE entity_id=? AND workspace_id=? AND machine='browser_tab'
         ORDER BY id DESC LIMIT 1",
        params![tab, ws],
        |row| row.get(0),
    )?;
    tx.emit(NewEvent::new(
        ws,
        "browser_tabs",
        "chat_handoff",
        tab,
        json!({
            "transition": transition,
            "request": new_id("handoff"),
            "conversation": conversation,
            "run": run_id,
            "agent": agent_id,
        }),
    ))?;
    Ok(())
}

// A pending Ask can be followed only by Take. Earlier Asks, even one on the
// same tab and in the same millisecond, cannot authorize a later hold.
const CURRENT: &str = "
    SELECT t.id, json_extract(e.data, '$.request'), t.state, coalesce(t.reason=?4, 0),
           t.profile_id, json_extract(e.data, '$.run'), json_extract(e.data, '$.agent')
    FROM browser_tabs t
    JOIN transitions latest ON latest.id=(
        SELECT max(id) FROM transitions WHERE machine='browser_tab'
          AND entity_id=t.id AND workspace_id=t.workspace_id
    )
    JOIN events e ON e.entity_id=t.id AND e.workspace_id=t.workspace_id
      AND e.topic='browser_tabs' AND e.kind='chat_handoff'
      AND json_extract(e.data, '$.transition')=CASE
        WHEN latest.event='ask' AND t.state='asked' THEN latest.id
        WHEN latest.event='take' AND latest.from_state='asked' AND t.state='person' THEN (
            SELECT max(id) FROM transitions WHERE machine='browser_tab'
              AND entity_id=t.id AND workspace_id=t.workspace_id AND id<latest.id
        )
      END
    WHERE t.workspace_id=?1 AND t.state IN ('asked','person')
      AND json_extract(e.data, '$.conversation')=?2 AND (?3 IS NULL OR t.id=?3)
      AND (t.agent_id IS NULL OR t.agent_id=json_extract(e.data, '$.agent')
           OR EXISTS(SELECT 1 FROM browser_tab_shares s
             WHERE s.workspace_id=t.workspace_id AND s.tab_id=t.id
               AND s.conversation_id=?2 AND s.agent_id=json_extract(e.data, '$.agent')))
    ORDER BY e.seq";

fn current(
    db: &Connection,
    origin: &BrowserChatOrigin,
    ws: &str,
    chat: &str,
    tab: Option<&str>,
) -> Result<Vec<ChatHandoff>> {
    let mut query = db.prepare_cached(CURRENT)?;
    let mut rows = query.query(params![ws, chat, tab, crate::checkout::REASON])?;
    let mut pending = vec![];
    while let Some(row) = rows.next()? {
        let run: String = row.get(5)?;
        let agent: String = row.get(6)?;
        if (origin.0)(db, ws, &run, &agent)?.as_deref() != Some(chat) {
            continue;
        }
        let profile: String = row.get(4)?;
        let actor = Actor::Agent { agent_id: agent, run_id: run };
        if !crate::profiles::may_use_in(db, ws, &actor, &profile)? {
            continue;
        }
        pending.push(ChatHandoff {
            tab: row.get(0)?,
            request: row.get(1)?,
            state: chausar_kernel::enum_col(row, "state")?,
            live: false,
            clear_checkout: row.get(3)?,
        });
    }
    Ok(pending)
}

pub(crate) fn stopped() -> Error {
    Error::new(Code::NotAllowedNow, "The private browser session ended.")
        .data(json!({"private_session_ended":true}))
        .recovery("Close this tab and start again. Check for a completed payment before trying again.")
}

pub(crate) fn changed() -> Error {
    Error::new(Code::Conflict, "This browser request is no longer current.")
}

pub(crate) fn require_in(
    c: &Ctx,
    db: &Connection,
    tab: &str,
    expected: Option<&HandoffExpected>,
    state: TabState,
) -> Result<()> {
    if let Some(expected) = expected {
        let origin = c.k.ext::<BrowserChatOrigin>().ok_or_else(changed)?;
        let pending = current(db, &origin, c.workspace()?, &expected.conversation_id, Some(tab))?;
        if !pending.iter().any(|x| x.request == expected.request && x.state == state) {
            return Err(changed());
        }
    }
    Ok(())
}

pub(crate) fn require(c: &Ctx, tab: &str, expected: Option<&HandoffExpected>, state: TabState) -> Result<()> {
    if expected.is_some() {
        c.read(|db| require_in(c, db, tab, expected, state))?;
    }
    Ok(())
}

pub(crate) fn register(s: &mut Setup) {
    s.ops.add(
        Op::read("browser.chat_handoffs", "Browser requests in this chat").ui_only().owner_only(),
        |c: Ctx, i: ChatHandoffsIn| async move {
            let ws = c.workspace()?;
            let Some(origin) = c.k.ext::<BrowserChatOrigin>() else { return Ok(vec![]) };
            let mut pending = c.read(|db| current(db, &origin, ws, &i.conversation_id, None))?;
            let hub = Hub::of(&c.k)?;
            for request in &mut pending {
                request.live = hub.live(&request.tab).is_some();
            }
            Ok(pending)
        },
    );
}
