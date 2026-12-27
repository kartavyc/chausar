//! The kernel keeps another workspace out of a person's sight even when a module forgets to: a module
//! here reads by id without looking at the workspace, lists every workspace's rows, and answers
//! without asking for one. Each guard in `people` is shown on its own.

use chausar_kernel::people::Theirs;
use chausar_kernel::{
    Actor, Code, Ctx, Empty, Error, Kernel, Migration, Module, NewEvent, Op, Role, Setup, new_id, testkit,
};
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Value, json};

struct Leaky;
#[derive(Deserialize, JsonSchema)]
struct Id {
    id: String,
}
#[derive(Deserialize, JsonSchema)]
struct Rename {
    id: String,
    text: String,
}
impl Module for Leaky {
    fn name(&self) -> &'static str {
        "leaky"
    }
    fn migrations(&self) -> Vec<Migration> {
        vec![Migration {
            module: "leaky",
            version: 1,
            sql: "CREATE TABLE notes(id TEXT PRIMARY KEY, workspace_id TEXT NOT NULL, text TEXT NOT NULL) STRICT;
                  CREATE TABLE waiting_notes(id TEXT PRIMARY KEY, workspace_id TEXT NOT NULL) STRICT;
                  CREATE TABLE seen_by(device TEXT PRIMARY KEY, workspaces TEXT NOT NULL) STRICT;",
        }]
    }
    fn register(&self, s: &mut Setup) {
        // Which workspaces each test device sees, as the server keeps it.
        s.people(|c, device| {
            use chausar_kernel::rusqlite::OptionalExtension;
            let raw: Option<String> = c
                .query_row("SELECT workspaces FROM seen_by WHERE device=?", [device], |r| r.get(0))
                .optional()?;
            Ok(raw.map(|r| match r.as_str() {
                "*" => Theirs::Every,
                list => Theirs::These(serde_json::from_str(list).unwrap()),
            }))
        });
        s.ops.add(Op::write("leaky.add", "Add a note"), |c: Ctx, i: Id| async move {
            let ws = c.workspace()?.to_string();
            let id = new_id("note");
            c.write(|tx| {
                tx.execute("INSERT INTO notes VALUES(?,?,?)", [&id, &ws, &i.id])?;
                // No event for the second kind: the tables are looked at too.
                if !i.id.starts_with("quiet") {
                    tx.emit(NewEvent::new(&ws, "notes", "created", &id, json!({})))?;
                }
                Ok(())
            })?;
            Ok::<Value, Error>(json!({ "id": id }))
        });
        // Forgets to look at the workspace.
        s.ops.add(Op::read("leaky.get", "Read a note"), |c: Ctx, i: Id| async move {
            let _ = c.workspace()?;
            c.read(|db| {
                Ok(db.query_row("SELECT id, workspace_id, text FROM notes WHERE id=?", [&i.id], |r| {
                    Ok(json!({"id": r.get::<_, String>(0)?, "workspace_id": r.get::<_, String>(1)?, "text": r.get::<_, String>(2)?}))
                })?)
            })
        });
        s.ops.add(Op::read("leaky.all", "Every note"), |c: Ctx, _: Empty| async move {
            let _ = c.workspace()?;
            c.read(|db| {
                let mut q = db.prepare("SELECT id, text FROM notes ORDER BY id")?;
                let rows = q.query_map([], |r| {
                    Ok(json!({"id": r.get::<_, String>(0)?, "text": r.get::<_, String>(1)?}))
                })?;
                Ok(rows.collect::<Result<Vec<_>, _>>()?)
            })
        });
        // Changes a note by id, without looking at the workspace, and says nothing back.
        s.ops.add(Op::write("leaky.rename", "Rename a note"), |c: Ctx, i: Rename| async move {
            let _ = c.workspace()?;
            c.write(|tx| Ok(tx.execute("UPDATE notes SET text=? WHERE id=?", [&i.text, &i.id])?))?;
            Ok::<Value, Error>(json!({ "done": true }))
        });
        // Never asks for the workspace at all.
        s.ops.add(Op::read("leaky.count", "Count notes"), |c: Ctx, _: Empty| async move {
            c.read(|db| Ok(db.query_row("SELECT count(*) FROM notes", [], |r| r.get::<_, i64>(0))?))
        });
        // Names another workspace's note in its error.
        s.ops.add(Op::read("leaky.fail", "Fail"), |c: Ctx, i: Id| async move {
            let _ = c.workspace()?;
            Err::<Value, Error>(Error::conflict(format!("That clashes with {}.", i.id)))
        });
    }
}

struct World {
    k: Kernel,
    home: String,
    away: String,
    mine: String,
    theirs: String,
    quiet: String,
    p: Ctx,
}
async fn world() -> World {
    let k = testkit::kernel(vec![Box::new(Leaky)]).await;
    let home = testkit::first_workspace(&k);
    let owner = testkit::owner(&k);
    let away = owner.call("workspaces.create", json!({"name": "Private", "kind": "personal"})).await.unwrap()
        ["id"]
        .as_str()
        .unwrap()
        .to_string();
    let add = |ws: &str, text: &str| {
        let c = k.ctx(Actor::Owner, Some(ws));
        let text = text.to_string();
        async move { c.call("leaky.add", json!({"id": text})).await.unwrap()["id"].as_str().unwrap().to_string() }
    };
    let mine = add(&home, "shop note").await;
    let theirs = add(&away, "private note").await;
    let quiet = add(&away, "quiet private").await;
    k.db()
        .write(|tx| {
            tx.execute("INSERT INTO seen_by VALUES('dev_1', ?)", [serde_json::to_string(&[&home]).unwrap()])?;
            tx.execute("INSERT INTO seen_by VALUES('dev_all', '*')", [])?;
            Ok(())
        })
        .unwrap();
    let p = k.ctx(Actor::Person { device_id: "dev_1".into(), role: Role::Member }, Some(&home));
    World { k, home, away, mine, theirs, quiet, p }
}

#[tokio::test]
async fn a_waiting_record_can_share_an_id_prefix_with_a_different_table() {
    // Queued messages and messages share a prefix, but a queue change emits
    // the conversation id. Each lookup must still resolve the actual record.
    let w = world().await;
    let visible = new_id("note");
    let private = new_id("note");
    w.k.db()
        .write(|tx| {
            tx.execute("INSERT INTO waiting_notes VALUES(?,?)", [&visible, &w.home])?;
            tx.execute("INSERT INTO waiting_notes VALUES(?,?)", [&private, &w.away])?;
            Ok(())
        })
        .unwrap();
    // Warm the lookup with a different table, where the ID has no event either.
    let ask = |id: &str| w.p.call("leaky.fail", json!({"id": id}));
    assert_eq!(ask(&w.quiet).await.unwrap_err().code, Code::NotFound);
    for _ in 0..2 {
        let e = ask(&visible).await.unwrap_err();
        assert_eq!(e.code, Code::Conflict, "{e:?}");
        assert!(e.message.contains(&visible));
        let unknown = ask(&new_id("note")).await.unwrap_err();
        for hidden in [&private, &w.quiet] {
            let e = ask(hidden).await.unwrap_err();
            assert_eq!(e.code, Code::NotFound);
            assert_eq!(e.message, unknown.message);
            assert!(!e.message.contains(hidden));
        }
    }
}

#[tokio::test]
async fn the_door_lets_a_person_into_their_own_workspaces_only() {
    let w = world().await;
    assert!(w.p.call("leaky.get", json!({"id": w.mine})).await.is_ok());
    let there = w.k.ctx(w.p.actor.clone(), Some(&w.away));
    let e = there.call("leaky.all", json!({})).await.unwrap_err();
    assert_eq!(e.code, Code::NotFound);
    let nowhere = w.k.ctx(w.p.actor.clone(), None);
    assert_eq!(nowhere.call("leaky.all", json!({})).await.unwrap_err().code, Code::InvalidInput);
    // A device nobody paired sees nothing; the workspaces it is told are only theirs.
    let stranger = w.k.ctx(Actor::Person { device_id: "dev_x".into(), role: Role::Viewer }, Some(&w.home));
    assert_eq!(stranger.call("leaky.all", json!({})).await.unwrap_err().code, Code::NotFound);
    let list = w.p.call("workspaces.list", json!({})).await.unwrap();
    assert_eq!(list.as_array().unwrap().len(), 1, "{list}");
    assert_eq!(w.p.call("people.me", json!({})).await.unwrap()["workspaces"], json!([w.home]));
}

#[tokio::test]
async fn ids_of_another_workspace_stop_at_the_door_and_never_come_back() {
    let w = world().await;
    // In: the module would have read it; the kernel does not let it.
    for id in [&w.theirs, &w.quiet] {
        let e = w.p.call("leaky.get", json!({"id": id})).await.unwrap_err();
        assert_eq!(e.code, Code::NotFound, "{id}");
        let via = json!({"name": "leaky.get", "input": {"id": id}});
        assert_eq!(w.p.call("tools.call", via).await.unwrap_err().code, Code::NotFound);
    }
    // The same words as for something that never existed.
    let made_up = w.p.call("leaky.get", json!({"id": new_id("note")})).await.unwrap_err();
    let foreign = w.p.call("leaky.get", json!({"id": w.theirs})).await.unwrap_err();
    assert_eq!((made_up.message, made_up.recovery), (foreign.message, foreign.recovery));
    // A change by id that answers nothing reaches nothing in the other workspace.
    w.p.call("leaky.rename", json!({"id": w.theirs, "text": "renamed"})).await.ok();
    let o = w.k.ctx(Actor::Owner, Some(&w.away));
    assert_eq!(o.call("leaky.get", json!({"id": w.theirs})).await.unwrap()["text"], "private note");
    // Out: the list keeps only their own.
    let all = w.p.call("leaky.all", json!({})).await.unwrap();
    let text = all.to_string();
    assert!(text.contains(&w.mine) && !text.contains(&w.theirs) && !text.contains(&w.quiet), "{all}");
    // An error that names another workspace's record says only that it is not here.
    let e = w.p.call("leaky.fail", json!({"id": format!("about {}", w.theirs)})).await.unwrap_err();
    assert_eq!(e.code, Code::NotFound);
    // The owner, and someone who sees every workspace, see all as before.
    assert_eq!(testkit::owner(&w.k).call("leaky.all", json!({})).await.unwrap().as_array().unwrap().len(), 3);
    let all = w.k.ctx(Actor::Person { device_id: "dev_all".into(), role: Role::Member }, Some(&w.home));
    assert_eq!(all.call("leaky.all", json!({})).await.unwrap().as_array().unwrap().len(), 3);
    assert!(all.call("leaky.get", json!({"id": w.theirs})).await.is_ok());
}

#[tokio::test]
async fn what_answers_without_a_workspace_answers_nothing_unless_decided() {
    let w = world().await;
    let e = w.p.call("leaky.count", json!({})).await.unwrap_err();
    assert_eq!(e.code, Code::Denied, "{e:?}");
    // Decided as refused: refused before it runs, also through tools.call.
    for (op, input) in [("system.health", json!({})), ("tools.call", json!({"name": "system.health"}))] {
        assert_eq!(w.p.call(op, input).await.unwrap_err().code, Code::Denied, "{op}");
    }
    let me = w.p.call("people.me", json!({})).await.unwrap();
    assert!(!me["may"].as_array().unwrap().iter().any(|o| o == "system.health"), "{me}");
    // Someone who saw every workspace before keeps what they had.
    let all = w.k.ctx(Actor::Person { device_id: "dev_all".into(), role: Role::Member }, Some(&w.home));
    assert_eq!(all.call("leaky.count", json!({})).await.unwrap(), 3);
    assert!(all.call("system.health", json!({})).await.is_ok());
}

#[tokio::test]
async fn news_of_another_workspace_is_not_heard() {
    let w = world().await;
    let theirs = w.k.theirs(&w.p.actor, None).unwrap();
    let events = w.k.db().events_after(0, 1000).unwrap();
    let heard: Vec<_> = events.iter().filter(|e| w.k.may_hear(&w.p.actor, &theirs, e)).collect();
    assert!(heard.iter().all(|e| e.workspace_id.as_deref() == Some(&w.home)), "{heard:?}");
    assert!(heard.iter().any(|e| e.entity_id == w.mine));
    let signal = |ws: Option<&str>, channel: &str, kind: &str, data: Value| chausar_kernel::Signal {
        workspace_id: ws.map(str::to_string),
        channel: channel.into(),
        kind: kind.into(),
        data,
    };
    let hears = |s| w.k.may_hear_signal(&w.p.actor, &theirs, &s);
    assert!(hears(signal(Some(&w.home), "term_1", "output", json!({"data": "ls"}))));
    assert!(!hears(signal(Some(&w.away), "term_2", "output", json!({"data": "secret"}))));
    assert!(!hears(signal(None, "term_3", "output", json!({}))), "no workspace, not named harmless");
    assert!(hears(signal(None, "system", "disk_low", json!({}))));
    assert!(!hears(signal(Some(&w.home), "x", "y", json!({"about": w.theirs}))), "names another's record");
    assert!(w.k.may_hear(&Actor::Owner, &Theirs::Every, events.last().unwrap()));
}
