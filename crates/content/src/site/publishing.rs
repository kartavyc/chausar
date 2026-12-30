//! A publication only points to existing checked bytes. Every activation has a new
//! address and revision. A reviewed replacement can never replace a later decision.
use super::{FormMode, SiteId, SiteStage, build, capacity, store, web};
use chausar_kernel::rusqlite::{Connection, OptionalExtension, params};
use chausar_kernel::shown::Shown;
use chausar_kernel::{
    Actor, Code, Ctx, Dispatch, Effect, Error, Facts, NewEvent, Op, Result, Secret, Setup, Tx, new_id,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct SiteCandidate {
    site_id: String,
    version_id: String,
}

#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct SitePublish {
    site_id: String,
    version_id: String,
    content: String,
    revision: String,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct SitePublicationId {
    site_id: String,
    revision: String,
}

#[derive(Serialize, JsonSchema)]
struct SitePublishReview {
    input: SitePublish,
    business: String,
    n: i64,
    pages: usize,
    warnings: i64,
    replaces: Option<i64>,
}

#[derive(Serialize, JsonSchema)]
struct SitePublication {
    revision: String,
    live: Option<SiteEdition>,
    /// What every published website on this computer takes up. Only `sites.publication` says it,
    /// and only to the owner: it counts workspaces a member or an agent may not see.
    hosting: Option<capacity::SiteHosting>,
}

#[derive(Serialize, JsonSchema)]
struct SiteEdition {
    version_id: String,
    n: i64,
    published_at: i64,
    available: bool,
}

#[derive(Serialize, JsonSchema)]
struct SiteAddress {
    path: String,
}

fn changed() -> Error {
    Error::conflict("The website or its link changed. Review the version again.")
}

fn owner(c: &Ctx) -> Result<()> {
    if !matches!(c.actor, Actor::Owner) {
        return Err(Error::new(Code::Denied, "Only the owner can manage website links."));
    }
    Ok(())
}

fn public_path(path: &str) -> bool {
    path.len() <= 512
        && path.split('/').all(|s| {
            !s.is_empty()
                && !s.starts_with('.')
                && s.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.'))
        })
        && matches!(path.rsplit_once('.'), Some((_, "html" | "css" | "jpg" | "jpeg" | "png" | "webp")))
}

fn checked(db: &Connection, ws: &str, site: &str, id: &str, now: i64) -> Result<store::Version> {
    if chausar_kernel::hold::is_held(db, ws)? || store::site(db, ws, site)?.state == SiteStage::Archived {
        return Err(changed());
    }
    let v = store::version(db, ws, id)?;
    if v.site_id != site {
        return Err(changed());
    }
    if v.body.form.mode != FormMode::LinksOnly {
        return Err(Error::invalid("Build a version with contact links instead of a form."));
    }
    if v.blocking != 0 || v.findings.iter().any(|f| f.level == super::checks::Level::Blocking) {
        return Err(Error::invalid("Fix the website checks and build again before publishing."));
    }
    let mut paths = std::collections::BTreeSet::new();
    if v.files.iter().any(|f| {
        !paths.insert(f.path.as_str())
            || !(public_path(&f.path) || matches!(f.path.as_str(), "robots.txt" | "sitemap.xml"))
    }) || !paths.contains("index.html")
        || !paths.contains("style.css")
        || crate::store::sha256(&serde_json::to_vec(&v.files).map_err(Error::internal)?) != v.content
    {
        return Err(changed());
    }
    if !build::may_share(db, ws, &v.body, now)? {
        return Err(Error::invalid("Check permission to use the website pictures and build again."));
    }
    Ok(v)
}

fn bytes(db: &Connection, ws: &str, f: &store::FileEntry) -> Result<Vec<u8>> {
    let data = store::file(db, ws, &f.sha)?;
    if data.len() as u64 != f.size || crate::store::sha256(&data) != f.sha {
        return Err(changed());
    }
    Ok(data)
}

fn status(db: &Connection, ws: &str, site: &str, now: i64) -> Result<SitePublication> {
    store::site(db, ws, site)?;
    let row = db
        .query_row(
            "SELECT revision,version_id,content,published_at,token_hash IS NOT NULL
         FROM sites_publications WHERE workspace_id=? AND site_id=?",
            params![ws, site],
            |r| {
                Ok((
                    r.get(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                    r.get(3)?,
                    r.get::<_, bool>(4)?,
                ))
            },
        )
        .optional()?;
    let Some((revision, version_id, content, published_at, active)) = row else {
        return Ok(SitePublication { revision: "none".into(), live: None, hosting: None });
    };
    let live = if active {
        let available = checked(db, ws, site, &version_id, now).is_ok_and(|v| v.content == content);
        let n = store::version(db, ws, &version_id)?.n;
        Some(SiteEdition { version_id, n, published_at, available })
    } else {
        None
    };
    Ok(SitePublication { revision, live, hosting: None })
}

fn review(db: &Connection, ws: &str, site: &str, id: &str, now: i64) -> Result<SitePublishReview> {
    let v = checked(db, ws, site, id, now)?;
    for f in &v.files {
        let data = bytes(db, ws, f)?;
        if f.path.ends_with(".html") {
            static ACTIVE: std::sync::LazyLock<scraper::Selector> = std::sync::LazyLock::new(|| {
                scraper::Selector::parse(
                    "form, input, button, base, iframe, embed, object, meta[http-equiv], script[src],
                     script:not([type='application/ld+json']), link:not([rel=stylesheet],[rel=alternate],[rel=canonical])",
                ).expect("a fixed selector")
            });
            let html = std::str::from_utf8(&data).map_err(|_| changed())?;
            // Validate on review and again at activation. Every visitor response
            // is pinned to this exact hash and sandboxed, even after a restore.
            if scraper::Html::parse_document(html).select(&ACTIVE).next().is_some() {
                return Err(changed());
            }
        }
    }
    let current = status(db, ws, site, now)?;
    Ok(SitePublishReview {
        input: SitePublish {
            site_id: site.into(),
            version_id: id.into(),
            content: v.content,
            revision: current.revision,
        },
        business: v.body.business.name,
        n: v.n,
        pages: v.files.iter().filter(|f| f.path.ends_with(".html")).count(),
        warnings: v.warnings,
        replaces: current.live.map(|l| l.n),
    })
}

fn verify(db: &Connection, ws: &str, i: &SitePublish, now: i64) -> Result<SitePublishReview> {
    let r = review(db, ws, &i.site_id, &i.version_id, now)?;
    if r.input.content != i.content || r.input.revision != i.revision {
        return Err(changed());
    }
    Ok(r)
}

async fn shown(c: Ctx, input: Value) -> Result<Vec<Shown>> {
    let i: SitePublish = chausar_kernel::op::parse(input)?;
    c.read(|db| {
        let ws = c.workspace()?;
        let r = verify(db, ws, &i, c.k.now())?;
        let v = store::version(db, ws, &i.version_id)?;
        let mut lines = vec![
            Shown::new("Website", r.business),
            Shown::new("Version", r.n.to_string()),
            Shown::new(
                "Who can see it",
                "Anyone with the link who can reach this Chausar. No sign-in is needed.",
            ),
            Shown::new("Warnings", r.warnings.to_string()),
        ];
        if let Some(n) = r.replaces {
            lines.push(Shown::new("Link that stops working", format!("Version {n}")));
        }
        lines.extend(
            v.files.iter().filter(|f| public_path(&f.path)).map(|f| Shown::file(&f.path, f.size, &f.sha)),
        );
        Ok(lines)
    })
}

fn key(ws: &str, id: &str) -> String {
    format!("site-link:{}:", web::hash(&json!([ws, id]).to_string()))
}

fn activate(c: &Ctx, ws: &str, i: &SitePublish) -> Result<String> {
    c.write(|tx| {
        let r = verify(tx, ws, i, tx.now)?;
        // Another workspace may have taken the last slot after review. Check
        // inside the writer transaction before minting or replacing a link.
        if r.replaces.is_none() {
            capacity::available(tx)?;
        }
        let token = Secret::new(web::token());
        let revision = new_id("sp");
        c.k.vault().put(tx, &key(ws, &i.site_id), &token)?;
        tx.execute(
            "INSERT INTO sites_publications
                (site_id,workspace_id,revision,version_id,content,token_hash,published_at)
             VALUES(?,?,?,?,?,?,?) ON CONFLICT(site_id) DO UPDATE SET revision=excluded.revision,
                version_id=excluded.version_id, content=excluded.content,
                token_hash=excluded.token_hash, published_at=excluded.published_at",
            params![i.site_id, ws, revision, i.version_id, i.content, web::hash(token.expose()), tx.now],
        )?;
        tx.emit(NewEvent::new(
            ws,
            "sites",
            "published",
            &i.site_id,
            json!({"n": r.n, "version_id": i.version_id, "replaces": r.replaces}),
        ))?;
        Ok(revision)
    })
}

async fn publish(c: Ctx, i: SitePublish) -> Result<SitePublication> {
    let free = capacity::free(&c);
    publish_with(c, i, free).await
}

/// A replacement adds no website and its files are already stored, so a version built earlier can go
/// out even when the disk is nearly full.
async fn publish_with(c: Ctx, i: SitePublish, free: Option<u64>) -> Result<SitePublication> {
    if !matches!(c.actor, Actor::Owner | Actor::Agent { .. } | Actor::Workflow { .. }) {
        owner(&c)?;
    }
    let ws = c.workspace()?;
    let r = c.read(|db| verify(db, ws, &i, c.k.now()))?;
    if r.replaces.is_none() {
        capacity::room(free, 0)?;
    }
    let request = serde_json::to_value(&i).map_err(Error::internal)?;
    let receipt = format!("site-publish:{}", web::hash(&json!([ws, request]).to_string()));
    let summary = format!("Publish website version {}", r.n);
    c.external("sites.publish", &receipt, &summary, request, || async {
        match activate(&c, ws, &i) {
            Ok(revision) => Dispatch::Confirmed(json!({"revision":revision})),
            Err(e) => Dispatch::Rejected(e),
        }
    })
    .await?;
    c.read(|db| status(db, ws, &i.site_id, c.k.now()))
}

fn require_active(db: &Connection, ws: &str, i: &SitePublicationId) -> Result<String> {
    db.query_row(
        "SELECT token_hash FROM sites_publications
         WHERE workspace_id=? AND site_id=? AND revision=? AND token_hash IS NOT NULL",
        params![ws, i.site_id, i.revision],
        |r| r.get(0),
    )
    .optional()?
    .ok_or_else(changed)
}

fn link(c: &Ctx, i: SitePublicationId) -> Result<SiteAddress> {
    owner(c)?;
    let ws = c.workspace()?;
    let token = c.k.vault().get(&key(ws, &i.site_id))?.ok_or_else(changed)?;
    c.read(|db| {
        if require_active(db, ws, &i)? != web::hash(token.expose())
            || !status(db, ws, &i.site_id, c.k.now())?.live.is_some_and(|l| l.available)
        {
            return Err(changed());
        }
        Ok(SiteAddress { path: format!("/api/sites/live/{}/", token.expose()) })
    })
}

pub(super) fn close(tx: &Tx, ws: &str, site: &str) -> Result<()> {
    if tx.execute(
        "UPDATE sites_publications SET token_hash=NULL, revision=?
         WHERE workspace_id=? AND site_id=? AND token_hash IS NOT NULL",
        params![new_id("sp"), ws, site],
    )? != 0
    {
        chausar_kernel::Vault::remove_named(tx, &key(ws, site))?;
        tx.emit(NewEvent::new(ws, "sites", "unpublished", site, json!({})))?;
    }
    Ok(())
}

pub(super) fn revoke_version(tx: &Tx, ws: &str, vid: &str) -> Result<()> {
    let site = tx
        .query_row(
            "SELECT site_id FROM sites_publications WHERE workspace_id=? AND version_id=?",
            params![ws, vid],
            |r| r.get::<_, String>(0),
        )
        .optional()?;
    if let Some(site) = site {
        close(tx, ws, &site)?;
    }
    Ok(())
}

pub(super) fn revoke_workspace(tx: &Tx, ws: &str) -> Result<()> {
    let mut q =
        tx.prepare("SELECT site_id FROM sites_publications WHERE workspace_id=? AND token_hash IS NOT NULL")?;
    let sites = q.query_map([ws], |r| r.get::<_, String>(0))?.collect::<std::result::Result<Vec<_>, _>>()?;
    for site in sites {
        close(tx, ws, &site)?;
    }
    Ok(())
}

pub(super) fn read(db: &Connection, token: &str, path: &str, now: i64) -> Result<Vec<u8>> {
    if !public_path(path) {
        return Err(changed());
    }
    let (ws, site, id, content): (String, String, String, String) = db
        .query_row(
            "SELECT workspace_id,site_id,version_id,content FROM sites_publications WHERE token_hash=?",
            [web::hash(token)],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
        )
        .optional()?
        .ok_or_else(changed)?;
    let v = checked(db, &ws, &site, &id, now)?;
    if v.content != content {
        return Err(changed());
    }
    let f = v.files.iter().find(|f| f.path == path).ok_or_else(changed)?;
    bytes(db, &ws, f)
}

pub(super) fn register(s: &mut Setup) {
    capacity::register(s);
    let o = &mut s.ops;
    o.add(Op::read("sites.publication", "Website link status"), |c: Ctx, i: SiteId| async move {
        let free = capacity::free(&c);
        c.read(|db| {
            let mut s = status(db, c.workspace()?, &i.site_id, c.k.now())?;
            if matches!(c.actor, Actor::Owner) {
                s.hosting = Some(capacity::measure(db, free)?);
            }
            Ok(s)
        })
    });
    o.add(
        Op::read("sites.publish_preview", "Review a website for publication")
            .describe("Check a version made with links_only and return the exact input for sites.publish. Nothing goes online yet."),
        |c: Ctx, i: SiteCandidate| async move {
            let r = c.read(|db| review(db, c.workspace()?, &i.site_id, &i.version_id, c.k.now()))?;
            if r.replaces.is_none() {
                c.read(capacity::available)?;
                capacity::room(capacity::free(&c), 0)?;
            }
            Ok(r)
        },
    );
    o.add(
        Op::new(Effect::Publish, "sites.publish", "Publish a website")
            .describe("Publish a checked version on this Chausar. Use the exact input from sites.publish_preview. If there was a link it stops working. Only the owner can copy the new link.")
            .owners_yes("People can see the website without signing in.")
            .facts(|v| Facts {
                object_id: v["site_id"].as_str().map(str::to_owned),
                content: v["content"].as_str().map(str::to_owned),
                ..Default::default()
            })
            .shows_or(shown),
        publish,
    );
    o.add(
        Op::read("sites.publication_link", "Copy a website link").ui_only(),
        |c: Ctx, i: SitePublicationId| async move { link(&c, i) },
    );
    o.add(
        Op::write("sites.unpublish", "Take a website offline").ui_only(),
        |c: Ctx, i: SitePublicationId| async move {
            owner(&c)?;
            let ws = c.workspace()?;
            c.write(|tx| {
                require_active(tx, ws, &i)?;
                close(tx, ws, &i.site_id)?;
                status(tx, ws, &i.site_id, tx.now)
            })
        },
    );
}

#[cfg(test)]
mod tests;
