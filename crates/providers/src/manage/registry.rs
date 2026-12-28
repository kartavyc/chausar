//! Owner-requested public ACP catalog. Fetching an index never fetches an asset.
//! A second decision checks the exact entry again, then adds a switched-off program.
//! Connecting and allowing work remain the usual, separate provider operations.
mod catalog;
mod package;
#[cfg(test)]
mod tests;

use super::{
    Desk, roster,
    store::{self, Provider, Reach},
};
use crate::backend::Found;
use catalog::AcpEntry;
use chausar_kernel::{Code, Ctx, Error, Result, new_id};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(super) struct AcpCatalog {}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(super) struct InstallAcp {
    id: String,
    revision: String,
    agreed: bool,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub(super) struct Installed {
    id: String,
    pub digest: String,
}

fn bad() -> Error {
    Error::invalid("Chausar could not verify this ACP catalog or download.")
        .recovery("Refresh the catalog or add a trusted local command.")
}

fn unavailable() -> Error {
    Error::unavailable("The ACP registry or download is unavailable. Try again later.")
}

fn changed() -> Error {
    Error::conflict("This ACP entry changed or is already set up. Refresh the catalog and review it again.")
}

pub(super) fn owner(c: &Ctx) -> Result<()> {
    if !c.is_host_owner() || c.is_optional_fetch() || c.approval().is_some() {
        return Err(Error::new(Code::Denied, "Only the host owner can manage ACP registry programs."));
    }
    Ok(())
}

fn location(c: &Ctx, id: &str) -> Result<PathBuf> {
    if !id
        .strip_prefix("provider_")
        .is_some_and(|s| s.len() == 32 && s.bytes().all(|b| b.is_ascii_hexdigit()))
    {
        return Err(bad());
    }
    Ok(c.k.home().dir("programs")?.join(format!("acp-{id}")))
}

pub(super) fn remove(c: &Ctx, id: &str) -> Result<()> {
    match std::fs::remove_dir_all(location(c, id)?) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        result => Ok(result?),
    }
}

pub(crate) async fn verify(program: &Path, expected: &str) -> Result<()> {
    let path = program.to_owned();
    let hash = tokio::task::spawn_blocking(move || package::fingerprint(&path)).await?;
    if hash.is_ok_and(|hash| hash == expected) { Ok(()) } else { Err(bad()) }
}

fn selected(entries: Vec<AcpEntry>, input: &InstallAcp) -> Result<AcpEntry> {
    entries
        .into_iter()
        .find(|entry| {
            input.agreed
                && entry.id == input.id
                && entry.revision == input.revision
                && entry.download.is_some()
                && !entry.installed
                && entry.provider_id.is_none()
        })
        .ok_or_else(changed)
}

impl Desk {
    pub(super) async fn acp_catalog(&self, c: &Ctx, _: AcpCatalog) -> Result<Vec<AcpEntry>> {
        owner(c)?;
        c.before_acting()?;
        let bytes = package::catalog().await?;
        let saved = c.read(store::list)?;
        let desk = self.clone();
        tokio::task::spawn_blocking(move || desk.preview(&bytes, &saved)).await?
    }

    fn preview(&self, bytes: &[u8], saved: &[Provider]) -> Result<Vec<AcpEntry>> {
        let known: Vec<_> = self
            .roster
            .iter()
            .filter_map(|l| match &l.make {
                roster::Make::Acp(p) => Some(p.clone()),
                _ => None,
            })
            .collect();
        let mut entries = catalog::parse(bytes, &catalog::target(), &known)?;
        for entry in &mut entries {
            if let Some(p) =
                saved.iter().find(|p| p.reach.registry.as_ref().is_some_and(|r| r.id == entry.id))
            {
                entry.provider_id = Some(p.id.clone());
            }
            if let Some(id) = &entry.provider_id {
                entry.installed = self
                    .backend(id)
                    .ok()
                    .and_then(|b| b.program_presence())
                    .is_some_and(|h| h.found == Found::Unproven);
                entry.download = None;
            }
        }
        entries.sort_by_key(|e| (!e.installed, e.download.is_none(), e.name.to_lowercase()));
        Ok(entries)
    }

    pub(super) async fn install_acp(&self, c: &Ctx, input: InstallAcp) -> Result<Provider> {
        owner(c)?;
        if !input.agreed
            || input.id.is_empty()
            || input.id.len() > 48
            || input.revision.len() != 64
            || !input.revision.bytes().all(|b| b.is_ascii_hexdigit())
        {
            return Err(changed());
        }
        let entry = selected(self.acp_catalog(c, AcpCatalog {}).await?, &input)?;
        let binary = entry.download.as_ref().ok_or_else(changed)?;
        let id = new_id("provider");
        c.before_acting()?;
        let stage = package::Staged::create(location(c, &id)?)?;
        let (stage, digest) = stage.download(binary.clone()).await?;
        self.add_copy(c, &id, &entry, stage, digest)
    }

    fn add_copy(
        &self,
        c: &Ctx,
        id: &str,
        entry: &AcpEntry,
        stage: package::Staged,
        digest: String,
    ) -> Result<Provider> {
        owner(c)?;
        let name = format!("ACP · {}", entry.id);
        let reach = Reach {
            registry: Some(Installed { id: entry.id.clone(), digest }),
            command: stage.program().to_str().ok_or_else(bad)?.into(),
            args: entry.download.as_ref().ok_or_else(changed)?.args.clone(),
            custom: true,
            ..Reach::default()
        };
        let listed = roster::Listed::custom(id, &name, &reach);
        let backend = listed.build_saved(&c.k, &reach)?;
        let provider = c.write(|tx| {
            if store::list(tx)?.iter().any(|p| {
                p.name.eq_ignore_ascii_case(&name)
                    || p.reach.registry.as_ref().is_some_and(|r| r.id == entry.id)
            }) {
                return Err(changed());
            }
            store::ensure(tx, id, &name, listed.kind, &reach)?;
            // Neither background discovery nor a manual scan should run a new download.
            tx.execute("UPDATE providers SET disabled=1 WHERE id=?", [id])?;
            store::note_program_found(tx, &store::get(tx, id)?, Some(&entry.version))?;
            store::get(tx, id)
        })?;
        stage.keep();
        self.install(&c.k, &provider, &reach, backend)?;
        Ok(provider)
    }
}
