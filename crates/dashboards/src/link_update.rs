//! Replace one reviewed snapshot in place. The reader never runs a dashboard query.
use crate::{Id, Stamp, hash, preview, reader_state, reviewers, sharing, store};
use chausar_kernel::{
    Code, Ctx, Dispatch, Effect, Error, Ms, NewEvent, Op, Result, base, hold, op::Registry,
};
use rusqlite::{Connection, params};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::json;

const MULTIPLE_LINKS: &str = "multiple_links";

#[derive(Serialize, JsonSchema)]
struct LinkUpdatePreview {
    version: u32,
    created_at: Ms,
    expires_at: Option<Ms>,
    html: String,
    content: String,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct UpdateDashboardLink {
    id: String,
    /// The exact link, previous copy and replacement from dashboards.update_link_preview.
    content: String,
}

#[derive(PartialEq)]
struct Link {
    token_hash: String,
    revision: String,
    created_at: Ms,
    expires_at: Option<Ms>,
}

fn changed() -> Error {
    Error::conflict("What would be shared changed since you looked at it.")
        .recovery("Look at it again, then share what you see.")
}

fn link(db: &Connection, ws: &str, id: &str, now: Ms) -> Result<Link> {
    if base::workspace(db, ws)?.state != base::WorkspaceState::Active || hold::is_held(db, ws)? {
        return Err(Error::not_found("Shared page", ""));
    }
    // Older clients could create several open public links. Never silently pick one or
    // replace all their copies. The publication sequence also catches identical writes.
    let mut q = db.prepare(
        "SELECT token_hash,created_at,expires_at,code_hash,html,reader_pages,
            (SELECT max(seq) FROM events WHERE workspace_id=?1 AND entity_id=?2
               AND topic='dashboards' AND kind='published')
         FROM dashboard_shares WHERE workspace_id=?1 AND dashboard_id=?2
         AND revoked_at IS NULL AND (expires_at IS NULL OR expires_at>?3) LIMIT 2",
    )?;
    let mut rows = q.query(params![ws, id, now])?;
    let row = rows.next()?.ok_or_else(|| Error::not_found("Shared page", ""))?;
    let token_hash: String = row.get(0)?;
    let created_at: Ms = row.get(1)?;
    let expires_at: Option<Ms> = row.get(2)?;
    let code: Option<String> = row.get(3)?;
    if code.is_some() != expires_at.is_some() {
        return Err(changed());
    }
    let revision = hash(&serde_json::to_string(&(
        ws,
        id,
        &token_hash,
        created_at,
        expires_at,
        code,
        hash(&row.get::<_, String>(4)?),
        hash(&row.get::<_, String>(5)?),
        row.get::<_, Option<i64>>(6)?,
    ))?);
    if rows.next()?.is_some() {
        return Err(Error::conflict("Page access changed. Open the sharing settings again.")
            .data(json!({"reason":MULTIPLE_LINKS})));
    }
    Ok(Link { token_hash, revision, created_at, expires_at })
}

struct Replacement {
    link: Link,
    version: u32,
    html: String,
    pages: String,
    content: String,
}

impl Replacement {
    fn check(&self, db: &Connection, ws: &str, id: &str, now: Ms) -> Result<()> {
        let current = store::get(db, now, ws, id)?;
        reviewers::publishable(&current)?;
        if current.version != self.version || link(db, ws, id, now)? != self.link {
            return Err(changed());
        }
        Ok(())
    }
}

async fn prepare(c: &Ctx, id: &str) -> Result<Replacement> {
    if !c.is_host_owner() {
        return Err(Error::new(Code::Denied, "Only the owner on this computer can change page access."));
    }
    let ws = c.workspace()?;
    let (d, link) = c.read(|db| {
        let d = reviewers::read(c, db, id)?;
        reviewers::publishable(&d)?;
        Ok((d, link(db, ws, id, c.k.now())?))
    })?;
    let (html, mark, _) = preview(c, &d, None, Stamp::Update).await?;
    let pages = reader_state::targets(&d.pages)?;
    let content = hash(&format!("update:{}:{}:{mark}:{pages}", link.revision, d.version));
    let next = Replacement { link, version: d.version, html, pages, content };
    c.read(|db| next.check(db, ws, id, c.k.now()))?;
    Ok(next)
}

async fn review(c: Ctx, i: Id) -> Result<LinkUpdatePreview> {
    let next = prepare(&c, &i.id).await?;
    Ok(LinkUpdatePreview {
        version: next.version,
        created_at: next.link.created_at,
        expires_at: next.link.expires_at,
        html: sharing::with_reader(next.html, &next.pages, None),
        content: next.content,
    })
}

async fn update(c: Ctx, i: UpdateDashboardLink) -> Result<u32> {
    let next = prepare(&c, &i.id).await?;
    if next.content != i.content {
        return Err(changed());
    }
    let ws = c.workspace()?;
    let key = format!("dashboards.update_link:{}", next.content);
    let request = json!({"dashboard":i.id, "version":next.version, "content":next.content});
    c.external("dashboards.update_link", &key, "Update the published snapshot", request, || async {
        let result = c.write(|tx| {
            next.check(tx, ws, &i.id, tx.now)?;
            // The check and replacement share the write lock. Never recreate a missing grant.
            let count = tx.execute(
                "UPDATE dashboard_shares SET html=?, reader_pages=?
                 WHERE token_hash=? AND workspace_id=? AND dashboard_id=? AND revoked_at IS NULL
                 AND (expires_at IS NULL OR expires_at>?)",
                params![next.html, next.pages, next.link.token_hash, ws, i.id, tx.now],
            )?;
            if count != 1 {
                return Err(changed());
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

pub(super) fn register(o: &mut Registry) {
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
