//! A named login uses the same Codex executable and protocol as the built-in
//! account. Its folder, live server, sign-in notifications and grants are private.
use super::{Codex, ID, managed, recovery};
use crate::{fault, manage::store, process::Launch};
use chausar_kernel::{Db, Error, Kernel, Result};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::path::Path;

pub(super) struct Named {
    id: String,
    db: Db,
}

// Plan changes do not move a personal subscription to a different owner.
// Recovery separately verifies every field of the accepted login.
pub(crate) fn owner_key(label: &str) -> String {
    hex::encode(Sha256::digest(label.split(", ").next().unwrap_or_default()))
}

impl Codex {
    pub(crate) fn standard(k: &Kernel, id: &str, program: Option<Launch>) -> Result<Self> {
        let programs = k.home().dir("programs")?;
        let named = id != ID;
        if named
            && !id
                .strip_prefix("codex_")
                .is_some_and(|s| s.len() == 32 && s.bytes().all(|b| b.is_ascii_hexdigit()))
        {
            return Err(fault::no_access(id));
        }
        if program
            .as_ref()
            .is_some_and(|p| p.env.iter().any(|(key, _)| key.eq_ignore_ascii_case("CODEX_HOME")))
        {
            return Err(fault::no_access(id));
        }
        let mut codex = Self::at(program, programs.join(id).join("home"));
        codex.clock = k.clock().clone();
        if named {
            codex.named = Some(Named { id: id.into(), db: k.db().clone() });
        }
        if codex.program.is_none()
            && cfg!(all(target_os = "macos", any(target_arch = "x86_64", target_arch = "aarch64")))
        {
            let mut copies = managed::Copies::new(programs.join("codex-copies"));
            if !named {
                copies.primary = Some(k.db().clone());
            }
            codex.copies = Some(copies);
        }
        Ok(codex)
    }

    // The wire protocol names Codex. Waits, recovery and sign-in actions need
    // the exact provider ID, including for errors from the shared RPC code.
    pub(super) fn account_error(&self, mut error: Error) -> Error {
        if let Some(named) = &self.named
            && let Some(data) = &mut error.data
        {
            for field in ["provider", "need"] {
                if data[field] == ID {
                    data[field] = Value::String(named.id.clone());
                }
            }
        }
        error
    }

    pub(super) fn check_registered(&self) -> Result<()> {
        if let Some(named) = &self.named {
            named.db.read(|db| store::get(db, &named.id))?;
        }
        Ok(())
    }

    // Never follow a redirected program folder, login home or sign-in file.
    pub(super) fn check_folder(&self) -> Result<()> {
        let Some(named) = &self.named else { return Ok(()) };
        let mut path = self.home();
        for _ in 0..3 {
            check_path(path, true, &named.id)?;
            path = path.parent().ok_or_else(|| fault::no_access(&named.id))?;
        }
        check_path(&self.home().join("auth.json"), false, &named.id)
    }

    pub(super) fn check_login(&self, response: &Value, enrolling: bool) -> Result<()> {
        // A new program can report a different login on its very first
        // turn. Check the saved primary identity before opening a thread.
        // Reuse the turn's own account read, never initiate a sign-in.
        if !enrolling && let Some(db) = self.copies.as_ref().and_then(|m| m.primary.as_ref()) {
            let saved = db.read(|db| store::get(db, ID))?;
            if let Some(label) = saved.account.filter(|s| s.contains('@')) {
                let live = &response["account"];
                if live["type"] != "chatgpt" || live["email"].as_str() != label.split(", ").next() {
                    return Err(super::login::changed());
                }
            }
        }
        let Some(named) = &self.named else { return Ok(()) };
        let changed = || {
            Error::conflict(
                "Codex could not verify this personal ChatGPT account. Add a separate sign-in to use a different account.",
            )
        };
        if !recovery::can_continue(response) {
            return Err(changed());
        }
        let key = owner_key(response["account"]["email"].as_str().ok_or_else(changed)?);
        named.db.read(|db| {
            let p = store::get(db, &named.id)?;
            let owner = p.reach.codex_owner.as_deref().ok_or_else(changed)?;
            if owner != key && !(enrolling && owner.is_empty()) {
                return Err(changed());
            }
            if !enrolling && (!p.connected || p.disabled || !p.account.is_some_and(|a| owner_key(&a) == key))
            {
                return Err(changed());
            }
            Ok(())
        })
    }

    /// Only an explicit removal discards the dedicated local login and history.
    pub(crate) async fn remove_account(&self) -> Result<()> {
        if self.named.is_none() {
            return Ok(());
        }
        let _guard = self.live.lock().await;
        self.check_folder()?;
        match tokio::fs::remove_dir_all(self.home()).await {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(e) => Err(Error::unavailable(
                "The connection was removed but its local Codex folder could not be deleted.",
            )
            .detail(e)),
        }
    }
}

fn check_path(path: &Path, directory: bool, id: &str) -> Result<()> {
    match path.symlink_metadata() {
        Ok(m) if (directory && m.is_dir()) || (!directory && m.is_file()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        _ => Err(fault::no_access(id)),
    }
}
