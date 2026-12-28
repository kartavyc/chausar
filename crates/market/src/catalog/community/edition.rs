//! Resolve local items on the host. No endpoint accepts a zip, a file path or caller-supplied
//! package bytes. A submit always rebuilds the preview, including current privacy checks.
use super::{MarketDraft, MarketRevision, changed, owner, pending, source};
use crate::catalog::{
    agent_template, content, custom,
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

pub(super) async fn inspect(c: &Ctx, p: Package, stream: String) -> Result<MarketEdition> {
    let text = package::to_file(&p.files);
    // Hex pixels routinely look like phone numbers. Only remove an exact, validated
    // raster from the text scan. Review, signature and fingerprint cover the whole file.
    let mut scan = None;
    if p.manifest.kind == PackageKind::Agent && p.files.contains_key(agent_template::PORTRAIT) {
        agent_template::read(&p)?;
        let mut files = p.files.clone();
        files.remove(agent_template::PORTRAIT);
        scan = Some(package::to_file(&files));
    }
    if custom::findings(scan.as_deref().unwrap_or(&text), &BTreeMap::new(), &[], &custom::held(c).await)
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
        let pb = crate::install::run::parse(&content::playbook_files(p))?;
        if !crate::install::grants::problems(&c.k, &pb).is_empty() {
            return Err(Error::invalid("This playbook asks for permissions it cannot use."));
        }
    }
    Ok(describe(p, stream, powers, package::sha256(&text)))
}

fn describe(p: &Package, source: String, powers: Vec<powers::Power>, fingerprint: String) -> MarketEdition {
    let m = &p.manifest;
    MarketEdition {
        source,
        kind: m.kind,
        package_id: m.id.clone(),
        version: m.version.clone(),
        title: m.title.clone(),
        changes: m.changes.first().map(|v| v.text.clone()).unwrap_or_default(),
        fingerprint,
        files: p.files.clone(),
        powers,
    }
}

pub async fn draft(c: &Ctx, i: &MarketDraft) -> Result<MarketEdition> {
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
    if i.kind != PackageKind::Agent && (!i.skill_ids.is_empty() || !i.routine_ids.is_empty()) {
        return Err(Error::invalid("Choose an agent to share skills or routines with it."));
    }
    if i.kind != PackageKind::Agent && i.portrait_revision.is_some() {
        return Err(Error::invalid("Choose an agent to share its picture."));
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
            let exported = share::for_review(c, i).await?;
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
        manifest["version"] = serde_json::Value::String(i.version.clone());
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

/// Read review material as data, even when a fresh privacy check would prevent publication.
pub(super) fn review(c: &Ctx, i: &MarketRevision) -> Result<MarketEdition> {
    let (_, p, stream) = snapshot(c, i)?;
    let powers = powers::powers(&c.k, &p).0;
    Ok(describe(&p, stream, powers, i.fingerprint.clone()))
}

pub(super) fn snapshot(c: &Ctx, i: &MarketRevision) -> Result<(String, Package, String)> {
    owner(c, true)?;
    let (ws, row, raw) = c.read(|db| {
        let (ws, row) = pending(db, i)?;
        let raw: String =
            db.query_row("SELECT files FROM market_submissions WHERE id=?", [&row.id], |r| r.get(0))?;
        Ok((ws, row, raw))
    })?;
    Ok((ws, parse(&raw, &i.fingerprint)?, row.source))
}
