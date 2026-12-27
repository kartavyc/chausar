//! Saved integrations in the current workspace's managed team. Only counts and catalogue
//! labels leave this operation, and no connection is opened to compute them.

use crate::Hub;
use chausar_kernel::base::ManagedWorkspaces;
use chausar_kernel::kernel::OwnerDevices;
use chausar_kernel::rusqlite::Connection;
use chausar_kernel::{Actor, Code, Ctx, Empty, Error, Op, Result, Setup};
use schemars::JsonSchema;
use serde::Serialize;
use std::collections::BTreeMap;

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
enum IntegrationKind {
    App,
    ToolServer,
}

#[derive(Serialize, JsonSchema)]
struct IntegrationInventoryRow {
    kind: IntegrationKind,
    provider: Option<String>,
    connected_members: i64,
    shared: i64,
}

#[derive(Serialize, JsonSchema)]
struct IntegrationInventory {
    workspaces: usize,
    connected_members: usize,
    shared: i64,
    rows: Vec<IntegrationInventoryRow>,
}

fn counts(c: &Connection, ws: &str, hub: &Hub) -> Result<BTreeMap<(IntegrationKind, Option<String>), i64>> {
    let mut counts = BTreeMap::new();
    let mut apps = c.prepare_cached(
        "SELECT connector, count(*) FROM connections
         WHERE workspace_id=? AND state='ready' AND orphaned=0 GROUP BY connector",
    )?;
    for row in apps.query_map([ws], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?)))? {
        let (id, count) = row?;
        // Imported data can carry an arbitrary connector key. Use only names from the compiled
        // catalogue and group every unknown app together.
        let name = hub.manifests().find(|m| m.id == id).map(|m| m.name.clone());
        *counts.entry((IntegrationKind::App, name)).or_default() += count;
    }

    let servers: i64 = c.query_row(
        "SELECT count(*) FROM mcp_servers s
         WHERE s.workspace_id=? AND s.enabled=1 AND s.state<>'removed'
           AND (s.offer_id IS NULL OR EXISTS(
               SELECT 1 FROM mcp_offer_workspaces g JOIN mcp_offers o ON o.id=g.offer_id
               WHERE g.id=s.offer_grant AND g.offer_id=s.offer_id AND g.workspace_id=s.workspace_id
           ))",
        [ws],
        |r| r.get(0),
    )?;
    if servers > 0 {
        counts.insert((IntegrationKind::ToolServer, None), servers);
    }
    Ok(counts)
}

fn inventory(c: &Ctx, hub: &Hub) -> Result<Option<IntegrationInventory>> {
    let denied = || Error::new(Code::Denied, "Only the owner can view the integration inventory.");
    if !matches!(c.actor, Actor::Owner) {
        return Err(denied());
    }
    let ws = c.workspace()?;
    let Some(scope) = c.k.ext::<ManagedWorkspaces>() else { return Ok(None) };
    let device = if c.is_paired() { Some(c.protected_device().ok_or_else(denied)?) } else { None };
    c.read(|db| {
        let snapshot = db.unchecked_transaction()?;
        if let Some(device) = device {
            // A paired owner's role may have changed since this connection was admitted.
            let owners = c.k.ext::<OwnerDevices>().ok_or_else(denied)?;
            if (owners.0)(&snapshot, device)?.is_none() {
                return Err(denied());
            }
        }
        let workspaces = (scope.0)(&snapshot, ws)?;
        if workspaces.is_empty() {
            return Ok(None);
        }

        let mut report = IntegrationInventory {
            workspaces: workspaces.len(),
            connected_members: 0,
            shared: 0,
            rows: Vec::new(),
        };
        let mut totals = BTreeMap::<_, (i64, i64)>::new();
        for w in workspaces {
            let counts = counts(&snapshot, &w.id, hub)?;
            if w.personal && !counts.is_empty() {
                report.connected_members += 1;
            }
            for (group, count) in counts {
                let (members, shared) = totals.entry(group).or_default();
                if w.personal {
                    *members += 1;
                } else {
                    *shared += count;
                    report.shared += count;
                }
            }
        }
        report.rows = totals
            .into_iter()
            .map(|((kind, provider), (connected_members, shared))| IntegrationInventoryRow {
                kind,
                provider,
                connected_members,
                shared,
            })
            .collect();
        snapshot.commit()?;
        Ok(Some(report))
    })
}

pub(super) fn register(s: &mut Setup) {
    s.ops.add(
        Op::read("connections.inventory", "View integration inventory").ui_only().owner_only(),
        |c: Ctx, _: Empty| async move {
            let hub = c.k.ext::<Hub>().ok_or_else(|| Error::internal("connect hub missing"))?;
            inventory(&c, &hub)
        },
    );
}
