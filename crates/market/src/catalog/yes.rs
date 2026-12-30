//! What the owner reads before an installed package is updated, put back or removed
//! (docs/design/what-a-yes-covers.md): which package, from which version to which, who made it,
//! what the new version may do, and what removing it takes away. Read from the installation and
//! the source; what cannot be read refuses.

use super::package::PackageKind;
use super::{powers, sources, store};
use chausar_kernel::shown::{self, Item, Shown};
use chausar_kernel::{Code, Ctx, Error, Result};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};

fn row(c: &Ctx, v: &Value) -> Result<store::Row> {
    let ws = c.workspace()?.to_string();
    let id = v.get("installation").and_then(Value::as_str).unwrap_or_default().to_string();
    c.read(|db| store::get(db, &ws, &id))
}
fn package(r: &store::Row) -> Shown {
    let by = r.publisher.get("name").and_then(Value::as_str).unwrap_or("an unknown publisher");
    let from = r.source.get("title").and_then(Value::as_str).unwrap_or("an unknown source");
    Shown::new("Package", format!("The {} \"{}\", by {by}, from {from}", r.kind, r.title))
}

/// A file of a package, whole: what an agent is told and what a step does stand in it.
pub(super) fn text(id: &str, path: &str, text: &str) -> Shown {
    Shown {
        written: true,
        digest: Some(super::package::sha256(text)),
        ..Shown::new(format!("{id}/{path}"), text)
    }
}
/// The files that differ, before and after, whole. The signature says nothing to a person.
fn changes(id: &str, was: &BTreeMap<String, String>, now: &BTreeMap<String, String>) -> Vec<Shown> {
    let paths: BTreeSet<&String> = was.keys().chain(now.keys()).collect();
    let mut out = vec![];
    for path in paths.into_iter().filter(|p| p.as_str() != super::package::SIGNATURE) {
        match (was.get(path), now.get(path)) {
            (Some(w), Some(n)) if w != n => {
                out.push(Shown { before: Some(w.clone()), ..text(id, path, n) });
            }
            (None, Some(n)) => out.push(text(id, path, n)),
            (Some(w), None) => out.push(Shown { before: Some(w.clone()), ..text(id, path, "") }),
            _ => {}
        }
    }
    out
}

/// `market.update`: the version it goes to, exactly as published, and what that version may do.
pub async fn update(c: Ctx, v: Value) -> Result<Vec<Shown>> {
    let r = row(&c, &v)?;
    let kind = PackageKind::parse(&r.kind).ok_or_else(|| Error::invalid("That is not a kind of package."))?;
    let (all, _) = sources::all(&c).await?;
    let e = sources::pick(&all, kind, &r.package_id, r.source["id"].as_str())?;
    let p = e.package().ok_or_else(|| Error::new(Code::NotFound, "The newer version could not be read."))?;
    let mut out = vec![
        package(&r),
        Shown {
            digest: Some(super::companions::update_hash(e, &all)?),
            ..Shown::change("Version", r.version.clone(), p.manifest.version.clone())
        },
    ];
    for x in powers::powers(&c.k, p).0 {
        let tools = if x.tools.is_empty() { String::new() } else { format!(" ({})", x.tools.join(", ")) };
        out.push(Shown::new("It may", format!("{}{tools}", x.words)));
    }
    if kind == PackageKind::Mcp {
        for x in super::life::order(&all, e, &[])?.into_iter().filter(|x| x.kind == PackageKind::Skill) {
            out.push(Shown::new(
                "Keeps installed",
                format!("{} {} ({})", x.title, x.version, x.source.title),
            ));
        }
    }
    out.extend(changes(&r.package_id, &r.files, &p.files));
    Ok(out)
}

/// `market.rollback`: the version it goes back to.
pub async fn rollback(c: Ctx, v: Value) -> Result<Vec<Shown>> {
    let r = row(&c, &v)?;
    let p = r.previous.as_ref().ok_or_else(|| {
        Error::new(Code::NotAllowedNow, "There is no version before this one to go back to.")
    })?;
    let mut out = vec![
        package(&r),
        Shown {
            digest: Some(p.hash.clone()),
            ..Shown::change("Version", r.version.clone(), p.version.clone())
        },
    ];
    out.extend(changes(&r.package_id, &r.files, &p.files));
    Ok(out)
}

/// `market.remove`: everything it made, which goes with it, each tied to the version it is at.
pub async fn remove(c: Ctx, v: Value) -> Result<Vec<Shown>> {
    let plan = super::life::Plan::read(&c, v["installation"].as_str().unwrap_or_default()).await?;
    let r = &plan.row;
    let items: Vec<Item> = r
        .items
        .iter()
        .map(|m| Item {
            id: format!("{}:{}", m.kind, m.id),
            version: m.version.map(|n| n.to_string()).unwrap_or_default(),
            name: m.id.clone(),
            detail: format!("a {} it made", m.kind),
            ..Default::default()
        })
        .collect();
    let mut out = vec![
        package(r),
        Shown { digest: Some(plan.review.revision.clone()), ..Shown::new("Version", r.version.clone()) },
        Shown::new("If you remove it", plan.review.stays.clone()),
    ];
    out.extend(shown::all_of("Taken away with it", &items, None)?);
    let kept = plan.review.kept;
    if !kept.is_empty() {
        out.push(Shown::new("Stays installed", kept.join(", ")));
    }
    if !plan.users.is_empty() {
        out.push(Shown::new("Needed by", plan.users.join(", ")));
    }
    Ok(out)
}
