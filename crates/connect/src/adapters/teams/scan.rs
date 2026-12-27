//! Resume a Teams scan within the same time window when a polling batch fills.

use super::*;
use serde::Serialize;
use std::collections::{BTreeMap, VecDeque};

#[derive(Clone, Deserialize, Serialize)]
pub(crate) struct Scan {
    pub through: Ms,
    next_chats: Option<String>,
    chats: VecDeque<DirectChat>,
    next_messages: Option<String>,
}

impl Scan {
    fn pending(&self) -> bool {
        !self.chats.is_empty() || self.next_chats.is_some()
    }
}

impl Graph<'_> {
    pub(crate) async fn scan(&self, on: &Enrollment, through: Ms) -> Result<(Vec<Inbound>, Option<Scan>)> {
        let listing = self.chats_url(true, "50")?;
        let mut scan = on.scan.clone().unwrap_or_else(|| Scan {
            through,
            next_chats: Some(listing.to_string()),
            chats: VecDeque::new(),
            next_messages: None,
        });
        let after = on.since();
        let mut items = Vec::new();
        let mut bytes = 0;
        for _ in 0..MAX_PAGES {
            if let Some(chat) = scan.chats.front() {
                let endpoint = self.updated_messages_url(&chat.id, after)?;
                let url = scan
                    .next_messages
                    .as_deref()
                    .map_or_else(|| Ok(endpoint.clone()), |link| continuation(&endpoint, link))?;
                let page = self.checked_page(url.clone(), &on.id).await?;
                let inbound: Vec<_> = values(&page)?
                    .iter()
                    .filter_map(|v| chat.updated(v, on, after))
                    .filter(|(item, modified)| item.sent_at <= scan.through && *modified <= scan.through)
                    .map(|(item, _)| item)
                    .collect();
                let size: usize = inbound.iter().map(|item| item.text.len()).sum();
                if size > MAX_PASS_BYTES {
                    return Err(unavailable());
                }
                if bytes + size > MAX_PASS_BYTES {
                    // Leave this page for the next batch, so its messages and cursor commit together.
                    break;
                }
                items.extend(inbound);
                bytes += size;
                scan.next_messages = next_page(&endpoint, &url, &page)?.map(|next| next.to_string());
                if scan.next_messages.is_none() {
                    scan.chats.pop_front();
                }
            } else if let Some(link) = &scan.next_chats {
                let url = continuation(&listing, link)?;
                let page = self.checked_page(url.clone(), &on.id).await?;
                let rows = values(&page)?;
                if rows.len() > 50 {
                    return Err(unavailable());
                }
                let mut chats = BTreeMap::new();
                for chat in rows.iter().filter_map(|row| DirectChat::read(row, &on.account)) {
                    if chats.insert(chat.id.clone(), chat.clone()).is_some_and(|prior| prior != chat) {
                        return Err(unavailable());
                    }
                }
                scan.chats = chats.into_values().collect();
                scan.next_chats = next_page(&listing, &url, &page)?.map(|next| next.to_string());
            } else {
                break;
            }
        }
        items.sort_by(|a, b| {
            (a.sent_at, &a.external_id, a.meta["teams_edited_at"].as_i64()).cmp(&(
                b.sent_at,
                &b.external_id,
                b.meta["teams_edited_at"].as_i64(),
            ))
        });
        Ok((items, scan.pending().then_some(scan)))
    }
}
