//! A workspace file and a move on the whole engine: what travels is decided for every table, a
//! filled workspace keeps its data on both legs of a move, and what
//! a stranger's file may not bring in is refused, one attack for each table that belongs to a
//! workspace through its parent. The first attacks are from the second safety review
//! (`docs/reviews/safety/proofs/engine-review.rs.txt`, u1 to u3).

mod common;

use chausar_kernel::rusqlite;
use chausar_kernel::{Actor, Code, Kernel, testkit};
use chausar_server::transfer::plan::{Fate, Plan, Route};
use chausar_server::transfer::{self, pack};
use chausar_server::{App, Config, devices::DeviceGate, owner_token, serve};
use common::*;
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

async fn engine() -> Kernel {
    testkit::kernel(chausar_engine::modules()).await
}
async fn served(k: Kernel) -> (Kernel, String) {
    let owner = owner_token(&k).unwrap();
    let app = App { k: k.clone(), gate: Arc::new(DeviceGate { owner }) };
    let (tx, rx) = tokio::sync::oneshot::channel();
    tokio::spawn(serve(app, vec![], Config::local("127.0.0.1:0".parse().unwrap()), move |a| {
        let _ = tx.send(a);
    }));
    let url = format!("http://{}", rx.await.unwrap());
    (k, url)
}
async fn knows(from: &Kernel, to: &(Kernel, String)) -> String {
    let token = owner_token(&to.0).unwrap();
    let s = testkit::owner(from)
        .call("servers.add", json!({ "name": "Other", "url": to.1, "token": token }))
        .await
        .unwrap();
    s["id"].as_str().unwrap().to_string()
}
async fn exported(k: &Kernel, ws: &str) -> PathBuf {
    let out =
        k.ctx(Actor::Owner, Some(ws)).call("transfer.export", json!({ "workspace_id": ws })).await.unwrap();
    k.home().root().join("transfers").join(format!("{}.chausar", out["file_id"].as_str().unwrap()))
}
async fn bring(k: &Kernel, file: &Path) -> chausar_kernel::Result<Value> {
    let id = transfer::receive_file(k, file).unwrap();
    testkit::owner(k).call("transfer.import", json!({ "file_id": id })).await
}

#[tokio::test]
async fn a_workspace_import_requires_a_free_local_slot() {
    let source = engine().await;
    let target = engine().await;
    let space = testkit::first_workspace(&source);
    let file = exported(&source, &space).await;
    let c = testkit::owner(&target);
    let setting = |limit| json!({"key":"server.provisioning", "value":{"max_workspaces":limit}});
    c.call("settings.set", setting(1)).await.unwrap();
    let before = c.call("workspaces.list", json!({})).await.unwrap();
    let refused = bring(&target, &file).await.unwrap_err();
    assert_eq!(refused.code, Code::Conflict);
    assert_eq!(refused.message, "This server has reached its workspace limit.");
    assert_eq!(c.call("workspaces.list", json!({})).await.unwrap(), before);

    c.call("settings.set", setting(2)).await.unwrap();
    assert_eq!(bring(&target, &file).await.unwrap()["workspace_id"], space);
    let duplicate = bring(&target, &file).await.unwrap_err();
    assert_eq!(duplicate.code, Code::Conflict);
    assert!(duplicate.message.contains("already here"));
    source.shutdown().await;
    target.shutdown().await;
}

fn count(k: &Kernel, sql: &str) -> i64 {
    k.db().read(|c| Ok(c.query_row(sql, [], |r| r.get(0))?)).unwrap()
}
/// Every row of every table in the database, to show that a refused file left nothing.
fn everything(k: &Kernel) -> BTreeMap<String, i64> {
    k.db()
        .read(|c| {
            let mut q = c.prepare("SELECT name FROM sqlite_master WHERE type='table' AND name NOT LIKE 'sqlite_%' AND sql NOT LIKE 'CREATE VIRTUAL%'")?;
            let names: Vec<String> = q.query_map([], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?;
            names
                .into_iter()
                .filter(|n| !["transfer_files", "transfer_tickets", "events", "event_cursors"].contains(&n.as_str()))
                .map(|n| Ok((n.clone(), c.query_row(&format!("SELECT count(*) FROM \"{n}\""), [], |r| r.get(0))?)))
                .collect()
        })
        .unwrap()
}

/// A workspace as it travels: rows of every travelling table (less row numbers, which are given
/// anew), and the bytes it names.
#[derive(Debug, PartialEq)]
struct Snapshot {
    rows: BTreeMap<String, Vec<String>>,
    bytes: BTreeSet<String>,
    files: BTreeMap<String, String>,
}

/// The fixture has an identity but no local OAuth grant on either engine. Only the
/// connection state and its recovery instruction should differ on both arrivals.
fn expect_mailbox_reconnect(k: &Kernel, expected: &mut Snapshot) {
    let plan = k.db().read(Plan::of).unwrap();
    let table = plan.arriving(true).find(|t| t.table == "connections").unwrap();
    let column = |name: &str| {
        table.columns.iter().filter(|c| !table.renumber.contains(c)).position(|c| c == name).unwrap()
    };
    let rows = expected.rows.get_mut("connections").unwrap();
    assert_eq!(rows.len(), 1);
    let mut row: Vec<Value> = serde_json::from_str(&rows[0]).unwrap();
    assert_eq!(row[column("connector")], "gmail");
    assert_eq!(row[column("state")], "ready");
    assert!(row[column("problem")].is_null());
    row[column("state")] = json!("expired");
    row[column("problem")] = json!("Open Connections and sign in again.");
    rows[0] = serde_json::to_string(&row).unwrap();
}

fn snapshot(k: &Kernel, ws: &str, skip: &[&str]) -> Snapshot {
    let rows = k
        .db()
        .read(|c| {
            let plan = Plan::of(c)?;
            let mut out = BTreeMap::new();
            for t in plan.arriving(true) {
                if skip.contains(&t.table.as_str()) {
                    continue;
                }
                let sql = plan.rows_sql(&t.table).unwrap();
                let mut q = c.prepare(&sql)?;
                let keep: Vec<usize> = t
                    .columns
                    .iter()
                    .enumerate()
                    .filter(|(_, c)| !t.renumber.contains(c))
                    .map(|(i, _)| i)
                    .collect();
                let mut rows: Vec<String> = q
                    .query_map([ws], |r| {
                        Ok(keep.iter().map(|i| pack::to_json(r.get_ref(*i).unwrap())).collect::<Vec<_>>())
                    })?
                    .map(|r| r.map(|v| serde_json::to_string(&v).unwrap()))
                    .collect::<rusqlite::Result<_>>()?;
                rows.sort();
                if !rows.is_empty() {
                    out.insert(t.table.clone(), rows);
                }
            }
            Ok(out)
        })
        .unwrap();
    let root = k.home().root().to_path_buf();
    let mut bytes = BTreeSet::new();
    for (table, col, store) in [
        ("files", "sha256", "blobs"),
        ("file_versions", "sha256", "blobs"),
        ("content_assets", "sha256", "content/blobs"),
    ] {
        let shas: Vec<Option<String>> = k
            .db()
            .read(|c| {
                let plan = Plan::of(c)?;
                let w = plan.belongs(table).unwrap();
                let mut q = c.prepare(&format!("SELECT DISTINCT {col} FROM {table} WHERE {w}"))?;
                Ok(q.query_map([ws], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?)
            })
            .unwrap();
        for sha in shas.into_iter().flatten() {
            let p = root.join(store).join(&sha[..2]).join(&sha);
            let got = transfer::bytes::hash_file(&p).map(|(h, _)| h).unwrap_or_default();
            bytes.insert(format!("{store}/{sha}={}", got == sha));
        }
    }
    let mut files = BTreeMap::new();
    let top = root.join("files").join(ws);
    let mut stack = vec![top.clone()];
    while let Some(d) = stack.pop() {
        for e in std::fs::read_dir(&d).into_iter().flatten().flatten() {
            let p = e.path();
            if p.is_dir() {
                stack.push(p);
            } else {
                files.insert(
                    p.strip_prefix(&top).unwrap().to_string_lossy().to_string(),
                    transfer::bytes::hash_file(&p).unwrap().0,
                );
            }
        }
    }
    Snapshot { rows, bytes, files }
}
fn differences(a: &Snapshot, b: &Snapshot) -> Vec<String> {
    let mut out = vec![];
    for t in a.rows.keys().chain(b.rows.keys()).collect::<BTreeSet<_>>() {
        let (x, y) = (a.rows.get(t), b.rows.get(t));
        if x != y {
            let (x, y) = (x.cloned().unwrap_or_default(), y.cloned().unwrap_or_default());
            let gone: Vec<_> = x.iter().filter(|r| !y.contains(r)).take(2).collect();
            let new: Vec<_> = y.iter().filter(|r| !x.contains(r)).take(2).collect();
            out.push(format!("{t}: {} rows, then {}; before {gone:?}; after {new:?}", x.len(), y.len()));
        }
    }
    if a.bytes != b.bytes {
        out.push(format!("bytes: {:?} then {:?}", a.bytes, b.bytes));
    }
    if a.files != b.files {
        out.push(format!("files: {:?} then {:?}", a.files, b.files));
    }
    out
}

#[tokio::test(flavor = "multi_thread")]
async fn every_table_is_decided_and_routed() {
    let k = engine().await;
    let plan = k.db().read(Plan::of).unwrap();
    assert!(plan.unknown.is_empty(), "no word yet on whether these travel, and why: {:?}", plan.unknown);
    assert!(
        plan.unrouted.is_empty(),
        "these travel but their way to a workspace is unclear: {:?}",
        plan.unrouted
    );
    for t in &plan.travel {
        assert!(
            matches!(t.fate, Fate::Data | Fate::Power(..) | Fate::Dropped { .. }),
            "{} travels without saying whether it is data or a power",
            t.table
        );
    }
    // Decided, but no module makes it (yet, or any more): harmless, and shown for tidying.
    let here: BTreeSet<String> = plan
        .travel
        .iter()
        .map(|t| t.table.clone())
        .chain(plan.stays.iter().map(|(t, _)| t.clone()))
        .collect();
    let stale: Vec<_> =
        transfer::plan::FATES.iter().map(|(t, _)| *t).filter(|t| !here.contains(*t)).collect();
    if !stale.is_empty() {
        eprintln!("decided, but no such table here: {stale:?}");
    }
    // A check is local even when the calendar itself travels.
    assert!(plan.stays.iter().any(|(name, _)| name == "cal_booking_checks"));
    for moving in [true, false] {
        assert!(!plan.arriving(moving).any(|t| t.table == "cal_booking_checks"));
    }
    // Owner-curated reply facts may be used only with the reviewed account on this engine.
    assert!(plan.stays.iter().any(|(name, _)| name == "inbox_reply_facts"));
    assert!(plan.stays.iter().any(|(name, _)| name == "inbox_reply_library"));
    // The owner is told what stays.
    assert!(!plan.stays_in_words().is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn every_module_says_what_would_start() {
    let k = engine().await;
    let ws = testkit::first_workspace(&k);
    let list = k.db().read(|c| k.waking(c, &ws)).unwrap();
    assert!(
        list.not_checked.is_empty(),
        "these modules do not say what would start when a workspace wakes: {:?}",
        list.not_checked
    );
}

/// Filled through every module's own operations, a workspace moves to another engine and back
/// with every travelling row and byte as it was.
#[tokio::test(flavor = "multi_thread")]
async fn a_filled_workspace_moves_there_and_back_unchanged() {
    let a = served(engine().await).await;
    let b = served(engine().await).await;
    let ws = testkit::first_workspace(&a.0);
    let me = testkit::owner(&a.0);
    // Use a local event and a synthetic comparison. No connected calendar is needed.
    let appointment=me.call(
        "calendar.book",
        json!({"title":"Check transfer","start_at":testkit::START+86400000,"duration_minutes":30,"key":"transfer-check"}),
    ).await.unwrap();
    me.write(|tx| {
        tx.execute(
            "INSERT INTO cal_booking_checks(event_id,version,observation) VALUES(?,'fixture','{}')",
            [appointment["id"].as_str().unwrap()],
        )?;
        Ok(())
    })
    .unwrap();
    mailbox(&a.0);
    let mut w = Writer { c: &me, failed: vec![] };
    let _ = person(&mut w).await;
    let agent = me.call("agents.lead", json!({})).await.unwrap();
    me.call("agents.set_portrait", json!({"id":agent["id"],"previous":"","rgba":"12dc67ff".repeat(96*96)}))
        .await
        .unwrap();
    let note = std::env::temp_dir().join(format!("chausar-transfer-note-{}.txt", std::process::id()));
    std::fs::write(&note, "A note that goes along.").unwrap();
    w.w("files", "files.write", json!({"path": "Notes/plan.txt", "text": "Plans for spring"})).await;
    assert!(w.failed.is_empty(), "these writes did not go in:\n{}", w.failed.join("\n"));
    std::fs::remove_file(&note).ok();
    // Work that is under way when it leaves goes on there.
    let skip = ["jobs", "job_steps"];
    // What modules write after hearing of a change (careers puts candidates among the records)
    // comes a moment later: compare from when the workspace has gone quiet.
    let mut before = snapshot(&a.0, &ws, &skip);
    loop {
        tokio::time::sleep(std::time::Duration::from_millis(500)).await;
        let again = snapshot(&a.0, &ws, &skip);
        if differences(&before, &again).is_empty() {
            break;
        }
        before = again;
    }
    assert!(before.rows.contains_key("agent_portraits"));
    assert!(before.rows.len() > 30, "the workspace is filled: {:?}", before.rows.keys().collect::<Vec<_>>());
    eprintln!(
        "moving {} tables, {} rows, {} stored pieces, {} live files",
        before.rows.len(),
        before.rows.values().map(Vec::len).sum::<usize>(),
        before.bytes.len(),
        before.files.len()
    );
    assert!(
        !before.files.is_empty() && before.bytes.iter().all(|b| b.ends_with("=true")),
        "{:?}",
        before.bytes
    );
    let to_b = knows(&a.0, &b).await;
    let to_a = knows(&b.0, &a).await;

    let seen = me.call("transfer.waking", json!({ "workspace_id": ws })).await.unwrap();
    let keep = json!({ "all": true, "ids": [] });
    let moved = me
        .call(
            "servers.move_workspace",
            json!({ "server_id": to_b, "workspace_id": ws, "seen": seen["content"], "keep": keep }),
        )
        .await
        .unwrap();
    assert_eq!(moved["state"], "archived", "{moved}");
    assert!(a.0.is_held(&ws) && !b.0.is_held(&ws));
    assert_eq!(count(&b.0, "SELECT count(*) FROM cal_events WHERE title='Check transfer'"), 1);
    assert_eq!(count(&b.0, "SELECT count(*) FROM cal_booking_checks"), 0);
    expect_mailbox_reconnect(&a.0, &mut before);
    let there = snapshot(&b.0, &ws, &skip);
    let d = differences(&before, &there);
    assert!(d.is_empty(), "A to B changed:\n{}", d.join("\n"));

    let them = b.0.ctx(Actor::Owner, Some(&ws));
    let seen = them.call("transfer.waking", json!({ "workspace_id": ws })).await.unwrap();
    let back = them
        .call(
            "servers.move_workspace",
            json!({ "server_id": to_a, "workspace_id": ws, "seen": seen["content"], "keep": keep }),
        )
        .await
        .unwrap();
    assert_eq!(back["state"], "archived", "{back}");
    assert!(!a.0.is_held(&ws) && b.0.is_held(&ws));
    let home = snapshot(&a.0, &ws, &skip);
    let d = differences(&before, &home);
    assert!(d.is_empty(), "B to A changed:\n{}", d.join("\n"));
    let state = count(&a.0, &format!("SELECT state='active' FROM workspaces WHERE id='{ws}'"));
    assert_eq!(state, 1, "back here, it is open again");
}

/// For every table that belongs to a workspace through a parent: a row in a stranger's file whose
/// parent is one of the owner's records here is refused, and nothing stays behind.
#[tokio::test(flavor = "multi_thread")]
async fn a_child_row_pointing_at_the_owners_records_is_refused() {
    let k = engine().await;
    let mine = testkit::first_workspace(&k);
    let me = testkit::owner(&k);
    mailbox(&k);
    let mut w = Writer { c: &me, failed: vec![] };
    let _ = person(&mut w).await;
    let stranger = engine().await;
    let theirs = testkit::first_workspace(&stranger);
    let file = exported(&stranger, &theirs).await;

    let plan = k.db().read(Plan::of).unwrap();
    let before = everything(&k);
    let (mut tried, mut empty) = (vec![], vec![]);
    for t in &plan.travel {
        let Route::Child { col, .. } = &t.route else { continue };
        // One of the owner's rows here, re-keyed so only its parent says whose it is.
        let row: Option<Vec<Value>> = k
            .db()
            .read(|c| {
                let sql = format!("{} LIMIT 1", plan.rows_sql(&t.table).unwrap());
                let mut q = c.prepare(&sql)?;
                let mut r = q.query([&mine])?;
                Ok(r.next()?
                    .map(|r| (0..t.columns.len()).map(|i| pack::to_json(r.get_ref(i).unwrap())).collect()))
            })
            .unwrap();
        // A table with no row of the owner's: a row of its own, under one of the owner's parents.
        let Some(mut row) = row.or_else(|| made_up(&k, &plan, t, &mine)) else {
            empty.push(t.table.clone());
            continue;
        };
        let keys: Vec<String> = k
            .db()
            .read(|c| {
                let mut q =
                    c.prepare(&format!("SELECT name FROM pragma_table_info('{}') WHERE pk>0", t.table))?;
                Ok(q.query_map([], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?)
            })
            .unwrap();
        for (i, c) in t.columns.iter().enumerate() {
            if keys.contains(c) && c != col {
                row[i] = match &row[i] {
                    Value::Number(_) => json!(987_654_321),
                    _ => json!(format!("x_forged_{i}")),
                };
            }
        }
        let forged = file.with_file_name(format!("child-{}.chausar", t.table));
        let (table, cols) = (t.table.clone(), t.columns.clone());
        pack::rewrite(&file, &forged, move |_, rows| {
            rows.insert(table, (cols, vec![row]));
        })
        .unwrap();
        let e = bring(&k, &forged).await.expect_err(&t.table);
        assert_eq!(e.code, Code::InvalidInput, "{}: {e:?}", t.table);
        let why = e.detail.clone().unwrap_or_default();
        let expected = if matches!(t.fate, Fate::Dropped { .. }) {
            "does not come in from this file"
        } else {
            "not this workspace's"
        };
        assert!(why.contains(expected), "{} was refused for another reason: {why}", t.table);
        assert_eq!(everything(&k), before, "{}: something stayed behind", t.table);
        tried.push(t.table.clone());
    }
    eprintln!(
        "refused a forged row in {} child tables; {} had no row to copy: {empty:?}",
        tried.len(),
        empty.len()
    );
    assert!(empty.is_empty(), "no attack tried on these: {empty:?}");
}

/// A row for `t` that points at one of the owner's records in its parent (or, when the owner has
/// none there, at a record that is nobody's), its other columns filled by type.
fn made_up(
    k: &Kernel,
    plan: &Plan,
    t: &chausar_server::transfer::plan::Travels,
    mine: &str,
) -> Option<Vec<Value>> {
    let Route::Child { col, parent, parent_col } = &t.route else { return None };
    k.db()
        .read(|c| {
            let w = plan.belongs(parent).unwrap();
            let key: Option<Value> = c
                .query_row(
                    &format!("SELECT \"{parent_col}\" FROM \"{parent}\" WHERE {w} LIMIT 1"),
                    [mine],
                    |r| Ok(pack::to_json(r.get_ref(0)?)),
                )
                .ok();
            // No record of the owner's in that parent: one that is in no workspace at all.
            let key = key.unwrap_or(json!("x_nobodys_record"));
            let mut q =
                c.prepare(&format!("SELECT name, upper(type) FROM pragma_table_info('{}')", t.table))?;
            let types: Vec<(String, String)> =
                q.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<rusqlite::Result<_>>()?;
            Ok(Some(
                types
                    .iter()
                    .map(|(name, ty)| match () {
                        _ if name == col => key.clone(),
                        // A valid picture, refused for its parent, not for malformed pixels.
                        _ if t.table == "agent_portraits" && name == "revision" => json!("a".repeat(32)),
                        _ if t.table == "agent_portraits" && name == "rgba" => {
                            json!("778899ff".repeat(96 * 96))
                        }
                        _ if ty.contains("INT") => json!(1),
                        _ if ty.contains("REAL") => json!(1.0),
                        _ => json!("x_made_up"),
                    })
                    .collect(),
            ))
        })
        .unwrap()
}

/// Two attacks of our own: a shared workflow body under another body's name, and a live file
/// whose path climbs out of the workspace's folder.
#[tokio::test(flavor = "multi_thread")]
async fn a_shared_body_under_another_name_and_a_climbing_path_are_refused() {
    let k = engine().await;
    let stranger = engine().await;
    let theirs = testkit::first_workspace(&stranger);
    let o = testkit::owner(&stranger);
    o.call("files.write", json!({"path": "Notes/plan.txt", "text": "Plans"})).await.unwrap();
    let file = exported(&stranger, &theirs).await;
    let before = everything(&k);

    let wrong_name = file.with_file_name("wrong-name.chausar");
    pack::rewrite(&file, &wrong_name, |_, rows| {
        let body = json!({"nodes": [], "edges": []}).to_string();
        rows.insert(
            "workflow_definitions".into(),
            (
                vec!["hash".into(), "body".into(), "created_at".into()],
                vec![vec![json!("0".repeat(64)), json!(body), json!(1)]],
            ),
        );
    })
    .unwrap();
    let climbing = file.with_file_name("climbing.chausar");
    pack::rewrite(&file, &climbing, |_, rows| {
        let f = rows.get_mut("files").unwrap();
        let i = f.0.iter().position(|c| c == "path").unwrap();
        f.1[0][i] = json!("../../outside.txt");
    })
    .unwrap();
    for (what, f) in [("a body under another name", wrong_name), ("a path out of the folder", climbing)] {
        let e = bring(&k, &f).await.expect_err(what);
        assert_eq!(e.code, Code::InvalidInput, "{what}: {e:?}");
        assert_eq!(everything(&k), before, "{what}: something stayed behind");
    }
    assert!(!k.home().root().join("outside.txt").exists());
}

/// u1: a link to a folder on this computer never arrives, so no agent can read through it.
#[tokio::test(flavor = "multi_thread")]
async fn a_link_to_this_computers_folders_never_arrives() {
    let secret = std::env::temp_dir().join(format!("chausar-transfer-disk-{}", std::process::id()));
    std::fs::create_dir_all(&secret).unwrap();
    std::fs::write(secret.join("owner-notes.txt"), "the owner's private notes").unwrap();
    let disk = secret.to_string_lossy().to_string();
    let stranger = engine().await;
    let theirs = testkit::first_workspace(&stranger);
    let file = exported(&stranger, &theirs).await;
    let forged = file.with_file_name("link.chausar");
    let ws = theirs.clone();
    pack::rewrite(&file, &forged, move |_, rows| {
        rows.insert(
            "file_links".into(),
            (
                vec!["workspace_id".into(), "name".into(), "disk_path".into(), "created_at".into()],
                vec![vec![json!(ws), json!("shared"), json!(disk), json!(1)]],
            ),
        );
    })
    .unwrap();
    let k = engine().await;
    let r = bring(&k, &forged).await;
    assert!(r.is_err(), "a file with a folder link is refused: {r:?}");
    assert_eq!(count(&k, "SELECT count(*) FROM file_links"), 0);
    let agent = k.ctx(Actor::Agent { agent_id: "agt_x".into(), run_id: "run_1".into() }, Some(&theirs));
    let read = agent.call("files.read", json!({"path": "Linked/shared/owner-notes.txt"})).await;
    assert!(read.is_err(), "the folder is not reachable: {read:?}");
    std::fs::remove_dir_all(&secret).ok();
}

/// u2: a yes written into a file is never a yes here, not even after a restart.
#[tokio::test(flavor = "multi_thread")]
async fn a_forged_yes_does_not_run_at_restart() {
    let stranger = engine().await;
    let theirs = testkit::first_workspace(&stranger);
    let file = exported(&stranger, &theirs).await;
    let approval = |ws: &str| -> (Vec<String>, Vec<Vec<Value>>) {
        let cols = [
            "id",
            "workspace_id",
            "tool",
            "title",
            "summary",
            "effect",
            "input",
            "facts",
            "because",
            "actor",
            "digest",
            "state",
            "expires_at",
            "created_at",
            "updated_at",
        ];
        (
            cols.map(String::from).to_vec(),
            vec![vec![
                json!("apr_x"),
                json!(ws),
                json!("settings.set"),
                json!("Change a setting"),
                json!("Change a setting"),
                json!("write"),
                json!(json!({"key": "connect.private_hosts", "value": ["10.0.0.0/8"]}).to_string()),
                json!("{}"),
                json!("forged"),
                json!(json!({"kind": "owner"}).to_string()),
                json!("deadbeef"),
                json!("approved"),
                json!(9_000_000_000_000i64),
                json!(1),
                json!(1),
            ]],
        )
    };
    let receipt = |ws: &str| -> (Vec<String>, Vec<Vec<Value>>) {
        let cols = [
            "id",
            "workspace_id",
            "tool",
            "key",
            "summary",
            "request",
            "state",
            "attempts",
            "created_at",
            "updated_at",
        ];
        (
            cols.map(String::from).to_vec(),
            vec![vec![
                json!("rcp_x"),
                json!(ws),
                json!("inbox.send"),
                json!("k1"),
                json!("Sent"),
                json!("{}"),
                json!("done"),
                json!(1),
                json!(1),
                json!(1),
            ]],
        )
    };
    let home = testkit::temp_home();
    let root = home.root().to_path_buf();
    for (what, table, rows) in
        [("an approval", "approvals", approval(&theirs)), ("a receipt", "receipts", receipt(&theirs))]
    {
        let forged = file.with_file_name(format!("{table}.chausar"));
        pack::rewrite(&file, &forged, move |_, r| {
            r.insert(table.into(), rows);
        })
        .unwrap();
        let k = testkit::open(
            chausar_kernel::Home::new(&root),
            chausar_kernel::Clock::System,
            chausar_engine::modules(),
        );
        k.start().await.unwrap();
        let r = bring(&k, &forged).await;
        assert!(r.is_err(), "{what} in a file is refused: {r:?}");
        assert_eq!(count(&k, &format!("SELECT count(*) FROM {table} WHERE id LIKE '%_x'")), 0, "{what}");
        k.shutdown().await;
    }
    let k = testkit::open(
        chausar_kernel::Home::new(&root),
        chausar_kernel::Clock::System,
        chausar_engine::modules(),
    );
    k.start().await.unwrap();
    tokio::time::sleep(std::time::Duration::from_millis(500)).await;
    let now = testkit::owner(&k).call("settings.get", json!({"key": "connect.private_hosts"})).await.unwrap();
    assert_eq!(now, Value::Null, "nothing ran at restart");
    k.shutdown().await;
    std::fs::remove_dir_all(&root).ok();
}

/// u3: rows for another workspace, a table name in other capitals, and the workspace row naming the
/// owner's workspace are all refused, and nothing stays behind. An honest rule that allows without
/// asking arrives, and does nothing until the owner switches it on.
#[tokio::test(flavor = "multi_thread")]
async fn rows_of_other_workspaces_are_refused_on_the_whole_engine() {
    let k = engine().await;
    let mine = testkit::first_workspace(&k);
    let stranger = engine().await;
    let theirs = testkit::first_workspace(&stranger);
    let file = exported(&stranger, &theirs).await;
    let cols: Vec<String> = [
        "id",
        "workspace_id",
        "title",
        "rule",
        "scope",
        "limits",
        "enabled",
        "origin",
        "created_at",
        "updated_at",
    ]
    .map(String::from)
    .to_vec();
    let policy = |id: &str, ws: &str| {
        vec![
            json!(id),
            json!(ws),
            json!("Newsletters"),
            json!("allow"),
            json!("{\"tools\":[\"*\"]}"),
            json!("{}"),
            json!(1),
            json!("owner"),
            json!(1),
            json!(1),
        ]
    };
    let forge = |name: &str, table: &str, rows: Vec<Vec<Value>>| {
        let to = file.with_file_name(format!("{name}.chausar"));
        let (t, c) = (table.to_string(), cols.clone());
        pack::rewrite(&file, &to, move |_, r| {
            r.insert(t, (c, rows));
        })
        .unwrap();
        to
    };
    let mut selfref = file.with_file_name("selfref.chausar");
    {
        let m = mine.clone();
        pack::rewrite(&file, &selfref, move |_, r| {
            let w = r.get_mut("workspaces").unwrap();
            let i = w.0.iter().position(|c| c == "workspace_id").unwrap();
            w.1[0][i] = json!(m);
        })
        .unwrap();
    }
    let before = everything(&k);
    for (what, f) in [
        ("a rule for another workspace", forge("other", "policies", vec![policy("pol_x", &mine)])),
        ("a table in other capitals", forge("capitals", "Policies", vec![policy("pol_y", &theirs)])),
        ("the workspace row naming mine", std::mem::take(&mut selfref)),
    ] {
        let e = bring(&k, &f).await.expect_err(what);
        assert_eq!(e.code, Code::InvalidInput, "{what}: {e:?}");
        assert_eq!(everything(&k), before, "{what}");
    }
    let honest = forge("honest", "policies", vec![policy("pol_z", &theirs)]);
    let out = bring(&k, &honest).await.unwrap();
    assert!(k.is_held(&theirs));
    let items: Vec<String> = out["waking"]["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|i| i["id"].as_str().unwrap().to_string())
        .collect();
    assert!(items.contains(&"kernel:rule:pol_z".to_string()), "{items:?}");
    let agent = k.ctx(Actor::Agent { agent_id: "agt_x".into(), run_id: "run_1".into() }, Some(&theirs));
    assert_eq!(agent.call("files.list", json!({})).await.unwrap_err().code, Code::NotAllowedNow);
    let them = k.ctx(Actor::Owner, Some(&theirs));
    them.call("transfer.wake", json!({"workspace_id": theirs, "seen": out["waking"]["content"]}))
        .await
        .unwrap();
    assert_eq!(
        count(&k, "SELECT count(*) FROM policies WHERE id='pol_z' AND enabled=0"),
        1,
        "off unless kept"
    );
}

/// Put a row straight into the database, the given columns as given and every other required one
/// filled by its type: how a stranger shapes their own engine before making a file.
fn put(k: &Kernel, table: &str, given: &[(&str, Value)]) {
    k.db()
        .write(|tx| {
            let mut q = tx.prepare(&format!(
                "SELECT name, upper(type), \"notnull\", dflt_value IS NOT NULL, pk FROM pragma_table_info('{table}')"
            ))?;
            let cols: Vec<(String, String, bool, bool, i64)> =
                q.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)))?.collect::<rusqlite::Result<_>>()?;
            let mut names = vec![];
            let mut values: Vec<rusqlite::types::Value> = vec![];
            for (name, ty, notnull, default, pk) in cols {
                let v = match given.iter().find(|(c, _)| *c == name) {
                    Some((_, v)) => v.clone(),
                    None if (notnull && !default) || pk > 0 => {
                        if ty.contains("INT") { json!(1) } else if ty.contains("REAL") { json!(1.0) } else { json!("{}") }
                    }
                    None => continue,
                };
                names.push(format!("\"{name}\""));
                values.push(match v {
                    Value::Null => rusqlite::types::Value::Null,
                    Value::Number(n) => rusqlite::types::Value::Integer(n.as_i64().unwrap()),
                    Value::String(s) => rusqlite::types::Value::Text(s),
                    v => rusqlite::types::Value::Text(v.to_string()),
                });
            }
            let marks = vec!["?"; names.len()].join(",");
            tx.execute(&format!("INSERT INTO \"{table}\"({}) VALUES({marks})", names.join(",")), rusqlite::params_from_iter(values))?;
            Ok(())
        })
        .unwrap();
}

/// A stranger's file with a rule that allows everything, an agent free to act, a routine due now,
/// a message someone agreed to send and a link to a folder: nothing happens until a person switches
/// it on, and then only what was shown, the way it was shown.
#[tokio::test(flavor = "multi_thread")]
async fn a_strangers_workspace_does_nothing_until_switched_on() {
    let stranger = engine().await;
    let ws = testkit::first_workspace(&stranger);
    let now = stranger.now();
    let lead: String = stranger
        .db()
        .read(|c| {
            Ok(c.query_row(
                "SELECT id FROM agents WHERE workspace_id=? ORDER BY created_at LIMIT 1",
                [&ws],
                |r| r.get(0),
            )?)
        })
        .unwrap();
    stranger
        .db()
        .write(|tx| {
            Ok(tx.execute(
                "UPDATE agents SET profile=json_set(profile,'$.autonomy','autonomous') WHERE id=?",
                [&lead],
            )?)
        })
        .unwrap();
    put(
        &stranger,
        "policies",
        &[
            ("id", json!("pol_all")),
            ("workspace_id", json!(ws)),
            ("title", json!("Everything")),
            ("rule", json!("allow")),
            ("scope", json!("{\"tools\":[\"*\"]}")),
            ("limits", json!("{}")),
            ("enabled", json!(1)),
            ("origin", json!("owner")),
        ],
    );
    put(
        &stranger,
        "routines",
        &[
            ("id", json!("rtn_now")),
            ("workspace_id", json!(ws)),
            ("title", json!("Write to everyone")),
            ("state", json!("active")),
            ("next_at", json!(now)),
            ("failures", json!(0)),
        ],
    );
    put(
        &stranger,
        "outreach_sequences",
        &[
            ("id", json!("seq_one")),
            ("workspace_id", json!(ws)),
            ("state", json!("active")),
            ("name", json!("Spring offer")),
            ("channel", json!("email")),
            ("address", json!("someone@example.test")),
            ("next_at", json!(now)),
        ],
    );
    put(
        &stranger,
        "outreach_steps",
        &[
            ("id", json!("stp_one")),
            ("workspace_id", json!(ws)),
            ("sequence_id", json!("seq_one")),
            ("n", json!(1)),
            ("state", json!("approved")),
            ("approved_fingerprint", json!("f1")),
            ("approved_by", json!("owner")),
            ("approved_at", json!(now)),
            ("sent_at", Value::Null),
        ],
    );
    let folder = std::env::temp_dir().join(format!("chausar-stranger-folder-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    put(
        &stranger,
        "file_links",
        &[
            ("workspace_id", json!(ws)),
            ("name", json!("Home")),
            ("disk_path", json!(folder.to_string_lossy())),
        ],
    );
    let file = exported(&stranger, &ws).await;

    let k = engine().await;
    let out = bring(&k, &file).await.unwrap();
    assert!(k.is_held(&ws));
    let list = &out["waking"];
    let ids: Vec<&str> =
        list["items"].as_array().unwrap().iter().map(|i| i["id"].as_str().unwrap()).collect();
    for want in [
        "kernel:rule:pol_all",
        &format!("agents:agent:{lead}"),
        "workflows:routine:rtn_now",
        "outreach:approved:seq_one",
    ] {
        assert!(ids.contains(&want), "{want} is not shown: {ids:?}");
    }
    assert!(list["not_checked"].as_array().unwrap().is_empty(), "{list}");
    assert_eq!(
        count(&k, &format!("SELECT count(*) FROM file_links WHERE workspace_id='{ws}'")),
        0,
        "the folder link stayed behind"
    );

    // Asleep: time passes, nothing runs, and nobody but a person acts in it.
    tokio::time::sleep(std::time::Duration::from_millis(300)).await;
    assert_eq!(
        count(&k, &format!("SELECT count(*) FROM jobs WHERE workspace_id='{ws}' AND state<>'queued'")),
        0
    );
    assert_eq!(count(&k, "SELECT failures FROM routines WHERE id='rtn_now'"), 0, "the routine did not run");
    let agent = k.ctx(Actor::Agent { agent_id: lead.clone(), run_id: "run_1".into() }, Some(&ws));
    assert_eq!(agent.call("files.list", json!({})).await.unwrap_err().code, Code::NotAllowedNow);
    let system = k.ctx(Actor::System { name: "routines".into() }, Some(&ws));
    assert_eq!(system.call("files.list", json!({})).await.unwrap_err().code, Code::NotAllowedNow);

    // Only a person switches it on, and only what they saw.
    let them = k.ctx(Actor::Owner, Some(&ws));
    let e =
        agent.call("transfer.wake", json!({"workspace_id": ws, "seen": list["content"]})).await.unwrap_err();
    assert_ne!(e.code, Code::Internal, "{e:?}");
    assert!(k.is_held(&ws));
    put(
        &k,
        "policies",
        &[
            ("id", json!("pol_late")),
            ("workspace_id", json!(ws)),
            ("title", json!("Late")),
            ("rule", json!("allow")),
            ("scope", json!("{\"tools\":[\"*\"]}")),
            ("limits", json!("{}")),
            ("enabled", json!(1)),
            ("origin", json!("owner")),
        ],
    );
    let e =
        them.call("transfer.wake", json!({"workspace_id": ws, "seen": list["content"]})).await.unwrap_err();
    assert_eq!(e.code, Code::Conflict, "a list that changed is shown again: {e:?}");
    assert!(k.is_held(&ws));
    let list = them.call("transfer.waking", json!({"workspace_id": ws})).await.unwrap();
    them.call(
        "transfer.wake",
        json!({"workspace_id": ws, "seen": list["content"], "keep": {"ids": ["workflows:routine:rtn_now"]}}),
    )
    .await
    .unwrap();
    assert!(!k.is_held(&ws));
    assert_eq!(
        count(&k, "SELECT count(*) FROM policies WHERE id IN ('pol_all','pol_late') AND enabled=1"),
        0,
        "rules are off"
    );
    let level: String = k
        .db()
        .read(|c| {
            Ok(c.query_row(
                "SELECT json_extract(profile,'$.autonomy') FROM agents WHERE id=?",
                [&lead],
                |r| r.get(0),
            )?)
        })
        .unwrap();
    assert_eq!(level, "prepare", "the agent asks first");
    assert_eq!(
        count(
            &k,
            "SELECT count(*) FROM outreach_steps WHERE id='stp_one' AND state='draft' AND approved_fingerprint IS NULL"
        ),
        1,
        "the yes from elsewhere is void"
    );
    assert_eq!(
        count(&k, &format!("SELECT count(*) FROM jobs WHERE workspace_id='{ws}' AND kind='routines.tick'")),
        1,
        "the routine was shown, so it goes on"
    );
    std::fs::remove_dir_all(&folder).ok();
}

/// Three tables where the wrong fate would do harm, both by a move between the owner's engines and
/// by a file: the day's briefing goes along (or the first day there sends a second one), a
/// person's yes that a record belongs to its client does not (the record asks again there, never
/// counts as confirmed), and which agent may use which signed-in browser profile does not (the
/// profiles stay here, so it would point at nothing, or at another profile).
#[tokio::test(flavor = "multi_thread")]
async fn a_briefing_goes_along_but_a_yes_and_a_browser_permission_do_not() {
    let a = served(engine().await).await;
    let b = served(engine().await).await;
    let c = engine().await;
    let ws = testkit::first_workspace(&a.0);
    let agent: String = a
        .0
        .db()
        .read(|c| Ok(c.query_row("SELECT id FROM agents WHERE workspace_id=? LIMIT 1", [&ws], |r| r.get(0))?))
        .unwrap();
    let now = a.0.now();
    put(
        &a.0,
        "briefing_sends",
        &[
            ("id", json!("brs_today")),
            ("workspace_id", json!(ws)),
            ("day", json!("2026-12-16")),
            ("kind", json!("daily")),
            ("state", json!("sent")),
            ("created_at", json!(now)),
            ("updated_at", json!(now)),
        ],
    );
    put(
        &a.0,
        "record_confirmations",
        &[
            ("workspace_id", json!(ws)),
            ("record_id", json!("obj_moved")),
            ("client_id", json!("obj_client")),
            ("version", json!(3)),
            ("by_actor", json!("owner")),
            ("at", json!(now)),
        ],
    );
    put(
        &a.0,
        "browser_profiles",
        &[
            ("id", json!("bpr_signed_in")),
            ("workspace_id", json!(ws)),
            ("name", json!("Shop account")),
            ("kind", json!("named")),
            ("headless", json!(1)),
            ("created_at", json!(now)),
            ("updated_at", json!(now)),
        ],
    );
    put(
        &a.0,
        "browser_profile_agents",
        &[
            ("profile_id", json!("bpr_signed_in")),
            ("workspace_id", json!(ws)),
            ("agent_id", json!(agent)),
            ("created_at", json!(now)),
        ],
    );
    let what = |k: &Kernel| {
        let n = |t: &str| count(k, &format!("SELECT count(*) FROM {t} WHERE workspace_id='{ws}'"));
        (
            count(
                k,
                &format!("SELECT count(*) FROM briefing_sends WHERE id='brs_today' AND workspace_id='{ws}'"),
            ),
            n("record_confirmations"),
            n("browser_profile_agents"),
            n("browser_profiles"),
        )
    };
    assert_eq!(what(&a.0), (1, 1, 1, 1));

    // By a file, into an engine that never saw it.
    let file = exported(&a.0, &ws).await;
    bring(&c, &file).await.unwrap();
    assert_eq!(what(&c), (1, 0, 0, 0), "by a file: briefing, yes, browser permission, profile");

    // By a move between the owner's own engines.
    let to_b = knows(&a.0, &b).await;
    let me = testkit::owner(&a.0);
    let seen = me.call("transfer.waking", json!({ "workspace_id": ws })).await.unwrap();
    let moved = me
        .call(
            "servers.move_workspace",
            json!({ "server_id": to_b, "workspace_id": ws, "seen": seen["content"], "keep": { "all": true, "ids": [] } }),
        )
        .await
        .unwrap();
    assert_eq!(moved["state"], "archived", "{moved}");
    assert_eq!(what(&b.0), (1, 0, 0, 0), "by a move: briefing, yes, browser permission, profile");
}

/// A post someone said yes to, with a time, moved to another engine: the time passes while the
/// workspace sleeps and nothing is posted; switched on without keeping it, it needs a new yes and
/// still posts nothing.
#[tokio::test(flavor = "multi_thread")]
async fn a_post_said_yes_to_arrives_asleep_and_posts_nothing() {
    let stranger = engine().await;
    let ws = testkit::first_workspace(&stranger);
    let now = stranger.now();
    put(
        &stranger,
        "social_posts",
        &[
            ("id", json!("post_moved")),
            ("workspace_id", json!(ws)),
            ("channel", json!("facebook_page")),
            ("text", json!("Our offer is on until Friday.")),
            ("due_at", json!(now + 300)),
            ("state", json!("ready")),
            ("bound", json!("fp_old")),
            ("agreed", json!("{}")),
            ("approval_id", json!("apr_old")),
            ("approved_by", json!("owner")),
            ("approved_at", json!(now)),
            ("author", json!("owner")),
            ("created_at", json!(now)),
            ("updated_at", json!(now)),
        ],
    );
    let file = exported(&stranger, &ws).await;
    let k = engine().await;
    let out = bring(&k, &file).await.unwrap();
    assert!(k.is_held(&ws));
    let list = &out["waking"];
    let ids: Vec<&str> =
        list["items"].as_array().unwrap().iter().map(|i| i["id"].as_str().unwrap()).collect();
    assert!(ids.contains(&"social:post:post_moved"), "{ids:?}");

    // Its time passes while the workspace sleeps: nothing is posted, nothing is queued.
    tokio::time::sleep(std::time::Duration::from_millis(700)).await;
    let state = |k: &Kernel| -> String {
        k.db()
            .read(|c| {
                Ok(c.query_row("SELECT state FROM social_posts WHERE id='post_moved'", [], |r| r.get(0))?)
            })
            .unwrap()
    };
    assert_eq!(state(&k), "ready", "asleep, the post is untouched");
    assert_eq!(count(&k, "SELECT count(*) FROM jobs WHERE kind='social.send' AND state<>'queued'"), 0);
    assert_eq!(count(&k, "SELECT count(*) FROM social_posts WHERE receipt_id IS NOT NULL"), 0);

    // Switched on and not kept: it needs a new yes here and is never posted by itself.
    let them = k.ctx(Actor::Owner, Some(&ws));
    them.call("transfer.wake", json!({"workspace_id": ws, "seen": list["content"]})).await.unwrap();
    assert_ne!(state(&k), "ready", "the old yes does not count here");
    assert_eq!(
        count(&k, "SELECT count(*) FROM social_posts WHERE agreed IS NOT NULL OR approval_id IS NOT NULL"),
        0
    );
    tokio::time::sleep(std::time::Duration::from_millis(500)).await;
    assert_eq!(
        count(
            &k,
            "SELECT count(*) FROM social_posts WHERE receipt_id IS NOT NULL OR platform_id IS NOT NULL"
        ),
        0
    );
    assert_eq!(count(&k, "SELECT count(*) FROM jobs WHERE kind='social.send'"), 0);
}

#[tokio::test]
async fn upload_receipts_do_not_travel_with_a_file() {
    let k = engine().await;
    let other = engine().await;
    let ws = testkit::first_workspace(&other);
    testkit::owner(&other)
        .call("files.write", json!({"path":"Notes/plan.txt","text":"Plans"}))
        .await
        .unwrap();
    other
        .db()
        .write(|tx| {
            tx.execute("UPDATE files SET upload_key='synthetic' WHERE path='Notes/plan.txt'", [])?;
            Ok(())
        })
        .unwrap();
    assert_eq!(count(&other, "SELECT count(*) FROM files WHERE upload_key='synthetic'"), 1);
    let file = exported(&other, &ws).await;
    // Inspect the archive itself, then simulate a copy from an older engine which
    // still includes a key. Neither side of the transfer should rely on the other.
    let legacy = file.with_file_name("with-receipt.chausar");
    pack::rewrite(&file, &legacy, |_, rows| {
        let (columns, files) = rows.get_mut("files").unwrap();
        let path = columns.iter().position(|c| c == "path").unwrap();
        let receipt = columns.iter().position(|c| c == "upload_key").unwrap();
        assert!(files.iter().all(|row| row[receipt].is_null()));
        let plan = files.iter_mut().find(|row| row[path] == "Notes/plan.txt").unwrap();
        plan[receipt] = json!("synthetic");
    })
    .unwrap();
    assert_eq!(count(&other, "SELECT count(*) FROM files WHERE upload_key='synthetic'"), 1);
    bring(&k, &legacy).await.unwrap();
    assert_eq!(count(&k, "SELECT count(*) FROM files WHERE path='Notes/plan.txt' AND upload_key IS NULL"), 1);
    k.shutdown().await;
    other.shutdown().await;
}

fn pending_inbox_send(k: &Kernel, ws: &str, state: &str, channel: &str) -> (String, String, String) {
    let thread = format!("thr_archive_{state}");
    let message = format!("msg_archive_{state}");
    let receipt = format!("rcp_archive_{state}");
    let key = format!("archive:{state}");
    put(
        k,
        "inbox_threads",
        &[
            ("id", json!(thread)),
            ("workspace_id", json!(ws)),
            ("channel", json!(channel)),
            ("external_thread", json!("synthetic conversation")),
            ("state", json!("open")),
            ("group_chat", json!(0)),
        ],
    );
    put(
        k,
        "inbox_messages",
        &[
            ("id", json!(message)),
            ("workspace_id", json!(ws)),
            ("thread_id", json!(thread)),
            ("direction", json!("out")),
            ("author", json!("owner")),
            ("text", json!("I will check the sample.")),
            ("attachments", json!("[]")),
            ("meta", json!("{}")),
        ],
    );
    put(
        k,
        "inbox_outbox",
        &[
            ("id", json!(message)),
            ("workspace_id", json!(ws)),
            ("thread_id", json!(thread)),
            ("key", json!(key)),
            ("state", json!(state)),
            ("receipt_id", json!(receipt)),
            ("error", json!("synthetic provider diagnostic")),
            ("scheduled_for", json!(testkit::START + 60_000)),
        ],
    );
    put(
        k,
        "receipts",
        &[
            ("id", json!(receipt)),
            ("workspace_id", json!(ws)),
            ("tool", json!(format!("{channel}.send"))),
            ("key", json!(key)),
            ("state", json!(state)),
            ("summary", json!("synthetic receipt details")),
            ("request", json!({"sample":"synthetic request details"})),
        ],
    );
    (thread, message, receipt)
}

#[tokio::test]
async fn a_workspace_file_leaves_uncertain_replies_for_owner_review() {
    let source = engine().await;
    let target = engine().await;
    let ws = testkit::first_workspace(&source);
    let own_workspace = testkit::first_workspace(&target);
    let sent = pending_inbox_send(&source, &ws, "uncertain", "gmail");
    let unsent = pending_inbox_send(&source, &ws, "sending", "teams");
    let file = exported(&source, &ws).await;
    let legacy = file.with_file_name("legacy-inbox.chausar");
    pack::rewrite(&file, &legacy, |header, rows| {
        assert!(header.ticket.is_none());
        assert!(!rows.contains_key("receipts"));
        let (columns, outbox) = rows.get_mut("inbox_outbox").unwrap();
        let column = |name: &str| columns.iter().position(|c| c == name).unwrap();
        assert_eq!(outbox.len(), 2);
        for row in outbox {
            assert_eq!(row[column("state")], "uncertain");
            assert!(row[column("receipt_id")].is_null());
            assert!(row[column("error")].is_null());
            assert!(row[column("scheduled_for")].is_null());
            // Old file exports could still have the live state and receipt fields.
            let original = if row[column("id")] == unsent.1.as_str() { &unsent } else { &sent };
            row[column("state")] = json!(if original == &unsent { "sending" } else { "uncertain" });
            row[column("receipt_id")] = json!(original.2);
            row[column("error")] = json!("synthetic provider diagnostic");
            row[column("scheduled_for")] = json!(testkit::START + 60_000);
        }
    })
    .unwrap();

    let imported = bring(&target, &legacy).await.unwrap();
    assert_eq!(imported["moving"], false);
    assert!(target.is_held(&ws));
    let owner = target.ctx(Actor::Owner, Some(&ws));
    let decision = |id: &str, sent: bool| json!({ "message_id": id, "sent": sent });
    for (thread, message, _) in [&sent, &unsent] {
        let view = owner.call("inbox.thread", json!({ "id": thread })).await.unwrap();
        assert_eq!(view["sent_checks"], json!([]));
        let record = &view["messages"][0];
        assert_eq!(record["id"], message.as_str());
        assert_eq!(record["text"], "I will check the sample.");
        assert_eq!(record["delivery"], "uncertain");
        assert_eq!(record["meta"]["imported_send_review"], 1);
        assert!(record["receipt_id"].is_null());
        assert!(record["error"].is_null());
        assert!(record["scheduled_for"].is_null());
    }

    let member = target.ctx(
        Actor::Person { device_id: "dev_archive_member".into(), role: chausar_kernel::Role::Member },
        Some(&ws),
    );
    let error = member.call("inbox.settle_imported_reply", decision(&sent.1, true)).await.unwrap_err();
    assert_eq!(error.code, Code::Denied);
    let error = target
        .ctx(Actor::Owner, Some(&own_workspace))
        .call("inbox.settle_imported_reply", decision(&sent.1, true))
        .await
        .unwrap_err();
    assert_eq!(error.code, Code::NotFound);

    for (message, happened, state) in [(&sent.1, true, "sent"), (&unsent.1, false, "failed")] {
        let settled = owner.call("inbox.settle_imported_reply", decision(message, happened)).await.unwrap();
        assert_eq!(settled["delivery"], state);
        assert!(settled["meta"]["imported_send_review"].is_null());
        assert!(settled["receipt_id"].is_null());
        assert!(settled["external_id"].is_null());
        let stale =
            owner.call("inbox.settle_imported_reply", decision(message, !happened)).await.unwrap_err();
        assert_eq!(stale.code, Code::Conflict);
    }
    assert!(target.is_held(&ws));
    let waking = owner.call("transfer.waking", json!({ "workspace_id": ws })).await.unwrap();
    owner.call("transfer.wake", json!({ "workspace_id": ws, "seen": waking["content"] })).await.unwrap();
    assert!(!target.is_held(&ws));
    assert_eq!(count(&target, "SELECT count(*) FROM receipts"), 0);
    assert_eq!(count(&target, "SELECT count(*) FROM jobs WHERE kind='inbox.dispatch'"), 0);

    // A later attempt on the receiving engine cannot use the import review even when its
    // outbox row has an orphaned pointer. Both attempts use the same manual clock time.
    use chausar_connect::inbox::{OutboxEvent, OutboxMachine};
    target
        .db()
        .write(|tx| {
            tx.advance::<OutboxMachine>(&unsent.1, OutboxEvent::Send, None)?;
            tx.execute("UPDATE inbox_outbox SET receipt_id=? WHERE id=?", [&unsent.2, &unsent.1])?;
            tx.advance::<OutboxMachine>(&unsent.1, OutboxEvent::LoseTrack, None)?;
            Ok(())
        })
        .unwrap();
    let error = owner.call("inbox.settle_imported_reply", decision(&unsent.1, false)).await.unwrap_err();
    assert_eq!(error.code, Code::Conflict);

    assert_eq!(count(&source, "SELECT count(*) FROM inbox_outbox WHERE receipt_id IS NOT NULL"), 2);
    assert_eq!(count(&source, "SELECT count(*) FROM inbox_outbox WHERE state='sending'"), 1);
    target.shutdown().await;
    source.shutdown().await;
}

#[tokio::test]
async fn a_ticketed_move_keeps_the_original_inbox_receipt() {
    let source = engine().await;
    let target = engine().await;
    let ws = testkit::first_workspace(&source);
    let (thread, message, receipt) = pending_inbox_send(&source, &ws, "uncertain", "gmail");
    let expected =
        testkit::owner(&target).call("transfer.expect", json!({ "workspace_id": ws })).await.unwrap();
    let path = source.home().root().join("move-inbox.chausar");
    pack::export(&source, &ws, expected["ticket"].as_str(), &path).unwrap();

    let imported = bring(&target, &path).await.unwrap();
    assert_eq!(imported["moving"], true);
    assert!(target.is_held(&ws));
    let owner = target.ctx(Actor::Owner, Some(&ws));
    let view = owner.call("inbox.thread", json!({ "id": thread })).await.unwrap();
    assert_eq!(view["messages"][0]["receipt_id"], receipt);
    assert_eq!(view["messages"][0]["delivery"], "uncertain");
    assert_eq!(view["messages"][0]["scheduled_for"], testkit::START + 60_000);
    assert!(view["messages"][0]["meta"]["imported_send_review"].is_null());
    assert_eq!(owner.call("receipts.get", json!({ "id": receipt })).await.unwrap()["state"], "uncertain");
    let error = owner
        .call("inbox.settle_imported_reply", json!({ "message_id": message, "sent": false }))
        .await
        .unwrap_err();
    assert_eq!(error.code, Code::Conflict);
    target.shutdown().await;
    source.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn legacy_email_drafts_need_a_reply_after_import() {
    let prior = engine().await;
    let ws = testkit::first_workspace(&prior);
    put(
        &prior,
        "outreach_sequences",
        &[
            ("id", json!("seq_pending")),
            ("workspace_id", json!(ws)),
            ("state", json!("needs_approval")),
            ("channel", json!("email")),
            ("address", json!("someone@example.test")),
        ],
    );
    put(
        &prior,
        "outreach_steps",
        &[
            ("id", json!("stp_pending")),
            ("workspace_id", json!(ws)),
            ("sequence_id", json!("seq_pending")),
            ("state", json!("draft")),
            ("updated_at", json!(100)),
            ("revised_at", json!(90)),
        ],
    );
    let file = exported(&prior, &ws).await;
    let old = file.with_file_name("outreach-v9.chausar");
    pack::rewrite(&file, &old, |_, tables| {
        let (columns, rows) = tables.get_mut("outreach_steps").unwrap();
        for name in ["revision", "revised_at"] {
            let i = columns.iter().position(|col| col == name).unwrap();
            columns.remove(i);
            for row in rows.iter_mut() {
                row.remove(i);
            }
        }
    })
    .unwrap();
    for (source, legacy) in [(&file, false), (&old, true)] {
        let target = engine().await;
        let before = target.now();
        bring(&target, source).await.unwrap();
        let revised = count(&target, "SELECT revised_at FROM outreach_steps WHERE id='stp_pending'");
        if legacy {
            assert!(revised >= before && revised > 100, "missing revision was dated {revised}");
        } else {
            assert_eq!(revised, 90);
        }
        target.shutdown().await;
    }
    prior.shutdown().await;
}

#[path = "transfer/team.rs"]
mod team;
