//! Owner-reviewed folder changes. A separate review binds the operation to one account and one
//! observed mailbox.

use super::*;
use chausar_kernel::{
    Actor, Ctx, Dispatch, Op, Setup,
    rusqlite::{Connection as Db, OptionalExtension, params},
};
use serde::Serialize;

mod agent;
mod catalog;
use catalog::Catalog;

pub(crate) const CHANGE: &str = "connections.mail_folder_change";

#[derive(Deserialize, JsonSchema)]
struct Account {
    connection_id: String,
    account_id: String,
}

#[derive(Clone, Deserialize, Serialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
enum Edit {
    Create { parent: Option<String>, name: String },
    Rename { folder: String, name: String },
    Delete { folder: String },
}

#[derive(Deserialize, JsonSchema)]
struct ReviewInput {
    connection_id: String,
    account_id: String,
    change: Edit,
}

#[derive(Debug, Deserialize, Serialize, PartialEq, Eq, JsonSchema)]
struct Review {
    source: Option<String>,
    destination: Option<String>,
    seen: String,
}

struct Prepared {
    review: Review,
    identity: Option<catalog::Identity>,
    delimiter: Option<char>,
}

#[derive(Deserialize, JsonSchema)]
struct Apply {
    connection_id: String,
    account_id: String,
    change: Edit,
    review: Review,
    /// A fresh key for each review. Reuse it only to look up that attempt.
    key: String,
}

#[derive(Serialize, JsonSchema)]
struct FolderChoice {
    id: String,
    path: Vec<String>,
    can_create_inside: bool,
    can_rename: bool,
    can_delete: bool,
}

#[derive(Serialize, JsonSchema)]
struct FolderResult {
    source: Option<String>,
    destination: Option<String>,
    receipt_id: String,
}

fn stale() -> Error {
    Error::conflict("This mailbox or folder changed. Open a new folder review.")
}

fn owner(ctx: &Ctx) -> Result<()> {
    if !matches!(ctx.actor, Actor::Owner) {
        return Err(Error::new(Code::Denied, "Only the owner can manage IMAP folders."));
    }
    Ok(())
}

pub(super) fn account(ctx: &Ctx, id: &str, account_id: &str) -> Result<Conn> {
    owner(ctx)?;
    let ws = ctx.workspace()?;
    let row = ctx.read(|db| crate::connection::get(db, ws, id))?;
    if row.account.as_ref().is_none_or(|a| a.id != account_id) {
        return Err(stale());
    }
    let c = crate::poll::hub(ctx)?.conn(ctx, row)?;
    verify_account(&c)?;
    Ok(c)
}

fn verify_account(c: &Conn) -> Result<()> {
    if c.ctx.cancel.is_cancelled() || c.ctx.k.stopping().is_cancelled() {
        return Err(Error::new(Code::Cancelled, "Stopped."));
    }
    let now = organize::current_account(c)?;
    if now.config != c.row.config || now.state != c.row.state {
        return Err(stale());
    }
    Ok(())
}

async fn open_account(c: &Conn) -> Result<Imap> {
    verify_account(c)?;
    let k = cfg(c)?;
    Imap::connect(&k.imap.0, k.imap.1, k.plain, &k.user, &k.pass).await
}

fn checking(db: &Db, c: &Conn, folder: &str) -> Result<bool> {
    Ok(db.query_row(
        "SELECT EXISTS(SELECT 1 FROM mail_folder_sync
         WHERE workspace_id=? AND connection_id=? AND binding=? AND folder_id=? COLLATE NOCASE)",
        params![c.row.workspace_id, c.row.id, email::binding(&c.row), folder],
        |r| r.get(0),
    )?)
}

fn pending_error(id: String) -> Error {
    Error::conflict("An earlier folder change still needs checking.")
        .recovery("Check the original mailbox before settling the receipt in Activity.")
        .data(json!({"receipt_id": id}))
}

/// Synchronization enrollment and MOVE must see in-flight folder changes before using their names.
pub(crate) fn check_folder_change(db: &Db, c: &Conn, folder: &str) -> Result<()> {
    let pending = db
        .query_row(
            "SELECT id FROM receipts WHERE workspace_id=? AND tool=? AND state IN ('sending','uncertain')
             AND json_extract(request,'$.connection_id')=?
             AND (json_extract(request,'$.source')=? COLLATE NOCASE
                  OR json_extract(request,'$.destination')=? COLLATE NOCASE) LIMIT 1",
            params![c.row.workspace_id, CHANGE, c.row.id, folder, folder],
            |r| r.get(0),
        )
        .optional()?;
    pending.map_or(Ok(()), |id| Err(pending_error(id)))
}

fn check_pending(c: &Conn, key: &str, review: &Review) -> Result<()> {
    c.ctx.read(|db| {
        let pending = db
            .query_row(
                "SELECT id FROM receipts WHERE workspace_id=? AND key<>? AND state IN ('sending','uncertain')
                 AND json_extract(request,'$.connection_id')=?
                 AND (tool=? OR (tool='mail.move' AND
                   (json_extract(request,'$.destination')=? COLLATE NOCASE
                    OR json_extract(request,'$.destination')=? COLLATE NOCASE)))
                 LIMIT 1",
                params![c.row.workspace_id, key, c.row.id, CHANGE, review.source, review.destination],
                |r| r.get(0),
            )
            .optional()?;
        pending.map_or(Ok(()), |id| Err(pending_error(id)))
    })
}

async fn choices(c: &Conn) -> Result<Vec<FolderChoice>> {
    let mut m = open_account(c).await?;
    let list = Catalog::load(c, &mut m).await?;
    verify_account(c)?;
    c.ctx.read(|db| {
        list.entries
            .values()
            .filter(|f| f.selectable() && folders::valid_id(&f.id))
            .map(|f| {
                let checking = checking(db, c, &f.id)?;
                Ok(FolderChoice {
                    id: f.id.clone(),
                    path: list.path(f),
                    can_create_inside: !list.protected(f) && f.delimiter.is_some() && !f.has("\\NOINFERIORS"),
                    can_rename: list.renameable(f) && !checking,
                    can_delete: list.deletable(f) && !checking,
                })
            })
            .collect()
    })
}

async fn prepare(c: &Conn, m: &mut Imap, change: &Edit) -> Result<Prepared> {
    let list = Catalog::load(c, m).await?;
    let (source, destination, delimiter, identity) = list.prepare(m, change).await?;
    verify_account(c)?;
    if let Some(folder) = &source
        && c.ctx.read(|db| checking(db, c, folder))?
    {
        return Err(if matches!(change, Edit::Delete { .. }) {
            Error::conflict("Stop checking this folder for new mail before deleting it.")
        } else {
            Error::conflict("Stop checking this folder for new mail before renaming it.")
        });
    }
    if let Some(folder) = &destination
        && c.ctx.read(|db| checking(db, c, folder))?
    {
        return Err(Error::conflict("This folder name is already set to be checked for new mail."));
    }
    let facts = json!([
        email::binding(&c.row),
        c.row.updated_at,
        c.row.config,
        change,
        source,
        destination,
        delimiter,
        identity
    ]);
    let seen = if let Edit::Delete { folder } = change {
        // Settling an uncertain attempt permits a new review. It cannot revive the old one.
        let settled: Option<String> = c.ctx.read(|db| {
            Ok(db
                .query_row(
                    "SELECT id FROM receipts WHERE workspace_id=? AND tool=?
                 AND (state IN ('confirmed','not_done') OR attempts>1)
                 AND json_extract(request,'$.connection_id')=? AND json_extract(request,'$.binding')=?
                 AND json_extract(request,'$.change.kind')='delete' AND json_extract(request,'$.source')=?
                 ORDER BY rowid DESC LIMIT 1",
                    params![c.row.workspace_id, CHANGE, c.row.id, email::binding(&c.row), folder],
                    |r| r.get(0),
                )
                .optional()?)
        })?;
        if matches!(c.ctx.actor, Actor::Agent { .. }) {
            // The agent cannot carry a review across a credential or capability change.
            crate::content_hash(&json!([
                facts,
                settled,
                c.row.state,
                agent::revision(c)?,
                list.delete_checks()
            ]))
        } else {
            crate::content_hash(&json!([facts, settled]))
        }
    } else {
        crate::content_hash(&facts)
    };
    Ok(Prepared { review: Review { source, destination, seen }, identity, delimiter })
}

async fn apply(ctx: &Ctx, c: &Conn, input: Apply) -> Result<FolderResult> {
    let review = input.review;
    let deleting = matches!(&input.change, Edit::Delete { .. });
    // All other edits still require the owner's own connection screen.
    if !deleting || !matches!(ctx.actor, Actor::Agent { .. }) || ctx.approval().is_none() {
        owner(ctx)?;
    }
    if input.key.is_empty()
        || input.key.len() > 80
        || !input.key.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
        || review.destination.as_deref().is_some_and(|destination| !folders::valid_id(destination))
        || (deleting != review.destination.is_none())
        || matches!(&input.change, Edit::Delete { folder } if review.source.as_ref() != Some(folder))
        || review.source.as_deref().is_some_and(|source| !folders::valid_id(source))
        || review.seen.len() != 64
        || !review.seen.bytes().all(|b| b.is_ascii_hexdigit())
    {
        return Err(stale());
    }
    let key = format!("imap-folder:{}:{}", c.row.id, input.key);
    if deleting
        && ctx.read(|db| {
            Ok(db.query_row(
                "SELECT EXISTS(SELECT 1 FROM receipts WHERE workspace_id=? AND key=? AND state IN ('failed','not_done'))",
                params![c.row.workspace_id, key],
                |r| r.get::<_, bool>(0),
            )?)
        })?
    {
        return Err(stale());
    }
    let binding = email::binding(&c.row);
    let request = json!({
        "connection_id": c.row.id, "binding": binding, "source": review.source,
        "destination": review.destination, "change": input.change, "review": review.seen
    });
    let account_name = crate::who::account_name(&c.row);
    let summary = match (review.source.as_deref(), review.destination.as_deref()) {
        (Some(source), Some(destination)) => {
            format!("Rename mail folder {source} to {destination} in {account_name}")
        }
        (None, Some(destination)) => format!("Create mail folder {destination} in {account_name}"),
        (Some(source), None) => format!("Delete mail folder {source} in {account_name}"),
        (None, None) => return Err(stale()),
    };
    let receipt = ctx
        .external(CHANGE, &key, &summary, request.clone(), || async {
            let ready = async {
                check_pending(c, &key, &review)?;
                if deleting
                    && !ctx.read(|db| {
                        Ok(db.query_row(
                            "SELECT attempts=1 FROM receipts WHERE workspace_id=? AND key=?",
                            params![c.row.workspace_id, key],
                            |r| r.get::<_, bool>(0),
                        )?)
                    })?
                {
                    return Err(stale());
                }
                let mut m = open_account(c).await?;
                let prepared = prepare(c, &mut m, &input.change).await?;
                if prepared.review != review {
                    return Err(stale());
                }
                check_pending(c, &key, &review)?;
                verify_account(c)?;
                if matches!(ctx.actor, Actor::Agent { .. }) {
                    ctx.before_acting()?;
                }
                Ok((m, prepared))
            }
            .await;
            let (mut m, prepared) = match ready {
                Ok(ready) => ready,
                Err(e) => return Dispatch::Rejected(e),
            };
            // EXAMINE is read-only. IMAP has no atomic empty-folder DELETE, so send the exact
            // command immediately after rechecking. Never empty the mailbox or fall back to moving it.
            let sent = match (review.source.as_deref(), review.destination.as_deref()) {
                (Some(source), Some(destination)) => {
                    m.cmd(&format!("RENAME {} {}", quote(source), quote(destination))).await.is_ok()
                }
                (None, Some(destination)) => m.cmd(&format!("CREATE {}", quote(destination))).await.is_ok(),
                (Some(source), None) => {
                    inbound::control(&mut m, &format!("DELETE {}", quote(source))).await.is_ok()
                }
                (None, None) => return Dispatch::Rejected(stale()),
            };
            if sent && let Ok(observed) = Catalog::load(c, &mut m).await {
                if let (Some(source), None) = (&review.source, &review.destination)
                    && observed.absent(source, prepared.delimiter)
                    && verify_account(c).is_ok()
                {
                    return Dispatch::Confirmed(
                        json!({"source": source, "destination": null, "deleted": true}),
                    );
                }
                if let Some(destination) = &review.destination
                    && observed.entries.get(destination).is_some_and(|f| f.selectable())
                    && review.source.as_ref().is_none_or(|src| !observed.entries.contains_key(src))
                {
                    let source_uid_validity =
                        review.source.as_ref().and(prepared.identity.as_ref()).map(|id| id.validity);
                    let preserved = if let (Some(_), Some(id)) = (&review.source, prepared.identity) {
                        observed.identity(&mut m, destination).await.is_ok_and(|now| now == id)
                    } else {
                        false
                    };
                    return Dispatch::Confirmed(json!({
                        "source": review.source, "destination": destination,
                        "source_uid_validity": source_uid_validity, "preserved": preserved
                    }));
                }
            }
            const UNCERTAIN: &str =
                "Check the folder names in the original mailbox before settling the receipt in Activity.";
            Dispatch::Unknown(UNCERTAIN.into())
        })
        .await?;
    if receipt.request != request || receipt.response.is_none() {
        return Err(stale().data(json!({"receipt_id": receipt.id})));
    }
    Ok(FolderResult { source: review.source, destination: review.destination, receipt_id: receipt.id })
}

pub(crate) fn register(s: &mut Setup) {
    agent::register(s);
    s.ops.add(
        Op::new(Effect::Fetch, "connections.mail_folder_catalog", "List IMAP folders to manage")
            .ui_only()
            .owner_only(),
        |ctx: Ctx, i: Account| async move { choices(&account(&ctx, &i.connection_id, &i.account_id)?).await },
    );
    s.ops.add(
        Op::new(Effect::Fetch, "connections.mail_folder_review", "Review an IMAP folder change")
            .ui_only()
            .owner_only(),
        |ctx: Ctx, i: ReviewInput| async move {
            let c = account(&ctx, &i.connection_id, &i.account_id)?;
            let mut m = open_account(&c).await?;
            Ok(prepare(&c, &mut m, &i.change).await?.review)
        },
    );
    s.ops.add(
        Op::new(Effect::Send, CHANGE, "Apply a reviewed IMAP folder change").ui_only().owner_only(),
        |ctx: Ctx, i: Apply| async move {
            let c = account(&ctx, &i.connection_id, &i.account_id)?;
            apply(&ctx, &c, i).await
        },
    );
}
