//! A sender confirms by replying to the code message itself. The provider supplies
//! the parent ID. Quoted words, forwards, imports and an ordinary yes prove nothing.
use super::*;

pub(super) fn credential(ctx: &Ctx, db: &rusqlite::Connection, account: &Account) -> Result<Option<String>> {
    let revision = |field| ctx.k.vault().revision_in(db, &connection::secret_name(&account.id, field));
    let token = revision("token")?;
    if account.connector == "telegram" {
        return Ok(token);
    }
    Ok(token.zip(revision("app_secret")?).map(|both| crate::content_hash(&json!(both))))
}

impl Offer {
    /// Apply the very same checks to identification and confirmation, inside the filing write.
    pub(super) fn check(
        &self,
        ctx: &Ctx,
        tx: &Tx,
        c: &Account,
        it: &Inbound,
    ) -> Result<Option<(Target, String)>> {
        let ws = &c.workspace_id;
        let Ok(t) = target(tx, ws, &self.thread_id) else { return Ok(None) };
        let Some(token) = credential(ctx, tx, &t.account)? else { return Ok(None) };
        if !ctx.k.ext::<Session>().is_some_and(|s| Arc::ptr_eq(&s, &self.session))
            || t.account.id != c.id
            || ingest::source(&t.account) != ingest::source(c)
            || !same_chat(&c.connector, &it.from, &t.address)
            || it.thread != t.thread.external_thread
            || it.meta["pairing_excluded"] == true
            || (c.connector == "whatsapp"
                && it.meta["phone_number_id"].as_str() != t.account.account.as_ref().map(|a| a.id.as_str()))
            || t.stamp(Some(&token)) != self.stamp
            || self.issuer.as_ref().is_some_and(|i| !i.stands(tx))
            || !agent_works(tx, ws, &self.agent_id)
        {
            return Ok(None);
        }
        Ok(Some((t, token)))
    }
}

/// Return true only for a control reply. Unrelated messages still belong in the inbox.
pub(in crate::inbox) fn confirm(ctx: &Ctx, tx: &Tx, c: &Account, it: &Inbound) -> Result<bool> {
    let words = it.text.trim();
    if !(words.eq_ignore_ascii_case("Confirm pairing") || words == "जोड़ने की पुष्टि करें")
        || it.group
        || !it.attachments.is_empty()
        || !CHANNELS.contains(&c.connector.as_str())
        || !same_chat(&c.connector, &it.thread, &it.from)
        || it.meta["pairing_excluded"] == true
    {
        return Ok(false);
    }
    let Some(parent) = it.meta["context_id"].as_str() else { return Ok(false) };
    let ws = &c.workspace_id;
    let pending = offers().values_mut().find_map(|slot| {
        if slot.workspace_id != *ws {
            return None;
        }
        let offer = slot.offer.take_if(|o| match &o.step {
            Step::Code => false,
            Step::Reply { connection, message } => *connection == c.id && message == parent,
        })?;
        (tx.now < slot.until).then_some(offer)
    });
    let Some(offer) = pending else { return Ok(false) };
    let Some((t, token)) = offer.check(ctx, tx, c, it)? else { return Ok(true) };
    // If the write filing the code rolled back, its in-memory state alone cannot prove anything.
    if !tx.query_row(
        "SELECT EXISTS(SELECT 1 FROM inbox_seen WHERE workspace_id=? AND source=?
         AND external_id=? AND message_id IS NULL)",
        params![ws, ingest::source(c), parent],
        |r| r.get::<_, bool>(0),
    )? {
        return Ok(true);
    }
    tx.execute(
        "UPDATE inbox_threads SET assigned_agent=?, updated_at=?
         WHERE id=? AND workspace_id=? AND group_chat=0",
        params![offer.agent_id, tx.now, t.thread.id, ws],
    )?;
    if c.connector == "telegram" {
        telegram::paired(tx, &t, &offer, &token)?;
    }
    // They did write, and what the previous agent had planned to send is not the new one's.
    ingest::stop_follow_ups(tx, &t.thread.id, "They replied.")?;
    tx.emit(NewEvent::new(
        ws,
        "inbox",
        "assigned",
        &t.thread.id,
        json!({ "agent_id": offer.agent_id, "previous_agent_id": t.thread.assigned_agent, "by": "sender" }),
    ))?;
    Ok(true)
}
