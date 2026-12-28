//! Short-lived, per-engine grants. Only a host owner can opt a published edition
//! or a shipped package into a preview. No package files or credentials travel.
use super::{changed, edition, owner};
use crate::catalog::{
    life,
    package::{self, Package, PackageKind},
    sources::{self, BUILT_IN},
};
use chausar_kernel::{ById, Ctx, DONE, Dispatch, Effect, Error, Facts, HOUR, Kernel, Op, Result, Setup};
use rusqlite::{Connection, OptionalExtension, params};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::sync::{Arc, Mutex};
use uuid::Uuid;

const LIMIT: usize = 32;

#[derive(Clone, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct MarketPreviewTarget {
    kind: PackageKind,
    id: String,
    source: String,
    content: String,
}

#[derive(Clone, Debug, Deserialize, Serialize, JsonSchema)]
pub struct MarketPreviewLink {
    id: String,
    kind: PackageKind,
    title: String,
    version: String,
    expires_at: i64,
}

#[derive(Serialize, JsonSchema)]
struct MarketPreviewCreated {
    path: String,
    link: MarketPreviewLink,
}

#[derive(Clone)]
struct Grant {
    ws: String,
    token_hash: String,
    link: MarketPreviewLink,
    target: MarketPreviewTarget,
    summary: String,
    revision: Option<(String, String)>,
}

#[derive(Default)]
struct Links(Mutex<Vec<Grant>>);

fn grants<T>(k: &Kernel, f: impl FnOnce(&mut Vec<Grant>) -> Result<T>) -> Result<T> {
    let links = k.ext::<Links>().ok_or_else(changed)?;
    let mut links = links.0.lock().map_err(|_| changed())?;
    let now = k.now();
    links.retain(|g| (g.link.expires_at - HOUR..g.link.expires_at).contains(&now));
    f(&mut links)
}

impl Grant {
    fn current(&self, db: &Connection) -> Result<bool> {
        let active: bool = db.query_row(
            "SELECT EXISTS(SELECT 1 FROM workspaces WHERE id=? AND state='active'
             AND NOT EXISTS(SELECT 1 FROM holds WHERE workspace_id=workspaces.id))",
            [&self.ws],
            |r| r.get(0),
        )?;
        if !active {
            return Ok(false);
        }
        let Some((id, fingerprint)) = &self.revision else { return Ok(true) };
        Ok(db.query_row(
            "SELECT EXISTS(SELECT 1 FROM market_submissions WHERE workspace_id=? AND id=?
             AND source=? AND fingerprint=? AND state='published' AND files IS NOT NULL)",
            params![self.ws, id, self.target.source, fingerprint],
            |r| r.get(0),
        )?)
    }
}

pub(super) fn list(c: &Ctx, db: &Connection, ws: &str) -> Result<Vec<MarketPreviewLink>> {
    grants(&c.k, |links| {
        let mut out = vec![];
        for g in links.iter().filter(|g| g.ws == ws) {
            if g.current(db)? {
                out.push(g.link.clone());
            }
        }
        Ok(out)
    })
}

// Never resolve imported packages, local folders, installed copies or account settings.
async fn snapshot(c: &Ctx, target: &MarketPreviewTarget) -> Result<(Package, Option<(String, String)>)> {
    let ws = owner(c, true)?;
    let (p, revision) = match target.kind {
        PackageKind::Agent | PackageKind::Skill | PackageKind::Mcp if target.source == BUILT_IN => {
            // Match the signed-in review's digest, including every required skill.
            // Never fall back to a package from the owner's folders or other sources.
            let entries = sources::built_in();
            let entry =
                sources::pick(&entries, target.kind, &target.id, Some(BUILT_IN)).map_err(|_| changed())?;
            let plan = life::order(&entries, entry, &[]).map_err(|_| changed())?;
            if plan.iter().any(|x| x.publisher.id != BUILT_IN) || life::plan_hash(&plan) != target.content {
                return Err(changed());
            }
            let p = entry.package().ok_or_else(changed)?.clone();
            (p, None)
        }
        PackageKind::Agent | PackageKind::Skill if target.source.starts_with("shared-") => {
            let (id, fingerprint, raw) = c.read(|db| {
                db.query_row(
                    "SELECT id,fingerprint,files FROM market_submissions WHERE workspace_id=? AND source=?
                     AND kind=? AND package_id=? AND state='published'",
                    params![ws, target.source, target.kind.as_str(), target.id],
                    |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?)),
                )
                .optional()?
                .ok_or_else(changed)
            })?;
            let p = edition::parse(&raw, &fingerprint)?;
            if !p.manifest.needs.packages.is_empty() || p.hash != target.content {
                return Err(changed());
            }
            edition::inspect(c, p.clone(), target.source.clone()).await?;
            (p, Some((id, fingerprint)))
        }
        _ => return Err(changed()),
    };
    let m = &p.manifest;
    if m.kind != target.kind || m.id != target.id {
        return Err(changed());
    }
    // The public card has no use for addresses, even when the full package
    // uses an example address that passed local review.
    if [&m.title, &m.summary]
        .iter()
        .any(|s| s.contains("://") || s.contains('@') || !crate::lint::secrets(s).is_empty())
    {
        return Err(Error::invalid(
            "Remove addresses and private details from the public title and summary.",
        ));
    }
    Ok((p, revision))
}

async fn create(c: &Ctx, target: MarketPreviewTarget) -> Result<MarketPreviewCreated> {
    let ws = owner(c, true)?;
    let (p, revision) = snapshot(c, &target).await?;
    let token = package::sha256(&format!("{}{}", Uuid::new_v4(), Uuid::new_v4()));
    // The review handle is independent of the bearer token. It is safe in the
    // signed-in panel URL, receipt and management list, and cannot open the page.
    let link = MarketPreviewLink {
        id: Uuid::new_v4().simple().to_string(),
        kind: target.kind,
        title: p.manifest.title,
        version: p.manifest.version,
        expires_at: c.k.now() + HOUR,
    };
    let g = Grant {
        ws: ws.into(),
        token_hash: package::sha256(&token),
        link: link.clone(),
        target,
        summary: p.manifest.summary,
        revision,
    };
    c.external(
        "market.preview_link_create",
        &format!("market:preview:{}", link.id),
        "Share a marketplace preview with anyone with the link for one hour",
        json!({"target":g.target,"expires_at":link.expires_at}),
        || async {
            let result = c.write(|tx| {
                grants(&c.k, |links| {
                    if !g.current(tx)? || c.k.now() >= link.expires_at {
                        return Err(changed());
                    }
                    let same = |old: &Grant| {
                        old.ws == ws
                            && old.target.source == g.target.source
                            && old.target.kind == g.target.kind
                            && old.target.id == g.target.id
                    };
                    if links.len() >= LIMIT {
                        // Withdrawn editions cannot be managed and must not occupy the last slot.
                        links.retain(|old| old.current(tx).unwrap_or(true));
                    }
                    if links.len() >= LIMIT && !links.iter().any(same) {
                        return Err(Error::conflict("Too many preview links. Revoke one or wait an hour."));
                    }
                    super::event(tx, ws, &link.id)?;
                    links.retain(|old| !same(old));
                    links.push(g.clone());
                    Ok(())
                })
            });
            match result {
                Ok(()) => Dispatch::Confirmed(json!({"id":link.id})),
                Err(e) => Dispatch::Rejected(e),
            }
        },
    )
    .await?;
    Ok(MarketPreviewCreated { path: format!("/market-preview/{token}"), link })
}

fn revoke(c: &Ctx, id: &str) -> Result<()> {
    let ws = owner(c, true)?;
    c.write(|tx| {
        grants(&c.k, |links| {
            let index = links.iter().position(|g| g.ws == ws && g.link.id == id).ok_or_else(changed)?;
            super::event(tx, ws, id)?;
            links.swap_remove(index);
            Ok(())
        })
    })
}

fn resolve(k: &Kernel, matches: impl Fn(&Grant) -> bool) -> Result<Grant> {
    k.db().read(|db| {
        grants(k, |links| {
            let g = links.iter().find(|g| matches(g)).ok_or_else(changed)?;
            if !g.current(db)? {
                return Err(changed());
            }
            Ok(g.clone())
        })
    })
}

pub(super) fn register(s: &mut Setup) {
    s.provide(Arc::new(Links::default()));
    s.ops.add(
        Op::new(Effect::Publish, "market.preview_link_create", "Make a public marketplace preview")
            .ui_only()
            .owner_only()
            .facts(|v| Facts { content: v["content"].as_str().map(str::to_owned), ..Default::default() }),
        |c: Ctx, target: MarketPreviewTarget| async move { create(&c, target).await },
    );
    s.ops.add(
        Op::new(Effect::Admin, "market.preview_link_revoke", "Revoke a marketplace preview link")
            .ui_only()
            .owner_only(),
        |c: Ctx, i: ById| async move {
            revoke(&c, &i.id)?;
            Ok(DONE)
        },
    );
    s.ops.add(
        Op::read("market.preview_target", "Find the exact package for local review").ui_only().owner_only(),
        |c: Ctx, i: ById| async move {
            owner(&c, false)?;
            Ok(resolve(&c.k, |g| g.link.id == i.id)?.target)
        },
    );
}

/// This is the entire anonymous projection. No URL values or package-supplied markup.
pub fn page(k: &Kernel, token: &str) -> Option<String> {
    if token.len() != 64 || !token.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)) {
        return None;
    }
    let hash = package::sha256(token);
    // Unknown tokens should not cause database reads.
    grants(k, |links| links.iter().any(|g| g.token_hash == hash).then_some(()).ok_or_else(changed)).ok()?;
    let g = resolve(k, |g| g.token_hash == hash).ok()?;
    let (kind, hindi) = match g.link.kind {
        PackageKind::Agent => ("Agent", "एजेंट"),
        PackageKind::Skill => ("Skill", "हुनर"),
        PackageKind::Mcp => ("App", "ऐप"),
        _ => return None,
    };
    let escape = |s: &str| s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;");
    let title = escape(&g.link.title);
    let summary = escape(&g.summary);
    let version = escape(&g.link.version);
    let expires =
        chrono::DateTime::from_timestamp_millis(g.link.expires_at)?.format("%d %b %Y %H:%M UTC").to_string();
    let id = g.link.id;
    Some(format!(
        r#"<!doctype html>
<html lang="en"><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1">
<title>Chausar · {title}</title>
<style>body{{color-scheme:light dark;font:100%/1.6 system-ui,sans-serif;max-width:36rem;margin:8vh auto;padding:1.5rem;overflow-wrap:anywhere}} h1{{line-height:1.25}} a{{display:inline-block;background:#14643f;color:white;padding:.65rem 1rem;border-radius:.6rem}}</style>
<main><strong>Chausar · {kind} / <span lang="hi">{hindi}</span> · {version}</strong>
<h1 dir="auto">{title}</h1><p dir="auto">{summary}</p>
<p>Preview only. Sign in as an owner on this service to review permissions and decide whether to install.</p>
<p lang="hi">यह सिर्फ़ पूर्वावलोकन है। अनुमतियाँ जाँचने और इंस्टॉल करने का फ़ैसला लेने के लिए इसी सेवा पर मालिक के रूप में साइन इन करें।</p>
<a rel="noreferrer" href="/market?panel=package:preview/{id}">Review in Chausar · <span lang="hi">चौसर में जाँचें</span></a>
<a rel="noreferrer" href="chausar://market-preview/{id}">Open the desktop app · <span lang="hi">डेस्कटॉप ऐप खोलें</span></a>
<p><small>Expires / <span lang="hi">समाप्ति</span> · {expires}</small></p></main></html>"#
    ))
}
