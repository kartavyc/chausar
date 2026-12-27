use super::{Role, gone, opt, strings};
use crate::db::{all, changed};
use crate::sources::adapters::{Platform, Posting};
use crate::text;
use chausar_kernel::rusqlite::{Connection, params};
use chausar_kernel::{Ms, Result, Tx, enum_col};
use schemars::JsonSchema;
use serde::Serialize;
use std::collections::BTreeSet;

pub(crate) struct Origin<'a> {
    pub id: &'a str,
    pub url: &'a str,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct Sighting {
    pub posting_url: String,
    pub source_url: Option<String>,
    /// The reader that found the posting. Earlier records may have no such evidence.
    pub platform: Option<Platform>,
    pub first_seen_at: Option<Ms>,
    pub last_seen_at: Ms,
    pub withdrawn_at: Option<Ms>,
}

pub(super) fn of(db: &Connection, role: &Role) -> Result<Vec<Sighting>> {
    let mut sightings = all(
        db,
        "SELECT * FROM careers_sightings WHERE role_id=?1
         ORDER BY posting_key=?2 DESC, withdrawn_at IS NULL DESC, last_seen_at DESC, posting_url, origin",
        [&role.id, &role.posting_key],
        |r| {
            Ok(Sighting {
                posting_url: r.get("posting_url")?,
                source_url: r.get("source_url")?,
                platform: Some(enum_col(r, "platform")?),
                first_seen_at: r.get("first_seen_at")?,
                last_seen_at: r.get("last_seen_at")?,
                withdrawn_at: r.get("withdrawn_at")?,
            })
        },
    )?;
    let legacy = all(
        db,
        "SELECT p.url,p.seen_at FROM careers_postings p
         WHERE p.role_id=? AND NOT EXISTS(SELECT 1 FROM careers_sightings s WHERE s.role_id=p.role_id AND s.posting_key=p.posting_key)
         ORDER BY p.seen_at DESC, p.url",
        [&role.id],
        |r| Ok((r.get::<_, String>(0)?, r.get::<_, Ms>(1)?)),
    )?;
    for (posting_url, at) in legacy {
        if !sightings.iter().any(|s| text::posting_key(&s.posting_url) == text::posting_key(&posting_url)) {
            sightings.push(Sighting {
                posting_url,
                source_url: None,
                platform: None,
                first_seen_at: None,
                last_seen_at: at,
                withdrawn_at: None,
            });
        }
    }
    Ok(sightings)
}

pub(super) fn identity(
    tx: &Tx,
    ws: &str,
    origin: Option<&Origin<'_>>,
    p: &Posting,
) -> Result<Option<String>> {
    let (Some(o), Some(id)) = (origin, &p.external_id) else { return Ok(None) };
    opt(
        tx,
        "SELECT role_id FROM careers_sightings WHERE workspace_id=? AND origin=? AND external_id=? LIMIT 1",
        params![ws, o.id, id],
        |r| r.get(0),
    )
}

pub(super) fn see(
    tx: &Tx,
    ws: &str,
    role: &str,
    key: &str,
    p: &Posting,
    platform: Platform,
    origin: Option<&Origin<'_>>,
) -> Result<()> {
    tx.execute(
        "INSERT INTO careers_sightings(workspace_id,posting_key,role_id,origin,external_id,posting_url,source_url,platform,first_seen_at,last_seen_at)
         VALUES(?,?,?,?,?,?,?,?,?,?) ON CONFLICT DO UPDATE SET posting_url=excluded.posting_url, source_url=excluded.source_url,
         external_id=coalesce(excluded.external_id,external_id),
         last_seen_at=excluded.last_seen_at, withdrawn_at=NULL",
        params![ws, key, role, origin.map_or("", |o| o.id), p.external_id, p.url, origin.map(|o| o.url), platform.as_str(), tx.now, tx.now],
    )?;
    Ok(())
}

/// A complete list can retract only its own sightings. A mirror does not keep an employer's
/// withdrawn listing open. A missing copy does not retract the employer's listing either.
pub(crate) fn finish(tx: &Tx, ws: &str, origin: &Origin<'_>, postings: &[Posting]) -> Result<u32> {
    let keys: BTreeSet<_> = postings.iter().map(|p| text::posting_key(&p.url)).collect();
    let keys = serde_json::to_string(&keys)?;
    let missing = "workspace_id=?1 AND origin=?2 AND withdrawn_at IS NULL
        AND posting_key NOT IN (SELECT value FROM json_each(?3))";
    let outdated = strings(
        tx,
        &format!("SELECT DISTINCT role_id FROM careers_sightings WHERE {missing}"),
        params![ws, origin.id, keys],
    )?;
    tx.execute(
        &format!("UPDATE careers_sightings SET withdrawn_at=?4 WHERE {missing}"),
        params![ws, origin.id, keys, tx.now],
    )?;
    let mut closed = 0;
    for id in outdated {
        if opt(tx, "SELECT 1 FROM careers_roles r JOIN careers_sightings s ON s.role_id=r.id AND s.posting_key=r.posting_key
             WHERE r.id=?1 AND r.origin=?2 AND s.origin=?2 AND r.state!='closed' AND s.withdrawn_at IS NOT NULL", [&id, origin.id], |_| Ok(()))?.is_some() {
            gone(tx, ws, &id, "the employer no longer lists it")?;
            closed += 1;
        } else {
            changed(tx, ws, "careers_roles", &id, "source")?;
        }
    }
    Ok(closed)
}
