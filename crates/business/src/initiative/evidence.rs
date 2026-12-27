//! Only live facts. Dates in the workspace, reply ages by receipt time. Do
//! not reuse an insight's title, body or suggested action as an instruction.
mod arrival;

use crate::util;
use chausar_kernel::{Autonomy, Effect, Facts, Ms, Result, Tx, policy};
use chrono::{Days, NaiveDate};
use rusqlite::params;
use schemars::JsonSchema;
use serde::Serialize;

const DAY: Ms = 86_400_000;

#[derive(Serialize, JsonSchema)]
#[serde(rename_all = "snake_case", rename = "DailyUpdateKind")]
pub(super) enum Kind {
    Commitment,
    Reply,
    Opportunity,
    LateArrival,
}

#[derive(Serialize, JsonSchema)]
#[serde(rename = "DailyUpdateSource")]
pub(super) struct Source {
    pub(super) kind: Kind,
    pub(super) source_id: String,
    pub(super) title: String,
    pub(super) on_date: Option<String>,
    pub(super) received_at: Option<Ms>,
    #[serde(skip_serializing_if = "Option::is_none")]
    arrival: Option<arrival::ArrivalConflict>,
}

impl Source {
    // Renaming a record, changing agent or simply waiting until the next day
    // is not new evidence. A different deadline or a new message is.
    pub(super) fn fingerprint(&self) -> String {
        if let Some(pair) = &self.arrival {
            return pair.fingerprint.clone();
        }
        util::sha256_hex(format!("{}:{:?}:{:?}", self.source_id, self.on_date, self.received_at).as_bytes())
    }
}

pub(super) enum View {
    Home,
    FollowUps,
}

pub(super) fn fresh(tx: &Tx, ws: &str, today: NaiveDate, agent: &str, view: View) -> Result<Vec<Source>> {
    let day = util::fmt_date(today);
    let soon = util::fmt_date(today + Days::new(1));
    let from = util::fmt_date(today - Days::new(3));
    let mut due = tx.prepare_cached(
        "SELECT id, substr(title,1,160), json_extract(fields,'$.due_on') AS due FROM objects
         WHERE workspace_id=?1 AND type='commitment' AND state='open' AND archived_at IS NULL
           AND coalesce(json_extract(fields,'$.waiting_on'),'us')='us'
           AND due BETWEEN ?2 AND ?3
           AND NOT EXISTS(SELECT 1 FROM insights i WHERE i.workspace_id=?1 AND i.key='commitment:'||objects.id
             AND i.fingerprint=CASE WHEN json_extract(objects.fields,'$.due_on')<?4 THEN 'late' ELSE 'due' END
             AND i.state!='open')
         ORDER BY due, id LIMIT 32",
    )?;
    let mut out = due
        .query_map(params![ws, from, soon, day], |r| {
            Ok(Source {
                kind: Kind::Commitment,
                source_id: r.get(0)?,
                title: r.get(1)?,
                on_date: r.get(2)?,
                received_at: None,
                arrival: None,
            })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    // A reply has to be waiting in the live inbox too. No inferred recipients,
    // message bodies, attachments or third-party words are fetched as context.
    if tx
        .prepare_cached("SELECT 1 FROM sqlite_master WHERE type='table' AND name='inbox_threads'")?
        .exists([])?
    {
        let mut waiting = tx.prepare_cached(
            "SELECT t.id,substr(coalesce(nullif(t.subject,''),p.name),1,160),m.received_at
             FROM inbox_threads t
             JOIN inbox_people p ON p.workspace_id=?1 AND p.id=t.person_id
             JOIN insight_threads a ON a.workspace_id=?1 AND a.thread_id=t.id
             JOIN inbox_messages m ON m.rowid=(
               SELECT rowid FROM inbox_messages WHERE thread_id=t.id AND workspace_id=?1 AND direction='in'
               ORDER BY received_at DESC,rowid DESC LIMIT 1)
             JOIN inbox_identities u ON u.workspace_id=?1 AND u.id=m.identity_id AND u.person_id=p.id
             WHERE t.workspace_id=?1 AND t.state='open' AND t.group_chat=0 AND t.remind_at IS NULL
               AND (t.assigned_agent IS NULL OR t.assigned_agent=?2)
               AND p.opted_out_at IS NULL AND (p.forgotten_at IS NULL OR p.lifted_at IS NOT NULL)
               AND a.last_in BETWEEN ?3 AND ?4 AND (a.last_out IS NULL OR a.last_out<a.last_in)
               AND m.received_at BETWEEN ?3 AND ?4
               AND lower(coalesce(json_extract(m.meta,'$.auto_submitted'),'')) IN ('','no')
               AND lower(coalesce(json_extract(m.meta,'$.precedence'),'')) NOT IN ('bulk','junk','auto_reply','list')
               AND coalesce(json_extract(m.meta,'$.x_autoreply'),'')=''
               AND coalesce(json_extract(m.meta,'$.delivery_failure'),0)=0
               AND coalesce(json_extract(m.meta,'$.report_type'),'')!='delivery-status'
               AND u.address NOT LIKE '%mailer-daemon%' AND u.address NOT LIKE 'postmaster@%'
               AND NOT EXISTS(SELECT 1 FROM inbox_outbox o WHERE o.workspace_id=?1 AND o.thread_id=t.id
                 AND (o.state IN ('uncertain','draft','sending','queued') OR
                      (o.state IN ('sent','read','delivered') AND o.updated_at>=m.received_at)))
               AND NOT EXISTS(SELECT 1 FROM insights i WHERE i.workspace_id=?1 AND i.key='unanswered:'||t.id
                 AND i.fingerprint=CAST(a.last_in AS TEXT) AND i.state!='open')
             ORDER BY m.received_at, t.id LIMIT 32",
        )?;
        for row in waiting.query_map(params![ws, agent, tx.now - 7 * DAY, tx.now - DAY], |r| {
            Ok(Source {
                kind: Kind::Reply,
                source_id: r.get(0)?,
                title: r.get(1)?,
                on_date: None,
                received_at: r.get(2)?,
                arrival: None,
            })
        })? {
            out.push(row?);
        }
    }
    // Only a known customer with an actual expected close date. An old lead
    // without a deadline is not an invitation to contact anyone.
    let mut leads = tx.prepare_cached(
        "SELECT o.id, substr(o.title,1,160), json_extract(o.fields,'$.expected_close') AS due FROM objects o
         JOIN objects c ON c.id=json_extract(o.fields,'$.customer') AND c.workspace_id=?1
         WHERE o.workspace_id=?1 AND o.type='opportunity' AND o.state IN ('open','proposal')
           AND o.archived_at IS NULL AND c.archived_at IS NULL AND c.type IN ('customer','person','company')
           AND due BETWEEN ?2 AND ?3
           AND NOT EXISTS(SELECT 1 FROM insights i WHERE i.workspace_id=?1 AND i.key='stalled:'||o.id
             AND i.fingerprint=CAST(o.version AS TEXT) AND i.state!='open')
         ORDER BY due, o.id LIMIT 32",
    )?;
    for row in leads.query_map(params![ws, day, soon], |r| {
        Ok(Source {
            kind: Kind::Opportunity,
            source_id: r.get(0)?,
            title: r.get(1)?,
            on_date: r.get(2)?,
            received_at: None,
            arrival: None,
        })
    })? {
        out.push(row?);
    }
    // Only generated identifiers ever reach a draft. Treat even imported
    // workspaces as untrusted, including malformed dates and references.
    out.retain(|s| {
        let prefix = match s.kind {
            Kind::Commitment => "comm_",
            Kind::Reply => "thr_",
            Kind::Opportunity => "oppo_",
            Kind::LateArrival => "cnv_",
        };
        valid_id(&s.source_id, prefix) && s.on_date.as_ref().is_none_or(|d| util::parse_date(d).is_ok())
    });
    let tools: String = tx.query_row(
        "SELECT coalesce(json_extract(profile,'$.tools'),'[]') FROM agents WHERE workspace_id=? AND id=?",
        [ws, agent],
        |r| r.get(0),
    )?;
    let tools: Vec<String> = serde_json::from_str(&tools)?;
    let place = util::place(tx, ws)?;
    let can_read = |tool: &str, id: &str| -> Result<bool> {
        if !tools.is_empty()
            && !tools.iter().any(|rule| rule.strip_suffix('*').map_or(rule == tool, |p| tool.starts_with(p)))
        {
            return Ok(false);
        }
        // A read never consumes an allowance. Don't offer a request for an
        // agent that would have to ask for access. Actual reads go through
        // normal tool dispatch and policy after an owner sends their draft.
        let facts = Facts { object_id: Some(id.to_owned()), ..Default::default() };
        let q = policy::Question {
            workspace_id: ws,
            agent_id: Some(agent),
            workflow_id: None,
            authors: &[],
            tool,
            usual: Effect::Read,
            effect: Effect::Read,
            facts: &facts,
            autonomy: Autonomy::Suggest,
            timezone: place.tz.name(),
        };
        Ok(policy::decide(tx, &q)?.rule == policy::Rule::Allow)
    };
    // Travel conflicts belong to the owner's review dialog. A follow-up
    // request must neither search those chats nor expose their references.
    let mut allowed = match view {
        View::Home => arrival::find(tx, ws, agent, &place, can_read)?,
        View::FollowUps => Vec::new(),
    };
    for item in out {
        let tool = if matches!(item.kind, Kind::Reply) { "inbox.thread" } else { "objects.get" };
        if can_read(tool, &item.source_id)? {
            allowed.push(item);
        }
    }
    Ok(allowed)
}

fn valid_id(id: &str, prefix: &str) -> bool {
    id.starts_with(prefix)
        && id.len() > prefix.len()
        && id.len() <= 64
        && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
}
