//! A reviewed file selection travels with the reply. Old callers may still
//! send digest-only files. They cannot replace a versioned selection.
use super::{ExpectFile, Message, Parts, SendInput, Thread};
use crate::{attach, connection, inbox::send};
use chausar_kernel::{Actor, Ctx, Error, Result, Role, Tx, kernel::TaskPeople};
use serde_json::json;
use std::collections::HashSet;

pub fn selected(files: &[ExpectFile]) -> bool {
    files.iter().any(|f| f.version.is_some())
}

pub fn changed() -> Error {
    Error::conflict("The selected files or their sharing restrictions changed. Review the attachments again.")
}

fn unavailable() -> Error {
    Error::conflict("Check the recipient and sending account before attaching files to a direct email reply.")
}

pub fn available(c: &Ctx, t: &Thread) -> bool {
    let Some(id) = t.connection_id.as_deref() else { return false };
    if matches!(c.actor, Actor::Person { role: Role::Viewer, .. })
        || t.group_chat
        || t.person_id.is_none()
        || !send::EMAIL.contains(&t.channel.as_str())
        || c.k.ops().get("files.read").is_none()
    {
        return false;
    }
    // No stand-in connector or fallback account for a reviewed email.
    let Some((_, manifest)) = c.k.ext::<crate::hub::Hub>().and_then(|hub| hub.connector(&t.channel).ok())
    else {
        return false;
    };
    if !manifest
        .verbs
        .iter()
        .any(|verb| verb.name == "send" && verb.input_schema.pointer("/properties/attachments").is_some())
    {
        return false;
    }
    send::recipient(c, t).is_ok_and(|address| {
        let Some((user, domain)) = address.split_once('@') else { return false };
        !user.is_empty()
            && !domain.is_empty()
            && !domain.contains('@')
            && !address.contains([',', ';', '<', '>'])
            && !address.chars().any(|c| c.is_whitespace() || c.is_control())
    }) && c
        .read(|db| connection::get(db, &t.workspace_id, id))
        .is_ok_and(|row| row.connector == t.channel && !row.orphaned && connection::works(&row))
}

pub fn validate(parts: &Parts) -> Result<()> {
    if !selected(&parts.expect) {
        return Ok(());
    }
    let mut seen = HashSet::new();
    let mut names = HashSet::new();
    if parts.files.len() != parts.expect.len()
        || parts.files.len() > attach::MOST_FILES
        || !parts.attachments.is_empty()
        || parts.template.is_some()
        || !parts.files.iter().zip(&parts.expect).all(|(id, f)| {
            f.version.is_some_and(|v| v > 0)
                && f.id == *id
                && seen.insert(id)
                && names.insert(f.name.to_lowercase())
                && f.path.as_ref().is_some_and(|p| !p.is_empty())
                && !f.name.is_empty()
                && !f.name.chars().any(char::is_control)
                && f.sha256.len() == 64
        })
    {
        return Err(changed());
    }
    Ok(())
}

/// Presence of this independent binding guards against a missing or damaged
/// list being mistaken for a legacy, unpinned draft.
pub fn review(files: &[String], expect: &[ExpectFile]) -> String {
    crate::content_hash(&json!([files, expect]))
}

pub fn saved(m: &Message) -> Result<(Vec<String>, Vec<ExpectFile>)> {
    let files: Vec<String> = m
        .meta
        .get("files")
        .cloned()
        .map(serde_json::from_value)
        .transpose()
        .map_err(|_| changed())?
        .unwrap_or_default();
    let expected: Vec<ExpectFile> = m
        .meta
        .get("expect")
        .cloned()
        .map(serde_json::from_value)
        .transpose()
        .map_err(|_| changed())?
        .unwrap_or_default();
    if (selected(&expected) || m.meta.get("file_review").is_some())
        && m.meta["file_review"] != review(&files, &expected)
    {
        return Err(changed());
    }
    Ok((files, expected))
}

pub fn new_reply(c: &Ctx, i: &SendInput, t: Option<&Thread>) -> Result<()> {
    if !selected(&i.expect) {
        return Ok(());
    }
    let t = t.ok_or_else(unavailable)?;
    if !available(c, t)
        || i.route.is_none()
        || i.reply_revision.is_none()
        || i.to.as_ref().is_some_and(|to| {
            !send::recipient(c, t).is_ok_and(|address| send::same_address(&t.channel, &address, to))
        })
        || i.channel.as_ref().is_some_and(|channel| channel != &t.channel)
    {
        return Err(unavailable());
    }
    c.read(|db| {
        super::super::routing::check(db, t, i.route.as_deref())?;
        super::super::assist::check(db, t, i.reply_revision.as_deref().ok_or_else(unavailable)?)
    })
}

pub fn metadata(tx: &chausar_kernel::rusqlite::Connection, ws: &str, expected: &[ExpectFile]) -> Result<()> {
    if !selected(expected) {
        return Ok(());
    }
    for e in expected {
        if !chausar_files::store::sendable_revision(
            tx,
            ws,
            &e.id,
            e.version.ok_or_else(changed)?,
            &e.sha256,
            e.path.as_deref().ok_or_else(changed)?,
            &e.name,
        )
        .unwrap_or(false)
        {
            return Err(changed());
        }
    }
    Ok(())
}

/// The dispatcher is a job. Keep its file reads under the original actor,
/// including a still-current workspace grant for a paired member.
pub fn authority(c: &Ctx, tx: &Tx, ws: &str) -> Result<String> {
    let grant = match &c.actor {
        Actor::Owner | Actor::Agent { .. } | Actor::Workflow { .. } => None,
        Actor::Person { device_id, role: Role::Member } if tx.member_can_write(device_id, ws)? => {
            let roster = c.k.ext::<TaskPeople>().ok_or_else(unavailable)?;
            Some(roster.0(tx, ws, &c.actor)?.into_iter().find(|p| p.mine).ok_or_else(unavailable)?.key)
        }
        _ => return Err(unavailable()),
    };
    Ok(crate::content_hash(&json!([ws, c.actor, grant])))
}

pub fn reading_as(ctx: &Ctx, m: &Message, parts: &Parts, scheduled: Option<&Actor>) -> Result<Ctx> {
    if !selected(&parts.expect) {
        return Ok(ctx.clone());
    }
    let mut reader = ctx.clone();
    if m.delivery == Some(super::super::OutboxState::Queued) {
        if matches!(&ctx.actor, Actor::System {name} if name==send::DISPATCH_JOB) {
            reader = reader.with_actor(scheduled.cloned().ok_or_else(unavailable)?);
        }
        let ws = ctx.workspace()?;
        reader.write(|tx| {
            if m.meta["file_reader"] != authority(&reader, tx, ws)? {
                return Err(unavailable());
            }
            Ok(())
        })?;
    }
    if matches!(reader.actor, Actor::System { .. }) {
        return Err(unavailable());
    }
    Ok(reader)
}

#[cfg(test)]
mod tests {
    use super::super::{ExpectFile, Parts};
    use chausar_kernel::{Code, testkit};
    use serde_json::json;

    #[tokio::test]
    async fn a_selected_revision_is_refused_once_the_file_has_a_newer_one() {
        let k = testkit::kernel(vec![Box::new(chausar_files::FilesModule::default())]).await;
        let owner = testkit::owner(&k);
        let f = owner.call("files.write", json!({"path": "Quote.txt", "text": "price 100"})).await.unwrap();
        let parts = Parts {
            text: "The quote is attached.".into(),
            channel: "gmail".into(),
            connection: None,
            subject: None,
            reply: None,
            template: None,
            attachments: vec![],
            files: vec![f["id"].as_str().unwrap().into()],
            expect: vec![serde_json::from_value::<ExpectFile>(f.clone()).unwrap()],
        };
        assert!(parts.load(&owner).await.is_ok());
        owner.call("files.write", json!({"path": "Quote.txt", "text": "price 120"})).await.unwrap();
        let Err(refused) = parts.load(&owner).await else { panic!("the old revision was loaded") };
        assert_eq!(refused.code, Code::Conflict);
        k.shutdown().await;
    }
}
