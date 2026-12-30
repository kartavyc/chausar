use super::*;
use chausar_kernel::{Ctx, Role, new_id, rusqlite::params};

const REVIEW: &str = "transfer.review_team";
const MATCH: &str = "transfer.match_author";

async fn op(c: &Ctx, name: &str, input: Value) -> Value {
    c.call(name, input).await.unwrap_or_else(|e| panic!("{name}: {e:?}"))
}

async fn shop(k: &Kernel, name: &str) -> Ctx {
    let w = op(&testkit::owner(k), "workspaces.create", json!({"name":name,"kind":"business"})).await;
    k.ctx(Actor::Owner, w["id"].as_str())
}

fn member(c: &Ctx, name: &str) -> Ctx {
    let device_id = new_id("dev");
    let ws = c.workspace().unwrap();
    c.write(|tx| {
        tx.execute(
            "INSERT INTO devices(id,name,role,token_hash,created_at,workspaces)
            VALUES(?1,?2,'member',?1,?3,?4)",
            params![device_id, name, tx.now, json!([ws]).to_string()],
        )?;
        Ok(())
    })
    .unwrap();
    c.k.ctx(Actor::Person { device_id, role: Role::Member }, Some(ws))
}

async fn task(owner: &Ctx, writer: &Ctx, title: &str) -> Value {
    let people = op(writer, "tasks.people", json!({})).await;
    let person = people.as_array().unwrap().iter().find(|p| p["mine"] == true).unwrap();
    op(
        owner,
        "tasks.create_for_person",
        json!({"task":{"title":title},"person":{"name":person["name"],"key":person["key"]}}),
    )
    .await
}

async fn post(writer: &Ctx, chat: &Value, agents: &Value, text: &str, request: &str) -> Value {
    let audience = op(writer, "people.audiences", json!({"for_post":true})).await;
    op(
        writer,
        "messages.post_to_team",
        json!({
            "conversation_id":chat["id"], "text":text, "request_id":request,
            "expected_agents":agents, "expected_access":audience[0]["review"]["revision"]
        }),
    )
    .await
}

fn choose(review: &Value, author: &Value, target: &Value) -> Value {
    json!({"seen":review["seen"],"author":author["key"],"choice":{"action":"match","key":target["key"]}})
}

#[tokio::test(flavor = "multi_thread")]
async fn move_team_preserves_authorship_but_only_the_owner_can_match_untouched_work() {
    let from = served(engine().await).await;
    let to = served(engine().await).await;
    let shop = shop(&from.0, "Bench").await;
    let ws = shop.workspace().unwrap();
    let red = member(&shop, "Lee");
    let blue = member(&shop, "Lee");
    let red_task = task(&shop, &red, "Red print").await;
    let blue_task = task(&shop, &blue, "Blue print").await;
    let private = testkit::owner(&from.0);
    member(&private, "Other business");
    let bot = op(&shop, "agents.create", json!({"name":"Fixture"})).await;
    let agents = json!([bot["id"]]);
    let chat =
        op(&shop, "conversations.create", json!({"kind":"group","title":"Shop notes","agent_ids":agents}))
            .await;
    let message = post(&red, &chat, &agents, "Red proof ready", "1aa3542a-18cb-48bb-ac74-fb0633fdbf1a").await;
    let server = knows(&from.0, &to).await;
    let wake = op(&shop, "transfer.waking", json!({"workspace_id":ws})).await;
    let moved = op(
        &shop,
        "servers.move_workspace",
        json!({"server_id":server,"workspace_id":ws,"seen":wake["content"]}),
    )
    .await;
    assert_eq!(moved["state"], "archived");
    let owner = to.0.ctx(Actor::Owner, Some(ws));
    let other = testkit::owner(&to.0);
    let outsider = member(&other, "Outside shop");
    let first = op(&owner, REVIEW, json!({})).await;
    assert_eq!(first["authors"].as_array().unwrap().len(), 2);
    assert_eq!(first["candidates"], json!([]));
    assert!(!first.to_string().contains("Outside shop"));
    assert!(op(&other, REVIEW, json!({})).await.is_null());
    let red_ref =
        first["authors"].as_array().unwrap().iter().find(|p| p["tasks"] == json!(["Red print"])).unwrap();
    assert_eq!(red_ref["messages"], 1);
    assert_eq!(red_ref["name"], "Lee");
    let get = json!({"id":message["id"]});
    let original = op(&owner, "messages.get", get.clone()).await;
    assert_eq!(original["sender"]["device_id"], red_ref["key"]);
    assert_ne!(original["sender"], message["sender"]);
    let earlier = json!({"name":"Lee","number":1});
    assert_eq!(original["historical_author"], earlier);
    assert!(outsider.call("messages.get", get.clone()).await.is_err());
    let defer = json!({"seen":first["seen"],"author":red_ref["key"],"choice":{"action":"defer"}});
    let deferred = op(&owner, MATCH, defer.clone()).await;
    assert_eq!(op(&owner, MATCH, defer.clone()).await, deferred);
    let first_lee = member(&owner, "Lee");
    let second_lee = member(&owner, "Lee");
    let Actor::Person { device_id, .. } = &second_lee.actor else { unreachable!() };
    for caller in [&first_lee, &outsider, &owner.clone().with_local_script()] {
        assert!(caller.call(REVIEW, json!({})).await.is_err());
        assert!(caller.call(MATCH, defer.clone()).await.is_err());
    }
    let before = op(&owner, REVIEW, json!({})).await;
    assert_eq!(before["candidates"].as_array().unwrap().len(), 2);
    let person = op(&second_lee, "tasks.people", json!({})).await;
    let picked = person.as_array().unwrap().iter().find(|p| p["mine"] == true).unwrap();
    let out = op(&outsider, "tasks.people", json!({})).await;
    let alien = out.as_array().unwrap().iter().find(|p| p["mine"] == true).unwrap();
    assert!(owner.call(MATCH, choose(&before, red_ref, alien)).await.is_err());
    let stale = choose(&before, red_ref, picked);
    for name in ["Lee tablet", "Lee"] {
        op(&owner, "devices.rename", json!({"id":device_id,"name":name})).await;
    }
    assert_eq!(owner.call(MATCH, stale).await.unwrap_err().code, Code::Conflict);
    assert_eq!(count(&to.0, "SELECT count(*) FROM task_people"), 0);
    let seen = op(&owner, REVIEW, json!({})).await;
    op(&owner, "tasks.update", json!({"id":red_task["id"],"title":"Red proof revised"})).await;
    assert_eq!(owner.call(MATCH, choose(&seen, red_ref, picked)).await.unwrap_err().code, Code::Conflict);
    let current = op(&owner, REVIEW, json!({})).await;
    let input = choose(&current, red_ref, picked);
    let result = op(&owner, MATCH, input.clone()).await;
    assert_eq!(op(&owner, MATCH, input.clone()).await, result);
    assert_eq!(count(&to.0, "SELECT count(*) FROM task_people"), 1);
    assert_eq!(
        op(&owner, "tasks.get", json!({"id":red_task["id"]})).await["responsibility"]["person_key"],
        picked["key"]
    );
    assert_eq!(op(&first_lee, "tasks.assigned", json!({})).await, json!([]));
    assert_eq!(op(&second_lee, "tasks.assigned", json!({})).await.as_array().unwrap().len(), 1);
    assert_eq!(op(&owner, "messages.get", get.clone()).await["sender"], original["sender"]);
    assert!(second_lee.call("messages.remove", json!({"id":message["id"]})).await.is_err());
    let reply =
        post(&second_lee, &chat, &agents, "Proof received", "55ad81d0-8b13-47d8-8d5f-c2ad97b96bbf").await;
    // A task that the receiving owner assigned and then cleared stays cleared,
    // including after a subsequent export to another host.
    let blue = op(&owner, "tasks.get", json!({"id":blue_task["id"]})).await;
    let change = |task: &Value, choice: Value| {
        json!({
            "id":task["id"], "choice":choice,
            "expected":{"expected_responsibility":task["responsibility"]["revision"],
            "expected_state":task["state"], "expected_attempts":task["attempts"],
            "expected_update":task["updated_at"], "expected_run":task["run_id"],
            "expected_agent":task["agent_id"]}
        })
    };
    let assigned =
        op(&owner, "tasks.assign_person", change(&blue, json!({"action":"assign","person":picked}))).await;
    op(&owner, "tasks.assign_person", change(&assigned, json!({"action":"clear"}))).await;
    let after = op(&owner, REVIEW, json!({})).await;
    assert!(
        after["authors"].as_array().unwrap().iter().any(|a| a["unavailable"] == 1 && a["tasks"] == json!([]))
    );
    let next = engine().await;
    let file = exported(&to.0, ws).await;
    let archive = std::fs::read(&file).unwrap();
    let contents = String::from_utf8_lossy(&archive);
    for private in [
        message["sender"]["device_id"].as_str().unwrap(),
        device_id.as_str(),
        picked["key"].as_str().unwrap(),
        "Outside shop",
    ] {
        assert!(!contents.contains(private));
    }
    let imported = bring(&next, &file).await.unwrap();
    let dest = next.ctx(Actor::Owner, Some(ws));
    let further = op(&dest, REVIEW, json!({})).await;
    assert_eq!(further["candidates"], json!([]));
    assert_eq!(count(&next, "SELECT count(*) FROM task_people"), 0);
    let authors = further["authors"].as_array().unwrap();
    // Two current members and only the historical author who still has a message.
    assert_eq!(authors.len(), 3);
    assert!(!further.to_string().contains("Blue print"));
    let again = op(&dest, "messages.get", get.clone()).await;
    assert_eq!(again["sender"], original["sender"]);
    assert_eq!(again["historical_author"], earlier);
    let received = op(&dest, "messages.get", json!({"id":reply["id"]})).await;
    assert_eq!(received["historical_author"], json!({"name":"Lee","number":2}));
    let writer = &received["sender"]["device_id"];
    assert_ne!(writer, &red_ref["key"]);
    let source = authors.iter().find(|a| a["key"] == red_ref["key"]).unwrap();
    assert_eq!(source["messages"], 1);
    assert_eq!(source["tasks"], json!([]));
    let recipient = authors.iter().find(|a| &a["key"] == writer).unwrap();
    assert_eq!(recipient["name"], "Lee");
    assert_eq!(recipient["messages"], 1);
    assert_eq!(recipient["tasks"], json!(["Red proof revised"]));
    assert!(authors.iter().all(|a| a["matched"].is_null() && a["assigned"] == 0));

    op(&dest, "transfer.wake", json!({"workspace_id":ws,"seen":imported["waking"]["content"]})).await;
    let local = member(&dest, "Lee");
    let review = op(&dest, REVIEW, json!({})).await;
    // Picking a historical namesake first must leave the only local Lee available.
    let history_only = choose(&review, source, &review["candidates"][0]);
    assert_eq!(dest.call(MATCH, history_only).await.unwrap_err().code, Code::Conflict);
    assert_eq!(op(&dest, REVIEW, json!({})).await, review);
    op(&dest, MATCH, choose(&review, recipient, &review["candidates"][0])).await;
    let alerts = op(&local, "tasks.assigned", json!({})).await;
    assert_eq!(alerts.as_array().unwrap().len(), 1);
    let task = op(&dest, "tasks.get", json!({"id":red_task["id"]})).await;
    assert_eq!(task["responsibility"]["revision"], alerts[0]["revision"]);
    for id in [&message["id"], &reply["id"]] {
        assert!(local.call("messages.remove", json!({"id":id})).await.is_err());
    }
    let Actor::Person { device_id: assigned_id, .. } = &local.actor else { unreachable!() };
    op(&dest, "devices.rename", json!({"id":assigned_id,"name":"Rani"})).await;
    let page = json!({"conversation_id":chat["id"],"limit":1});
    let last = op(&local, "messages.list", page.clone()).await;
    assert_eq!(last[0]["historical_author"], received["historical_author"]);
    assert!(!last.to_string().contains("Rani"));
    assert_eq!(op(&local, "messages.get", get.clone()).await["historical_author"], earlier);
    op(&dest, "devices.revoke", json!({"id":assigned_id})).await;
    assert!(local.call("messages.list", page).await.is_err());
    assert_eq!(op(&dest, "messages.get", get).await["historical_author"], earlier);
    op(&owner, "devices.revoke", json!({"id":device_id})).await;
    let replacement = member(&owner, "Lee");
    let ended = op(&owner, MATCH, input).await;
    assert!(ended["authors"].as_array().unwrap().iter().any(|a| a["ended"] == true));
    assert_eq!(op(&replacement, "tasks.assigned", json!({})).await, json!([]));
    assert_eq!(count(&to.0, "SELECT count(*) FROM tasks WHERE title='Red proof revised'"), 1);
}

#[tokio::test]
async fn file_team_rejects_foreign_task_references_and_supports_legacy_files() {
    let from = engine().await;
    let to = engine().await;
    let owner = shop(&from, "Shop").await;
    let m = member(&owner, "Lee");
    task(&owner, &m, "Labels").await;
    let private = op(&testkit::owner(&to), "tasks.create", json!({"title":"Other workspace"})).await;
    let ws = owner.workspace().unwrap();
    let original = exported(&from, ws).await;
    let modified = original.with_extension("modified");
    pack::rewrite(&original, &modified, |header, _| {
        let mut value = serde_json::to_value(&*header).unwrap();
        value["authors"][0]["tasks"][0] = private["id"].clone();
        *header = serde_json::from_value(value).unwrap();
    })
    .unwrap();
    assert!(bring(&to, &modified).await.is_err());
    assert_eq!(count(&to, "SELECT count(*) FROM tasks WHERE title='Labels'"), 0);
    assert_eq!(count(&to, "SELECT count(*) FROM transfers"), 0);

    let dest = to.ctx(Actor::Owner, Some(ws));
    bring(&to, &original).await.unwrap();
    assert!(bring(&to, &original).await.is_err());
    let review = op(&dest, REVIEW, json!({})).await;
    assert_eq!(review["held"], true);
    assert_eq!(review["authors"][0]["tasks"], json!(["Labels"]));
    assert!(!review.to_string().contains("Other workspace"));
    assert_eq!(count(&to, "SELECT count(*) FROM tasks WHERE title='Labels'"), 1);
    assert_eq!(count(&to, "SELECT count(*) FROM task_people"), 0);
    // Format 2 without the optional roster still arrives asleep.
    let old = shop(&from, "No members").await;
    let file = exported(&from, old.workspace().unwrap()).await;
    let arrived = bring(&to, &file).await.unwrap();
    assert!(op(&to.ctx(Actor::Owner, arrived["workspace_id"].as_str()), REVIEW, json!({})).await.is_null());
}

#[tokio::test]
async fn moved_chat_uses_only_its_own_writers_and_never_guesses_a_lost_name() {
    use chausar_agents::{
        message::{self, NewMessage},
        types::{Part, Sender},
    };
    let source = engine().await;
    let middle = engine().await;
    let last = engine().await;
    let owner = shop(&source, "Workshop").await;
    let ws = owner.workspace().unwrap();
    let writer = member(&owner, "Noor");
    let other = member(&owner, "Other chat only");
    let withheld = member(&owner, "private@example.test");
    let agent = op(&owner, "agents.create", json!({"name":"Printer"})).await;
    let create = |title: &str| json!({"title":title,"agent_ids":[agent["id"]]});
    let chat = op(&owner, "conversations.create", create("Orders")).await;
    let elsewhere = op(&owner, "conversations.create", create("Deliveries")).await;
    let write = |actor: &Ctx, room: &Value| {
        owner
            .write(|tx| {
                message::insert(
                    tx,
                    NewMessage::new(
                        ws,
                        room["id"].as_str().unwrap(),
                        &Sender::of(&actor.actor),
                        vec![Part::text("Ready")],
                    ),
                )
            })
            .unwrap()
    };
    write(&other, &elsewhere);
    let first = write(&writer, &chat);
    write(&withheld, &chat);
    let file = exported(&source, ws).await;
    let imported = bring(&middle, &file).await.unwrap();
    let desk = middle.ctx(Actor::Owner, Some(ws));
    op(&desk, "transfer.wake", json!({"workspace_id":ws,"seen":imported["waking"]["content"]})).await;
    let list = json!({"conversation_id":chat["id"]});
    let get = json!({"id":first});
    let author = json!({"name":"Noor","number":1});
    assert_eq!(op(&desk, "messages.get", get.clone()).await["historical_author"], author);
    let next = exported(&middle, ws).await;
    let imported = bring(&last, &next).await.unwrap();
    let dest = last.ctx(Actor::Owner, Some(ws));
    op(&dest, "transfer.wake", json!({"workspace_id":ws,"seen":imported["waking"]["content"]})).await;
    let reader = member(&dest, "Noor");
    let rows = op(&reader, "messages.list", list.clone()).await;
    assert_eq!(rows[1]["id"], first);
    assert_eq!(rows[1]["historical_author"], author);
    assert!(rows[0].get("historical_author").is_none());
    for private in ["private@example.test", "Other chat only", "candidates", "decisions"] {
        assert!(!rows.to_string().contains(private));
    }
    let Actor::Person { device_id, .. } = &reader.actor else { unreachable!() };
    let access = |agents: Value| json!({"id":device_id,"workspace_id":ws,"agents":agents});
    op(&dest, "devices.set_agents", access(json!({}))).await;
    assert!(reader.call("messages.list", list.clone()).await.is_err());
    assert!(reader.call("messages.get", get.clone()).await.is_err());
    let bot = agent["id"].as_str().unwrap();
    op(&dest, "devices.set_agents", access(json!({(bot):"view"}))).await;
    assert_eq!(op(&reader, "messages.get", get.clone()).await["historical_author"], author);
    assert!(reader.call("messages.record_revision", list.clone()).await.is_err());
    let system = last.ctx(Actor::System { name: "fixture".into() }, Some(ws));
    assert!(op(&system, "messages.get", get.clone()).await.get("historical_author").is_none());
    let before = op(&dest, "messages.record_revision", list.clone()).await;
    // Simulate a damaged receipt, then the old format without provenance.
    // Neither condition can be repaired by the current reader's identical name.
    let duplicate = json!({"key":rows[1]["sender"]["device_id"],"name":"Wrong","tasks":[]});
    for change in [Some(duplicate.to_string()), None] {
        dest.write(|tx| {
            tx.execute(
                "UPDATE transfers SET counts=CASE WHEN ?1 IS NULL THEN json_remove(counts,'$._team')
                 ELSE json_insert(counts,'$._team.authors[#]',json(?1)) END
                 WHERE direction='in' AND workspace_id=?2",
                params![change, ws],
            )?;
            Ok(())
        })
        .unwrap();
        let row = op(&reader, "messages.get", get.clone()).await;
        assert!(row.get("historical_author").is_none());
        assert_ne!(op(&dest, "messages.record_revision", list.clone()).await, before);
    }
}
