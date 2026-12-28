use crate::ServerModule;
use chausar_kernel::rusqlite::params;
use chausar_kernel::{Actor, Autonomy, Code, Ctx, Kernel, NewEvent, Reach, Role, hold, testkit};
use serde_json::{Value, json};

const EXPORT: &str = "audit.team_export";
const SCOPE: &str = "audit.team_scope";

struct Fixture {
    k: Kernel,
    shared: String,
    personal: String,
    other: String,
    independent: String,
}

impl Fixture {
    async fn start() -> Self {
        let k = testkit::kernel(vec![Box::new(ServerModule::default())]).await;
        let independent = testkit::first_workspace(&k);
        let team = testkit::owner(&k)
            .call(
                "devices.team_create",
                json!({
                    "id":"workshop-team", "shared":{"name":"Workshop"},
                    "first_name":"Lee", "first":{"name":"Lee personal"},
                    "second_name":"Uma", "second":{"name":"Uma personal"}
                }),
            )
            .await
            .unwrap();
        let shared = team["shared_id"].as_str().unwrap().to_owned();
        let personal = team["first_id"].as_str().unwrap().to_owned();
        let other = team["second_id"].as_str().unwrap().to_owned();
        k.db()
            .write(|tx| {
                for (id, role, room) in [
                    ("one", "member", Some(&personal)),
                    ("two", "member", Some(&other)),
                    ("unconfirmed", "member", None),
                    ("viewer", "viewer", Some(&personal)),
                    ("admin", "owner", None),
                ] {
                    let mut rooms = vec![&shared, &independent];
                    rooms.extend(room);
                    tx.execute(
                        "INSERT INTO devices(id,name,role,token_hash,created_at,team_room,workspaces)
                     VALUES(?,'Same name',?,?,?,?,?)",
                        params![id, role, id, tx.now, room, serde_json::to_string(&rooms)?],
                    )?;
                }
                Ok(())
            })
            .unwrap();
        Self { k, shared, personal, other, independent }
    }

    fn owner(&self) -> Ctx {
        self.k.ctx(Actor::Owner, Some(&self.shared))
    }

    fn member(&self) -> Ctx {
        self.k
            .ctx(Actor::Person { device_id: "one".into(), role: Role::Member }, Some(&self.shared))
            .with_device(Some("one"), true)
    }

    fn emit(&self, actor: &str, room: &str, topic: &str, data: Value) -> i64 {
        self.k
            .db()
            .write_as(actor, |tx| tx.emit(NewEvent::new(room, topic, "created", "private-label", data)))
            .unwrap()
    }

    fn exports(&self) -> i64 {
        self.k
            .db()
            .read(|db| {
                Ok(db.query_row("SELECT count(*) FROM events WHERE topic='audit_log'", [], |r| r.get(0))?)
            })
            .unwrap()
    }
}

fn lines(result: &Value) -> Vec<Value> {
    let text = result["jsonl"].as_str().unwrap();
    assert!(text.is_empty() || text.ends_with('\n'));
    assert!(text.len() <= 192 * 1024);
    let entries: Vec<Value> = text.lines().map(|s| serde_json::from_str(s).unwrap()).collect();
    assert_eq!(result["count"], entries.len());
    assert!(entries.windows(2).all(|w| w[0]["seq"].as_i64() > w[1]["seq"].as_i64()));
    entries
}

#[tokio::test]
async fn only_current_team_and_visible_actor_metadata_is_downloaded() {
    let f = Fixture::start().await;
    let member = f.member();
    assert_eq!(member.call(SCOPE, json!({})).await.unwrap(), json!({"own_only":true,"limit":500}));
    assert_eq!(f.exports(), 0);
    let old = f.emit("person:one", &f.shared, "tasks", json!({}));
    f.k.db()
        .write(|tx| {
            tx.execute("UPDATE events SET at=0 WHERE seq=?", [old])?;
            Ok(())
        })
        .unwrap();
    let oversized = f.emit("person:one", &f.shared, "tasks", json!({"note": "x".repeat(65_536)}));
    let first = f.emit("person:one", &f.personal, "tasks", json!({"title":"private-text"}));
    let second = f.emit("person:one", &f.shared, "messages", json!({"link":"private-url"}));
    f.emit("person:one", &f.independent, "tasks", json!({}));
    f.emit("person:one", &f.shared, "tasks", json!({"reference":f.other}));
    f.emit("person:one", &f.shared, "browser_tabs", json!({}));
    f.emit("person:one", &f.shared, "chat_follow_ups", json!({}));
    f.emit("person:one", &f.shared, "private-topic", json!({}));
    f.emit("system:private-name", &f.shared, "agents", json!({}));
    let peer = f.emit("person:two", &f.other, "tasks", json!({}));
    let peer_shared = f.emit("person:two", &f.shared, "messages", json!({}));
    let mine = member.call(EXPORT, json!({})).await.unwrap();
    let own = lines(&mine);
    assert_eq!(own.len(), 3);
    assert_eq!(own[0]["action"], "audit_log.exported");
    assert_eq!(own[1]["seq"], second);
    assert_eq!(own[2]["seq"], first);
    assert_eq!(own[1]["action"], "messages.created");
    assert_eq!(own[0]["actor"], own[1]["actor"]);
    assert!(!mine.to_string().contains("private"));
    assert!(!mine.to_string().contains("person:one"));
    assert_eq!(f.exports(), 1);
    let again = lines(&member.call(EXPORT, json!({})).await.unwrap());
    assert_eq!(again[0]["action"], "audit_log.exported");
    assert_eq!(again[0]["actor"], own[0]["actor"]);

    let owner = f.owner().with_device(Some("admin"), true);
    let all = owner.call(EXPORT, json!({})).await.unwrap();
    let team = lines(&all);
    assert!(team.iter().any(|event| event["seq"] == peer && event["workspace_id"] == f.other));
    assert!(team.iter().any(|event| event["seq"] == peer_shared && event["actor"] != own[0]["actor"]));
    assert!(team.iter().any(|event| event["seq"] == first));
    assert!(team.iter().all(|event| event["seq"] != old && event["seq"] != oversized));
    assert!(!all.to_string().contains(&f.independent));
    assert!(!all.to_string().contains("private"));
    assert!(team.iter().all(|event| event.as_object().unwrap().len() == 5));
    f.k.db().write(|tx| hold::put(tx, &f.other, hold::Why::Leaving)).unwrap();
    let active = owner.call(EXPORT, json!({})).await.unwrap();
    assert!(!active.to_string().contains(&f.other));
    assert_eq!(f.exports(), 4);
    f.k.shutdown().await;
}

#[tokio::test]
async fn a_page_cannot_change_the_reader_or_outlive_membership() {
    let f = Fixture::start().await;
    let member = f.member();
    let initial = lines(&member.call(EXPORT, json!({})).await.unwrap());
    assert_eq!(initial.len(), 1);
    assert_eq!(initial[0]["action"], "audit_log.exported");
    f.k.db()
        .write_as("person:one", |tx| {
            for _ in 0..501 {
                tx.emit(NewEvent::new(&f.shared, "tasks", "created", "task", json!({})))?;
            }
            Ok(())
        })
        .unwrap();
    let page = member.call(EXPORT, json!({})).await.unwrap();
    let rows = lines(&page);
    assert_eq!(rows.len(), 500);
    assert_eq!(page["next_before"], rows.last().unwrap()["seq"]);
    let input = json!({"before":page["next_before"]});
    let older = member.call(EXPORT, input.clone()).await.unwrap();
    let rest = lines(&older);
    assert_eq!(rest.len(), 3);
    assert!(rest[0]["seq"].as_i64() < page["next_before"].as_i64());
    assert_eq!(rest[2], initial[0]);
    assert!(older["next_before"].is_null());
    for invalid in [
        json!({"actor":"owner"}),
        json!({"team_id":"workshop-team"}),
        json!({"before":0}),
        json!({"limit":501}),
    ] {
        assert_eq!(member.call(EXPORT, invalid).await.unwrap_err().code, Code::InvalidInput);
    }
    f.k.db()
        .write(|tx| {
            tx.execute(
                "UPDATE devices SET agent_access=json_object(?,json('{}')) WHERE id='one'",
                [&f.personal],
            )?;
            Ok(())
        })
        .unwrap();
    assert!(member.call(EXPORT, input.clone()).await.is_err());
    f.k.db()
        .write(|tx| {
            tx.execute(
                "UPDATE devices SET agent_access=NULL,workspaces=json_array(?) WHERE id='one'",
                [&f.shared],
            )?;
            Ok(())
        })
        .unwrap();
    assert!(member.call(EXPORT, input.clone()).await.is_err());
    f.k.db()
        .write(|tx| {
            tx.execute(
                "UPDATE devices SET workspaces=json_array(?,?),role='viewer' WHERE id='one'",
                [&f.shared, &f.personal],
            )?;
            Ok(())
        })
        .unwrap();
    assert!(member.call(EXPORT, input.clone()).await.is_err());
    f.k.db()
        .write(|tx| {
            tx.execute("UPDATE devices SET role='member',revoked_at=? WHERE id='one'", [tx.now])?;
            Ok(())
        })
        .unwrap();
    assert!(member.call(EXPORT, input).await.is_err());
    assert_eq!(f.exports(), 3);
    f.k.shutdown().await;
}

#[tokio::test]
async fn only_human_team_readers_can_export_and_audit_failure_blocks_the_file() {
    let f = Fixture::start().await;
    let mut actors = vec![
        Actor::system("test"),
        Actor::Person { device_id: "viewer".into(), role: Role::Viewer },
        Actor::Person { device_id: "unconfirmed".into(), role: Role::Member },
        Actor::Agent { agent_id: "fictional".into(), run_id: "run".into() },
    ];
    for autonomy in [Autonomy::Suggest, Autonomy::Prepare, Autonomy::WithinLimits, Autonomy::Autonomous] {
        actors.push(Actor::Workflow {
            workflow_id: "fictional".into(),
            run_id: "run".into(),
            step: None,
            reach: Some(Reach { autonomy, agents: vec![], tools: None, author: None }),
        });
    }
    for actor in actors {
        let c = f.k.ctx(actor, Some(&f.shared));
        assert!(c.call(EXPORT, json!({})).await.is_err());
        assert!(c.call("tools.call", json!({"name":EXPORT, "input":{}})).await.is_err());
    }
    assert!(f.owner().with_device(Some("one"), true).call(EXPORT, json!({})).await.is_err());
    assert!(f.k.ctx(Actor::Owner, None).call(EXPORT, json!({})).await.is_err());
    let independent = f.k.ctx(Actor::Owner, Some(&f.independent));
    assert!(independent.call(SCOPE, json!({})).await.unwrap().is_null());
    assert!(independent.call(EXPORT, json!({})).await.is_err());
    f.k.db()
        .write(|tx| {
            tx.execute_batch(
                "CREATE TRIGGER refuse_audit BEFORE INSERT ON events WHEN NEW.topic='audit_log'
             BEGIN SELECT RAISE(ABORT, 'cannot write audit'); END;",
            )?;
            Ok(())
        })
        .unwrap();
    assert!(f.owner().call(EXPORT, json!({})).await.is_err());
    assert_eq!(f.exports(), 0);
    f.k.shutdown().await;
}
