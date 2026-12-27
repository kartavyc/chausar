//! The desk's letter for a candidate to apply themselves. Outreach seals the application
//! and version in the draft. Careers checks them at approval and inside the inbox send guard.

use crate::db::opt;
use crate::{applications, review_email};
use chausar_kernel::rusqlite::{Connection, params};
use chausar_kernel::{Releasing, Result, Withheld};
use serde_json::Value;

const STALE: &str = "This application changed after it was shown.";

pub(super) fn withheld(db: &Connection, ws: &str, m: &Releasing<'_>) -> Result<Option<Withheld>> {
    let (Some(("js_client", client)), Some(draft)) = (m.about, &m.prepared) else { return Ok(None) };
    let Some((basis, conditions, files)) = opt(
        db,
        "SELECT s.basis, st.only_while, st.files FROM outreach_steps st
         JOIN outreach_sequences s ON s.workspace_id=st.workspace_id AND s.id=st.sequence_id
         WHERE st.workspace_id=? AND st.sequence_id=? AND st.id=?",
        [ws, draft.sequence, draft.step],
        |r| {
            Ok((
                r.get::<_, Option<String>>(0)?,
                r.get::<_, Option<String>>(1)?,
                r.get::<_, Option<String>>(2)?,
            ))
        },
    )?
    else {
        return Ok(Some(Withheld::Never(STALE.into())));
    };
    let basis: Value = serde_json::from_str(basis.as_deref().unwrap_or("{}"))?;
    let required = &basis["requires"];
    let stale = || Ok(Some(Withheld::Never(STALE.into())));
    if required.is_null() && !m.files {
        return Ok(None);
    }

    let files: Value = serde_json::from_str(files.as_deref().unwrap_or("[]"))?;
    if required.is_null() {
        let conditions: Value = serde_json::from_str(conditions.as_deref().unwrap_or("[]"))?;
        if conditions.as_array().into_iter().flatten().any(|condition| {
            condition["id"] == client && condition["field"] == "asked" && condition["is"] == "papers"
        }) {
            // The review guard has already checked this draft.
            return Ok(None);
        }
        return if has_application_files(db, ws, &files)? { stale() } else { Ok(None) };
    }

    let (Some(id), Some(version)) = (required["id"].as_str(), required["version"].as_str()) else {
        return stale();
    };
    if required["type"] != "application" || m.purpose != "service" {
        return stale();
    }
    let candidate: Option<String> = opt(
        db,
        "SELECT c.id FROM objects o JOIN careers_candidates c ON c.workspace_id=o.workspace_id
           AND c.id=o.fields ->> '$.candidate' AND c.ref=o.fields ->> '$.ref'
         WHERE o.workspace_id=? AND o.id=? AND o.type='js_client'
           AND o.archived_at IS NULL AND o.merged_into IS NULL",
        [ws, client],
        |r| r.get(0),
    )?;
    let Some(candidate) = candidate else { return stale() };
    let Some(expected) = applications::pack_for_handoff(db, ws, &candidate, id, version)? else {
        return stale();
    };
    if !review_email::matches_files(&files, &expected) {
        return stale();
    }
    Ok(None)
}

fn has_application_files(db: &Connection, ws: &str, files: &Value) -> Result<bool> {
    // Older desk rounds attached the papers without recording which application was approved.
    // Keep those queued copies held, even if the document has since been replaced.
    for file in files.as_array().into_iter().flatten() {
        let tailored = file["path"].as_str().is_some_and(|path| {
            path.strip_prefix("Candidates/")
                .and_then(|path| path.rsplit_once('/'))
                .is_some_and(|(_, name)| name.starts_with("CV v") || name.starts_with("Cover letter v"))
        });
        if tailored
            || opt(
                db,
                "SELECT 1 FROM careers_documents WHERE workspace_id=? AND file_id=? LIMIT 1",
                params![ws, file["id"].as_str()],
                |_| Ok(()),
            )?
            .is_some()
        {
            return Ok(true);
        }
    }
    Ok(false)
}
