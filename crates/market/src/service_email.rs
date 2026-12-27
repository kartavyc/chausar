//! Job search desk mail goes only to the exact service address the owner confirmed.

use chausar_kernel::address::Address;
use chausar_kernel::rusqlite::{Connection, OptionalExtension, params};
use chausar_kernel::{Releasing, Result, Withheld};

pub(super) fn withheld(c: &Connection, ws: &str, m: &Releasing<'_>) -> Result<Option<Withheld>> {
    let Some(("js_client", id)) = m.about else { return Ok(None) };
    if !matches!(m.to, Address::Email { .. }) {
        return Ok(None);
    }
    // Use the record's write history, so an agent cannot attest to control of an address by
    // ticking the box. A later email change invalidates the attestation even when it changes back.
    let email: Option<String> = c
        .query_row(
            "SELECT fields ->> '$.email' FROM objects
             WHERE workspace_id=?1 AND id=?2 AND type='js_client' AND archived_at IS NULL
               AND merged_into IS NULL AND json_type(fields, '$.email')='text'
               AND json_type(fields, '$.service_email_confirmed')='true'
               AND EXISTS (
                 SELECT 1 FROM object_changes AS confirmed
                 WHERE confirmed.id = (
                   SELECT MAX(id) FROM object_changes
                   WHERE workspace_id=?1 AND object_id=?2 AND kind IN ('created','updated')
                     AND json_type(changes, '$.service_email_confirmed') IS NOT NULL
                 ) AND confirmed.actor='owner' AND confirmed.source IS NULL
                   AND CASE confirmed.kind
                         WHEN 'created' THEN json_type(confirmed.changes, '$.service_email_confirmed')
                         ELSE json_type(confirmed.changes, '$.service_email_confirmed.to')
                       END = 'true'
                   AND NOT EXISTS (
                     SELECT 1 FROM object_changes AS later
                     WHERE later.workspace_id=?1 AND later.object_id=?2 AND later.id>confirmed.id
                       AND later.kind IN ('created','updated') AND json_type(later.changes, '$.email') IS NOT NULL
                   )
               )",
            params![ws, id],
            |r| r.get(0),
        )
        .optional()?;
    let confirmed = email.as_deref().and_then(|email| Address::parse(email, Some("email")).ok());
    Ok((confirmed.as_ref() != Some(m.to)).then(|| {
        Withheld::Never("Verify the candidate's private service email and confirm it in their Candidate file before preparing a new message.".into())
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use chausar_kernel::testkit;
    use serde_json::json;

    #[tokio::test]
    async fn an_agent_cannot_confirm_the_address() {
        let k = testkit::kernel(vec![Box::new(chausar_business::Business)]).await;
        let owner = testkit::owner(&k);
        let agent = testkit::agent(&k, "agt_desk");
        let ws = owner.workspace().unwrap();
        owner
            .call(
                "objects.type_save",
                json!({"name": "js_client", "title": "Candidate file", "plural": "Candidate files", "title_field": "name", "fields": [
                    {"key": "name", "title": "Name", "kind": "text"},
                    {"key": "email", "title": "Service email", "kind": "email"},
                    {"key": "service_email_confirmed", "title": "Confirmed", "kind": "boolean"}
                ]}),
            )
            .await
            .unwrap();
        let address = "leena@das.example";
        let record = agent
            .call(
                "objects.create",
                json!({"type": "js_client", "fields": {"name": "Leena Das", "email": address, "service_email_confirmed": true}}),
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

        agent.call("objects.update", json!({"id": id, "fields": {"name": "Leena P. Das"}})).await.unwrap();
        assert!(!held());

        for email in ["other@elsewhere.example", address] {
            agent.call("objects.update", json!({"id": id, "fields": {"email": email}})).await.unwrap();
            assert!(held());
        }
    }
}
