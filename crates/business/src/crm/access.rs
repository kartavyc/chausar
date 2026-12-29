//! A CRM search, export or link must not reveal records the caller cannot open.
//! Decide before pagination and grouping, including when filtering via a relation.
use super::{check_deny, check_policy};
use crate::objects::{self, Link};
use chausar_kernel::{
    Actor, Code, Ctx, Result,
    policy::{self, Rule},
};
use rusqlite::Connection;
use std::collections::BTreeSet;

pub(crate) fn in_directory(kind: &str) -> bool {
    matches!(kind, "customer" | "lead" | "person" | "organisation" | "commitment" | "note")
}

pub(crate) fn hidden(
    c: &Ctx,
    db: &Connection,
    ws: &str,
    kind: &str,
    tools: &[&str],
) -> Result<BTreeSet<String>> {
    if !in_directory(kind) || !matches!(c.actor, Actor::Agent { .. } | Actor::Workflow { .. }) {
        return Ok(BTreeSet::new());
    }
    restricted(c, db, ws, tools)
}

fn restricted(c: &Ctx, db: &Connection, ws: &str, tools: &[&str]) -> Result<BTreeSet<String>> {
    // A rule can name a record even when the query input doesn't. Reuse the
    // kernel decision for authors, expiry and tool matching, not a second ACL.
    let policies = policy::list(db, ws)?;
    if !policies.iter().any(|p| p.enabled && p.rule != Rule::Allow) {
        return Ok(BTreeSet::new());
    }
    // A broad question on the named operation goes through the usual review.
    // It does not answer a separate question about opening individual records.
    check_deny(c, db, ws, tools, None)?;
    check_policy(c, db, ws, &["objects.get"], None, false)?;
    let mut hidden = BTreeSet::new();
    let candidates: BTreeSet<_> = policies
        .into_iter()
        .filter(|p| p.enabled && p.rule != Rule::Allow)
        .flat_map(|p| p.scope.object_ids)
        .collect();
    for id in candidates {
        match check_policy(c, db, ws, tools, Some(&id), false) {
            Err(e) if e.code == Code::Denied => {
                hidden.insert(id);
            }
            other => other?,
        }
    }
    Ok(hidden)
}

pub(crate) fn detail(c: &Ctx, db: &Connection, ws: &str, id: &str) -> Result<()> {
    if matches!(c.actor, Actor::Agent { .. } | Actor::Workflow { .. })
        && in_directory(&objects::load_visible(db, ws, id)?.type_)
    {
        check_policy(c, db, ws, &["objects.get"], Some(id), false)?;
    }
    Ok(())
}

pub(crate) fn links(c: &Ctx, db: &Connection, ws: &str, id: &str, links: &mut Vec<Link>) -> Result<()> {
    if !matches!(c.actor, Actor::Agent { .. } | Actor::Workflow { .. }) {
        return Ok(());
    }
    let record = objects::load_visible(db, ws, id)?;
    if in_directory(&record.type_) {
        check_deny(c, db, ws, &["objects.get", "objects.related"], Some(id))?;
    }
    if in_directory(&record.type_) || links.iter().any(|l| in_directory(&l.type_)) {
        let denied = restricted(c, db, ws, &["objects.get", "objects.related"])?;
        links.retain(|l| !denied.contains(&l.id));
    }
    Ok(())
}
