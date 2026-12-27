//! Links to files (safety finding 45). A link lasts only as long as the one who made it could read
//! the file, shows the version that was there when it was made, and a viewer's is for themselves.

use async_trait::async_trait;
use chausar_files::FilesModule;
use chausar_kernel::{Actor, Autonomy, Code, Ctx, Kernel, Migration, Module, Role, Setup, Theirs, testkit};
use serde_json::{Value, json};
use std::collections::BTreeSet;

/// Stands in for the server's devices and the agents and workflows tables, which this crate does not own.
struct People(Autonomy);
#[async_trait]
impl Module for People {
    fn name(&self) -> &'static str {
        "people"
    }
    fn migrations(&self) -> Vec<Migration> {
        vec![Migration {
            module: "people",
            version: 1,
            sql: "CREATE TABLE test_devices(id TEXT PRIMARY KEY, workspaces TEXT NOT NULL, revoked INTEGER NOT NULL) STRICT;
                  CREATE TABLE agents(id TEXT PRIMARY KEY, workspace_id TEXT NOT NULL, state TEXT NOT NULL) STRICT;
                  CREATE TABLE workflows(id TEXT PRIMARY KEY, workspace_id TEXT NOT NULL, state TEXT NOT NULL) STRICT;",
        }]
    }
    fn register(&self, s: &mut Setup) {
        let l = self.0;
        s.autonomy(move |_, _, _| Ok(l));
        s.people(|c, id| {
            let row: Option<(String, i64)> = rusqlite::OptionalExtension::optional(c.query_row(
                "SELECT workspaces, revoked FROM test_devices WHERE id=?",
                [id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            ))?;
            Ok(row.map(|(w, revoked)| {
                if revoked == 1 {
                    Theirs::These(BTreeSet::new())
                } else {
                    Theirs::These(w.split(',').filter(|x| !x.is_empty()).map(String::from).collect())
                }
            }))
        });
    }
}

struct Bench {
    k: Kernel,
    ws: String,
    base: String,
    http: reqwest::Client,
}
async fn bench(level: Autonomy) -> Bench {
    use chausar_server::Routes;
    let k = testkit::kernel(vec![Box::new(FilesModule::default()), Box::new(People(level))]).await;
    let ws = testkit::first_workspace(&k);
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let app = chausar_files::FileRoutes.routes(&k);
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    k.db()
        .write(|tx| {
            tx.execute("INSERT INTO test_devices VALUES('dev_asha', ?, 0)", [&ws])?;
            tx.execute("INSERT INTO agents VALUES('agt_1', ?, 'active')", [&ws])?;
            tx.execute("INSERT INTO workflows VALUES('wfl_1', ?, 'live')", [&ws])?;
            Ok(())
        })
        .unwrap();
    Bench { k, ws, base, http: reqwest::Client::new() }
}
impl Bench {
    fn owner(&self) -> Ctx {
        testkit::owner(&self.k)
    }
    fn viewer(&self) -> Ctx {
        self.k.ctx(Actor::Person { device_id: "dev_asha".into(), role: Role::Viewer }, Some(&self.ws))
    }
    fn member(&self) -> Ctx {
        self.k.ctx(Actor::Person { device_id: "dev_asha".into(), role: Role::Member }, Some(&self.ws))
    }
    fn sql(&self, q: &'static str) {
        self.k.db().write(|tx| Ok(tx.execute(q, [])?)).unwrap();
    }
    async fn get(&self, url: &str) -> (u16, String) {
        let r = self.http.get(format!("{}{url}", self.base)).send().await.unwrap();
        (r.status().as_u16(), r.text().await.unwrap())
    }
    async fn write(&self, path: &str, text: &str) -> Value {
        self.owner().call("files.write", json!({"path": path, "text": text})).await.unwrap()
    }
}
fn url(v: &Value) -> String {
    v["url"].as_str().unwrap().to_string()
}

#[tokio::test(flavor = "multi_thread")]
async fn a_link_ends_with_the_access_of_the_one_who_made_it() {
    let b = bench(Autonomy::default()).await;
    let f = b.write("Rates/tea.txt", "Assam 20").await;
    let id = f["id"].as_str().unwrap();
    let link = |c: Ctx| async move { c.call("files.link", json!({"id": id})).await.unwrap() };

    // A viewer's link works while the viewer may read.
    let u = url(&link(b.viewer()).await);
    assert_eq!(b.get(&u).await, (200, "Assam 20".into()));
    // Revoked device: as if it never existed. Not "expired", not "not allowed".
    b.sql("UPDATE test_devices SET revoked=1");
    let (status, body) = b.get(&u).await;
    assert_eq!(status, 404, "{body}");
    assert!(!body.contains("Assam"), "{body}");
    // The same device, back, and then the workspace taken away from them.
    b.sql("UPDATE test_devices SET revoked=0");
    assert_eq!(b.get(&u).await.0, 200);
    b.sql("UPDATE test_devices SET workspaces=''");
    assert_eq!(b.get(&u).await.0, 404);
    // A device that was never paired.
    b.sql("DELETE FROM test_devices");
    assert_eq!(b.get(&u).await.0, 404);
    // The owner's own link does not depend on any device.
    let mine = url(&link(b.owner()).await);
    assert_eq!(b.get(&mine).await.0, 200);
    // The file goes to the trash: every link to it is gone, the owner's too.
    b.owner().call("files.remove", json!({"path": "Rates/tea.txt"})).await.unwrap();
    assert_eq!(b.get(&mine).await.0, 404);
    // And a link cannot be pointed at another file or workspace by editing the address.
    let g = b.write("Rates/other.txt", "secret").await;
    let other = mine.replace(id, g["id"].as_str().unwrap());
    assert_eq!(b.get(&other).await.0, 404);
}

#[tokio::test(flavor = "multi_thread")]
async fn agents_and_workflows_that_are_gone_lose_their_links_and_cannot_make_them_through_screens() {
    let b = bench(Autonomy::default()).await;
    let f = b.write("a.txt", "one").await;
    let id = f["id"].as_str().unwrap();
    let links = chausar_files::http::links(&b.k).unwrap();
    let now = b.k.now();
    let agent = Actor::Agent { agent_id: "agt_1".into(), run_id: "run_1".into() };
    let flow =
        Actor::Workflow { workflow_id: "wfl_1".into(), run_id: "run_1".into(), step: None, reach: None };
    let (_, a) = links.issue(
        &b.ws,
        id,
        Some(1),
        &agent,
        chausar_files::http::LinkOptions {
            made_at: now,
            expires_at: now + 60_000,
            download: false,
            outside: false,
        },
    );
    let (_, w) = links.issue(
        &b.ws,
        id,
        Some(1),
        &flow,
        chausar_files::http::LinkOptions {
            made_at: now,
            expires_at: now + 60_000,
            download: false,
            outside: false,
        },
    );
    assert_eq!(b.get(&a).await.0, 200);
    assert_eq!(b.get(&w).await.0, 200);
    b.sql("UPDATE agents SET state='archived'");
    b.sql("UPDATE workflows SET state='archived'");
    assert_eq!(b.get(&a).await.0, 404, "agent put away");
    assert_eq!(b.get(&w).await.0, 404, "workflow put away");
    b.sql("DELETE FROM agents");
    b.sql("UPDATE workflows SET state='live'");
    assert_eq!(b.get(&w).await.0, 200);
    b.sql("DELETE FROM workflows");
    assert_eq!(b.get(&w).await.0, 404, "workflow removed");
    // An agent cannot ask the screens' operation for one, at any level.
    for level in [Autonomy::Suggest, Autonomy::Prepare, Autonomy::WithinLimits, Autonomy::Autonomous] {
        let b = bench(level).await;
        let f = b.write("a.txt", "one").await;
        let who = b.k.ctx(Actor::Agent { agent_id: "agt_1".into(), run_id: "r".into() }, Some(&b.ws));
        for op in ["files.link", "files.links", "files.link_end"] {
            let e = who.call(op, json!({"id": f["id"]})).await.unwrap_err();
            assert!(
                matches!(e.code, Code::Denied | Code::ApprovalRequired | Code::NotFound),
                "{level:?} {op} {e:?}"
            );
        }
        assert!(chausar_files::http::links(&b.k).unwrap().list(&b.ws, b.k.now()).is_empty());
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_link_shows_the_version_it_was_made_for_and_only_the_owner_may_follow_the_newest() {
    let b = bench(Autonomy::default()).await;
    let f = b.write("Notes/menu.txt", "before").await;
    let id = f["id"].as_str().unwrap();
    let fixed = url(&b.viewer().call("files.link", json!({"id": id})).await.unwrap());
    let owners = url(&b.owner().call("files.link", json!({"id": id})).await.unwrap());
    let follows = url(&b.owner().call("files.link", json!({"id": id, "latest": true})).await.unwrap());
    // Text written after the link was made does not reach it, whatever address it is opened with.
    b.write("Notes/menu.txt", "written afterwards").await;
    assert_eq!(b.get(&fixed).await, (200, "before".into()));
    assert_eq!(b.get(&owners).await, (200, "before".into()));
    assert_eq!(b.get(&follows).await, (200, "written afterwards".into()), "a choice, and the owner's");
    let tampered = fixed.replace("&v=1", "&v=2");
    assert_ne!(tampered, fixed);
    assert_eq!(b.get(&tampered).await, (200, "before".into()), "the address cannot ask for another version");
    // The screens' own preview is to the version shown.
    let p = b.viewer().call("files.preview", json!({"id": id, "version": 1})).await.unwrap();
    assert_eq!(b.get(p["url"].as_str().unwrap()).await, (200, "before".into()));
    // Nobody else may follow the newest.
    for c in [b.viewer(), b.member()] {
        let e = c.call("files.link", json!({"id": id, "latest": true})).await.unwrap_err();
        assert_eq!(e.code, Code::Denied, "{e:?}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn somebody_who_is_not_the_owner_gets_a_short_link_for_themselves_and_cannot_share_outside() {
    for level in [Autonomy::Suggest, Autonomy::Prepare, Autonomy::WithinLimits, Autonomy::Autonomous] {
        let b = bench(level).await;
        let f = b.write("a.txt", "one").await;
        let id = f["id"].as_str().unwrap();
        let l = b.viewer().call("files.link", json!({"id": id, "minutes": 1440})).await.unwrap();
        assert!(l["expires_at"].as_i64().unwrap() <= b.k.now() + 10 * 60_000, "{level:?}");
        // For somebody outside: a viewer may not; nor may a member: the yes is the owner's.
        for c in [b.viewer(), b.member()] {
            let e = c.call("files.link", json!({"id": id, "outside": true})).await.unwrap_err();
            assert!(matches!(e.code, Code::Denied | Code::ApprovalRequired), "{level:?} {e:?}");
        }
        let open = chausar_files::http::links(&b.k).unwrap().list(&b.ws, b.k.now());
        assert!(open.iter().all(|x| !x.outside), "{level:?}: {open:?}");
        // They cannot see or end anybody's links.
        for (op, i) in [("files.links", json!({})), ("files.link_end", json!({"id": "lnk_x"}))] {
            let e = b.viewer().call(op, i).await.unwrap_err();
            assert!(matches!(e.code, Code::Denied), "{op} {e:?}");
        }
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn the_owner_sees_every_open_link_and_ends_each() {
    let b = bench(Autonomy::default()).await;
    let f = b.write("a.txt", "one").await;
    let id = f["id"].as_str().unwrap();
    let theirs = b.viewer().call("files.link", json!({"id": id})).await.unwrap();
    let mine = b.owner().call("files.link", json!({"id": id})).await.unwrap();
    // For somebody outside, the owner's own yes: it is marked as sharing in the list.
    let out = b.owner().call("files.link", json!({"id": id, "outside": true})).await.unwrap();
    assert_eq!(b.get(&url(&out)).await.0, 200);
    let all = b.owner().call("files.links", json!({})).await.unwrap();
    let all = all.as_array().unwrap();
    assert_eq!(all.len(), 3, "{all:?}");
    assert!(all.iter().any(|l| l["outside"] == true));
    assert!(all.iter().any(|l| l["by"] == "person:dev_asha" && l["version"] == 1));
    let ended = b.owner().call("files.link_end", json!({"id": theirs["id"]})).await.unwrap();
    assert_eq!(ended["ended"], true);
    assert_eq!(b.get(&url(&theirs)).await.0, 404);
    assert_eq!(b.get(&url(&mine)).await.0, 200);
    assert_eq!(b.owner().call("files.link_end", json!({"id": theirs["id"]})).await.unwrap()["ended"], false);
    assert_eq!(b.owner().call("files.links", json!({})).await.unwrap().as_array().unwrap().len(), 2);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_chat_attachment_download_obeys_its_version_and_stops_at_trash() {
    let b = bench(Autonomy::default()).await;
    let token = chausar_server::owner_token(&b.k).unwrap();
    let path = "notes/review.txt";
    let original = b.write(path, "First draft").await;
    let id = original["id"].as_str().unwrap();
    let download =
        |suffix: &str| b.http.get(format!("{}/files/{id}?ws={}{suffix}", b.base, b.ws)).bearer_auth(&token);
    let version = format!("&v={}", original["version"]);
    let current = b.write(path, "Edited later").await;
    assert_eq!(original["id"], current["id"]);
    let first = download(&version).send().await.unwrap();
    assert_eq!(first.status(), 200);
    assert!(first.headers()["cache-control"].to_str().unwrap().contains("no-store"));
    assert_eq!(first.text().await.unwrap(), "First draft");
    assert_eq!(download("").send().await.unwrap().text().await.unwrap(), "Edited later");
    assert_eq!(download("&v=999").send().await.unwrap().status(), 404);
    b.owner().call("files.remove", json!({"path":path})).await.unwrap();
    for suffix in [version.as_str(), ""] {
        let response = download(suffix).send().await.unwrap();
        assert_eq!(response.status(), 404);
        assert!(!response.text().await.unwrap().contains("First draft"));
    }
}
