use super::*;
use chausar_providers::Resolved;
use rusqlite::Connection;
use sha2::{Digest, Sha256};

fn managed(db: &Connection) -> Result<bool> {
    Ok(db.prepare_cached("SELECT 1 FROM sqlite_master WHERE type='table' AND name='providers'")?.exists([])?)
}

/// Keep setup and login details out of history, events, jobs and approval cards.
/// Include the provider's review revision so even a sign-out and return to the
/// same label retire old evidence. Pre-migration jobs lack this proof as well.
pub(crate) fn destination(db: &Connection, provider: &str) -> Result<Option<String>> {
    let managed = managed(db)?;
    let identity: Option<String> = if managed {
        db.query_row(
            "SELECT json_array(workspace_id,kind,account,setup,created_at,known_as,
                (SELECT max(seq) FROM events WHERE topic='providers'
                 AND kind='review_account_changed' AND entity_id=?1))
             FROM providers WHERE id=?1",
            [provider],
            |r| r.get(0),
        )
        .optional()?
    } else {
        None
    };
    if managed && identity.is_none() {
        return Ok(None);
    }
    Ok(Some(hex::encode(Sha256::digest(serde_json::to_vec(&(provider, managed, identity))?))))
}

/// Capture before the program starts. A late reply can outlive both its run
/// and the binding it resumed, so it must carry its own evidence.
pub(crate) struct Origin {
    pub(super) provider: String,
    pub(super) proof: Option<String>,
}

impl Origin {
    pub(crate) fn capture(
        db: &Connection,
        client: &Resolved,
        resumed: Option<(&str, &str, &str)>,
    ) -> Result<Self> {
        let provider = client.provider_id.clone();
        let mut proof = destination(db, &provider)?;
        if managed(db)? {
            let matches = db
                .prepare_cached(
                    "SELECT 1 FROM providers WHERE id=? AND coalesce(setup->>'$.client_id','')=?
                 AND (kind<>'program' OR length(trim(account))>0)",
                )?
                .exists(params![provider, client.client_id])?;
            if !matches {
                proof = None;
            }
            if let Some((chat, agent, session)) = resumed
                && !db
                    .prepare_cached(
                        "SELECT 1 FROM agent_session_history WHERE conversation_id=? AND agent_id=?
                     AND provider_id=? AND session_key=? AND destination=?",
                    )?
                    .exists(params![chat, agent, provider, key(session), proof])?
            {
                proof = None;
            }
        }
        Ok(Self { provider, proof })
    }

    pub(super) fn verified(&self, db: &Connection) -> Result<Option<String>> {
        let current = destination(db, &self.provider)?;
        // A directly registered runtime has no sign-in store. Only there can
        // the provider ID alone identify an otherwise unmarked binding.
        if self.proof == current || (self.proof.is_none() && !managed(db)?) { Ok(current) } else { Ok(None) }
    }

    /// Insert before the history trigger. Both use the same unique key and
    /// never upgrade a legacy, resumed or previously observed session.
    pub(super) fn remember(&self, tx: &Tx, run: &Run, session: &str) -> Result<()> {
        tx.execute(
            "INSERT INTO agent_session_history(conversation_id,agent_id,provider_id,session,destination)
             VALUES(?,?,?,?,?) ON CONFLICT DO NOTHING",
            params![run.conversation_id, run.agent_id, self.provider, session, self.verified(tx)?],
        )?;
        Ok(())
    }

    pub(crate) fn leave(&self, tx: &Tx, ws: &str, session: &str, chat: Option<&str>) -> Result<()> {
        enqueue(tx, ws, self, session, chat, &[], Reason::Other)
    }
}

#[cfg(test)]
mod tests {
    use super::destination;

    #[test]
    fn a_managed_session_needs_the_same_account_and_setup() {
        let db = rusqlite::Connection::open_in_memory().unwrap();
        db.execute_batch(
            "CREATE TABLE events(seq,topic,kind,entity_id);
            CREATE TABLE providers(id,workspace_id,kind,account,setup,created_at,name,known_as);
            INSERT INTO providers VALUES('p','w','api','original','local',12,'first name',NULL);",
        )
        .unwrap();
        let original = destination(&db, "p").unwrap().unwrap();
        assert!(!original.contains("original"));
        db.execute("UPDATE providers SET name='new label'", []).unwrap();
        assert_eq!(destination(&db, "p").unwrap().as_ref(), Some(&original));
        db.execute("UPDATE providers SET account='different'", []).unwrap();
        assert_ne!(destination(&db, "p").unwrap().as_ref(), Some(&original));
        db.execute("UPDATE providers SET account='original',setup='other'", []).unwrap();
        assert_ne!(destination(&db, "p").unwrap().as_ref(), Some(&original));
        db.execute("DELETE FROM providers", []).unwrap();
        assert!(destination(&db, "p").unwrap().is_none());
    }
}
