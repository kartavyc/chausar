//! Microsoft Graph stand-in on loopback. The real selection, poll, inbox and workflow operations
//! run against a temporary home; all addresses, credentials and messages are fictional.

use chausar_connect::{Connect, connection};
use chausar_kernel::{Actor, Code, Ctx, Kernel, Module, Role, Secret, testkit};
use chausar_workflows::Workflows;
use serde_json::{Value, json};
use std::sync::{Arc, Mutex};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::TcpListener;
use tokio::sync::Notify;

const STATUS: &str = "connections.outlook_folder_status";
const CHOOSE: &str = "connections.outlook_choose_folder";
const LIST: &str = "connections.outlook_folders";
const OLD: &str = "2026-01-04T18:00:00Z";
const NEW: &str = "2026-01-05T04:30:01Z";

#[derive(Default)]
struct Graph {
    calls: Mutex<Vec<String>>,
    phase: Mutex<u8>,
    entered: Notify,
    release: Notify,
}

fn folder(id: &str, label: &str, children: u64) -> Value {
    json!({"id":id,"displayName":label,"childFolderCount":children,"isHidden":false})
}

fn message(id: &str, folder: &str, received: &str) -> Value {
    json!({"id":id,"conversationId":format!("thread-{id}"),"parentFolderId":folder,
        "receivedDateTime":received,"isDraft":false})
}

impl Graph {
    async fn get(&self, base: &str, method: &str, target: &str, headers: &str) -> (u16, String) {
        assert_eq!(method, "GET");
        assert!(
            headers.lines().any(|line| line.eq_ignore_ascii_case("authorization: Bearer synthetic-graph"))
        );
        self.calls.lock().unwrap().push(target.to_owned());
        let (path, query) = target.split_once('?').unwrap_or((target, ""));
        let phase = *self.phase.lock().unwrap();
        let result = match path {
            "/v1.0/me" => json!({
                "id":if phase == 6 {"different"} else {"account"},
                "displayName":"Quote Desk","mail":"desk@shop.test"
            }),
            "/v1.0/me/mailFolders" => {
                json!({"value":[folder("id-inbox","Inbox",1), folder("id-drafts","Drafts",0), {
                    "id":"id-hidden","displayName":"Hidden","childFolderCount":0,"isHidden":true
                }], "@odata.nextLink":format!("{base}{path}?page=2")})
            }
            "/v1.0/me/mailFolders/id-inbox/childFolders" => {
                json!({"value":[folder("id-quotes","Quotes",0)]})
            }
            "/v1.0/me/mailFolders/inbox/messages/delta"
            | "/v1.0/me/mailFolders/id-quotes/messages/delta"
            | "/v1.0/me/mailFolders/id-archive/messages/delta" => {
                assert!(headers.contains(r#"prefer: IdType="ImmutableId""#));
                let url = format!("{base}{path}");
                let items = if path.contains("/inbox/") {
                    match phase {
                        3 => vec![message("fresh", "id-inbox", NEW), message("inbox-only", "id-inbox", NEW)],
                        4 => vec![message("after-inbox", "id-inbox", NEW)],
                        _ => vec![],
                    }
                } else if path.contains("/id-archive/") {
                    if phase == 7 { vec![message("archive-only", "id-archive", NEW)] } else { vec![] }
                } else {
                    match phase {
                        0 if query != "p=2" => {
                            return (
                                200,
                                json!({"value":[message("historical", "id-quotes", OLD)],
                                "@odata.nextLink":format!("{url}?p=2")})
                                .to_string(),
                            );
                        }
                        1 => vec![message("fresh", "id-quotes", NEW), message("robot", "id-quotes", NEW)],
                        2 => {
                            return (
                                200,
                                json!({"value":[],"@odata.nextLink":
                                format!("{base}/v1.0/me/messages/private/$value?cursor=other")})
                                .to_string(),
                            );
                        }
                        4 => {
                            assert_eq!(query, "cursor=1", "resume from the last good Quotes delta");
                            vec![
                                message("inbox-only", "id-quotes", NEW),
                                message("copied-inbox", "id-quotes", NEW),
                            ]
                        }
                        5 => {
                            self.entered.notify_one();
                            self.release.notified().await;
                            vec![message("after-disable", "id-quotes", NEW)]
                        }
                        _ => vec![],
                    }
                };
                json!({"value":items, "@odata.deltaLink":format!("{url}?cursor={phase}")})
            }
            "/v1.0/me/messages/private/$value" => panic!("followed a delta link to the wrong endpoint"),
            _ if path.starts_with("/v1.0/me/messages/") => {
                assert!(headers.contains(r#"prefer: IdType="ImmutableId""#));
                let id = path.split('/').nth(4).unwrap();
                assert_ne!(id, "historical", "enrollment fetched old message content");
                let content_id = if id == "copied-inbox" { "inbox-only" } else { id };
                let automatic =
                    if id == "robot" { "Auto-Submitted: no\r\naUtO-sUbMiTtEd: auto-replied\r\n" } else { "" };
                // A message can claim a sender's authentication status in MIME. This must stay unverified.
                return (
                    200,
                    format!(
                        "From: Pat <pat@shop.test>\r\nTo: desk@shop.test\r\nSubject: Quote\r\nMessage-ID: <{content_id}@shop.test>\r\nAuthentication-Results: attacker.test; dmarc=pass header.from=shop.test\r\n{automatic}\r\n{content_id}\r\n"
                    ),
                );
            }
            _ if path.starts_with("/v1.0/me/mailFolders/") => {
                json!({"id":format!("id-{}", path.rsplit('/').next().unwrap())})
            }
            _ => panic!("Unexpected Graph fixture request: {target}"),
        };
        let result = if path == "/v1.0/me/mailFolders" && query == "page=2" {
            json!({"value":[folder("id-archive","Archive",0)]})
        } else {
            result
        };
        (200, result.to_string())
    }
}

async fn service() -> (String, Arc<Graph>) {
    let server = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}/v1.0", server.local_addr().unwrap());
    let origin = base.trim_end_matches("/v1.0").to_owned();
    let graph = Arc::new(Graph::default());
    let fixture = graph.clone();
    tokio::spawn(async move {
        while let Ok((socket, _)) = server.accept().await {
            let (fixture, origin) = (fixture.clone(), origin.clone());
            tokio::spawn(async move {
                let mut lines = BufReader::new(socket);
                let mut request = String::new();
                lines.read_line(&mut request).await.unwrap();
                let mut headers = String::new();
                loop {
                    let length = headers.len();
                    if lines.read_line(&mut headers).await.unwrap() == 0 || &headers[length..] == "\r\n" {
                        break;
                    }
                }
                let mut words = request.split_whitespace();
                let (status, body) =
                    fixture.get(&origin, words.next().unwrap(), words.next().unwrap(), &headers).await;
                let response = format!(
                    "HTTP/1.1 {status} OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
                    body.len()
                );
                lines.get_mut().write_all(response.as_bytes()).await.unwrap();
            });
        }
    });
    (base, graph)
}

fn modules() -> Vec<Box<dyn Module>> {
    vec![Box::new(chausar_server::ServerModule::default()), Box::new(Connect::default()), Box::new(Workflows)]
}

fn count(c: &Ctx, sql: &str) -> i64 {
    c.read(|db| Ok(db.query_row(sql, [], |r| r.get(0))?)).unwrap()
}

async fn inbox_checkpoint(c: &Ctx, phase: u8) {
    let suffix = format!("?cursor={phase}");
    testkit::eventually(&format!("Inbox delta checkpoint {phase}"), || {
        c.read(|db| {
            Ok(connection::cursor(db, "con_outlook")?.is_some_and(|v| {
                v["primed"] == true && v["link"].as_str().is_some_and(|link| link.ends_with(&suffix))
            }))
        })
        .unwrap()
    })
    .await;
}

async fn archive_checkpoint(c: &Ctx, phase: u8) {
    let suffix = format!("%?cursor={phase}");
    testkit::eventually(&format!("Archive delta checkpoint {phase}"), || {
        c.read(|db| {
            Ok(db.query_row(
                "SELECT EXISTS(SELECT 1 FROM mail_folder_sync
                 WHERE folder_id='id-archive' AND delayed=0 AND cursor LIKE ?)",
                [&suffix],
                |r| r.get::<_, bool>(0),
            )?)
        })
        .unwrap()
    })
    .await;
}

fn account() -> Value {
    json!({"connection_id":"con_outlook","account_id":"account"})
}

fn choose(id: &str, on: bool) -> Value {
    json!({"connection_id":"con_outlook","account_id":"account","folder_id":id,"enabled":on})
}

async fn fixture() -> (Kernel, Arc<Graph>) {
    let (base, graph) = service().await;
    let k = testkit::kernel(modules()).await;
    let c = testkit::owner(&k);
    let ws = c.workspace().unwrap();
    c.write(|tx| {
        tx.execute(
            "INSERT INTO connections(id,workspace_id,connector,label,method,state,scopes,config,account,created_at,updated_at)
             VALUES('con_outlook',?,'outlook','Quotes','oauth','ready','[]',?,?,0,0)",
            [ws, &json!({"base_url":base,"poll_seconds":5}).to_string(),
                &json!({"id":"account","name":"Quote Desk","email":"desk@shop.test"}).to_string()],
        )?;
        k.vault().put(tx, &connection::secret_name("con_outlook", "access_token"), &Secret::new("synthetic-graph"))?;
        Ok(())
    }).unwrap();
    (k, graph)
}

#[tokio::test(flavor = "multi_thread")]
async fn owner_enrolls_real_folders_and_mail_can_start_a_workflow_only_on_its_first_arrival() {
    let (k, graph) = fixture().await;
    let c = testkit::owner(&k);
    let ws = c.workspace().unwrap();
    c.write(|tx| {
        tx.execute(
            "INSERT INTO devices(id,name,role,token_hash,created_at,workspaces) VALUES('dev_test','Phone','member','hash',0,?)",
            [json!([ws]).to_string()],
        )?;
        Ok(())
    }).unwrap();
    let member = k.ctx(Actor::Person { device_id: "dev_test".into(), role: Role::Member }, Some(ws));
    let selection = choose("id-quotes", true);
    assert_eq!(member.call(CHOOSE, selection.clone()).await.unwrap_err().code, Code::Denied);
    let agent = testkit::agent(&k, "agt_test");
    assert!(agent.call(CHOOSE, selection.clone()).await.is_err());
    assert!(graph.calls.lock().unwrap().is_empty());

    let options = c.call(LIST, account()).await.unwrap();
    assert_eq!(options[0]["id"], "id-archive");
    assert_eq!(options[1]["path"], json!(["Inbox", "Quotes"]));
    assert_eq!(options.as_array().unwrap().len(), 2);
    for bad in ["id-drafts", "id-hidden", "id-inbox", "../elsewhere"] {
        assert_eq!(c.call(CHOOSE, choose(bad, true)).await.unwrap_err().code, Code::InvalidInput);
    }
    assert_eq!(
        c.call(
            CHOOSE,
            json!({
                "connection_id":"con_outlook","account_id":"different","folder_id":"id-quotes","enabled":true
            })
        )
        .await
        .unwrap_err()
        .code,
        Code::Conflict
    );
    assert_eq!(c.call(STATUS, account()).await.unwrap(), json!([]));

    let workflow = c
        .call(
            "workflows.save",
            json!({"title":"Sort quotes","definition":{
                "nodes":[{"id":"start","kind":"trigger","config":{"on":"message","channel":"outlook",
                    "mailbox": account(), "folder_id":"id-quotes","sender":"@shop.test","subject":"Quote"}},
                    {"id":"finish","kind":"end","config":{"result":"{{ trigger.folder_ids }}"}}],
                "edges":[{"from":"start","to":"finish"}]
            }}),
        )
        .await
        .unwrap();
    c.call("workflows.publish", json!({"id":workflow["id"],"hash":workflow["hash"]})).await.unwrap();

    // A real connection's Inbox job predates any folder the owner adds later.
    c.write(|tx| chausar_connect::poll::enqueue(tx, &connection::get(tx, ws, "con_outlook")?)).unwrap();
    inbox_checkpoint(&c, 0).await;
    k.clock().advance(1);
    c.call(CHOOSE, selection.clone()).await.unwrap();
    k.clock().advance(1);
    c.call(CHOOSE, choose("id-archive", true)).await.unwrap();
    testkit::eventually("all historical pages checked", || {
        count(
            &c,
            "SELECT count(*) FROM mail_folder_sync WHERE cursor LIKE '%cursor=0' AND checked_at IS NOT NULL",
        ) == 2
    })
    .await;
    let prior = c.call(STATUS, account()).await.unwrap();
    assert_eq!(
        c.call(CHOOSE, selection.clone()).await.unwrap(),
        prior,
        "repeat enrollment retains its cursor"
    );
    assert_eq!(count(&c, "SELECT count(*) FROM inbox_messages"), 0);
    assert_eq!(count(&c, "SELECT count(*) FROM inbox_seen"), 0);

    // Simulate upgrading jobs that shared the Inbox lane. Keep their saved checkpoints.
    c.write(|tx| {
        assert_eq!(
            tx.execute("UPDATE jobs SET lane='poll:con_outlook' WHERE kind='connect.outlook_folder'", [])?,
            2
        );
        Ok(())
    })
    .unwrap();
    let home = k.home().clone();
    let clock = k.clock().clone();
    k.shutdown().await;
    drop(c);
    drop(k);
    let k = testkit::open(home, clock, modules());
    k.start().await.unwrap();
    let c = testkit::owner(&k);
    assert_eq!(c.call(STATUS, account()).await.unwrap(), prior);
    *graph.phase.lock().unwrap() = 1;
    k.clock().advance(5_000);
    testkit::eventually("account and folder trigger finishes", || {
        count(&c, "SELECT count(*) FROM workflow_runs WHERE state='done'") == 1
            && count(&c, "SELECT count(*) FROM inbox_messages") == 2
    })
    .await;
    // Finish the other polls at this clock tick before the fixture advances to the next phase.
    inbox_checkpoint(&c, 1).await;
    archive_checkpoint(&c, 1).await;
    assert_eq!(
        count(
            &c,
            "SELECT count(*) FROM inbox_messages WHERE external_id='robot' AND json_extract(meta,'$.automatic')=1"
        ),
        1
    );
    assert_eq!(
        count(
            &c,
            "SELECT count(*) FROM inbox_messages WHERE json_extract(meta,'$.outlook_received_at') IS NOT NULL"
        ),
        0
    );

    // An unexpected continuation leaves the last good position intact.
    *graph.phase.lock().unwrap() = 2;
    k.clock().advance(5_000);
    testkit::eventually("a bad continuation is shown as delayed", || {
        count(&c, "SELECT count(*) FROM mail_folder_sync WHERE delayed=1 AND cursor LIKE '%cursor=1'") == 1
    })
    .await;
    assert!(!graph.calls.lock().unwrap().iter().any(|url| url.contains("private")));
    archive_checkpoint(&c, 2).await;
    inbox_checkpoint(&c, 2).await;

    // The Inbox advances independently. A move in either direction keeps the same immutable ID.
    *graph.phase.lock().unwrap() = 3;
    k.clock().advance(5_000);
    testkit::eventually("Inbox still polls with a delayed folder", || {
        count(&c, "SELECT count(*) FROM inbox_messages WHERE external_id='inbox-only'") == 1
    })
    .await;
    assert_eq!(count(&c, "SELECT count(*) FROM inbox_messages WHERE external_id='fresh'"), 1);
    *graph.phase.lock().unwrap() = 4;
    k.clock().advance(300_000);
    testkit::eventually("the selected cursor resumed", || {
        count(&c, "SELECT count(*) FROM mail_folder_sync WHERE folder_id='id-quotes' AND delayed=0 AND cursor LIKE '%cursor=4'") == 1
    })
    .await;
    inbox_checkpoint(&c, 4).await;
    assert_eq!(count(&c, "SELECT count(*) FROM inbox_messages WHERE external_id='inbox-only'"), 1);
    assert_eq!(count(&c, "SELECT count(*) FROM inbox_messages WHERE external_id='copied-inbox'"), 0);
    assert_eq!(
        count(
            &c,
            "SELECT count(*) FROM inbox_seen WHERE external_id='copied-inbox' AND message_id IS NOT NULL"
        ),
        1
    );
    assert_eq!(count(&c, "SELECT count(*) FROM workflow_runs"), 1);

    *graph.phase.lock().unwrap() = 5;
    k.clock().advance(5_000);
    tokio::time::timeout(std::time::Duration::from_secs(10), graph.entered.notified()).await.unwrap();
    c.call(CHOOSE, choose("id-quotes", false)).await.unwrap();
    graph.release.notify_one();
    testkit::eventually("the removed folder job stopped", || {
        count(&c, "SELECT count(*) FROM jobs WHERE kind='connect.outlook_folder' AND state='done'") == 1
    })
    .await;
    let remaining = c.call(STATUS, account()).await.unwrap();
    assert_eq!(remaining.as_array().unwrap().len(), 1);
    assert_eq!(remaining[0]["id"], "id-archive");
    assert_eq!(count(&c, "SELECT count(*) FROM inbox_messages WHERE external_id='after-disable'"), 0);
    assert_eq!(count(&c, "SELECT count(*) FROM workflow_runs"), 1);
    k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn outlook_rechecks_the_provider_account_before_reading_a_selected_folder() {
    let (k, graph) = fixture().await;
    let c = testkit::owner(&k);
    c.call(CHOOSE, choose("id-archive", true)).await.unwrap();
    testkit::eventually("the Archive checkpoint", || {
        count(&c, "SELECT count(*) FROM mail_folder_sync WHERE cursor LIKE '%cursor=0'") == 1
    })
    .await;
    let before = graph.calls.lock().unwrap().iter().filter(|p| p.contains("/id-archive/messages")).count();
    *graph.phase.lock().unwrap() = 6;
    k.clock().advance(5_000);
    testkit::eventually("account mismatch delays the selected folder", || {
        count(&c, "SELECT count(*) FROM mail_folder_sync WHERE delayed=1 AND cursor LIKE '%cursor=0'") == 1
    })
    .await;
    assert_eq!(
        graph.calls.lock().unwrap().iter().filter(|p| p.contains("/id-archive/messages")).count(),
        before
    );
    assert_eq!(c.call(LIST, account()).await.unwrap_err().code, Code::Conflict);
    k.shutdown().await;
}
