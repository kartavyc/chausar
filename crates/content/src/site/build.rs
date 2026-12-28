//! A build: pictures made ready for phones, pages written from the record and its approved texts,
//! everything measured and checked, and the result kept as a new version.

use super::capacity;
use super::checks::{self, Finding, Level};
use super::measure;
use super::model::SiteBody;
use super::render::{self, Files, Inputs, Pic, Texts};
use super::store::{self, FileEntry, SiteEvent, SiteMachine, SiteStage, Version};
use crate::assets;
use crate::image::encode;
use crate::rights::{self, Use};
use chausar_kernel::rusqlite::params;
use chausar_kernel::{Ctx, NewEvent, Result, new_id};
use image::imageops::FilterType;
use serde_json::json;
use std::collections::BTreeMap;

/// Widths made for each photo. A phone picks 480 or 960, a large screen 1600.
const WIDTHS: [u32; 3] = [480, 960, 1600];
const QUALITY: u8 = 74;

#[derive(Clone, Copy, PartialEq)]
enum Use_ {
    Photo,
    Logo,
    Qr,
}

/// Every library picture the record uses, and what for.
fn wanted(b: &SiteBody) -> Vec<(String, Use_)> {
    let mut out: Vec<(String, Use_)> = vec![];
    let mut add = |id: &str, u: Use_| {
        if !id.is_empty() && !out.iter().any(|(x, _)| x == id) {
            out.push((id.to_string(), u));
        }
    };
    if let Some(l) = &b.business.logo {
        add(l, Use_::Logo);
    }
    let (shown, _) = b.shown();
    for l in shown {
        for p in &l.photos {
            add(&p.asset_id, Use_::Photo);
        }
        if let Some(f) = &l.floor_plan {
            add(f, Use_::Photo);
        }
        for r in &l.tour {
            add(&r.photo, Use_::Photo);
        }
        if let Some(q) = l.registration.as_ref().and_then(|r| r.qr.as_ref()) {
            add(q, Use_::Qr);
        }
    }
    out
}

/// Pictures for the web, reusing what an earlier version already made from the same bytes.
fn pictures(
    c: &Ctx,
    b: &SiteBody,
    earlier: &[FileEntry],
) -> Result<(BTreeMap<String, Pic>, Files, Vec<Finding>)> {
    let ws = c.workspace()?.to_string();
    let mut pics = BTreeMap::new();
    let mut made = Files::new();
    let mut problems = vec![];
    let want = wanted(b);
    if want.is_empty() {
        return Ok((pics, made, problems));
    }
    if !c.read(|db| Ok(store::has_library(db)))? {
        problems.push(Finding {
            level: Level::Blocking,
            code: "no_library".into(),
            page: None,
            problem: "The pictures cannot be read here: this Chausar has no content library.".into(),
            fix: Some("Build the site in a Chausar with the content library.".into()),
        });
        return Ok((pics, made, problems));
    }
    let now = c.k.now();
    let reuse: BTreeMap<&str, &FileEntry> = earlier.iter().map(|f| (f.path.as_str(), f)).collect();
    for (id, use_) in want {
        let a = match c.read(|db| assets::get(db, &ws, &id)) {
            Ok(a) => a,
            Err(_) => {
                problems.push(Finding {
                    level: Level::Blocking,
                    code: "picture_missing".into(),
                    page: None,
                    problem: format!("The picture {id} is not in the library."),
                    fix: Some("Import it again, or take it out of the listing.".into()),
                });
                continue;
            }
        };
        for p in
            rights::check(&a.id, &a.rights, &a.provenance, Use::Web, now).into_iter().filter(|p| p.blocking)
        {
            problems.push(Finding {
                level: Level::Blocking,
                code: "picture_rights".into(),
                page: None,
                problem: format!("{}: {}", a.name, p.message),
                fix: Some(
                    "Record who owns it and that it may be used on the web, or use another picture.".into(),
                ),
            });
        }
        if use_ == Use_::Photo && a.provenance.needs_disclosure() {
            problems.push(Finding {
                level: Level::Blocking,
                code: "picture_not_real".into(),
                page: None,
                problem: format!(
                    "{} is staged or made by AI; a listing must show the property as it is.",
                    a.name
                ),
                fix: Some("Use a real photo of the property.".into()),
            });
            continue;
        }
        let stem = &a.sha256[..12];
        let names: Vec<(u32, String)> = match use_ {
            Use_::Logo => vec![(320, format!("img/{stem}-logo.png"))],
            Use_::Qr => vec![(256, format!("img/{stem}-qr.png"))],
            Use_::Photo => {
                let w0 = a.width.unwrap_or(1600).max(1) as u32;
                let mut v: Vec<u32> = WIDTHS.iter().copied().filter(|w| *w <= w0).collect();
                if v.is_empty() {
                    v.push(w0);
                }
                v.into_iter().map(|w| (w, format!("img/{stem}-{w}.jpg"))).collect()
            }
        };
        if names.iter().all(|(_, n)| reuse.contains_key(n.as_str())) {
            let last = reuse[names.last().expect("one width at least").1.as_str()];
            pics.insert(
                id.clone(),
                Pic {
                    widths: names
                        .iter()
                        .map(|(_, n)| (reuse[n.as_str()].w.unwrap_or(0), n.clone()))
                        .collect(),
                    width: last.w.unwrap_or(0),
                    height: last.h.unwrap_or(0),
                },
            );
            continue;
        }
        let (_, bytes) = assets::bytes(c, &id)?;
        let img = match crate::media::decode(&bytes) {
            Ok(i) => i,
            Err(_) => {
                problems.push(Finding {
                    level: Level::Blocking,
                    code: "picture_unreadable".into(),
                    page: None,
                    problem: format!("{} could not be read as a picture.", a.name),
                    fix: Some("Import a JPEG, PNG or WebP.".into()),
                });
                continue;
            }
        };
        let mut widths = vec![];
        let (mut fw, mut fh) = (0, 0);
        for (w, name) in &names {
            let scaled = if img.width() > *w {
                let filter = if use_ == Use_::Qr { FilterType::Nearest } else { FilterType::Lanczos3 };
                img.resize(*w, u32::MAX, filter)
            } else {
                img.clone()
            };
            // Re-encoding leaves camera details (place, device) behind.
            let out = match use_ {
                Use_::Photo => encode::jpeg(&scaled.to_rgba8(), QUALITY)?,
                _ => encode::png(&scaled.to_rgba8())?,
            };
            (fw, fh) = (scaled.width(), scaled.height());
            widths.push((fw, name.clone()));
            made.insert(name.clone(), out);
        }
        pics.insert(id.clone(), Pic { widths, width: fw, height: fh });
    }
    Ok((pics, made, problems))
}

/// The approved texts, by key and language.
fn approved(t: &[checks::TextState]) -> Texts {
    t.iter().filter(|t| t.approved).map(|t| ((t.key.clone(), t.lang), t.text.clone())).collect()
}

pub fn form_action(site: &store::Site, base: Option<&str>) -> Option<String> {
    use super::model::FormMode;
    match site.body.form.mode {
        FormMode::Chausar => Some(format!(
            "{}/f/{}",
            base.unwrap_or("http://127.0.0.1:4680").trim_end_matches('/'),
            site.form_key
        )),
        FormMode::Service => site.body.form.action.clone(),
        FormMode::LinksOnly => None,
    }
}

/// A prior check does not establish permission to keep serving a photo today.
pub(super) fn may_share(
    db: &chausar_kernel::rusqlite::Connection,
    ws: &str,
    b: &SiteBody,
    now: i64,
) -> Result<bool> {
    for (id, use_) in wanted(b) {
        let a = assets::get(db, ws, &id)?;
        if a.state != assets::AssetState::Active
            || (use_ == Use_::Photo && a.provenance.needs_disclosure())
            || rights::check(&a.id, &a.rights, &a.provenance, Use::Web, now).iter().any(|p| p.blocking)
        {
            return Ok(false);
        }
    }
    Ok(true)
}

/// Build the site as it is now and keep it as the next version.
pub async fn build(c: &Ctx, site_id: &str, note: Option<String>) -> Result<Version> {
    build_version(c, site_id, note, false).await
}

pub(super) async fn build_version(
    c: &Ctx,
    site_id: &str,
    note: Option<String>,
    links_only: bool,
) -> Result<Version> {
    let ws = c.workspace()?.to_string();
    let (mut site, texts, earlier, base) = c.read(|db| {
        let s = store::site(db, &ws, site_id)?;
        let t = store::texts(db, site_id)?;
        let e = store::latest(db, &ws, site_id)?;
        Ok((s, t, e, store::base(db)?))
    })?;
    if site.state == SiteStage::Archived {
        return Err(chausar_kernel::Error::new(
            chausar_kernel::Code::NotAllowedNow,
            "This site is archived.",
        )
        .recovery("Restore it first."));
    }
    if links_only {
        site.body.form =
            super::model::FormSettings { mode: super::model::FormMode::LinksOnly, ..Default::default() };
    }
    let states = store::text_states(&texts);
    let earlier_files = earlier.as_ref().map(|v| v.files.clone()).unwrap_or_default();
    let (c2, body2) = (c.clone(), site.body.clone());
    let (pics, mut made, pic_problems) =
        tokio::task::spawn_blocking(move || pictures(&c2, &body2, &earlier_files)).await??;
    let texts_map = approved(&states);
    let action = form_action(&site, base.as_deref());
    let inputs = Inputs { body: &site.body, texts: &texts_map, pics: &pics, action, title: &site.title };
    let mut files = render::site(&inputs);
    // Pictures reused from the earlier version are read back for measuring and the manifest.
    if let Some(e) = &earlier {
        let paths: Vec<String> = pics
            .values()
            .flat_map(|p| p.widths.iter().map(|(_, f)| f.clone()))
            .filter(|f| !made.contains_key(f))
            .collect();
        let back: Vec<(String, Vec<u8>)> = c.read(|db| {
            paths
                .iter()
                .filter_map(|p| e.files.iter().find(|f| &f.path == p))
                .map(|f| Ok((f.path.clone(), store::file(db, &ws, &f.sha)?)))
                .collect()
        })?;
        made.extend(back);
    }
    let dims: BTreeMap<String, (u32, u32)> = pics
        .values()
        .flat_map(|p| {
            p.widths.iter().map(move |(w, f)| {
                (
                    f.clone(),
                    (*w, if p.width > 0 { (p.height as u64 * *w as u64 / p.width as u64) as u32 } else { 0 }),
                )
            })
        })
        .collect();
    files.append(&mut made);
    if links_only {
        // A version for a public link is what takes up space; a private build is never refused here.
        let added = c.read(|db| capacity::to_store(db, &ws, &files))?;
        capacity::room(capacity::free(c), added)?;
    }
    let m = measure::site(&files);
    let mut findings = checks::record(&site.body, &states);
    findings.extend(checks::form(&site.body, base.as_deref()));
    findings.extend(pic_problems);
    findings.extend(checks::built(&site.body, &files, &m));
    let blocking = findings.iter().filter(|f| f.level == Level::Blocking).count() as i64;
    let warnings = findings.len() as i64 - blocking;
    let manifest: Vec<FileEntry> = files
        .iter()
        .map(|(p, b)| FileEntry {
            path: p.clone(),
            sha: crate::store::sha256(b),
            size: b.len() as u64,
            w: dims.get(p).map(|d| d.0),
            h: dims.get(p).map(|d| d.1),
        })
        .collect();
    let content = crate::store::sha256(serde_json::to_string(&manifest).unwrap_or_default().as_bytes());
    let by = c.actor.to_string();
    let id = new_id("sv");
    let body_json = serde_json::to_string(&site.body).map_err(chausar_kernel::Error::internal)?;
    let texts_json = serde_json::to_string(&states.iter().filter(|t| t.approved).collect::<Vec<_>>())
        .map_err(chausar_kernel::Error::internal)?;
    let n = c.write(|tx| {
        for b in files.values() {
            store::put_file(tx, &ws, b)?;
        }
        let n: i64 = tx.query_row("SELECT coalesce(max(n),0)+1 FROM sites_versions WHERE site_id=?", [site_id], |r| r.get(0))?;
        tx.execute(
            "INSERT INTO sites_versions(id, workspace_id, site_id, n, body, texts, manifest, content, findings, blocking, warnings, note, by, created_at) VALUES(?,?,?,?,?,?,?,?,?,?,?,?,?,?)",
            params![id, ws, site_id, n, body_json, texts_json, serde_json::to_string(&manifest).unwrap_or_default(), content, serde_json::to_string(&findings).unwrap_or_default(), blocking, warnings, note, by, tx.now],
        )?;
        let state: String = tx.query_row("SELECT state FROM sites WHERE id=?", [site_id], |r| r.get(0))?;
        let delivered_same = state == "delivered"
            && tx
                .query_row(
                    "SELECT v.content FROM sites_handovers h JOIN sites_versions v ON v.id=h.version_id WHERE h.site_id=? ORDER BY h.created_at DESC LIMIT 1",
                    [site_id],
                    |r| r.get::<_, String>(0),
                )
                .ok()
                .as_deref()
                == Some(content.as_str());
        match (state.as_str(), blocking == 0) {
            ("draft", true) => {
                tx.advance::<SiteMachine>(site_id, SiteEvent::Pass, Some("the newest version passed the checks"))?;
            }
            ("ready", false) => {
                tx.advance::<SiteMachine>(site_id, SiteEvent::Change, Some("the newest version did not pass the checks"))?;
            }
            ("delivered", _) if !delivered_same => {
                tx.advance::<SiteMachine>(site_id, SiteEvent::Change, Some("built again after the handover"))?;
                if blocking == 0 {
                    tx.advance::<SiteMachine>(site_id, SiteEvent::Pass, Some("the newest version passed the checks"))?;
                }
            }
            _ => {}
        }
        tx.emit(NewEvent::new(&ws, "sites", "built", site_id, json!({"version_id": id, "n": n, "blocking": blocking, "warnings": warnings})))?;
        Ok(n)
    })?;
    let _ = n;
    c.read(|db| store::version(db, &ws, &id))
}
