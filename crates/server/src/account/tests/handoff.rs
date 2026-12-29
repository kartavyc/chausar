use super::*;
use crate::devices::Sessions;
use chausar_kernel::rusqlite::params;

const RECIPIENT: &str = "rhea@example.test";
const NEXT: &str = "dev@example.test";
const STATE: &str = "team_names.status";
const DECLINE: &str = "team_names.decline";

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
    team_from(host, inbox).await
}

async fn team_from(host: Ctx, inbox: Inbox) -> Team {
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

fn request_naming(id: &Value) -> Value {
    json!({"id":id,"proof":Uuid::new_v4().to_string()})
}

async fn decline_is_stale(member: &Ctx, id: &Value) {
    // The account operation rejects a stale offer. At the member boundary an
    // opaque offer ID must not reveal whether it exists in another workspace.
    let result = member.read(|db| {
        crate::account::handoff::recipient_email(member, db, member.k.now(), id.as_str().unwrap())
    });
    assert_eq!(result.unwrap_err().code, Code::Conflict);
    assert_eq!(member.call(DECLINE, json!({"id": id})).await.unwrap_err().code, Code::NotFound);
}

fn code_state(c: &Ctx, id: &Value) -> String {
    c.read(|db| {
        Ok(db.query_row("SELECT state FROM account_requests WHERE id=?", [id.as_str().unwrap()], |r| {
            r.get(0)
        })?)
    })
    .unwrap()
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
    assert_eq!(code_state(&t.host, &answer["request_id"]), "closed");
    decline_is_stale(&t.first, &first).await;
    assert!(t.first.call("team_names.accept", answer).await.is_err());
    assert!(t.host.call("team_names.offer", original_review).await.is_err());

    let first = offer(&t, "first", RECIPIENT).await;
    t.host.k.clock().advance(DAY - MINUTE);
    let expired = t.first.call("team_names.request_code", request_naming(&first)).await.unwrap();
    assert_eq!(expired["expires_at"], t.host.k.now() + MINUTE);
    t.host.k.clock().advance(MINUTE);
    assert!(t.first.call(STATE, json!({})).await.unwrap()["offer"].is_null());
    decline_is_stale(&t.first, &first).await;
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
    assert_eq!(code_state(&t.host, &expired["request_id"]), "closed");
    t.host.k.clock().advance(MINUTE);
    let answer = proof(&t, &t.first, &first).await;
    t.host.call(OUT, json!({})).await.unwrap();
    let verified = challenge(&t.host, &t.inbox).await;
    t.host.call(VERIFY, verified).await.unwrap();
    assert!(t.first.call("team_names.accept", answer).await.is_err());
    t.host.call("team_names.cancel", json!({"id":first})).await.unwrap();

    let second = offer(&t, "second", NEXT).await;
    let answer = proof(&t, &t.second, &second).await;
    let sessions = t.host.k.ext::<Sessions>().unwrap();
    let (_, revoked) = sessions.open("second");
    t.host.call("devices.revoke", json!({"id":"second"})).await.unwrap();
    assert!(revoked.is_cancelled());
    assert_eq!(code_state(&t.host, &answer["request_id"]), "closed");
    assert!(t.second.call(DECLINE, json!({"id":second})).await.is_err());
    assert!(t.second.call("team_names.accept", answer).await.is_err());
    assert!(t.host.call(STATE, json!({})).await.unwrap()["grant"].is_null());
    t.host.k.shutdown().await;
}

#[tokio::test]
async fn only_the_current_recipient_can_decline_and_it_leaves_existing_naming_control_in_place() {
    let t = team().await;
    let first = offer(&t, "first", RECIPIENT).await;
    let answer = proof(&t, &t.first, &first).await;
    t.first.call("team_names.accept", answer).await.unwrap();
    let second = offer(&t, "second", NEXT).await;
    let answer = proof(&t, &t.second, &second).await;
    let input = json!({"id":second});
    let unprotected =
        t.host.k.ctx(Actor::Person { device_id: "second".into(), role: Role::Member }, Some(&t.ws));
    let outside = t.host.k.ctx(t.second.actor.clone(), Some(&t.hidden)).with_device(Some("second"), true);
    let owner_device = paired(&t.host.k, "paired-owner");
    for other in [&t.first, &t.host, &owner_device, &unprotected, &outside] {
        assert!(other.call(DECLINE, input.clone()).await.is_err());
    }
    assert!(t.second.call(DECLINE, json!({"id":first})).await.is_err());

    let other_proof = challenge_for(&owner_device, &t.inbox, "unrelated@example.test").await;
    let mail_count = t.inbox.lock().unwrap().len();
    let seq = t.host.k.db().last_seq().unwrap();
    assert_eq!(t.second.call(DECLINE, input.clone()).await.unwrap(), json!({"ok":true}));
    assert!(t.host.k.db().last_seq().unwrap() > seq);
    assert_eq!(t.inbox.lock().unwrap().len(), mail_count);
    assert!(t.second.call(DECLINE, input).await.is_err());
    assert_eq!(code_state(&t.host, &answer["request_id"]), "closed");
    assert!(t.second.call("team_names.accept", answer).await.is_err());
    assert!(t.second.call("team_names.request_code", request_naming(&second)).await.is_err());
    let status = t.host.call(STATE, json!({})).await.unwrap();
    assert!(status["offer"].is_null());
    assert_eq!(status["grant"]["id"], first);
    assert!(t.second.call("workspaces.update", json!({"id":t.ws,"name":"No grant"})).await.is_err());
    owner_device.call(VERIFY, other_proof).await.unwrap();

    let replacement = offer(&t, "second", NEXT).await;
    assert_ne!(replacement, second);
    assert!(t.second.call(DECLINE, json!({"id":second})).await.is_err());
    assert_eq!(t.second.call(STATE, json!({})).await.unwrap()["offer"]["id"], replacement);
    t.host.call("devices.set_agents", json!({"id":"second","workspace_id":t.ws,"agents":{}})).await.unwrap();
    assert_eq!(t.second.call(DECLINE, json!({"id":replacement})).await.unwrap(), json!({"ok":true}));
    t.first.call("team_names.rename", name(&first, "Still assigned")).await.unwrap();
    t.host.call("devices.revoke", json!({"id":"first"})).await.unwrap();
    assert!(
        t.first
            .call(
                "team_names.rename",
                json!({
                    "grant_id":first, "expected_name":"Still assigned", "name":"Revoked device"
                })
            )
            .await
            .is_err()
    );
    assert!(t.host.call("workspaces.update", json!({"id":t.ws,"name":"Host choice"})).await.is_ok());
    t.host.k.shutdown().await;
}

#[tokio::test]
async fn decline_accept_and_host_cancel_each_commit_at_most_one_outcome() {
    let t = team().await;
    let id = offer(&t, "first", RECIPIENT).await;
    let answer = proof(&t, &t.first, &id).await;
    let (declined, accepted) = tokio::join!(
        t.first.call(DECLINE, json!({"id":id})),
        t.first.call("team_names.accept", answer.clone()),
    );
    assert_ne!(declined.is_ok(), accepted.is_ok());
    let status = t.host.call(STATE, json!({})).await.unwrap();
    assert!(status["offer"].is_null());
    assert_eq!(status["grant"]["id"] == id, accepted.is_ok());
    assert_eq!(code_state(&t.host, &answer["request_id"]), if accepted.is_ok() { "used" } else { "closed" });

    let id = offer(&t, "second", NEXT).await;
    let (declined, cancelled) = tokio::join!(
        t.second.call(DECLINE, json!({"id":id})),
        t.host.call("team_names.cancel", json!({"id":id})),
    );
    assert_ne!(declined.is_ok(), cancelled.is_ok());
    assert!(t.host.call(STATE, json!({})).await.unwrap()["offer"].is_null());
    t.host.k.shutdown().await;
}

#[tokio::test]
async fn delivery_in_flight_cannot_reopen_a_declined_cancelled_or_expired_offer() {
    for end in [DECLINE, "team_names.cancel", "expiry"] {
        let pause = Arc::new(PauseDelivery::default());
        let (host, inbox) = start_at(Autonomy::Suggest, Some(pause.clone())).await;
        let t = team_from(host, inbox).await;
        let id = offer(&t, "first", RECIPIENT).await;
        t.host.k.clock().advance(DAY - MINUTE);
        let stop = async {
            tokio::time::timeout(std::time::Duration::from_secs(5), pause.started.notified()).await.unwrap();
            match end {
                DECLINE => t.first.call(end, json!({"id":id})).await.unwrap(),
                "expiry" => {
                    t.host.k.clock().advance(MINUTE);
                    decline_is_stale(&t.first, &id).await;
                    Value::Null
                }
                _ => t.host.call(end, json!({"id":id})).await.unwrap(),
            };
            pause.resume.notify_one();
        };
        let (request, ()) = tokio::join!(t.first.call("team_names.request_code", request_naming(&id)), stop);
        assert!(request.is_err());
        let state: String = t
            .host
            .read(|db| {
                Ok(db
                    .query_row("SELECT state FROM account_requests WHERE device='first'", [], |r| r.get(0))?)
            })
            .unwrap();
        assert_eq!(state, "closed");
        assert!(t.first.call(STATE, json!({})).await.unwrap()["offer"].is_null());
        t.host.k.shutdown().await;
    }
}

#[tokio::test]
async fn deleting_either_offer_account_invalidates_it_and_deleting_the_grantee_ends_the_grant() {
    for email in [EMAIL, NEXT, RECIPIENT] {
        let (host, inbox) = start_with_recipient(Autonomy::Suggest, None, Arc::new(Mutex::new(email))).await;
        let t = team_from(host, inbox).await;
        let grant = offer(&t, "first", RECIPIENT).await;
        let answer = proof(&t, &t.first, &grant).await;
        t.first.call("team_names.accept", answer).await.unwrap();
        let id = offer(&t, "second", NEXT).await;
        let pending = proof(&t, &t.second, &id).await;

        let owner = if email == EMAIL {
            t.host.clone()
        } else {
            let owner = paired(&t.host.k, "deleting-owner-device");
            t.host.k.clock().advance(MINUTE);
            owner.call(VERIFY, challenge_for(&owner, &t.inbox, email).await).await.unwrap();
            owner
        };
        let review = owner.call("account.review_deletion", json!({})).await.unwrap();
        t.host.k.clock().advance(MINUTE);
        let confirm = owner
            .call(
                "account.request_deletion_code",
                json!({"review":review["review"], "proof":Uuid::new_v4().to_string()}),
            )
            .await
            .unwrap();
        let delete = json!({
            "review":review["review"], "request_id":confirm["request_id"], "confirm":true,
            "code":t.inbox.lock().unwrap().last().unwrap().expose()
        });
        owner.call("account.delete", delete).await.unwrap();

        let status = t.host.call(STATE, json!({})).await.unwrap();
        assert_eq!(status["offer"]["id"] == id, email == RECIPIENT);
        assert_eq!(
            t.first.call("team_names.rename", name(&grant, "Authority check")).await.is_ok(),
            email != RECIPIENT
        );
        match email {
            EMAIL => assert_eq!(code_state(&t.host, &pending["request_id"]), "closed"),
            NEXT => {
                let exists = t
                    .host
                    .read(|db| {
                        Ok(db.query_row(
                            "SELECT EXISTS(SELECT 1 FROM account_requests WHERE id=?)",
                            [pending["request_id"].as_str().unwrap()],
                            |r| r.get::<_, bool>(0),
                        )?)
                    })
                    .unwrap();
                assert!(!exists);
            }
            _ => assert_eq!(code_state(&t.host, &pending["request_id"]), "open"),
        }
        if email != RECIPIENT {
            assert!(t.second.call(DECLINE, json!({"id":id})).await.is_err());
            assert!(t.second.call("team_names.accept", pending).await.is_err());
        }
        assert!(t.first.call("people.me", json!({})).await.is_ok());
        assert!(t.host.call("workspaces.update", json!({"id":t.ws,"name":"Host control"})).await.is_ok());
        t.host.k.shutdown().await;
    }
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
                (DECLINE, json!({"id":"offer"})),
                ("team_names.reclaim", json!({"id":"grant"})),
            ] {
                assert!(actor.call(op, input).await.is_err(), "{op}");
            }
        }
        k.shutdown().await;
    }
}

#[tokio::test]
async fn leaving_closes_only_the_departing_members_naming_offer_or_grant() {
    let t = team().await;
    let prior = t.first.call("devices.preview_leave_server", json!({})).await.unwrap();
    let offer_id = offer(&t, "first", RECIPIENT).await;
    let pending = proof(&t, &t.first, &offer_id).await;
    assert!(t.first.call("devices.leave_server", json!({"revision":prior["revision"]})).await.is_err());
    let review = t.first.call("devices.preview_leave_server", json!({})).await.unwrap();
    t.first.call("devices.leave_server", json!({"revision":review["revision"]})).await.unwrap();
    assert_eq!(code_state(&t.host, &pending["request_id"]), "closed");
    assert!(t.host.call(STATE, json!({})).await.unwrap()["offer"].is_null());
    let next = offer(&t, "second", NEXT).await;
    let answer = proof(&t, &t.second, &next).await;
    t.second.call("team_names.accept", answer).await.unwrap();
    assert_eq!(t.host.call(STATE, json!({})).await.unwrap()["grant"]["id"], next);
    let review = t.second.call("devices.preview_leave_server", json!({})).await.unwrap();
    t.second.call("devices.leave_server", json!({"revision":review["revision"]})).await.unwrap();
    assert!(t.host.call(STATE, json!({})).await.unwrap()["grant"].is_null());
    t.host.k.shutdown().await;
}
