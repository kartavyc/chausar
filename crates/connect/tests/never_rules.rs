//! A "never" rule for an address holds however the person is known: not in the records, added,
//! renamed, one guest among several, or a copy on an email.

mod common;

use chausar_kernel::{Code, Ctx, Error, Module, Op, Setup, testkit};
use serde_json::{Value, json};
use std::sync::{Arc, Mutex};

type People = Arc<Mutex<Vec<(String, String)>>>; // (name, email)

struct Records(People);
#[async_trait::async_trait]
impl Module for Records {
    fn name(&self) -> &'static str {
        "records_stub"
    }
    fn register(&self, s: &mut Setup) {
        let people = self.0.clone();
        s.ops.add(Op::read("objects.query", "Stub query"), move |_: Ctx, i: Value| {
            let people = people.clone();
            async move {
                let want = i["where"][0]["value"].as_str().unwrap_or_default().to_string();
                let rows: Vec<Value> = people
                    .lock()
                    .unwrap()
                    .iter()
                    .enumerate()
                    .filter(|(_, (_, e))| e.contains(&want))
                    .map(|(n, (name, e))| json!({ "id": format!("obj_{n}"), "title": name, "fields": { "name": name, "email": e } }))
                    .collect();
                Ok::<Value, Error>(json!({ "rows": rows, "total": rows.len() }))
            }
        });
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn never_holds_whatever_the_name() {
    let people: People = Arc::default();
    let k = testkit::kernel(vec![
        Box::new(chausar_connect::Connect::default()),
        Box::new(Records(people.clone())),
    ])
    .await;
    let owner = testkit::owner(&k);
    // Connected, so the rule is what stops it; nothing here reaches Google.
    common::ready_connection(&k, "gmail", "shop@example.test");
    owner
        .call(
            "permissions.save",
            json!({ "policy": { "title": "Never write to Asha", "rule": "deny", "scope": { "recipients": ["asha@example.test"] } } }),
        )
        .await
        .unwrap();
    let agent = testkit::agent(&k, "agent_sales");
    let refused = |what: &str, r: Result<Value, Error>| {
        let e = r.expect_err(what);
        assert_eq!(e.code, Code::Denied, "{what}: {e:?}");
    };
    let email = || json!({ "channel": "gmail", "to": "asha@example.test", "text": "Hello", "key": "n1" });

    refused("not in the records", agent.call("inbox.send", email()).await);
    people.lock().unwrap().push(("Asha Traders".into(), "asha@example.test".into()));
    let (_, f) = agent.facts("inbox.send", &email()).await.unwrap();
    assert_eq!(f.recipient_name.as_deref(), Some("Asha Traders"));
    refused("added to the records", agent.call("inbox.send", email()).await);
    people.lock().unwrap()[0].0 = "Asha Traders Pvt Ltd".into();
    refused("renamed", agent.call("inbox.send", email()).await);
    refused(
        "one guest among several",
        agent
            .call(
                "calendar.book",
                json!({ "title": "Review", "start_at": testkit::START, "duration_minutes": 30, "key": "c1",
                        "attendees": ["ravi@example.test", "asha@example.test", "meena@example.test"] }),
            )
            .await,
    );
    refused(
        "second address on an email",
        agent.call("gmail.send", json!({ "to": "ravi@example.test, asha@example.test", "text": "Hi" })).await,
    );
    refused(
        "a copy",
        agent
            .call("gmail.send", json!({ "to": "ravi@example.test", "cc": "asha@example.test", "text": "Hi" }))
            .await,
    );
    let (_, f) = agent
        .facts("gmail.send", &json!({ "to": "ravi@example.test", "cc": "asha@example.test; meena@example.test", "text": "Hi" }))
        .await
        .unwrap();
    assert_eq!(f.recipient.as_deref(), Some("ravi@example.test"));
    assert_eq!(f.recipients, vec!["asha@example.test".to_string(), "meena@example.test".to_string()]);
    let lines =
        |key: &str| f.shown.iter().filter(|s| s.label == key).map(|s| s.text.as_str()).collect::<Vec<_>>();
    assert_eq!(lines("To"), ["ravi@example.test"]);
    assert_eq!(lines("Cc"), ["asha@example.test; meena@example.test"]);

    // Someone else is not caught by Asha's rule: it goes to the owner, not refused.
    let e = agent.call("gmail.send", json!({ "to": "ravi@example.test", "text": "Hi" })).await.unwrap_err();
    assert_ne!(e.code, Code::Denied, "{e:?}");
    k.shutdown().await;
}
