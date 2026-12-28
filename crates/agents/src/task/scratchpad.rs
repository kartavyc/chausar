//! One shared pad per workspace and one private pad per continuous task grant.
//! No task, model context, event or device-local notebook is involved.
use chausar_kernel::base::{WorkspaceState, workspace};
use chausar_kernel::kernel::TaskPeople;
use chausar_kernel::people::{ids_in, nothing_here};
use chausar_kernel::{Actor, Ctx, Error, Event, Kernel, Op, Result, Setup, Subscriber, Tx};
use chausar_server::devices::{hash, workspace_reader};
use rusqlite::{Connection, OptionalExtension, params};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
enum ScratchpadScope {
    Shared,
    Private,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct ReadScratchpad {
    scope: ScratchpadScope,
}

#[derive(Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Scratchpad {
    scope: ScratchpadScope,
    revision: String,
    text: String,
}

fn reader(c: &Ctx, db: &Connection, ws: &str) -> Result<Option<String>> {
    if c.model_request().is_some()
        || c.approval().is_some()
        || workspace(db, ws)?.state != WorkspaceState::Active
    {
        return Err(nothing_here());
    }
    match &c.actor {
        Actor::Owner if c.is_host_owner() || c.authenticated_device().is_some() => {}
        Actor::Person { device_id, .. } if c.authenticated_device().is_none_or(|id| id == device_id) => {}
        _ => return Err(nothing_here()),
    }
    workspace_reader(c, db, ws)
}

fn current(db: &Connection, ws: &str, scope: ScratchpadScope, reader: Option<&str>) -> Result<Scratchpad> {
    let row = |r: &rusqlite::Row<'_>| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?));
    let (text, version) = match scope {
        ScratchpadScope::Shared => {
            db.query_row("SELECT text,revision FROM task_scratchpads WHERE workspace_id=?", [ws], row)
        }
        ScratchpadScope::Private => db.query_row(
            "SELECT text,revision FROM task_private_scratchpads WHERE workspace_id=? AND reader=?",
            [ws, reader.ok_or_else(nothing_here)?],
            row,
        ),
    }
    .optional()?
    .unwrap_or_default();
    // Bind even an empty editor to its audience and grant. A privacy scrub changes
    // the text in place, so it too invalidates a draft containing the old words.
    let revision = hash(&serde_json::to_string(&("scratchpad", ws, scope, reader, version, &text))?);
    Ok(Scratchpad { scope, revision, text })
}

fn save(c: &Ctx, change: Scratchpad) -> Result<Scratchpad> {
    let ws = c.workspace()?;
    if change.text.encode_utf16().count() > 4_000 {
        return Err(Error::invalid("Keep the scratchpad within 4,000 characters."));
    }
    if !crate::redact::safe_to_share(&change.text)
        || change.text.chars().any(|ch| ch.is_control() && !matches!(ch, '\t' | '\n' | '\r'))
    {
        return Err(Error::invalid("Use plain text without hidden controls, passwords or keys."));
    }
    // The workspace door masks foreign record IDs. Never store those substitutions
    // as a person's words or make the entire shared pad unreadable to a peer.
    if !ids_in(&change.text).is_empty() {
        return Err(Error::invalid("Remove internal record IDs from the scratchpad."));
    }
    c.write(|tx| {
        let reader = reader(c, tx, ws)?.ok_or_else(nothing_here)?;
        let before = current(tx, ws, change.scope, Some(&reader))?;
        if before.revision != change.revision {
            return Err(Error::conflict("This scratchpad changed. Review the latest text before saving."));
        }
        if before.text == change.text {
            return Ok(before);
        }
        // Retain a new revision on clear so an old window cannot restore deleted text.
        let version = uuid::Uuid::new_v4().simple().to_string();
        match change.scope {
            ScratchpadScope::Shared => tx.execute(
                "INSERT INTO task_scratchpads(workspace_id,text,revision) VALUES(?,?,?)
                 ON CONFLICT(workspace_id) DO UPDATE SET text=excluded.text,revision=excluded.revision",
                params![ws, change.text, version],
            )?,
            ScratchpadScope::Private => tx.execute(
                "INSERT INTO task_private_scratchpads(workspace_id,reader,text,revision) VALUES(?,?,?,?)
                 ON CONFLICT(workspace_id,reader) DO UPDATE SET text=excluded.text,revision=excluded.revision",
                params![ws, reader, change.text, version],
            )?,
        };
        current(tx, ws, change.scope, Some(&reader))
    })
}

/// Access ends immediately in reader(). Remove the row once the last linked device loses its grant.
fn prune(k: &Kernel, tx: &Tx) -> Result<()> {
    let Some(people) = k.ext::<TaskPeople>() else { return Ok(()) };
    let rooms = tx
        .prepare("SELECT DISTINCT workspace_id FROM task_private_scratchpads")?
        .query_map([], |r| r.get::<_, String>(0))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    for ws in rooms {
        let keys: Vec<_> = people.0(tx, &ws, &Actor::Owner)?.into_iter().map(|p| p.key).collect();
        tx.execute(
            "DELETE FROM task_private_scratchpads WHERE workspace_id=? AND reader NOT IN (SELECT value FROM json_each(?))",
            params![ws, serde_json::to_string(&keys)?],
        )?;
    }
    Ok(())
}

struct MembershipChanged;

#[async_trait::async_trait]
impl Subscriber for MembershipChanged {
    async fn on_event(&self, k: &Kernel, e: &Event) -> Result<()> {
        if matches!(e.kind.as_str(), "updated" | "revoked") {
            k.db().write(|tx| prune(k, tx))?;
        }
        Ok(())
    }
}

pub(super) fn register(s: &mut Setup) {
    s.subscribe("agents.scratchpads", &["devices"], MembershipChanged);
    s.ops.add(
        Op::read("tasks.scratchpad", "Read a workspace scratchpad").ui_only(),
        |c: Ctx, i: ReadScratchpad| async move {
            let ws = c.workspace()?;
            c.read(|db| {
                let snapshot = db.unchecked_transaction()?;
                let key = reader(&c, &snapshot, ws)?;
                current(&snapshot, ws, i.scope, key.as_deref())
            })
        },
    );
    s.ops.add(
        Op::write("tasks.save_scratchpad", "Save a workspace scratchpad").ui_only().for_team(),
        |c: Ctx, i: Scratchpad| async move { save(&c, i) },
    );
}
