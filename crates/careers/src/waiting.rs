//! Messages that wait for their time, or could not go out: what a person sees of them, trying one
//! again, and letting one go.

use crate::db::all;
use crate::machines::*;
use crate::notices::plan;
use chausar_kernel::rusqlite::params;
use chausar_kernel::{ById, Ctx, Ms, Op, Setup, enum_col};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// A message that waits, or could not go out.
#[derive(Debug, Serialize, JsonSchema)]
pub struct Notice {
    pub id: String,
    pub candidate_id: String,
    pub candidate: String,
    /// What it is about, such as `shortlist_ready`.
    pub kind: String,
    pub state: NoticeState,
    /// When it may go, if nothing changes.
    pub send_at: Ms,
    /// The template that announced it, or was held back.
    pub template: Option<String>,
    pub problem: Option<String>,
    pub created_at: Ms,
}
#[derive(Debug, Deserialize, JsonSchema)]
pub struct OfOne {
    /// Only this candidate's.
    pub candidate_id: Option<String>,
}
pub fn register(s: &mut Setup) {
    s.ops.add(
        Op::read("careers.notices", "List messages that wait for their time")
            .describe("Messages to candidates held for the morning, announced and waiting for an answer, or held back by WhatsApp."),
        |c: Ctx, i: OfOne| async move {
            let (ws, pin) = (c.workspace()?.to_string(), crate::access::scope(&c)?);
            if let Some(id) = &i.candidate_id {
                crate::access::check(&c, id, "careers.notices")?;
            }
            let rows = c.read(|db| {
                all(
                    db,
                    "SELECT n.*, c.name AS candidate FROM careers_notices n JOIN careers_candidates c ON c.id=n.candidate_id WHERE n.workspace_id=?1 AND n.state IN ('waiting','announced','asked','held') AND (?2 IS NULL OR n.candidate_id=?2) ORDER BY n.state='held' DESC, n.send_at LIMIT 300",
                    params![ws, i.candidate_id],
                    |r| {
                        Ok(Notice {
                            id: r.get("id")?,
                            candidate_id: r.get("candidate_id")?,
                            candidate: r.get("candidate")?,
                            kind: r.get("kind")?,
                            state: enum_col(r, "state")?,
                            send_at: r.get("send_at")?,
                            template: r.get("template")?,
                            problem: r.get("problem")?,
                            created_at: r.get("created_at")?,
                        })
                    },
                )
            })?;
            Ok(rows.into_iter().filter(|n| pin.allows(Some(&n.candidate_id))).collect::<Vec<_>>())
        },
    );
    s.ops.add(
        Op::write("careers.notice_retry", "Try a held message again")
            .describe("Once, at the next moment they may be written to.")
            .ui_only()
            .for_team(),
        |c: Ctx, i: ById| async move {
            let ws = c.workspace()?.to_string();
            c.write(|tx| {
                tx.advance::<NoticeMachine>(&i.id, NoticeEvent::TryAgain, Some("a person asked for it"))?;
                let who: String =
                    tx.query_row("SELECT candidate_id FROM careers_notices WHERE id=?", [&i.id], |r| {
                        r.get(0)
                    })?;
                tx.execute(
                    "UPDATE careers_notices SET send_at=?, proactive=1 WHERE id=?",
                    params![tx.now, i.id],
                )?;
                plan(tx, &ws, &who)?;
                Ok(chausar_kernel::DONE)
            })
        },
    );
    s.ops.add(
        Op::write("careers.notice_drop", "Let a waiting message go").ui_only().for_team(),
        |c: Ctx, i: ById| async move {
            c.write(|tx| {
                tx.advance::<NoticeMachine>(&i.id, NoticeEvent::Drop, Some("a person let it go"))?;
                Ok(chausar_kernel::DONE)
            })
        },
    );
}
