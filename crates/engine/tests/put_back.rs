//! A full home put back from an older copy, with every module present: what was decided after the
//! copy is there as it was decided, and nothing else the copy had is missing (`mark`). And every
//! table that guards itself with triggers, or that other tables point at, is handled on purpose.

mod common;

use chausar_kernel::mark::{self, CARRIED, NEWEST, ONLY_GROWS, STILL, WITH_CHILDREN};
use chausar_kernel::rusqlite::{self, Connection, types::ValueRef};
use chausar_kernel::{Clock, Home, Kernel, testkit};
use common::*;
use serde_json::json;
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

fn open(home: &Path) -> Kernel {
    testkit::open(Home::new(home), Clock::System, chausar_engine::modules())
}
fn copy_home(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for e in std::fs::read_dir(from).unwrap().flatten() {
        let name = e.file_name();
        if name.to_string_lossy().starts_with("chausar.sqlite") {
            continue;
        }
        if e.path().is_dir() {
            copy_home(&e.path(), &to.join(&name));
        } else {
            std::fs::copy(e.path(), to.join(&name)).unwrap();
        }
    }
}
fn cell(v: ValueRef) -> String {
    match v {
        ValueRef::Null => "null".into(),
        ValueRef::Integer(i) => i.to_string(),
        ValueRef::Real(r) => r.to_string(),
        ValueRef::Text(t) => format!("{:?}", String::from_utf8_lossy(t)),
        ValueRef::Blob(b) => format!("blob:{}", b.len()),
    }
}
fn tables(c: &Connection) -> Vec<String> {
    let mut q = c
        .prepare("SELECT name FROM sqlite_master WHERE type='table' AND name NOT LIKE 'sqlite_%' AND sql NOT LIKE 'CREATE VIRTUAL%' AND name NOT LIKE '%_fts%'")
        .unwrap();
    q.query_map([], |r| r.get(0)).unwrap().collect::<rusqlite::Result<_>>().unwrap()
}
/// Every row of every table, each as one line.
fn everything(k: &Kernel) -> BTreeMap<String, BTreeSet<String>> {
    k.db()
        .read(|c| {
            let mut out = BTreeMap::new();
            for t in tables(c) {
                let mut q = c.prepare(&format!("SELECT * FROM \"{t}\""))?;
                let n = q.column_count();
                let rows = q
                    .query_map([], |r| {
                        Ok((0..n).map(|i| cell(r.get_ref(i).unwrap())).collect::<Vec<_>>().join("|"))
                    })?
                    .collect::<rusqlite::Result<BTreeSet<_>>>()?;
                out.insert(t, rows);
            }
            Ok(out)
        })
        .unwrap()
}
fn pk(c: &Connection, t: &str) -> Vec<(String, String)> {
    let mut q = c
        .prepare(&format!("SELECT name, type FROM pragma_table_info('{t}') WHERE pk>0 ORDER BY pk"))
        .unwrap();
    q.query_map([], |r| Ok((r.get(0)?, r.get(1)?))).unwrap().collect::<rusqlite::Result<_>>().unwrap()
}

/// After the copy: something decided in each carried table that has rows. A row added beside one
/// that is there, and, where there are two or more, one removed. Returns what was decided.
fn decide_later(k: &Kernel) -> BTreeMap<&'static str, Vec<&'static str>> {
    let mut done: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
    k.db()
        .write(|tx| {
            for t in CARRIED {
                let c: &Connection = tx;
                if !tables(c).iter().any(|x| x == t) {
                    continue;
                }
                let n: i64 = c.query_row(&format!("SELECT count(*) FROM \"{t}\""), [], |r| r.get(0))?;
                if n == 0 {
                    continue;
                }
                let key = pk(c, t);
                if !key.is_empty() {
                    let sets: Vec<String> = key
                        .iter()
                        .map(|(k, ty)| {
                            if ty.eq_ignore_ascii_case("INTEGER") && k != "workspace_id" {
                                format!("\"{k}\"=(SELECT max(\"{k}\")+1 FROM \"{t}\")")
                            } else {
                                format!("\"{k}\"=\"{k}\"||'_later'")
                            }
                        })
                        .collect();
                    let cols: Vec<String> = {
                        let mut q = c.prepare(&format!("SELECT name FROM pragma_table_info('{t}')"))?;
                        q.query_map([], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?
                    };
                    let pick = cols
                        .iter()
                        .map(|x| match sets.iter().find(|s| s.starts_with(&format!("\"{x}\"="))) {
                            // The workspace stays the same; other parts of the key, and what must
                            // be unique, are made new.
                            _ if x == "workspace_id" => format!("\"{x}\""),
                            Some(s) => s.split_once('=').unwrap().1.to_string(),
                            None if ["id", "hash", "token_hash", "match_key"].contains(&x.as_str()) => {
                                format!("\"{x}\"||'_later'")
                            }
                            None => format!("\"{x}\""),
                        })
                        .collect::<Vec<_>>()
                        .join(",");
                    let list = cols.iter().map(|x| format!("\"{x}\"")).collect::<Vec<_>>().join(",");
                    let sql = format!("INSERT INTO \"{t}\"({list}) SELECT {pick} FROM \"{t}\" LIMIT 1");
                    if tx.execute_batch("SAVEPOINT d").is_ok() && tx.execute(&sql, []).is_ok() {
                        tx.execute_batch("RELEASE d")?;
                        done.entry(t).or_default().push("added");
                    } else {
                        tx.execute_batch("ROLLBACK TO d; RELEASE d")?;
                    }
                }
                if n >= 2 && !ONLY_GROWS.contains(t) && !key.is_empty() && !key.iter().any(|(k, _)| k == "workspace_id") {
                    let k0 = &key[0].0;
                    tx.execute_batch("SAVEPOINT d")?;
                    let gone = format!(
                        "DELETE FROM \"{t}\" WHERE \"{k0}\"=(SELECT \"{k0}\" FROM \"{t}\" ORDER BY \"{k0}\" LIMIT 1)"
                    );
                    if tx.execute(&gone, []).is_ok() {
                        tx.execute_batch("RELEASE d")?;
                        done.entry(t).or_default().push("removed");
                    } else {
                        tx.execute_batch("ROLLBACK TO d; RELEASE d")?;
                    }
                }
            }
            Ok(())
        })
        .unwrap();
    done
}

/// Rows in the carried tables that no module operation in `person` writes.
fn seed(k: &Kernel, ws: &str) {
    k.db()
        .write(|tx| {
            for (sql, n) in [
                ("INSERT INTO policies(id,workspace_id,title,rule,scope,limits,enabled,origin,created_at,updated_at) VALUES('pol_s{n}',?1,'Send {n}','allow','{{}}','{{\"per_day\":50}}',1,'owner',1,1)", 2),
                ("INSERT INTO policy_uses(policy_id,at) VALUES('pol_s1',{n})", 2),
                ("INSERT INTO forgotten_addresses(workspace_id,hash,at) VALUES(?1,'forgot{n}',1)", 2),
                ("INSERT INTO suppressions(workspace_id,hash,kind,reason,at) VALUES(?1,'sup{n}','email','asked',1)", 2),
                ("INSERT INTO money_series(workspace_id,series,period,last) VALUES(?1,'INV{n}','2026-27',3)", 2),
                ("INSERT INTO outreach_suppressions(id,workspace_id,kind,value,match_key,reason,added_by,created_at) VALUES('osp{n}',?1,'email','x{n}@example.test','x{n}@example.test','asked','owner',1)", 2),
                ("INSERT INTO devices(id,name,role,token_hash,created_at) VALUES('dev{n}','Phone {n}','owner','th{n}',1)", 2),
                ("INSERT INTO careers_access(workspace_id,agent_id,mode,at) VALUES(?1,'agt_{n}','read',1)", 2),
            ] {
                for i in 1..=n {
                    let sql = sql.replace("{n}", &i.to_string()).replace("{{", "{").replace("}}", "}");
                    if sql.contains("?1") {
                        tx.execute(&sql, [ws])?;
                    } else {
                        tx.execute(&sql, [])?;
                    }
                }
            }
            Ok(())
        })
        .unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn a_full_home_put_back_keeps_what_was_decided_later_and_loses_nothing() {
    let home = testkit::temp_home().root().to_path_buf();
    let k = open(&home);
    k.start().await.unwrap();
    let ws = testkit::first_workspace(&k);
    let me = testkit::owner(&k);
    mailbox(&k);
    let mut w = Writer { c: &me, failed: vec![] };
    let _ = person(&mut w).await;
    w.w("outreach", "consent.record", json!({ "address": EMAIL, "purpose": "newsletter", "granted": true, "evidence": { "source": "form:footer", "text": "Yes, the monthly letter.", "given_by": "person" } })).await;
    w.w(
        "kernel",
        "permissions.save",
        json!({ "title": "Send freely", "rule": "allow", "scope": {}, "limits": {} }),
    )
    .await;
    seed(&k, &ws);
    let agent = me.call("agents.create", json!({"name":"Nira"})).await.unwrap()["id"].clone();
    let pixels = "6f42daff".repeat(96 * 96);
    let revision =
        me.call("agents.set_portrait", json!({"id":agent,"previous":"","rgba":pixels})).await.unwrap();
    let start = || me.call("connections.start", json!({"connector":"openai"}));
    let removed = start().await.unwrap()["connection_id"].as_str().unwrap().to_owned();
    let kept = me.call("connections.start", json!({"connector":"replicate"})).await.unwrap()["connection_id"]
        .as_str()
        .unwrap()
        .to_owned();
    k.db().write(|tx|{
        for id in [&removed,&kept] {
            tx.execute("INSERT INTO inbox_reply_library (id,workspace_id,account_key,replies,signature) VALUES(?,?,'fixture','[]','A retired signature')",[id,&ws])?;
            tx.execute("INSERT INTO inbox_reply_facts (id,workspace_id,account_key,facts) VALUES(?,?,'fixture','A retired offer')",[id,&ws])?;
        }
        Ok(())
    }).unwrap();
    tokio::time::sleep(std::time::Duration::from_millis(1500)).await;
    let copy = home.parent().unwrap().join(format!("copy-{}.sqlite", chausar_kernel::new_id("c")));
    k.db().backup_to(&copy).unwrap();
    let had = everything(&k);

    // Later: a consent withdrawn through the module, and something decided in every carried table.
    w.w("outreach", "consent.record", json!({ "address": EMAIL, "purpose": "newsletter", "granted": false, "evidence": { "source": "reply", "text": "Please stop.", "given_by": "person" } })).await;
    me.call("connections.remove", json!({"id":removed})).await.unwrap();
    k.db()
        .write(|tx| {
            tx.execute("DELETE FROM inbox_reply_facts WHERE id=?", [&kept])?;
            tx.execute("DELETE FROM inbox_reply_library WHERE id=?", [&kept])?;
            Ok(())
        })
        .unwrap();
    me.call("agents.update", json!({"id":agent,"tools":["files.*"]})).await.unwrap();
    let decided = decide_later(&k);
    // And changed in place: a device revoked, a rule narrowed.
    k.db()
        .write(|tx| {
            tx.execute("UPDATE devices SET revoked_at=5 WHERE id='dev2'", [])?;
            tx.execute("UPDATE policies SET limits='{\"per_day\":2}' WHERE id='pol_s2'", [])?;
            Ok(())
        })
        .unwrap();
    tokio::time::sleep(std::time::Duration::from_millis(800)).await;
    let want = everything(&k);
    k.shutdown().await;
    drop(k);

    // Its own tasks may hold the data a while after it stops, so the home is put back in a new
    // folder: everything as it was, the data file from the copy.
    let back = testkit::temp_home().root().to_path_buf();
    copy_home(&home, &back);
    std::fs::copy(&copy, back.join("chausar.sqlite")).unwrap();
    let k = open(&back);
    let got = everything(&k);
    // An in-place profile update must preserve the portrait that references this agent.
    let owner = testkit::owner(&k);
    let restored = owner.call("agents.get", json!({"id":agent})).await.unwrap();
    assert_eq!(restored["tools"], json!(["files.*"]));
    let restored_pixels =
        owner.call("agents.portrait", json!({"id":agent,"revision":revision})).await.unwrap();
    assert!(restored_pixels.as_str() == Some(pixels.as_str()));
    k.db()
        .read(|db| {
            let count = |t: &str, id: &str| -> rusqlite::Result<i64> {
                db.query_row(&format!("SELECT count(*) FROM {t} WHERE id=?"), [id], |r| r.get(0))
            };
            assert_eq!(count("connections", &removed)?, 0);
            assert_eq!(count("connections", &kept)?, 1);
            assert_eq!(count("inbox_reply_facts", &removed)?, 0);
            assert_eq!(count("inbox_reply_facts", &kept)?, 0);
            assert_eq!(count("inbox_reply_library", &removed)?, 0);
            assert_eq!(count("inbox_reply_library", &kept)?, 0);
            Ok(())
        })
        .unwrap();
    let said = k.db().read(mark::put_back_said).unwrap().expect("noticed");
    assert!(said.not_put_back.is_empty(), "not put back: {:?}", said.not_put_back);
    assert!(k.is_held(&ws));

    let carried: BTreeSet<&str> = CARRIED.iter().copied().collect();
    let mut wrong = vec![];
    for t in &carried {
        if got.get(*t) != want.get(*t) {
            let (g, w) =
                (got.get(*t).cloned().unwrap_or_default(), want.get(*t).cloned().unwrap_or_default());
            wrong.push(format!(
                "{t}: missing {:?}, extra {:?}",
                w.difference(&g).take(2).collect::<Vec<_>>(),
                g.difference(&w).take(2).collect::<Vec<_>>()
            ));
        }
    }
    assert!(wrong.is_empty(), "carried tables differ from what was decided:\n{}", wrong.join("\n"));
    // Everything else the copy had is still there: nothing went along with a carried row.
    let touched: BTreeSet<&str> =
        NEWEST.iter().map(|(t, _, _)| *t).chain(STILL.iter().map(|(t, _)| *t)).collect();
    let mut lost = vec![];
    for (t, rows) in &had {
        if carried.contains(t.as_str())
            || touched.contains(t.as_str())
            || ["settings", "holds"].contains(&t.as_str())
        {
            continue;
        }
        let now = got.get(t).cloned().unwrap_or_default();
        let gone: Vec<_> = rows.difference(&now).take(2).collect();
        if !gone.is_empty() {
            lost.push(format!("{t}: {gone:?}"));
        }
    }
    assert!(lost.is_empty(), "rows of the copy went missing:\n{}", lost.join("\n"));
    let check = testkit::owner(&k)
        .call("consent.check", json!({ "address": EMAIL, "purpose": "newsletter", "channel": "email" }))
        .await
        .unwrap();
    assert_eq!(check["withdrawn"], true, "{check}");
    let filled: Vec<_> = carried.iter().filter(|t| had.get(**t).is_some_and(|r| !r.is_empty())).collect();
    eprintln!("carried tables with rows in the copy: {filled:?}\ndecided later: {decided:?}");
    assert!(decided.len() >= 8, "too little decided later to show anything: {decided:?}");
    k.shutdown().await;
    for h in [&home, &back] {
        let _ = std::fs::remove_dir_all(h);
    }
    let _ = std::fs::remove_file(copy);
}

/// Every table that guards itself with triggers, and every carried table that others point at,
/// is handled on purpose.
#[tokio::test(flavor = "multi_thread")]
async fn guarded_tables_and_parents_are_handled_on_purpose() {
    let k = testkit::kernel(chausar_engine::modules()).await;
    let touched: BTreeSet<&str> = CARRIED
        .iter()
        .copied()
        .chain(NEWEST.iter().map(|(t, _, _)| *t))
        .chain(STILL.iter().map(|(t, _)| *t))
        .collect();
    let (guarded, parents) = k
        .db()
        .read(|c| {
            let mut q = c.prepare("SELECT DISTINCT tbl_name FROM sqlite_master WHERE type='trigger'")?;
            let guarded: BTreeSet<String> =
                q.query_map([], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?;
            let mut parents = BTreeSet::new();
            for t in tables(c) {
                let mut q = c.prepare(&format!("SELECT \"table\" FROM pragma_foreign_key_list('{t}')"))?;
                for p in q.query_map([], |r| r.get::<_, String>(0))? {
                    parents.insert(p?);
                }
            }
            Ok((guarded, parents))
        })
        .unwrap();
    for t in &guarded {
        assert!(
            !touched.contains(t.as_str()) || ONLY_GROWS.contains(&t.as_str()),
            "{t} guards itself with triggers and is put back: list it in ONLY_GROWS, or take it out"
        );
    }
    let want: BTreeSet<&str> = touched.iter().copied().filter(|t| parents.contains(*t)).collect();
    let have: BTreeSet<&str> = WITH_CHILDREN.iter().copied().collect();
    assert_eq!(
        have, want,
        "carried tables that others point at, as WITH_CHILDREN lists them and as they are"
    );
    k.shutdown().await;
}
