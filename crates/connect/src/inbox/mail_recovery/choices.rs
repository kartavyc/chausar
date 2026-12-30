//! Validate named drafts and text-only copies under the editor's write lock.
use super::*;

pub(super) fn check(
    c: &Ctx,
    db: &Db,
    t: &Thread,
    s: &Slot,
    reply: &UnfinishedReply,
    copy_text_from: Option<&str>,
) -> Result<()> {
    if let Some(name) = &reply.name {
        let hidden = |ch: char| {
            ch.is_control()
                || matches!(ch, '\u{061c}'|'\u{200e}'|'\u{200f}'|'\u{202a}'..='\u{202e}'|'\u{2066}'..='\u{2069}')
        };
        if name.is_empty() || name.trim() != name || name.chars().count() > 60 || name.chars().any(hidden) {
            return Err(Error::invalid("Choose a draft name of up to 60 characters."));
        }
        pairing::leave_out(name)?;
    } else if s.id != s.root {
        return Err(assist::changed());
    }
    if copy_text_from.is_some()
        && (s.id == s.root
            || s.generation.is_some()
            || reply.text.trim().is_empty()
            || reply.cc.is_some()
            || !reply.files.is_empty()
            || reply.parent.is_some()
            || reply.subject.is_some()
            || reply.source_draft.is_some())
    {
        return Err(assist::changed());
    }
    // Body-only autosaves need not decrypt every sibling under the write lock.
    if let Some((previous, _)) = c.k.vault().versioned_in(db, &s.name())? {
        let before: UnfinishedReply =
            serde_json::from_str(previous.expose()).map_err(|_| assist::changed())?;
        if before.key == reply.key && serde_json::to_vec(&before)? != serde_json::to_vec(reply)? {
            return Err(assist::changed());
        }
        if copy_text_from.is_none() && before.name == reply.name {
            return Ok(());
        }
    }
    let items = copies(c, db, t, s)?;
    if s.id != s.root && items.iter().filter(|item| item.id != s.root && item.id != s.id).count() >= 20 {
        return Err(Error::invalid("Discard a local draft before creating another one."));
    }
    // A different window may have changed or submitted the source since the
    // chooser opened. Compare it in the same transaction that creates the copy.
    if let Some(version) = copy_text_from {
        let source = items
            .iter()
            .find(|item| s.version_for(&item.id, Some(&item.generation)) == version)
            .ok_or_else(assist::changed)?;
        if source.id == s.id
            || source.reply.text != reply.text
            || source.reply.revision != reply.revision
            || submitted(db, t, &source.reply.key)?
        {
            return Err(assist::changed());
        }
    }
    for LocalCopy { id, reply: other, .. } in items {
        if id != s.id {
            if other.key == reply.key {
                return Err(assist::changed());
            }
            if let (Some(a), Some(b)) = (&reply.name, other.name)
                && a.to_lowercase() == b.to_lowercase()
            {
                return Err(Error::conflict("Choose a different draft name for this conversation."));
            }
        }
    }
    Ok(())
}
