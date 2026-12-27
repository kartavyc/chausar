//! Resolve local items on the host. No endpoint accepts a zip, a file path or caller-supplied
//! package bytes. A submit always rebuilds the preview, including current privacy checks.
use super::{MarketDraft, MarketRevision, changed, get, owner, source};
use crate::catalog::{
    custom,
    package::{self, Change, Package, PackageKind},
    powers, preview, share, sign,
    sources::Entry,
};
use chausar_kernel::{Ctx, Error, Result};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct MarketEdition {
    pub source: String,
    pub kind: PackageKind,
    pub package_id: String,
    pub version: String,
    pub title: String,
    pub changes: String,
    pub fingerprint: String,
    pub files: BTreeMap<String, String>,
    pub powers: Vec<powers::Power>,
}

pub fn parse(raw: &str, fingerprint: &str) -> Result<Package> {
    let files = serde_json::from_str(raw)?;
    if package::sha256(&package::to_file(&files)) != fingerprint {
        return Err(changed());
    }
    package::parse(files)
}

fn privacy() -> Error {
    Error::invalid("Check the original for private records, account details or secrets before sharing.")
}

async fn inspect(c: &Ctx, p: Package, stream: String) -> Result<MarketEdition> {
    let text = package::to_file(&p.files);
    if custom::findings(&text, &BTreeMap::new(), &[], &custom::held(c).await)
        .iter()
        .any(|f| f.blocks || f.kind == "contact")
    {
        return Err(privacy());
    }
    let entry = Entry::from_package(p, source(stream.clone()));
    let (_, blocked) = preview::problems(&entry, &preview::owner_names(c).await, None);
    let p = entry.package().ok_or_else(changed)?;
    let (powers, findings) = powers::powers(&c.k, p);
    if !blocked.is_empty() || findings.iter().any(|f| f.blocks) {
        return Err(Error::invalid(
            "This package failed its safety or compatibility checks. Review the original before sharing.",
        ));
    }
    if entry.kind == PackageKind::Playbook {
        let pb = crate::install::run::parse(&p.files)?;
        if !crate::install::grants::problems(&c.k, &pb).is_empty() {
            return Err(Error::invalid("This playbook asks for permissions it cannot use."));
        }
    }
    Ok(MarketEdition {
        source: stream,
        kind: entry.kind,
        package_id: entry.id.clone(),
        version: entry.version.clone(),
        title: entry.title.clone(),
        changes: p.manifest.changes.first().map(|v| v.text.clone()).unwrap_or_default(),
        fingerprint: package::sha256(&text),
        files: p.files.clone(),
        powers,
    })
}

pub async fn draft(c: &Ctx, i: MarketDraft) -> Result<MarketEdition> {
    let ws = owner(c, false)?;
    if i.version.len() > 32
        || semver::Version::parse(&i.version).is_err()
        || !i.version.bytes().all(|b| b.is_ascii_digit() || b == b'.')
    {
        return Err(Error::invalid("Use a version like 1.0.0."));
    }
    if i.changes.trim().is_empty() || i.changes.chars().count() > 280 {
        return Err(Error::invalid("Describe this version in 1 to 280 characters."));
    }
    let mut p = match i.kind {
        PackageKind::Playbook => {
            let (w, look) = custom::look(c, &i.item, &[]).await?;
            if look.blocked {
                return Err(privacy());
            }
            package::parse(w.files)?
        }
        PackageKind::Agent | PackageKind::Skill | PackageKind::Workflow | PackageKind::Dashboard => {
            let exported = share::export(
                c,
                share::MarketExport { kind: Some(i.kind), item: Some(i.item), ..Default::default() },
            )
            .await?;
            package::from_file(&exported.text)?
        }
        _ => return Err(Error::invalid("Choose a skill, agent, workflow, dashboard or playbook.")),
    };
    let m = &mut p.manifest;
    // An opaque source per publisher workspace and package. Never show a workspace name or id.
    let key = package::sha256(&format!("{ws}/{}/{}", m.kind.as_str(), m.id));
    let stream = format!("shared-{}", &key[..32]);
    m.version = i.version.clone();
    m.changes = vec![Change { version: i.version.clone(), text: i.changes.trim().to_string() }];
    if i.kind == PackageKind::Playbook {
        let file = p.files.get_mut("playbook.yaml").ok_or_else(changed)?;
        let mut manifest: serde_json::Value = serde_norway::from_str(file).map_err(Error::internal)?;
        manifest["version"] = serde_json::Value::String(i.version);
        *file = serde_norway::to_string(&manifest).map_err(Error::internal)?;
    }
    p.files.insert(package::MANIFEST.into(), serde_norway::to_string(m).map_err(Error::internal)?);
    if p.files.remove(package::SIGNATURE).is_some() {
        let key =
            c.k.vault()
                .get(&share::vault_name(ws))?
                .and_then(|s| sign::seed_from(s.expose()))
                .ok_or_else(changed)?;
        let signature = sign::sign(&key, &m.publisher.id, &package::hash_files(&p.files));
        p.files.insert(package::SIGNATURE.into(), signature);
    }
    inspect(c, package::parse(p.files)?, stream).await
}

pub async fn review(c: &Ctx, i: &MarketRevision) -> Result<MarketEdition> {
    let ws = owner(c, true)?;
    let (row, raw) = c.read(|db| {
        let row = get(db, ws, i)?;
        if row.state != super::SubmissionState::Pending {
            return Err(changed());
        }
        let raw: String = db.query_row(
            "SELECT files FROM market_submissions WHERE workspace_id=? AND id=?",
            [ws, &row.id],
            |r| r.get(0),
        )?;
        Ok((row, raw))
    })?;
    inspect(c, parse(&raw, &i.fingerprint)?, row.source).await
}
