//! Owner-selected Outlook folders have their own cursors and jobs. The Inbox
//! cursor can make progress when a selected folder is unavailable.

use crate::adapters::graph::folders::{self, Folder};
use crate::connection::{self, Connection};
use crate::connector::{Conn, Inbound};
use crate::inbox::ingest::{self, Filed};
use chausar_kernel::rusqlite::{Connection as Db, OptionalExtension, params};
use chausar_kernel::{
    Actor, Code, Ctx, Effect, Error, JobCtx, JobHandler, Ms, NewEvent, NewJob, Op, Outcome, Result, SECOND,
    Setup, Tx, new_id,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::json;

const JOB: &str = "connect.outlook_folder";
const MAX_SELECTED: i64 = 12;

#[derive(Deserialize, JsonSchema)]
struct Mailbox {
    connection_id: String,
    account_id: String,
}

#[derive(Deserialize, JsonSchema)]
struct Choose {
    connection_id: String,
    account_id: String,
    folder_id: String,
    enabled: bool,
}

#[derive(Serialize, JsonSchema)]
struct Selected {
    id: String,
    name: String,
    path: Vec<String>,
    checked_at: Option<Ms>,
    delayed: bool,
}

struct Checkpoint {
    binding: String,
    folder_id: String,
    enrolled_at: Ms,
    cursor: Option<String>,
    checked_at: Option<Ms>,
    delayed: bool,
}

fn binding(c: &Conn) -> String {
    let who = c.row.account.as_ref();
    crate::content_hash(&json!([
        c.base(),
        who.map(|a| &a.id),
        who.and_then(|a| a.email.as_ref()).map(|s| s.to_ascii_lowercase()),
    ]))
}

fn usable(c: &Connection) -> bool {
    c.connector == "outlook" && connection::works(c) && !c.orphaned
}

fn same_connection(now: &Connection, before: &Connection) -> bool {
    now.connector == before.connector
        && now.updated_at == before.updated_at
        && now.state == before.state
        && now.config == before.config
        && now.orphaned == before.orphaned
        && now.account.as_ref().map(|a| (&a.id, &a.email))
            == before.account.as_ref().map(|a| (&a.id, &a.email))
        && now.belongs_to.as_ref().map(|a| (&a.type_, &a.id))
            == before.belongs_to.as_ref().map(|a| (&a.type_, &a.id))
}

fn owner(ctx: &Ctx) -> Result<()> {
    if !matches!(ctx.actor, Actor::Owner) {
        return Err(Error::new(Code::Denied, "Only the owner can choose Outlook folders."));
    }
    Ok(())
}

fn mailbox(ctx: &Ctx, id: &str, account: &str) -> Result<Conn> {
    let ws = ctx.workspace()?;
    let row = ctx.read(|db| connection::get(db, ws, id))?;
    if row.connector != "outlook"
        || account.is_empty()
        || row.account.as_ref().is_none_or(|a| a.id != account)
    {
        return Err(Error::conflict("Check the original Outlook account."));
    }
    super::hub(ctx)?.conn(ctx, row)
}

fn require_ready(c: &Conn) -> Result<()> {
    if !usable(&c.row) {
        return Err(Error::new(Code::NotAllowedNow, "Choose a connected Outlook account in this workspace."));
    }
    Ok(())
}

fn verify(db: &Db, c: &Conn) -> Result<()> {
    let current = connection::get(db, &c.row.workspace_id, &c.row.id)?;
    if !same_connection(&current, &c.row) {
        return Err(Error::conflict("This connection changed during the check. Review it again."));
    }
    Ok(())
}

fn selected(db: &Db, c: &Conn) -> Result<Vec<Selected>> {
    let mut query = db.prepare(
        "SELECT folder_id, name, path, checked_at, delayed FROM outlook_folder_sync
         WHERE connection_id=? AND binding=? ORDER BY path, folder_id",
    )?;
    let rows = query.query_map(params![c.row.id, binding(c)], |r| {
        let path: String = r.get(2)?;
        Ok(Selected {
            id: r.get(0)?,
            name: r.get(1)?,
            path: serde_json::from_str(&path).unwrap_or_default(),
            checked_at: r.get(3)?,
            delayed: r.get(4)?,
        })
    })?;
    Ok(rows.collect::<chausar_kernel::rusqlite::Result<_>>()?)
}

fn announce(tx: &Tx, c: &Connection) -> Result<()> {
    tx.emit(NewEvent::new(&c.workspace_id, "connections", "outlook_folders_changed", &c.id, json!({})))?;
    Ok(())
}

fn enqueue(tx: &Tx, c: &Connection, selection_id: &str) -> Result<()> {
    tx.enqueue(
        NewJob::new(&c.workspace_id, JOB, json!({"id":selection_id,"connection_id":c.id}))
            .dedupe(format!("outlook-folder:{selection_id}"))
            .lane(format!("poll:{}", c.id))
            .attempts(8),
    )?;
    Ok(())
}

pub(super) fn resume(tx: &Tx, c: &Connection) -> Result<()> {
    if usable(c) {
        let mut q = tx.prepare("SELECT id FROM outlook_folder_sync WHERE connection_id=?")?;
        for id in q.query_map([&c.id], |r| r.get::<_, String>(0))? {
            enqueue(tx, c, &id?)?;
        }
    }
    Ok(())
}

async fn choose(ctx: &Ctx, input: Choose) -> Result<Vec<Selected>> {
    owner(ctx)?;
    let c = mailbox(ctx, &input.connection_id, &input.account_id)?;
    let binding = binding(&c);
    let folder = if input.enabled {
        require_ready(&c)?;
        Some(
            folders::list(&c)
                .await?
                .into_iter()
                .find(|folder| folder.id == input.folder_id)
                .ok_or_else(|| Error::invalid("Choose a folder from this Outlook account."))?,
        )
    } else {
        None
    };
    ctx.write(|tx| {
        verify(tx, &c)?;
        if let Some(folder) = folder {
            let prior: Option<String> = tx
                .query_row(
                    "SELECT id FROM outlook_folder_sync WHERE connection_id=? AND binding=? AND folder_id=?",
                    params![c.row.id, binding, folder.id],
                    |r| r.get(0),
                )
                .optional()?;
            if let Some(id) = prior {
                enqueue(tx, &c.row, &id)?;
            } else {
                let count: i64 = tx.query_row(
                    "SELECT count(*) FROM outlook_folder_sync WHERE connection_id=? AND binding=?",
                    params![c.row.id, binding],
                    |r| r.get(0),
                )?;
                if count >= MAX_SELECTED {
                    return Err(Error::invalid("Choose up to 12 additional Outlook folders for this account."));
                }
                let id = new_id("folder");
                tx.execute(
                    "INSERT INTO outlook_folder_sync(id,workspace_id,connection_id,binding,folder_id,name,path,enrolled_at)
                     VALUES(?,?,?,?,?,?,?,?)",
                    params![id, c.row.workspace_id, c.row.id, binding, folder.id, folder.name, json!(folder.path).to_string(), tx.now],
                )?;
                enqueue(tx, &c.row, &id)?;
                announce(tx, &c.row)?;
            }
        } else if tx.execute(
            "DELETE FROM outlook_folder_sync WHERE connection_id=? AND binding=? AND folder_id=?",
            params![c.row.id, binding, input.folder_id],
        )? > 0 {
            announce(tx, &c.row)?;
        }
        selected(tx, &c)
    })
}

fn checkpoint(db: &Db, id: &str, c: &Connection) -> Result<Option<Checkpoint>> {
    Ok(db
        .query_row(
            "SELECT binding,folder_id,enrolled_at,cursor,checked_at,delayed FROM outlook_folder_sync
         WHERE id=? AND workspace_id=? AND connection_id=?",
            params![id, c.workspace_id, c.id],
            |r| {
                Ok(Checkpoint {
                    binding: r.get(0)?,
                    folder_id: r.get(1)?,
                    enrolled_at: r.get(2)?,
                    cursor: r.get(3)?,
                    checked_at: r.get(4)?,
                    delayed: r.get(5)?,
                })
            },
        )
        .optional()?)
}

pub(super) fn file(tx: &Tx, c: &Connection, items: &[Inbound]) -> Result<Filed> {
    let source = ingest::source(c);
    for message in items.iter().filter(|it| it.meta["outlook_immutable"] == true) {
        let Some(rfc_id) = message.meta["message_id"].as_str() else { continue };
        // Old Inbox cursors used move-sensitive Graph IDs. Reuse a legacy
        // delivery only when the polled message agrees with its saved copy.
        tx.execute(
            "INSERT OR IGNORE INTO inbox_seen(workspace_id, source, external_id, at, message_id)
             SELECT m.workspace_id, ?, ?, ?, m.id FROM inbox_messages m
             JOIN inbox_threads t ON t.id=m.thread_id
             JOIN inbox_seen s ON s.workspace_id=m.workspace_id AND s.source=? AND s.external_id=m.external_id
                              AND s.message_id=m.id
             WHERE t.workspace_id=? AND t.channel='outlook' AND t.external_thread=?
               AND m.direction='in' AND m.sent_at=? AND m.subject IS ? AND m.text=?
               AND json_extract(m.meta,'$.message_id')=?
               AND json_extract(m.meta,'$.approval_mailbox') IS NOT NULL
               AND json_extract(m.meta,'$.outlook_immutable') IS NULL
               AND EXISTS(SELECT 1 FROM inbox_identities i WHERE i.id=m.identity_id AND i.address=?)
             LIMIT 1",
            params![
                source,
                message.external_id,
                tx.now,
                source,
                c.workspace_id,
                message.thread,
                message.sent_at,
                message.subject,
                message.text,
                rfc_id,
                message.from
            ],
        )?;
    }
    ingest::file_poll(tx, c, items)
}

#[derive(Deserialize)]
struct Payload {
    id: String,
    connection_id: String,
}

struct Poll;
#[async_trait::async_trait]
impl JobHandler for Poll {
    async fn run(&self, job: JobCtx) -> Result<Outcome> {
        let p: Payload = job.payload()?;
        let ws = job.workspace()?;
        let (row, saved) = job.read(|db| {
            let row = connection::get(db, ws, &p.connection_id)?;
            let saved = checkpoint(db, &p.id, &row)?;
            Ok((row, saved))
        })?;
        let Some(saved) = saved.filter(|_| usable(&row)) else { return Outcome::done() };
        let c = super::hub(&job)?.conn(&job, row)?;
        if binding(&c) != saved.binding {
            return Outcome::done();
        }
        let result = folders::poll(&c, &saved.folder_id, saved.enrolled_at, saved.cursor.as_deref()).await;
        job.write(|tx| {
            let current = connection::get(tx, ws, &p.connection_id)?;
            let Some(live) = checkpoint(tx, &p.id, &current)? else { return Outcome::done() };
            if !same_connection(&current, &c.row) || live.cursor != saved.cursor {
                return Ok(Outcome::Again { at: tx.now + 5 * SECOND });
            }

            let page = match result {
                Ok(page) => page,
                Err(e) => {
                    // Graph uses 410 for an expired delta. Retry from a fresh delta,
                    // keeping both the enrollment boundary and the account's seen IDs.
                    let reset = e.code == Code::NotFound && saved.cursor.is_some();
                    tx.execute(
                        "UPDATE outlook_folder_sync SET delayed=1,cursor=CASE WHEN ? THEN NULL ELSE cursor END WHERE id=?",
                        params![reset, p.id],
                    )?;
                    if !saved.delayed {
                        announce(tx, &current)?;
                    }
                    let retry = e.data.as_ref().and_then(|d| d["retry_after"].as_i64());
                    return Ok(Outcome::Again { at: tx.now + retry.unwrap_or(300).clamp(5, 86400) * SECOND });
                }
            };
            file(tx, &current, &page.messages)?;
            tx.execute(
                "UPDATE outlook_folder_sync SET cursor=?,checked_at=CASE WHEN ? THEN checked_at ELSE ? END,
                 delayed=CASE WHEN ? THEN delayed ELSE 0 END WHERE id=?",
                params![page.link, page.more, tx.now, page.more, p.id],
            )?;
            if !page.more && (saved.checked_at.is_none() || saved.delayed) {
                announce(tx, &current)?;
            }
            let every = current.config["poll_seconds"]
                .as_i64()
                .or_else(|| current.config["poll_seconds"].as_str()?.parse().ok())
                .unwrap_or(super::DEFAULT_EVERY)
                .clamp(5, 31_536_000);
            Ok(Outcome::Again { at: if page.more { tx.now } else { tx.now + every * SECOND } })
        })
    }
}

pub(super) fn register(s: &mut Setup) {
    s.ops.add(
        Op::new(Effect::Fetch, "connections.outlook_folders", "List folders in one Outlook account")
            .ui_only(),
        |ctx: Ctx, i: Mailbox| async move {
            owner(&ctx)?;
            let c = mailbox(&ctx, &i.connection_id, &i.account_id)?;
            require_ready(&c)?;
            let found: Vec<Folder> = folders::list(&c).await?;
            ctx.read(|db| verify(db, &c))?;
            Ok(found)
        },
    );
    s.ops.add(
        Op::read("connections.outlook_folder_status", "Read selected Outlook folders").ui_only(),
        |ctx: Ctx, i: Mailbox| async move {
            let c = mailbox(&ctx, &i.connection_id, &i.account_id)?;
            ctx.read(|db| {
                verify(db, &c)?;
                selected(db, &c)
            })
        },
    );
    s.ops.add(
        Op::new(
            Effect::Admin,
            "connections.outlook_choose_folder",
            "Choose whether to check an Outlook folder for new mail",
        )
        .ui_only(),
        |ctx: Ctx, i: Choose| async move { choose(&ctx, i).await },
    );
    s.job(JOB, Poll);
}
