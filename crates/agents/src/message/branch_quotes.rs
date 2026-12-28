use super::{Part, quotes, set_part};
use crate::conversation;
use chausar_kernel::{Code, Ms, Result, Tx, json_col};
use std::collections::HashMap;

pub(super) struct CopiedMessage {
    pub(super) id: String,
    pub(super) source_revision: Ms,
    pub(super) revision: Ms,
}

pub(super) fn remap(tx: &Tx, branch: &str, copied: &HashMap<String, CopiedMessage>) -> Result<()> {
    let mut q = tx.prepare_cached(
        "SELECT p.message_id, p.idx, p.body FROM messages m JOIN message_parts p ON p.message_id=m.id
         WHERE m.conversation_id=? AND p.body->>'$.type'='message_quote'",
    )?;
    let parts: Vec<(String, u32, Part)> = q
        .query_map([branch], |r| Ok((r.get(0)?, r.get(1)?, json_col(r, "body")?)))?
        .collect::<rusqlite::Result<_>>()?;
    if parts.is_empty() {
        return Ok(());
    }

    let chat = conversation::get(tx, branch)?;
    for (id, idx, part) in parts {
        let Part::MessageQuote { mut quote } = part else { continue };
        if let Some(source) = copied.get(&quote.message_id).filter(|m| m.source_revision == quote.revision) {
            quote.message_id.clone_from(&source.id);
            quote.revision = source.revision;
            match quotes::check(tx, &chat, std::slice::from_ref(&quote)) {
                Ok(()) => {
                    set_part(tx, &id, idx, &Part::MessageQuote { quote })?;
                    continue;
                }
                Err(e) if matches!(e.code, Code::Conflict | Code::InvalidInput) => {}
                Err(e) => return Err(e),
            }
        }
        // Keep the comment and the unavailable state without retaining a pointer outside the branch.
        quote.message_id = "unavailable".into();
        quote.revision = 0;
        set_part(tx, &id, idx, &Part::MessageQuote { quote })?;
    }
    Ok(())
}
