//! A review uses the same code and limits as redemption. The public response
//! includes only the grant visible to its bearer. It cannot substitute for a code.
use super::{PairRequest, Reach, hash, normalise_code};
use crate::{ApiError, App, guard::RateLimit};
use axum::{
    Json,
    extract::{ConnectInfo, State},
};
use chausar_kernel::{
    Code, Error, Result,
    rusqlite::{Connection, OptionalExtension, params},
};
use serde_json::{Value, json};
use std::{net::SocketAddr, sync::Arc};

impl Reach {
    // A reverse proxy may be public while its upstream is 127.0.0.1. Never build
    // a ticket for a supplied origin other than an explicitly allowed TLS host.
    pub(super) fn pairing_origin(&self, requested: Option<&str>) -> Option<String> {
        let listener = self.url.read().unwrap_or_else(|p| p.into_inner()).clone();
        let origin = requested.or(listener.as_deref())?;
        let Ok(url) = reqwest::Url::parse(origin) else { return None };
        if url.origin().ascii_serialization() != origin {
            return None;
        }
        if matches!(url.host_str(), Some("0.0.0.0" | "[::]")) {
            return None;
        }
        if listener.as_deref() == Some(origin)
            && (url.scheme() == "https" || matches!(url.host_str(), Some("127.0.0.1" | "[::1]")))
        {
            return listener;
        }
        let host = url.host_str()?;
        if matches!(host, "127.0.0.1" | "[::1]" | "localhost") || host.ends_with(".localhost") {
            return None;
        }
        (url.scheme() == "https"
            && self
                .hosts
                .read()
                .unwrap_or_else(|p| p.into_inner())
                .iter()
                .any(|h| h.eq_ignore_ascii_case(host)))
        .then(|| origin.to_owned())
    }
}

pub(super) struct Offer {
    pub id: String,
    pub name: Option<String>,
    pub role: String,
    pub workspaces: String,
    pub team_room: Option<String>,
    pub review: Value,
    pub chrome: bool,
}

pub(super) fn lookup(db: &Connection, code: &str, now: i64) -> Result<Option<Offer>> {
    if code.len() > 32 {
        return Ok(None);
    }
    by_hash(db, &hash(&normalise_code(code)), now)
}

pub(super) fn by_hash(db: &Connection, digest: &str, now: i64) -> Result<Option<Offer>> {
    let row = db
        .query_row(
            "SELECT id,name,role,workspaces,expires_at,team_room,team_source,chrome_grant IS NOT NULL FROM pairings
         WHERE code_hash=? AND used_at IS NULL AND expires_at>?
         AND (scim_user IS NULL OR (role='member' AND chrome_grant IS NULL AND team_room IS NULL
           AND team_source IS NULL AND EXISTS(
             SELECT 1 FROM scim_users u JOIN scim_directories d ON d.id=u.directory
             JOIN workspaces w ON w.id=d.room AND w.kind='business' AND w.state='active'
             WHERE u.id=pairings.scim_user AND u.state='active' AND u.revision=pairings.scim_revision
             AND pairings.workspaces=json_array(d.room))))
         AND (chrome_grant IS NULL OR chrome_grant=(SELECT revision FROM chrome_access WHERE enabled=1))",
            params![digest, now],
            |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, Option<String>>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, Option<String>>(3)?,
                    r.get::<_, i64>(4)?,
                    r.get::<_, Option<String>>(5)?,
                    r.get::<_, Option<String>>(6)?,
                    r.get::<_, bool>(7)?,
                ))
            },
        )
        .optional()?;
    let Some((id, name, role, stored, expires_at, team_room, team_source, chrome)) = row else {
        return Ok(None);
    };
    if !matches!(role.as_str(), "owner" | "member" | "viewer") {
        return Ok(None);
    }
    let workspaces = match stored {
        Some(raw) => raw,
        // A code from before workspace selection can only grant the first workspace.
        None => serde_json::to_string(&[db.query_row(
            "SELECT id FROM workspaces ORDER BY created_at LIMIT 1",
            [],
            |r| r.get::<_, String>(0),
        )?])?,
    };
    if role != "owner" && !super::team_access::permitted(db, &workspaces, team_room.as_deref())? {
        return Ok(None);
    }
    if let Some(source) = team_source {
        let Some(room) = team_room.as_deref() else { return Ok(None) };
        if !super::team_access::source_valid(db, &source, room)? {
            return Ok(None);
        }
    }
    let every = role == "owner" || workspaces == "*";
    let mut rooms = vec![];
    if !every {
        let Ok(ids) = serde_json::from_str::<Vec<String>>(&workspaces) else { return Ok(None) };
        if ids.is_empty() {
            return Ok(None);
        }
        let mut q = db.prepare("SELECT name,kind FROM workspaces WHERE id=? AND state='active'")?;
        for key in ids {
            let Some((label, kind)) =
                q.query_row([&key], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))).optional()?
            else {
                return Ok(None);
            };
            rooms.push(json!({"name":label,"kind":kind}));
        }
    }
    let mut review = json!({"name":name,"role":role,"every":every,"rooms":rooms,"expires_at":expires_at});
    // Bind consent to the exact invitation and the presented details, including
    // workspace names. Recheck inside the same transaction that spends it.
    review["revision"] = json!(hash(&json!([id, workspaces, review]).to_string()));
    Ok(Some(Offer { id, name, role, workspaces, team_room, review, chrome }))
}

/// A role or workspace change can be undone, but must never revive a previously
/// issued code. Retire it in the same transaction, including its live UI event.
pub(crate) fn cancel_sponsored(tx: &chausar_kernel::Tx, device: &str) -> Result<()> {
    let mut q = tx.prepare(
        "UPDATE pairings SET expires_at=?1 WHERE team_source=?2 AND used_at IS NULL AND expires_at>?1
         RETURNING id",
    )?;
    let ids = q
        .query_map(params![tx.now, device], |r| r.get::<_, String>(0))?
        .collect::<chausar_kernel::rusqlite::Result<Vec<_>>>()?;
    for id in ids {
        super::teams::changed(tx, "cancelled", &id)?;
    }
    Ok(())
}

pub(super) fn invalid() -> ApiError {
    ApiError(
        Error::new(Code::NotFound, "That code is not valid. It may have expired or been used already.")
            .recovery("Make a new code on the computer running Chausar and try again."),
    )
}

pub(crate) async fn preview(
    State((app, limit)): State<(App, Arc<RateLimit>)>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    Json(req): Json<PairRequest>,
) -> std::result::Result<Json<Value>, ApiError> {
    limit.check(peer.ip())?;
    let found = app.k.db().read(|db| {
        let tx = db.unchecked_transaction()?;
        lookup(&tx, &req.code, app.k.now())
    })?;
    let Some(offer) = found.filter(|o| !o.chrome) else {
        limit.failure(peer.ip());
        return Err(invalid());
    };
    Ok(Json(json!({"ok":offer.review})))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn public_origin_must_be_an_exact_approved_https_address() {
        let reach = Reach::default();
        *reach.hosts.write().unwrap() = vec!["public.invalid".into()];
        *reach.url.write().unwrap() = Some("http://0.0.0.0:4680".into());
        assert_eq!(reach.pairing_origin(None), None);
        for bad in [
            "http://public.invalid",
            "https://public.invalid.evil",
            "https://public.invalid@evil.invalid",
            "https://user@public.invalid",
            "https://public.invalid/pair",
            "https://public.invalid?x",
            "https://public.invalid#code",
            "http://127.0.0.1:1234",
        ] {
            assert_eq!(reach.pairing_origin(Some(bad)), None, "{bad}");
        }
        assert_eq!(
            reach.pairing_origin(Some("https://public.invalid")).as_deref(),
            Some("https://public.invalid")
        );
    }
}
