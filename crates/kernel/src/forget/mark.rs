//! The mark a forgotten person leaves, so they are never written to again: a slow, salted hash of
//! each address, never the address. The salt lives in the database (`settings`), so a restored
//! copy still recognises them; a vault key could be lost on a restore and they would be contacted.

use crate::{Error, Result, Tx};
use argon2::{Algorithm, Argon2, Params, Version};
use rusqlite::{Connection, OptionalExtension, params};
use std::collections::{HashMap, HashSet};
use std::sync::{Mutex, OnceLock};

const SALT: &str = "forget.salt";

fn salt(c: &Connection) -> Result<Option<String>> {
    Ok(c.query_row("SELECT value FROM settings WHERE key=?", [SALT], |r| r.get(0)).optional()?)
}
fn salt_or_make(tx: &Tx) -> Result<String> {
    if let Some(s) = salt(tx)? {
        return Ok(s);
    }
    let s = format!("{}{}", uuid::Uuid::new_v4().simple(), uuid::Uuid::new_v4().simple());
    tx.execute("INSERT INTO settings(key, value, updated_at) VALUES(?,?,?)", params![SALT, s, tx.now])?;
    Ok(s)
}

/// Results already worked out, by salt and key. Each costs about 20 ms in a release build.
fn cache() -> &'static Mutex<HashMap<(String, String), String>> {
    static C: OnceLock<Mutex<HashMap<(String, String), String>>> = OnceLock::new();
    C.get_or_init(Default::default)
}

/// Argon2id of one address key (`address::key`) with the database's salt. Refuses an empty key,
/// which would otherwise match everyone whose address could not be read.
pub fn hash(salt: &str, key: &str) -> Result<String> {
    if key.trim().is_empty() {
        return Err(Error::invalid("There is no address to check."));
    }
    let id = (salt.to_string(), key.to_string());
    if let Some(h) = cache().lock().unwrap_or_else(|e| e.into_inner()).get(&id) {
        return Ok(h.clone());
    }
    let params = Params::new(19 * 1024, 2, 1, Some(32)).map_err(|e| Error::internal(e.to_string()))?;
    let mut out = [0u8; 32];
    Argon2::new(Algorithm::Argon2id, Version::V0x13, params)
        .hash_password_into(key.as_bytes(), salt.as_bytes(), &mut out)
        .map_err(|e| Error::internal(e.to_string()))?;
    let h = hex::encode(out);
    cache().lock().unwrap_or_else(|e| e.into_inner()).insert(id, h.clone());
    Ok(h)
}

/// Record that these address keys belong to someone forgotten. Keys must be full international
/// forms (`address::key` without a calling code), never a national number.
pub fn mark(tx: &Tx, ws: &str, keys: &[String]) -> Result<usize> {
    let keys: Vec<&String> = keys.iter().filter(|k| !k.trim().is_empty()).collect();
    if keys.is_empty() {
        return Ok(0);
    }
    let salt = salt_or_make(tx)?;
    let mut n = 0;
    for k in keys {
        n += tx.execute(
            "INSERT OR IGNORE INTO forgotten_addresses(workspace_id, hash, at) VALUES(?,?,?)",
            params![ws, hash(&salt, k)?, tx.now],
        )?;
    }
    Ok(n)
}

/// Take these address keys off the forgotten list, so the person may write to us again. This
/// changes nothing that was forgotten: what was erased stays erased. Returns how many marks went.
pub fn lift(tx: &Tx, ws: &str, keys: &[String]) -> Result<usize> {
    let Some(salt) = salt(tx)? else { return Ok(0) };
    let mut n = 0;
    for k in keys.iter().filter(|k| !k.trim().is_empty()) {
        n += tx.execute(
            "DELETE FROM forgotten_addresses WHERE workspace_id=? AND hash=?",
            params![ws, hash(&salt, k)?],
        )?;
    }
    Ok(n)
}

/// For each address key, whether it belongs to someone forgotten in this workspace. Free when
/// nobody there has been forgotten; otherwise about 20 ms for each key not seen before.
pub fn forgotten(c: &Connection, ws: &str, keys: &[String]) -> Result<Vec<bool>> {
    let any: bool =
        c.query_row("SELECT EXISTS(SELECT 1 FROM forgotten_addresses WHERE workspace_id=?)", [ws], |r| {
            r.get(0)
        })?;
    let Some(salt) = salt(c)?.filter(|_| any) else {
        return Ok(vec![false; keys.len()]);
    };
    let marks: HashSet<String> = c
        .prepare_cached("SELECT hash FROM forgotten_addresses WHERE workspace_id=?")?
        .query_map([ws], |r| r.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    keys.iter().map(|k| Ok(!k.trim().is_empty() && marks.contains(&hash(&salt, k)?))).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slow_salted_and_remembered() {
        let t = std::time::Instant::now();
        let a = hash("salt-one-salt-one", "+919812398123").unwrap();
        let first = t.elapsed();
        let t = std::time::Instant::now();
        assert_eq!(hash("salt-one-salt-one", "+919812398123").unwrap(), a);
        assert!(t.elapsed() < first / 10, "the second look is from memory");
        assert_ne!(hash("salt-two-salt-two", "+919812398123").unwrap(), a);
        assert!(hash("salt-one-salt-one", " ").is_err());
        eprintln!("one hash took {first:?}");
    }
}
