//! Workspace rows travel, the sign-in belongs to the engine. No provider or worker
//! is needed to decide whether an owner must reconnect.
use chausar_connect::{
    Conn, Connect, Connector, Identity,
    adapters::telegram::Telegram,
    connection::{self, ConnectionEvent, ConnectionMachine, ConnectionState, secret_name},
    manifest::{Manifest, SignInKind},
};
use chausar_kernel::{
    Actor, Clock, Code, Ctx, Kernel, Result, Secret,
    hold::{self, Keep, Why},
    testkit,
};
use chausar_server::{
    ServerModule,
    transfer::{self, pack},
};
use serde_json::{Value, json};
use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
};

struct Bot {
    telegram: Telegram,
    checks: AtomicUsize,
}

#[async_trait::async_trait]
impl Connector for Bot {
    fn manifest(&self) -> &Manifest {
        self.telegram.manifest()
    }
    async fn identify(&self, c: &Conn) -> Result<Identity> {
        self.checks.fetch_add(1, Ordering::SeqCst);
        c.secret("token")?;
        Ok(Identity { id: "42".into(), name: "Test bot".into(), ..Default::default() })
    }
    async fn call(&self, _: &Conn, _: &str, _: Value) -> Result<Value> {
        panic!("no work should run")
    }
}

fn engine(home: chausar_kernel::Home, bot: &Arc<Bot>) -> Kernel {
    testkit::open(
        home,
        Clock::manual(testkit::START),
        vec![Box::new(ServerModule::default()), Box::new(Connect::with(vec![bot.clone()]))],
    )
}

async fn restart(old: &Kernel, bot: &Arc<Bot>) -> Kernel {
    let home = testkit::power_cut(old).home(old).await;
    let k = engine(home, bot);
    k.start().await.unwrap();
    k
}

async fn get(c: &Ctx, id: &str) -> Value {
    c.call("connections.get", json!({"id":id})).await.unwrap()
}

async fn reconnect(c: &Ctx, id: &str) {
    let step = c.call("connections.repair", json!({"id":id})).await.unwrap();
    assert_eq!(step["step"], "form");
    assert_eq!(step["connection_id"], id);
    let done = c
        .call("connections.finish", json!({"connection_id":id,"values":{"token":"local-fixture"}}))
        .await
        .unwrap();
    assert_eq!(done["connection"]["state"], "ready");
    assert!(done["connection"]["problem"].is_null());
}

#[tokio::test]
async fn a_move_expires_the_original_account_and_an_import_keeps_a_local_repair() {
    let bot = Arc::new(Bot { telegram: Telegram::new(), checks: AtomicUsize::new(0) });
    let source = engine(testkit::temp_home(), &bot);
    let from = testkit::owner(&source);
    let ws = from.workspace().unwrap();
    let signed = from
        .call(
            "connections.start",
            json!({
                "connector":"telegram","values":{"token":"source-fixture"},"config":{"poll_seconds":77}
            }),
        )
        .await
        .unwrap();
    let id = signed["connection_id"].as_str().unwrap();
    let name = secret_name(id, "token");
    let preview = source.db().read(|db| source.waking(db, ws)).unwrap();
    for (moving, repair_while_held) in [(true, false), (false, false), (false, true)] {
        let target = engine(testkit::temp_home(), &bot);
        let owner = testkit::owner(&target);
        owner.write(|tx| chausar_kernel::base::set_setting(tx, "language", &json!("hi"))).unwrap();
        let ticket = if moving {
            Some(owner.call("transfer.expect", json!({"workspace_id":ws})).await.unwrap())
        } else {
            None
        };
        let file = source.home().root().join(if moving { "move.chausar" } else { "copy.chausar" });
        let packed =
            pack::export(&source, ws, ticket.as_ref().and_then(|t| t["ticket"].as_str()), &file).unwrap();
        assert!(!packed.rows.contains_key("secrets"));
        assert!(!String::from_utf8_lossy(&std::fs::read(&file).unwrap()).contains("source-fixture"));
        let file_id = transfer::receive_file(&target, &file).unwrap();
        let imported = owner.call("transfer.import", json!({"file_id":file_id})).await.unwrap();
        assert_eq!(imported["moving"], moving);
        assert!(target.is_held(ws));
        assert!(target.vault().get(&name).unwrap().is_none());
        let here = target.ctx(Actor::Owner, Some(ws));
        if repair_while_held {
            reconnect(&here, id).await;
        }
        let checks = bot.checks.load(Ordering::SeqCst);
        target.wake("owner", ws, &preview.content, &Keep { all: true, ids: vec![] }).unwrap();
        assert_eq!(bot.checks.load(Ordering::SeqCst), checks);
        let row = get(&here, id).await;
        assert_eq!(row["account"], signed["connection"]["account"]);
        assert_eq!(row["config"], signed["connection"]["config"]);
        assert!(!row.to_string().contains("source-fixture"));
        let target = if repair_while_held {
            target
        } else {
            assert_eq!(row["state"], "expired");
            assert_eq!(row["problem"], "Open Connections and sign in again.");
            assert_eq!(here.call("connections.list", json!({})).await.unwrap()[0]["state"], "expired");
            let card = &here.call("connectors.list", json!({})).await.unwrap()["connectors"][0];
            assert_eq!(card["connected"], false);
            assert_eq!(
                here.call("connections.test", json!({"id":id})).await.unwrap_err().code,
                Code::NotAllowedNow
            );
            assert!(target.vault().get(&name).unwrap().is_none());
            assert_eq!(bot.checks.load(Ordering::SeqCst), checks);
            let target = restart(&target, &bot).await;
            let here = target.ctx(Actor::Owner, Some(ws));
            assert_eq!(get(&here, id).await["state"], "expired");
            reconnect(&here, id).await;
            target
        };
        let here = target.ctx(Actor::Owner, Some(ws));
        assert_eq!(get(&here, id).await["state"], "ready");
        assert!(target.vault().get(&name).unwrap().is_some());
        let restarted = restart(&target, &bot).await;
        let row = get(&restarted.ctx(Actor::Owner, Some(ws)), id).await;
        assert_eq!(row["state"], "ready");
        assert_eq!(row["config"]["poll_seconds"], 77);
        let language = restarted.db().read(|db| chausar_kernel::base::setting(db, "language")).unwrap();
        assert_eq!(language, Some(json!("hi")));
        restarted.shutdown().await;
    }
    assert_eq!(get(&from, id).await["state"], "ready");
    assert!(source.vault().get(&name).unwrap().is_some());
    source.shutdown().await;
}

// Seed the state left by an older version, without a running poller.
fn account(k: &Kernel, connector: &str, method: SignInKind, fields: &[&str]) -> String {
    let ws = testkit::first_workspace(k);
    k.db()
        .write(|tx| {
            let row = connection::create(tx, &ws, connector, "Test", method, &json!({}))?;
            tx.advance::<ConnectionMachine>(&row.id, ConnectionEvent::Start, None)?;
            let who = Identity { id: "42".into(), name: "Test".into(), ..Default::default() };
            connection::ready(tx, &row, &who, None)?;
            tx.execute("DELETE FROM jobs WHERE dedupe=?", [format!("poll:{}", row.id)])?;
            for field in fields {
                k.vault().put(tx, &secret_name(&row.id, field), &Secret::new("local-fixture"))?;
            }
            Ok(row.id)
        })
        .unwrap()
}

#[tokio::test]
async fn startup_repairs_a_previous_move_before_polling_and_only_once() {
    let open = |home| testkit::open(home, Clock::manual(testkit::START), vec![Box::new(Connect::default())]);
    let old = open(testkit::temp_home());
    let id = account(&old, "telegram", SignInKind::BotToken, &["unrelated"]);
    let mut home = testkit::power_cut(&old).home(&old).await;
    for _ in 0..2 {
        let k = open(home);
        k.start().await.unwrap();
        let row = get(&testkit::owner(&k), &id).await;
        assert_eq!(row["state"], "expired");
        assert!(row["problem"].as_str().unwrap().contains("sign in again"));
        k.db()
            .read(|db| {
                assert!(!db.prepare("SELECT 1 FROM jobs WHERE kind='connect.poll'")?.exists([])?);
                let n: i64 = db.query_row(
                    "SELECT count(*) FROM transitions WHERE entity_id=? AND event='expire'",
                    [&id],
                    |r| r.get(0),
                )?;
                assert_eq!(n, 1);
                Ok(())
            })
            .unwrap();
        home = testkit::power_cut(&k).home(&k).await;
    }
}

#[tokio::test]
async fn restore_checks_the_selected_method_and_leaves_other_states_alone() {
    use SignInKind::*;
    let k = testkit::open(
        testkit::temp_home(),
        Clock::manual(testkit::START),
        vec![Box::new(Connect::default())],
    );
    let ws = testkit::first_workspace(&k);
    let missing = [
        account(&k, "mail", Password, &[]),
        account(&k, "gmail", Oauth, &["client_secret"]),
        account(&k, "github", DeviceCode, &["device_code", "token"]),
        account(&k, "slack", BotToken, &["token"]),
    ];
    let working = [
        account(&k, "rss", None, &[]),
        account(&k, "gmail", Oauth, &["access_token"]),
        account(&k, "github", ApiKey, &["token"]),
        account(&k, "github", DeviceCode, &["access_token"]),
        account(&k, "slack", BotToken, &["token", "app_token"]),
        account(&k, "outlook", Oauth, &["refresh_token"]),
    ];
    let pending = k
        .db()
        .write(|tx| {
            tx.advance::<ConnectionMachine>(&missing[0], ConnectionEvent::Problem, Some("offline"))?;
            let row = connection::create(tx, &ws, "telegram", "New bot", BotToken, &json!({}))?;
            tx.advance::<ConnectionMachine>(&row.id, ConnectionEvent::Start, Option::None)?;
            hold::put(tx, &ws, Why::PutBack)?;
            Ok(row.id)
        })
        .unwrap();
    let seen = k.db().read(|db| k.waking(db, &ws)).unwrap();
    assert!(!seen.items.iter().any(|item| item.id == format!("connect:connection:{}", working[0])));
    k.wake("owner", &ws, &seen.content, &Keep::default()).unwrap();
    k.db()
        .read(|db| {
            for id in &missing {
                assert_eq!(connection::get(db, &ws, id)?.state, ConnectionState::Expired);
            }
            for id in &working {
                assert_eq!(connection::get(db, &ws, id)?.state, ConnectionState::Ready);
            }
            assert_eq!(connection::get(db, &ws, &pending)?.state, ConnectionState::SigningIn);
            assert!(!db.prepare("SELECT 1 FROM jobs WHERE kind='connect.poll'")?.exists([])?);
            Ok(())
        })
        .unwrap();
    k.shutdown().await;
}
