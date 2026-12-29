//! Fetch separately so building or displaying an approval never contacts the mail server.
use super::*;
use chausar_kernel::{Facts, shown::Shown};

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct CheckMailFolder {
    /// Use the exact connection and folder ID from mail.folders.
    connection_id: String,
    folder: String,
}

#[derive(Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct MailFolderDeletion {
    connection_id: String,
    account_id: String,
    folder: String,
    /// The exact reference from mail.review_folder_deletion.
    review: String,
}

pub(super) fn revision(c: &Conn) -> Result<String> {
    c.ctx.read(|db| attachment::credential_revision(&c.ctx, db, &c.row.id))
}

fn connection(ctx: &Ctx, id: &str, folder: &str) -> Result<Conn> {
    if !matches!(ctx.actor, Actor::Agent { .. }) {
        return Err(Error::new(Code::Denied, "Only an agent can request this folder review."));
    }
    if !folders::valid_id(folder) {
        return Err(stale());
    }
    let row = crate::who::account(ctx, id).ok_or_else(stale)?;
    let c = crate::poll::hub(ctx)?.conn(ctx, row)?;
    verify_account(&c)?;
    c.ctx.read(|db| check_folder_change(db, &c, folder))?;
    Ok(c)
}

impl CheckMailFolder {
    fn content(&self, c: &Conn, credential: &str) -> String {
        crate::content_hash(&json!([email::binding(&c.row), self.folder, credential]))
    }

    fn facts(&self, ctx: &Ctx) -> Result<Facts> {
        let c = connection(ctx, &self.connection_id, &self.folder)?;
        let key = crate::connection::secret_name(&c.row.id, "password");
        let credential = ctx.read(|db| ctx.k.vault().revision_in(db, &key))?.ok_or_else(stale)?;
        Ok(Facts {
            connector: Some("mail".into()),
            account: Some(crate::who::account_name(&c.row)),
            object_id: Some(self.folder.clone()),
            content: Some(self.content(&c, &credential)),
            ..Facts::default()
        })
    }
}

impl MailFolderDeletion {
    fn checked(&self, ctx: &Ctx) -> Result<Conn> {
        let c = connection(ctx, &self.connection_id, &self.folder)?;
        if c.row.account.as_ref().is_none_or(|a| a.id != self.account_id)
            || self.review.len() != 64
            || !self.review.bytes().all(|b| b.is_ascii_hexdigit())
        {
            return Err(stale());
        }
        Ok(c)
    }

    fn facts(&self, c: &Conn) -> Result<Facts> {
        let account_name = crate::who::account_name(&c.row);
        let source = &self.folder;
        Ok(Facts {
            summary: Some(format!("Delete mail folder {source} in {account_name}")),
            account: Some(account_name),
            connector: Some("mail".into()),
            object_id: Some(self.folder.clone()),
            content: Some(crate::content_hash(&json!([
                self,
                email::binding(&c.row),
                c.row.config,
                c.row.updated_at,
                c.row.state,
                revision(c)?
            ]))),
            ..Facts::default()
        })
    }
}

pub(super) fn register(s: &mut Setup) {
    s.ops.add(
        Op::new(Effect::Fetch, "mail.review_folder_deletion", "Check an empty mail folder for deletion")
            .owner_only()
            .facts_in(|ctx, input| async move {
                // A scoped denial still applies if the account or folder cannot be read.
                let folder = input["folder"].as_str().map(str::to_owned);
                parse::<CheckMailFolder>(input).and_then(|i| i.facts(&ctx)).unwrap_or_else(|e| Facts {
                    connector: Some("mail".into()),
                    object_id: folder,
                    unread: Some(e),
                    ..Facts::default()
                })
            })
            .shows_or(|ctx, input| async move {
                let i: CheckMailFolder = parse(input)?;
                let c = connection(&ctx, &i.connection_id, &i.folder)?;
                Ok(vec![
                    Shown::new("Account", crate::who::account_name(&c.row)),
                    Shown::new("Folder", i.folder),
                    Shown::new("After your yes", "Chausar will check this folder on the mail server. Deleting it needs a separate approval."),
                ])
            })
            .describe("Check a user-created IMAP folder from mail.folders. Pass the whole result unchanged to mail.delete_folder to request the owner's approval."),
        |ctx: Ctx, i: CheckMailFolder| async move {
            let c = connection(&ctx, &i.connection_id, &i.folder)?;
            let account_id = c.row.account.as_ref().ok_or_else(stale)?.id.clone();
            let before = revision(&c)?;
            if ctx.agreed()?.is_some_and(|facts| facts.content != Some(i.content(&c, &before))) {
                return Err(stale());
            }
            let mut m = open_account(&c).await?;
            let change = Edit::Delete { folder: i.folder.clone() };
            let prepared = prepare(&c, &mut m, &change).await?;
            if before != revision(&c)? {
                return Err(stale());
            }
            check_pending(&c, "", &prepared.review)?;
            Ok(MailFolderDeletion {
                connection_id: i.connection_id,
                account_id,
                folder: i.folder,
                review: prepared.review.seen,
            })
        },
    );
    s.ops.add(
        Op::new(Effect::Delete, "mail.delete_folder", "Delete one empty mail folder")
            .owner_only()
            .describe("Request deletion using the unchanged result of mail.review_folder_deletion. Never retry an uncertain result.")
            .owners_yes("Approve only if you created this folder and want to delete it permanently.")
            .fixed_approval()
            .facts_in(|ctx, input| async move {
                parse::<MailFolderDeletion>(input)
                    .and_then(|i| i.facts(&i.checked(&ctx)?))
                    .unwrap_or_else(|e| Facts { unread: Some(e), ..Facts::default() })
            })
            .shows_or(|ctx, input| async move {
                let i: MailFolderDeletion = parse(input)?;
                let c = i.checked(&ctx)?;
                Ok(vec![
                    Shown::new("Account", crate::who::account_name(&c.row)),
                    Shown::new("Folder", i.folder),
                    Shown::new("Before deleting", "Chausar checks that the folder is still empty just before deletion. IMAP cannot lock it between the check and deletion. New mail or a replacement folder could be deleted in that gap."),
                ])
            }),
        |ctx: Ctx, i: MailFolderDeletion| async move {
            let c = i.checked(&ctx)?;
            let approval = ctx.approval().ok_or_else(stale)?;
            if ctx.agreed()?.ok_or_else(stale)?.content != i.facts(&c)?.content {
                return Err(stale());
            }
            let input = Apply {
                connection_id: i.connection_id,
                account_id: i.account_id,
                change: Edit::Delete { folder: i.folder.clone() },
                review: Review { source: Some(i.folder), destination: None, seen: i.review },
                key: format!("agent-{}", crate::content_hash(&json!(approval))),
            };
            apply(&ctx, &c, input).await
        },
    );
}
