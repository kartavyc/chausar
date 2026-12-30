//! Replace one reviewed snapshot in place. Readers never run a dashboard query.
mod grant;
use crate::{
    Stamp,
    doc::Doc,
    hash, preview, reader_state, render, reviewers, sharing,
    store::{self, Dashboard},
};
use chausar_kernel::{Code, Ctx, Dispatch, Effect, Error, Ms, NewEvent, Op, Result, Tx, op::Registry};
use grant::{Link, LinkMode, link};
use rusqlite::{Connection, params};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct ReviewDashboardLink {
    id: String,
    #[serde(default)]
    rollback: bool,
}

#[derive(Serialize, JsonSchema)]
struct LinkUpdatePreview {
    version: u32,
    current: u32,
    created_at: Ms,
    expires_at: Option<Ms>,
    html: String,
    content: String,
    /// Separate consent, only for a protected link and the current version.
    #[serde(skip_serializing_if = "Option::is_none")]
    follow_content: Option<String>,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct UpdateDashboardLink {
    id: String,
    /// Use follow_content for following, content for a fixed replacement.
    content: String,
    #[serde(default)]
    follow: bool,
    #[serde(default)]
    rollback: bool,
}

fn changed() -> Error {
    Error::conflict("What would be shared changed since you looked at it.")
        .recovery("Look at it again, then share what you see.")
}

fn owner(c: &Ctx) -> Result<()> {
    if !c.is_host_owner() || c.is_local_script() || c.approval().is_some() || c.model_request().is_some() {
        return Err(Error::new(Code::Denied, "Only the owner on this computer can change page access."));
    }
    Ok(())
}

/// Only order within a page, page order and layout may vary. Bind all source
/// definitions (even private tables) AND the independently rendered output.
/// A query with identical parameters can still return new people or figures.
pub(super) fn scope(
    d: &Dashboard,
    data: &Map<String, Value>,
    name: &str,
    language: render::ReportLanguage,
) -> Result<String> {
    let mut doc = Doc { title: d.title.clone(), pages: d.pages.clone() };
    doc.pages.sort_by(|a, b| a.id.cmp(&b.id));
    for page in &mut doc.pages {
        page.widgets.sort_by(|a, b| a.id.cmp(&b.id));
        for w in &mut page.widgets {
            w.layout = Default::default();
        }
    }
    let definitions = hash(&serde_json::to_string(&doc)?);
    for page in &mut doc.pages {
        page.widgets.retain(|w| w.kind != "records");
    }
    Ok(hash(&format!("{definitions}:{}", render::report_in(language, &doc, data, name, ""))))
}

struct Replacement {
    link: Link,
    current: u32,
    version: u32,
    html: String,
    pages: String,
    content: String,
    snapshot: String,
    scope: String,
    follow_content: Option<String>,
}

impl Replacement {
    fn check(&self, db: &Connection, ws: &str, id: &str, now: Ms) -> Result<Dashboard> {
        let current = store::get(db, now, ws, id)?;
        if current.version != self.current || link(db, ws, &current, now)? != self.link {
            return Err(changed());
        }
        Ok(current)
    }
}

async fn prepare(c: &Ctx, id: &str, rollback: bool) -> Result<Replacement> {
    owner(c)?;
    let ws = c.workspace()?;
    let (d, current, link) = c.read(|db| {
        let db = db.unchecked_transaction()?;
        let mut d = reviewers::read(c, &db, id)?;
        let link = link(&db, ws, &d, c.k.now())?;
        let current = d.version;
        if rollback {
            d.version = link.previous_version.ok_or_else(changed)?;
            let doc = store::version_doc(&db, ws, id, d.version)?;
            d.title = doc.title;
            d.pages = doc.pages;
            crate::doc::page_ids(&mut d.pages);
        }
        Ok((d, current, link))
    })?;
    let rendered = preview(c, &d, None, link.language, Stamp::Update).await?;
    let pages = reader_state::targets(&d.pages)?;
    let snapshot = hash(&format!("{}:{pages}", rendered.snapshot));
    if rollback && link.previous_mark.as_ref() != Some(&snapshot) {
        return Err(Error::conflict("The earlier copy cannot be reproduced with the same data.")
            .recovery("Review the current version or keep the shared copy."));
    }
    let scope = rendered.scope.ok_or_else(changed)?;
    let content = hash(&serde_json::to_string(&(
        "update",
        &link.revision,
        current,
        d.version,
        rollback,
        &snapshot,
        &scope,
        rendered.content,
    ))?);
    let follow_content =
        (!rollback && link.expires_at.is_some()).then(|| hash(&format!("follow-layout-v1:{content}")));
    let next = Replacement {
        link,
        current,
        version: d.version,
        html: rendered.html,
        pages,
        content,
        snapshot,
        scope,
        follow_content,
    };
    c.read(|db| next.check(db, ws, id, c.k.now()))?;
    Ok(next)
}

async fn review(c: Ctx, i: ReviewDashboardLink) -> Result<LinkUpdatePreview> {
    let next = prepare(&c, &i.id, i.rollback).await?;
    Ok(LinkUpdatePreview {
        version: next.version,
        current: next.current,
        created_at: next.link.created_at,
        expires_at: next.link.expires_at,
        html: sharing::with_reader(next.html, &next.pages, None),
        content: next.content,
        follow_content: next.follow_content,
    })
}

async fn update(c: Ctx, i: UpdateDashboardLink) -> Result<u32> {
    let next = prepare(&c, &i.id, i.rollback).await?;
    let consent = if i.follow { next.follow_content.as_ref() } else { Some(&next.content) };
    if consent != Some(&i.content) {
        return Err(changed());
    }
    let ws = c.workspace()?;
    let key = format!("dashboards.update_link:{}", i.content);
    let request = json!({"dashboard":i.id, "version":next.version, "content":i.content,"follow":i.follow,"rollback":i.rollback});
    c.external("dashboards.update_link", &key, "Update the published snapshot", request, || async {
        let result = c.write(|tx| {
            let d = next.check(tx, ws, &i.id, tx.now)?;
            // Preserve the last distinct copy by reference, not another set of private rows.
            let count = tx.execute(
                "UPDATE dashboard_shares SET html=?1, reader_pages=?2,
                 previous_version=CASE WHEN snapshot_mark IS NOT NULL AND snapshot_mark!=?3 THEN published_version ELSE previous_version END,
                 previous_mark=CASE WHEN snapshot_mark IS NOT NULL AND snapshot_mark!=?3 THEN snapshot_mark ELSE previous_mark END,
                 snapshot_mark=?3, published_version=?4,published_at=?5,
                 follow_scope=?6,follow_guard=NULL,follow_receipt=?7
                 WHERE token_hash=?8 AND workspace_id=?9 AND dashboard_id=?10 AND revoked_at IS NULL
                 AND (expires_at IS NULL OR expires_at>?5)",
                params![next.html, next.pages, next.snapshot, next.version,tx.now,
                    i.follow.then_some(&next.scope),i.follow.then_some(&key),next.link.token_hash, ws, i.id],
            )?;
            if count != 1 {
                return Err(changed());
            }
            if i.follow {
                let written = link(tx, ws, &d, tx.now)?;
                tx.execute("UPDATE dashboard_shares SET follow_guard=? WHERE token_hash=?",
                    params![written.guard,written.token_hash])?;
            }
            tx.emit(NewEvent::new(ws, "dashboards", "published", &i.id, json!({"version":next.version})))?;
            Ok(())
        });
        match result {
            Ok(()) => Dispatch::Confirmed(json!({"version":next.version})),
            Err(e) => Dispatch::Rejected(e),
        }
    })
    .await?;
    Ok(next.version)
}

/// Capture authority under the private save lock. Other writers, restores,
/// unversioned saves and any missed version break the chain until a fresh review.
pub(super) fn prior(c: &Ctx, tx: &Tx, ws: &str, d: &Dashboard, base: Option<u32>) -> Option<Link> {
    if d.protected_until.is_none() || owner(c).is_err() {
        return None;
    }
    let base = base?;
    let l = link(tx, ws, d, tx.now).ok()?;
    (l.mode(base) == LinkMode::Following).then_some(l)
}

pub(super) async fn follow(c: &Ctx, d: &Dashboard, prior: Link) {
    // Check the saved version first. The registered Publish operation rechecks
    // the same candidate, link and data after policy and again under the lock.
    let Ok(next) = prepare(c, &d.id, false).await else { return };
    if next.version != d.version || next.link != prior || prior.scope.as_ref() != Some(&next.scope) {
        return;
    }
    if let Some(content) = next.follow_content {
        let _ =
            Box::pin(c.call("dashboards.update_link", json!({"id":d.id,"content":content,"follow":true})))
                .await;
    }
}

pub(super) fn register(o: &mut Registry) {
    o.add(Op::read("dashboards.link_status", "Check the shared copy").ui_only().owner_only(), grant::status);
    o.add(Op::write("dashboards.pin_link", "Keep the shared copy fixed").ui_only().owner_only(), grant::pin);
    o.add(
        Op::read("dashboards.update_link_preview", "Preview changes to the published snapshot")
            .ui_only()
            .owner_only(),
        review,
    );
    o.add(
        Op::new(Effect::Publish, "dashboards.update_link", "Update the published snapshot")
            .ui_only()
            .owner_only(),
        update,
    );
}
