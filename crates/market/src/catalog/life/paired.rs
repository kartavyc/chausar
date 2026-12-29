//! A request can end between another module's commit and our receipt. Each new part
//! carries its own reservation ID in its origin, so even that gap is recoverable.
//! The workspace lease excludes a live installer. Recovery never resumes an install,
//! replays a secret, starts a server or removes a reused installation.
use super::{BTreeMap, Made, Package, PackageEvent, PackageKind, PackageMachine, kinds, lease, package};
use crate::catalog::content;
use chausar_kernel::{Ctx, DONE, Done, Effect, Empty, Error, NewEvent, Op, Result, Setup};
use rusqlite::{Connection, params};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::json;

fn changed() -> Error {
    Error::conflict("The unfinished installation changed.")
        .recovery("Check the app in Connections and its skills in Marketplace before trying again.")
}

pub(super) async fn make(
    c: &Ctx,
    p: &Package,
    rid: &str,
    main: &str,
    values: &BTreeMap<String, String>,
) -> Result<Vec<Made>> {
    let origin = format!("{}:{rid}", kinds::origin(p));
    let (item, version) = match p.manifest.kind {
        PackageKind::Skill => {
            // As for shared templates, use the restricted package origin. A new
            // proposal is invisible to agents, even those using workspace defaults.
            let skill = c
                .call(
                    "skills.save",
                    json!({
                        "skill_md":content::skill(p)?, "files":content::skill_files(p),
                        "origin":format!("playbook:{origin}"), "create_only":true
                    }),
                )
                .await?;
            if skill["state"] != "draft" || skill["proposed"]["version"] != 1 {
                return Err(changed());
            }
            (skill, Some(1))
        }
        PackageKind::Mcp => {
            let server = content::server(p)?;
            let transport = kinds::fill(&server, values)?;
            let added = c
                .call("mcp.add", json!({"name":server.name, "transport":transport, "origin":origin}))
                .await?;
            if added["selection"]["tools"] != json!([]) {
                return Err(changed());
            }
            (added, None)
        }
        _ => return Err(changed()),
    };
    let id = item["id"].as_str().ok_or_else(changed)?.to_string();
    let made = vec![Made { kind: p.manifest.kind.as_str().into(), id, version }];
    let ws = c.workspace()?;
    c.write(|tx| {
        if tx.execute(
            "UPDATE market_packages SET items=? WHERE workspace_id=? AND id=? AND app_install=? AND state='installing'",
            params![serde_json::to_string(&made)?, ws, rid, main],
        )? != 1 {
            return Err(changed());
        }
        tx.emit(NewEvent::new(ws, "market", "app_progress", main, json!({"part":rid})))?;
        Ok(())
    })?;
    Ok(made)
}

#[derive(Serialize, JsonSchema)]
struct MarketAppProgress {
    installation: String,
    title: String,
    total: usize,
    saved: Vec<String>,
    revision: String,
    busy: bool,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct MarketUndoApp {
    installation: String,
    revision: String,
}

struct Part {
    reservation: String,
    title: String,
    kind: String,
    origin: String,
    id: Option<String>,
}

fn parts(db: &Connection, ws: &str, main: &str) -> Result<Vec<Part>> {
    let mut q = db.prepare(
        "SELECT id, title, kind, package_id FROM market_packages
         WHERE workspace_id=? AND app_install=? AND state='installing' ORDER BY (id=app_install) DESC, rowid DESC",
    )?;
    let mut out = vec![];
    let rows = q.query_map(params![ws, main], |r| {
        Ok((r.get::<_, String>(0)?, r.get(1)?, r.get::<_, String>(2)?, r.get::<_, String>(3)?))
    })?;
    for row in rows {
        let (reservation, title, kind, package) = row?;
        let (origin, sql) = match kind.as_str() {
            "mcp" if reservation == main && out.is_empty() => (
                format!("market:mcp/{package}:{reservation}"),
                "SELECT id FROM mcp_servers WHERE workspace_id=? AND origin=? AND state<>'removed'",
            ),
            "skill" if reservation != main => (
                format!("playbook:market:skill/{package}:{reservation}"),
                "SELECT id FROM skills WHERE workspace_id=? AND origin=?",
            ),
            _ => return Err(changed()),
        };
        let mut query = db.prepare_cached(sql)?;
        let ids = query
            .query_map(params![ws, origin], |r| r.get::<_, String>(0))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        if ids.len() > 1 {
            return Err(changed());
        }
        out.push(Part { reservation, title, kind, origin, id: ids.into_iter().next() });
    }
    if out.first().is_none_or(|p| p.reservation != main) {
        return Err(changed());
    }
    Ok(out)
}

fn progress(ws: &str, parts: &[Part], busy: bool) -> MarketAppProgress {
    let main = &parts[0];
    let mut saved = vec![];
    let mut entries = vec![];
    for p in parts {
        if p.id.is_some() {
            saved.push(p.title.clone());
        }
        entries.push(json!([p.reservation, p.title, p.origin, p.id]));
    }
    MarketAppProgress {
        installation: main.reservation.clone(),
        title: main.title.clone(),
        total: parts.len(),
        saved,
        revision: package::sha256(&json!([ws, entries]).to_string()),
        busy,
    }
}

async fn undo(c: &Ctx, main: &str, revision: Option<&str>) -> Result<()> {
    let ws = c.workspace()?;
    let group = c.read(|db| parts(db, ws, main))?;
    if revision.is_some_and(|r| r != progress(ws, &group, false).revision) {
        return Err(changed());
    }
    for part in &group {
        let Some(id) = part.id.clone() else { continue };
        let workspace = ws.to_string();
        let origin = part.origin.clone();
        let server = part.kind == "mcp";
        // Never delete a skill which has since been accepted or revised, or an
        // account which has been started, signed in or given additional accounts.
        let guard = c.clone().with_write_check(move |db| {
            let sql = if server {
                "SELECT EXISTS(SELECT 1 FROM mcp_servers s WHERE s.workspace_id=?1 AND s.id=?2 AND s.origin=?3
                   AND state='added' AND tools='[]' AND oauth IS NULL AND client_id IS NULL
                   AND NOT EXISTS (SELECT 1 FROM mcp_servers WHERE workspace_id=?1 AND origin='account:'||?2 AND state<>'removed'))"
            } else {
                "SELECT EXISTS(SELECT 1 FROM skills s JOIN skill_versions v ON s.id=v.skill_id
                   WHERE s.workspace_id=?1 AND s.id=?2 AND s.origin=?3 AND s.state='draft'
                   AND v.version=1 AND v.state='proposed')"
            };
            if !db.query_row(sql, params![workspace,id,origin], |r| r.get::<_,bool>(0))? {
                return Err(changed());
            }
            Ok(())
        });
        let id = part.id.as_deref().expect("present");
        if server {
            let servers = c.call("mcp.list", json!({})).await?;
            let review = servers
                .as_array()
                .into_iter()
                .flatten()
                .find(|s| s["id"] == id && s["origin"] == part.origin)
                .and_then(|s| s["removal_review"].as_str())
                .ok_or_else(changed)?;
            guard.call("mcp.remove", json!({"id":id,"review":review})).await?;
        } else {
            guard.call("skills.remove", json!({"id":id})).await?;
        }
    }
    c.write(|tx| {
        if parts(tx, ws, main)?.iter().any(|p| p.id.is_some()) {
            return Err(changed());
        }
        for p in &group {
            tx.advance::<PackageMachine>(&p.reservation, PackageEvent::Fail, None)?;
        }
        tx.emit(NewEvent::new(ws, "market", "app_undone", main, json!({})))?;
        Ok(())
    })
}

pub(super) async fn abort(c: &Ctx, main: &str, error: Error) -> Error {
    if undo(c, main, None).await.is_ok() {
        error.recovery("The new app and its new skills were undone. Review the package before trying again.")
    } else {
        Error::conflict("Part of the app installation still needs attention.")
            .recovery("Open Installed in Marketplace to review and undo the unfinished installation.")
    }
}

pub(in crate::catalog) fn register(s: &mut Setup) {
    s.ops.add(
        Op::read("market.app_installs", "Check unfinished app installations").ui_only().owner_only(),
        |c: Ctx, _: Empty| async move {
            let ws = c.workspace()?;
            c.read(|db| {
                let snapshot = db.unchecked_transaction()?;
                let mut q = snapshot.prepare(
                    "SELECT id FROM market_packages WHERE workspace_id=?
                     AND id=app_install AND state='installing' ORDER BY rowid",
                )?;
                let ids =
                    q.query_map([ws], |r| r.get::<_, String>(0))?.collect::<rusqlite::Result<Vec<_>>>()?;
                if ids.is_empty() {
                    return Ok(vec![]);
                }
                let lock = lease::packages(&c);
                ids.into_iter()
                    .map(|id| Ok(progress(ws, &parts(&snapshot, ws, &id)?, lock.is_err())))
                    .collect::<Result<Vec<_>>>()
            })
        },
    );
    s.ops.add(
        Op::new(Effect::Delete, "market.undo_app_install", "Undo an unfinished app installation")
            .ui_only()
            .owner_only(),
        |c: Ctx, i: MarketUndoApp| async move {
            let _lease = lease::packages(&c)?;
            undo(&c, &i.installation, Some(&i.revision)).await?;
            Ok::<Done, Error>(DONE)
        },
    );
}
