//! Chat visibility follows workspace access. A workspace name or a personal label says nothing
//! about the current readers, and an outstanding invitation can admit a reader at any time.
use crate::{Admitted, teammates};
use chausar_kernel::rusqlite::Connection;
use chausar_kernel::{Actor, Code, Ctx, Empty, Error, Ms, Op, Result, Setup, Theirs, Tx};
use schemars::JsonSchema;
use serde::Serialize;

#[derive(Serialize, JsonSchema)]
struct ChatAudience {
    workspace_id: String,
    /// Owner devices can read every workspace, and are not counted here. Neither is this caller.
    other_devices: usize,
    pending_invite: bool,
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
            workspace_id,
        }
    }
}

/// Ask the same check used to redeem invitations. A withdrawn code,
/// an expired one, or a second device without its sponsor grants nothing.
fn shared(db: &Connection, ws: &str, now: Ms) -> Result<bool> {
    let mut q = db.prepare("SELECT workspaces FROM devices WHERE role!='owner' AND revoked_at IS NULL")?;
    let mut rows = q.query([])?;
    while let Some(row) = rows.next()? {
        if teammates::seen(row.get::<_, Option<String>>(0)?.as_deref())
            .workspaces
            .is_none_or(|ids| ids.iter().any(|i| i == ws))
        {
            return Ok(true);
        }
    }
    let mut q = db
        .prepare("SELECT code_hash FROM pairings WHERE role!='owner' AND used_at IS NULL AND expires_at>?")?;
    let mut rows = q.query([now])?;
    while let Some(row) = rows.next()? {
        if let Some(invite) = super::invites::by_hash(db, &row.get::<_, String>(0)?, now)?
            && teammates::seen(Some(&invite.workspaces))
                .workspaces
                .is_none_or(|ids| ids.iter().any(|i| i == ws))
        {
            return Ok(true);
        }
    }
    Ok(false)
}

pub(super) fn register(s: &mut Setup) {
    s.provide(std::sync::Arc::new(chausar_kernel::kernel::SharedWorkspace(shared)));
    s.ops.add(
        Op::read("people.audiences", "Check who can read workspace chats").ui_only(),
        |c: Ctx, _: Empty| async move {
            c.workspace()?;
            c.read(|db| {
                // Get the caller's grants and the audience in one snapshot. Return neither names
                // nor codes, and never even a count for a workspace outside this device's grants.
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
                let grants = Grants::read(&snapshot, c.k.now(), caller)?;
                let mut q = snapshot
                    .prepare("SELECT id FROM workspaces WHERE state='active' ORDER BY created_at,id")?;
                let ids = q
                    .query_map([], |r| r.get::<_, String>(0))?
                    .collect::<chausar_kernel::rusqlite::Result<Vec<_>>>()?;
                Ok(ids
                    .into_iter()
                    .filter(|id| scope.contains(id))
                    .map(|id| grants.audience(id))
                    .collect::<Vec<_>>())
            })
        },
    );
}

/// Check again after a possibly slow upload, under the write lock that guards file placement.
/// Draft uploads are opt-in only for confirmed owner-only workspaces with no outstanding code.
pub fn check_upload(tx: &Tx, admitted: &Admitted, ws: &str, owner_draft: bool) -> Result<()> {
    if let Some(id) = admitted.device.as_deref()
        && !tx.member_can_write(id, ws)?
    {
        return Err(chausar_kernel::people::nothing_here());
    }
    if owner_draft {
        let still_owner = matches!(admitted.actor, Actor::Owner)
            && match admitted.device.as_deref() {
                None => true,
                Some(id) => tx.query_row(
                    "SELECT EXISTS(SELECT 1 FROM devices WHERE id=? AND role='owner' AND revoked_at IS NULL)",
                    [id],
                    |r| r.get::<_, bool>(0),
                )?,
            };
        let access = Grants::read(tx, tx.now, None)?.audience(ws.to_string());
        if !still_owner || access.other_devices != 0 || access.pending_invite {
            return Err(Error::new(Code::Denied, "Check workspace access before saving this attachment."));
        }
    }
    Ok(())
}
