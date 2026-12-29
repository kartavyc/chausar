use super::*;
use sha2::{Digest, Sha256};

/// Include the account and local runtime setup in the review and the queued
/// request, but keep their values out of events, jobs and approval cards.
pub(crate) fn destination(db: &rusqlite::Connection, provider: &str) -> Result<Option<String>> {
    let managed = db
        .prepare_cached("SELECT 1 FROM sqlite_master WHERE type='table' AND name='providers'")?
        .exists([])?;
    let identity: Option<String> = if managed {
        db.query_row(
            "SELECT json_array(workspace_id,kind,account,setup,created_at) FROM providers WHERE id=?",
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

#[cfg(test)]
mod tests {
    use super::destination;

    #[test]
    fn a_managed_session_needs_the_same_account_and_setup() {
        let db = rusqlite::Connection::open_in_memory().unwrap();
        db.execute_batch(
            "CREATE TABLE providers(id,workspace_id,kind,account,setup,created_at,name);
            INSERT INTO providers VALUES('p','w','api','original','local',12,'first name');",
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
