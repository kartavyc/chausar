use super::*;
use chausar_kernel::{Autonomy, SECOND};
use reqwest::{Client, Url};
use std::future::{Future, poll_fn};
use std::pin::{Pin, pin};
use std::task::Poll;
use std::time::Duration;

#[path = "conversation/consent_races.rs"]
mod consent_races;

const CALLER_WORDS: &str = "Fictional caller <script> asks for a new time";
const OWNER_WORDS: &str = "Fictional answer <Say> & exact wording";

fn offered(f: &Fixture) -> Value {
    let mut input = f.message();
    input["listen"] = json!(true);
    input
}

fn action(xml: &str) -> Url {
    Url::parse(xml.split_once("action=\"").unwrap().1.split_once('"').unwrap().0).unwrap()
}

fn local_url(local: &Url, remote: &Url) -> Url {
    let mut url = local.clone();
    url.set_path(remote.path());
    url.set_query(remote.query());
    url
}

struct Call {
    key: Value,
    parties: Value,
    press: Url,
    completion: Url,
    client: Client,
    callback: tokio::task::JoinHandle<()>,
}

impl Drop for Call {
    fn drop(&mut self) {
        self.callback.abort();
    }
}

impl Call {
    async fn dial(f: &Fixture) -> Self {
        f.record(true).await;
        let review = f.owner.call("phone.review", offered(f)).await.unwrap();
        assert!(review["conversation_prompts"]["opt_in"].as_str().unwrap().contains('1'));
        let parties = f.owner.call("phone.speak", review.clone()).await.unwrap()["parties"].clone();
        Self::from_post(f, &review, parties).await
    }

    async fn from_post(f: &Fixture, review: &Value, parties: Value) -> Self {
        let (opening, status) = {
            let simulator = f.sim.lock().unwrap();
            assert_eq!(simulator.posts.len(), 1);
            let post = &simulator.posts[0].1;
            assert_eq!(post["Record"], "false");
            assert_eq!(post["TimeLimit"], "60");
            (post["Twiml"].clone(), Url::parse(&post["StatusCallback"]).unwrap())
        };
        assert!(opening.contains("input=\"dtmf\""));
        assert!(
            opening.find(review["conversation_prompts"]["disclosure"].as_str().unwrap()).unwrap()
                < opening.find("<Gather").unwrap()
        );
        assert!(opening.contains("numDigits=\"1\""));
        assert!(opening.contains("actionOnEmptyResult=\"true\""));
        assert!(!opening.contains("input=\"speech\""));
        assert!(!opening.contains("<Record"));
        let (press, callback) = receipt_recovery::callback_server(&f.owner, &action(&opening)).await;
        let completion = local_url(&press, &status);
        let key = json!({"line_id":f.line["id"],"review_id":review["review_id"]});
        Self {
            key,
            parties,
            press,
            completion,
            client: Client::builder().no_proxy().build().unwrap(),
            callback,
        }
    }

    async fn event(&self, url: &Url, sid: &str, extra: &[(&str, &str)]) -> reqwest::Response {
        assert_eq!(url.host_str(), Some("127.0.0.1"));
        let mut form = vec![("AccountSid", ACCOUNT), ("CallSid", sid), ("From", LINE), ("To", PEER)];
        form.extend_from_slice(extra);
        self.client.post(url.clone()).form(&form).send().await.unwrap()
    }

    async fn opt_in(&self) -> Url {
        let response = self.event(&self.press, OUT, &[("Digits", "1")]).await;
        assert_eq!(response.status(), 200);
        assert_eq!(response.headers()["cache-control"], "no-store");
        let xml = response.text().await.unwrap();
        assert!(xml.contains("input=\"speech\""));
        assert!(xml.contains("language=\"hi-IN\""));
        assert!(!xml.contains("<Record"));
        local_url(&self.press, &action(&xml))
    }

    async fn speak(&self, url: &Url, words: &str) -> String {
        self.event(url, OUT, &[("SpeechResult", words)]).await.text().await.unwrap()
    }

    async fn status(&self, c: &Ctx) -> Value {
        c.call("phone.conversation_status", self.key.clone()).await.unwrap()
    }

    async fn proposal(&self, c: &Ctx) -> Value {
        c.call("phone.reply_review", json!({"key":self.key,"message":OWNER_WORDS})).await.unwrap()
    }
}

async fn wait_for_create_post(f: &Fixture, mut dial: Pin<&mut impl Future>) {
    // The simulator runs on this same runtime thread. Leave the create future
    // unpolled once the provider has received its POST.
    poll_fn(|cx| {
        if !f.sim.lock().unwrap().posts.is_empty() {
            return Poll::Ready(());
        }
        assert!(dial.as_mut().poll(cx).is_pending());
        Poll::Pending
    })
    .await;
}

#[tokio::test(flavor = "current_thread")]
async fn signed_status_proof_allows_one_reply_before_the_create_ack() {
    let f = Fixture::with_recovery(Default::default(), true).await;
    let c = &f.owner;
    f.record(true).await;
    let review = c.call("phone.review", offered(&f)).await.unwrap();
    let mut dial = pin!(c.call("phone.speak", review.clone()));
    wait_for_create_post(&f, dial.as_mut()).await;
    let call = Call::from_post(&f, &review, Value::Null).await;
    let mut press = pin!(call.opt_in());
    tokio::select! {
        _ = &mut press => panic!("Gather responded before the receipt had any call SID proof"),
        _ = tokio::time::sleep(Duration::from_millis(50)) => {}
    }
    assert_eq!(call.event(&call.completion, OUT, &[("CallStatus", "initiated")]).await.status(), 204);
    let same_number = call.event(&call.press, OTHER_OUT, &[("Digits", "1")]).await.text().await.unwrap();
    assert_eq!(same_number, "<Response><Hangup/></Response>");
    let reply = press.await;
    assert!(call.speak(&reply, CALLER_WORDS).await.contains("<Pause"));
    assert_eq!(dial.await.unwrap()["parties"]["sid"], OUT);
    assert_eq!(call.status(c).await["text"], CALLER_WORDS);
}

#[tokio::test(flavor = "current_thread")]
async fn terminal_callback_before_ack_does_not_leave_conversation_authority() {
    let f = Fixture::with_recovery(Default::default(), true).await;
    let c = &f.owner;
    f.record(true).await;
    let review = c.call("phone.review", offered(&f)).await.unwrap();
    let mut dial = pin!(c.call("phone.speak", review.clone()));
    wait_for_create_post(&f, dial.as_mut()).await;
    let call = Call::from_post(&f, &review, Value::Null).await;
    assert_eq!(call.event(&call.completion, OUT, &[("CallStatus", "completed")]).await.status(), 204);
    assert_eq!(dial.await.unwrap()["parties"]["sid"], OUT);
    assert!(call.status(c).await.is_null());
    let gather = call.event(&call.press, OUT, &[("Digits", "1")]).await.text().await.unwrap();
    assert_eq!(gather, "<Response><Hangup/></Response>");
}

#[tokio::test(flavor = "current_thread")]
async fn close_before_the_dial_ack_revokes_even_a_proved_call() {
    let f = Fixture::with_recovery(Default::default(), true).await;
    let c = &f.owner;
    f.record(true).await;
    let review = c.call("phone.review", offered(&f)).await.unwrap();
    let mut dial = pin!(c.call("phone.speak", review.clone()));
    wait_for_create_post(&f, dial.as_mut()).await;
    let call = Call::from_post(&f, &review, Value::Null).await;
    assert_eq!(call.event(&call.completion, OUT, &[("CallStatus", "initiated")]).await.status(), 204);
    c.call("phone.conversation_close", call.key.clone()).await.unwrap();
    let gather = call.event(&call.press, OUT, &[("Digits", "1")]).await.text().await.unwrap();
    assert_eq!(gather, "<Response><Hangup/></Response>");
    assert_eq!(dial.await.unwrap()["parties"]["sid"], OUT);
    assert!(call.status(c).await.is_null());
    assert_eq!(f.sim.lock().unwrap().posts.len(), 1);
}

#[tokio::test]
async fn exact_gather_retries_preserve_one_reply_and_its_original_deadline() {
    let f = Fixture::with_recovery(Default::default(), true).await;
    let call = Call::dial(&f).await;
    let c = &f.owner;
    let (first, retry) = tokio::join!(call.opt_in(), call.opt_in());
    assert_eq!(first, retry);
    let (first_response, again) =
        tokio::join!(call.speak(&first, CALLER_WORDS), call.speak(&first, CALLER_WORDS));
    assert!(first_response.contains("<Pause"));
    assert_eq!(again, first_response);
    let before = call.status(c).await["remaining_ms"].as_i64().unwrap();
    c.k.clock().advance(5 * SECOND);
    assert_eq!(call.speak(&first, CALLER_WORDS).await, first_response);
    assert_eq!(call.speak(&first, "Different fictional words").await, "<Response><Hangup/></Response>");
    let status = call.status(c).await;
    assert_eq!(status["text"], CALLER_WORDS);
    assert!(status["remaining_ms"].as_i64().unwrap() <= before - 4 * SECOND);
    let late_consent = call.event(&call.press, OUT, &[("Digits", "1")]).await.text().await.unwrap();
    assert!(!late_consent.contains("input=\"speech\""));
    c.k.clock().advance(17 * SECOND);
    assert_eq!(call.speak(&first, CALLER_WORDS).await, "<Response><Hangup/></Response>");
    assert!(call.status(c).await.is_null());
}

#[tokio::test]
async fn one_signed_opt_in_and_one_exact_response_stay_on_the_created_call() {
    let f = Fixture::with_recovery(Autonomy::Autonomous, true).await;
    let c = &f.owner;
    let call = Call::dial(&f).await;
    assert_eq!(call.status(c).await["state"], "waiting_for_consent");

    let mut forged = call.press.clone();
    forged.set_query(Some("proof=forged"));
    assert_eq!(call.event(&forged, OUT, &[("Digits", "1")]).await.status(), 403);
    let wrong_call = call.event(&call.press, OTHER_OUT, &[("Digits", "1")]).await.text().await.unwrap();
    assert_eq!(wrong_call, "<Response><Hangup/></Response>");
    let mut cross_stage = call.press.clone();
    cross_stage.set_path(&call.press.path().replace("/consent", "/reply"));
    assert_eq!(call.event(&cross_stage, OUT, &[("SpeechResult", CALLER_WORDS)]).await.status(), 403);
    assert!(c.call("phone.reply_review", json!({"key":call.key,"message":OWNER_WORDS})).await.is_err());
    let reply_url = call.opt_in().await;
    assert_eq!(call.status(c).await["state"], "waiting_for_reply");
    assert_eq!(
        call.speak(&reply_url, CALLER_WORDS).await,
        "<Response><Pause length=\"25\"/><Hangup/></Response>"
    );
    assert_eq!(call.status(c).await["text"], CALLER_WORDS);
    let review = call.proposal(c).await;
    assert_eq!(review["call_id"], OUT);
    assert_eq!(review["request"]["message"], OWNER_WORDS);

    let other =
        c.call("workspaces.create", json!({"name":"Other fictional calls","kind":"business"})).await.unwrap();
    assert!(call.status(&c.k.ctx(Actor::Owner, other["id"].as_str())).await.is_null());
    for reader in [
        testkit::agent(&c.k, "fictional"),
        c.clone().with_remote_origin(true),
        c.clone().with_device(Some("fictional-device"), true),
        c.k.ctx(
            Actor::Person { role: Role::Member, device_id: "fictional-member".into() },
            c.workspace_opt().as_deref(),
        ),
    ] {
        assert_eq!(
            reader.call("phone.conversation_status", call.key.clone()).await.unwrap_err().code,
            Code::Denied
        );
        assert_eq!(reader.call("phone.reply", review.clone()).await.unwrap_err().code, Code::Denied);
    }
    let mut changed = review.clone();
    changed["request"]["message"] = json!("A different message");
    assert!(c.call("phone.reply", changed).await.is_err());
    let current = call.proposal(c).await;
    assert!(c.call("phone.reply", review).await.is_err());
    let (one, two) = tokio::join!(c.call("phone.reply", current.clone()), c.call("phone.reply", current));
    assert_ne!(one.is_ok(), two.is_ok());
    assert_eq!(one.or(two).unwrap()["parties"], call.parties);
    assert!(call.status(c).await.is_null());
    assert!(!call.speak(&reply_url, CALLER_WORDS).await.contains("<Pause"));
    {
        let sim = f.sim.lock().unwrap();
        assert_eq!(sim.posts.len(), 2);
        assert_eq!(sim.posts[1].0, format!("Calls/{OUT}.json"));
        assert_eq!(sim.posts[1].1.len(), 1);
        assert!(sim.posts[1].1["Twiml"].contains("Fictional answer &lt;Say&gt; &amp; exact wording"));
        assert!(sim.posts[1].1["Twiml"].ends_with("<Hangup/></Response>"));
    }
    let receipts = c.call("receipts.list", json!({})).await.unwrap().to_string();
    let history = f.recent().await.to_string();
    let events: String = c
        .read(|db| Ok(db.query_row("SELECT COALESCE(group_concat(data),'') FROM events", [], |r| r.get(0))?))
        .unwrap();
    for public in [&receipts, &history, &events] {
        assert!(!public.contains(CALLER_WORDS));
        assert!(!public.contains(OWNER_WORDS));
        assert!(!public.contains("proof="));
    }
    assert!(receipts.contains("phone.reply"));
}

#[tokio::test]
async fn declining_or_giving_no_usable_reply_never_opens_an_answer() {
    for invalid in ["decline", "silence", "too long", "duplicate"] {
        let f = Fixture::with_recovery(Default::default(), true).await;
        let call = Call::dial(&f).await;
        let result = if invalid == "decline" {
            call.event(&call.press, OUT, &[("Digits", "2")]).await.text().await.unwrap()
        } else {
            let reply = call.opt_in().await;
            match invalid {
                "silence" => call.speak(&reply, "").await,
                "too long" => call.speak(&reply, &"x".repeat(601)).await,
                _ => call
                    .event(
                        &reply,
                        OUT,
                        &[("SpeechResult", CALLER_WORDS), ("SpeechResult", "different reply")],
                    )
                    .await
                    .text()
                    .await
                    .unwrap(),
            }
        };
        assert_eq!(result, "<Response><Hangup/></Response>");
        assert!(
            f.owner.call("phone.reply_review", json!({"key":call.key,"message":OWNER_WORDS})).await.is_err()
        );
        assert_eq!(f.sim.lock().unwrap().posts.len(), 1);
    }
}

#[tokio::test]
async fn a_private_reply_cannot_be_read_or_answered_at_any_agent_autonomy() {
    for level in [Autonomy::Suggest, Autonomy::Prepare, Autonomy::WithinLimits, Autonomy::Autonomous] {
        let f = Fixture::with_recovery(level, true).await;
        let call = Call::dial(&f).await;
        let reply = call.opt_in().await;
        call.speak(&reply, CALLER_WORDS).await;
        let review = call.proposal(&f.owner).await;
        let agent = testkit::agent(&f.owner.k, "fictional");
        assert_eq!(agent.autonomy().unwrap(), level);
        for (op, input) in [
            ("phone.conversation_status", call.key.clone()),
            ("phone.reply_review", json!({"key":call.key,"message":OWNER_WORDS})),
            ("phone.reply", review),
        ] {
            assert_eq!(agent.call(op, input).await.unwrap_err().code, Code::Denied);
        }
        assert_eq!(f.sim.lock().unwrap().posts.len(), 1);
    }
}

#[tokio::test]
async fn answer_grants_fail_closed_on_expiry_close_completion_line_loss_or_withdrawal() {
    for revoke in
        ["expire", "close", "completion", "history", "watch", "hangup", "disconnect", "withdraw", "archive"]
    {
        let f = Fixture::with_recovery(Default::default(), true).await;
        let c = &f.owner;
        let call = Call::dial(&f).await;
        let url = call.opt_in().await;
        call.speak(&url, CALLER_WORDS).await;
        let review = call.proposal(c).await;
        match revoke {
            "expire" => c.k.clock().advance(22 * SECOND),
            "close" => {
                c.call("phone.conversation_close", call.key.clone()).await.unwrap();
            }
            "completion" => {
                call.event(&call.completion, OTHER_OUT, &[("CallStatus", "completed")]).await;
                assert_eq!(call.status(c).await["text"], CALLER_WORDS);
                assert_eq!(
                    call.event(&call.completion, OUT, &[("CallStatus", "completed")]).await.status(),
                    204
                );
            }
            "history" | "watch" => {
                f.sim.lock().unwrap().ended = true;
                let mut input = json!({"id":f.line["id"]});
                if revoke == "watch" {
                    input["watch"] = call.parties.clone();
                }
                let history = c.call("phone.recent", input).await.unwrap();
                assert!(
                    history["calls"]
                        .as_array()
                        .unwrap()
                        .iter()
                        .any(|row| { row["parties"]["sid"] == OUT && row["status"] == "completed" })
                );
                assert!(call.status(c).await.is_null());
                f.sim.lock().unwrap().ended = false;
            }
            "hangup" => {
                c.call("phone.end", call.parties.clone()).await.unwrap();
            }
            "disconnect" => {
                c.call("phone.disconnect", json!({"id":f.line["id"]})).await.unwrap();
            }
            "archive" => {
                let ws = json!({"id":c.workspace().unwrap()});
                c.call("workspaces.archive", ws.clone()).await.unwrap();
                c.call("workspaces.restore", ws).await.unwrap();
            }
            _ => {
                f.record(false).await;
            }
        }
        assert!(c.call("phone.reply", review).await.is_err(), "{revoke}");
        assert!(call.status(c).await.is_null());
        assert!(!call.speak(&url, CALLER_WORDS).await.contains("<Pause"));
        assert!(!f.sim.lock().unwrap().posts.iter().skip(1).any(|(_, form)| form.contains_key("Twiml")));
    }
}

#[tokio::test]
async fn missing_callback_and_uncertain_dial_do_not_create_conversation_authority() {
    let f = Fixture::with_recovery(Default::default(), true).await;
    let c = &f.owner;
    let hub = c.k.ext::<chausar_connect::Hub>().unwrap();
    hub.set_base("phone_callback_origin", "http://fixture.invalid");
    assert_eq!(c.call("phone.conversation_available", json!({})).await.unwrap(), false);
    f.record(true).await;
    assert_eq!(c.call("phone.review", offered(&f)).await.unwrap_err().code, Code::Unavailable);
    hub.set_base("phone_callback_origin", "https://fixture.invalid");
    let review = c.call("phone.review", offered(&f)).await.unwrap();
    f.sim.lock().unwrap().drop_outbound_ack = true;
    assert_eq!(c.call("phone.speak", review.clone()).await.unwrap_err().code, Code::Uncertain);
    let key = json!({"line_id": f.line["id"], "review_id": review["review_id"]});
    let grant = {
        let sim = f.sim.lock().unwrap();
        assert_eq!(sim.posts.len(), 1);
        action(&sim.posts[0].1["Twiml"])
    };
    let (url, callback) = receipt_recovery::callback_server(c, &grant).await;
    let call = Call {
        key,
        parties: Value::Null,
        press: url.clone(),
        completion: url,
        client: Client::builder().no_proxy().build().unwrap(),
        callback,
    };
    let xml = call.event(&call.press, OUT, &[("Digits", "1")]).await.text().await.unwrap();
    assert_eq!(xml, "<Response><Hangup/></Response>");
    assert!(call.status(c).await.is_null());
}

#[tokio::test]
async fn uncertain_response_does_not_speak_again() {
    let f = Fixture::with_recovery(Default::default(), true).await;
    let c = &f.owner;
    let call = Call::dial(&f).await;
    let url = call.opt_in().await;
    call.speak(&url, CALLER_WORDS).await;
    let review = call.proposal(c).await;
    f.sim.lock().unwrap().uncertain = true;
    assert_eq!(c.call("phone.reply", review.clone()).await.unwrap_err().code, Code::Uncertain);
    assert!(c.call("phone.reply", review).await.is_err());
    assert!(call.status(c).await.is_null());
    assert_eq!(f.sim.lock().unwrap().posts.len(), 2);
    assert_eq!(f.recent().await["unresolved"], true);
}
