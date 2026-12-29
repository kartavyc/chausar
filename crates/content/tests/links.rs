//! One way out for bytes (safety finding 45): a workspace file and a content piece open through the
//! same `/files/{id}` links, and the same checks hold for both. A link stops when its maker loses
//! access, when it runs out, never shows another version than the one it was made for, and never
//! reaches into another workspace, whatever the address is edited to.

mod support;

use async_trait::async_trait;
use chausar_content::ContentModule;
use chausar_files::FilesModule;
use chausar_kernel::rusqlite::OptionalExtension;
use chausar_kernel::{Actor, Ctx, Kernel, MINUTE, Migration, Module, Role, Setup, Theirs, testkit};
use serde_json::{Value, json};
use std::collections::BTreeSet;
use support::*;

/// Stands in for the server's paired devices, which this crate does not own.
struct Devices;
#[async_trait]
impl Module for Devices {
    fn name(&self) -> &'static str {
        "devices"
    }
    fn migrations(&self) -> Vec<Migration> {
        vec![Migration {
            module: "devices",
            version: 1,
            sql: "CREATE TABLE test_devices(id TEXT PRIMARY KEY, workspaces TEXT NOT NULL, revoked INTEGER NOT NULL) STRICT;",
        }]
    }
    fn register(&self, s: &mut Setup) {
        s.people(|c, id| {
            let row: Option<(String, i64)> = c
                .query_row("SELECT workspaces, revoked FROM test_devices WHERE id=?", [id], |r| {
                    Ok((r.get(0)?, r.get(1)?))
                })
                .optional()?;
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
async fn bench() -> Bench {
    let k =
        testkit::kernel(vec![Box::new(FilesModule::default()), Box::new(ContentModule), Box::new(Devices)])
            .await;
    let b = serve(k).await;
    b.k.db()
        .write(|tx| Ok(tx.execute("INSERT INTO test_devices VALUES('dev_asha', ?, 0)", [&b.ws])?))
        .unwrap();
    b
}
async fn serve(k: Kernel) -> Bench {
    use chausar_server::Routes;
    let ws = testkit::first_workspace(&k);
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let app = chausar_files::FileRoutes.routes(&k);
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    Bench { k, ws, base, http: reqwest::Client::new() }
}
impl Bench {
    fn owner(&self) -> Ctx {
        testkit::owner(&self.k)
    }
    fn viewer(&self) -> Ctx {
        self.k.ctx(Actor::Person { device_id: "dev_asha".into(), role: Role::Viewer }, Some(&self.ws))
    }
    fn sql(&self, q: &'static str) {
        self.k.db().write(|tx| Ok(tx.execute(q, [])?)).unwrap();
    }
    async fn get(&self, url: &str) -> (u16, Vec<u8>) {
        let r = self.http.get(format!("{}{url}", self.base)).send().await.unwrap();
        (r.status().as_u16(), r.bytes().await.unwrap().to_vec())
    }
}

/// The two kinds of thing a link can be to.
#[derive(Clone, Copy, Debug)]
enum Kind {
    File,
    Piece,
}

/// Makes one of `kind` in `c`'s workspace and returns its id and its bytes now.
async fn make(b: &Bench, c: &Ctx, kind: Kind, words: &str) -> (String, Vec<u8>) {
    match kind {
        Kind::File => {
            let f =
                call(c, "files.write", json!({"path": format!("Rates/{words}.txt"), "text": words})).await;
            (f["id"].as_str().unwrap().to_string(), words.as_bytes().to_vec())
        }
        Kind::Piece => {
            let pic = import(c, "p.jpg", &photo(800, 600, words.len() as u8), json!({})).await["asset"]["id"]
                .as_str()
                .unwrap()
                .to_string();
            let d = call(
                c,
                "content.design_from_template",
                json!({"template": "photo_headline", "preset": "instagram_portrait", "slots": {"photo": pic, "headline": words}}),
            )
            .await;
            let r = call(c, "content.render", json!({"project_id": d["id"], "format": "png"})).await;
            let id = r["asset_id"].as_str().unwrap().to_string();
            let a = call(c, "content.asset_get", json!({"id": id})).await;
            let bytes = std::fs::read(
                chausar_content::store::blob_path(&b.k, a["asset"]["sha256"].as_str().unwrap()).unwrap(),
            )
            .unwrap();
            (id, bytes)
        }
    }
}
async fn link(c: &Ctx, kind: Kind, id: &str) -> String {
    let v: Value = match kind {
        Kind::File => call(c, "files.link", json!({"id": id})).await,
        Kind::Piece => call(c, "content.asset_link", json!({"id": id})).await,
    };
    v["url"].as_str().unwrap().to_string()
}

#[tokio::test(flavor = "multi_thread")]
async fn a_link_ends_with_the_access_of_the_one_who_made_it() {
    for kind in [Kind::File, Kind::Piece] {
        let b = bench().await;
        let (id, bytes) = make(&b, &b.owner(), kind, "assam").await;
        let u = link(&b.viewer(), kind, &id).await;
        assert_eq!(b.get(&u).await, (200, bytes.clone()), "{kind:?}");
        b.sql("UPDATE test_devices SET revoked=1");
        let (status, body) = b.get(&u).await;
        assert_eq!(status, 404, "{kind:?}");
        assert_ne!(body, bytes, "{kind:?}");
        b.sql("UPDATE test_devices SET revoked=0");
        assert_eq!(b.get(&u).await.0, 200, "{kind:?}");
        b.sql("UPDATE test_devices SET workspaces=''");
        assert_eq!(b.get(&u).await.0, 404, "{kind:?}: the workspace was taken away from them");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_link_that_ran_out_opens_nothing() {
    for kind in [Kind::File, Kind::Piece] {
        let b = bench().await;
        let (id, bytes) = make(&b, &b.owner(), kind, "darjeeling").await;
        let u = link(&b.viewer(), kind, &id).await;
        assert_eq!(b.get(&u).await.0, 200, "{kind:?}");
        // A viewer's link lasts at most ten minutes, whatever was asked for.
        if let chausar_kernel::Clock::Manual(t) = b.k.clock() {
            t.fetch_add(11 * MINUTE, std::sync::atomic::Ordering::SeqCst);
        } else {
            panic!("the test kernel has a manual clock");
        }
        let (status, body) = b.get(&u).await;
        assert_eq!(status, 401, "{kind:?}");
        assert_ne!(body, bytes, "{kind:?}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_link_shows_the_version_it_was_made_for() {
    // A file that is written again.
    let b = bench().await;
    let f = call(&b.owner(), "files.write", json!({"path": "Notes/menu.txt", "text": "before"})).await;
    let id = f["id"].as_str().unwrap();
    let u = link(&b.viewer(), Kind::File, id).await;
    call(&b.owner(), "files.write", json!({"path": "Notes/menu.txt", "text": "afterwards"})).await;
    assert_eq!(b.get(&u).await, (200, b"before".to_vec()));
    assert_eq!(b.get(&u.replace("&v=1", "&v=2")).await, (200, b"before".to_vec()));
    // A piece made again from a changed design is a new item; the old link keeps the old picture,
    // and no address asks it for another version.
    let (old, bytes) = make(&b, &b.owner(), Kind::Piece, "first").await;
    let u = link(&b.viewer(), Kind::Piece, &old).await;
    let (new, newer) = make(&b, &b.owner(), Kind::Piece, "second words").await;
    assert_ne!(bytes, newer);
    assert_eq!(b.get(&u).await, (200, bytes.clone()));
    assert_eq!(b.get(&u.replace(&old, &new)).await.0, 404, "a link is for one item");
    assert_eq!(
        b.get(&u.replace("&v=1", "&v=2")).await,
        (200, bytes),
        "the version is signed, not read from the address"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_link_never_reaches_into_another_workspace() {
    for kind in [Kind::File, Kind::Piece] {
        let b = bench().await;
        let (id, _) = make(&b, &b.owner(), kind, "kesar").await;
        let other: Value =
            call(&b.owner(), "workspaces.create", json!({"name": "Second shop", "kind": "business"})).await;
        let ows = other["id"].as_str().unwrap().to_string();
        let oc = b.k.ctx(Actor::Owner, Some(&ows));
        let (theirs, secret) = make(&b, &oc, kind, "secret").await;
        let u = link(&b.owner(), kind, &id).await;
        assert_eq!(b.get(&u).await.0, 200, "{kind:?}");
        // Pointed at the other workspace's item, or opened as the other workspace.
        for edited in [u.replace(&id, &theirs), u.replace(&b.ws, &ows)] {
            let (status, body) = b.get(&edited).await;
            assert_eq!(status, 404, "{kind:?} {edited}");
            assert_ne!(body, secret, "{kind:?}");
        }
        // A viewer of the first workspace cannot make a link to the second's item.
        let e = b.k.ctx(Actor::Person { device_id: "dev_asha".into(), role: Role::Viewer }, Some(&ows));
        let tried = match kind {
            Kind::File => e.call("files.link", json!({"id": theirs})).await,
            Kind::Piece => e.call("content.asset_link", json!({"id": theirs})).await,
        };
        assert!(tried.is_err(), "{kind:?}: {tried:?}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_piece_put_away_stops_its_links_and_odd_files_are_downloads() {
    let b = bench().await;
    let (id, _) = make(&b, &b.owner(), Kind::Piece, "masala").await;
    let u = link(&b.owner(), Kind::Piece, &id).await;
    let r = b.http.get(format!("{}{u}", b.base)).send().await.unwrap();
    assert_eq!(r.headers()["content-type"], "image/png");
    assert_eq!(r.headers()["x-content-type-options"], "nosniff");
    assert!(r.headers()["content-security-policy"].to_str().unwrap().starts_with("sandbox"));
    call(&b.owner(), "content.asset_archive", json!({"id": id})).await;
    assert_eq!(b.get(&u).await.0, 404);
    // A page brought into the library is never shown as a page of ours.
    let page = import(&b.owner(), "offer.html", b"<script>alert(1)</script>", json!({})).await;
    let pid = page["asset"]["id"].as_str().unwrap();
    let u = link(&b.owner(), Kind::Piece, pid).await;
    let r = b.http.get(format!("{}{u}", b.base)).send().await.unwrap();
    assert_eq!(r.headers()["content-type"], "application/octet-stream");
    assert!(r.headers()["content-disposition"].to_str().unwrap().starts_with("attachment"));
}

#[tokio::test]
async fn a_paired_owners_media_link_ends_with_that_devices_authority() {
    let b = serve(
        testkit::kernel(vec![
            Box::new(chausar_server::ServerModule::default()),
            Box::new(FilesModule::default()),
            Box::new(ContentModule),
        ])
        .await,
    )
    .await;
    let bytes = photo(32, 32, 9);
    let imported = import(&b.owner(), "Shop.jpg", &bytes, json!({})).await;
    let id = imported["asset"]["id"].as_str().unwrap();
    let local = link(&b.owner(), Kind::Piece, id).await;
    assert!(b.owner().with_paired(true).call("content.asset_link", json!({"id":id})).await.is_err());

    for device in ["revoked", "downgraded"] {
        b.k.db().write(|tx| {
            tx.execute(
                "INSERT INTO devices(id,name,role,token_hash,created_at,workspaces) VALUES(?1,?1,'owner',?2,0,?3)",
                [device, &chausar_server::devices::hash(&uuid::Uuid::new_v4().to_string()), &json!([b.ws]).to_string()],
            )?;
            Ok(())
        }).unwrap();
        let paired = b.owner().with_device(Some(device), true);
        let url = link(&paired, Kind::Piece, id).await;
        assert_eq!(b.get(&url).await, (200, bytes.clone()));
        if device == "revoked" {
            call(&b.owner(), "devices.revoke", json!({"id":device})).await;
        } else {
            b.sql("UPDATE devices SET role='member' WHERE id='downgraded'");
        }
        assert_eq!(b.get(&url).await.0, 404);
    }
    assert_eq!(b.get(&local).await, (200, bytes));
    b.k.shutdown().await;
}
