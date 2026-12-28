//! Replace a failed local launch with a reviewed, standalone executable. Keep the source path
//! only in the short-lived review. Never run an installer, runner or the old arguments.
mod package;

use super::*;
use chausar_kernel::{base, hold};
use std::time::Instant;

const LIFETIME: Ms = 300 * SECOND;

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct McpReviewProgram {
    id: String,
    path: String,
}

#[derive(Serialize, JsonSchema)]
struct McpProgramReview {
    review: String,
    sha256: String,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct McpInstallProgram {
    id: String,
    review: String,
    agreed: bool,
}

struct Review {
    workspace: String,
    revision: String,
    source: String,
    program: McpProgramReview,
    expires_at: Ms,
    deadline: Instant,
}

#[derive(Default)]
struct Reviews(Mutex<HashMap<String, Review>>);

fn changed() -> Error {
    Error::conflict("Review the tool server and its replacement program again.")
}

fn access(c: &Ctx) -> Result<Arc<Reviews>> {
    if !c.is_host_owner() || c.is_local_script() || c.is_optional_fetch() || c.approval().is_some() {
        return Err(Error::new(
            Code::Denied,
            "Only the owner on this computer can replace a tool server program.",
        ));
    }
    c.before_acting()?;
    c.k.ext::<Reviews>().ok_or_else(changed)
}

fn awake(db: &rusqlite::Connection, ws: &str) -> Result<()> {
    if base::workspace(db, ws)?.state != base::WorkspaceState::Active || hold::is_held(db, ws)? {
        return Err(changed());
    }
    Ok(())
}

// Recheck after hashing. A switch or a workspace hold may have landed during that read.
pub(crate) fn verify(c: &Ctx, server: &McpServer, place: &crate::mcp_place::Place) -> Result<()> {
    if !package::managed(&server.transport, place)? {
        return Ok(());
    }
    c.read(|db| {
        awake(db, &server.workspace_id)?;
        let current = get(db, &server.workspace_id, &server.id)?;
        current.ensure_enabled()?;
        if current.event_epoch != server.event_epoch {
            return Err(changed());
        }
        Ok(())
    })
}

fn snapshot(db: &rusqlite::Connection, ws: &str, id: &str) -> Result<(McpServer, String)> {
    let server = get(db, ws, id)?;
    server.ensure_enabled()?;
    awake(db, ws)?;
    if server.state != McpServerState::Failed
        || !matches!(server.transport, Transport::Stdio { .. })
        || server.offered.is_some()
        || server.account_of.is_some()
        || server.asking.is_some()
    {
        return Err(changed());
    }
    // Revoking then restoring access must not revive an open review.
    let seq: i64 = db.query_row(
        "SELECT COALESCE(MAX(seq),0) FROM events WHERE workspace_id=? AND
         (topic='holds' OR (topic='workspaces' AND kind='state') OR
          (topic='mcp_servers' AND (kind='policy_changed' OR entity_id=?)))",
        params![ws, id],
        |r| r.get(0),
    )?;
    let revision = crate::content_hash(&json!([server, server.event_epoch, seq]));
    Ok((server, revision))
}

async fn review(c: Ctx, i: McpReviewProgram) -> Result<McpProgramReview> {
    let reviews = access(&c)?;
    let ws = c.workspace()?;
    let (_, revision) = c.read(|db| snapshot(db, ws, &i.id))?;
    let source = i.path;
    let (source, sha256) =
        tokio::task::spawn_blocking(move || package::inspect(&source, None).map(|digest| (source, digest)))
            .await??;
    if c.read(|db| snapshot(db, ws, &i.id))?.1 != revision {
        return Err(changed());
    }
    let mut pending = reviews.0.lock().unwrap_or_else(|p| p.into_inner());
    let now = Instant::now();
    pending.retain(|_, r| r.deadline > now && r.expires_at > c.k.now());
    let review = new_id("review");
    pending.insert(
        i.id,
        Review {
            workspace: ws.into(),
            revision,
            source,
            program: McpProgramReview { review: review.clone(), sha256: sha256.clone() },
            expires_at: c.k.now() + LIFETIME,
            deadline: now + Duration::from_millis(LIFETIME as u64),
        },
    );
    Ok(McpProgramReview { review, sha256 })
}

async fn install(c: Ctx, i: McpInstallProgram) -> Result<McpServer> {
    let reviews = access(&c)?;
    let ws = c.workspace()?;
    let r = {
        let mut pending = reviews.0.lock().unwrap_or_else(|p| p.into_inner());
        let r = pending.get(&i.id).ok_or_else(changed)?;
        if !i.agreed || r.workspace != ws || i.review != r.program.review {
            return Err(changed());
        }
        pending.remove(&i.id).ok_or_else(changed)?
    };
    let current = |db: &rusqlite::Connection| -> Result<McpServer> {
        let (server, revision) = snapshot(db, ws, &i.id)?;
        if revision != r.revision || c.k.now() >= r.expires_at || Instant::now() >= r.deadline {
            return Err(changed());
        }
        Ok(server)
    };
    c.read(current)?;
    let root = c.k.home().dir("programs")?;
    let mut copy =
        tokio::task::spawn_blocking(move || package::stage(&root, &r.source, &r.program.sha256)).await??;
    let h = hub(&c)?;
    let installed = {
        let mut running = h.mcp.running.lock().await;
        c.before_acting()?;
        let installed = c.write(|tx| {
            let server = current(tx)?;
            let Transport::Stdio { env, .. } = &server.transport else { return Err(changed()) };
            let transport =
                Transport::Stdio { command: copy.command()?, args: vec![], cwd: None, env: env.clone() };
            check_transport(&transport)?;
            decisions::dismiss(tx, &server)?;
            // A new installation cannot inherit a tool grant or an effect classification. Keep
            // the previous secret destination so the ordinary handover check still runs.
            let selection = selection::McpSelection { version: new_id("sel"), tools: vec![] };
            tx.execute(
                "UPDATE mcp_servers SET transport=?, tools='[]', effects='{}', selection=?,
                 last_error=NULL, updated_at=? WHERE id=?",
                params![serde_json::to_string(&transport)?, serde_json::to_string(&selection)?, tx.now, i.id],
            )?;
            tx.emit(NewEvent::new(ws, "mcp_servers", "updated", &i.id, json!({"program_replaced":true})))?;
            get(tx, ws, &i.id)
        })?;
        copy.keep();
        running.retain(|key, _| key.server != i.id);
        h.mcp.clear_output(&i.id);
        h.mcp.retry_now(&i.id);
        installed
    };
    // Bind the retry to this epoch, even if another repair wins the next connection lock.
    let client = h.mcp.client(&c, &installed).await?;
    discover(&c, &h, &installed, &client).await
}

pub(super) fn register(s: &mut Setup) {
    s.provide(Arc::new(Reviews::default()));
    s.ops.add(
        Op::read("mcp.review_program", "Review a local replacement for a failed MCP server")
            .ui_only()
            .owner_only()
            .discover_when(Ctx::is_host_owner),
        review,
    );
    s.ops.add(
        Op::new(Effect::Admin, "mcp.install_program", "Install and check a reviewed local MCP program")
            .ui_only()
            .owner_only()
            .discover_when(Ctx::is_host_owner)
            .timeout(90),
        install,
    );
}
