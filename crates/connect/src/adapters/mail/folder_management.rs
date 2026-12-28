//! User-initiated folder changes. A separate review binds the operation to one account and one
//! observed mailbox. Base IMAP has no conditional empty-folder delete.

use super::*;
use chausar_kernel::{
    Actor, Ctx, Dispatch, Op, Setup,
    rusqlite::{Connection as Db, OptionalExtension, params},
};
use serde::Serialize;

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
    destination: String,
    seen: String,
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
}

#[derive(Serialize, JsonSchema)]
struct FolderResult {
    source: Option<String>,
    destination: String,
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

fn account(ctx: &Ctx, id: &str, account_id: &str) -> Result<Conn> {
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
    owner(&c.ctx)?;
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

/// Synchronization enrollment and a MOVE must see an in-flight RENAME before using its names.
pub(crate) fn check_rename(db: &Db, c: &Conn, folder: &str) -> Result<()> {
    let pending = db
        .query_row(
            "SELECT id FROM receipts WHERE workspace_id=? AND tool=? AND state IN ('sending','uncertain')
             AND json_extract(request,'$.connection_id')=?
             AND (json_extract(request,'$.source')=? OR json_extract(request,'$.destination')=?) LIMIT 1",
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
                   (json_extract(request,'$.destination')=? OR json_extract(request,'$.destination')=?)))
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
                Ok(FolderChoice {
                    id: f.id.clone(),
                    path: list.path(f),
                    can_create_inside: !list.protected(f) && f.delimiter.is_some() && !f.has("\\NOINFERIORS"),
                    can_rename: list.renameable(f) && !checking(db, c, &f.id)?,
                })
            })
            .collect()
    })
}

async fn prepare(c: &Conn, m: &mut Imap, change: &Edit) -> Result<(Review, Option<catalog::Identity>)> {
    let list = Catalog::load(c, m).await?;
    let (source, destination, delimiter, identity) = list.prepare(m, change).await?;
    verify_account(c)?;
    if let Some(folder) = &source
        && c.ctx.read(|db| checking(db, c, folder))?
    {
        return Err(Error::conflict("Stop checking this folder for new mail before renaming it."));
    }
    if c.ctx.read(|db| checking(db, c, &destination))? {
        return Err(Error::conflict("This folder name is already set to be checked for new mail."));
    }
    let seen = crate::content_hash(&json!([
        email::binding(&c.row),
        c.row.updated_at,
        c.row.config,
        change,
        source,
        destination,
        delimiter,
        identity
    ]));
    Ok((Review { source, destination, seen }, identity))
}

async fn apply(ctx: &Ctx, c: &Conn, input: Apply) -> Result<FolderResult> {
    let review = input.review;
    if input.key.is_empty()
        || input.key.len() > 80
        || !input.key.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
        || !folders::valid_id(&review.destination)
        || review.source.as_deref().is_some_and(|source| !folders::valid_id(source))
        || review.seen.len() != 64
        || !review.seen.bytes().all(|b| b.is_ascii_hexdigit())
    {
        return Err(stale());
    }
    let key = format!("imap-folder:{}:{}", c.row.id, input.key);
    let binding = email::binding(&c.row);
    let request = json!({
        "connection_id": c.row.id, "binding": binding, "source": review.source,
        "destination": review.destination, "change": input.change, "review": review.seen
    });
    let account_name = crate::who::account_name(&c.row);
    let destination = &review.destination;
    let summary = if let Some(source) = &review.source {
        format!("Rename mail folder {source} to {destination} in {account_name}")
    } else {
        format!("Create mail folder {destination} in {account_name}")
    };
    let receipt = ctx
        .external(CHANGE, &key, &summary, request.clone(), || async {
            let ready = async {
                check_pending(c, &key, &review)?;
                let mut m = open_account(c).await?;
                let (current, identity) = prepare(c, &mut m, &input.change).await?;
                if current != review {
                    return Err(stale());
                }
                check_pending(c, &key, &review)?;
                verify_account(c)?;
                Ok((m, identity))
            }
            .await;
            let (mut m, identity) = match ready {
                Ok(ready) => ready,
                Err(e) => return Dispatch::Rejected(e),
            };
            let dest = quote(&review.destination);
            let command = if let Some(source) = &review.source {
                format!("RENAME {} {dest}", quote(source))
            } else {
                format!("CREATE {dest}")
            };
            if m.cmd(&command).await.is_ok()
                && let Ok(observed) = Catalog::load(c, &mut m).await
                && observed.entries.get(&review.destination).is_some_and(|f| f.selectable())
                && review.source.as_ref().is_none_or(|src| !observed.entries.contains_key(src))
            {
                let source_uid_validity = review.source.as_ref().and(identity.as_ref()).map(|id| id.validity);
                let preserved = if let (Some(_), Some(id)) = (&review.source, identity) {
                    observed.identity(&mut m, &review.destination).await.is_ok_and(|now| now == id)
                } else {
                    false
                };
                return Dispatch::Confirmed(json!({
                    "source": review.source, "destination": review.destination,
                    "source_uid_validity": source_uid_validity, "preserved": preserved
                }));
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
            let (review, _) = prepare(&c, &mut m, &i.change).await?;
            Ok(review)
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
