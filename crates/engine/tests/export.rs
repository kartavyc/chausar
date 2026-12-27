//! What Chausar holds about a person, as the file they may ask for, held to forgetting: everything
//! `privacy.forget` removes or changes for them is either in the file or named in it as left out.

mod common;

use chausar_kernel::{Kernel, testkit};
use common::*;
use serde_json::json;
use std::collections::{BTreeMap, BTreeSet};

type Rows = BTreeMap<String, BTreeMap<String, String>>;

/// Every row of every table, by table and key (`id` where there is one, else the rowid).
fn rows(k: &Kernel) -> Rows {
    k.db()
        .read(|c| {
            let tables: Vec<String> = c
                .prepare("SELECT name FROM sqlite_master WHERE type='table' AND name NOT LIKE 'sqlite_%'")?
                .query_map([], |r| r.get(0))?
                .collect::<Result<_, _>>()?;
            let mut out = Rows::new();
            for t in tables {
                let cols: Vec<String> = match c.prepare(&format!("SELECT name FROM pragma_table_info('{t}')"))
                {
                    Ok(mut s) => s.query_map([], |r| r.get(0))?.collect::<Result<_, _>>()?,
                    Err(_) => continue,
                };
                let key = if cols.iter().any(|c| c == "id") { "id" } else { "rowid" };
                let sql = format!("SELECT CAST({key} AS TEXT), * FROM \"{t}\"");
                let Ok(mut s) = c.prepare(&sql) else { continue };
                let n = s.column_count();
                let all: Vec<(String, String)> = s
                    .query_map([], |r| {
                        let mut v = vec![];
                        for i in 1..n {
                            v.push(format!("{:?}", r.get::<_, chausar_kernel::rusqlite::types::Value>(i)?));
                        }
                        Ok((r.get::<_, Option<String>>(0)?.unwrap_or_default(), v.join("|")))
                    })?
                    .filter_map(Result::ok)
                    .collect();
                out.insert(t, all.into_iter().collect());
            }
            Ok(out)
        })
        .unwrap()
}

/// Rows that went or changed, by table.
fn changed(before: &Rows, after: &Rows) -> BTreeMap<String, BTreeSet<String>> {
    let mut out: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for (t, rows) in before {
        for (key, row) in rows {
            if after.get(t).and_then(|a| a.get(key)) != Some(row) {
                out.entry(t.clone()).or_default().insert(key.clone());
            }
        }
    }
    out
}

/// Which module made each table, from the modules' own migrations; the rest is the kernel's.
fn owners() -> Vec<(String, &'static str)> {
    let mut out = vec![];
    for m in chausar_engine::modules() {
        for mig in m.migrations() {
            let sql = mig.sql.replace(['\n', '\t'], " ");
            let words: Vec<&str> = sql.split_whitespace().collect();
            for (i, w) in words.iter().enumerate() {
                if w.eq_ignore_ascii_case("TABLE")
                    && i > 0
                    && (words[i - 1].eq_ignore_ascii_case("CREATE")
                        || words[i - 1].eq_ignore_ascii_case("VIRTUAL"))
                {
                    let mut j = i + 1;
                    if words.get(j).is_some_and(|w| w.eq_ignore_ascii_case("IF")) {
                        j += 3;
                    }
                    if let Some(name) = words.get(j) {
                        out.push((
                            name.split('(').next().unwrap_or_default().trim_matches('"').to_string(),
                            mig.module,
                        ));
                    }
                }
            }
        }
    }
    out.sort_by_key(|(n, _)| std::cmp::Reverse(n.len()));
    out
}
fn module_of(owners: &[(String, &'static str)], table: &str) -> &'static str {
    owners
        .iter()
        .find(|(n, _)| table == n || table.strip_prefix(n.as_str()).is_some_and(|r| r.starts_with('_')))
        .map_or("kernel", |(_, m)| m)
}

/// Search indexes are made from the rows they index; the rows themselves are what is checked.
fn derived(table: &str) -> bool {
    table.contains("_fts") || table == "event_cursors"
}

const OTHER: &str = "Kiran from accounts here: our bank details changed, please use the new ones.";
const THEIRS: &str = "Here is the signed order. Please confirm the delivery date.";

fn pair(k: &Kernel, id: &str, role: &str, workspaces: &[&str]) {
    k.db()
        .write(|tx| {
            tx.execute(
                "INSERT INTO devices(id,name,role,token_hash,created_at,workspaces) VALUES(?,?,?,?,0,?)",
                chausar_kernel::rusqlite::params![
                    id,
                    id,
                    role,
                    format!("hash-{id}"),
                    serde_json::to_string(workspaces)?
                ],
            )?;
            Ok(())
        })
        .unwrap();
}

/// A message from them with a file, and one from somebody else in the same conversation.
fn mail(k: &Kernel, me: &chausar_kernel::Ctx) {
    use chausar_connect::connector::{Attachment, Inbound};
    let ws = testkit::first_workspace(k);
    let conn = k
        .db()
        .read(|c| {
            let id: String =
                c.query_row("SELECT id FROM connections WHERE workspace_id=?", [&ws], |r| r.get(0))?;
            chausar_connect::connection::get(c, &ws, &id)
        })
        .unwrap();
    let item = |id: &str, from: &str, text: &str, files: Vec<Attachment>| Inbound {
        external_id: id.into(),
        thread: "order-77".into(),
        subject: Some("Order 77".into()),
        from: from.into(),
        from_name: None,
        text: text.into(),
        sent_at: 1_797_000_000_000,
        attachments: files,
        group: false,
        mentioned: false,
        ours: false,
        ..Default::default()
    };
    let order = Attachment {
        name: "signed-order.pdf".into(),
        mime: "application/pdf".into(),
        size: 48_213,
        reference: None,
    };
    chausar_connect::poll::receive(
        me,
        &conn,
        &[item("m-1", EMAIL, THEIRS, vec![order]), item("m-2", "kiran@accounts.example", OTHER, vec![])],
        None,
    )
    .unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn the_file_holds_or_names_everything_forgetting_removes() {
    let k = testkit::kernel(chausar_engine::modules()).await;
    let me = testkit::owner(&k);
    mailbox(&k);
    let mut w = Writer { c: &me, failed: vec![] };
    let Written { person: pid, sequence, candidate, consents, .. } = person(&mut w).await;
    assert!(w.failed.is_empty(), "these writes did not go in:\n{}", w.failed.join("\n"));
    let ws = testkit::first_workspace(&k);
    // These copies are published by independent jobs. No waiting sequence could mean
    // the reply was handled, or that the first copy has not even been written yet.
    let copied = |kind: &str, key: &str, state: Option<&str>| {
        k.db()
            .read(|c| {
                Ok(c.query_row(
                    "SELECT EXISTS(SELECT 1 FROM objects WHERE workspace_id=?1 AND type=?2
                 AND project_key=?3 AND (?4 IS NULL OR state=?4))",
                    chausar_kernel::rusqlite::params![ws, kind, key, state],
                    |r| r.get::<_, bool>(0),
                )?)
            })
            .unwrap()
    };
    // Exercise both creation and a later change in the history being exported.
    testkit::eventually("the initial sequence copy", || {
        copied("sequence", &sequence, Some("needs_approval"))
    })
    .await;
    mail(&k, &me);
    testkit::eventually("outreach's reading of their message", || {
        copied("sequence", &sequence, Some("attention"))
    })
    .await;
    testkit::eventually("the candidate and both consent copies", || {
        copied("candidate", &candidate, None) && consents.iter().all(|id| copied("consent", id, None))
    })
    .await;

    // Every part of Chausar is decided once in the privacy table, and says truly whether it looks.
    let held = k
        .db()
        .read(|c| {
            let start = chausar_business::privacy::who(c, &ws, EMAIL)?;
            let found = k.recognise(c, &start)?;
            k.held(c, &found)
        })
        .unwrap();
    for (name, h) in &held {
        let decided = chausar_business::privacy::PARTS.iter().find(|(p, _)| p == name);
        let hook = matches!(decided, Some((_, chausar_business::privacy::Looked::Hook)));
        assert!(decided.is_some(), "{name} is not in privacy::PARTS");
        assert_eq!(h.is_some(), hook, "{name}: has a held hook = {}, but PARTS says otherwise", h.is_some());
    }

    // The file, as the owner gets it.
    let file = me.call("privacy.export", json!({"subject": EMAIL})).await.unwrap();
    let text = file.to_string();
    assert_eq!(file["records"][0]["record"]["id"], pid);
    let projected = file["records"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["record"]["type"] == "sequence" && r["record"]["title"] == NAME)
        .expect("the file includes the person's outreach sequence");
    assert_eq!(projected["record"]["state"], "attention");
    let history = projected["history"].as_array().unwrap();
    assert_eq!(history[0]["kind"], "created");
    assert!(
        history.iter().any(|item| item["changes"]["state"]["from"] == "needs_approval"
            && item["changes"]["state"]["to"] == "attention"),
        "{history:?}"
    );
    let msgs: Vec<&serde_json::Value> =
        file["items"].as_array().unwrap().iter().filter(|i| i["kind"] == "message").collect();
    let from_them =
        msgs.iter().find(|m| m["content"]["from"] == "you").expect("their message is in the file");
    assert_eq!(from_them["content"]["text"], THEIRS);
    assert_eq!(from_them["content"]["files"][0]["name"], "signed-order.pdf");
    assert!(
        !text.contains(OTHER) && !text.contains("kiran@accounts.example"),
        "another person's words are in the file"
    );
    let others = file["left_out"]
        .as_array()
        .unwrap()
        .iter()
        .find(|l| l["what"] == "Messages other people wrote in the same conversations");
    assert_eq!(others.map(|l| l["count"].clone()), Some(json!(1)), "{}", file["left_out"]);
    for l in file["left_out"].as_array().unwrap() {
        assert!(l["why"].as_str().is_some_and(|w| !w.is_empty()) && l["count"].as_u64() > Some(0), "{l}");
    }

    // Before forgetting, the owner is told what stays and why, backups included.
    let seen = me.call("privacy.forget_preview", json!({"subject": EMAIL})).await.unwrap();
    let stays: Vec<&str> =
        seen["stays"].as_array().unwrap().iter().map(|s| s["what"].as_str().unwrap()).collect();
    assert!(stays.contains(&"Backups made before now"), "{stays:?}");
    assert!(
        seen["stays"].as_array().unwrap().iter().all(|s| s["why"].as_str().is_some_and(|w| !w.is_empty()))
    );

    // Forget them, and hold the file to what went.
    let before = rows(&k);
    let needles = [NAME, "Zéphyrine", "Ødegård", HINDI, EMAIL, SPACED, "9812345670", TELEGRAM, THEIRS];
    me.call("privacy.forget", json!({"subject": EMAIL})).await.unwrap();
    testkit::eventually("the second look", || {
        let open = "SELECT count(*) FROM jobs WHERE kind='kernel.forget_again' AND state IN ('queued','running','waiting')";
        k.db().read(|c| Ok(c.query_row(open, [], |r| r.get::<_, i64>(0))? == 0)).unwrap()
    })
    .await;
    let after = rows(&k);
    // Every list that held them still opens.
    let mut broken = vec![];
    for name in
        k.ops().iter().filter(|o| o.spec.effect == chausar_kernel::Effect::Read).map(|o| o.spec.name.clone())
    {
        if !(name.ends_with(".list") || ["inbox.threads", "calendar.events"].contains(&name.as_str())) {
            continue;
        }
        if let Err(e) = me.call(&name, json!({})).await
            && e.code == chausar_kernel::Code::Internal
        {
            broken.push(format!("{name}: {} {:?}", e.message, e.detail));
        }
    }
    assert!(broken.is_empty(), "after forgetting, these lists no longer open:\n{}", broken.join("\n"));
    let owners = owners();
    let mut shown: BTreeSet<(String, String)> = BTreeSet::new();
    let mut anywhere: BTreeSet<String> = BTreeSet::new();
    let hooked: BTreeSet<&str> = held.iter().filter(|(_, h)| h.is_some()).map(|(n, _)| *n).collect();
    for (_, h) in held.iter().filter_map(|(n, h)| h.as_ref().map(|h| (n, h))) {
        for i in &h.items {
            shown.insert((i.table.clone(), i.id.clone()));
            shown.extend(i.covers.iter().cloned());
        }
        for l in &h.left_out {
            for t in l.table.split(' ') {
                shown.extend(l.ids.iter().map(|id| (t.to_string(), id.clone())));
            }
        }
    }
    for (t, k) in &shown {
        if k.parse::<i64>().is_err() {
            anywhere.insert(k.clone());
        }
        let _ = t;
    }
    let not_looked: Vec<String> = file["not_looked_at"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v["what"].as_str().unwrap().to_string())
        .collect();
    let mut missing = vec![];
    for (t, keys) in changed(&before, &after) {
        if derived(&t) {
            continue;
        }
        let m = module_of(&owners, &t);
        for key in keys {
            let gone = !after.get(&t).is_some_and(|a| a.contains_key(&key));
            let had = before[&t][&key].clone();
            if !gone
                && !needles.iter().any(|n| had.contains(n) || had.to_lowercase().contains(&n.to_lowercase()))
            {
                continue; // changed for some other reason than this person
            }
            let covered = shown.contains(&(t.clone(), key.clone())) || anywhere.contains(&key);
            if hooked.contains(m) {
                if !covered {
                    missing.push(format!("{m}: {t} {key} {had}"));
                }
            } else {
                let named = match chausar_business::privacy::PARTS.iter().find(|(p, _)| *p == m) {
                    Some((_, chausar_business::privacy::Looked::NotYet(w))) => {
                        not_looked.iter().any(|n| n == w)
                    }
                    _ => false,
                };
                if !named {
                    missing.push(format!("{m} (not named as not looked at): {t} {key}"));
                }
            }
        }
    }
    assert!(
        missing.is_empty(),
        "forgetting removed or changed these, and the file neither holds nor names them:\n{}",
        missing.join("\n")
    );
}

/// Who may make the file: the owner, a teammate who may see that workspace, and an agent only
/// with the owner's yes, every time.
#[tokio::test(flavor = "multi_thread")]
async fn only_the_owner_a_teammate_of_that_workspace_or_an_agent_with_a_yes_makes_the_file() {
    let k = testkit::kernel(chausar_engine::modules()).await;
    let me = testkit::owner(&k);
    let ws = testkit::first_workspace(&k);
    me.call("objects.create", json!({"type": "customer", "fields": {"name": NAME, "email": EMAIL}}))
        .await
        .unwrap();
    let other = me.call("workspaces.create", json!({"name": "Elsewhere", "kind": "business"})).await.unwrap();
    let other = other["id"].as_str().unwrap().to_string();
    pair(&k, "dev_here", "viewer", &[&ws]);
    pair(&k, "dev_away", "member", &[&other]);
    let ask = json!({"subject": EMAIL});

    let here = k.ctx(
        chausar_kernel::Actor::Person { device_id: "dev_here".into(), role: chausar_kernel::Role::Viewer },
        Some(&ws),
    );
    assert!(here.call("privacy.export", ask.clone()).await.is_ok());
    let away = k.ctx(
        chausar_kernel::Actor::Person { device_id: "dev_away".into(), role: chausar_kernel::Role::Member },
        Some(&ws),
    );
    let e = away.call("privacy.export", ask.clone()).await.unwrap_err();
    assert!(matches!(e.code, chausar_kernel::Code::Denied | chausar_kernel::Code::NotFound), "{e:?}");

    let a = testkit::agent(&k, "agt_1");
    let e = a.call("privacy.export", ask.clone()).await.unwrap_err();
    assert_eq!(e.code, chausar_kernel::Code::ApprovalRequired, "{e:?}");
}
