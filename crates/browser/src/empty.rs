//! "Make it empty again" (docs/design/money-in-the-browser.md, rule 1). Once the owner clicked or typed in a
//! browser it counts as signed in at every site. Making it empty deletes what it keeps (cookies, storage,
//! cache and service workers) and makes it a browser for looking again. What the owner said a site is
//! for stays.

use crate::hub::{self, Hub};
use crate::model::TabEvent;
use chausar_kernel::shown::Shown;
use chausar_kernel::{Ctx, Effect, Error, NewEvent, Op, Result, Setup};
use rusqlite::{OptionalExtension, params};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct EmptyIn {
    /// The profile.
    pub id: String,
}

/// What a browser holds that "Make it empty again" deletes.
#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
pub struct Holds {
    /// Hosts it keeps cookies for: where somebody may be signed in.
    pub sites: Vec<String>,
    /// Whether sites left service workers in it, which can send while no page is open.
    pub workers: bool,
    /// How much it keeps on disk: storage, cache and the rest, in bytes.
    pub bytes: u64,
    /// Tabs open in it now. They are closed.
    pub tabs: u32,
}

fn size(p: &std::path::Path) -> u64 {
    match std::fs::symlink_metadata(p) {
        Ok(m) if m.is_dir() => {
            std::fs::read_dir(p).into_iter().flatten().flatten().map(|e| size(&e.path())).sum()
        }
        Ok(m) => m.len(),
        Err(_) => 0,
    }
}

/// The hosts in Chrome's cookie file, read without changing it. Only names of places, never a value.
fn cookie_file_hosts(file: &std::path::Path) -> Vec<String> {
    let read = || -> rusqlite::Result<Vec<String>> {
        let uri = format!("file:{}?immutable=1", file.display());
        let flags = rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY | rusqlite::OpenFlags::SQLITE_OPEN_URI;
        let db = rusqlite::Connection::open_with_flags(uri, flags)?;
        let mut q = db.prepare("SELECT DISTINCT host_key FROM cookies")?;
        let rows = q.query_map([], |r| r.get::<_, String>(0))?;
        rows.collect()
    };
    if file.exists() { read().unwrap_or_default() } else { vec![] }
}

/// What a profile's browser holds now.
pub async fn holds(c: &Ctx, id: &str) -> Result<Holds> {
    let ws = c.workspace()?.to_string();
    let found: Option<String> = c.read(|db| {
        Ok(db
            .query_row(
                "SELECT kind FROM browser_profiles WHERE id=? AND workspace_id=? AND kind!='system'",
                params![id, ws],
                |r| r.get(0),
            )
            .optional()?)
    })?;
    if found.is_none() {
        return Err(Error::not_found("browser profile", id));
    }
    let dir = hub::profile_dir(&c.k, id)?;
    let mut sites = match Hub::of(&c.k)?.cookie_hosts(id).await {
        Some(s) => s,
        None => cookie_file_hosts(&dir.join("Default").join("Cookies")),
    };
    for s in &mut sites {
        *s = s.trim_start_matches('.').to_string();
    }
    sites.sort();
    sites.dedup();
    let workers = dir.join("Default").join("Service Worker").exists();
    let tabs: u32 = c.read(|db| {
        Ok(db.query_row(
            "SELECT count(*) FROM browser_tabs WHERE profile_id=? AND state!='closed'",
            [id],
            |r| r.get(0),
        )?)
    })?;
    Ok(Holds { sites, workers, bytes: size(&dir), tabs })
}

/// What the owner reads before saying yes.
fn shown(h: &Holds) -> Vec<Shown> {
    let mut out = vec![Shown::new(
        "Sign-ins",
        if h.sites.is_empty() {
            "No site keeps anything in it.".to_string()
        } else {
            format!("Everything these sites keep is deleted: {}", h.sites.join(", "))
        },
    )];
    out.push(Shown::new("Saved sign-ins", "Saved sign-ins for this profile are also deleted."));
    let mb = h.bytes.div_ceil(1_000_000);
    out.push(Shown::new(
        "Also deleted",
        if h.workers {
            format!("Saved pages, storage, cache and what sites run in the background: {mb} MB")
        } else {
            format!("Saved pages, storage and cache: {mb} MB")
        },
    ));
    if h.tabs > 0 {
        out.push(Shown::new("Tabs", format!("{} open tabs are closed", h.tabs)));
    }
    out.push(Shown::new(
        "Afterwards",
        "Nobody is signed in to anything in it, and agents may send there without asking about paying, until you click or type in it again.",
    ));
    out
}

pub fn register(s: &mut Setup) {
    let o = &mut s.ops;
    o.add(
        Op::read("browser.profile_holds", "What a browser profile keeps").ui_only().describe(
            "Which sites keep cookies in a profile's browser, and how much it keeps: what \"Make it empty again\" deletes.",
        ),
        |c: Ctx, i: EmptyIn| async move { holds(&c, &i.id).await },
    );
    o.add(
        Op::new(Effect::Admin, "browser.profile_empty", "Make a browser profile empty again")
            .ui_only()
            .describe("Delete this browser profile's cookies, saved sign-ins, storage, cache and service workers. It is then a browser for looking until you click or type in it again. What you said sites are for stays.")
            .shows_in(|c: Ctx, v: Value| async move {
                let id = v["id"].as_str().unwrap_or("").to_string();
                match holds(&c, &id).await {
                    Ok(h) => shown(&h),
                    Err(e) => vec![Shown::new("Sign-ins", format!("What it keeps could not be read: {}", e.message))],
                }
            }),
        |c: Ctx, i: EmptyIn| async move {
            crate::saved_signins::require_profile_reset_owner(&c)?;
            let before = holds(&c, &i.id).await?;
            let ws = c.workspace()?.to_string();
            let dir = hub::profile_dir(&c.k, &i.id)?;
            let h = Hub::of(&c.k)?;
            let open: Vec<String> = c.read(|db| {
                let mut q = db.prepare("SELECT id FROM browser_tabs WHERE profile_id=? AND state!='closed'")?;
                Ok(q.query_map([&i.id], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?)
            })?;
            // Chrome must be gone before its folder is, or it writes the cookies back.
            h.stop_profile(&i.id).await;
            for tab in &open {
                h.close_tab(tab).await;
            }
            if dir.exists() {
                std::fs::remove_dir_all(&dir)?;
            }
            crate::saved_signins::reset_profile(&c, &ws, &i.id, |tx| {
                for tab in &open {
                    tx.advance::<crate::model::HandoffMachine>(tab, TabEvent::Close, None)?;
                }
                tx.execute(
                    "UPDATE browser_sites SET account_at=NULL, typed_at=NULL, updated_at=? WHERE profile_id=?",
                    params![tx.now, i.id],
                )?;
                tx.execute("DELETE FROM browser_sites WHERE profile_id=? AND use IS NULL", [&i.id])?;
                tx.execute("DELETE FROM browser_held WHERE profile_id=?", [&i.id])?;
                tx.emit(NewEvent::new(&ws, "browser_profiles", "emptied", &i.id, json!({"sites": before.sites.len()})))?;
                Ok(())
            })?;
            Ok(before)
        },
    );
}
