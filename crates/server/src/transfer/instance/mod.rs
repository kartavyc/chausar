//! Copy selected profiles from a server into one existing workspace. Unlike workspace
//! restoration this never imports database rows, identities, permissions or running work.

pub(super) mod archive;
mod collect;
mod guidance;
mod routines;

use routines::InstanceRoutine;
pub use routines::{InstanceRoutines, InstanceSchedule, PortableRoutine};

use archive::{LANGUAGE, MAX_BYTES, Manifest};
pub use archive::{Profile, Skill, TextFile};
use chausar_kernel::rusqlite::{Connection, OptionalExtension, params};
use chausar_kernel::{Actor, Code, Ctx, Effect, Error, Op, Result, Setup, Tx, base, hold, new_id};
use guidance::InstanceGuidance;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::json;
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::io::{Read, Write};
use std::sync::Arc;

type AddAgent = fn(&Tx, &str, &Profile, Vec<String>) -> Result<(String, String)>;

/// Supplied by agents, which depends on server. Everything here runs inside the caller's transaction.
pub struct InstanceAgents {
    pub safe: fn(&str) -> bool,
    /// The fresh local ID and the collision-free display name, respectively.
    pub add_agent: AddAgent,
    pub add_skill: fn(&Tx, &str, &Skill) -> Result<(String, String)>,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct InstanceExport {
    /// Include eligible repeating prompts for review. Off by default.
    #[serde(default)]
    include_routines: bool,
    /// Browser language only, including for older clients.
    include_settings: bool,
    /// Separately opt in to server instructions and reply style.
    #[serde(default)]
    include_guidance: bool,
    /// Separately opt in to the default for new messages during a reply.
    #[serde(default)]
    include_delivery: bool,
}

#[derive(Serialize, JsonSchema)]
struct InstanceExported {
    name: String,
    url: String,
    size: usize,
    agents: usize,
    skills: usize,
    settings: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    server_guidance: Option<InstanceGuidance>,
    #[serde(skip_serializing_if = "Option::is_none")]
    join_reply: Option<bool>,
    skipped: u32,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    routines: Vec<InstanceRoutine>,
    #[serde(skip_serializing_if = "Option::is_none")]
    skipped_routines: Option<u32>,
}

#[derive(Serialize, JsonSchema)]
struct InstanceAgent {
    business: Option<String>,
    description: String,
    instructions: String,
    personality: String,
    key: String,
    name: String,
    role: String,
    skills: Vec<String>,
}

#[derive(Serialize, JsonSchema)]
struct InstancePreview {
    /// The last successful import of these exact bytes into this destination.
    #[serde(skip_serializing_if = "Option::is_none")]
    previous: Option<InstanceApplied>,
    seen: String,
    guidance_blocked: bool,
    #[serde(default)]
    delivery_blocked: bool,
    agents: Vec<InstanceAgent>,
    skills: Vec<String>,
    settings: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    server_guidance: Option<InstanceGuidance>,
    #[serde(skip_serializing_if = "Option::is_none")]
    join_reply: Option<bool>,
    skipped: u32,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    routines: Vec<InstanceRoutine>,
    #[serde(skip_serializing_if = "Option::is_none")]
    skipped_routines: Option<u32>,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct InstanceApply {
    /// Only after reviewing the previous result for these bytes in this workspace.
    #[serde(default)]
    repeat: bool,
    file_id: String,
    seen: String,
    keys: Vec<String>,
    /// Select each routine separately, together with the agent it will ask.
    #[serde(default)]
    routine_keys: Vec<String>,
    /// Browser language only, including for older clients.
    include_settings: bool,
    /// Separately opt in to server instructions and reply style.
    #[serde(default)]
    include_guidance: bool,
    /// Separately opt in to the default for new messages during a reply.
    #[serde(default)]
    include_delivery: bool,
}

#[derive(Serialize, Deserialize, JsonSchema, Default)]
struct InstanceApplied {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    routines: Vec<String>,
    agents: Vec<String>,
    skills: Vec<String>,
    settings: Vec<String>,
}

fn bad_file() -> Error {
    Error::invalid("Choose a complete Chausar server transfer ZIP without private or unsupported data.")
}

fn stale() -> Error {
    Error::conflict("This transfer changed or expired. Open the ZIP again.")
}

pub(super) fn current_owner(db: &Connection, device: &str) -> Result<bool> {
    Ok(device.is_empty()
        || db.query_row(
            "SELECT EXISTS(SELECT 1 FROM devices WHERE id=? AND role='owner' AND revoked_at IS NULL)",
            [device],
            |r| r.get::<_, bool>(0),
        )?)
}

pub(super) fn owner(c: &Ctx, db: &Connection) -> Result<()> {
    if c.actor != Actor::Owner
        || c.approval().is_some()
        || c.is_local_script()
        || c.model_request().is_some()
        || c.desktop_question().is_some()
        || (c.is_paired() && c.authenticated_device().is_none())
        || !current_owner(db, c.authenticated_device().unwrap_or_default())?
    {
        return Err(Error::new(Code::Denied, "Only the server owner can transfer agents and settings."));
    }
    Ok(())
}

fn bridge(c: &Ctx) -> Result<Arc<InstanceAgents>> {
    c.read(|db| owner(c, db))?;
    c.k.ext::<InstanceAgents>().ok_or_else(|| Error::unavailable("This server cannot transfer agents."))
}

fn export(c: Ctx, input: InstanceExport) -> Result<InstanceExported> {
    let bridge = bridge(&c)?;
    super::tidy(&c.k)?;
    let manifest = c.read(|db| {
        let snapshot = db.unchecked_transaction()?;
        owner(&c, &snapshot)?;
        collect::collect(&snapshot, &bridge, &input, c.k.ext::<InstanceRoutines>().as_deref(), c.k.now())
    })?;
    let bytes = manifest.encode()?;
    let id = new_id("xfr");
    let path = super::path_of(&c.k, &id)?;
    let mut options = std::fs::OpenOptions::new();
    options.create_new(true).write(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options.open(&path)?;
    let publish = || -> Result<String> {
        file.write_all(&bytes)?;
        file.sync_all()?;
        drop(file);
        c.write(|tx| {
            owner(&c, tx)?;
            let tag = format!("instance:{}", c.authenticated_device().unwrap_or_default());
            tx.execute(
                "INSERT INTO transfer_files(id,direction,name,size,done,created_at,expires_at)
                 VALUES(?,'out',?,?,1,?,?)",
                params![id, tag, bytes.len() as i64, tx.now, tx.now + 300_000],
            )?;
            super::out_token(tx, &id)
        })
    };
    let token = publish().inspect_err(|_| {
        let _ = std::fs::remove_file(&path);
    })?;
    Ok(InstanceExported {
        name: "chausar-transfer.zip".into(),
        url: format!("/transfer/out/{token}"),
        size: bytes.len(),
        agents: manifest.agents.len(),
        skills: manifest.skills.len(),
        settings: manifest.settings(),
        routines: manifest.review_routines(),
        skipped_routines: manifest.skipped_routines,
        server_guidance: manifest.server_guidance,
        join_reply: manifest.join_reply,
        skipped: manifest.skipped,
    })
}

fn upload(c: &Ctx, db: &Connection, id: &str) -> Result<usize> {
    owner(c, db)?;
    let ws = c.workspace()?;
    if base::workspace(db, ws)?.state != base::WorkspaceState::Active || hold::is_held(db, ws)? {
        return Err(stale());
    }
    let tag = super::http::upload_name(c.authenticated_device());
    let size: Option<i64> = db
        .query_row(
            "SELECT size FROM transfer_files WHERE id=? AND direction='in' AND done=1 AND expires_at>?
         AND (name=? OR (name='file' AND ? IS NULL))",
            params![id, c.k.now(), tag, c.authenticated_device()],
            |r| r.get(0),
        )
        .optional()?;
    match size {
        Some(n) if (1..=MAX_BYTES as i64).contains(&n) => Ok(n as usize),
        Some(_) => Err(archive::too_large()),
        None => Err(stale()),
    }
}

struct Received {
    doc: Manifest,
    hash: String,
    size: usize,
}

impl Received {
    fn load(c: &Ctx, bridge: &InstanceAgents, id: &str) -> Result<Self> {
        let size = c.read(|db| upload(c, db, id))?;
        let path = super::path_of(&c.k, id)?;
        if !path.symlink_metadata().is_ok_and(|m| m.is_file() && m.len() == size as u64) {
            return Err(stale());
        }
        let mut bytes = Vec::new();
        std::fs::File::open(path)?.take(size as u64 + 1).read_to_end(&mut bytes)?;
        if bytes.len() != size {
            return Err(stale());
        }
        let doc = Manifest::decode(&bytes, bridge, c.k.ext::<InstanceRoutines>().as_deref(), c.k.now())?;
        let hash = hex::encode(Sha256::digest(&bytes));
        Ok(Self { doc, hash, size })
    }

    // Re-evaluate the destination under the write lock. Never use a cached list of grants,
    // imported IDs or a previously empty setting as authority to write.
    fn review(&self, c: &Ctx, db: &Connection, id: &str) -> Result<InstancePreview> {
        if upload(c, db, id)? != self.size {
            return Err(stale());
        }
        let skip = self.doc.browser_language.is_some() && base::setting(db, LANGUAGE)?.is_some();
        let delivery_blocked =
            self.doc.join_reply.is_some() && base::setting(db, base::CHAT_DELIVERY)?.is_some();
        let saved = if self.doc.server_guidance.is_some() { guidance::read(db)? } else { None };
        let guidance_blocked = saved.as_ref().is_some_and(|g| !g.shared.blank());
        let previous: Option<(String, InstanceApplied)> = db.query_row(
            "SELECT bundle_id, counts FROM transfers WHERE direction='instance' AND workspace_id=? AND source=?
             ORDER BY rowid DESC LIMIT 1",
            params![c.workspace()?, self.hash],
            |r| Ok((r.get(0)?, chausar_kernel::json_col(r, "counts")?)),
        ).optional()?;
        let bound = serde_json::to_vec(&(
            &previous,
            id,
            &self.hash,
            c.workspace()?,
            base::workspace(db, c.workspace()?)?.name,
            super::team::scope(c, db)?,
            c.authenticated_device(),
            skip,
            guidance_blocked,
            delivery_blocked,
            saved.map(|g| g.revision),
        ))?;
        let agents = self
            .doc
            .agents
            .iter()
            .enumerate()
            .map(|(i, a)| InstanceAgent {
                key: i.to_string(),
                business: a.business.clone(),
                description: a.description.clone(),
                instructions: a.instructions.clone(),
                personality: a.personality.clone(),
                name: a.name.clone(),
                role: a.role.clone(),
                skills: a.skills.iter().map(|&j| self.doc.skills[usize::from(j)].name.clone()).collect(),
            })
            .collect();
        Ok(InstancePreview {
            previous: previous.map(|(_, added)| added),
            seen: hex::encode(Sha256::digest(bound)),
            agents,
            skills: self.doc.skills.iter().map(|s| s.name.clone()).collect(),
            settings: if skip { vec![] } else { self.doc.settings() },
            routines: self.doc.review_routines(),
            skipped_routines: self.doc.skipped_routines,
            server_guidance: self.doc.server_guidance.clone(),
            guidance_blocked,
            delivery_blocked,
            join_reply: self.doc.join_reply.filter(|_| !delivery_blocked),
            skipped: self.doc.skipped
                + u32::from(skip)
                + u32::from(guidance_blocked)
                + u32::from(delivery_blocked),
        })
    }
}

fn apply(c: Ctx, input: InstanceApply) -> Result<InstanceApplied> {
    let bridge = bridge(&c)?;
    let ws = c.workspace()?;
    let id = &input.file_id;
    let received = Received::load(&c, &bridge, id)?;
    if input.keys.len() > received.doc.agents.len() || input.routine_keys.len() > received.doc.routines.len()
    {
        return Err(stale());
    }
    let keys: BTreeSet<_> = input.keys.iter().collect();
    let routines: BTreeSet<_> = input.routine_keys.iter().collect();
    if keys.len() != input.keys.len() || routines.len() != input.routine_keys.len() {
        return Err(stale());
    }
    let result = c.write(|tx| {
        let preview = received.review(&c, tx, id)?;
        if input.seen != preview.seen
            || input.repeat != preview.previous.is_some()
            || keys.iter().any(|k| !preview.agents.iter().any(|a| &a.key == *k))
        {
            return Err(stale());
        }
        let selected = preview
            .routines
            .iter()
            .zip(&received.doc.routines)
            .filter(|(item, _)| routines.contains(&item.key))
            .collect::<Vec<_>>();
        if selected.len() != routines.len()
            || selected.iter().any(|(item, _)| !keys.contains(&item.agent_key))
        {
            return Err(stale());
        }
        let mut result = InstanceApplied::default();
        if input.include_guidance {
            let guidance =
                preview.server_guidance.as_ref().filter(|_| !preview.guidance_blocked).ok_or_else(stale)?;
            guidance.add(tx)?;
            result.settings.push(base::SERVER_GUIDANCE.into());
        }
        if input.include_delivery {
            let join = preview.join_reply.ok_or_else(stale)?;
            base::set_setting(tx, base::CHAT_DELIVERY, &json!({"join":join,"revision":new_id("delivery")}))?;
            result.settings.push(base::CHAT_DELIVERY.into());
        }
        let mut made = BTreeMap::new();
        let mut imported = BTreeMap::new();
        for (agent, item) in received.doc.agents.iter().zip(&preview.agents) {
            if !keys.contains(&item.key) {
                continue;
            }
            let mut assigned = Vec::new();
            for &i in &agent.skills {
                let skill = match made.entry(i) {
                    std::collections::btree_map::Entry::Occupied(e) => e.into_mut(),
                    std::collections::btree_map::Entry::Vacant(e) => {
                        let (id, name) = (bridge.add_skill)(tx, ws, &received.doc.skills[usize::from(i)])?;
                        result.skills.push(name);
                        e.insert(id)
                    }
                };
                assigned.push(skill.clone());
            }
            let (local, name) = (bridge.add_agent)(tx, ws, agent, assigned)?;
            imported.insert(&item.key, local);
            result.agents.push(name);
        }
        for (item, routine) in selected {
            let local = imported.get(&item.agent_key).ok_or_else(stale)?;
            let workflows = c.k.ext::<InstanceRoutines>().ok_or_else(stale)?;
            (workflows.add_paused)(tx, ws, local, routine)?;
            result.routines.push(item.title.clone());
        }
        if input.include_settings && !preview.settings.is_empty() {
            base::set_setting(tx, LANGUAGE, &json!(received.doc.browser_language))?;
            result.settings.extend(preview.settings);
        }
        if result.agents.is_empty() && result.settings.is_empty() {
            return Err(Error::invalid("Select an agent or a new setting to import."));
        }
        // A lost reply can be recovered by reopening the ZIP, even after restart.
        // A concurrent preview of a second upload is invalidated by this same receipt.
        tx.execute(
            "INSERT INTO transfers(bundle_id,direction,workspace_id,source,counts,at)
             VALUES(?,'instance',?,?,?,?)",
            params![id, ws, received.hash, serde_json::to_string(&result)?, tx.now],
        )?;
        tx.execute("DELETE FROM transfer_files WHERE id=?", [id])?;
        Ok(result)
    })?;
    if let Ok(path) = super::path_of(&c.k, id) {
        let _ = std::fs::remove_file(path);
    }
    Ok(result)
}

pub(super) fn register(s: &mut Setup) {
    s.ops.add(
        Op::new(Effect::Admin, "transfer.instance_export", "Export server agents and settings")
            .ui_only()
            .owner_only(),
        |c: Ctx, i: InstanceExport| async move {
            tokio::task::spawn_blocking(move || export(c, i)).await.map_err(Error::internal)?
        },
    );
    s.ops.add(
        Op::read("transfer.instance_preview", "Review a server transfer").ui_only().owner_only(),
        |c: Ctx, i: super::FileInput| async move {
            tokio::task::spawn_blocking(move || {
                let bridge = bridge(&c)?;
                let received = Received::load(&c, &bridge, &i.file_id)?;
                c.read(|db| {
                    let snapshot = db.unchecked_transaction()?;
                    received.review(&c, &snapshot, &i.file_id)
                })
            })
            .await
            .map_err(Error::internal)?
        },
    );
    s.ops.add(
        Op::new(Effect::Admin, "transfer.instance_apply", "Import paused agents and new settings")
            .ui_only()
            .owner_only(),
        |c: Ctx, i: InstanceApply| async move {
            tokio::task::spawn_blocking(move || apply(c, i)).await.map_err(Error::internal)?
        },
    );
}
