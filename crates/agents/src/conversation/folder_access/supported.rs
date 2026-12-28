use super::{
    DISCOVER, LIST, ListProjectFolder, ProjectFileText, ProjectFolder, ProjectFolders, ProjectListing, READ,
    ReadProjectFile, unavailable,
};
use crate::agent::{self, AgentState};
use crate::conversation::folders::{Root, recorded_roots, roots};
use crate::{access, only, run};
use chausar_kernel::{Actor, Ctx, Result, Role, Tx, hold, policy};
use rusqlite::{OptionalExtension, params};
use tokio::sync::Semaphore;

#[path = "disk.rs"]
mod disk;

pub(super) fn can_open(root: &Root) -> bool {
    disk::open_root(root).is_ok()
}

const MAX_ROOTS: usize = 8;
static DISK_READS: Semaphore = Semaphore::const_new(8);

struct Grant {
    channel: String,
    turn: u32,
    roots: Vec<Root>,
}

impl Grant {
    fn matches(&self, current: &Self) -> bool {
        self.turn == current.turn && self.channel == current.channel && self.same_roots(&current.roots)
    }

    fn same_roots(&self, roots: &[Root]) -> bool {
        self.roots.len() == roots.len()
            && self.roots.iter().zip(roots).all(|(a, b)| {
                a.id == b.id && a.name == b.name && a.path == b.path && a.dev == b.dev && a.ino == b.ino
            })
    }

    fn root(&self, id: &str) -> Result<&Root> {
        self.roots.iter().find(|root| root.id == id).ok_or_else(unavailable)
    }
}

pub(super) fn available(c: &Ctx, tool: Option<&str>) -> bool {
    grant(c, tool, false).is_ok_and(|grant| !grant.roots.is_empty())
}

pub(super) fn delivery_check(
    c: &Ctx,
    tool: &str,
) -> Result<impl FnOnce() -> Result<()> + Send + 'static + use<>> {
    if !super::is_tool(tool) {
        return Err(unavailable());
    }
    let prior = grant(c, Some(tool), false)?;
    let c = c.clone();
    let tool = tool.to_owned();
    Ok(move || recheck(&prior, &c, &tool))
}

fn recheck(prior: &Grant, c: &Ctx, tool: &str) -> Result<()> {
    if !prior.matches(&grant(c, Some(tool), true)?) || c.cancel.is_cancelled() {
        return Err(unavailable());
    }
    Ok(())
}

fn grant(c: &Ctx, tool: Option<&str>, final_policy: bool) -> Result<Grant> {
    let Actor::Agent { agent_id, run_id } = &c.actor else { return Err(unavailable()) };
    if c.approval().is_some()
        || c.model_request().is_some()
        || c.cancel.is_cancelled()
        || c.k.stopping().is_cancelled()
    {
        return Err(unavailable());
    }
    let ws = c.workspace().map_err(|_| unavailable())?;
    // Access checks and folder rows must describe the same SQLite snapshot. Drop it before disk I/O.
    c.write(|tx| {
        if hold::is_held(tx, ws)? {
            return Err(unavailable());
        }
        if final_policy && let Some(tool) = tool && !policy::unrestricted_read(c, tx, tool)? {
            return Err(unavailable());
        }
        let channel: String = tx
            .prepare_cached(
                "SELECT p.id FROM runs r
                 JOIN workspaces w ON w.id=r.workspace_id AND w.state='active'
                 JOIN conversations c ON c.id=r.conversation_id AND c.workspace_id=r.workspace_id
                 JOIN conversations p ON p.id=coalesce(c.channel_id,c.id) AND p.workspace_id=r.workspace_id
                 JOIN conversation_agents a ON a.conversation_id=p.id AND a.agent_id=r.agent_id
                 WHERE r.id=?1 AND r.workspace_id=?2 AND r.agent_id=?3
                   AND r.kind='chat' AND r.parent_run_id IS NULL AND r.root_run_id=r.id
                   AND r.state='working' AND r.turn_open=1 AND r.turn>0
                   AND c.kind='group' AND c.state='open' AND c.parent_id IS NULL AND c.origin<>'history_import'
                   AND p.kind='group' AND p.state='open' AND p.parent_id IS NULL AND p.channel_id IS NULL
                   AND p.origin<>'history_import'",
            )?
            .query_row(params![run_id, ws, agent_id], |row| row.get(0))
            .optional()?
            .ok_or_else(unavailable)?;
        let run = run::get(tx, run_id)?;
        let agent = agent::in_workspace(tx, ws, agent_id)?;
        let allowed_tool = |name| {
            only::within(run.tools.as_deref(), name)
                && (agent.profile.tools.is_empty() || only::within(Some(&agent.profile.tools), name))
        };
        if agent.state != AgentState::Active
            || !tool.map_or_else(|| [DISCOVER, LIST, READ].into_iter().any(allowed_tool), allowed_tool)
            || crate::queue::request::restricted(tx, run_id)?
            || !requester_is_current(tx, &run)?
        {
            return Err(unavailable());
        }
        let roots = recorded_roots(tx, ws, &channel)?;
        if roots.len() > MAX_ROOTS {
            return Err(unavailable());
        }
        Ok(Grant { channel, turn: run.turn, roots })
    })
    .map_err(|_| unavailable())
}

// Do not let a disconnected volume disable the other shared folders. Planned
// and delivered reads must still refer to the original, unchanged grant.
fn disk_grant(c: &Ctx, prior: &Grant, requested: Option<&str>) -> Result<Grant> {
    let ws = c.workspace().map_err(|_| unavailable())?;
    c.read(|db| {
        let tx = db.unchecked_transaction()?;
        let visible = roots(&tx, ws, &prior.channel, requested)?;
        for root in &visible {
            let saved = prior.root(&root.id)?;
            if root.path != saved.path
                || root.dev != saved.dev
                || root.ino != saved.ino
                || root.name != saved.name
            {
                return Err(unavailable());
            }
        }
        Ok(Grant { channel: prior.channel.clone(), turn: prior.turn, roots: visible })
    })
    .map_err(|_| unavailable())
}

fn requester_is_current(tx: &Tx, run: &run::Run) -> Result<bool> {
    let (sender, device) = match &run.actor {
        Actor::Owner => ("owner", None),
        Actor::Person { device_id, role: Role::Member } => ("person", Some(device_id.as_str())),
        _ => return Ok(false),
    };
    // The saved request must be a message in this room. A run's destination alone does not
    // distinguish a reply from tool calls, handoffs or background work that targets the room.
    let original = tx.prepare_cached(
        "SELECT 1 FROM run_inputs i JOIN messages m ON m.id=i.ref
         WHERE i.run_id=?1 AND i.kind='message' AND i.turn IS NOT NULL
           AND m.workspace_id=?2 AND m.conversation_id=?3 AND m.state='complete'
           AND m.sender=?4 AND m.device_id IS ?5
           AND i.id=(SELECT min(first.id) FROM run_inputs first WHERE first.run_id=i.run_id AND first.kind='message')",
    )?
    .exists(params![run.id, run.workspace_id, run.conversation_id, sender, device])?;
    if !original || !crate::queue::owner_origin::inputs_are_current(tx, run)? {
        return Ok(false);
    }
    let people = access::of_run(tx, &run.id)?;
    if let Some(device) = device
        && !people.iter().any(|id| id == device)
    {
        return Ok(false);
    }
    for device in &people {
        if !tx.member_can_write(device, &run.workspace_id)? {
            return Ok(false);
        }
    }
    access::run_is_allowed(tx, run)
}

fn folder_id(id: &str) -> Result<()> {
    if id.is_empty()
        || id.len() > 96
        || !id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
    {
        return Err(unavailable());
    }
    Ok(())
}

async fn with_grant<T: Send + 'static>(
    c: Ctx,
    tool: &'static str,
    requested: Option<String>,
    work: impl FnOnce(&Grant) -> Result<T> + Send + 'static,
) -> Result<T> {
    let slot = DISK_READS.try_acquire().map_err(|_| unavailable())?;
    let prior = grant(&c, Some(tool), false)?;
    let disk_ctx = c.clone();
    let (prior, output) = tokio::task::spawn_blocking(move || {
        let _slot = slot;
        let visible = disk_grant(&disk_ctx, &prior, requested.as_deref())?;
        let output = work(&visible)?;
        if !visible.matches(&disk_grant(&disk_ctx, &prior, requested.as_deref())?) {
            return Err(unavailable());
        }
        Ok::<_, chausar_kernel::Error>((prior, output))
    })
    .await
    .map_err(|_| unavailable())??;
    // A folder can be removed, a member revoked or a run stopped during the disk read.
    recheck(&prior, &c, tool)?;
    Ok(output)
}

pub(super) async fn discover(c: Ctx) -> Result<ProjectFolders> {
    with_grant(c, DISCOVER, None, |grant| {
        let folders = grant
            .roots
            .iter()
            .filter(|root| folder_id(&root.id).is_ok())
            .map(|root| ProjectFolder { id: root.id.clone(), name: root.name.clone() })
            .collect();
        Ok(ProjectFolders { folders, untrusted: true })
    })
    .await
}

pub(super) async fn list(c: Ctx, i: ListProjectFolder) -> Result<ProjectListing> {
    folder_id(&i.folder_id)?;
    disk::check_path(&i.path, true)?;
    with_grant(c, LIST, Some(i.folder_id.clone()), move |grant| {
        disk::list(grant.root(&i.folder_id)?, &i.path)
    })
    .await
}

pub(super) async fn read(c: Ctx, i: ReadProjectFile) -> Result<ProjectFileText> {
    folder_id(&i.folder_id)?;
    disk::check_path(&i.path, false)?;
    with_grant(c, READ, Some(i.folder_id.clone()), move |grant| {
        disk::read(grant.root(&i.folder_id)?, &i.path)
    })
    .await
}
