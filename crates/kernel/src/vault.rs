//! Secrets. Values are encrypted with a key held by the operating system's credential store and are
//! only ever handed to adapters as `Secret`, which refuses to print itself.

use crate::db::{Db, Tx};
use crate::error::{Error, Result};
use rusqlite::{OptionalExtension, params};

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
    /// Read a key and its local revision from the same sealed bytes. The revision changes
    /// on replacement and must not be returned to a caller or copied to other engines.
    pub fn versioned_in(&self, c: &rusqlite::Connection, name: &str) -> Result<Option<(Secret, String)>> {
        use sha2::{Digest, Sha256};
        self.open(c, name, |plain, sealed| (plain, hex::encode(Sha256::digest(sealed))))
    }
    fn open<T>(
        &self,
        c: &rusqlite::Connection,
        name: &str,
        read: impl FnOnce(Secret, &[u8]) -> T,
    ) -> Result<Option<T>> {
        let sealed: Option<Vec<u8>> =
            c.query_row("SELECT sealed FROM secrets WHERE name=?", [name], |r| r.get(0)).optional()?;
        sealed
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
