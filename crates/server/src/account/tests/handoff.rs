use super::*;
use crate::devices::Sessions;
use chausar_kernel::rusqlite::params;

const RECIPIENT: &str = "rhea@example.test";
const NEXT: &str = "dev@example.test";
const STATE: &str = "team_names.status";

struct Team {
    host: Ctx,
    first: Ctx,
    second: Ctx,
    inbox: Inbox,
    ws: String,
    hidden: String,
}

async fn team() -> Team {
    let (host, inbox) = start().await;
    let verified = challenge(&host, &inbox).await;
    host.call(VERIFY, verified).await.unwrap();
    let team = host
        .call(
            "devices.team_create",
            json!({
                "id":"test-namers","shared":{"name":"Shared Studio"},"first_name":"Rhea",
                "first":{"name":"Rhea's room"},"second_name":"Dev","second":{"name":"Dev's room"},
            }),
        )
        .await
        .unwrap();
    let ws = team["shared_id"].as_str().unwrap().to_owned();
    let hidden = testkit::first_workspace(&host.k);
    host.k
        .db()
        .write(|tx| {
            for (id, name, room, email) in [
                ("first", "Rhea's tablet", &team["first_id"], RECIPIENT),
                ("second", "Dev's laptop", &team["second_id"], NEXT),
            ] {
                tx.execute(
                    "INSERT INTO email_accounts(id,email,created_at) VALUES(?,?,?)",
                    params![id, email, tx.now],
                )?;
                tx.execute(
                    "INSERT INTO devices(id,name,role,token_hash,created_at,workspaces,team_room)
                 VALUES(?1,?2,'member',?1,?3,json_array(?4,?5),?5)",
                    params![id, name, tx.now, ws, room.as_str().unwrap()],
                )?;
            }
            Ok(())
        })
        .unwrap();
    let member = |id: &str| {
        host.k
            .ctx(Actor::Person { device_id: id.into(), role: Role::Member }, Some(&ws))
            .with_device(Some(id), true)
            .with_remote_origin(true)
    };
    Team {
        host: host.k.ctx(Actor::Owner, Some(&ws)),
        first: member("first"),
        second: member("second"),
        inbox,
        ws,
        hidden,
    }
}

async fn review(host: &Ctx, device: &str, email: &str) -> Value {
    let target = json!({"device_id":device,"email":email});
    let shown = host.call("team_names.review", target.clone()).await.unwrap();
    assert_eq!(shown["email"], email);
    assert_eq!(shown["workspace_name"], "Shared Studio");
    json!({"target":target,"review":shown["review"]})
}

async fn offer(t: &Team, device: &str, email: &str) -> Value {
    let reviewed = review(&t.host, device, email).await;
    t.host.call("team_names.offer", reviewed).await.unwrap();
    t.host.call(STATE, json!({})).await.unwrap()["offer"]["id"].clone()
}

async fn proof(t: &Team, member: &Ctx, id: &Value) -> Value {
    let response = member
        .call(
            "team_names.request_code",
            json!({
                "id":id,"proof":Uuid::new_v4().to_string()
            }),
        )
        .await
        .unwrap();
    let mail = t.inbox.lock().unwrap();
    json!({"id":id,"request_id":response["request_id"],"code":mail.last().unwrap().expose()})
}

async fn visible(c: &Ctx, id: &str) -> Option<Value> {
    c.call("workspaces.list", json!({}))
        .await
        .unwrap()
        .as_array()
        .unwrap()
        .iter()
        .find(|w| w["id"] == id)
        .cloned()
}

fn name(grant_id: &Value, desired: &str) -> Value {
    json!({"grant_id":grant_id,"expected_name":"Shared Studio","name":desired})
}

#[tokio::test]
async fn only_the_named_member_can_accept_and_the_previous_naming_session_ends() {
    use crate::account::handoff::NameOffer;
    assert!(describe::<NameOffer>().audit().is_empty());
    let t = team().await;
    let hidden_before = visible(&t.host, &t.hidden).await.unwrap();
    let access_before = t.first.call("people.me", json!({})).await.unwrap();
    assert!(t.first.call("workspaces.update", json!({"id":t.ws,"name":"Generic edit"})).await.is_err());
    assert!(
        t.host
            .clone()
            .with_remote_origin(true)
            .call(
                "team_names.review",
                json!({
                   "email":RECIPIENT,"device_id":"first"
                })
            )
            .await
            .is_err()
    );
    assert!(t.host.call("team_names.review", json!({"email":EMAIL,"device_id":"first"})).await.is_err());
    assert!(
        t.host
            .call(
                "team_names.review",
                json!({
                    "email":"unknown@example.test","device_id":"first"
                })
            )
            .await
            .is_err()
    );

    let first = offer(&t, "first", RECIPIENT).await;
    assert!(t.second.call(STATE, json!({})).await.unwrap()["offer"].is_null());
    assert!(t.first.call("team_names.rename", name(&first, "Too early")).await.is_err());
    let answer = proof(&t, &t.first, &first).await;
    assert!(t.second.call("team_names.accept", answer.clone()).await.is_err());
    let unprotected =
        t.host.k.ctx(Actor::Person { device_id: "first".into(), role: Role::Member }, Some(&t.ws));
    assert!(unprotected.call("team_names.accept", answer.clone()).await.is_err());
    let (left, right) = tokio::join!(
        t.first.call("team_names.accept", answer.clone()),
        t.first.call("team_names.accept", answer)
    );
    assert_ne!(left.is_ok(), right.is_ok());
    assert_eq!(t.first.call("people.me", json!({})).await.unwrap(), access_before);
    assert!(t.first.call(STATUS, json!({})).await.is_err());

    let session = t.host.k.ext::<Sessions>().unwrap();
    let (_, open_on_former) = session.open("first");
    let (_, open_on_other) = session.open("second");
    let next = offer(&t, "second", NEXT).await;
    let answer = proof(&t, &t.second, &next).await;
    t.second.call("team_names.accept", answer).await.unwrap();
    assert!(open_on_former.is_cancelled());
    assert!(!open_on_other.is_cancelled());
    assert!(t.first.call("team_names.rename", name(&first, "Too late")).await.is_err());
    assert!(t.first.call("team_names.rename", name(&next, "Not mine")).await.is_err());
    t.second.call("team_names.rename", name(&next, "Workshop")).await.unwrap();
    assert!(t.second.call("team_names.rename", name(&next, "Stale name")).await.is_err());
    assert_eq!(visible(&t.host, &t.hidden).await.unwrap(), hidden_before);
    assert!(visible(&t.second, &t.hidden).await.is_none());
    assert!(t.second.call("devices.list", json!({})).await.is_err());

    // Local recovery still works after signing out of email.
    t.host.call(OUT, json!({})).await.unwrap();
    t.host.call("team_names.reclaim", json!({"id":next})).await.unwrap();
    assert!(open_on_other.is_cancelled());
    assert!(
        t.second
            .call(
                "team_names.rename",
                json!({
                    "grant_id":next,"expected_name":"Workshop","name":"Too late"
                })
            )
            .await
            .is_err()
    );
    assert_eq!(
        t.host.call("workspaces.update", json!({"id":t.ws,"name":"Recovered"})).await.unwrap()["name"],
        "Recovered"
    );
    t.host.k.shutdown().await;
}

#[tokio::test]
async fn cancelling_expiring_and_changing_either_identity_make_offers_unusable() {
    let t = team().await;
    let original_review = review(&t.host, "first", RECIPIENT).await;
    t.host.call("team_names.offer", original_review.clone()).await.unwrap();
    let first = t.host.call(STATE, json!({})).await.unwrap()["offer"]["id"].clone();
    let answer = proof(&t, &t.first, &first).await;
    t.host.call("team_names.cancel", json!({"id":first})).await.unwrap();
    assert!(t.first.call("team_names.accept", answer).await.is_err());
    assert!(t.host.call("team_names.offer", original_review).await.is_err());

    let first = offer(&t, "first", RECIPIENT).await;
    t.host.k.clock().advance(DAY);
    assert!(t.first.call(STATE, json!({})).await.unwrap()["offer"].is_null());
    assert!(t.first.call("team_names.request_code", json!({"id":first,"proof":"unused"})).await.is_err());

    let reviewed = review(&t.host, "first", RECIPIENT).await;
    t.host
        .k
        .db()
        .write(|tx| {
            tx.execute("UPDATE devices SET role='viewer' WHERE id='first'", [])?;
            tx.execute("UPDATE devices SET role='member' WHERE id='first'", [])?;
            Ok(())
        })
        .unwrap();
    assert!(t.host.call("team_names.offer", reviewed).await.is_err());

    let first = offer(&t, "first", RECIPIENT).await;
    let answer = proof(&t, &t.first, &first).await;
    t.host.call(OUT, json!({})).await.unwrap();
    let verified = challenge(&t.host, &t.inbox).await;
    t.host.call(VERIFY, verified).await.unwrap();
    assert!(t.first.call("team_names.accept", answer).await.is_err());
    t.host.call("team_names.cancel", json!({"id":first})).await.unwrap();

    let second = offer(&t, "second", NEXT).await;
    let answer = proof(&t, &t.second, &second).await;
    t.host
        .k
        .db()
        .write(|tx| {
            tx.execute("UPDATE devices SET revoked_at=? WHERE id='second'", [tx.now])?;
            Ok(())
        })
        .unwrap();
    assert!(t.second.call("team_names.accept", answer).await.is_err());
    assert!(t.host.call(STATE, json!({})).await.unwrap()["grant"].is_null());
    t.host.k.shutdown().await;
}

#[tokio::test]
async fn a_restored_lineage_cannot_revive_an_offer_or_naming_grant() {
    let t = team().await;
    let first = offer(&t, "first", RECIPIENT).await;
    let answer = proof(&t, &t.first, &first).await;
    t.first.call("team_names.accept", answer).await.unwrap();

    let second = offer(&t, "second", NEXT).await;
    let answer = proof(&t, &t.second, &second).await;
    t.host
        .k
        .db()
        .write(|tx| {
            tx.execute("UPDATE settings SET value='restored' WHERE key='engine.lineage'", [])?;
            Ok(())
        })
        .unwrap();
    assert!(t.first.call("team_names.rename", name(&first, "Resurrected")).await.is_err());
    assert!(t.second.call("team_names.accept", answer).await.is_err());
    t.host.k.db().write(crate::account::handoff::on_start).unwrap();
    let state = t.host.call(STATE, json!({})).await.unwrap();
    assert!(state["offer"].is_null() && state["grant"].is_null());
    t.host.k.shutdown().await;
}

#[tokio::test]
async fn automation_cannot_offer_or_accept_naming_at_any_autonomy() {
    use Autonomy::*;
    for level in [Suggest, Prepare, WithinLimits, Autonomous] {
        let k =
            testkit::kernel(vec![Box::new(ServerModule::default()), Box::new(Local(String::new(), level))])
                .await;
        let ws = testkit::first_workspace(&k);
        let workflow = Actor::Workflow {
            workflow_id: "fiction".into(),
            run_id: "run".into(),
            step: None,
            reach: Some(Reach { autonomy: level, agents: vec![], tools: None, author: None }),
        };
        for actor in [testkit::agent(&k, "fiction"), k.ctx(workflow, Some(&ws))] {
            for (op, input) in [
                ("team_names.review", json!({"device_id":"first","email":RECIPIENT})),
                (
                    "team_names.offer",
                    json!({"target":{"device_id":"first","email":RECIPIENT},"review":"duplicate"}),
                ),
                ("team_names.request_code", json!({"id":"offer","proof":"unused"})),
                ("team_names.accept", json!({"id":"offer","request_id":"request","code":"synthetic"})),
                ("team_names.rename", name(&json!("grant"), "Attempted")),
                ("team_names.cancel", json!({"id":"offer"})),
                ("team_names.reclaim", json!({"id":"grant"})),
            ] {
                assert!(actor.call(op, input).await.is_err(), "{op}");
            }
        }
        k.shutdown().await;
    }
}
