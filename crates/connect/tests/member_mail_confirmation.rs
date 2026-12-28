mod common;

use chausar_connect::{
    Connect,
    adapters::mail::Mail,
    connector::{Conn, Connector, Identity},
    manifest::Manifest,
};
use chausar_kernel::{
    Actor, Code, Ctx, Result, Role,
    rusqlite::{OptionalExtension, params},
    testkit,
};
use serde_json::{Value, json};
use std::sync::{Arc, Mutex};

const DESK: &str = "desk@example.test";

struct Mailbox(Mail, Mutex<Vec<Value>>);

#[async_trait::async_trait]
impl Connector for Mailbox {
    fn manifest(&self) -> &Manifest {
        self.0.manifest()
    }

    async fn identify(&self, _: &Conn) -> Result<Identity> {
        panic!("already connected")
    }

    async fn call(&self, c: &Conn, verb: &str, input: Value) -> Result<Value> {
        assert_eq!(verb, "send");
        assert_eq!(c.row.account.as_ref().unwrap().email.as_deref(), Some(DESK));
        self.1.lock().unwrap().push(input);
        Ok(json!({"id":"synthetic", "thread":"synthetic"}))
    }
}

async fn grant(owner: &Ctx, account: &str, address: &str) -> Value {
    owner
        .call(
            "permissions.save",
            json!({"policy":{
                "title":"Mira can confirm mail from the desk",
                "rule":"allow",
                "scope":{"tools":["approvals.confirm_mail"],"effects":["send"],"connectors":["mail"],
                         "object_ids":["dev_member",account,address]}
            }}),
        )
        .await
        .unwrap()["id"]
        .clone()
}

async fn ask(agent: &Ctx, key: &str, account: &str, draft: bool) -> (Value, Value) {
    let letter = json!({"key":key,"channel":"mail","to":"reader@example.test",
        "from":{"connection_id":account},"subject":"April report","text":"Here is the report."});
    let input = if draft {
        let draft = agent.call("inbox.draft", letter).await.unwrap();
        json!({"draft_id":draft["id"],"key":key})
    } else {
        letter
    };
    let asked = agent.call("inbox.send", input.clone()).await.unwrap_err();
    assert_eq!(asked.code, Code::ApprovalRequired, "{asked:?}");
    (asked.data.unwrap()["approval_id"].clone(), input)
}

#[tokio::test]
async fn a_member_confirms_only_the_reviewed_mailbox_while_the_grant_is_current() {
    let mailbox = Arc::new(Mailbox(Mail::new(), Mutex::default()));
    let k = testkit::kernel(vec![
        Box::new(Connect::with(vec![mailbox.clone()])),
        Box::new(chausar_server::ServerModule::default()),
        Box::new(common::Outreach::default()),
    ])
    .await;
    let ws = testkit::first_workspace(&k);
    let owner = testkit::owner(&k);
    let agent = testkit::agent(&k, "agt_desk");
    let desk = common::ready_connection(&k, "mail", DESK);
    let other = common::ready_connection(&k, "mail", "other@example.test");
    owner.write(|tx| {
        for (id, role) in [("dev_member","member"), ("dev_peer","member"), ("dev_viewer","viewer")] {
            tx.execute("INSERT INTO devices(id,name,role,token_hash,created_at,workspaces) VALUES(?1,'Sample',?2,?1,0,?3)",
                params![id, role, json!([ws]).to_string()])?;
        }
        for (id, address) in [(&desk, DESK), (&other, "other@example.test")] {
            tx.execute("UPDATE connections SET config=json_object('address',?1,'smtp_host','smtp.example.test') WHERE id=?2",
                params![address, id])?;
        }
        Ok(())
    }).unwrap();
    let person = |device: &str, role| k.ctx(Actor::Person { device_id: device.into(), role }, Some(&ws));
    let member = person("dev_member", Role::Member);
    let peer = person("dev_peer", Role::Member);
    let viewer = person("dev_viewer", Role::Viewer);

    let (id, draft) = ask(&agent, "draft", &desk, true).await;
    let token = json!({"id":id,"seen":testkit::seen(&id)});
    let by_id = json!({"id":id});
    assert_eq!(member.call("approvals.mail_confirmation", by_id.clone()).await.unwrap(), Value::Null);
    assert_eq!(member.call("inbox.send", draft).await.unwrap_err().code, Code::Denied);
    let rule = grant(&owner, &desk, DESK).await;
    let offered = member.call("approvals.mail_confirmation", by_id.clone()).await.unwrap();
    assert_eq!(offered["facts"]["account"], DESK);
    assert_eq!(offered["facts"]["recipient"], "reader@example.test");
    let admin = agent
        .call(
            "permissions.save",
            json!({"policy":{
                "title":"Different tool","rule":"allow","scope":{"tools":["files.write"]}
            }}),
        )
        .await
        .unwrap_err();
    assert_eq!(admin.code, Code::ApprovalRequired);
    let admin = admin.data.unwrap()["approval_id"].clone();
    assert_eq!(
        member
            .call("approvals.confirm_mail", json!({"id":admin,"seen":testkit::seen(&admin)}))
            .await
            .unwrap_err()
            .code,
        Code::Denied
    );
    for actor in [&peer, &viewer, &agent] {
        assert!(actor.call("approvals.confirm_mail", token.clone()).await.is_err());
    }
    assert!(
        member.call("approvals.answer", json!({"id":id,"approve":true,"seen":token["seen"]})).await.is_err()
    );
    assert!(
        member
            .call("approvals.confirm_mail", json!({"id":id,"seen":token["seen"],"remember":"tool"}))
            .await
            .is_err()
    );
    assert_eq!(
        member.call("approvals.confirm_mail", json!({"id":id,"seen":"old"})).await.unwrap_err().code,
        Code::Conflict
    );
    let (ungranted, _) = ask(&agent, "different", &other, false).await;
    assert!(
        member
            .call("approvals.confirm_mail", json!({"id":ungranted,"seen":testkit::seen(&ungranted)}))
            .await
            .is_err()
    );

    owner.call("permissions.remove", json!({"id":rule})).await.unwrap();
    assert_eq!(member.call("approvals.mail_confirmation", by_id.clone()).await.unwrap(), Value::Null);
    assert_eq!(member.call("approvals.confirm_mail", token.clone()).await.unwrap_err().code, Code::Denied);
    assert_eq!(owner.call("approvals.get", by_id.clone()).await.unwrap()["state"], "pending");
    assert!(mailbox.1.lock().unwrap().is_empty());

    let rule = grant(&owner, &desk, DESK).await;
    member.call("approvals.confirm_mail", token.clone()).await.unwrap();
    assert!(member.call("approvals.confirm_mail", token).await.is_err());
    testkit::eventually("the one SMTP handoff", || !mailbox.1.lock().unwrap().is_empty()).await;
    assert_eq!(mailbox.1.lock().unwrap()[0]["text"], "Here is the report.");

    let direct = agent
        .call(
            "mail.send",
            json!({
                "connection_id":desk, "key":"direct", "to":"reader@example.test",
                "bcc":"copy@example.test", "subject":"Earlier letter", "text":"As reviewed."
            }),
        )
        .await
        .unwrap_err();
    assert_eq!(direct.code, Code::ApprovalRequired);
    let direct = direct.data.unwrap()["approval_id"].clone();
    member.call("approvals.confirm_mail", json!({"id":direct,"seen":testkit::seen(&direct)})).await.unwrap();
    testkit::eventually("the direct SMTP handoff", || mailbox.1.lock().unwrap().len() == 2).await;
    assert_eq!(mailbox.1.lock().unwrap()[1]["bcc"], "copy@example.test");

    owner.call("inbox.settings_save", json!({"quiet_from":0,"quiet_to":23})).await.unwrap();
    let (queued, _) = ask(&agent, "quiet", &desk, false).await;
    member.call("approvals.confirm_mail", json!({"id":queued,"seen":testkit::seen(&queued)})).await.unwrap();
    let state = || {
        k.db()
            .read(|db| {
                Ok(db
                    .query_row("SELECT state,scheduled_for FROM inbox_outbox WHERE key='quiet'", [], |r| {
                        Ok((r.get::<_, String>(0)?, r.get::<_, Option<i64>>(1)?))
                    })
                    .optional()?)
            })
            .unwrap()
    };
    testkit::eventually("quiet hours outbox entry", || state().is_some_and(|(s, _)| s == "queued")).await;
    let open = state().unwrap().1.unwrap();
    owner.call("permissions.remove", json!({"id":rule})).await.unwrap();
    k.clock().advance(open - k.now() + 1000);
    testkit::eventually("revoked queued mail discarded", || state().is_some_and(|(s, _)| s == "discarded"))
        .await;
    assert_eq!(mailbox.1.lock().unwrap().len(), 2);
    k.shutdown().await;
}
