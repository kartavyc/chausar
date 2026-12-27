//! Reports that cover what was recorded since the last one made for the same record.
//!
//! A weekly report counted by "the last seven days" loses whatever is recorded after it on report
//! day, whatever arrived long ago but was recorded late, and everything in the gap when a report
//! runs late. Instead a render with `since_last_report` covers everything recorded after the last
//! report of this message for this record, by when it was recorded, whatever day it arrived.
//!
//! The mark is kept per installation, record and message, and moves only when a report is really
//! prepared: each render leaves a draft with the moment it covers up to and a hash of its text,
//! and the next render moves the mark to the latest draft whose exact text outreach holds about
//! the record. A render that was looked at, refused or thrown away moves nothing.

use chausar_kernel::{Ctx, Result};
use rusqlite::{OptionalExtension, params};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

/// What one report covers.
#[derive(Debug, Clone)]
pub struct Window {
    pub key: String,
    /// Recorded after this moment; everything when there was no report before.
    pub after: Option<i64>,
    /// Recorded up to and including this moment: now.
    pub until: i64,
    /// The day the last report was made, if there was one.
    pub last_on: Option<String>,
}

impl Window {
    /// What a template reads as `report`.
    pub fn as_value(&self, first_day: &str, today: &str) -> Value {
        json!({
            "first": self.after.is_none(),
            "last_on": self.last_on,
            // The days it covers, from the day of the last report (later that day counts too).
            "from": self.last_on.clone().unwrap_or_else(|| first_day.to_string()),
            "to": today,
        })
    }
}

fn hash(text: &str) -> String {
    hex::encode(Sha256::digest(text.trim().as_bytes()))
}

/// The window for this installation, record and message, after moving the mark to the latest
/// report outreach really holds.
pub async fn window(
    c: &Ctx,
    installation: &str,
    record: &str,
    record_type: &str,
    message: &str,
) -> Result<Window> {
    let ws = c.workspace()?.to_string();
    let key = format!("{installation}:{record}:{message}");
    let drafts: Vec<(i64, String, String, i64)> = c.read(|db| {
        let mut st = db.prepare(
            "SELECT until_at, on_day, text_hash, made_at FROM market_report_drafts WHERE workspace_id=?1 AND key=?2 ORDER BY until_at",
        )?;
        let rows = st
            .query_map(params![ws, key], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?
            .collect::<std::result::Result<Vec<_>, _>>()?;
        Ok(rows)
    })?;
    if !drafts.is_empty() {
        let held = held_texts(c, record_type, record, drafts.iter().map(|d| d.3).min().unwrap_or(0)).await?;
        if let Some((until, day, _, _)) = drafts.iter().rev().find(|d| held.contains(&d.2)) {
            let (until, day) = (*until, day.clone());
            c.write(|tx| {
                tx.execute(
                    "INSERT INTO market_report_marks (key, workspace_id, until_at, on_day) VALUES (?1, ?2, ?3, ?4)
                     ON CONFLICT(key) DO UPDATE SET until_at=excluded.until_at, on_day=excluded.on_day
                     WHERE excluded.until_at > market_report_marks.until_at",
                    params![key, ws, until, day],
                )?;
                tx.execute(
                    "DELETE FROM market_report_drafts WHERE workspace_id=?1 AND key=?2 AND until_at<=?3",
                    params![ws, key, until],
                )?;
                Ok(())
            })?;
        }
    }
    let mark: Option<(i64, String)> = c.read(|db| {
        Ok(db
            .query_row(
                "SELECT until_at, on_day FROM market_report_marks WHERE workspace_id=?1 AND key=?2",
                params![ws, key],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?)
    })?;
    Ok(Window { key, after: mark.as_ref().map(|m| m.0), until: c.k.now(), last_on: mark.map(|m| m.1) })
}

/// Leave a draft for this rendered text, so the mark can move once outreach holds it.
pub fn drafted(c: &Ctx, w: &Window, today: &str, text: &str) -> Result<()> {
    let ws = c.workspace()?.to_string();
    let h = hash(text);
    c.write(|tx| {
        tx.execute(
            "INSERT INTO market_report_drafts (key, workspace_id, until_at, on_day, text_hash, made_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)
             ON CONFLICT(key, text_hash) DO UPDATE SET until_at=excluded.until_at, on_day=excluded.on_day, made_at=excluded.made_at",
            params![w.key, ws, w.until, today, h, tx.now],
        )?;
        Ok(())
    })
}

/// Hashes of every message text outreach holds about the record, in sequences made since `since`.
async fn held_texts(c: &Ctx, ty: &str, id: &str, since: i64) -> Result<Vec<String>> {
    if c.k.ops().get("outreach.about").is_none() {
        return Ok(vec![]);
    }
    let a = c.call("outreach.about", json!({"type": ty, "id": id})).await?;
    let mut out = vec![];
    for s in a["sequences"].as_array().cloned().unwrap_or_default() {
        let Some(sid) = s["id"].as_str() else { continue };
        let Ok(v) = c.call("outreach.get", json!({"id": sid})).await else { continue };
        if v["created_at"].as_i64().unwrap_or(i64::MAX) < since {
            continue;
        }
        for st in v["steps"].as_array().into_iter().flatten() {
            if let Some(t) = st["text"].as_str() {
                out.push(hash(t));
            }
        }
    }
    Ok(out)
}
