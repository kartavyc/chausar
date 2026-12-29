use super::*;

const REVIEW: &str = "devices.preview_leave_server";
const LEAVE: &str = "devices.leave_server";

async fn join(c: &Ctx, url: &str, invite: Value) -> Value {
    let ticket = c.call("devices.pair_start", invite).await.unwrap();
    let (status, reply) = pair(url, ticket["code"].as_str().unwrap()).await;
    assert_eq!(status, 200, "{reply}");
    reply["ok"].clone()
}

async fn review(url: &str, token: &str) -> Value {
    let (status, reply) = call(url, token, REVIEW, json!({})).await;
    assert_eq!(status, 200, "{reply}");
    reply["ok"].clone()
}

#[tokio::test]
async fn standalone_pairings_are_independent_and_an_owner_cannot_leave() {
    let (k, url, host) = engine().await;
    let c = testkit::owner(&k);
    let owner = join(&c, &url, json!({"role":"owner"})).await;
    let viewer = join(&c, &url, json!({"name":"Lee","role":"viewer"})).await;
    let member = join(&c, &url, json!({"name":"Lee","role":"member"})).await;
    let token = viewer["token"].as_str().unwrap();
    let other = member["token"].as_str().unwrap();
    let me = call(&url, token, "people.me", json!({})).await.1;
    for op in [REVIEW, LEAVE] {
        assert!(me["ok"]["may"].as_array().unwrap().contains(&json!(op)), "{me}");
    }
    let r = review(&url, token).await;
    assert_eq!(r["devices"], 1);
    assert_eq!(r["linked"], false);
    let request = json!({"revision":r["revision"]});
    for owner in [host.as_str(), owner["token"].as_str().unwrap()] {
        assert_eq!(call(&url, owner, REVIEW, json!({})).await.0, 403);
        assert_eq!(call(&url, owner, LEAVE, request.clone()).await.0, 403);
    }
    assert_eq!(call(&url, other, LEAVE, request.clone()).await.0, 409);
    let mut forged = request.clone();
    forged["id"] = member["device_id"].clone();
    assert_ne!(call(&url, token, LEAVE, forged).await.0, 200);
    let (status, reply) = call(&url, token, LEAVE, request.clone()).await;
    assert_eq!(status, 200, "{reply}");
    assert_eq!(reply["ok"]["ok"], true);
    assert_eq!(call(&url, token, LEAVE, request).await.0, 401);
    assert_eq!(call(&url, other, "people.me", json!({})).await.0, 200);
    k.shutdown().await;
}

#[tokio::test]
async fn leaving_a_team_rechecks_every_grant_and_disconnects_only_that_member() {
    use chausar_kernel::rusqlite::params;
    use chausar_server::devices::Sessions;
    let (k, url, host) = engine().await;
    let c = testkit::owner(&k);
    let team = c.call("devices.team_create", team_request()).await.unwrap();
    let invite = json!({"name":"Mina","team_id":team["id"],"role":"member","workspaces":[team["first_id"],team["shared_id"]]});
    let first = join(&c, &url, invite.clone()).await;
    let mut extra = invite.clone();
    extra["additional_device_for"] = first["device_id"].clone();
    let second = join(&c, &url, extra.clone()).await;
    let another = join(
        &c,
        &url,
        json!({
            "name":"Hari","team_id":team["id"],"role":"member",
            "workspaces":[team["second_id"],team["shared_id"]]
        }),
    )
    .await;
    let namesake =
        join(&c, &url, json!({"name":"Mina","role":"member","workspaces":[team["shared_id"]]})).await;
    let token = first["token"].as_str().unwrap();
    let other = second["token"].as_str().unwrap();
    let first_id = first["device_id"].as_str().unwrap();
    let second_id = second["device_id"].as_str().unwrap();
    // One login can sign out without ending either of the others.
    let single = join(&c, &url, extra.clone()).await;
    assert_eq!(call(&url, single["token"].as_str().unwrap(), "devices.sign_out", json!({})).await.0, 200);
    let old = review(&url, token).await;
    assert_eq!(old["devices"], 2);
    assert_eq!(old["linked"], true);
    assert_eq!(old["member_name"], "Mina");
    assert_eq!(old["invitations"], 0);
    // A downgrade and restoration must retire the original review.
    for role in ["viewer", "member"] {
        c.call("devices.set_role", json!({"id":second_id,"role":role})).await.unwrap();
    }
    assert_eq!(call(&url, token, LEAVE, json!({"revision":old["revision"]})).await.0, 409);
    let stale = review(&url, token).await;
    let ticket = c.call("devices.pair_start", extra).await.unwrap();
    assert_eq!(call(&url, token, LEAVE, json!({"revision":stale["revision"]})).await.0, 409);
    let pending = review(&url, token).await;
    assert_eq!(pending["invitations"], 1);
    for value in [
        second_id,
        team["first_id"].as_str().unwrap(),
        ticket["code"].as_str().unwrap(),
        ticket["id"].as_str().unwrap(),
    ] {
        assert!(!pending.to_string().contains(value));
    }
    k.db().write(|tx| {
        tx.execute(
            "INSERT INTO email_accounts(id,email,created_at) VALUES('old','sample@example.test',?)",
            [tx.now],
        )?;
        for id in ["host", first_id, second_id, namesake["device_id"].as_str().unwrap()] {
            tx.execute(
                "INSERT INTO account_sessions(device,account_id,started_at,expires_at,generation)
                 VALUES(?,'old',?,?,'one')",
                params![id,tx.now,tx.now+60_000],
            )?;
        }
        tx.execute(
            "INSERT INTO model_client_keys(id,name,device_id,workspace_id,bot_ids,reader_grant,token_hash,created_at)
             VALUES('mkey_sample','Sample',?,?,'[]','unused','unused',?)",
            params![second_id,team["shared_id"].as_str().unwrap(),tx.now],
        )?;
        Ok(())
    }).unwrap();
    let before = review(&url, token).await;
    k.db()
        .write(|tx| {
            tx.execute("UPDATE account_sessions SET generation='two' WHERE device=?", [second_id])?;
            Ok(())
        })
        .unwrap();
    assert_eq!(call(&url, token, LEAVE, json!({"revision":before["revision"]})).await.0, 409);
    let r = review(&url, token).await;
    assert_eq!(r["client_keys"], 1);
    let request = json!({"revision":r["revision"]});
    assert_eq!(call(&url, other, LEAVE, request.clone()).await.0, 409);
    let sessions = k.ext::<Sessions>().unwrap();
    let (_, client) = sessions.open("mkey_sample");
    let mut sockets = Vec::new();
    for auth in [token, other] {
        let (mut socket, _) =
            tokio_tungstenite::connect_async(format!("{}/rpc", url.replace("http", "ws"))).await.unwrap();
        socket.send(Message::Text(json!({"token":auth}).to_string().into())).await.unwrap();
        assert!(socket.next().await.unwrap().unwrap().to_text().unwrap().contains("hello"));
        sockets.push(socket);
    }
    let (status, reply) = call(&url, token, LEAVE, request.clone()).await;
    assert_eq!(status, 200, "{reply}");
    assert!(client.is_cancelled());
    for mut socket in sockets {
        let msg = tokio::time::timeout(std::time::Duration::from_secs(2), socket.next())
            .await
            .unwrap()
            .unwrap()
            .unwrap();
        assert!(msg.to_text().unwrap().contains("disconnected"));
    }
    for auth in [token, other] {
        assert_eq!(call(&url, auth, "people.me", json!({})).await.0, 401);
    }
    for auth in [host.as_str(), another["token"].as_str().unwrap(), namesake["token"].as_str().unwrap()] {
        assert_eq!(call(&url, auth, "people.me", json!({})).await.0, 200);
    }
    assert_eq!(pair(&url, ticket["code"].as_str().unwrap()).await.0, 404);
    k.db().read(|db| {
        let count = |sql: &str| db.query_row(sql, [first_id, second_id], |r| r.get::<_, i64>(0));
        assert_eq!(count(
            "SELECT count(*) FROM devices WHERE id IN (?,?) AND revoked_at IS NOT NULL
             AND workspaces='[]' AND team_room IS NULL",
        )?,2);
        assert_eq!(count("SELECT count(*) FROM account_sessions WHERE device IN (?,?)")?,0);
        assert_eq!(count("SELECT count(*) FROM account_sessions WHERE device NOT IN (?,?)")?,2);
        assert_eq!(count(
            "SELECT count(*) FROM model_client_keys WHERE device_id IN (?,?) AND revoked_at IS NOT NULL",
        )?,1);
        Ok(())
    }).unwrap();
    let history = c.call("devices.history", json!({})).await.unwrap();
    let changes = history.as_array().unwrap();
    assert_eq!(changes.iter().filter(|event| event["kind"] == "left_server").count(), 2);
    assert_eq!(changes.iter().filter(|event| event["kind"] == "left").count(), 1);
    let rejoined = join(&c, &url, invite).await;
    let fresh = rejoined["token"].as_str().unwrap();
    assert_eq!(call(&url, token, LEAVE, request.clone()).await.0, 401);
    assert_eq!(call(&url, fresh, LEAVE, request).await.0, 409);
    assert_eq!(review(&url, fresh).await["devices"], 1);
    assert_eq!(k.db().events_after(0, 500).unwrap().iter().filter(|e| e.kind == "left_server").count(), 1);
    k.shutdown().await;
}

#[tokio::test]
async fn only_the_authenticated_person_can_give_up_membership() {
    use chausar_kernel::{Actor, Autonomy, Reach, Role};
    let (k, url, _) = engine().await;
    let c = testkit::owner(&k);
    let member = join(&c, &url, json!({"role":"member"})).await;
    let id = member["device_id"].as_str().unwrap();
    let token = member["token"].as_str().unwrap();
    let r = review(&url, token).await;
    let input = json!({"revision":r["revision"]});
    let mut actors =
        vec![Actor::system("fixture"), Actor::Agent { agent_id: "agent".into(), run_id: "run".into() }];
    for autonomy in [Autonomy::Suggest, Autonomy::Prepare, Autonomy::WithinLimits, Autonomy::Autonomous] {
        actors.push(Actor::Workflow {
            workflow_id: "fixture".into(),
            run_id: "run".into(),
            step: None,
            reach: Some(Reach { autonomy, agents: vec![], tools: None, author: None }),
        });
    }
    for actor in actors {
        let ctx = k.ctx(actor, Some(c.workspace().unwrap())).with_device(Some(id), true);
        assert!(ctx.call(REVIEW, json!({})).await.is_err());
        assert!(ctx.call(LEAVE, input.clone()).await.is_err());
    }
    let member = k.ctx(Actor::Person { device_id: id.into(), role: Role::Member }, None);
    for conn in [None, Some("someone-else")] {
        assert!(member.clone().with_device(conn, true).call(LEAVE, input.clone()).await.is_err());
    }
    c.call("devices.set_role", json!({"id":id,"role":"owner"})).await.unwrap();
    assert!(member.with_device(Some(id), true).call(LEAVE, input).await.is_err());
    assert_eq!(call(&url, token, "devices.list", json!({})).await.0, 200);
    k.shutdown().await;
}
