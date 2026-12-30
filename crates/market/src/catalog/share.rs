//! Sharing: an installed package or one of the owner's own agents, skills, workflows or
//! dashboards as one file, signed with the owner's own key when they made one; reading such a
//! file back in; and the owner's sources.

use super::package::{self, Change, Manifest, Needs, PackageKind, Publisher};
use super::{community::MarketDraft, sign, sources, store};
use chausar_kernel::{Ctx, Error, NewEvent, Result, Secret, new_id};
use rusqlite::params;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::BTreeMap;

#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
#[serde(default)]
pub struct MarketExport {
    /// An installed package, exported as it was installed.
    pub installation: Option<String>,
    /// Or one of your own: agent | skill | workflow | dashboard, with its id.
    pub kind: Option<PackageKind>,
    pub item: Option<String>,
    /// For a business playbook: the fingerprint from `market.export_look`. What is written is
    /// exactly what was shown, or nothing.
    pub seen: Option<String>,
    /// For a business playbook: the lines found that "may be about" someone which the owner says
    /// are not, each by its finding's `id`. Each is answered on its own; one answer covers one line.
    #[serde(default)]
    pub not_about: Vec<String>,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct MarketExported {
    pub filename: String,
    /// The package file, to save or send.
    pub text: String,
    pub content: String,
    /// Signed with your own key.
    pub signed: bool,
}

fn slug(s: &str) -> String {
    let c: String =
        s.to_lowercase().chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '-' }).collect();
    let s = c.split('-').filter(|w| !w.is_empty()).collect::<Vec<_>>().join("-");
    if s.is_empty() { "package".into() } else { s.chars().take(60).collect() }
}

pub(crate) fn vault_name(ws: &str) -> String {
    format!("market:signing:{ws}")
}

pub async fn export(c: &Ctx, i: MarketExport) -> Result<MarketExported> {
    build(c, i, None).await
}

pub(super) async fn for_review(c: &Ctx, draft: &MarketDraft) -> Result<MarketExported> {
    let export =
        MarketExport { kind: Some(draft.kind), item: Some(draft.item.clone()), ..Default::default() };
    build(c, export, Some(draft)).await
}

async fn build(c: &Ctx, i: MarketExport, selection: Option<&MarketDraft>) -> Result<MarketExported> {
    let ws = c.workspace()?.to_string();
    if let Some(id) = &i.installation {
        if c.read(|db| crate::store::get(db, &ws, id)).is_ok_and(|x| x.kind == "playbook") {
            return playbook(c, &ws, id, i.seen.as_deref(), &i.not_about).await;
        }
        let row = c.read(|db| store::get(db, &ws, id))?;
        let p = package::parse(row.files)?;
        if p.manifest.kind == PackageKind::Dashboard {
            let d = super::content::dashboard(&p)?;
            super::tables::exportable(c, &d).await?;
        }
        return Ok(MarketExported {
            filename: format!("{}-{}.chausar.json", p.manifest.id, p.manifest.version),
            text: package::to_file(&p.files),
            content: p.hash,
            signed: p.files.contains_key(package::SIGNATURE),
        });
    }
    let (Some(kind), Some(item)) = (i.kind, i.item) else {
        return Err(Error::invalid("Say which installed package, or which of your own, to export."));
    };
    let me = c.read(|db| store::identity(db, &ws))?;
    let publisher = match &me {
        Some(m) => Publisher { id: m.publisher_id.clone(), name: m.name.clone() },
        None => Publisher { id: "unsigned".into(), name: "Not signed".into() },
    };
    let mut files = BTreeMap::new();
    let (title, summary, needs_ai) = match kind {
        PackageKind::Agent => {
            let a = c.call("agents.get", json!({"id": item})).await?;
            let mut file = json!({"name": a["name"], "role": a["role"], "description": a["description"], "personality": a["personality"], "icon": a["avatar"]["icon"], "color": a["avatar"]["color"], "tools": a["tools"]});
            if let Some(draft) = selection {
                // A legacy icon can refer to a private file. Only portable icon names travel.
                if let Some(icon) = file["icon"].as_str()
                    && !super::agent_template::portable_icon(icon)
                {
                    file["icon"] = Value::Null;
                }
                // Older readers reject this field instead of silently giving access to all skills.
                file["template"] = json!(true);
                files.insert(
                    super::agent_template::FILE.into(),
                    super::agent_template::collect(c, &a, draft).await?,
                );
                if let Some(revision) = &draft.portrait_revision {
                    let rgba = c.call("agents.portrait", json!({"id":item, "revision":revision})).await?;
                    files.insert(super::agent_template::PORTRAIT.into(), text(&rgba));
                }
            } else {
                // Standalone exports lack the template's restrictions and review.
                if a["wait_for_ai"] == true {
                    return Err(Error::invalid("This package cannot keep automatic AI switching off.")
                        .recovery("Export this agent from Agents to keep its backup settings."));
                }
                if !a["skills"].as_array().is_some_and(Vec::is_empty) {
                    return Err(Error::invalid("This package cannot keep the agent’s skill restrictions.")
                        .recovery("Export the agent from Agents to keep its skill settings."));
                }
            }
            files.insert("agent.yaml".into(), serde_norway::to_string(&file).map_err(Error::internal)?);
            files
                .insert("instructions.md".into(), a["instructions"].as_str().unwrap_or_default().to_string());
            (text(&a["name"]), text(&a["description"]), true)
        }
        PackageKind::Skill => {
            let s = c.call("skills.export", json!({"id": item})).await?;
            files.insert("SKILL.md".into(), text(&s["text"]));
            for f in s["files"].as_array().into_iter().flatten() {
                files.insert(text(&f["path"]), text(&f["text"]));
            }
            let g = c.call("skills.get", json!({"id": item})).await?;
            (text(&s["name"]), text(&g["description"]), false)
        }
        PackageKind::Workflow => {
            let w = c.call("workflows.export", json!({"id": item})).await?;
            files.insert("workflow.json".into(), serde_json::to_string_pretty(&w).map_err(Error::internal)?);
            let nodes = w["definition"]["nodes"].as_array().cloned().unwrap_or_default();
            (
                text(&w["title"]),
                text(&w["description"]),
                nodes.iter().any(|n| n["kind"] == "agent" || n["kind"] == "model"),
            )
        }
        PackageKind::Dashboard => {
            let d = c.call("dashboards.get", json!({"id": item})).await?;
            files.insert(
                "dashboard.json".into(),
                serde_json::to_string_pretty(&super::tables::portable(c, &d).await?)
                    .map_err(Error::internal)?,
            );
            (text(&d["title"]), format!("The dashboard {}.", text(&d["title"])), false)
        }
        k => return Err(Error::invalid(format!("A {} cannot be exported as a package.", k.as_str()))),
    };
    let summary = if summary.trim().is_empty() { title.clone() } else { summary };
    let mut m = Manifest {
        format: package::FORMAT.into(),
        kind,
        id: slug(&title),
        version: "1.0.0".into(),
        title: title.chars().take(80).collect(),
        summary: summary.chars().take(200).collect(),
        description: String::new(),
        category: "shared".into(),
        publisher: publisher.clone(),
        licence: "LicenseRef-Shared".into(),
        homepage: None,
        engine: format!(">={}", env!("CARGO_PKG_VERSION")),
        needs: Needs { ai: needs_ai, ..Default::default() },
        cost: None,
        may: vec![],
        changes: vec![Change { version: "1.0.0".into(), text: "Shared from Chausar.".into() }],
        fits: vec![],
        tags: vec![],
    };
    // What it may do is what its files use, so the receiver's preview finds nothing hidden.
    files.insert(package::MANIFEST.into(), serde_norway::to_string(&m).map_err(Error::internal)?);
    let draft = package::Package { manifest: m.clone(), hash: String::new(), files: files.clone() };
    m.may = super::powers::used(&draft).into_iter().collect();
    files.insert(package::MANIFEST.into(), serde_norway::to_string(&m).map_err(Error::internal)?);
    let hash = package::hash_files(&files);
    let mut signed = false;
    if me.is_some()
        && let Some(seed) = c.k.vault().get(&vault_name(&ws))?.and_then(|s| sign::seed_from(s.expose()))
    {
        files.insert(package::SIGNATURE.into(), sign::sign(&seed, &publisher.id, &hash));
        signed = true;
    }
    Ok(MarketExported {
        filename: format!("{}-1.0.0.chausar.json", m.id),
        text: package::to_file(&files),
        content: hash,
        signed,
    })
}

/// A business playbook as its owner has it now, after they saw what goes in and what stays. It is
/// put together and searched again here; what is written is those exact bytes, and only when
/// their digest is the one the owner looked at.
async fn playbook(
    c: &Ctx,
    _ws: &str,
    id: &str,
    seen: Option<&str>,
    not_about: &[String],
) -> Result<MarketExported> {
    let (w, look) = super::custom::look(c, id, not_about).await?;
    if seen != Some(look.fingerprint.as_str()) {
        return Err(Error::conflict("It changed since you looked, or you have not looked yet.")
            .recovery("Look at what goes in the file again, then save it."));
    }
    if look.blocked {
        return Err(Error::invalid(
            "Something in it must not leave Chausar. Change it where it is, then look again.",
        )
        .data(json!({"findings": look.findings})));
    }
    Ok(MarketExported { filename: w.filename, text: w.text, content: w.content, signed: w.signed })
}

fn text(v: &Value) -> String {
    v.as_str().unwrap_or_default().to_string()
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct MarketImport {
    /// The text of a `.chausar.json` package file.
    pub text: String,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct MarketImported {
    pub kind: PackageKind,
    pub id: String,
    pub version: String,
    pub source: String,
}

/// Keep a package from a file in the marketplace, under "Imported". Nothing is installed.
pub fn import(c: &Ctx, i: MarketImport) -> Result<MarketImported> {
    let ws = c.workspace()?.to_string();
    let p = package::from_file(&i.text)?;
    let m = &p.manifest;
    c.write(|tx| {
        tx.execute(
            "INSERT OR REPLACE INTO market_kept(workspace_id, source_id, kind, package_id, version, hash, files, added_at) VALUES (?,?,?,?,?,?,?,?)",
            params![ws, sources::IMPORTED, m.kind.as_str(), m.id, m.version, p.hash, serde_json::to_string(&p.files)?, tx.now],
        )?;
        tx.emit(NewEvent::new(&ws, "market", "imported", &m.id, json!({"kind": m.kind})))?;
        Ok(())
    })?;
    Ok(MarketImported {
        kind: m.kind,
        id: m.id.clone(),
        version: m.version.clone(),
        source: sources::IMPORTED.into(),
    })
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct MarketSourceAdd {
    /// folder | address
    pub kind: String,
    /// A folder on this computer or a shared drive, or an https address.
    pub location: String,
    #[serde(default)]
    pub title: Option<String>,
    /// Your organisation's own packages.
    #[serde(default)]
    pub organisation: bool,
}

pub async fn source_add(c: &Ctx, i: MarketSourceAdd) -> Result<store::Source> {
    let ws = c.workspace()?.to_string();
    let loc = i.location.trim().to_string();
    let title = i.title.clone().filter(|t| !t.trim().is_empty());
    let id = new_id("msr");
    let (title, kept, etag) = match i.kind.as_str() {
        "folder" => {
            let p = std::path::Path::new(&loc);
            if !p.is_absolute() || !p.is_dir() {
                return Err(Error::invalid("That is not a folder on this computer.")
                    .recovery("Choose the folder again."));
            }
            (
                title.unwrap_or_else(|| {
                    p.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or(loc.clone())
                }),
                vec![],
                None,
            )
        }
        "address" => {
            let fetched = super::refresh::fetch(&loc, None).await?;
            (
                title.unwrap_or_else(|| super::powers::host(&loc)),
                fetched.packages.unwrap_or_default(),
                fetched.etag,
            )
        }
        _ => return Err(Error::invalid("A source is a folder or an address.")),
    };
    c.write(|tx| {
        keep(tx, &ws, &id, &kept)?;
        let etag = super::refresh::seal(tx, &ws, &id, etag.as_deref())?;
        tx.execute(
            "INSERT INTO market_sources(id, workspace_id, kind, location, title, organisation, read_at, created_at, etag) VALUES (?1,?2,?3,?4,?5,?6,?7,?7,?8)",
            params![id, ws, i.kind, loc, title, i.organisation as i64, tx.now, etag],
        )?;
        tx.emit(NewEvent::new(&ws, "market", "source_added", &id, json!({})))?;
        Ok(())
    })?;
    c.read(|db| store::sources(db, &ws))?
        .into_iter()
        .find(|s| s.id == id)
        .ok_or_else(|| Error::internal("source not saved"))
}

fn keep(tx: &chausar_kernel::Tx, ws: &str, source: &str, ps: &[package::Package]) -> Result<()> {
    tx.execute("DELETE FROM market_kept WHERE workspace_id=? AND source_id=?", params![ws, source])?;
    for p in ps {
        tx.execute(
            "INSERT OR REPLACE INTO market_kept(workspace_id, source_id, kind, package_id, version, hash, files, added_at) VALUES (?,?,?,?,?,?,?,?)",
            params![ws, source, p.manifest.kind.as_str(), p.manifest.id, p.manifest.version, p.hash, serde_json::to_string(&p.files)?, tx.now],
        )?;
    }
    Ok(())
}

pub async fn source_refresh(c: &Ctx, id: &str) -> Result<store::Source> {
    let ws = c.workspace()?.to_string();
    let s = c
        .read(|db| store::sources(db, &ws))?
        .into_iter()
        .find(|s| s.id == id)
        .ok_or_else(|| Error::not_found("source", id))?;
    if s.kind == "address" {
        let (etag, revision) = c.read(|db| {
            let (saved, revision) = db.query_row(
                "SELECT etag, refresh_revision FROM market_sources WHERE workspace_id=? AND id=?",
                params![ws, id],
                |r| Ok((r.get::<_, Option<String>>(0)?, r.get::<_, i64>(1)?)),
            )?;
            Ok((super::refresh::prior(db, &ws, id, saved.as_deref())?, revision))
        })?;
        let got = super::refresh::fetch(&s.location, etag.as_deref()).await;
        c.write(|tx| {
            // A late response must not undo a later refresh or restore a removed source.
            let changed = tx.execute(
                "UPDATE market_sources SET refresh_revision=refresh_revision+1
                 WHERE workspace_id=? AND id=? AND location=? AND refresh_revision=?",
                params![ws, id, s.location, revision],
            )?;
            if changed != 1 {
                return Err(Error::conflict("The source changed. Check the saved list again."));
            }
            match &got {
                Ok(copy) => {
                    if let Some(packages) = &copy.packages {
                        keep(tx, &ws, id, packages)?;
                    } else {
                        let saved: Option<String> = tx.query_row(
                            "SELECT etag FROM market_sources WHERE workspace_id=? AND id=?",
                            params![ws,id], |r| r.get(0),
                        )?;
                        if super::refresh::prior(tx, &ws, id, saved.as_deref())? != etag {
                            return Err(Error::conflict("The source changed. Check the saved list again."));
                        }
                    }
                    let sealed = super::refresh::seal(tx, &ws, id, copy.etag.as_deref())?;
                    tx.execute(
                        "UPDATE market_sources SET problem=NULL, read_at=?, etag=? WHERE workspace_id=? AND id=?",
                        params![tx.now, sealed, ws, id],
                    )?;
                }
                Err(e) => {
                    tx.execute("UPDATE market_sources SET problem=? WHERE workspace_id=? AND id=?", params![e.message, ws, id])?;
                }
            }
            tx.emit(NewEvent::new(&ws, "market", "source_read", id, json!({})))?;
            Ok(())
        })?;
        got?;
    }
    c.read(|db| store::sources(db, &ws))?
        .into_iter()
        .find(|s| s.id == id)
        .ok_or_else(|| Error::not_found("source", id))
}

pub fn source_remove(c: &Ctx, id: &str) -> Result<()> {
    let ws = c.workspace()?.to_string();
    c.write(|tx| {
        let n = tx.execute("DELETE FROM market_sources WHERE id=? AND workspace_id=?", params![id, ws])?;
        if n == 0 {
            return Err(Error::not_found("source", id));
        }
        tx.execute("DELETE FROM market_kept WHERE workspace_id=? AND source_id=?", params![ws, id])?;
        tx.emit(NewEvent::new(&ws, "market", "source_removed", id, json!({})))?;
        Ok(())
    })
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct MarketIdentityMake {
    /// The name others see on what you share.
    pub name: String,
}

/// Make the owner's signing key. The secret half goes to the vault and is never shown.
pub fn identity_make(c: &Ctx, i: MarketIdentityMake) -> Result<store::OwnIdentity> {
    let ws = c.workspace()?.to_string();
    let name = i.name.trim().to_string();
    if name.is_empty() || name.chars().count() > 80 {
        return Err(Error::invalid("Give the name others will see, up to 80 characters."));
    }
    if c.read(|db| store::identity(db, &ws))?.is_some() {
        return Err(Error::conflict("You already have a key for sharing."));
    }
    let seed = sign::new_seed();
    let key = sign::public_of(&seed);
    let pid = slug(&name);
    c.write(|tx| {
        c.k.vault().put(tx, &vault_name(&ws), &Secret::new(sign::seed_text(&seed)))?;
        tx.execute(
            "INSERT INTO market_identity(workspace_id, publisher_id, name, key, created_at) VALUES (?,?,?,?,?)",
            params![ws, pid, name, key, tx.now],
        )?;
        Ok(())
    })?;
    c.read(|db| store::identity(db, &ws))?.ok_or_else(|| Error::internal("identity not saved"))
}
