//! Nobody is asked to approve something that cannot run: an operation's `ready` check runs before
//! policy, and its error comes back without an approval being made.

use chausar_kernel::testkit::{agent, owner};
use chausar_kernel::*;
use serde_json::{Value, json};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};

struct Outbox(Arc<AtomicBool>);
#[async_trait::async_trait]
impl Module for Outbox {
    fn name(&self) -> &'static str {
        "outbox_demo"
    }
    fn register(&self, s: &mut Setup) {
        let connected = self.0.clone();
        s.ops.add(
            Op::new(Effect::Send, "demo.send", "Send a demo message").ready(move |_: Ctx, _: Value| {
                let connected = connected.load(SeqCst);
                async move {
                    if connected {
                        Ok(())
                    } else {
                        Err(Error::new(Code::AuthRequired, "Demo mail is not connected yet."))
                    }
                }
            }),
            |_: Ctx, _: Value| async move { Ok::<Value, Error>(json!({ "sent": true })) },
        );
    }
}

fn approvals(k: &Kernel) -> i64 {
    k.db().read(|c| Ok(c.query_row("SELECT count(*) FROM approvals", [], |r| r.get(0))?)).unwrap()
}

#[tokio::test(flavor = "multi_thread")]
async fn no_approval_for_a_call_that_cannot_run() {
    let connected = Arc::new(AtomicBool::new(false));
    let k = testkit::kernel(vec![Box::new(Outbox(connected.clone()))]).await;
    let a = agent(&k, "agent_ready");
    let e = a.call("demo.send", json!({ "to": "x@example.test" })).await.unwrap_err();
    assert_eq!(e.code, Code::AuthRequired, "{e:?}");
    assert_eq!(approvals(&k), 0, "nobody is asked about something that cannot run");

    connected.store(true, SeqCst);
    let e = a.call("demo.send", json!({ "to": "x@example.test" })).await.unwrap_err();
    assert_eq!(e.code, Code::ApprovalRequired, "{e:?}");
    assert_eq!(approvals(&k), 1);

    // The owner is not stopped by the check before the call; the call itself says what is wrong.
    assert!(owner(&k).call("demo.send", json!({})).await.is_ok());
    k.shutdown().await;
}
