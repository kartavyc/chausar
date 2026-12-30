//! An explicit mailbox copy, independent of autosave and of the outbox.
//! Only confirmed receipts identify managed copies. Never adopt a message
//! because a header, a search result or the caller says it belongs to us.
use super::*;
use crate::{
    adapters::{
        email,
        mail::drafts::{AppendFailure, Copy, Mailbox, changed},
    },
    connection, content_hash,
};
use chausar_kernel::{Ctx, Dispatch, Effect, Op, new_id};
use serde_json::json;
use std::time::Duration;

mod files;

const SAVE: &str = "inbox.mailbox_draft_save";
const DISCARD: &str = "inbox.mailbox_draft_discard";

#[derive(Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct MailboxDraftRequest {
    thread_id: String,
    connection_id: String,
    mail_edit: String,
    reply_revision: String,
    source: String,
    from: String,
    to: String,
    /// If opened from a local editor, compare its version throughout review.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    mail_recovery: Option<mail_recovery::MailRecoveryVersion>,
    /// In MIME order, from the selected local reply. Never accept uploaded bytes or bare ids.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    files: Vec<send::ExpectFile>,
    /// Omitted to inspect or discard the current copy.
    reply: Option<MailboxLetter>,
}

#[derive(Deserialize, Serialize, JsonSchema, PartialEq)]
#[serde(deny_unknown_fields)]
pub(super) struct MailboxLetter {
    pub subject: String,
    pub text: String,
    pub cc: Vec<String>,
    pub parent: String,
}

#[derive(Serialize, JsonSchema, PartialEq)]
#[serde(rename_all = "snake_case")]
enum MailboxComparison {
    Same,
    LocalNewer,
    Unknown,
}

#[derive(Serialize, JsonSchema)]
struct MailboxDraftReview {
    folder: String,
    previous: Option<MailboxLetter>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    previous_files: Vec<files::MailboxAttachment>,
    #[serde(skip_serializing_if = "Option::is_none")]
    comparison: Option<MailboxComparison>,
    review: String,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct MailboxDraftChange {
    request: MailboxDraftRequest,
    review: String,
}

#[derive(Serialize, JsonSchema)]
struct MailboxDraftResult {
    receipt_id: String,
}

// Same editor, different sealed revision since the confirmed save. Never
// infer ordering from the message Date, the IMAP UID or a different draft.
#[derive(Clone, Deserialize, Serialize)]
struct Origin {
    editor: String,
    revision: String,
}

#[derive(Deserialize, Serialize)]
struct Managed {
    account: String,
    parent: String,
    message_id: String,
    copy: Copy,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    origin: Option<Origin>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    files: Vec<files::Proof>,
}

struct Local {
    row: connection::Connection,
    original: mail_output::Reply,
    slot: String,
    account: String,
    revision: String,
    old: Option<(String, Managed)>,
    origin: Option<Origin>,
}

fn pending() -> Error {
    Error::conflict(
        "A mailbox draft change is unconfirmed. Check Drafts in your email app and the receipt in Activity.",
    )
}

impl MailboxDraftRequest {
    fn local(&self, ctx: &Ctx, own: Option<&str>) -> Result<Local> {
        if ctx.cancel.is_cancelled() || ctx.k.stopping().is_cancelled() {
            return Err(Error::new(chausar_kernel::Code::Cancelled, "Stopped."));
        }
        ctx.read(|db| {
            let db = db.unchecked_transaction()?;
            let ws = ctx.workspace()?;
            let t = thread(&db, ws, &self.thread_id)?;
            if mail_recovery::binding(ctx, &db, &t)? != self.mail_edit
                || t.channel != "mail"
                || t.connection_id.as_ref() != Some(&self.connection_id)
                || t.state == ThreadState::Closed
                || routing::recipient(&db, &t)? != self.to
            {
                return Err(changed());
            }
            let (revision, block) = assist::review(&db, &t)?;
            if revision != self.reply_revision
                || matches!(block, Some(assist::DraftBlock::NoContact | assist::DraftBlock::DeliveryPending))
            {
                return Err(assist::changed());
            }
            let mut origin = None;
            if let Some(expected) = &self.mail_recovery {
                let slot = expected.check(ctx, &db, &t, &revision)?;
                if let Some(letter) = &self.reply {
                    origin = mail_recovery::check_mailbox_files(ctx, &db, &slot, &self.files, letter)?
                        .map(|revision| Origin { editor: content_hash(&json!(slot)), revision });
                }
            }
            self.check_files(&db, ws)?;
            let offer = send::cc::offer(&db, &t)?;
            if offer.source != self.source
                || offer.sender != self.from
                || self.reply.as_ref().is_some_and(|r| r.parent != offer.message_id)
            {
                return Err(changed());
            }
            let original = mail_output::Reply::read(&db, &t, &offer.message_id)?;
            let row = connection::get(&db, ws, &self.connection_id)?;
            let secret = connection::secret_name(&row.id, "password");
            let credential = ctx.k.vault().revision_in(&db, &secret)?.ok_or_else(changed)?;
            let account = content_hash(&json!([self.mail_edit, credential]));
            let slot = content_hash(&json!([ws, t.id]));
            // Exclude only the first invocation of our own reserved receipt.
            // A lost response blocks even a different key, window or login.
            let mut q = db.prepare_cached(
                "SELECT id,state,response FROM receipts
                WHERE workspace_id=?1 AND tool IN (?2,?3) AND json_extract(request,'$.slot')=?4
                AND NOT (key IS ?5 AND state='sending' AND attempts=1) ORDER BY rowid DESC",
            )?;
            let mut rows = q.query(params![ws, SAVE, DISCARD, slot, own])?;
            let mut generation: Option<String> = None;
            let mut latest = None;
            while let Some(item) = rows.next()? {
                if generation.is_none() {
                    generation = Some(item.get(0)?);
                }
                match item.get::<_, String>(1)?.as_str() {
                    "sending" | "uncertain" => return Err(pending()),
                    "confirmed" if latest.is_none() => {
                        // Manual settlement is not an APPENDUID.
                        let proof: String = item.get::<_, Option<String>>(2)?.ok_or_else(pending)?;
                        let id: String = item.get(0)?;
                        let managed =
                            serde_json::from_str::<Option<Managed>>(&proof).map_err(|_| pending())?;
                        latest = Some(managed.map(|m| (id, m)));
                    }
                    _ => {}
                }
            }
            let old = latest.flatten();
            if old.as_ref().is_some_and(|(_, m)| m.account != account) {
                return Err(changed());
            }
            let revision =
                content_hash(&json!([self, account, row.updated_at, original, generation, old, origin]));
            Ok(Local { row, original, slot, account, revision, old, origin })
        })
    }

    fn verify(&self, ctx: &Ctx, local: &Local, own: Option<&str>) -> Result<()> {
        if self.local(ctx, own)?.revision != local.revision {
            return Err(changed());
        }
        Ok(())
    }

    fn message(&self, local: &Local, letter: &MailboxLetter, id: &str) -> Result<email::Send> {
        pairing::leave_out(&letter.text)?;
        pairing::leave_out(&letter.subject)?;
        if letter.text.trim().is_empty()
            || letter.text.len() > 256 * 1024
            || letter.text.contains(['\0', '\r'])
            || letter.subject.len() > 2048
            || letter.cc.len() >= 50
        {
            return Err(Error::invalid("Use a short plain text reply with up to 50 visible addresses."));
        }
        for address in &letter.cc {
            email::mailbox(address)?;
        }
        let mail: email::Send = serde_json::from_value(json!({
            "to":self.to,"cc":letter.cc.join(", "), "subject":letter.subject,"text":letter.text,
            "message_id":id,"in_reply_to":local.original.parent,"references":local.original.references
        }))?;
        Ok(mail)
    }

    fn decode(
        &self,
        raw: &[u8],
        parent: &str,
        id: &str,
    ) -> Result<(MailboxLetter, Vec<files::MailboxAttachment>)> {
        let m = mail_parser::MessageParser::default().parse(raw).ok_or_else(changed)?;
        if m.message_id() != Some(email::bare_id(id).as_str())
            || m.from().and_then(|a| a.first()?.address()) != Some(self.from.as_str())
            || m.to().and_then(|a| a.first()?.address()) != Some(self.to.as_str())
            || m.bcc().is_some()
        {
            return Err(changed());
        }
        let cc = m
            .cc()
            .into_iter()
            .flat_map(|a| a.mailboxes())
            .map(|a| a.address().map(str::to_owned).ok_or_else(changed))
            .collect::<Result<Vec<_>>>()?;
        Ok((
            MailboxLetter {
                parent: parent.into(),
                cc,
                subject: m.subject().unwrap_or_default().into(),
                text: m.body_text(0).ok_or_else(changed)?.replace("\r\n", "\n"),
            },
            files::decode(&m)?,
        ))
    }

    async fn inspect(
        &self,
        ctx: &Ctx,
    ) -> Result<(Local, Mailbox, MailboxDraftReview, Option<files::Prepared>)> {
        let local = self.local(ctx, None)?;
        let prepared = match &self.reply {
            Some(letter) => Some(self.prepare(ctx, &local, letter).await?),
            None => None,
        };
        let conn = crate::poll::hub(ctx)?.conn(ctx, local.row.clone())?;
        let mut mailbox = Mailbox::open(&conn, &|| self.verify(ctx, &local, None)).await?;
        let mut previous_files = vec![];
        let mut comparison = None;
        let previous = if let Some((_, old)) = &local.old {
            let raw = mailbox.previous(&old.copy, &old.message_id).await?;
            let (letter, parts) = self.decode(&raw, &old.parent, &old.message_id)?;
            drop(raw);
            previous_files = parts;
            files::recover(ctx, &mut previous_files, &old.files).await?;
            if let Some(proposed) = &self.reply {
                comparison = Some(if proposed == &letter && files::same(&previous_files, &self.files) {
                    MailboxComparison::Same
                } else if matches!((&old.origin, &local.origin), (Some(a), Some(b))
                    if a.editor == b.editor && a.revision != b.revision)
                {
                    MailboxComparison::LocalNewer
                } else {
                    MailboxComparison::Unknown
                });
            }
            Some(letter)
        } else {
            None
        };
        self.verify(ctx, &local, None)?;
        // The exact request includes untrimmed words and the local version.
        // Also bind types and digests from the actual reads, never MIME dates or boundaries.
        let review =
            content_hash(&json!([local.revision, mailbox.identity(), prepared.as_ref().map(|p| &p.hash)]));
        let folder = mailbox.label();
        Ok((
            local,
            mailbox,
            MailboxDraftReview { folder, previous, previous_files, comparison, review },
            prepared,
        ))
    }
}

async fn apply(ctx: &Ctx, input: MailboxDraftChange, save: bool) -> Result<MailboxDraftResult> {
    let request = input.request;
    if request.reply.is_some() != save {
        return Err(changed());
    }
    let (local, mut mailbox, shown, prepared) = request.inspect(ctx).await?;
    if shown.review != input.review || (!save && local.old.is_none()) {
        return Err(changed());
    }
    if shown.comparison == Some(MailboxComparison::Same) {
        let (receipt_id, _) = local.old.ok_or_else(changed)?;
        return Ok(MailboxDraftResult { receipt_id });
    }
    let (tool, summary) = if save {
        (SAVE, "Save a reply in mailbox Drafts")
    } else {
        (DISCARD, "Discard a reply from mailbox Drafts")
    };
    let key = format!("mailbox-draft:{}", shown.review);
    let facts = json!({"slot":local.slot,"review":shown.review,"connection_id":local.row.id});
    let receipt = ctx
        .external(tool, &key, summary, facts.clone(), || async {
            let verify = || {
                ctx.before_acting()?;
                request.verify(ctx, &local, Some(&key))
            };
            if let Err(e) = verify() {
                return Dispatch::Rejected(e);
            }
            let next = if let Some(prepared) = prepared {
                match mailbox.append(&prepared.raw, &verify).await {
                    Ok(copy) => Some(Managed {
                        account: local.account.clone(),
                        origin: local.origin.clone(),
                        parent: local.original.message_id.clone(),
                        message_id: prepared.id,
                        files: request.files.iter().map(files::Proof::new).collect(),
                        copy,
                    }),
                    Err(AppendFailure::Refused(e)) => return Dispatch::Rejected(e),
                    Err(AppendFailure::Unconfirmed) => return Dispatch::Unknown(pending().message),
                }
            } else {
                None
            };
            // A replacement must be readable and byte-identical before we touch
            // the previous copy. A partial update is never a retryable failure.
            if let Some((_, old)) = &local.old {
                let replacement = next.as_ref().filter(|m| m.message_id == old.message_id).map(|m| &m.copy);
                if let Err(e) =
                    mailbox.check_retirement(&old.copy, &old.message_id, replacement, &verify).await
                {
                    return if next.is_some() {
                        Dispatch::Unknown(pending().message)
                    } else {
                        Dispatch::Rejected(e)
                    };
                }
                if mailbox.retire(&old.copy, &verify).await.is_err() {
                    return Dispatch::Unknown(pending().message);
                }
            }
            Dispatch::Confirmed(json!(next))
        })
        .await?;
    if receipt.request != facts || receipt.response.is_none() {
        return Err(pending());
    }
    Ok(MailboxDraftResult { receipt_id: receipt.id })
}

async fn bounded<T>(task: impl Future<Output = Result<T>>) -> Result<T> {
    tokio::time::timeout(Duration::from_secs(60), task).await.map_err(|_| pending())?
}

pub(super) fn register(s: &mut Setup) {
    s.ops.add(
        Op::new(Effect::Fetch, "inbox.mailbox_draft_review", "Review a reply in mailbox Drafts")
            .ui_only()
            .owner_only(),
        |ctx: Ctx, i: MailboxDraftRequest| async move { Ok(bounded(i.inspect(&ctx)).await?.2) },
    );
    s.ops.add(
        Op::new(Effect::Send, SAVE, "Save a reply in mailbox Drafts").ui_only().owner_only(),
        |ctx: Ctx, i: MailboxDraftChange| async move { bounded(apply(&ctx, i, true)).await },
    );
    s.ops.add(
        Op::new(Effect::Delete, DISCARD, "Discard a reply from mailbox Drafts").ui_only().owner_only(),
        |ctx: Ctx, i: MailboxDraftChange| async move { bounded(apply(&ctx, i, false)).await },
    );
}

#[cfg(test)]
mod tests;
