//! The exact service address the owner confirmed, shared by enrollment and desk mail.

use crate::db::{all, opt};
use chausar_kernel::address::Address;
use chausar_kernel::rusqlite::{Connection, OptionalExtension, params};
use chausar_kernel::{Error, Ms, Releasing, Result, Tx, Withheld};
use serde_json::json;

pub(super) fn check_file() -> Error {
    Error::conflict(
        "Verify the candidate's private service email and confirm it in their Candidate file before preparing a new message.",
    )
}

#[derive(Debug, PartialEq, Eq)]
pub(super) struct Confirmed {
    pub address: Address,
    pub email: String,
    pub at: Ms,
    change: i64,
}

impl Confirmed {
    pub fn matches_email(&self, email: Option<&str>) -> bool {
        email.and_then(|email| Address::parse(email, Some("email")).ok()).as_ref() == Some(&self.address)
    }
}

fn confirmed(c: &Connection, ws: &str, id: &str) -> Result<Option<Confirmed>> {
    // Use the record's write history, so an agent cannot attest to control of an address by
    // ticking the box. A later change to the address or waiting-list link invalidates it.
    let found: Option<(String, Ms, i64)> = c
        .query_row(
            "SELECT fields ->> '$.email', confirmed.at, confirmed.id FROM objects
             JOIN object_changes AS confirmed ON confirmed.id = (
               SELECT MAX(id) FROM object_changes
               WHERE workspace_id=?1 AND object_id=?2 AND kind IN ('created','updated')
                 AND json_type(changes, '$.service_email_confirmed') IS NOT NULL
             )
             WHERE objects.workspace_id=?1 AND objects.id=?2 AND type='js_client' AND archived_at IS NULL
               AND merged_into IS NULL AND json_type(fields, '$.email')='text'
               AND json_type(fields, '$.service_email_confirmed')='true'
               AND confirmed.actor='owner' AND confirmed.source IS NULL
               AND CASE confirmed.kind
                     WHEN 'created' THEN json_type(confirmed.changes, '$.service_email_confirmed')
                     ELSE json_type(confirmed.changes, '$.service_email_confirmed.to')
                   END = 'true'
               AND NOT EXISTS (
                 SELECT 1 FROM object_changes AS later
                 WHERE later.workspace_id=?1 AND later.object_id=?2 AND later.id>confirmed.id
                   AND later.kind IN ('created','updated')
                   AND (json_type(later.changes, '$.email') IS NOT NULL OR json_type(later.changes, '$.ref') IS NOT NULL)
               )",
            params![ws, id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .optional()?;
    Ok(found.and_then(|(email, at, change)| {
        Address::parse(&email, Some("email")).ok().map(|address| Confirmed { address, email, at, change })
    }))
}

/// Some engines use the waiting list without installing the desk playbook.
pub(super) fn for_lead(c: &Connection, ws: &str, reference: &str) -> Result<Option<Confirmed>> {
    if opt(c, "SELECT 1 FROM sqlite_schema WHERE type='table' AND name='object_types'", [], |_| Ok(()))?
        .is_none()
        || opt(c, "SELECT 1 FROM object_types WHERE workspace_id=? AND name='js_client'", [ws], |_| Ok(()))?
            .is_none()
    {
        return Ok(None);
    }
    let files: Vec<String> = all(
        c,
        "SELECT id FROM objects WHERE workspace_id=? AND type='js_client' AND archived_at IS NULL
         AND merged_into IS NULL AND fields ->> '$.ref'=? LIMIT 2",
        [ws, reference],
        |r| r.get(0),
    )?;
    let [id] = files.as_slice() else { return Err(check_file()) };
    confirmed(c, ws, id)?.map(Some).ok_or_else(check_file)
}

pub(super) fn for_candidate(c: &Connection, ws: &str, id: &str) -> Result<Option<Confirmed>> {
    let reference = opt(
        c,
        "SELECT ref FROM careers_candidates WHERE workspace_id=? AND id=? AND lead_id IS NOT NULL",
        [ws, id],
        |r| r.get::<_, String>(0),
    )?;
    match reference {
        Some(reference) => for_lead(c, ws, &reference),
        None => Ok(None),
    }
}

/// Desk letters are filed under the Candidate file, outside the employer sequences in Careers.
pub(super) fn stop_pending(tx: &Tx, ws: &str, candidate: &str) -> Result<Vec<String>> {
    if crate::db::count(
        tx,
        "SELECT count(*) FROM sqlite_schema WHERE type='table' AND name IN ('objects','outreach_sequences')",
        [],
    )? != 2
    {
        return Ok(vec![]);
    }
    let sequences = crate::db::strings(
        tx,
        "SELECT s.id FROM outreach_sequences s
         JOIN objects o ON o.workspace_id=s.workspace_id AND o.id=s.about_id AND o.type='js_client'
         JOIN careers_candidates c ON c.workspace_id=o.workspace_id AND c.id=?2
         WHERE s.workspace_id=?1 AND s.about_type='js_client'
           AND (o.fields ->> '$.candidate'=c.id OR o.fields ->> '$.ref'=c.ref)
           AND s.state IN ('needs_approval','active','paused','attention')",
        params![ws, candidate],
    )?;
    for id in &sequences {
        crate::db::after(tx, ws, "outreach.stop", json!({"id": id}), id)?;
    }
    Ok(sequences)
}

pub(super) fn withheld(c: &Connection, ws: &str, m: &Releasing<'_>) -> Result<Option<Withheld>> {
    let Some(("js_client", id)) = m.about else { return Ok(None) };
    if !matches!(m.to, Address::Email { .. }) {
        return Ok(None);
    }
    let Some(current) = confirmed(c, ws, id)?.filter(|current| current.address == *m.to) else {
        return Ok(Some(Withheld::Never(check_file().message)));
    };
    // Once linked, a desk file and the Careers subject must also agree. The editable candidate
    // field alone must never authorize mail for a different waiting-list reference.
    let mismatch = opt(
        c,
        "SELECT 1 FROM objects AS o WHERE o.workspace_id=?1 AND o.id=?2
           AND coalesce(o.fields ->> '$.candidate', '') != ''
           AND NOT EXISTS (
             SELECT 1 FROM careers_candidates AS candidate WHERE candidate.workspace_id=?1
               AND candidate.id=o.fields ->> '$.candidate' AND candidate.ref=o.fields ->> '$.ref'
         AND (candidate.email=?3 OR candidate.email=?4)
           )",
        params![ws, id, current.email, current.address.text()],
        |_| Ok(()),
    )?;
    Ok(mismatch.map(|()| Withheld::Never(check_file().message)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use chausar_kernel::testkit;

    #[tokio::test]
    async fn an_agent_cannot_confirm_the_address() {
        let k = testkit::kernel(vec![
            Box::new(chausar_business::Business),
            Box::new(crate::Careers { timers: false, ..Default::default() }),
        ])
        .await;
        let owner = testkit::owner(&k);
        let agent = testkit::agent(&k, "agt_desk");
        let ws = owner.workspace().unwrap();
        owner
            .call(
                "objects.type_save",
                json!({"name": "js_client", "title": "Candidate file", "plural": "Candidate files", "title_field": "name", "fields": [
                    {"key": "name", "title": "Name", "kind": "text"},
                    {"key": "email", "title": "Service email", "kind": "email"},
                    {"key": "ref", "title": "Reference", "kind": "text"},
                    {"key": "service_email_confirmed", "title": "Confirmed", "kind": "boolean"}
                ]}),
            )
            .await
            .unwrap();
        let address = "leena@das.example";
        let record = agent
            .call(
                "objects.create",
                json!({"type": "js_client", "fields": {"name": "Leena Das", "ref": "case1", "email": address, "service_email_confirmed": true}}),
            )
            .await
            .unwrap();
        let id = record["id"].as_str().unwrap();
        let to = Address::parse(address, Some("email")).unwrap();
        let message = Releasing {
            to: &to,
            about: Some(("js_client", id)),
            purpose: "service",
            files: true,
            prepared: None,
        };
        let held = || owner.read(|db| withheld(db, ws, &message)).unwrap().is_some();
        assert!(held());

        for verified in [false, true] {
            owner
                .call("objects.update", json!({"id": id, "fields": {"service_email_confirmed": verified}}))
                .await
                .unwrap();
        }
        assert!(!held());
        assert_eq!(owner.read(|db| for_lead(db, ws, "case1")).unwrap().unwrap().email, address);

        agent.call("objects.update", json!({"id": id, "fields": {"name": "Leena P. Das"}})).await.unwrap();
        assert!(!held());

        // Moving the attestation to another lead and moving it back are both refused.
        for reference in ["case2", "case1"] {
            agent.call("objects.update", json!({"id": id, "fields": {"ref": reference}})).await.unwrap();
            assert!(held());
            assert!(owner.read(|db| for_lead(db, ws, reference)).is_err());
        }
        for verified in [false, true] {
            owner
                .call("objects.update", json!({"id": id, "fields": {"service_email_confirmed": verified}}))
                .await
                .unwrap();
        }
        assert!(!held());
        for email in ["other@elsewhere.example", address] {
            agent.call("objects.update", json!({"id": id, "fields": {"email": email}})).await.unwrap();
            assert!(held());
        }
    }
}
