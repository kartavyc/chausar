//! Whether a piece of work is still wanted. A to-do or a message names something that should
//! happen; once it has happened by another road, the to-do closes itself and the message stays
//! unsent. One rule for both, so a candidate is never asked for what they already gave.

use crate::db::{all, opt};
use crate::flags::{Todo, todo_row};
use crate::machines::*;
use chausar_kernel::rusqlite::{Connection, params};
use chausar_kernel::{Result, Tx};

/// The key identifies the record and, for application notices, the version that was reviewed.
pub fn wanted(c: &Connection, who: &str, kind: &str, key: &str, since: i64) -> Result<bool> {
    let about = about(key);
    let stage = || crate::stages::stage(c, who);
    let state = |table: &str| -> Result<Option<String>> {
        opt(c, &format!("SELECT state FROM {table} WHERE id=?"), [about], |r| r.get(0))
    };
    let any = |sql: &str| -> Result<bool> { Ok(opt(c, sql, params![about, since], |_| Ok(()))?.is_some()) };
    Ok(match kind {
        "invite" | "opt_in_reminder" => stage()? == Stage::Picked,
        "profile" => {
            let done: Option<i64> =
                c.query_row("SELECT profile_confirmed_at FROM careers_candidates WHERE id=?", [who], |r| {
                    r.get(0)
                })?;
            done.is_none()
        }
        "shortlist" => {
            !any("SELECT 1 FROM careers_opportunities WHERE candidate_id=? AND shown_at>=? LIMIT 1")?
        }
        "shortlist_ready" => opt(
            c,
            "SELECT 1 FROM careers_opportunities WHERE candidate_id=? AND state='shown' LIMIT 1",
            [who],
            |_| Ok(()),
        )?
        .is_some(),
        "question" => opt(
            c,
            "SELECT 1 FROM careers_questions WHERE candidate_id=? AND state='open' LIMIT 1",
            [who],
            |_| Ok(()),
        )?
        .is_some(),
        "prepare" => {
            let Some(role) = opt(
                c,
                "SELECT role_id FROM careers_opportunities
                WHERE id=? AND candidate_id=? AND state='accepted'",
                [about, who],
                |r| r.get::<_, Option<String>>(0),
            )?
            else {
                return Ok(false);
            };
            if let Some(id) = role {
                let role = crate::roles::get(c, &id)?;
                if role.state != RoleState::Open
                    || crate::filter::Judge::load(c, who)?.mismatch(&role).is_some()
                {
                    return Ok(false);
                }
            }
            !any("SELECT 1 FROM careers_applications WHERE opportunity_id=? AND created_at>=?")?
        }
        "apply_yourself" => handoff(c, who, key)?.is_some(),
        "application_ready" => {
            let Some(a) = crate::applications::find(c, about)? else { return Ok(false) };
            a.candidate_id == who
                && a.state == ApplicationState::Ready
                && key.split(':').nth(2) == a.fingerprint.get(..12)
                && crate::applications::member_documents(c, &a)?.is_some()
        }
        "submit" => {
            let ws: String =
                c.query_row("SELECT workspace_id FROM careers_candidates WHERE id=?", [who], |r| r.get(0))?;
            submission(c, &ws, who, key)?.is_some_and(|a| a.state == ApplicationState::Approved)
        }
        "interview_confirm" => state("careers_interviews")?.as_deref() == Some("scheduled"),
        "second_contact" => state("careers_opportunities")?.as_deref() == Some("resting"),
        k => match k.strip_prefix("nudge_") {
            Some(at) => stage()?.as_str() == at,
            None => true,
        },
    })
}
/// Keep the original task through dispatch and recovery. Only the exact approved
/// version can be offered to send, and a changed vacancy must not hide a lost receipt.
pub(super) fn submission(
    db: &Connection,
    ws: &str,
    who: &str,
    key: &str,
) -> Result<Option<crate::applications::Application>> {
    let Some((id, version)) = key.strip_prefix("submit:").and_then(|k| k.split_once(':')) else {
        return Ok(None);
    };
    let Some(a) = crate::applications::find_in(db, ws, id)? else { return Ok(None) };
    if a.candidate_id != who
        || a.fingerprint != version
        || a.approved.as_deref() != Some(version)
        || !matches!(a.route.as_str(), "bridge" | "direct")
    {
        return Ok(None);
    }
    Ok(match a.state {
        // A negative manual settlement returns to Approved with the old receipt.
        // The owner can revisit it, but the old task must not urge a repeat.
        ApplicationState::Approved if a.vacancy_problem.is_none() && a.receipt_id.is_none() => Some(a),
        ApplicationState::Submitting | ApplicationState::Uncertain => Some(a),
        _ => None,
    })
}

/// A handoff to-do keeps the application ID and its version in its key. Rows from older
/// desk rounds have the first twelve characters, which can name only the current pack.
pub(super) fn handoff(
    c: &Connection,
    who: &str,
    key: &str,
) -> Result<Option<crate::applications::Application>> {
    let Some((id, version)) = key.strip_prefix("apply_yourself:").and_then(|key| key.split_once(':')) else {
        return Ok(None);
    };
    let Some(a) = crate::applications::find(c, id)? else { return Ok(None) };
    if a.candidate_id != who
        || a.state != ApplicationState::HandedOver
        || !(a.fingerprint == version || a.fingerprint.get(..12) == Some(version))
        || crate::applications::member_documents(c, &a)?.is_none()
    {
        return Ok(None);
    }
    Ok(Some(a))
}

/// The record a key is about.
pub fn about(key: &str) -> &str {
    key.split(':').nth(1).unwrap_or_default()
}

fn coming(c: &Connection, interview: &str) -> Result<bool> {
    let s: Option<String> =
        opt(c, "SELECT state FROM careers_interviews WHERE id=?", [interview], |r| r.get(0))?;
    Ok(matches!(s.as_deref(), Some("scheduled" | "confirmed")))
}
/// Close what has been done since it was asked for.
pub fn tidy(tx: &Tx, who: &str) -> Result<()> {
    let ws: String =
        tx.query_row("SELECT workspace_id FROM careers_candidates WHERE id=?", [who], |r| r.get(0))?;
    crate::flags::clear_answered_interest(tx, Some(who))?;
    let open: Vec<(Todo, String)> =
        all(tx, "SELECT * FROM careers_todos WHERE candidate_id=? AND state='open'", [who], |r| {
            Ok((todo_row(r)?, r.get("key")?))
        })?;
    for (t, key) in open {
        let gone = match t.kind.as_str() {
            "submit" => submission(tx, &ws, who, &key)?.is_none(),
            // Setting up the interview is what a reply, or a time they picked, asks for.
            "reply" | "read_answer" => {
                let o = t.data["opportunity_id"].as_str().unwrap_or_default();
                opt(
                    tx,
                    "SELECT 1 FROM careers_interviews WHERE opportunity_id=? AND created_at>=?",
                    params![o, t.created_at],
                    |_| Ok(()),
                )?
                .is_some()
            }
            // The preparation itself; telling the candidate about it is a message of the same kind.
            "interview_prep" if key.starts_with("prep:") && coming(tx, about(&key))? => {
                crate::db::setting::<serde_json::Value>(tx, &ws, &format!("prep.{}", about(&key)))?.is_some()
            }
            "interview_prep" | "rearrange" => !coming(tx, about(&key))?,
            "interview_review" => !tx.query_row(
                "SELECT EXISTS(SELECT 1 FROM careers_interviews WHERE id=? AND state='confirmed' AND calendar_review IS NOT NULL)",
                [about(&key)], |r| r.get::<_,bool>(0))?,
            "calendar" => {
                let booked: bool = tx.query_row(
                    "SELECT calendar_event IS NOT NULL FROM careers_interviews WHERE id=?",
                    [t.data["interview_id"].as_str()],
                    |r| r.get(0),
                )?;
                booked == coming(tx, t.data["interview_id"].as_str().unwrap_or_default())?
            }
            "late" => t.data["stage"].as_str() != Some(crate::stages::stage(tx, who)?.as_str()),
            k => !wanted(tx, who, k, &key, t.created_at)?,
        };
        if gone {
            tx.advance::<TodoMachine>(&t.id, TodoEvent::Finish, Some("it has happened"))?;
        }
    }
    Ok(())
}
