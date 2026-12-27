use super::{RemoteEvent, hub, managed};
use crate::connection::Connection;
use chausar_kernel::{Ctx, Ms, Result};
use serde_json::{Value, json};
use std::collections::HashSet;

#[derive(Default)]
pub(super) struct Pages {
    cursor: Option<String>,
    seen: HashSet<String>,
}

impl Pages {
    pub fn complete(&self) -> bool {
        self.cursor.is_none()
    }

    pub fn cursor(&self) -> Option<&str> {
        self.cursor.as_deref()
    }

    pub fn advance(&mut self, next: &Value) -> Result<()> {
        self.cursor = match next {
            Value::Null => None,
            Value::String(next)
                if !next.trim().is_empty() && self.seen.len() < 19 && self.seen.insert(next.clone()) =>
            {
                Some(next.clone())
            }
            _ => return Err(managed::changed()),
        };
        Ok(())
    }

    pub async fn events(
        &mut self,
        ctx: &Ctx,
        row: &Connection,
        external: &str,
        from: Ms,
        to: Ms,
    ) -> Result<Vec<RemoteEvent>> {
        let mut input = json!({"calendar_id": external, "from": from, "to": to});
        if let Some(cursor) = self.cursor() {
            input["cursor"] = json!(cursor);
        }
        let mut page = crate::tools::run(ctx, &hub(ctx)?, row.clone(), "events", input).await?;
        let events: Vec<RemoteEvent> =
            serde_json::from_value(page["events"].take()).map_err(|_| managed::changed())?;
        if events.iter().any(|e| {
            e.external_id.trim().is_empty() || (!e.cancelled && (e.start_at == 0 || e.end_at <= e.start_at))
        }) {
            return Err(managed::changed());
        }
        self.advance(&page["next"])?;
        Ok(events)
    }
}
