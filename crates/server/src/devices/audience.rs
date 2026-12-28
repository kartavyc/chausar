//! Chat visibility follows workspace access. A workspace name or a personal label says nothing
//! about the current readers, and an outstanding invitation can admit a reader at any time.
use crate::{Admitted, teammates};
use chausar_kernel::rusqlite::Connection;
use chausar_kernel::{Actor, Code, Ctx, Error, Ms, Op, Result, Setup, Theirs, Tx};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[derive(Deserialize, JsonSchema)]
struct AudienceCheck {
    /// Include a review of current readers in this workspace only.
    #[serde(default)]
    for_post: bool,
}

#[derive(Serialize, JsonSchema)]
pub struct TeamAccess {
    pub revision: String,
    /// The same public attribution as people.list. Owners can always read.
    pub readers: Vec<super::WorkspacePerson>,
    #[serde(skip)]
    #[schemars(skip)]
    pub pending_invite: bool,
}

/// Compute under the same snapshot as the review or the delivery. Include
/// current membership, agent grants and outstanding invitations in this workspace,
/// never the list of other rooms on a device, its name or its pairing code.
pub fn team_access(db: &Connection, ws: &str, actor: &Actor, now: Ms) -> Result<TeamAccess> {
    let readers = super::workspace_people(db, ws, actor)?;
    let mut reader_grants = Vec::with_capacity(readers.len());
    for p in &readers {
        let scope = super::agent_access::scope(db, &p.device_id, ws)?.map(|scope| scope.0);
        reader_grants.push((&p.device_id, p.role, scope));
    }
    reader_grants.sort_unstable_by_key(|p| p.0);
    let mut grants: Vec<_> = super::task_people::list(db, ws, actor)?.into_iter().map(|p| p.key).collect();
    grants.sort_unstable();
    let pending: Vec<_> = super::teams::pending(db, now)?
        .into_iter()
        .filter(|p| p.workspaces.as_ref().is_none_or(|v| v.iter().any(|id| id == ws)))
        .map(|p| p.id)
        .collect();
    let revision = super::hash(&serde_json::to_string(&(ws, reader_grants, grants, &pending))?);
    Ok(TeamAccess { revision, readers, pending_invite: !pending.is_empty() })
}

#[derive(Serialize, JsonSchema)]
struct ChatAudience {
    workspace_id: String,
    /// Owner devices can read every workspace, and are not counted here. Neither is this caller.
    other_devices: usize,
    pending_invite: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    review: Option<TeamAccess>,
}

struct Grants {
    readers: Vec<Option<Vec<String>>>,
    invites: Vec<Option<Vec<String>>>,
}

impl Grants {
    fn read(db: &Connection, now: Ms, caller: Option<&str>) -> Result<Self> {
        let mut devices = db.prepare(
            "SELECT workspaces FROM devices WHERE role!='owner' AND revoked_at IS NULL AND id IS NOT ?",
        )?;
        let readers = devices
            .query_map([caller], |r| {
                Ok(teammates::seen(r.get::<_, Option<String>>(0)?.as_deref()).workspaces)
            })?
            .collect::<chausar_kernel::rusqlite::Result<_>>()?;
        let invites = super::teams::pending(db, now)?.into_iter().map(|p| p.workspaces).collect();
        Ok(Self { readers, invites })
    }

    fn audience(&self, workspace_id: String) -> ChatAudience {
        let opens =
            |grant: &Option<Vec<String>>| grant.as_ref().is_none_or(|ids| ids.contains(&workspace_id));
        ChatAudience {
            other_devices: self.readers.iter().filter(|g| opens(g)).count(),
            pending_invite: self.invites.iter().any(opens),
            review: None,
            workspace_id,
        }
    }
}

/// Ask the same check used to redeem invitations. A withdrawn code,
/// an expired one, or a second device without its sponsor grants nothing.
fn shared(db: &Connection, ws: &str, now: Ms) -> Result<bool> {
    shared_with(db, ws, now, false)
}

fn shared_with(db: &Connection, ws: &str, now: Ms, include_owners: bool) -> Result<bool> {
    let mut q =
        db.prepare("SELECT workspaces,role FROM devices WHERE (?1 OR role!='owner') AND revoked_at IS NULL")?;
    let mut rows = q.query([include_owners])?;
    while let Some(row) = rows.next()? {
        if row.get::<_, String>(1)? == "owner"
            || teammates::seen(row.get::<_, Option<String>>(0)?.as_deref())
                .workspaces
                .is_none_or(|ids| ids.iter().any(|i| i == ws))
        {
            return Ok(true);
        }
    }
    let mut q = db.prepare(
        "SELECT code_hash FROM pairings WHERE (?2 OR role!='owner') AND used_at IS NULL AND expires_at>?1",
    )?;
    let mut rows = q.query((now, include_owners))?;
    while let Some(row) = rows.next()? {
        if let Some(invite) = super::invites::by_hash(db, &row.get::<_, String>(0)?, now)?
            && (invite.role == "owner"
                || teammates::seen(Some(&invite.workspaces))
                    .workspaces
                    .is_none_or(|ids| ids.iter().any(|i| i == ws)))
        {
            return Ok(true);
        }
    }
    Ok(false)
}

fn excerpt_audience(db: &Connection, ws: &str, now: Ms) -> Result<i64> {
    if shared_with(db, ws, now, true)? {
        return Err(Error::conflict(
            "Site excerpts can only be shared in a workspace without other devices or invitations.",
        ));
    }
    Ok(db.query_row(
        "SELECT coalesce(max(seq),0) FROM events
         WHERE topic='devices' OR (workspace_id=? AND topic IN ('holds','workspaces'))",
        [ws],
        |r| r.get(0),
    )?)
}

pub(super) fn register(s: &mut Setup) {
    s.provide(std::sync::Arc::new(chausar_kernel::kernel::SharedWorkspace(shared)));
    s.provide(std::sync::Arc::new(chausar_kernel::browser_excerpt::Audience(excerpt_audience)));
    s.ops.add(
        Op::read("people.audiences", "Check who can read workspace chats").ui_only(),
        |c: Ctx, i: AudienceCheck| async move {
            let ws = c.workspace()?;
            c.read(|db| {
                // A review includes only the current workspace. Never return
                // even a count for a workspace outside this device's grants.
                let snapshot = db.unchecked_transaction()?;
                let (scope, caller) = match &c.actor {
                    Actor::Person { device_id, .. } => (
                        teammates::theirs(&snapshot, device_id)?
                            .ok_or_else(chausar_kernel::people::nothing_here)?,
                        Some(device_id.as_str()),
                    ),
                    Actor::Owner => (Theirs::Every, None),
                    _ => return Err(chausar_kernel::people::nothing_here()),
                };
                let now = c.k.now();
                let grants = Grants::read(&snapshot, now, caller)?;
                let mut q = snapshot
                    .prepare("SELECT id FROM workspaces WHERE state='active' ORDER BY created_at,id")?;
                let ids = q
                    .query_map([], |r| r.get::<_, String>(0))?
                    .collect::<chausar_kernel::rusqlite::Result<Vec<_>>>()?;
                let mut out = vec![];
                for id in ids.into_iter().filter(|id| scope.contains(id) && (!i.for_post || id == ws)) {
                    let mut audience = grants.audience(id);
                    if i.for_post {
                        audience.review = Some(team_access(&snapshot, ws, &c.actor, now)?);
                    }
                    out.push(audience);
                }
                Ok(out)
            })
        },
    );
}

/// Check again after a possibly slow upload, under the write lock that guards file placement.
/// Draft uploads are opt-in only for confirmed owner-only workspaces with no outstanding code.
pub fn check_upload(
    tx: &Tx,
    admitted: &Admitted,
    ws: &str,
    owner_draft: bool,
    expected_access: Option<&str>,
) -> Result<()> {
    let denied = chausar_kernel::people::nothing_here;
    if let Some(id) = admitted.device.as_deref() {
        let role = match &admitted.actor {
            Actor::Owner => "owner",
            Actor::Person { device_id, role: chausar_kernel::Role::Member } if device_id == id => "member",
            _ => return Err(denied()),
        };
        if !tx
            .prepare_cached("SELECT 1 FROM devices WHERE id=? AND role=? AND revoked_at IS NULL")?
            .exists((id, role))?
            || !tx.member_can_write(id, ws)?
            || tx.agent_scope(id, ws)?.is_some()
        {
            return Err(denied());
        }
    } else if admitted.actor != Actor::Owner {
        return Err(denied());
    }
    if owner_draft {
        let access = Grants::read(tx, tx.now, None)?.audience(ws.to_string());
        if admitted.actor != Actor::Owner || access.other_devices != 0 || access.pending_invite {
            return Err(Error::new(Code::Denied, "Check workspace access before saving this attachment."));
        }
    }
    if let Some(expected) = expected_access
        && team_access(tx, ws, &admitted.actor, tx.now)?.revision != expected
    {
        return Err(Error::new(Code::NotAllowedNow, "Check workspace access before saving this attachment."));
    }
    Ok(())
}
