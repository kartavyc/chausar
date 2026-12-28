use super::{PLAYBOOK, address, offer};
use chausar_kernel::{Code, Releasing, Result, Withheld};
use rusqlite::{Connection, params};
use serde_json::Value;

const NEEDS_LINK: &str = "The fee letter still needs to be linked to the candidate file.";

pub(crate) fn withheld(
    db: &Connection,
    ws: &str,
    record: &str,
    fields: &Value,
    message: &Releasing<'_>,
) -> Result<Option<Withheld>> {
    let Some(draft) = &message.prepared else { return Ok(None) };
    let linked = fields["asked"] == "fee" && fields["asked_sequence"].as_str() == Some(draft.sequence);
    let (fee, version, subject, body, single_step, author): (
        bool,
        Option<String>,
        Option<String>,
        String,
        bool,
        String,
    ) = db.query_row(
        "SELECT EXISTS(SELECT 1 FROM json_each(st.only_while) rule WHERE rule.value ->> '$.id'=?4
                          AND rule.value ->> '$.field'='asked' AND rule.value ->> '$.is'='fee'),
                    (SELECT rule.value ->> '$.is' FROM json_each(st.only_while) rule
                     WHERE rule.value ->> '$.id'=?4 AND rule.value ->> '$.field'='asked_version'),
                    st.subject, st.text, st.n=1 AND NOT EXISTS(
                       SELECT 1 FROM outreach_steps other WHERE other.workspace_id=st.workspace_id
                         AND other.sequence_id=st.sequence_id AND other.n<>1), seq.created_by
             FROM outreach_steps st JOIN outreach_sequences seq ON seq.workspace_id=st.workspace_id
                 AND seq.id=st.sequence_id
             WHERE st.workspace_id=?1 AND st.sequence_id=?2 AND st.id=?3",
        params![ws, draft.sequence, draft.step, record],
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?)),
    )?;
    if !fee && !linked && !from_fee_workflow(db, ws, &author)? {
        return Ok(None);
    }
    let stale = || {
        Some(Withheld::Never(
            "This fee letter is out of date. Prepare a new fee letter before sending.".into(),
        ))
    };
    let Some(version) = version.as_deref().filter(|_| fee && single_step) else { return Ok(stale()) };
    if message.purpose != "service" || message.files {
        return Ok(stale());
    }

    // The stored quote version includes the installation ID. Only the installation that
    // produced the quote can match, even if two desks have the same mailbox and price.
    let mut query = db.prepare_cached(
        "SELECT id FROM market_installations WHERE workspace_id=?1 AND kind='playbook' AND ref_id=?2
           AND state='active'",
    )?;
    let installations = query.query_map(params![ws, PLAYBOOK], |r| r.get::<_, String>(0))?;
    for id in installations {
        let current = match offer(db, ws, &id?, record) {
            Ok(offer) => offer,
            Err(error) if matches!(error.code, Code::NotFound | Code::Conflict | Code::NotAllowedNow) => {
                continue;
            }
            Err(error) => return Err(error),
        };
        if current.quote.version == version
            && current.quote.subject.as_deref().map(str::trim) == subject.as_deref()
            && current.quote.body == body
            && current.connection == draft.connection_id
            && address(&current.email).as_ref() == Some(message.to)
        {
            // Outreach has to create the draft before the workflow can save its ID on the file.
            if !linked {
                return Ok(Some(Withheld::NotYet(NEEDS_LINK.into())));
            }
            return Ok(
                if fields["asked_version"].as_str() == Some(version)
                    && fields["asked_message_version"].as_str() == Some(draft.version)
                {
                    None
                } else {
                    stale()
                },
            );
        }
    }
    Ok(stale())
}

fn from_fee_workflow(db: &Connection, ws: &str, author: &str) -> Result<bool> {
    let Some(workflow) = author.strip_prefix("workflow:") else { return Ok(false) };
    // Version 1.0.0 had no quote markers. Use the installed workflow's ID, even after an update
    // has changed its definition. A title or an email subject can also belong to unrelated mail.
    Ok(db.query_row(
        "SELECT EXISTS(SELECT 1 FROM market_installations inst, json_each(inst.items) item
          WHERE inst.workspace_id=?1 AND inst.kind='playbook' AND inst.ref_id=?2
            AND item.value ->> '$.key'='workflow:say-the-fee' AND item.value ->> '$.id'=?3)",
        params![ws, PLAYBOOK, workflow],
        |r| r.get(0),
    )?)
}
