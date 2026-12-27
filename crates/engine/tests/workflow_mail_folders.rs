//! One local mailbox, real MIME parsing, poll transaction, event delivery and workflow jobs.
use chausar_connect::{
    Conn, Connect, Connector, Identity, Inbound,
    adapters::{email, google::Gmail},
    connection,
    connector::Batch,
    manifest::Manifest,
};
use chausar_kernel::{Result, testkit};
use chausar_workflows::Workflows;
use serde_json::{Value, json};
use std::sync::Arc;

struct LocalMail(Gmail);

fn letter(id: &str, from: &str, labels: Value, headers: &str) -> Inbound {
    let raw =
        format!("From: {from}\r\nSubject: Quote\r\nMessage-ID: <{id}@shop.test>\r\n{headers}\r\nSame text");
    let mut item =
        email::read(raw.as_bytes(), id.into(), Some("conversation".into()), "desk@shop.test").unwrap();
    item.meta["folder_ids"] = labels;
    item
}

#[async_trait::async_trait]
impl Connector for LocalMail {
    fn manifest(&self) -> &Manifest {
        self.0.manifest()
    }
    async fn identify(&self, _: &Conn) -> Result<Identity> {
        unreachable!()
    }
    async fn call(&self, _: &Conn, _: &str, _: Value) -> Result<Value> {
        unreachable!()
    }
    async fn poll(&self, _: &Conn, cursor: Option<Value>) -> Result<Option<Batch>> {
        if cursor.is_some() {
            return Ok(Some(Batch::default()));
        }
        let labels = json!(["INBOX", "Label_7"]);
        let from = "pat@shop.test";
        let mut items = vec![
            letter("other", from, json!(["INBOX", "Label_70"]), ""),
            letter("missing", from, Value::Null, "X-Gmail-Labels: Label_7\r\n"),
            letter("sender", "pat@shop.test.invalid", labels.clone(), ""),
            letter("self", "desk@shop.test", labels.clone(), ""),
            letter("loop", from, labels.clone(), "Auto-Submitted: no\r\naUtO-sUbMiTtEd: auto-replied\r\n"),
            letter("away", from, labels.clone(), "X-Auto-Response-Suppress: OOF, AutoReply\r\n"),
            letter("report", from, labels.clone(), "Return-Path: <>\r\n"),
            letter("right", from, labels, "Auto-Submitted: no\r\n"),
        ];
        // A later label change on a previously filed message cannot constitute new mail.
        items.push(items.last().unwrap().clone());
        items.push(letter("other", from, json!(["Label_7"]), ""));
        Ok(Some(Batch { items, cursor: Some(json!({"page":1})), more: false }))
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn only_the_filed_message_in_the_chosen_mailbox_and_folder_starts_work() {
    let connect = Connect::with(vec![Arc::new(LocalMail(Gmail::new()))]);
    let k = testkit::kernel(vec![Box::new(connect), Box::new(Workflows)]).await;
    let ctx = testkit::owner(&k);
    let ws = ctx.workspace().unwrap();
    let account = ctx.write(|tx| {
        tx.execute(
            "INSERT INTO connections(id,workspace_id,connector,label,method,state,scopes,config,account,created_at,updated_at)
             VALUES('con_desk',?,'gmail','Desk','none','ready','[]','{}',?,0,0)",
            [ws, &json!({"id":"desk","name":"Desk","email":"desk@shop.test"}).to_string()],
        )?;
        connection::get(tx, ws, "con_desk")
    }).unwrap();
    for account_id in ["desk", "replaced"] {
        let saved = ctx.call("workflows.save", json!({"title":"Sort quotes","definition":{
            "nodes":[
                {"id":"start","kind":"trigger","config":{
                    "on":"message","channel":"any_email","sender":"@shop.test","subject":"Quote",
                    "mailbox":{"connection_id":"con_desk","account_id":account_id},"folder_id":"Label_7"
                }},
                {"id":"finish","kind":"end","config":{"result":"{{ trigger.folder_ids }}"}}
            ],
            "edges":[{"from":"start","to":"finish"}]
        }})).await.unwrap();
        ctx.call("workflows.publish", json!({"id":saved["id"], "hash":saved["hash"]})).await.unwrap();
    }

    // A generic import cannot vouch for the label, even with plausible provider metadata.
    let imported = letter("import", "pat@shop.test", json!(["INBOX", "Label_7"]), "");
    chausar_connect::poll::receive(&ctx, &account, &[imported], None).unwrap();
    let poll = ctx.call("connections.gmail_check", json!({"id":account.id})).await.unwrap();
    assert_eq!(poll["new_messages"], 7);
    assert_eq!(poll["duplicates"], 2);
    testkit::eventually("the matching email and all account checks", || {
        ctx.read(|db| Ok(db.query_row(
            "SELECT EXISTS(SELECT 1 FROM workflow_runs WHERE state='done' AND json_extract(input,'$.event.external_id')='right')
             AND NOT EXISTS(SELECT 1 FROM jobs WHERE kind='workflows.fire' AND state NOT IN ('done','failed'))",
            [], |r| r.get::<_,bool>(0),
        )?)).unwrap()
    }).await;
    let runs = ctx
        .read(|db| {
            let mut q = db.prepare("SELECT input FROM workflow_runs")?;
            Ok(q.query_map([], |r| r.get::<_, String>(0))?
                .collect::<chausar_kernel::rusqlite::Result<Vec<_>>>()?)
        })
        .unwrap();
    assert_eq!(runs.len(), 1, "{runs:?}");
    let input: Value = serde_json::from_str(&runs[0]).unwrap();
    assert_eq!(input["folder_ids"], json!(["INBOX", "Label_7"]));
    assert_eq!(input["folder_ids"], input["event"]["folder_ids"]);
    k.shutdown().await;
}
