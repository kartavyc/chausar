//! Only the reviewed citation enters the saved Markdown. Look up each
//! temporary identity through the caller's local, policy-checked record read.
use chausar_kernel::{Actor, Code, Ctx, Error, Result, base};
use chrono::DateTime;
use chrono_tz::Tz;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::HashSet;

#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct ReportEvidence {
    id: String,
    version: u32,
}

pub(crate) fn changed() -> Error {
    Error::conflict("Check the selected research sources again. Your report hasn’t changed.")
        .data(json!({"source":"research"}))
}

// Match reportText on the whole citation. Its fixed prefix means the
// Markdown escapes for a leading dash or number can never apply here.
pub(crate) fn plain(text: &str) -> String {
    let mut out = String::new();
    for ch in text.chars() {
        match ch {
            '\u{061c}' | '\u{200e}' | '\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2066}'..='\u{2069}' => {
                out.push(' ')
            }
            c if c.is_control() => out.push(' '),
            c => {
                if r"\`*_{}[]()<>#|~!&+".contains(c) {
                    out.push('\\');
                }
                out.push(c);
            }
        }
    }
    out
}

fn citation(row: &Value, timezone: &str, zone: Tz) -> Option<[String; 2]> {
    let title = row["title"].as_str()?;
    let captured = &row["fields"]["captured_at"];
    let at = if captured.is_null() { row["updated_at"].as_i64()? } else { captured.as_i64()? };
    let local = DateTime::from_timestamp_millis(at)?.with_timezone(&zone);
    let date = local.format("%Y-%m-%d %H:%M");
    let (en, hi) = if captured.is_null() {
        ("Updated on", "बदला गया")
    } else {
        ("Captured on", "दर्ज किया गया")
    };
    let (name_en, name_hi) =
        if title.is_empty() { ("Untitled", "बिना नाम") } else { (title, title) };
    Some([
        plain(&format!("Saved evidence · {name_en} · {en} {date} · {timezone}")),
        plain(&format!("सहेजा गया सबूत · {name_hi} · {date} को {hi} · {timezone}")),
    ])
}

pub(crate) async fn verify(c: &Ctx, records: &[ReportEvidence], format: &str, body: &str) -> Result<()> {
    if !matches!(c.actor, Actor::Owner) || c.model_request().is_some() || c.approval().is_some() {
        return Err(Error::new(Code::Denied, "Only the owner can check research sources for a report."));
    }
    let mut ids = HashSet::new();
    if format != "markdown"
        || !(1..=5).contains(&records.len())
        || records.iter().any(|item| item.id.trim().is_empty() || item.version == 0 || !ids.insert(&item.id))
    {
        return Err(Error::invalid("Choose one to five different saved sources for a Markdown report."));
    }
    let ws = c.workspace()?;
    let timezone = c.read(|db| Ok(base::workspace(db, ws)?.timezone))?;
    let zone = timezone.parse().map_err(|_| changed())?;
    let mut lines = body.lines().filter_map(|line| line.strip_prefix("- "));
    let local = c.clone().without_optional_fetches();
    for item in records {
        let row = Box::pin(local.call("objects.get", json!({"id":item.id}))).await.map_err(|_| changed())?;
        if row["workspace_id"] != ws
            || row["id"] != item.id
            || row["type"] != "evidence"
            || row["version"] != item.version
            || row["archived"] != false
            || !row["merged_into"].is_null()
        {
            return Err(changed());
        }
        // Match distinct lines in selection order. The optional finding belongs
        // to the owner, but the complete escaped source suffix belongs to the record.
        let [en, hi] = citation(&row, &timezone, zone).ok_or_else(changed)?;
        if !lines.any(|line| {
            line.strip_suffix(&en).is_some_and(|prefix| prefix.is_empty() || prefix.ends_with(" · Source · "))
                || line
                    .strip_suffix(&hi)
                    .is_some_and(|prefix| prefix.is_empty() || prefix.ends_with(" · स्रोत · "))
        }) {
            return Err(changed());
        }
    }
    Ok(())
}
