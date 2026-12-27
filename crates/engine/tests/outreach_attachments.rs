//! Match the approved workspace file to the bytes handed to a local mail connector.

use base64::Engine;
use chausar_careers::{Careers, sources::adapters::Bases};
use chausar_connect::{Conn, Connect, Connector, Identity, adapters::google::Gmail, manifest::Manifest};
use chausar_kernel::{Code, HOUR, Result, testkit};
use serde_json::{Value, json};
use std::sync::{Arc, Mutex};

struct LocalMail {
    gmail: Gmail,
    sent: Mutex<Vec<Value>>,
}

#[async_trait::async_trait]
impl Connector for LocalMail {
    fn manifest(&self) -> &Manifest {
        self.gmail.manifest()
    }

    async fn identify(&self, _: &Conn) -> Result<Identity> {
        unreachable!("the fixture installs a local account")
    }

    async fn call(&self, _: &Conn, verb: &str, input: Value) -> Result<Value> {
        assert_eq!(verb, "send");
        self.sent.lock().unwrap().push(input);
        Ok(json!({ "id": "mail_fixture", "thread": "thread_fixture" }))
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn candidate_mail_dispatch_requires_the_approved_workspace_file() {
    let mail = Arc::new(LocalMail { gmail: Gmail::new(), sent: Mutex::default() });
    // Begin in daytime UTC so a scheduled visit is outside the nightly quiet hours.
    let k = testkit::open(
        testkit::temp_home(),
        chausar_kernel::Clock::manual(testkit::START + 6 * HOUR),
        vec![
            Box::new(Connect::with(vec![mail.clone()])),
            Box::new(chausar_files::FilesModule::default()),
            Box::new(chausar_business::Business),
            Box::new(chausar_outreach::Outreach),
            Box::new(Careers {
                timers: false,
                bases: Bases::all_at("http://127.0.0.1:0"),
                submitters: vec![],
                bridge: None,
            }),
        ],
    );
    k.start().await.unwrap();
    let c = testkit::owner(&k);
    c.write(|tx| {
        tx.execute(
            "INSERT INTO connections(id,workspace_id,connector,label,method,state,scopes,config,account,created_at,updated_at)
             VALUES('con_desk',?,'gmail','Desk','none','ready','[]','{}',?,0,0)",
            [c.workspace()?, &json!({"id":"desk","name":"Desk","email":"desk@shop.test"}).to_string()],
        )?;
        Ok(())
    })
    .unwrap();
    let approved_file =
        c.call("files.write", json!({"path":"reviewed/notes.txt","text":"Your notes"})).await.unwrap();
    let swapped_file =
        c.call("files.write", json!({"path":"other/notes.txt","text":"Fake notes"})).await.unwrap();
    assert_eq!(approved_file["name"], swapped_file["name"]);
    assert_eq!(approved_file["size"], swapped_file["size"]);
    assert_ne!(approved_file["sha256"], swapped_file["sha256"]);

    let subject = "Your notes";
    let body = "Hello, your notes are attached.";
    for (to, picked) in [("asha@mail.example", &swapped_file), ("pat@mail.example", &approved_file)] {
        let candidate =
            c.call("careers.candidate_create", json!({"name":"Candidate","email":to})).await.unwrap();
        let sequence = c.call("outreach.start", json!({
            "recipient": {"address":to, "channel":"gmail"},
            "from":{"connection_id":"con_desk"},
            "purpose":"direct",
            "about":{"type":"candidate","id":candidate["id"]},
            "timezone":"UTC",
            "steps":[{"at":k.now() + HOUR, "text":body, "subject":subject, "files":[approved_file["id"]]}]
        })).await.unwrap();
        let step = &sequence["steps"][0];
        let approved = c
            .call(
                "outreach.approve",
                json!({
                    "id":sequence["id"], "step":step["id"], "fingerprint":step["fingerprint"]
                }),
            )
            .await
            .unwrap();
        assert_eq!(approved["steps"][0]["state"], "approved", "{approved}");
        // Claim the step without running its scheduled job. The real preflight and final send
        // guard then see the same state as when the job would call inbox.send.
        let id = step["id"].as_str().unwrap();
        c.write(|tx| {
            tx.execute("UPDATE outreach_steps SET state='sending' WHERE id=?", [id])?;
            Ok(())
        })
        .unwrap();
        let result = c.call("inbox.send", json!({
            "to":to, "channel":"gmail", "from":{"connection_id":"con_desk"},
            "purpose":"direct", "about":sequence["about"], "key":format!("outreach:{id}:0"),
            "subject":subject, "text":body, "files":[picked["id"]],
            "expect":[{"id":picked["id"],"name":picked["name"],"path":picked["path"],"sha256":picked["sha256"]}]
        })).await;
        if picked["id"] == approved_file["id"] {
            assert_eq!(result.unwrap()["state"], "sent");
        } else {
            let err = result.unwrap_err();
            assert_eq!(err.code, Code::NotAllowedNow, "{err:?}");
            assert_eq!(err.data.unwrap()["block"], "cannot_go");
            assert!(mail.sent.lock().unwrap().is_empty());
        }
    }
    {
        let sent = mail.sent.lock().unwrap();
        assert_eq!(sent.len(), 1);
        let attachment = &sent[0]["attachments"][0];
        assert_eq!(attachment["name"], "notes.txt");
        let bytes =
            base64::engine::general_purpose::STANDARD.decode(attachment["base64"].as_str().unwrap()).unwrap();
        assert_eq!(bytes, b"Your notes");
    }
    k.shutdown().await;
}
