use super::*;
use chausar_kernel::Clock;
use chausar_server::Routes;
use std::net::SocketAddr;

const STATUS: &str = "dashboards.link_status";
const PIN: &str = "dashboards.pin_link";
const SAVE: &str = "dashboards.save";

async fn board(c: &Ctx) -> Value {
    ok(c,SAVE,json!({"title":"Workshop", "pages":[
        {"id":"day","title":"Agenda","widgets":[{"kind":"text","title":"Welcome","options":{"text":"Paper crafts"}}]},
        {"id":"kit","title":"Supplies","widgets":[{"kind":"text","title":"Bring","options":{"text":"Cardboard"}}]}
    ]})).await
}

fn rearrange(d: &Value) -> Value {
    let mut pages = d["pages"].clone();
    pages.as_array_mut().unwrap().reverse();
    json!({"id":d["id"],"version":d["version"],"title":d["title"],"pages":pages})
}

async fn status(c: &Ctx, id: &Value) -> Value {
    ok(c, STATUS, json!({"id":id})).await
}

async fn enable(c: &Ctx, id: &Value) {
    let seen = ok(c, REVIEW, json!({"id":id})).await;
    assert!(seen["follow_content"].is_string());
    assert_ne!(seen["follow_content"], seen["content"]);
    let input = json!({"id":id,"follow":true,"content":seen["follow_content"]});
    ok(c, UPDATE, input.clone()).await;
    assert_eq!(status(c, id).await["mode"], "following");
    assert_eq!(c.call(UPDATE, input).await.unwrap_err().code, Code::Conflict);
}

#[tokio::test]
async fn protected_reader_follows_layout_only_and_rolls_back_without_changing_the_private_version() {
    let k = testkit::kernel(vec![Box::new(Dashboards)]).await;
    let c = owner(&k);
    let d = board(&c).await;
    let id = &d["id"];
    let issued = publish(&c, id, Some("day")).await;
    let first = status(&c, id).await;
    assert_eq!(first["mode"], "fixed");
    assert_eq!(first["published_version"], 1);
    assert_eq!(first["published_at"], k.now());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}{}", listener.local_addr().unwrap(), issued["path"].as_str().unwrap());
    let app = Dashboards.routes(&k).into_make_service_with_connect_info::<SocketAddr>();
    let server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    let client = reqwest::Client::builder().no_proxy().build().unwrap();
    let read = || {
        client
            .post(&url)
            .header("Content-Type", "application/x-www-form-urlencoded")
            .body(format!("passcode={}", issued["passcode"].as_str().unwrap()))
            .send()
    };
    let agenda_first = |html: &str| html.find("Paper crafts").unwrap() < html.find("Cardboard").unwrap();
    let mut wrong = review(&c, id).await;
    wrong["follow"] = json!(true);
    assert_eq!(c.call(UPDATE, wrong).await.unwrap_err().code, Code::Conflict);
    let second = ok(&c, SAVE, rearrange(&d)).await;
    assert!(agenda_first(&read().await.unwrap().text().await.unwrap()));
    enable(&c, id).await;
    assert!(!agenda_first(&read().await.unwrap().text().await.unwrap()));
    let old = status(&c, id).await;
    k.clock().advance(60_000);
    let third = ok(&c, SAVE, rearrange(&second)).await;
    let followed = status(&c, id).await;
    assert_eq!(followed["mode"], "following");
    assert_eq!(followed["published_version"], 3);
    assert_eq!(followed["previous_version"], 2);
    assert_eq!(followed["published_at"], k.now());
    assert_eq!(followed["expires_at"], issued["expires_at"]);
    assert!(agenda_first(&read().await.unwrap().text().await.unwrap()));
    assert!(!client.get(&url).send().await.unwrap().text().await.unwrap().contains("Cardboard"));
    assert!(c.call(PIN, json!({"id":id,"revision":old["revision"]})).await.is_err());
    let mut risky = rearrange(&third);
    risky["pages"][0]["widgets"][0]["options"]["text"] = json!("Private address <script>");
    ok(&c, SAVE, risky).await;
    assert_eq!(status(&c, id).await["mode"], "paused");
    assert!(!read().await.unwrap().text().await.unwrap().contains("Private address"));
    let rollback = ok(&c, REVIEW, json!({"id":id,"rollback":true})).await;
    assert_eq!(rollback["version"], 2);
    assert_eq!(rollback["current"], 4);
    assert!(rollback["follow_content"].is_null());
    let input = json!({"id":id,"content":rollback["content"],"rollback":true});
    ok(&c, UPDATE, input).await;
    let pinned = status(&c, id).await;
    assert_eq!(pinned["mode"], "fixed");
    assert_eq!(pinned["published_version"], 2);
    assert_eq!(ok(&c, "dashboards.get", json!({"id":id})).await["version"], 4);
    assert!(!agenda_first(&read().await.unwrap().text().await.unwrap()));
    ok(&c, "dashboards.unpublish", json!({"id":id})).await;
    assert_eq!(read().await.unwrap().status(), 404);
    server.abort();
}

#[tokio::test]
async fn changed_rows_sources_and_later_matching_edits_never_release_new_data() {
    let k = testkit::kernel(vec![Box::new(Business), Box::new(Dashboards)]).await;
    let c = owner(&k);
    let d = ok(
        &c,
        SAVE,
        json!({"title":"Customers","pages":[{"title":"People",
        "widgets":[{"kind":"table","title":"People","query":{"type":"customer"}}]}]}),
    )
    .await;
    let id = &d["id"];
    let link = publish(&c, id, Some("week")).await;
    enable(&c, id).await;
    let initial = stored(&k, &link);
    let mut input = rearrange(&d);
    // Changing the query needs review even if its visible result is identical.
    input["pages"][0]["widgets"][0]["query"]["limit"] = json!(10);
    let second = ok(&c, SAVE, input).await;
    assert_eq!(status(&c, id).await["mode"], "paused");
    let mut back = rearrange(&d);
    back["version"] = second["version"].clone();
    let third = ok(&c, SAVE, back).await;
    assert_eq!(status(&c, id).await["mode"], "paused");
    enable(&c, id).await;
    let mut layout = rearrange(&third);
    layout["pages"][0]["widgets"][0]["layout"]["w"] = json!(9);
    let fourth = ok(&c, SAVE, layout).await;
    assert_eq!(status(&c, id).await["published_version"], 4);
    let approved = stored(&k, &link);
    assert_ne!(approved, initial);
    ok(&c, "objects.create", json!({"type":"customer","fields":{"name":"Private buyer"}})).await;
    ok(&c, SAVE, rearrange(&fourth)).await;
    let paused = status(&c, id).await;
    assert_eq!(paused["mode"], "paused");
    assert_eq!(paused["published_version"], 4);
    assert_eq!(stored(&k, &link), approved);
    assert!(c.call(REVIEW, json!({"id":id,"rollback":true})).await.is_err());
    ok(&c, PIN, json!({"id":id,"revision":paused["revision"]})).await;
    assert_eq!(status(&c, id).await["mode"], "fixed");
    assert_eq!(stored(&k, &link), approved);
}

#[tokio::test]
async fn follow_requires_a_protected_grant_and_direct_host_owner_at_every_level() {
    for level in [Autonomy::Suggest, Autonomy::Prepare, Autonomy::WithinLimits, Autonomy::Autonomous] {
        let k = testkit::kernel(vec![Box::new(Dashboards), Box::new(Figures(level, Arc::default()))]).await;
        let c = owner(&k);
        let d = board(&c).await;
        let id = &d["id"];
        publish(&c, id, None).await;
        let plain = ok(&c, REVIEW, json!({"id":id})).await;
        assert!(plain["follow_content"].is_null());
        assert!(c.call(UPDATE, json!({"id":id,"content":plain["content"],"follow":true})).await.is_err());
        ok(&c, "dashboards.unpublish", json!({"id":id})).await;
        let link = publish(&c, id, Some("day")).await;
        enable(&c, id).await;
        let old = stored(&k, &link);
        let seen = ok(&c, REVIEW, json!({"id":id})).await;
        let pin = json!({"id":id,"revision":status(&c,id).await["revision"]});
        for other in [
            agent(&k, "helper"),
            owner(&k).with_device(Some("other"), true),
            owner(&k).with_remote_origin(true),
            owner(&k).with_local_script(),
            owner(&k).with_model_request("fixture".into()),
        ] {
            assert!(other.call(STATUS, json!({"id":id})).await.is_err());
            assert!(other.call(PIN, pin.clone()).await.is_err());
            assert!(
                other
                    .call(UPDATE, json!({"id":id,"content":seen["follow_content"],"follow":true}))
                    .await
                    .is_err()
            );
        }
        let second = ok(&owner(&k).with_remote_origin(true), SAVE, rearrange(&d)).await;
        assert_eq!(status(&c, id).await["mode"], "paused");
        ok(&c, SAVE, rearrange(&second)).await;
        assert_eq!(stored(&k, &link), old);
        enable(&c, id).await;
        for take in [true, false] {
            ok(&c, "dashboards.hold", json!({"id":id,"take":take})).await;
        }
        assert_eq!(status(&c, id).await["mode"], "paused");
        k.clock().advance(DAY);
        assert!(c.call(STATUS, json!({"id":id})).await.is_err());
    }
}

#[tokio::test]
async fn restart_keeps_exact_grant_and_pin_is_durable() {
    let home = testkit::temp_home();
    let clock = Clock::manual(testkit::START);
    let open = || testkit::open(home.clone(), clock.clone(), vec![Box::new(Dashboards)]);
    let k = open();
    k.start().await.unwrap();
    let c = owner(&k);
    let d = board(&c).await;
    let id = &d["id"];
    let issued = publish(&c, id, Some("week")).await;
    enable(&c, id).await;
    k.shutdown().await;
    let k = open();
    k.start().await.unwrap();
    let c = owner(&k);
    let second = ok(&c, SAVE, rearrange(&d)).await;
    let active = status(&c, id).await;
    assert_eq!(active["published_version"], 2);
    let before = stored(&k, &issued);
    let stale = ok(&c, REVIEW, json!({"id":id})).await;
    ok(&c, PIN, json!({"id":id,"revision":active["revision"]})).await;
    assert!(c.call(UPDATE, json!({"id":id,"content":stale["follow_content"],"follow":true})).await.is_err());
    k.shutdown().await;
    let k = open();
    k.start().await.unwrap();
    let c = owner(&k);
    ok(&c, SAVE, rearrange(&second)).await;
    assert_eq!(status(&c, id).await["mode"], "fixed");
    assert_eq!(stored(&k, &issued), before);
    k.shutdown().await;
}

#[tokio::test]
async fn pin_revocation_failure_and_competing_save_win_while_rendering() {
    for action in ["stop", "revoke", "fail", "edit"] {
        let gate = Arc::new(Gate::default());
        let k =
            testkit::kernel(vec![Box::new(Dashboards), Box::new(Figures(Autonomy::Prepare, gate.clone()))])
                .await;
        let c = owner(&k);
        let d = ok(
            &c,
            SAVE,
            json!({"title":"Orders","pages":[{"title":"Today",
            "widgets":[{"kind":"stat","title":"Orders","query":{"op":"money.summary"}}]}]}),
        )
        .await;
        let id = &d["id"];
        let link = publish(&c, id, Some("week")).await;
        enable(&c, id).await;
        let first = stored(&k, &link);
        let mut edit = rearrange(&d);
        edit["pages"][0]["widgets"][0]["layout"]["w"] = json!(6);
        gate.skip_validation.store(true, Ordering::SeqCst);
        gate.pause.store(true, Ordering::SeqCst);
        let race = async {
            let (saved, ()) = tokio::join!(c.call(SAVE, edit), async {
                gate.entered.notified().await;
                let second = ok(&c, "dashboards.get", json!({"id":id})).await;
                assert_eq!(second["version"], 2);
                match action {
                    "stop" => {
                        ok(&c, PIN, json!({"id":id,"revision":status(&c,id).await["revision"]})).await;
                    }
                    "revoke" => {
                        ok(&c, "dashboards.unpublish", json!({"id":id})).await;
                    }
                    "fail" => gate.fail.store(true, Ordering::SeqCst),
                    _ => {
                        ok(&c, SAVE, rearrange(&second)).await;
                    }
                }
                gate.resume.notify_one();
            });
            assert_eq!(saved.unwrap()["version"], 2);
        };
        tokio::time::timeout(std::time::Duration::from_secs(10), race).await.unwrap();
        if action == "revoke" {
            assert!(c.call(STATUS, json!({"id":id})).await.is_err());
            let fresh = publish(&c, id, Some("week")).await;
            assert_ne!(fresh["token"], link["token"]);
            assert_eq!(status(&c, id).await["mode"], "fixed");
        } else {
            let info = status(&c, id).await;
            assert_eq!(info["mode"], if action == "stop" { "fixed" } else { "paused" });
            assert_eq!(info["published_version"], 1);
            assert_eq!(stored(&k, &link), first);
            if action == "fail" {
                assert!(c.call(REVIEW, json!({"id":id})).await.is_err());
                ok(&c, PIN, json!({"id":id,"revision":info["revision"]})).await;
            }
        }
    }
}

#[tokio::test]
async fn a_new_host_session_or_workspace_hold_invalidates_reviews_and_follow_authority() {
    use chausar_kernel::{base, hold};
    let k =
        testkit::kernel(vec![Box::new(Dashboards), Box::new(chausar_server::ServerModule::default())]).await;
    let c = owner(&k);
    let d = board(&c).await;
    let id = &d["id"];
    let link = publish(&c, id, Some("day")).await;
    enable(&c, id).await;
    let stale = ok(&c, REVIEW, json!({"id":id})).await;
    let first = stored(&k, &link);
    // Exercise the host generation without signing into or creating an account.
    k.db().write(|tx| base::set_setting(tx, "account:desktop_revision", &json!("new-generation"))).unwrap();
    assert_eq!(status(&c, id).await["mode"], "paused");
    assert!(c.call(UPDATE, json!({"id":id,"content":stale["follow_content"],"follow":true})).await.is_err());
    ok(&c, SAVE, rearrange(&d)).await;
    assert_eq!(stored(&k, &link), first);
    enable(&c, id).await;
    let ws = c.workspace().unwrap();
    k.db().write(|tx| hold::put(tx, ws, hold::Why::Leaving)).unwrap();
    assert!(c.call(REVIEW, json!({"id":id})).await.is_err());
    k.db().write(|tx| hold::lift(tx, ws)).unwrap();
    assert_eq!(status(&c, id).await["mode"], "paused");
}

#[tokio::test]
async fn losing_the_receipt_after_commit_never_automatically_retries_or_renews_consent() {
    let k = testkit::kernel(vec![Box::new(Dashboards)]).await;
    let c = owner(&k);
    let d = board(&c).await;
    let id = &d["id"];
    let link = publish(&c, id, Some("week")).await;
    enable(&c, id).await;
    // Fail only the receipt response, after the local reader copy is committed.
    k.db()
        .write(|tx| {
            tx.execute_batch(
                "CREATE TRIGGER lost_reply BEFORE UPDATE OF response ON receipts
            WHEN NEW.tool='dashboards.update_link' BEGIN SELECT RAISE(ABORT,'lost reply'); END;",
            )?;
            Ok(())
        })
        .unwrap();
    let second = ok(&c, SAVE, rearrange(&d)).await;
    let info = status(&c, id).await;
    assert_eq!(info["published_version"], 2);
    assert_eq!(info["mode"], "paused");
    let receipt: String = k
        .db()
        .write(|tx| {
            tx.execute_batch("DROP TRIGGER lost_reply;")?;
            Ok(tx.query_row(
                "SELECT id FROM receipts WHERE state='uncertain' AND tool='dashboards.update_link'",
                [],
                |r| r.get(0),
            )?)
        })
        .unwrap();
    let committed = stored(&k, &link);
    ok(&c, "receipts.settle", json!({"id":receipt,"happened":true,"attempt":1})).await;
    assert_eq!(status(&c, id).await["mode"], "paused");
    ok(&c, SAVE, rearrange(&second)).await;
    assert_eq!(stored(&k, &link), committed);
    enable(&c, id).await;
}

#[tokio::test]
async fn protected_link_keeps_its_reviewed_language_through_follow_and_rollback() {
    let k = testkit::kernel(vec![Box::new(Dashboards)]).await;
    let c = owner(&k);
    let d = board(&c).await;
    let id = &d["id"];
    let mut input = json!({"id":id,"language":"hi","protection":"day"});
    input["content"] = ok(&c, "dashboards.publish_preview", input.clone()).await["content"].clone();
    let mut unprotected = input.clone();
    unprotected.as_object_mut().unwrap().remove("protection");
    assert_eq!(c.call("dashboards.publish", unprotected).await.unwrap_err().code, Code::Conflict);
    let link = ok(&c, "dashboards.publish", input).await;
    let first = stored(&k, &link);
    let opening = r#"<!doctype html><html lang="hi">"#;
    assert!(first.0.starts_with(opening) && first.2.is_some());
    assert!(ok(&c, REVIEW, json!({"id":id})).await["html"].as_str().unwrap().starts_with(opening));
    enable(&c, id).await;
    ok(&c, SAVE, rearrange(&d)).await;
    let next = stored(&k, &link);
    assert_eq!(status(&c, id).await["published_version"], 2);
    assert!(next.0.starts_with(opening));
    assert_eq!(next.2, first.2);
    let old = ok(&c, REVIEW, json!({"id":id,"rollback":true})).await;
    ok(&c, UPDATE, json!({"id":id,"rollback":true,"content":old["content"]})).await;
    assert_eq!(stored(&k, &link), first);
}
