//! Resolve against this one Inbox conversation at read time. A later opt-in
//! can supply missing context without replaying inbound events or copying text.
use crate::inbox::{Direction, Message, OutboxState};
use serde_json::json;
use std::collections::{BTreeMap, HashMap};

pub(crate) fn link(messages: &mut [Message]) {
    let mut known = HashMap::new();
    let mut sent = BTreeMap::new();
    for (i, m) in messages.iter().enumerate() {
        if m.direction == Direction::Out {
            if m.author != "linked_device"
                && (m.delivery != Some(OutboxState::Sent) || m.external_id.is_none())
            {
                continue;
            }
            // WAHA has second precision. Never break ties by import order.
            sent.entry(m.sent_at / chausar_kernel::SECOND).and_modify(|v| *v = None).or_insert(Some(i));
        }
        for key in [m.external_id.as_deref(), m.meta["whatsapp_stanza"].as_str()].into_iter().flatten() {
            known.entry(key.to_owned()).and_modify(|v| *v = None).or_insert(Some(i));
        }
    }
    for i in 0..messages.len() {
        let m = &messages[i];
        if m.direction != Direction::In {
            continue;
        }
        let (target, basis) = match &m.meta["whatsapp_quote"] {
            serde_json::Value::String(key) => (known.get(key).copied().flatten(), "quoted"),
            serde_json::Value::Bool(false) => {
                let latest = sent
                    .range(..=m.sent_at / chausar_kernel::SECOND)
                    .next_back()
                    .and_then(|(_, index)| *index);
                (latest, "preceding")
            }
            // Unresolved quotes and old imports with no quote information stay unlinked.
            _ => continue,
        };
        if let Some(j) = target
            && messages[j].sent_at < m.sent_at
            && m.meta["quote_from_me"]
                .as_bool()
                .is_none_or(|ours| ours == (messages[j].direction == Direction::Out))
        {
            messages[i].meta["reply_to_message_id"] = json!(messages[j].id);
            messages[i].meta["reply_basis"] = json!(basis);
        }
    }
}
