//! Set the Seen flag on one exact received message.
use super::{organize::*, *};
use crate::{connection::Connection, tools::connector_result, who};
use chausar_kernel::{
    Ctx, Dispatch, Facts, new_id,
    rusqlite::{OptionalExtension, params},
    shown::Shown,
};

const TOOL: &str = "mail.mark_read";

#[derive(Deserialize, JsonSchema)]
pub struct Mark {
    /// A received message ID from inbox.thread.
    message_id: String,
    /// true marks the email read. false marks it unread.
    read: bool,
    /// Reuse the key to look up the same attempt.
    key: Option<String>,
    /// Reference returned by mail.location when the caller reviewed the folder and coordinates.
    reference: Option<String>,
}

#[derive(serde::Serialize)]
struct Plan {
    mailbox: String,
    source: Source,
    read: bool,
}

impl Plan {
    fn load(ctx: &Ctx, row: &Connection, input: &Mark) -> Result<Self> {
        let ws = ctx.workspace()?;
        let source = ctx.read(|db| super::references::resolve(db, ws, row, &input.message_id))?;
        if input.reference.as_ref().is_some_and(|seen| *seen != super::references::reference(row, &source)) {
            return Err(changed());
        }
        Ok(Self { mailbox: email::binding(row), source, read: input.read })
    }

    fn digest(&self) -> String {
        crate::content_hash(&json!(self))
    }

    fn facts(&self, row: &Connection) -> Facts {
        let account = who::account_name(row);
        let folder = self.source.folder.as_deref().unwrap_or("Inbox");
        let status = if self.read { "read" } else { "unread" };
        Facts {
            summary: Some(format!("Mark an email {status} in {folder} in {account}")),
            account: Some(account.clone()),
            connector: Some("mail".into()),
            object_id: Some(self.source.item.id.clone()),
            content: Some(self.digest()),
            shown: vec![
                Shown::new("Account", account),
                Shown::new("Folder", folder),
                Shown::new("Read status", status),
                self.source.item.shown("Email"),
            ],
            ..Facts::default()
        }
    }

    async fn read_flag(&self, m: &mut Imap) -> Result<bool> {
        let uid = self.source.uid;
        let rows =
            m.cmd(&format!("UID FETCH {uid} (UID FLAGS BODY.PEEK[HEADER.FIELDS (MESSAGE-ID)])")).await?;
        exact_seen(&rows, uid, &self.source.item.rfc).ok_or_else(changed)
    }
}

pub(crate) fn review(ctx: &Ctx, input: &Value) -> Result<Facts> {
    let row = account(ctx, input)?;
    Ok(Plan::load(ctx, &row, &parse(input.clone())?)?.facts(&row))
}

async fn prepare(c: &Conn, k: &Cfg, input: &Mark, plan: &Plan) -> Result<(Imap, bool)> {
    let mut imap = Imap::connect(&k.imap.0, k.imap.1, k.plain, &k.user, &k.pass).await?;
    let mailbox = match &plan.source.folder {
        Some(folder) => {
            folders::destination(&mut imap, folder).await?;
            quote(folder)
        }
        None => "INBOX".into(),
    };
    select(&mut imap, &mailbox, plan.source.validity).await?;
    let seen = plan.read_flag(&mut imap).await?;
    let row = current_account(c)?;
    if Plan::load(&c.ctx, &row, input)?.digest() != plan.digest() {
        return Err(changed());
    }
    Ok((imap, seen))
}

fn check_pending(c: &Conn, key: &str, message: &str) -> Result<()> {
    let pending: Option<String> = c.ctx.read(|db| {
        Ok(db
            .query_row(
                "SELECT id FROM receipts WHERE workspace_id=? AND tool=? AND key<>?
               AND state IN ('sending','uncertain')
               AND json_extract(request,'$.connection_id')=?
               AND json_extract(request,'$.message_id')=? LIMIT 1",
                params![c.row.workspace_id, TOOL, key, c.row.id, message],
                |r| r.get(0),
            )
            .optional()?)
    })?;
    if let Some(id) = pending {
        return Err(Error::conflict("An earlier read status change for this email still needs checking.")
            .recovery("Check the email in the mailbox before settling the receipt.")
            .data(json!({"receipt_id":id})));
    }
    Ok(())
}

pub(super) async fn run(c: &Conn, k: Cfg, input: Mark) -> Result<Value> {
    let plan = Plan::load(&c.ctx, &c.row, &input)?;
    let digest = plan.digest();
    if c.ctx.agreed()?.is_some_and(|facts| facts.content.as_ref() != Some(&digest)) {
        return Err(changed());
    }
    // An explicit key identifies a retry. A later deliberate change can use a new key or omit it.
    let key = input
        .key
        .as_deref()
        .filter(|key| !key.is_empty())
        .map_or_else(|| new_id("mail_read"), |key| format!("{TOOL}:{key}"));
    let request =
        json!({"connection_id":c.row.id, "message_id":input.message_id, "read":plan.read, "review":digest});
    let summary = plan.facts(&c.row).summary.unwrap_or_default();
    let receipt = c
        .ctx
        .external_with_approval_result(
            TOOL,
            &key,
            &summary,
            request.clone(),
            Some(connector_result),
            || async {
                if let Err(e) = check_pending(c, &key, &input.message_id) {
                    return Dispatch::Rejected(e);
                }
                let (mut imap, seen) = match prepare(c, &k, &input, &plan).await {
                    Ok(prepared) => prepared,
                    Err(e) => return Dispatch::Rejected(e),
                };
                if seen != plan.read {
                    let change = if plan.read { "+FLAGS.SILENT" } else { "-FLAGS.SILENT" };
                    let uid = plan.source.uid;
                    if imap.cmd(&format!("UID STORE {uid} {change} (\\Seen)")).await.is_err()
                        || !plan.read_flag(&mut imap).await.is_ok_and(|confirmed| confirmed == plan.read)
                    {
                        return Dispatch::Unknown(
                            "Check the email's read status in the mailbox before trying again.".into(),
                        );
                    }
                }
                Dispatch::Confirmed(json!({"message_id":input.message_id, "read":plan.read}))
            },
        )
        .await?;
    if receipt.request != request {
        return Err(Error::conflict("This key was used for a different mail change."));
    }
    let response = receipt.response.as_ref().ok_or_else(changed)?;
    Ok(connector_result(&receipt.id, response))
}
