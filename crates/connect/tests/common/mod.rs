//! Shared test pieces: a stub outreach module and a tiny fixture-server helper.
#![allow(dead_code)]

pub mod gmail;

use chausar_kernel::{Ctx, Effect, Error, Kernel, Module, Op, Setup, testkit};
use serde_json::{Value, json};
use std::sync::{Arc, Mutex};

/// Records calls; `outreach.preflight` refuses any text containing "blocked", and the look made
/// as a message leaves refuses the chat `666000`, as if they had just said stop.
#[derive(Default, Clone)]
pub struct Outreach {
    pub calls: Arc<Mutex<Vec<(String, Value)>>>,
}
#[async_trait::async_trait]
impl Module for Outreach {
    fn name(&self) -> &'static str {
        "outreach_stub"
    }
    fn register(&self, s: &mut Setup) {
        s.provide(Arc::new(chausar_connect::inbox::SendGuard(|_, _, _, to, _, _| {
            if to == "666000" {
                return Err(Error::new(chausar_kernel::Code::Denied, "They asked you to stop."));
            }
            Ok(())
        })));
        for name in ["outreach.preflight", "consent.record", "suppression.add"] {
            let calls = self.calls.clone();
            s.ops.add(Op::new(Effect::Write, name, &format!("Stub {name}")), move |_: Ctx, i: Value| {
                let calls = calls.clone();
                async move {
                    calls.lock().unwrap().push((name.to_string(), i.clone()));
                    if name == "outreach.preflight" {
                        let blocked = i["text"].as_str().is_some_and(|t| t.contains("blocked"));
                        return Ok::<Value, Error>(if blocked {
                            json!({ "ok": false, "blocks": [{ "code": "suppressed", "message": "This address asked not to be contacted." }], "warnings": [] })
                        } else {
                            json!({ "ok": true, "blocks": [], "warnings": [] })
                        });
                    }
                    Ok(json!({ "ok": true }))
                }
            });
        }
    }
}
impl Outreach {
    pub fn named(&self, name: &str) -> Vec<Value> {
        self.calls.lock().unwrap().iter().filter(|(n, _)| n == name).map(|(_, v)| v.clone()).collect()
    }
}

pub async fn kernel(outreach: Option<Outreach>) -> Kernel {
    let mut mods: Vec<Box<dyn Module>> = vec![Box::new(chausar_connect::Connect::default())];
    if let Some(o) = outreach {
        mods.push(Box::new(o));
    }
    testkit::kernel(mods).await
}

pub async fn serve(router: axum::Router) -> String {
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = l.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(l, router).await.ok() });
    format!("http://{addr}")
}

pub fn hub(k: &Kernel) -> Arc<chausar_connect::hub::Hub> {
    k.ext::<chausar_connect::hub::Hub>().unwrap()
}

/// Sign in with a key form and return the connection id.
pub async fn connect(ctx: &Ctx, connector: &str, values: Value, config: Value) -> String {
    let step =
        ctx.call("connections.start", json!({ "connector": connector, "config": config })).await.unwrap();
    assert_eq!(step["step"], "form", "{step}");
    let id = step["connection_id"].as_str().unwrap().to_string();
    let done =
        ctx.call("connections.finish", json!({ "connection_id": id, "values": values })).await.unwrap();
    assert_eq!(done["step"], "done", "{done}");
    assert_eq!(done["connection"]["state"], "ready", "{done}");
    id
}

/// A connection marked ready straight in the database, for tests that never reach the service.
pub fn ready_connection(k: &Kernel, connector: &str, email: &str) -> String {
    use chausar_connect::connection::{self, ConnectionEvent, ConnectionMachine};
    let ws = testkit::first_workspace(k);
    k.db()
        .write(|tx| {
            let c = connection::create(
                tx,
                &ws,
                connector,
                email,
                chausar_connect::manifest::SignInKind::Oauth,
                &json!({}),
            )?;
            tx.advance::<ConnectionMachine>(&c.id, ConnectionEvent::Start, None)?;
            let c = connection::get(tx, &ws, &c.id)?;
            let who = chausar_connect::connector::Identity {
                id: email.into(),
                name: email.into(),
                email: Some(email.into()),
                handle: None,
            };
            let id = connection::ready(tx, &c, &who, None)?.id;
            // No real account behind it: nothing may poll it.
            tx.execute("DELETE FROM jobs WHERE kind='connect.poll'", [])?;
            Ok(id)
        })
        .unwrap()
}

/// Wait for something to happen, up to two minutes: a busy machine is slow, not wrong.
pub async fn eventually(what: &str, mut f: impl FnMut() -> bool) {
    let start = std::time::Instant::now();
    while !f() {
        assert!(start.elapsed() < std::time::Duration::from_secs(120), "timed out waiting for {what}");
        tokio::time::sleep(std::time::Duration::from_millis(15)).await;
    }
}

/// Move the clock on, a little at a time, until the thing being waited for has happened
/// (and not merely for a fixed number of steps), up to two minutes of real time.
pub async fn advance_until(k: &Kernel, what: &str, mut f: impl FnMut() -> bool) {
    let start = std::time::Instant::now();
    while !f() {
        assert!(start.elapsed() < std::time::Duration::from_secs(120), "timed out waiting for {what}");
        k.clock().advance(180_000);
        tokio::time::sleep(std::time::Duration::from_millis(60)).await;
    }
}

/// Whether any column of any table holds this text.
pub fn in_db(k: &chausar_kernel::Kernel, needle: &str) -> bool {
    k.db()
        .read(|c| {
            let tables: Vec<String> = c
                .prepare("SELECT name FROM sqlite_master WHERE type='table' AND name NOT LIKE 'sqlite_%'")?
                .query_map([], |r| r.get(0))?
                .collect::<Result<_, _>>()?;
            for t in tables {
                let cols: Vec<String> = match c.prepare(&format!("SELECT name FROM pragma_table_info('{t}')"))
                {
                    Ok(mut s) => s.query_map([], |r| r.get(0))?.collect::<Result<_, _>>()?,
                    Err(_) => continue,
                };
                for col in cols {
                    let Ok(mut s) = c.prepare(&format!("SELECT CAST(\"{col}\" AS TEXT) FROM \"{t}\"")) else {
                        continue;
                    };
                    let vals: Vec<Option<String>> =
                        s.query_map([], |r| r.get(0))?.filter_map(Result::ok).collect();
                    if vals.iter().flatten().any(|v| v.contains(needle)) {
                        return Ok(true);
                    }
                }
            }
            Ok(false)
        })
        .unwrap()
}

/// Check the same evidence path that Careers uses, with an independent sender
/// lookup that has no attestation for this provider delivery.
pub fn assert_sender_unverified(k: &Kernel, thread: &Value, message: &Value, address: &str) {
    use chausar_connect::inbox::direct_email::{self, SenderAuthentication};

    assert!(k.ext::<SenderAuthentication>().is_none());
    let lookup = SenderAuthentication(Box::new(|_, _, _, _| None));
    let ws = testkit::first_workspace(k);
    let result = k
        .db()
        .read(|db| {
            direct_email::reply(
                &lookup,
                db,
                &ws,
                thread.as_str().unwrap(),
                message.as_str().unwrap(),
                address,
                k.now(),
            )
        })
        .unwrap();
    assert!(result.is_none());
}
