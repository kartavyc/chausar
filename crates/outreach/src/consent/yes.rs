//! What the owner reads before an agent records that someone agreed (docs/design/what-a-yes-covers.md):
//! who by address and record, what they agreed to and on which channel, their words whole, where and
//! when they said them, and what Chausar may send them from then on. A refusal is never asked: it
//! only makes Chausar send less.

use super::{ConsentRecordInput, GivenBy};
use chausar_kernel::rusqlite::OptionalExtension;
use chausar_kernel::shown::Shown;
use chausar_kernel::{Ctx, Result};
use serde_json::Value;

pub(super) async fn record(c: Ctx, v: Value) -> Result<Vec<Shown>> {
    let i: ConsentRecordInput = chausar_kernel::op::parse(v)?;
    let mut out = vec![];
    if let Some(a) = i.address.as_deref().filter(|a| !a.trim().is_empty()) {
        out.push(Shown::new("Who", a.to_string()));
    }
    if let Some(about) = &i.about {
        let title: Option<String> = c.read(|db| {
            Ok(db
                .query_row("SELECT title FROM objects WHERE id=?", [&about.id], |r| r.get(0))
                .optional()
                .unwrap_or(None))
        })?;
        out.push(Shown::new("Record", title.unwrap_or_else(|| about.id.clone())));
    }
    out.push(match i.granted {
        true => Shown::new("They", "Agreed"),
        false => Shown::new("They", "Refused"),
    });
    out.push(Shown::new("To", i.purpose.clone()));
    if let Some(ch) = &i.channel {
        out.push(Shown::new("Channel", ch.clone()));
    }
    out.push(Shown { written: true, ..Shown::new("Their words", i.evidence.text.clone()) });
    out.push(Shown::new("Where they said it", i.evidence.source.clone()));
    if let Some(v) = &i.evidence.version {
        out.push(Shown::new("Wording they were shown", v.clone()));
    }
    out.push(match i.evidence.given_by {
        GivenBy::Person => Shown::new("Said by", "The person themselves"),
        GivenBy::Other => Shown::new("Said by", "Someone else, or it is not stated"),
    });
    out.push(Shown::new(
        "Checked",
        "Chausar has not compared these words with any message: they are as the agent gave them.",
    ));
    out.push(if i.granted {
        Shown::new(
            "After your yes",
            "Messages for this purpose may be sent to them on this channel from now on, until they say stop.",
        )
    } else {
        Shown::new("After your yes", "Nothing for this purpose is sent to them any more.")
    });
    Ok(out)
}
