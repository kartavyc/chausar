//! Secrets. Values are encrypted with a key held by the operating system's credential store and are
//! only ever handed to adapters as `Secret`, which refuses to print itself.

use crate::db::{Db, Tx};
use crate::error::{Error, Result};
use rusqlite::{Connection, OptionalExtension, params};

/// This namespace is local to the managed browser on this engine.
pub const BROWSER_SAVED_SIGNIN_PREFIX: &str = "browser-saved-signin:";

/// Working copies are local to one owner login and one version of their Inbox.
pub const MAIL_REPLY_PREFIX: &str = "mail-reply:";

pub(crate) fn browser_saved_signin_glob() -> String {
    format!("{BROWSER_SAVED_SIGNIN_PREFIX}*")
}

/// Erase locally managed browser sign-ins. Old snapshots may predate the vault.
pub fn clear_browser_saved_signins(db: &Connection) -> rusqlite::Result<usize> {
    let exists = db.query_row(
        "SELECT EXISTS(SELECT 1 FROM main.sqlite_schema WHERE type='table' AND name='secrets')",
        [],
        |row| row.get::<_, bool>(0),
    )?;
    if !exists {
        return Ok(0);
    }
    remove_browser_saved_signins_prefix(db, BROWSER_SAVED_SIGNIN_PREFIX)
}

/// Securely remove entries at a literal prefix of the reserved browser namespace.
pub fn remove_browser_saved_signins_prefix(db: &Connection, prefix: &str) -> rusqlite::Result<usize> {
    if !prefix.starts_with(BROWSER_SAVED_SIGNIN_PREFIX) {
        return Err(rusqlite::Error::InvalidQuery);
    }
    let mode: i64 = db.query_row("PRAGMA main.secure_delete", [], |row| row.get(0))?;
    db.execute_batch("PRAGMA main.secure_delete=ON;")?;
    let cleared = db.execute("DELETE FROM main.secrets WHERE substr(name,1,length(?1))=?1", [prefix]);
    db.execute_batch(match mode {
        0 => "PRAGMA main.secure_delete=OFF;",
        2 => "PRAGMA main.secure_delete=FAST;",
        _ => "PRAGMA main.secure_delete=ON;",
    })?;
    cleared
}

/// Seals and opens bytes. The desktop uses the OS credential store; a headless server may use a
/// key file that only its user can read.
pub trait Sealer: Send + Sync {
    fn seal(&self, plain: &[u8]) -> Result<Vec<u8>>;
    fn open(&self, sealed: &[u8]) -> Result<Vec<u8>>;
}

#[derive(Clone)]
pub struct Secret(String);
impl Secret {
    pub fn new(s: impl Into<String>) -> Self {
        Secret(s.into())
    }
    /// The only way to the value. Never log or store the result.
    pub fn expose(&self) -> &str {
        &self.0
    }
}
impl std::fmt::Debug for Secret {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Secret(hidden)")
    }
}

#[derive(Clone)]
pub struct Vault {
    db: Db,
    sealer: std::sync::Arc<dyn Sealer>,
}
impl Vault {
    pub(crate) fn new(db: Db, sealer: std::sync::Arc<dyn Sealer>) -> Self {
        Self { db, sealer }
    }
    pub(crate) fn sealer(&self) -> &dyn Sealer {
        &*self.sealer
    }
    /// Names look like `connection:{id}:token` or `provider:{id}:key`.
    pub fn put(&self, tx: &Tx, name: &str, value: &Secret) -> Result<()> {
        let sealed = self.sealer.seal(value.expose().as_bytes())?;
        tx.execute("INSERT INTO secrets(name,sealed,updated_at) VALUES(?1,?2,?3) ON CONFLICT(name) DO UPDATE SET sealed=?2, updated_at=?3", params![name, sealed, tx.now])?;
        Ok(())
    }
    pub fn get(&self, name: &str) -> Result<Option<Secret>> {
        self.db.read(|c| self.read(c, name))
    }
    /// The same from inside a write, which also sees what that write has put there itself. `get` reads
    /// beside it and does not: "make it when it is missing" would then make it twice.
    pub fn get_in(&self, tx: &Tx, name: &str) -> Result<Option<Secret>> {
        self.read(tx, name)
    }
    fn read(&self, c: &rusqlite::Connection, name: &str) -> Result<Option<Secret>> {
        self.open(c, name, |plain, _| plain)
    }
    /// Review a saved credential without opening it. As with versioned_in,
    /// keep the revision local and bind the caller's choice to its destination.
    pub fn revision_in(&self, c: &Connection, name: &str) -> Result<Option<String>> {
        Ok(Self::sealed(c, name)?.as_deref().map(Self::revision))
    }
    fn sealed(c: &Connection, name: &str) -> Result<Option<Vec<u8>>> {
        Ok(c.query_row("SELECT sealed FROM secrets WHERE name=?", [name], |r| r.get(0)).optional()?)
    }
    fn revision(sealed: &[u8]) -> String {
        use sha2::{Digest, Sha256};
        hex::encode(Sha256::digest(sealed))
    }
    /// Read a key and its local revision from the same sealed bytes. The revision changes
    /// on replacement and must not be returned to a caller or copied to other engines.
    pub fn versioned_in(&self, c: &rusqlite::Connection, name: &str) -> Result<Option<(Secret, String)>> {
        self.open(c, name, |plain, sealed| (plain, Self::revision(sealed)))
    }
    fn open<T>(
        &self,
        c: &rusqlite::Connection,
        name: &str,
        read: impl FnOnce(Secret, &[u8]) -> T,
    ) -> Result<Option<T>> {
        Self::sealed(c, name)?
            .map(|s| {
                let plain = self.sealer.open(&s)?;
                String::from_utf8(plain)
                    .map(|plain| read(Secret(plain), &s))
                    .map_err(|_| Error::internal("secret is not text"))
            })
            .transpose()
    }
    /// Drop a single known entry during a transaction, including cleanup hooks
    /// that have no sealer. The caller scopes the name to its own workspace.
    pub fn remove_named(tx: &Tx, name: &str) -> Result<bool> {
        Ok(tx.execute("DELETE FROM secrets WHERE name=?1", [name])? != 0)
    }
    pub fn remove_prefix(&self, tx: &Tx, prefix: &str) -> Result<usize> {
        Ok(tx.execute("DELETE FROM secrets WHERE substr(name,1,length(?1))=?1", [prefix])?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn browser_signin_erasure_uses_a_literal_reserved_prefix_and_restores_secure_delete() {
        let db = Connection::open_in_memory().unwrap();
        db.execute_batch(
            "CREATE TABLE secrets(name TEXT PRIMARY KEY);
             INSERT INTO secrets VALUES ('provider:fixture:key'),
                 ('browser-saved-signin:00:01:fixture'), ('browser-saved-signin:000:01:fixture');
             PRAGMA secure_delete=OFF;",
        )
        .unwrap();
        let secure_delete = || db.query_row("PRAGMA secure_delete", [], |r| r.get::<_, i64>(0)).unwrap();
        assert!(remove_browser_saved_signins_prefix(&db, "").is_err());
        assert!(remove_browser_saved_signins_prefix(&db, "provider:").is_err());
        assert_eq!(remove_browser_saved_signins_prefix(&db, "browser-saved-signin:*").unwrap(), 0);
        assert_eq!(remove_browser_saved_signins_prefix(&db, "browser-saved-signin:00:").unwrap(), 1);
        assert_eq!(secure_delete(), 0);

        db.execute_batch(
            "CREATE TRIGGER fixture BEFORE DELETE ON secrets BEGIN SELECT RAISE(ABORT, 'fixture'); END;",
        )
        .unwrap();
        assert!(clear_browser_saved_signins(&db).is_err());
        assert_eq!(secure_delete(), 0);
        db.execute_batch("DROP TRIGGER fixture; PRAGMA secure_delete=FAST;").unwrap();
        assert_eq!(clear_browser_saved_signins(&db).unwrap(), 1);
        assert_eq!(secure_delete(), 2);
        assert_eq!(
            db.query_row("SELECT name FROM secrets", [], |r| r.get::<_, String>(0)).unwrap(),
            "provider:fixture:key"
        );
    }
}
