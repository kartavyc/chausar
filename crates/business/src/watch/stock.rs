//! The exact variant is stored as the watch's query. The same baseline and digest as other
//! watches keep the last definite stock state and the identity of each transition.

use super::{Baseline, HOUR, JOB, WatchSave, Watched, announce, list};
use crate::insights::{self, Finding};
use chausar_kernel::{Code, Ctx, Error, JobCtx, Ms, NewJob, Outcome, Result, Tx};
use chausar_net::{Url, seen};
use rusqlite::params;
use serde_json::{Value, json};

pub(super) const KIND: &str = "restock";
pub(crate) const FINDING: &str = "stock_returned";
pub(super) const WAKE_DETAIL: &str = "Checks stock every hour and tells you when the variant is back.";
const TITLE: &str = "Product variant back in stock";
const AVAILABLE: &str = "available";
const UNAVAILABLE: &str = "unavailable";

pub(super) fn validate(input: &WatchSave) -> Result<()> {
    let url = input.url.as_deref().unwrap_or_default().trim();
    let parsed = Url::parse(url).ok();
    if url.len() > 2048
        || !parsed.is_some_and(|u| {
            let secure = u.scheme() == "https" && u.port().is_none();
            let fixture = cfg!(debug_assertions) && u.scheme() == "http" && u.host_str() == Some("127.0.0.1");
            (secure || fixture) && u.username().is_empty() && u.password().is_none() && u.fragment().is_none()
        })
    {
        return Err(Error::invalid("Enter a public HTTPS product page address without sign-in details."));
    }
    let variant = input.query.as_deref().unwrap_or_default().trim();
    if variant.is_empty() || variant.chars().count() > 120 || variant.chars().any(char::is_control) {
        return Err(Error::invalid("Enter the variant's exact SKU, ID or full name, up to 120 characters."));
    }
    Ok(())
}

pub(super) fn active(w: &Watched) -> bool {
    w.kind == KIND && w.state == "watching"
}

fn key(ws: &str) -> String {
    format!("{JOB}:restock:{ws}")
}

pub(super) fn schedule(tx: &Tx, ws: &str) -> Result<()> {
    let key = key(ws);
    tx.enqueue(NewJob::new(ws, JOB, json!({"restock": true})).dedupe(key.clone()).attempts(3))?;
    tx.wake_jobs(&key)?;
    Ok(())
}

/// The owner supplied or explicitly kept this exact address for repeated reads. No part of
/// the variant label is interpolated into the request address.
pub(super) fn start(tx: &Tx, ws: &str, watch: &Watched) -> Result<()> {
    seen::remember(tx, ws, watch.url.as_deref(), tx.now)?;
    schedule(tx, ws)
}

pub(super) fn wait(j: &JobCtx, ws: &str, now: Ms) -> Result<Outcome> {
    let next = j.read(|db| {
        Ok(list(db, ws)?
            .iter()
            .filter(|w| active(w))
            .map(|w| w.last_checked_at.map_or(now, |at| at + HOUR).max(now + 60_000))
            .min())
    })?;
    Ok(Outcome::Wait { key: key(ws), until: next })
}

pub(super) async fn look(c: &Ctx, ws: &str, watch: &Watched, now: Ms) -> Result<bool> {
    if !active(watch) || watch.last_checked_at.is_some_and(|last| now - last < HOUR) {
        return Ok(false);
    }
    let (Some(url), Some(variant)) = (&watch.url, &watch.query) else { return Ok(false) };
    let id = &watch.id;
    let answer = Box::pin(c.call("web.fetch", json!({"url": url, "stock_variant": variant}))).await;
    let stock = answer.as_ref().ok().and_then(|v| v["availability"].as_str());
    let state = match stock {
        Some(AVAILABLE) => Some(AVAILABLE),
        Some(UNAVAILABLE) => Some(UNAVAILABLE),
        _ => None,
    };
    let note = match state {
        Some(AVAILABLE) => "The watched variant is in stock.",
        Some(UNAVAILABLE) => "The watched variant is out of stock.",
        _ if answer.is_err_and(|e| e.code == Code::ApprovalRequired) => "Waiting for your yes to look.",
        _ => "Could not verify stock for this variant.",
    };
    c.write(|tx| {
        let baseline = Baseline::load(tx, ws, id)?;
        let returned = state == Some(AVAILABLE) && baseline.text.as_deref() == Some(UNAVAILABLE);
        let digest = state.map(|stock| baseline.next(stock)).or(baseline.digest);
        let last_text = state.map(str::to_owned).or(baseline.text);
        let updated = tx.execute(
            "UPDATE watches SET last_checked_at=?, last_digest=?, last_text=?, last_note=?, updated_at=?
             WHERE workspace_id=? AND id=? AND state='watching' AND last_checked_at IS ?",
            params![now, digest, last_text, note, tx.now, ws, id, watch.last_checked_at],
        )?;
        if updated == 0 {
            return Ok(false);
        }
        let key = format!("watch:{id}");
        let mut raised = false;
        if state == Some(UNAVAILABLE) {
            insights::clear_open(tx, ws, &key)?;
        }
        if returned {
            let f = Finding {
                kind: FINDING.into(),
                key,
                fingerprint: digest.unwrap_or_default(),
                title: TITLE.into(),
                body: format!("{} · {variant}", watch.subject),
                severity: "low".into(),
                evidence: vec![id.clone()],
                suggestion: None,
                worth: None,
            };
            raised = insights::raise_external(tx, ws, f)?.is_some();
        }
        announce(tx, ws, id, "looked")?;
        Ok(raised)
    })
}
