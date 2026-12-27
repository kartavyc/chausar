//! Exercise a protected device against an invented HTTPS origin. In this test
//! build only, its requests go to a loopback server with a controllable reply.
use super::*;
use axum::{Json, Router, extract::State, routing::get};
use chausar_kernel::{
    kernel::OwnerDevice,
    rusqlite::OptionalExtension,
    testkit::{self, START},
};
use serde_json::{Value, json};
use std::sync::{
    Arc,
    atomic::{AtomicI64, Ordering},
};
use tokio::sync::Notify;

struct Endpoint(chausar_net::Url);

pub(super) fn endpoint(ctx: &Ctx, c: &BillingConnection) -> chausar_net::Url {
    assert_eq!(c.origin, "https://billing.example.test");
    ctx.k.ext::<Endpoint>().unwrap().0.clone()
}

impl Module for Endpoint {
    fn name(&self) -> &'static str {
        "fixture"
    }

    fn register(&self, s: &mut Setup) {
        s.provide(Arc::new(Self(self.0.clone())));
        s.provide(Arc::new(OwnerDevices(|db, id| {
            Ok(db
                .query_row(
                    "SELECT grant_id FROM devices WHERE id=? AND role='owner' AND revoked IS NULL",
                    [id],
                    |row| Ok(OwnerDevice { name: "Phone".into(), grant: row.get(0)? }),
                )
                .optional()?)
        })));
    }
}

#[derive(Default)]
struct Provider {
    revision: AtomicI64,
    waiting: Notify,
    release: Notify,
}

async fn report(State(p): State<Arc<Provider>>) -> Json<Value> {
    p.waiting.notify_one();
    p.release.notified().await;
    Json(json!({
        "account":"one","server":"here","revision":p.revision.load(Ordering::Relaxed),
        "as_of":START,"live":true,"subscription":"active",
        "plans":[],"transactions":[],"usage":[],"server_credits":42,
        "actions":[{"kind":"manage","path":"/review/account"}]
    }))
}

async fn fixture() -> (Ctx, Ctx, Arc<Provider>, Value) {
    let p = Arc::new(Provider::default());
    let app = Router::new().route("/v1/billing/snapshot", get(report)).with_state(p.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = origin(&format!("http://{}", listener.local_addr().unwrap())).unwrap();
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    let k = testkit::kernel(vec![Box::new(Billing), Box::new(Endpoint(url))]).await;
    let host = testkit::owner(&k);
    host.write(|tx| {
        tx.execute_batch(
            "CREATE TABLE devices (id TEXT, role TEXT, grant_id TEXT, revoked INTEGER);
             INSERT INTO devices VALUES ('phone','owner','first',NULL);",
        )?;
        Ok(())
    })
    .unwrap();
    let phone = host.clone().with_device(Some("phone"), true).with_remote_origin(true);
    let setup = json!({"origin":"https://billing.example.test","account":"one","server":"here","token":new_id("test")});
    (host, phone, p, setup)
}

async fn connected(phone: &Ctx, p: &Provider, setup: Value) -> Value {
    p.revision.store(1, Ordering::Relaxed);
    p.release.notify_one();
    phone.call("billing.connect", setup).await.unwrap();
    p.waiting.notified().await;
    phone.call("billing.connection", json!({})).await.unwrap()["id"].clone()
}

#[tokio::test]
async fn provider_replies_require_the_same_uninterrupted_owner_grant() {
    for restore in [false, true] {
        for op in ["billing.connect", "billing.snapshot", "billing.review"] {
            let (host, phone, p, setup) = fixture().await;
            let input = if op == "billing.connect" {
                setup
            } else {
                let id = connected(&phone, &p, setup).await;
                if op == "billing.snapshot" {
                    json!({"connection":id,"after":1})
                } else {
                    json!({"connection":id,"kind":"manage","revision":1})
                }
            };
            // A review must also be denied when the revision stays the same
            // and the only result would be a link, with no vault write.
            if op != "billing.review" {
                p.revision.store(2, Ordering::Relaxed);
            }
            let pending = tokio::spawn(async move { phone.call(op, input).await });
            tokio::time::timeout(std::time::Duration::from_secs(5), p.waiting.notified()).await.unwrap();
            host.write(|tx| {
                if restore {
                    tx.execute("UPDATE devices SET role='viewer'", [])?;
                    tx.execute("UPDATE devices SET role='owner',grant_id='second'", [])?;
                } else {
                    tx.execute("UPDATE devices SET revoked=1", [])?;
                }
                Ok(())
            })
            .unwrap();
            p.release.notify_one();
            assert_eq!(pending.await.unwrap().unwrap_err().code, Code::Denied, "{op}, restore={restore}");
            let after = host.read(|db| saved(&host, db)).unwrap();
            assert_eq!(after.map(|s| s.revision), (op != "billing.connect").then_some(1));
            let tokens: i64 = host
                .read(|db| {
                    Ok(db.query_row(
                        "SELECT count(*) FROM secrets WHERE name LIKE 'billing:%:token'",
                        [],
                        |r| r.get(0),
                    )?)
                })
                .unwrap();
            assert_eq!(tokens, i64::from(op != "billing.connect"));
            host.k.shutdown().await;
        }
    }
}

#[tokio::test]
async fn only_the_host_or_a_protected_current_owner_can_use_the_connection() {
    let (host, phone, p, setup) = fixture().await;
    let id = connected(&phone, &p, setup.clone()).await;
    let review = json!({"connection":id,"kind":"manage","revision":1});
    p.release.notify_one();
    assert_eq!(
        phone.call("billing.review", review.clone()).await.unwrap(),
        "https://billing.example.test/review/account?account=one&server=here&revision=1"
    );
    let unprotected = host.clone().with_device(Some("phone"), false);
    assert_eq!(unprotected.call("billing.connection", json!({})).await.unwrap_err().code, Code::Denied);
    host.write(|tx| {
        tx.execute("UPDATE devices SET role='member'", [])?;
        Ok(())
    })
    .unwrap();
    for denied in [
        phone,
        host.clone().with_remote_origin(true),
        unprotected,
        host.clone().with_device(Some("missing"), true),
    ] {
        for (op, input) in [
            ("billing.connection", json!({})),
            ("billing.connect", setup.clone()),
            ("billing.snapshot", json!({"connection":id})),
            ("billing.review", review.clone()),
            ("billing.disconnect", json!({"id":id})),
        ] {
            assert_eq!(denied.call(op, input).await.unwrap_err().code, Code::Denied, "{op}");
        }
    }
    host.call("billing.disconnect", json!({"id":id})).await.unwrap();
    host.k.shutdown().await;
}
