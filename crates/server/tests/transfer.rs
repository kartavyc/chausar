//! A workspace file made by someone else may bring in its own workspace and nothing more.
//! From the second safety review; `docs/reviews/safety/proofs/server-review.rs.txt` is the first proof.
//! The same attacks, and more, run on the whole engine in `crates/engine/tests/transfer.rs`.

use chausar_kernel::{Code, Kernel, rusqlite, testkit};
use chausar_server::ServerModule;
use chausar_server::transfer::{self, pack};
use serde_json::{Value, json};
use std::path::PathBuf;

type Edit = Box<dyn FnOnce(&mut pack::Header, &mut pack::Rows)>;

async fn engine() -> Kernel {
    testkit::kernel(vec![Box::new(ServerModule::default())]).await
}
fn everything(k: &Kernel) -> Vec<(String, i64)> {
    k.db()
        .read(|c| {
            let mut q =
                c.prepare("SELECT name FROM sqlite_master WHERE type='table' AND name NOT LIKE 'sqlite_%'")?;
            let names: Vec<String> = q.query_map([], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?;
            names
                .into_iter()
                .filter(|n| !["decisions", "transfer_files", "transfer_tickets"].contains(&n.as_str()))
                .map(|n| {
                    Ok((n.clone(), c.query_row(&format!("SELECT count(*) FROM {n}"), [], |r| r.get(0))?))
                })
                .collect()
        })
        .unwrap()
}
async fn exported(k: &Kernel, ws: &Value) -> PathBuf {
    let out = testkit::owner(k).call("transfer.export", json!({ "workspace_id": ws })).await.unwrap();
    k.home().root().join("transfers").join(format!("{}.chausar", out["file_id"].as_str().unwrap()))
}
async fn bring(k: &Kernel, file: &std::path::Path) -> chausar_kernel::Result<Value> {
    let id = transfer::receive_file(k, file).unwrap();
    testkit::owner(k).call("transfer.import", json!({ "file_id": id })).await
}
fn policy(id: &str, ws: &Value) -> Vec<Value> {
    vec![
        json!(id),
        ws.clone(),
        json!("Newsletters"),
        json!("allow"),
        json!("{}"),
        json!("{}"),
        json!(1),
        json!("owner"),
        json!(1),
        json!(1),
    ]
}

#[tokio::test]
async fn browser_signins_stay_off_workspace_exports_moves_and_imports() {
    use chausar_kernel::Secret;

    let origin = engine().await;
    let ws = testkit::first_workspace(&origin);
    let name = format!("browser-saved-signin:{}:70726f66696c65:fixture", hex::encode(&ws));
    let sealed_fixture = Secret::new("synthetic-transfer-fixture");
    origin.db().write(|tx| origin.vault().put(tx, &name, &sealed_fixture)).unwrap();
    let destination = engine().await;
    let path = origin.home().root();
    for (label, ticket) in [("export", None), ("move", Some("fixture-ticket"))] {
        let file = path.join(format!("{label}.chausar"));
        let packed = pack::export(&origin, &ws, ticket, &file).unwrap();
        assert!(!packed.rows.contains_key("secrets"));
        let bytes = std::fs::read(&file).unwrap();
        assert!(!bytes.windows(name.len()).any(|window| window == name.as_bytes()));
        let forged = path.join(format!("forged-{label}.chausar"));
        pack::rewrite(&file, &forged, |_, rows| {
            rows.insert(
                "secrets".into(),
                (
                    vec!["name".into(), "sealed".into(), "updated_at".into()],
                    vec![vec![json!(name), json!({"$b64":"AA=="}), json!(1)]],
                ),
            );
        })
        .unwrap();
        assert_eq!(bring(&destination, &forged).await.unwrap_err().code, Code::InvalidInput);
        if ticket.is_none() {
            assert_eq!(bring(&destination, &file).await.unwrap()["workspace_id"], ws);
        }
        assert!(destination.vault().get(&name).unwrap().is_none());
    }
    assert!(origin.vault().get(&name).unwrap().is_some());
    origin.shutdown().await;
    destination.shutdown().await;
}

#[tokio::test]
async fn a_file_brings_in_its_own_workspace_and_nothing_more() {
    let theirs = engine().await;
    let w = testkit::owner(&theirs)
        .call("workspaces.create", json!({ "name": "Templates", "kind": "business" }))
        .await
        .unwrap();
    let file = exported(&theirs, &w["id"]).await;

    let k = engine().await;
    let mine = json!(testkit::first_workspace(&k));
    let before = everything(&k);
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
    let forged = |name: &str, f: Edit| {
        let to = file.with_file_name(format!("forged-{name}.chausar"));
        pack::rewrite(&file, &to, f).unwrap();
        to
    };
    let ws = w["id"].clone();
    let c2 = cols.clone();
    let attacks: Vec<(&str, PathBuf)> = vec![
        (
            "a device that is an owner",
            forged(
                "device",
                Box::new(|_, r| {
                    r.insert(
                        "devices".into(),
                        (
                            vec![
                                "id".into(),
                                "name".into(),
                                "role".into(),
                                "token_hash".into(),
                                "created_at".into(),
                            ],
                            vec![vec![json!("dev_x"), json!("Mac"), json!("owner"), json!("00"), json!(1)]],
                        ),
                    );
                }),
            ),
        ),
        (
            "a setting of the engine",
            forged(
                "setting",
                Box::new(|_, r| {
                    r.insert(
                        "settings".into(),
                        (
                            vec!["key".into(), "value".into(), "updated_at".into()],
                            vec![vec![json!("connect.private_hosts"), json!("[\"127.0.0.1\"]"), json!(1)]],
                        ),
                    );
                }),
            ),
        ),
        (
            "a sealed secret",
            forged(
                "secret",
                Box::new(|_, r| {
                    r.insert(
                        "secrets".into(),
                        (
                            vec!["name".into(), "sealed".into(), "updated_at".into()],
                            vec![vec![json!("x"), json!("y"), json!(1)]],
                        ),
                    );
                }),
            ),
        ),
        (
            "a table of SQLite's own",
            forged(
                "master",
                Box::new(|_, r| {
                    r.insert("sqlite_master".into(), (vec!["name".into()], vec![vec![json!("x")]]));
                }),
            ),
        ),
        (
            "a rule in the owner's workspace",
            forged("mine", {
                let (c, m) = (c2.clone(), mine.clone());
                Box::new(move |_, r| {
                    r.insert("policies".into(), (c, vec![policy("pol_x", &m)]));
                })
            }),
        ),
        (
            "a rule among honest ones",
            forged("among", {
                let (c, m, ws) = (c2.clone(), mine.clone(), ws.clone());
                Box::new(move |_, r| {
                    r.insert("policies".into(), (c, vec![policy("pol_a", &ws), policy("pol_x", &m)]));
                })
            }),
        ),
        (
            "a rule that is nobody's",
            forged("nobody", {
                let c = c2.clone();
                Box::new(move |_, r| {
                    r.insert("policies".into(), (c, vec![policy("pol_x", &Value::Null)]));
                })
            }),
        ),
        (
            "no word on whose it is",
            forged(
                "noword",
                Box::new(|_, r| {
                    r.insert("policies".into(), (vec!["id".into()], vec![vec![json!("pol_x")]]));
                }),
            ),
        ),
        (
            "a second workspace",
            forged(
                "second",
                Box::new(|_, r| {
                    let w = r.get_mut("workspaces").unwrap();
                    let mut row = w.1[0].clone();
                    row[0] = json!("ws_xxxxxxxxxxxx");
                    w.1.push(row);
                }),
            ),
        ),
        (
            "the workspace row naming mine",
            forged("selfref", {
                let m = mine.clone();
                Box::new(move |_, r| {
                    let w = r.get_mut("workspaces").unwrap();
                    let i = w.0.iter().position(|c| c == "workspace_id").unwrap();
                    w.1[0][i] = m;
                })
            }),
        ),
    ];
    for (what, f) in attacks {
        let e = bring(&k, &f).await.expect_err(what);
        assert_eq!(e.code, Code::InvalidInput, "{what}: {e:?}");
        assert_eq!(everything(&k), before, "{what}: something stayed behind");
    }
    // A file with one byte changed is refused.
    let mut bytes = std::fs::read(&file).unwrap();
    let at = bytes.windows(9).position(|w| w == b"Templates").unwrap();
    bytes[at] = b't';
    let damaged = file.with_file_name("damaged.chausar");
    std::fs::write(&damaged, bytes).unwrap();
    assert_eq!(bring(&k, &damaged).await.unwrap_err().code, Code::InvalidInput);
    assert_eq!(everything(&k), before);

    // The honest file comes in, asleep, once.
    let out = bring(&k, &file).await.unwrap();
    assert_eq!(out["workspace_id"], ws, "{out}");
    assert!(k.is_held(ws.as_str().unwrap()));
    let e = bring(&k, &file).await.unwrap_err();
    assert_eq!(e.code, Code::Conflict, "{e:?}");
}
