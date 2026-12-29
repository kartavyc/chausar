//! Owner-selected mail folders have their own cursors and jobs. The Inbox
//! cursor can make progress when a selected folder is unavailable.

use crate::adapters::{email, graph::folders as outlook, mail::folders as imap};
use crate::connection::{self, Connection};
use crate::connector::{Conn, Inbound, MailFolder};
use crate::inbox::ingest;
use chausar_kernel::rusqlite::{Connection as Db, OptionalExtension, params};
use chausar_kernel::{
    Actor, Code, Ctx, Effect, Error, JobCtx, JobHandler, Ms, NewEvent, NewJob, Op, Outcome, Result, SECOND,
    Setup, Tx, new_id,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::json;

// Keep existing jobs and their dedupe keys across upgrades.
const OUTLOOK_JOB: &str = "connect.outlook_folder";
const IMAP_JOB: &str = "connect.imap_folder";
const MAX_SELECTED: i64 = 12;

#[derive(Clone, Copy, PartialEq)]
enum Provider {
    Outlook,
    Imap,
}

impl Provider {
    fn of(row: &Connection) -> Option<Self> {
        match row.connector.as_str() {
            "outlook" => Some(Self::Outlook),
            "mail" => Some(Self::Imap),
            _ => None,
        }
    }

    async fn list(self, c: &Conn) -> Result<Vec<MailFolder>> {
        match self {
            Self::Outlook => outlook::list(c).await,
            Self::Imap => imap::list(c).await,
        }
    }

    async fn poll(self, c: &Conn, saved: &Checkpoint) -> Result<FolderPage> {
        match self {
            Self::Outlook => {
                let page =
                    outlook::poll(c, &saved.folder_id, saved.enrolled_at, saved.cursor.as_deref()).await?;
                Ok(FolderPage { cursor: page.link, more: page.more, messages: page.messages })
            }
            Self::Imap => {
                let cursor = saved.cursor.as_deref().map(serde_json::from_str).transpose()?;
                let (cursor, more, messages) =
                    imap::poll(c, &saved.folder_id, &saved.binding, saved.enrolled_at, cursor.as_ref())
                        .await?;
                Ok(FolderPage { cursor: serde_json::to_string(&cursor)?, more, messages })
            }
        }
    }
}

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

struct FolderPage {
    cursor: String,
    more: bool,
    messages: Vec<Inbound>,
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
    if Provider::of(&c.row) == Some(Provider::Imap) {
        return email::binding(&c.row);
    }
    let who = c.row.account.as_ref();
    crate::content_hash(&json!([
        c.base(),
        who.map(|a| &a.id),
        who.and_then(|a| a.email.as_ref()).map(|s| s.to_ascii_lowercase()),
    ]))
}

fn usable(c: &Connection) -> bool {
    Provider::of(c).is_some() && connection::works(c) && !c.orphaned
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

fn owner(ctx: &Ctx, provider: Provider) -> Result<()> {
    if !matches!(ctx.actor, Actor::Owner) {
        let message = match provider {
            Provider::Outlook => "Only the owner can choose Outlook folders.",
            Provider::Imap => "Only the owner can choose IMAP folders.",
        };
        return Err(Error::new(Code::Denied, message));
    }
    Ok(())
}

fn mailbox(ctx: &Ctx, provider: Provider, id: &str, account: &str) -> Result<Conn> {
    let ws = ctx.workspace()?;
    let row = ctx.read(|db| connection::get(db, ws, id))?;
    if Provider::of(&row) != Some(provider)
        || account.is_empty()
        || row.account.as_ref().is_none_or(|a| a.id != account)
    {
        return Err(Error::conflict(match provider {
            Provider::Outlook => "Check the original Outlook account.",
            Provider::Imap => "Check the original email account.",
        }));
    }
    super::hub(ctx)?.conn(ctx, row)
}

fn require_ready(c: &Conn, provider: Provider) -> Result<()> {
    if !usable(&c.row) {
        let message = match provider {
            Provider::Outlook => "Choose a connected Outlook account in this workspace.",
            Provider::Imap => "Choose a connected IMAP account in this workspace.",
        };
        return Err(Error::new(Code::NotAllowedNow, message));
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
        "SELECT folder_id, name, path, checked_at, delayed FROM mail_folder_sync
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
    let event = if c.connector == "outlook" { "outlook_folders_changed" } else { "mail_folders_changed" };
    tx.emit(NewEvent::new(&c.workspace_id, "connections", event, &c.id, json!({})))?;
    Ok(())
}

fn enqueue(tx: &Tx, c: &Connection, selection_id: &str) -> Result<()> {
    // A recurring Inbox poll or an older folder in backoff never finishes. Sharing
    // its lane would keep a later selection from ever getting a first check.
    let (kind, key) = if c.connector == "outlook" {
        (OUTLOOK_JOB, format!("outlook-folder:{selection_id}"))
    } else {
        (IMAP_JOB, format!("imap-folder:{selection_id}"))
    };
    tx.enqueue(
        NewJob::new(&c.workspace_id, kind, json!({"id":selection_id,"connection_id":c.id}))
            .dedupe(key.clone())
            .lane(key)
            .attempts(8),
    )?;
    Ok(())
}

pub(super) fn resume(tx: &Tx, c: &Connection) -> Result<()> {
    if usable(c) {
        // Dedupe keeps existing jobs, including any created in the old Inbox lane.
        let kind = if c.connector == "outlook" { OUTLOOK_JOB } else { IMAP_JOB };
        tx.execute(
            "UPDATE jobs SET lane=dedupe WHERE workspace_id=? AND kind=? AND lane=?
             AND dedupe IS NOT NULL AND state IN ('queued','running','waiting')",
            params![c.workspace_id, kind, format!("poll:{}", c.id)],
        )?;
        let mut q = tx.prepare("SELECT id FROM mail_folder_sync WHERE connection_id=?")?;
        for id in q.query_map([&c.id], |r| r.get::<_, String>(0))? {
            enqueue(tx, c, &id?)?;
        }
    }
    Ok(())
}

async fn choose(ctx: &Ctx, provider: Provider, input: Choose) -> Result<Vec<Selected>> {
    owner(ctx, provider)?;
    let c = mailbox(ctx, provider, &input.connection_id, &input.account_id)?;
    let binding = binding(&c);
    let folder = if input.enabled {
        require_ready(&c, provider)?;
        Some(provider.list(&c).await?.into_iter().find(|folder| folder.id == input.folder_id).ok_or_else(
            || {
                Error::invalid(match provider {
                    Provider::Outlook => "Choose a folder from this Outlook account.",
                    Provider::Imap => "Choose a folder from this IMAP account.",
                })
            },
        )?)
    } else {
        None
    };
    ctx.write(|tx| {
        verify(tx, &c)?;
        if let Some(folder) = folder {
            if provider == Provider::Imap {
                crate::adapters::mail::folder_management::check_folder_change(tx, &c, &folder.id)?;
            }
            let prior: Option<String> = tx
                .query_row(
                    "SELECT id FROM mail_folder_sync WHERE connection_id=? AND binding=? AND folder_id=?",
                    params![c.row.id, binding, folder.id],
                    |r| r.get(0),
                )
                .optional()?;
            if let Some(id) = prior {
                enqueue(tx, &c.row, &id)?;
            } else {
                let count: i64 = tx.query_row(
                    "SELECT count(*) FROM mail_folder_sync WHERE connection_id=? AND binding=?",
                    params![c.row.id, binding],
                    |r| r.get(0),
                )?;
                if count >= MAX_SELECTED {
                    return Err(Error::invalid(match provider {
                        Provider::Outlook => "Choose up to 12 additional Outlook folders for this account.",
                        Provider::Imap => "Choose up to 12 additional IMAP folders for this account.",
                    }));
                }
                let id = new_id("folder");
                tx.execute(
                    "INSERT INTO mail_folder_sync(id,workspace_id,connection_id,binding,folder_id,name,path,enrolled_at)
                     VALUES(?,?,?,?,?,?,?,?)",
                    params![id, c.row.workspace_id, c.row.id, binding, folder.id, folder.name, json!(folder.path).to_string(), tx.now],
                )?;
                enqueue(tx, &c.row, &id)?;
                announce(tx, &c.row)?;
            }
        } else if tx.execute(
            "DELETE FROM mail_folder_sync WHERE connection_id=? AND binding=? AND folder_id=?",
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
            "SELECT binding,folder_id,enrolled_at,cursor,checked_at,delayed FROM mail_folder_sync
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
        let Some((provider, saved)) = Provider::of(&row).zip(saved).filter(|_| usable(&row)) else {
            return Outcome::done();
        };
        let c = super::hub(&job)?.conn(&job, row)?;
        if binding(&c) != saved.binding {
            return Outcome::done();
        }
        let result = provider.poll(&c, &saved).await;
        job.write(|tx| {
            let current = connection::get(tx, ws, &p.connection_id)?;
            let Some(live) = checkpoint(tx, &p.id, &current)? else { return Outcome::done() };
            if !same_connection(&current, &c.row) || live.cursor != saved.cursor {
                return Ok(Outcome::Again { at: tx.now + 5 * SECOND });
            }

            let mut page = match result {
                Ok(page) => page,
                Err(e) => {
                    // Graph uses 410 for an expired delta. Retry from a fresh delta,
                    // keeping both the enrollment boundary and the account's seen IDs.
                    let reset = provider == Provider::Outlook && e.code == Code::NotFound && saved.cursor.is_some();
                    tx.execute(
                        "UPDATE mail_folder_sync SET delayed=1,cursor=CASE WHEN ? THEN NULL ELSE cursor END WHERE id=?",
                        params![reset, p.id],
                    )?;
                    if !saved.delayed {
                        announce(tx, &current)?;
                    }
                    let retry = e.data.as_ref().and_then(|d| d["retry_after"].as_i64());
                    return Ok(Outcome::Again { at: tx.now + retry.unwrap_or(300).clamp(5, 86400) * SECOND });
                }
            };
            // Deselecting and later selecting a folder with the same name must
            // not revive a draft or bot event from the earlier enrollment.
            if provider == Provider::Imap {
                for message in &mut page.messages {
                    message.meta["imap_selection"] = json!(p.id);
                }
            }
            ingest::file_poll(tx, &current, &page.messages)?;
            tx.execute(
                "UPDATE mail_folder_sync SET cursor=?,checked_at=CASE WHEN ? THEN checked_at ELSE ? END,
                 delayed=CASE WHEN ? THEN delayed ELSE 0 END WHERE id=?",
                params![page.cursor, page.more, tx.now, page.more, p.id],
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
    for (provider, list, status, choose_op) in [
        (
            Provider::Outlook,
            Op::new(Effect::Fetch, "connections.outlook_folders", "List folders in one Outlook account"),
            Op::read("connections.outlook_folder_status", "Read selected Outlook folders"),
            Op::new(
                Effect::Admin,
                "connections.outlook_choose_folder",
                "Choose whether to check an Outlook folder for new mail",
            ),
        ),
        (
            Provider::Imap,
            Op::new(Effect::Fetch, "connections.mail_folders", "List folders in one IMAP account"),
            Op::read("connections.mail_folder_status", "Read selected IMAP folders"),
            Op::new(
                Effect::Admin,
                "connections.mail_choose_folder",
                "Choose whether to check an IMAP folder for new mail",
            ),
        ),
    ] {
        s.ops.add(list.ui_only(), move |ctx: Ctx, i: Mailbox| async move {
            owner(&ctx, provider)?;
            let c = mailbox(&ctx, provider, &i.connection_id, &i.account_id)?;
            require_ready(&c, provider)?;
            let found = provider.list(&c).await?;
            ctx.read(|db| verify(db, &c))?;
            Ok(found)
        });
        s.ops.add(status.ui_only(), move |ctx: Ctx, i: Mailbox| async move {
            let c = mailbox(&ctx, provider, &i.connection_id, &i.account_id)?;
            ctx.read(|db| {
                verify(db, &c)?;
                selected(db, &c)
            })
        });
        s.ops.add(
            choose_op.ui_only(),
            move |ctx: Ctx, i: Choose| async move { choose(&ctx, provider, i).await },
        );
    }
    s.job(OUTLOOK_JOB, Poll);
    s.job(IMAP_JOB, Poll);
}
