//! Human selections belong to the owner and the selected reader, never the shared transcript.
use chausar_kernel::{Actor, Code, Ctx, Role, rusqlite::params, testkit};
use serde_json::{Value, json};

const MEMBERS: &str = "conversations.channel_members";
const CREATE: &str = "conversations.create";
const GET: &str = "conversations.get";

async fn ok(c: &Ctx, op: &str, input: Value) -> Value {
    c.call(op, input).await.unwrap_or_else(|err| panic!("{op}: {err:?}"))
}

async fn studio() -> (Ctx, Value) {
    let k = testkit::kernel(chausar_engine::modules()).await;
    let first = testkit::owner(&k);
    let room = ok(&first, "workspaces.create", json!({"name":"Studio","kind":"business"})).await;
    let ws = room["id"].as_str().unwrap();
    let c = k.ctx(Actor::Owner, Some(ws));
    let lead = ok(&c, "agents.lead", json!({})).await;
    k.db()
        .write(|tx| {
            for (id, name, role) in [
                ("dev_mint", "Mint canary", "member"),
                ("dev_link", "Mint tablet", "member"),
                ("dev_ink", "Ink canary", "member"),
                ("dev_view", "Viewer canary", "viewer"),
                ("dev_other", "Elsewhere canary", "member"),
                ("dev_gone", "Former canary", "member"),
                ("dev_limit", "Limited canary", "member"),
                ("dev_owner", "Paired owner", "owner"),
            ] {
                let scope = if id == "dev_other" { first.workspace()? } else { ws };
                tx.execute(
                    "INSERT INTO devices(id,name,role,token_hash,created_at,workspaces)
                     VALUES(?1,?2,?3,?1,0,?4)",
                    params![id, name, role, json!([scope]).to_string()],
                )?;
            }
            tx.execute(
                "UPDATE devices SET task_keys=? WHERE id='dev_link'",
                [json!({"rooms":{(ws):"dev_mint"}}).to_string()],
            )?;
            tx.execute("UPDATE devices SET revoked_at=1 WHERE id='dev_gone'", [])?;
            Ok(())
        })
        .unwrap();
    let lead = lead["id"].as_str().unwrap();
    ok(&c, "devices.set_agents", json!({"id":"dev_limit","workspace_id":ws,"agents":{(lead):"view"}})).await;
    (c, json!({"agent_ids":[lead]}))
}

fn person(c: &Ctx, device: &str, role: Role) -> Ctx {
    c.clone().with_actor(Actor::Person { device_id: device.into(), role }).with_device(Some(device), true)
}

fn draft(query: &Value, review: &Value) -> Value {
    json!({"agent_ids":query["agent_ids"], "kind":"group", "title":"Ink samples",
        "members":{"keys":[review["people"][1]["key"]], "revision":review["revision"]}})
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn one_continuous_member_across_devices_and_no_public_roster() {
    let (c, query) = studio().await;
    let ws = c.workspace().unwrap();
    let review = ok(&c, MEMBERS, query.clone()).await;
    let people = review["people"].as_array().unwrap();
    assert_eq!(people.len(), 2);
    assert_eq!(people[0]["name"], "Ink canary");
    assert_eq!(people[1]["name"], "Mint canary");
    let input = draft(&query, &review);
    let chat = ok(&c, CREATE, input).await;
    let id = json!({"id":chat["id"]});
    let key = format!("account:channel_members:{ws}:{}", chat["id"].as_str().unwrap());
    assert!(c.call("settings.get", json!({"key":key})).await.is_err());
    assert!(c.call("settings.set", json!({"key":key,"value":[]})).await.is_err());
    let expected = json!([people[1]]);
    assert_eq!(ok(&c, MEMBERS, id.clone()).await["people"], expected);
    for device in ["dev_mint", "dev_link", "dev_ink", "dev_limit", "dev_view"] {
        let role = if device == "dev_view" { Role::Viewer } else { Role::Member };
        let reader = person(&c, device, role);
        let opened = ok(&reader, GET, id.clone()).await;
        assert_eq!(opened["selected_member"] == true, matches!(device, "dev_mint" | "dev_link"));
        assert!(reader.call(MEMBERS, id.clone()).await.is_err());
        for public in [opened, ok(&reader, "conversations.list", json!({})).await] {
            let visible = public.to_string();
            assert!(!visible.contains("canary"));
            assert!(!visible.contains(people[1]["key"].as_str().unwrap()));
        }
    }
    for op in ["conversations.archive", "conversations.restore"] {
        ok(&c, op, id.clone()).await;
        assert_eq!(ok(&c, MEMBERS, id.clone()).await["people"], expected);
    }
    ok(&c, "devices.revoke", json!({"id":"dev_link"})).await;
    assert_eq!(ok(&c, MEMBERS, id.clone()).await["people"], expected);
    ok(&c, "devices.set_role", json!({"id":"dev_mint","role":"viewer"})).await;
    ok(&c, "devices.set_role", json!({"id":"dev_mint","role":"member"})).await;
    assert_eq!(ok(&c, MEMBERS, id.clone()).await["people"], json!([]));
    assert!(ok(&person(&c, "dev_mint", Role::Member), GET, id.clone()).await["selected_member"].is_null());
    ok(&c, "conversations.remove", id).await;
    assert!(c.read(|db| chausar_kernel::base::setting(db, &key)).unwrap().is_none());
    c.k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn neither_a_forged_selection_nor_a_stale_review_can_create_a_partial_chat() {
    let (c, query) = studio().await;
    let ws = c.workspace().unwrap();
    let before = ok(&c, "conversations.list", json!({})).await;
    let review = ok(&c, MEMBERS, query.clone()).await;
    let input = draft(&query, &review);
    for who in [
        person(&c, "dev_mint", Role::Member),
        person(&c, "dev_view", Role::Viewer),
        c.clone().with_model_request("synthetic".into()),
        c.clone().with_actor(Actor::system("fixture")),
        c.clone().with_device(Some("dev_gone"), true),
        c.clone().with_paired(true),
    ] {
        assert!(who.call(MEMBERS, query.clone()).await.is_err());
        assert!(who.call(CREATE, input.clone()).await.is_err());
    }
    let paired = c.clone().with_device(Some("dev_owner"), true);
    let remote = ok(&paired, MEMBERS, query.clone()).await;
    assert_ne!(remote["revision"], review["revision"]);
    assert!(paired.call(CREATE, input.clone()).await.is_err());
    ok(&c, "devices.revoke", json!({"id":"dev_owner"})).await;
    assert!(paired.call(MEMBERS, query.clone()).await.is_err());
    assert!(paired.call(CREATE, draft(&query, &remote)).await.is_err());
    for keys in
        [json!([]), json!(["dev_other"]), json!([review["people"][0]["key"], review["people"][0]["key"]])]
    {
        let mut forged = input.clone();
        forged["members"]["keys"] = keys;
        assert_eq!(c.call(CREATE, forged).await.unwrap_err().code, Code::Conflict);
    }
    let second = ok(&c, "agents.create", json!({"name":"Reviewer"})).await;
    let mut changed = input.clone();
    changed["agent_ids"] = json!([query["agent_ids"][0], second["id"]]);
    assert_eq!(c.call(CREATE, changed).await.unwrap_err().code, Code::Conflict);
    let mut direct = input.clone();
    direct["kind"] = json!("direct");
    assert!(c.call(CREATE, direct).await.is_err());
    c.write(|tx| {
        tx.execute(
            "INSERT INTO pairings(id,code_hash,name,role,expires_at,created_at,workspaces)
            VALUES('fixture','fixture','Pending canary','member',?1,0,?2)",
            params![tx.now + 60000, json!([ws]).to_string()],
        )?;
        Ok(())
    })
    .unwrap();
    assert_eq!(c.call(CREATE, input).await.unwrap_err().code, Code::Conflict);
    let pending = ok(&c, MEMBERS, query.clone()).await;
    assert_eq!(pending["pending_invite"], true);
    assert!(!pending.to_string().contains("Pending canary"));
    let input = draft(&query, &pending);
    ok(&c, "devices.set_agents", json!({"id":"dev_mint","workspace_id":ws,"agents":{}})).await;
    assert_eq!(c.call(CREATE, input).await.unwrap_err().code, Code::Conflict);
    let after = ok(&c, MEMBERS, query.clone()).await;
    ok(&c, "devices.revoke", json!({"id":"dev_ink"})).await;
    let mut revoked = draft(&query, &after);
    revoked["members"]["keys"] = json!([after["people"][0]["key"]]);
    assert_eq!(c.call(CREATE, revoked).await.unwrap_err().code, Code::Conflict);
    assert_eq!(ok(&c, "conversations.list", json!({})).await, before);
    c.k.shutdown().await;
}
