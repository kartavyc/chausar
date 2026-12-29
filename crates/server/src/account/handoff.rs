//! The host's owner credential cannot be assigned to an email account. This grant
//! covers only naming one saved team's shared workspace, on one verified member device.
use super::{address, codes, service};
use crate::devices::{chrome::PLATFORM, hash};
use chausar_kernel::base::{Workspace, WorkspaceKind, WorkspaceNameGuard, WorkspaceState, workspace};
use chausar_kernel::rusqlite::{Connection, OptionalExtension, Row, params};
use chausar_kernel::{Actor, Code, Ctx, DAY, Error, NewEvent, Result, Role, Tx, new_id};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::json;

mod ops;
pub(super) use ops::register;

chausar_kernel::machine! {
    NameOffer: "team_name_offer" on "team_name_offers";
    states OfferState {
        Pending = "pending" ("Waiting for the team member."),
        Accepted = "accepted" final ("The team member accepted."),
        Cancelled = "cancelled" final ("The offer was cancelled."),
        Expired = "expired" final ("The offer expired."),
    }
    events OfferEvent { Accept = "accept", Cancel = "cancel", Decline = "decline", Expire = "expire" }
    Pending: Accept => Accepted, Cancel => Cancelled, Decline => Cancelled, Expire => Expired;
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct TeamNameTarget {
    device_id: String,
    email: String,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct StartTeamNameOffer {
    target: TeamNameTarget,
    review: String,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct AcceptTeamNameOffer {
    id: String,
    request_id: String,
    code: String,
}

#[derive(Serialize, JsonSchema)]
struct TeamNameDevice {
    device_id: String,
    device_name: String,
}

#[derive(Serialize, JsonSchema)]
struct TeamNameReview {
    review: String,
    workspace_name: String,
    email: String,
    device_name: String,
}

#[derive(Serialize, JsonSchema)]
struct TeamNameAssignment {
    id: String,
    workspace_name: String,
    email: String,
    device_name: String,
    expires_at: Option<i64>,
}

#[derive(Serialize, JsonSchema)]
struct TeamNameStatus {
    can_manage: bool,
    can_offer: bool,
    can_rename: bool,
    devices: Vec<TeamNameDevice>,
    offer: Option<TeamNameAssignment>,
    grant: Option<TeamNameAssignment>,
    check_url: Option<String>,
}

struct Offer {
    id: String,
    account_id: String,
    email: String,
    owner_account_id: String,
    owner_generation: String,
    workspace_name: String,
    device_id: String,
    device_revision: i64,
    lineage: String,
    expires_at: i64,
}

fn stale() -> Error {
    Error::conflict("This handoff is no longer available. Ask the owner to review it again.")
}

fn host(c: &Ctx) -> Result<()> {
    if c.is_host_owner() {
        Ok(())
    } else {
        Err(Error::new(Code::Denied, "Only the owner on this computer can hand off shared workspace naming."))
    }
}

fn host_session(db: &Connection, now: i64) -> Result<Option<(String, String)>> {
    Ok(db
        .query_row(
            "SELECT account_id,generation FROM account_sessions
             WHERE device='host' AND started_at<=?1 AND expires_at>?1 AND generation<>''",
            [now],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?)
}

fn member(c: &Ctx) -> Option<&str> {
    match &c.actor {
        Actor::Person { device_id, role: Role::Member }
            if c.protected_device() == Some(device_id.as_str()) =>
        {
            Some(device_id)
        }
        _ => None,
    }
}

fn saved_team(db: &Connection, ws: &str) -> Result<bool> {
    Ok(db.query_row("SELECT EXISTS(SELECT 1 FROM device_teams WHERE shared_id=?)", [ws], |r| r.get(0))?)
}

fn shared(db: &Connection, ws: &str) -> Result<Option<Workspace>> {
    if !saved_team(db, ws)? || chausar_kernel::hold::is_held(db, ws)? {
        return Ok(None);
    }
    let w = workspace(db, ws)?;
    Ok((w.kind == WorkspaceKind::Business && w.state == WorkspaceState::Active).then_some(w))
}

// A confirmed ordinary member must still have exactly their personal room and this shared room.
const ELIGIBLE: &str = "SELECT d.id,d.name,d.handoff_revision FROM devices d
    JOIN device_teams t ON d.team_room IN(t.first_id,t.second_id)
    JOIN workspaces personal ON personal.id=d.team_room AND personal.kind='personal' AND personal.state='active'
    WHERE t.shared_id=?1 AND (?2 IS NULL OR d.id=?2) AND d.platform IS NOT ?3
      AND d.revoked_at IS NULL AND d.scim_user IS NULL AND d.role='member'
      AND NOT EXISTS(SELECT 1 FROM holds WHERE workspace_id=d.team_room)
      AND CASE WHEN json_valid(d.workspaces) THEN json_array_length(d.workspaces)=2
        AND EXISTS(SELECT 1 FROM json_each(d.workspaces) WHERE value=t.shared_id)
        AND EXISTS(SELECT 1 FROM json_each(d.workspaces) WHERE value=d.team_room) ELSE 0 END
    ORDER BY d.name,d.id";

fn choice(r: &Row<'_>) -> chausar_kernel::rusqlite::Result<(TeamNameDevice, i64)> {
    Ok((TeamNameDevice { device_id: r.get(0)?, device_name: r.get(1)? }, r.get(2)?))
}

fn eligible(db: &Connection, ws: &str, device: &str) -> Result<Option<(TeamNameDevice, i64)>> {
    Ok(db.query_row(ELIGIBLE, params![ws, device, PLATFORM], choice).optional()?)
}

fn review(
    c: &Ctx,
    db: &Connection,
    ws: &str,
    target: &TeamNameTarget,
    now: i64,
) -> Result<(TeamNameReview, Offer)> {
    host(c)?;
    let (owner_account_id, owner_generation) = host_session(db, now)?.ok_or_else(|| {
        Error::new(
            Code::AuthRequired,
            "Sign in to the email account on this computer before offering a handoff.",
        )
    })?;
    let w = shared(db, ws)?.ok_or_else(stale)?;
    let lineage = chausar_kernel::mark::lineage(db)?.ok_or_else(stale)?;
    let email = address(&target.email)?.text();
    let (account_id, email) = db
        .query_row(
            "SELECT id,email FROM email_accounts WHERE email=? AND id<>?",
            params![email, owner_account_id],
            |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)),
        )
        .optional()?
        .ok_or_else(ineligible)?;
    let (device, device_revision) = eligible(db, ws, &target.device_id)?.ok_or_else(ineligible)?;
    if db.query_row(
        "SELECT EXISTS(SELECT 1 FROM team_name_grants WHERE workspace_id=? AND device_id=?)",
        params![ws, device.device_id],
        |r| r.get::<_, bool>(0),
    )? {
        return Err(Error::conflict(
            "This device already holds naming control. Take it back before making a new offer to this device.",
        ));
    }
    // A stopped or replaced offer and a recovered grant both change what the owner reviewed.
    let previous_offer = db
        .query_row("SELECT id,state FROM team_name_offers WHERE shared_id=?", [ws], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
        })
        .optional()?;
    let previous_grant = grant(db, ws)?.map(|(g, _, _)| g.id);
    let seen = hash(
        &json!([
            ws,
            w.name,
            account_id,
            email,
            device.device_id,
            device.device_name,
            device_revision,
            owner_account_id,
            owner_generation,
            previous_offer,
            previous_grant,
            lineage,
        ])
        .to_string(),
    );
    let review = TeamNameReview {
        review: seen,
        workspace_name: w.name.clone(),
        email: email.clone(),
        device_name: device.device_name,
    };
    Ok((
        review,
        Offer {
            id: new_id("name_offer"),
            account_id,
            email,
            owner_account_id,
            owner_generation,
            workspace_name: w.name,
            device_id: device.device_id,
            device_revision,
            lineage,
            expires_at: now + DAY,
        },
    ))
}

fn ineligible() -> Error {
    Error::invalid(
        "Choose a confirmed team member device and a different email account already verified on this server.",
    )
}

fn pending(db: &Connection, ws: &str, now: i64) -> Result<Option<Offer>> {
    Ok(db
        .query_row(
            "SELECT o.id,o.account_id,a.email,o.owner_account_id,o.owner_generation,o.workspace_name,
                    o.device_id,o.device_revision,o.lineage,o.expires_at
             FROM team_name_offers o JOIN email_accounts a ON a.id=o.account_id
             WHERE o.shared_id=?1 AND o.state='pending' AND o.created_at<=?2 AND o.expires_at>?2",
            params![ws, now],
            |r| {
                Ok(Offer {
                    id: r.get(0)?,
                    account_id: r.get(1)?,
                    email: r.get(2)?,
                    owner_account_id: r.get(3)?,
                    owner_generation: r.get(4)?,
                    workspace_name: r.get(5)?,
                    device_id: r.get(6)?,
                    device_revision: r.get(7)?,
                    lineage: r.get(8)?,
                    expires_at: r.get(9)?,
                })
            },
        )
        .optional()?)
}

fn live(db: &Connection, ws: &str, offer: &Offer, now: i64) -> Result<Option<TeamNameDevice>> {
    if chausar_kernel::mark::lineage(db)?.as_deref() != Some(offer.lineage.as_str())
        || !host_session(db, now)?.is_some_and(|(id, generation)| {
            id == offer.owner_account_id && generation == offer.owner_generation
        })
        || !shared(db, ws)?.is_some_and(|w| w.name == offer.workspace_name)
    {
        return Ok(None);
    }
    Ok(eligible(db, ws, &offer.device_id)?
        .filter(|(_, revision)| *revision == offer.device_revision)
        .map(|(device, _)| device))
}

fn recipient(c: &Ctx, db: &Connection, now: i64, id: &str) -> Result<Offer> {
    let ws = c.workspace()?;
    let device = member(c).ok_or_else(stale)?;
    let offer = pending(db, ws, now)?.filter(|o| o.id == id && o.device_id == device).ok_or_else(stale)?;
    live(db, ws, &offer, now)?.ok_or_else(stale)?;
    Ok(offer)
}

pub(super) fn recipient_email(c: &Ctx, db: &Connection, now: i64, id: &str) -> Result<(String, String, i64)> {
    let offer = recipient(c, db, now, id)?;
    Ok((offer.device_id, offer.email, offer.expires_at))
}

fn grant(db: &Connection, ws: &str) -> Result<Option<(TeamNameAssignment, String, i64)>> {
    Ok(db
        .query_row(
            "SELECT g.id,w.name,a.email,d.name,d.id,g.device_revision FROM team_name_grants g
         JOIN workspaces w ON w.id=g.workspace_id JOIN devices d ON d.id=g.device_id
         JOIN email_accounts a ON a.id=g.account_id WHERE g.workspace_id=? AND g.lineage=?",
            params![ws, chausar_kernel::mark::lineage(db)?],
            |r| {
                Ok((
                    TeamNameAssignment {
                        id: r.get(0)?,
                        workspace_name: r.get(1)?,
                        email: r.get(2)?,
                        device_name: r.get(3)?,
                        expires_at: None,
                    },
                    r.get(4)?,
                    r.get(5)?,
                ))
            },
        )
        .optional()?)
}

fn may_rename(db: &Connection, ws: &str, device: &str) -> Result<bool> {
    let Some((_, current, revision)) = grant(db, ws)? else { return Ok(false) };
    Ok(current == device && eligible(db, ws, device)?.is_some_and(|(_, rev)| revision == rev))
}

fn guard(c: &Ctx, db: &Connection, w: &Workspace) -> Result<()> {
    if c.actor == Actor::Owner || !saved_team(db, &w.id)? {
        return Ok(());
    }
    Err(Error::new(Code::Denied, "Use the shared workspace naming control to change this name."))
}

fn status(c: &Ctx, db: &Connection) -> Result<Option<TeamNameStatus>> {
    let ws = c.workspace()?;
    let local = c.is_host_owner();
    let device = member(c);
    if shared(db, ws)?.is_none() {
        return Ok(None);
    }
    let now = c.k.now();
    let current = grant(db, ws)?;
    let can_rename = local
        || match device {
            Some(device) => may_rename(db, ws, device)?,
            None => false,
        };
    let grant = current
        .filter(|(_, current, _)| local || (device == Some(current.as_str()) && can_rename))
        .map(|(assignment, _, _)| assignment);
    let offer = match pending(db, ws, now)? {
        Some(offer) if local || device == Some(offer.device_id.as_str()) => {
            let checked = live(db, ws, &offer, now)?;
            let choice = if local && checked.is_none() {
                // The local owner can still cancel an offer after an identity or role change.
                db.query_row("SELECT name FROM devices WHERE id=?", [&offer.device_id], |r| {
                    Ok(TeamNameDevice { device_id: offer.device_id.clone(), device_name: r.get(0)? })
                })
                .optional()?
            } else {
                checked
            };
            choice.map(|choice| TeamNameAssignment {
                id: offer.id,
                workspace_name: offer.workspace_name,
                email: offer.email,
                device_name: choice.device_name,
                expires_at: Some(offer.expires_at),
            })
        }
        _ => None,
    };
    let config = if local || offer.is_some() { service(c, db)? } else { None };
    let can_offer = local && config.is_some() && host_session(db, now)?.is_some();
    let devices = if can_offer {
        let mut q = db.prepare(ELIGIBLE)?;
        q.query_map(params![ws, None::<&str>, PLATFORM], choice)?
            .map(|r| r.map(|(d, _)| d))
            .collect::<chausar_kernel::rusqlite::Result<_>>()?
    } else {
        vec![]
    };
    Ok(Some(TeamNameStatus {
        can_manage: local,
        can_offer,
        can_rename,
        devices,
        grant,
        offer,
        check_url: if local { None } else { config.map(|s| s.check_url) },
    }))
}

fn changed(tx: &Tx, ws: &str) -> Result<()> {
    tx.emit(NewEvent::new(ws, "team_names", "changed", ws, json!({})))?;
    Ok(())
}

fn end_offer(tx: &Tx, id: &str, event: OfferEvent) -> Result<()> {
    tx.advance::<NameOffer>(id, event, None)?;
    codes::close_naming(tx, id)
}

/// A departed member cannot answer a naming offer. Release it immediately
/// so the host can offer the workspace to somebody else.
pub(crate) fn leave_device(tx: &Tx, device: &str) -> Result<()> {
    let offers = tx
        .prepare("SELECT id,shared_id FROM team_name_offers WHERE device_id=? AND state='pending'")?
        .query_map([device], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?
        .collect::<chausar_kernel::rusqlite::Result<Vec<_>>>()?;
    for (id, ws) in offers {
        end_offer(tx, &id, OfferEvent::Decline)?;
        changed(tx, &ws)?;
    }
    let grants = tx
        .prepare("DELETE FROM team_name_grants WHERE device_id=? RETURNING workspace_id")?
        .query_map([device], |r| r.get::<_, String>(0))?
        .collect::<chausar_kernel::rusqlite::Result<Vec<_>>>()?;
    for ws in grants {
        changed(tx, &ws)?;
    }
    Ok(())
}

pub(super) fn forget_account(tx: &Tx, account: &str) -> Result<()> {
    let offers = tx
        .prepare(
            "SELECT id,shared_id FROM team_name_offers
             WHERE (owner_account_id=?1 OR account_id=?1) AND state='pending'",
        )?
        .query_map([account], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?
        .collect::<chausar_kernel::rusqlite::Result<Vec<_>>>()?;
    for (id, ws) in offers {
        codes::close_naming(tx, &id)?;
        changed(tx, &ws)?;
    }
    let grant = tx
        .prepare("SELECT workspace_id FROM team_name_grants WHERE account_id=?")?
        .query_map([account], |r| r.get::<_, String>(0))?
        .collect::<chausar_kernel::rusqlite::Result<Vec<_>>>()?;
    for ws in grant {
        changed(tx, &ws)?;
    }
    // Both tables remove the affected rows when the email identity is deleted.
    Ok(())
}

fn start(c: &Ctx, tx: &Tx, ws: &str, input: &StartTeamNameOffer) -> Result<()> {
    let (review, offer) = review(c, tx, ws, &input.target, tx.now)?;
    if review.review != input.review || service(c, tx)?.is_none() {
        return Err(stale());
    }
    if pending(tx, ws, tx.now)?.is_some() {
        return Err(Error::conflict("Cancel the open naming offer before making another."));
    }
    if let Some(id) = tx
        .query_row("SELECT id FROM team_name_offers WHERE shared_id=? AND state='pending'", [ws], |r| {
            r.get::<_, String>(0)
        })
        .optional()?
    {
        end_offer(tx, &id, OfferEvent::Expire)?;
    }
    tx.execute("DELETE FROM team_name_offers WHERE shared_id=?", [ws])?;
    tx.execute(
        "INSERT INTO team_name_offers(id,shared_id,workspace_name,owner_account_id,owner_generation,account_id,
                                     device_id,device_revision,lineage,created_at,expires_at,updated_at,state)
         VALUES(?,?,?,?,?,?,?,?,?,?,?,?,'pending')",
        params![offer.id,ws,offer.workspace_name,offer.owner_account_id,offer.owner_generation,
            offer.account_id,offer.device_id,offer.device_revision,offer.lineage,tx.now,offer.expires_at,tx.now],
    )?;
    changed(tx, ws)
}

struct Accepted {
    former: Option<String>,
}

fn accept(c: &Ctx, tx: &Tx, ws: &str, input: &AcceptTeamNameOffer) -> Result<Option<Accepted>> {
    let offer = recipient(c, tx, tx.now, &input.id)?;
    let purpose = codes::Purpose::TeamName(&offer.id);
    if !codes::matches(
        c,
        tx,
        &input.request_id,
        &offer.email,
        &chausar_kernel::Secret::new(input.code.as_str()),
        purpose,
    )? {
        return Ok(None);
    }
    let old = grant(tx, ws)?.map(|(_, device, _)| device);
    if old.as_deref() == Some(offer.device_id.as_str()) {
        return Err(stale());
    }
    tx.advance::<codes::EmailCode>(&input.request_id, codes::CodeEvent::Use, None)?;
    end_offer(tx, &offer.id, OfferEvent::Accept)?;
    tx.execute(
        "INSERT INTO team_name_grants(id,workspace_id,account_id,device_id,device_revision,lineage,accepted_at)
         VALUES(?,?,?,?,?,?,?) ON CONFLICT(workspace_id) DO UPDATE SET id=excluded.id, account_id=excluded.account_id,
           device_id=excluded.device_id,device_revision=excluded.device_revision,lineage=excluded.lineage,accepted_at=excluded.accepted_at",
        params![offer.id,ws,offer.account_id,offer.device_id,offer.device_revision,offer.lineage,tx.now],
    )?;
    changed(tx, ws)?;
    Ok(Some(Accepted { former: old }))
}

pub(super) fn on_start(tx: &Tx) -> Result<()> {
    // A detected restore changes the lineage even if a wall clock was set back.
    let lineage = chausar_kernel::mark::lineage(tx)?;
    tx.execute("DELETE FROM team_name_grants WHERE lineage IS NOT ?", [lineage.as_deref()])?;
    tx.execute("DELETE FROM team_name_offers WHERE lineage IS NOT ?", [lineage.as_deref()])?;
    Ok(())
}
