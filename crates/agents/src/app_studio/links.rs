//! The host owner reviews a projection of an immutable app revision. Only its digest and
//! references travel to the grant table. The viewer reconstructs and verifies it on each open.
use super::{Revision, history, lease, projection, restore};
use chausar_files::{Store, blocking};
use chausar_kernel::{
    Code, Ctx, DAY, Dispatch, Effect, Empty, Error, Ms, NewEvent, Op, Result, Setup, base, hold,
};
use rusqlite::{Connection, OptionalExtension, params};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use uuid::Uuid;

#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct AppLinkSource {
    slug: String,
    app: Revision,
    metadata: Revision,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct PublishAppLink {
    source: AppLinkSource,
    content: String,
    /// Exact projected controls reviewed individually, in page order.
    #[serde(default)]
    approved_controls: Vec<String>,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct CloseAppLink {
    app_id: String,
    generation: String,
}

#[derive(Serialize, JsonSchema)]
struct AppLink {
    app_id: String,
    path: Option<String>,
    generation: String,
    version: u32,
    sha256: String,
    expires_at: Ms,
}

#[derive(Serialize, JsonSchema)]
struct AppLinkReview {
    page: Value,
    content: String,
    added_controls: Vec<String>,
    previous_version: Option<u32>,
    generation: Option<String>,
    // Present only when replacing an existing link, preserving its original deadline.
    expires_at: Option<Ms>,
}

#[derive(Serialize, JsonSchema)]
struct AppLinkResult {
    path: Option<String>,
    passcode: Option<String>,
    expires_at: Ms,
}

fn changed() -> Error {
    Error::conflict("The app or its link changed. Reload the project and review it again.")
}

fn owner(c: &Ctx) -> Result<&str> {
    if !c.is_host_owner() || c.is_local_script() || c.approval().is_some() || c.model_request().is_some() {
        return Err(Error::new(Code::Denied, "Only the owner on this computer can manage app links."));
    }
    c.workspace()
}

pub(super) fn active(db: &Connection, ws: &str) -> Result<bool> {
    Ok(base::workspace(db, ws)?.state == base::WorkspaceState::Active && !hold::is_held(db, ws)?)
}

// A confirmation opened before a host login change cannot close even an unchanged link.
fn confirmation(host: &(Value, Value), generation: &str) -> String {
    history::digest(json!([host, generation]).to_string().as_bytes())
}

async fn list(c: Ctx, _: Empty) -> Result<Vec<AppLink>> {
    let ws = owner(&c)?;
    c.read(|db| {
        let db = db.unchecked_transaction()?;
        let host = chausar_server::desktop_account_scope(&db, c.k.now())?;
        let mut q = db.prepare(
            "SELECT l.app_id,f.path,l.generation,l.version,l.sha256,l.expires_at
             FROM app_studio_links l LEFT JOIN files f ON f.id=l.app_id AND f.workspace_id=l.workspace_id
             WHERE l.workspace_id=? AND l.token_hash IS NOT NULL AND l.expires_at>? ORDER BY l.expires_at",
        )?;
        Ok(q.query_map(params![ws, c.k.now()], |r| {
            Ok(AppLink {
                app_id: r.get(0)?,
                path: r.get(1)?,
                generation: confirmation(&host, &r.get::<_, String>(2)?),
                version: r.get(3)?,
                sha256: r.get(4)?,
                expires_at: r.get(5)?,
            })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?)
    })
}

#[derive(Serialize, PartialEq)]
struct Stamp {
    generation: String,
    expires_at: Option<Ms>,
    version: u32,
    projection: String,
    host: (Value, Value),
}

fn stamp(db: &Connection, ws: &str, source: &AppLinkSource, now: Ms) -> Result<Stamp> {
    if !active(db, ws)? || restore::pending(db, ws, &source.slug)?.is_some() {
        return Err(changed());
    }
    for f in [&source.app, &source.metadata] {
        if !db.query_row(
            "SELECT EXISTS(SELECT 1 FROM files WHERE workspace_id=? AND id=? AND version=?
             AND state='live' AND draft=0 AND withheld IS NULL)",
            params![ws, f.id, f.version],
            |r| r.get::<_, bool>(0),
        )? {
            return Err(changed());
        }
    }
    let host = chausar_server::desktop_account_scope(db, now)?;
    Ok(db
        .query_row(
            "SELECT generation,CASE WHEN token_hash IS NOT NULL AND expires_at>? THEN expires_at END,version,projection
         FROM app_studio_links WHERE workspace_id=? AND app_id=?",
            params![now, ws, source.app.id],
            |r| Ok(Stamp { generation: r.get(0)?, expires_at: r.get(1)?, version: r.get(2)?, projection: r.get(3)?, host: host.clone() }),
        )
        .optional()?
        .unwrap_or(Stamp { generation: String::new(), expires_at: None, version: 0, projection: String::new(), host }))
}

// Compare the public controls to the immutable copy behind the link, not the previous
// editor save. Private state and internal control names never enter the review.
fn additions(
    project: &history::Project,
    store: &Store,
    prior: &Stamp,
    source: &AppLinkSource,
    page: &Value,
) -> Result<Vec<String>> {
    if prior.expires_at.is_none() {
        return Ok(Vec::new());
    }
    let previous = if prior.version == source.app.version {
        page.clone()
    } else {
        projection::project(&project.previous(store, prior.version)?)?
    };
    if history::digest(previous.to_string().as_bytes()) != prior.projection {
        return Err(changed());
    }
    let before = previous["blocks"].as_array().ok_or_else(changed)?;
    page["blocks"]
        .as_array()
        .ok_or_else(changed)?
        .iter()
        .filter(|control| {
            !matches!(control["type"].as_str(), Some("metric" | "note")) && !before.contains(control)
        })
        .map(|control| control["id"].as_str().map(str::to_owned).ok_or_else(changed))
        .collect()
}

struct Prepared {
    guard: history::Guard,
    prior: Stamp,
    sha256: String,
    projection: String,
    review: AppLinkReview,
}

fn prepare(c: &Ctx, source: &AppLinkSource) -> Result<Prepared> {
    let ws = owner(c)?;
    if !history::valid_slug(&source.slug) {
        return Err(changed());
    }
    let store = Store::new(c.k.clone());
    let project = history::Project::load(c, &store, source.slug.clone(), &source.app, &source.metadata)?;
    let prior = c.read(|db| stamp(db, ws, source, c.k.now()))?;
    let page = projection::project(&project.text)?;
    let added_controls = additions(&project, &store, &prior, source, &page)?;
    let projection = history::digest(page.to_string().as_bytes());
    let sha256 = history::digest(project.text.as_bytes());
    let content = history::digest(&serde_json::to_vec(&(
        "app-link-week-v2",
        &added_controls,
        ws,
        source,
        &sha256,
        &projection,
        &prior,
    ))?);
    let review = AppLinkReview {
        page,
        content,
        expires_at: prior.expires_at,
        added_controls,
        previous_version: prior.expires_at.map(|_| prior.version),
        generation: prior.expires_at.map(|_| confirmation(&prior.host, &prior.generation)),
    };
    Ok(Prepared { guard: project.guard(c), prior, sha256, projection, review })
}

async fn review(c: Ctx, input: AppLinkSource) -> Result<AppLinkReview> {
    let _lease = lease(&c.k, owner(&c)?, &input.slug)?;
    blocking(move || Ok(prepare(&c, &input)?.review)).await
}

pub(super) fn code_hash(token: &str, code: &str) -> String {
    history::digest(format!("app-link-v1:{token}:{}", code.trim().to_ascii_uppercase()).as_bytes())
}

async fn publish(c: Ctx, input: PublishAppLink) -> Result<AppLinkResult> {
    let ws = owner(&c)?;
    let _lease = lease(&c.k, ws, &input.source.slug)?;
    let ctx = c.clone();
    let source = input.source;
    let (next, source) = blocking(move || Ok((prepare(&ctx, &source)?, source))).await?;
    if next.review.content != input.content || next.review.added_controls != input.approved_controls {
        return Err(changed());
    }
    let generation = Uuid::new_v4().to_string();
    let token = format!("{}{}", Uuid::new_v4().simple(), Uuid::new_v4().simple());
    let passcode = Uuid::new_v4().to_string().to_ascii_uppercase();
    let expires_at = next.prior.expires_at.unwrap_or_else(|| c.k.now() + 7 * DAY);
    let key = format!("app_studio.publish:{}", input.content);
    let request = json!({"app":source.app.id,"version":source.app.version,"content":input.content,"approved_controls":input.approved_controls});
    let receipt = c.external("app_studio.publish",&key,"Share an interactive app",request,|| async {
        let result = c.write(|tx| {
            next.guard.check(tx)?;
            if stamp(tx,ws,&source,tx.now)? != next.prior || expires_at <= tx.now {
                return Err(changed());
            }
            let id = &source.app.id;
            if next.prior.expires_at.is_some() {
                // Preserve both credentials and expiry. No update can recreate a missing link.
                tx.execute("UPDATE app_studio_links SET generation=?,version=?,sha256=?,projection=?,metadata_id=?
                    WHERE workspace_id=? AND app_id=?",
                    params![generation,source.app.version,next.sha256,next.projection,source.metadata.id,ws,id])?;
            } else {
                tx.execute("INSERT OR REPLACE INTO app_studio_links
                    (workspace_id,app_id,metadata_id,generation,version,sha256,projection,token_hash,code_hash,expires_at)
                    VALUES(?,?,?,?,?,?,?,?,?,?)",
                    params![ws,id,source.metadata.id,generation,source.app.version,next.sha256,next.projection,
                        history::digest(token.as_bytes()),code_hash(&token,&passcode),expires_at])?;
            }
            tx.emit(NewEvent::new(ws,"app_studio","published",id,json!({"version":source.app.version})))?;
            Ok(())
        });
        match result {
            Ok(()) => Dispatch::Confirmed(json!({"generation":generation})),
            Err(e) => Dispatch::Rejected(e),
        }
    }).await?;
    if receipt.response.as_ref().and_then(|v| v["generation"].as_str()) != Some(generation.as_str()) {
        return Err(changed());
    }
    let new = next.prior.expires_at.is_none();
    Ok(AppLinkResult {
        path: new.then(|| format!("/app-view/{token}")),
        passcode: new.then_some(passcode),
        expires_at,
    })
}

async fn close(c: Ctx, input: CloseAppLink) -> Result<bool> {
    let ws = owner(&c)?;
    // Even an unreadable or missing project must remain revocable.
    c.write(|tx| {
        let generation: String = tx
            .query_row(
                "SELECT generation FROM app_studio_links WHERE workspace_id=? AND app_id=?",
                params![ws, input.app_id],
                |r| r.get(0),
            )
            .optional()?
            .ok_or_else(changed)?;
        if confirmation(&chausar_server::desktop_account_scope(tx, tx.now)?, &generation) != input.generation
        {
            return Err(changed());
        }
        if tx.execute(
            "UPDATE app_studio_links SET generation=?,token_hash=NULL,code_hash=NULL,expires_at=0
            WHERE workspace_id=? AND app_id=? AND generation=? AND token_hash IS NOT NULL",
            params![Uuid::new_v4().to_string(), ws, input.app_id, generation],
        )? != 1
        {
            return Err(changed());
        }
        tx.emit(NewEvent::new(ws, "app_studio", "unpublished", &input.app_id, json!({})))?;
        Ok(true)
    })
}

pub(super) fn register(s: &mut Setup) {
    s.ops.add(Op::read("app_studio.links", "See interactive app links").ui_only().owner_only(), list);
    s.ops.add(
        Op::read("app_studio.publish_preview", "Review an interactive app").ui_only().owner_only(),
        review,
    );
    s.ops.add(
        Op::new(Effect::Publish, "app_studio.publish", "Share an interactive app").ui_only().owner_only(),
        publish,
    );
    s.ops.add(
        Op::write("app_studio.unpublish", "Close an interactive app link").ui_only().owner_only(),
        close,
    );
}
