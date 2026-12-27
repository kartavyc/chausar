//! What would start in a workspace that arrived asleep: sequences under way, and messages someone
//! agreed to send. An agreement made on another engine no longer counts unless the owner keeps it;
//! the sequence then waits for a new yes.

use crate::sequence::{SequenceEvent, SequenceMachine, StepEvent, StepMachine, plan};
use chausar_kernel::hold::{Keep, Otherwise, Waking, WakingKind};
use chausar_kernel::rusqlite::{self, Connection};
use chausar_kernel::{Result, Tx};

pub fn waking(c: &Connection, ws: &str) -> Result<Vec<Waking>> {
    let mut out = vec![];
    let mut q = c.prepare(
        "SELECT s.id, coalesce(s.name, 'To ' || s.address), s.channel, s.next_at,
                (SELECT count(*) FROM outreach_steps t WHERE t.sequence_id=s.id AND t.state='approved')
         FROM outreach_sequences s
         WHERE s.workspace_id=? AND s.state IN ('needs_approval','active','attention','finished') ORDER BY s.next_at",
    )?;
    for r in q.query_map([ws], |r| {
        Ok((
            r.get::<_, String>(0)?,
            r.get::<_, String>(1)?,
            r.get::<_, String>(2)?,
            r.get::<_, Option<i64>>(3)?,
            r.get::<_, i64>(4)?,
        ))
    })? {
        let (id, name, channel, next_at, approved) = r?;
        if approved > 0 {
            out.push(Waking {
                id: format!("outreach:approved:{id}"),
                kind: WakingKind::Sequence,
                title: format!("{name}: {approved} agreed messages by {channel}"),
                detail:
                    "Someone agreed on the other engine that these may be sent. They are sent at their time."
                        .into(),
                next_at,
                otherwise: Otherwise::Void,
            });
        } else {
            out.push(Waking {
                id: format!("outreach:sequence:{id}"),
                kind: WakingKind::Sequence,
                title: format!("{name}, by {channel}"),
                detail: "A sequence under way. Nothing is sent without a yes.".into(),
                next_at: None,
                otherwise: Otherwise::AsShown,
            });
        }
    }
    let rules: i64 =
        c.query_row("SELECT count(*) FROM outreach_rules WHERE workspace_id=? AND enabled=1", [ws], |r| {
            r.get(0)
        })?;
    if rules > 0 {
        out.push(Waking {
            id: "outreach:rules:all".into(),
            kind: WakingKind::Rule,
            title: if rules == 1 { "1 outreach rule".into() } else { format!("{rules} outreach rules") },
            detail: "Rules for who may be written to and how often.".into(),
            next_at: None,
            otherwise: Otherwise::AsShown,
        });
    }
    Ok(out)
}

pub fn wake(tx: &Tx, ws: &str, keep: &Keep) -> Result<()> {
    let why = "It arrived from another engine; it needs a new yes here.";
    let agreed: Vec<(String, String)> = {
        let mut q = tx.prepare(
            "SELECT t.sequence_id, t.id FROM outreach_steps t JOIN outreach_sequences s ON s.id=t.sequence_id
             WHERE s.workspace_id=? AND t.state='approved'",
        )?;
        q.query_map([ws], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<rusqlite::Result<_>>()?
    };
    let mut voided: Vec<&str> = vec![];
    for (seq, step) in agreed.iter().filter(|(seq, _)| !keep.keeps(&format!("outreach:approved:{seq}"))) {
        tx.advance::<StepMachine>(step, StepEvent::Void, Some(why))?;
        tx.execute(
            "UPDATE outreach_steps SET approved_fingerprint=NULL, approved_by=NULL, approved_via=NULL, approved_as=NULL, approved_at=NULL, approved_until=NULL WHERE id=?",
            [step],
        )?;
        if !voided.contains(&seq.as_str()) {
            voided.push(seq);
        }
    }
    for seq in voided {
        let state: String =
            tx.query_row("SELECT state FROM outreach_sequences WHERE id=?", [seq], |r| r.get(0))?;
        if state == "active" {
            tx.advance::<SequenceMachine>(seq, SequenceEvent::NeedApproval, Some(why))?;
        }
    }
    // A file brings no queued work: line up the next message of what is still agreed. One that
    // cannot be read is left for a person, and does not keep the workspace asleep.
    let live: Vec<String> = {
        let mut q =
            tx.prepare("SELECT id FROM outreach_sequences WHERE workspace_id=? AND state='active'")?;
        q.query_map([ws], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?
    };
    for id in live {
        if let Err(e) = plan::replan(tx, &id, None) {
            tracing::warn!(sequence = %id, error = ?e, "a sequence could not be lined up after waking");
        }
    }
    Ok(())
}
