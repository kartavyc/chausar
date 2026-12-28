use super::*;
use chausar_kernel::{Migration, Module, Op, Setup};
use chausar_outreach::{Outreach, suppression};
use std::time::Duration;
use tokio::sync::Notify;

#[derive(Default)]
struct ConsentPause {
    at: Mutex<Option<PauseAt>>,
    paused: Notify,
    resume: Notify,
}

enum PauseAt {
    Gather,
    Dispatch(&'static str),
}

// Pause the consent read after the real suppression operation has returned.
// The test can then write a genuine do-not-contact entry on another request.
struct PausedConsent(Arc<ConsentPause>);

impl Module for PausedConsent {
    fn name(&self) -> &'static str {
        Outreach.name()
    }

    fn migrations(&self) -> Vec<Migration> {
        Outreach.migrations()
    }

    fn register(&self, s: &mut Setup) {
        suppression::register(s);
        let control = self.0.clone();
        s.ops.add(Op::read("consent.check", "Check fictional call consent"), move |c: Ctx, query: Value| {
            let control = control.clone();
            async move {
                assert_eq!(query["address"], PEER);
                let pause = {
                    let mut at = control.at.lock().unwrap();
                    let pause = match at.as_ref() {
                        None => false,
                        Some(PauseAt::Gather) => true,
                        Some(PauseAt::Dispatch(tool)) => {
                            let ws = c.workspace()?;
                            c.read(|db| {
                                Ok(db.query_row(
                                    "SELECT EXISTS(SELECT 1 FROM receipts
                                     WHERE workspace_id=? AND tool=? AND state='sending')",
                                    [ws, tool],
                                    |row| row.get(0),
                                )?)
                            })?
                        }
                    };
                    if pause {
                        *at = None;
                    }
                    pause
                };
                if pause {
                    control.paused.notify_one();
                    control.resume.notified().await;
                }
                Ok(json!({"allowed":true,"record":{
                    "id":"fictional-permission","address":PEER,"channel":"call",
                    "evidence":{"given_by":"person","at":testkit::START}
                }}))
            }
        });
    }
}

impl ConsentPause {
    async fn suppress(&self, c: &Ctx) {
        tokio::time::timeout(Duration::from_secs(5), self.paused.notified()).await.unwrap();
        c.call("suppression.add", json!({"value":PEER,"reason":"Fictional caller opted out"})).await.unwrap();
        self.resume.notify_one();
    }
}

#[tokio::test]
async fn close_while_dial_waits_to_reserve_the_reply_grant_blocks_the_post() {
    let mut f = Fixture::with_recovery(Default::default(), true).await;
    let control = Arc::new(ConsentPause::default());
    let connect = Connect::default();
    connect.hub().set_base("twilio", &f.url);
    connect.hub().set_base("phone_callback_origin", "https://fixture.invalid");
    let k = testkit::kernel(vec![Box::new(connect), Box::new(PausedConsent(control.clone()))]).await;
    f.owner = testkit::owner(&k);
    let c = &f.owner;
    f.line = c.call("phone.connect", setup()).await.unwrap();
    let review = c.call("phone.review", offered(&f)).await.unwrap();
    let key = json!({"line_id":f.line["id"],"review_id":review["review_id"]});
    *control.at.lock().unwrap() = Some(PauseAt::Dispatch("phone.speak"));
    let close = async {
        tokio::time::timeout(Duration::from_secs(5), control.paused.notified()).await.unwrap();
        c.call("phone.conversation_close", key.clone()).await.unwrap();
        control.resume.notify_one();
    };
    let (result, ()) = tokio::join!(c.call("phone.speak", review), close);
    assert_eq!(result.unwrap_err().code, Code::Conflict);
    assert!(c.call("phone.conversation_status", key).await.unwrap().is_null());
    assert!(f.sim.lock().unwrap().posts.is_empty());
}

#[tokio::test]
async fn concurrent_do_not_contact_blocks_gather_transitions_and_phone_dispatches() {
    for stage in ["dial", "opt-in", "speech", "answer"] {
        let mut f = Fixture::with_recovery(Default::default(), true).await;
        let control = Arc::new(ConsentPause::default());
        let connect = Connect::default();
        connect.hub().set_base("twilio", &f.url);
        connect.hub().set_base("phone_callback_origin", "https://fixture.invalid");
        let k = testkit::kernel(vec![Box::new(connect), Box::new(PausedConsent(control.clone()))]).await;
        f.owner = testkit::owner(&k);
        let c = &f.owner;
        f.line = c.call("phone.connect", setup()).await.unwrap();
        let review = c.call("phone.review", offered(&f)).await.unwrap();
        if stage == "dial" {
            *control.at.lock().unwrap() = Some(PauseAt::Dispatch("phone.speak"));
            let (result, ()) = tokio::join!(c.call("phone.speak", review), control.suppress(c));
            assert_eq!(result.unwrap_err().code, Code::Denied);
            assert!(f.sim.lock().unwrap().posts.is_empty());
            continue;
        }
        let parties = c.call("phone.speak", review.clone()).await.unwrap()["parties"].clone();
        let call = Call::from_post(&f, &review, parties).await;
        if stage == "opt-in" {
            *control.at.lock().unwrap() = Some(PauseAt::Gather);
            let (event, ()) =
                tokio::join!(call.event(&call.press, OUT, &[("Digits", "1")]), control.suppress(c));
            assert_eq!(event.text().await.unwrap(), "<Response><Hangup/></Response>");
        } else {
            let url = call.opt_in().await;
            if stage == "speech" {
                *control.at.lock().unwrap() = Some(PauseAt::Gather);
                let (speech, ()) = tokio::join!(call.speak(&url, CALLER_WORDS), control.suppress(c));
                assert_eq!(speech, "<Response><Hangup/></Response>");
            } else {
                assert!(call.speak(&url, CALLER_WORDS).await.contains("<Pause"));
                let response = call.proposal(c).await;
                *control.at.lock().unwrap() = Some(PauseAt::Dispatch("phone.reply"));
                let (result, ()) = tokio::join!(c.call("phone.reply", response), control.suppress(c));
                assert_eq!(result.unwrap_err().code, Code::Denied);
            }
        }
        assert!(call.status(c).await.is_null(), "{stage}");
        assert_eq!(f.sim.lock().unwrap().posts.len(), 1, "{stage}");
    }
}
