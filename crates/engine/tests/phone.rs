//! Real kernel, real consent and receipts, fictional numbers and a loopback-only Twilio.
#[path = "phone/conversation.rs"]
mod conversation;
#[path = "phone/privacy.rs"]
mod privacy;
#[path = "phone/receipt_recovery.rs"]
mod receipt_recovery;

use chausar_connect::Connect;
use chausar_kernel::{Actor, Code, Ctx, DAY, MINUTE, Role, testkit};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

const ACCOUNT: &str = "ACaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
const NUMBER: &str = "PNbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";
const OUT: &str = "CA11111111111111111111111111111111";
const IN: &str = "CA22222222222222222222222222222222";
const OTHER_OUT: &str = "CA33333333333333333333333333333333";
const LINE: &str = "+12025550101";
const PEER: &str = "+12025550102";

#[derive(Default)]
struct Simulator {
    posts: Vec<(String, BTreeMap<String, String>)>,
    requests: usize,
    expensive: bool,
    withdraw_on_price: Option<(Ctx, Value)>,
    missing_rate: bool,
    lagging: bool,
    wrong_account: bool,
    uncertain: bool,
    drop_outbound_ack: bool,
    wrong_recovery_read: bool,
    recovery_status: Option<&'static str>,
    malformed_lookup: bool,
    ended: bool,
    ringing: bool,
}

impl Simulator {
    fn row(&self, incoming: bool) -> Value {
        let status = if self.ended {
            "completed"
        } else if self.ringing {
            "ringing"
        } else {
            "in-progress"
        };
        json!({
            "account_sid": if self.wrong_account { "other" } else {ACCOUNT},
            "phone_number_sid":NUMBER,
            "sid":if incoming {IN} else {OUT},
            "direction":if incoming {"inbound"} else {"outbound-api"},
            "from":if incoming {PEER} else {LINE},
            "to":if incoming {LINE} else {PEER},
            "date_created":"Mon, 05 Jan 2026 04:31:00 +0000",
            "status":status,"price":"-0.0130","price_unit":"USD","duration":"12",
            "ignored":"private provider text"
        })
    }

    fn answer(&mut self, method: &str, path: &str, form: &str) -> Value {
        self.requests += 1;
        let url = reqwest::Url::parse(&format!("http://127.0.0.1{path}")).unwrap();
        let query: BTreeMap<_, _> = url.query_pairs().into_owned().collect();
        let route = url.path();
        if route.starts_with("/v2/Voice/Numbers/") {
            assert_eq!(method, "GET");
            if self.missing_rate {
                return json!({});
            }
            return json!({"origination_number":query["OriginationNumber"], "destination_number":route.rsplit('/').next().unwrap(),
                "price_unit":"USD","outbound_call_prices":[{"current_price": if self.expensive {"0.014"} else {"0.013"}}],
                "inbound_call_price":{"current_price":"0.0085"}});
        }
        let part = route.strip_prefix(&format!("/2010-04-01/Accounts/{ACCOUNT}/")).unwrap();
        if method == "POST" {
            let body = reqwest::Url::parse(&format!("http://127.0.0.1/?{form}")).unwrap();
            let fields: BTreeMap<_, _> = body.query_pairs().into_owned().collect();
            self.ended = fields.contains_key("Status");
            self.posts.push((part.into(), fields));
            if self.drop_outbound_ack && part == "Calls.json" {
                return Value::Null;
            }
            if self.uncertain {
                return json!({"sid":OUT});
            }
            return self.row(part.contains(IN));
        }
        match part {
            "IncomingPhoneNumbers.json" => {
                assert_eq!(query["PhoneNumber"], LINE);
                json!({"incoming_phone_numbers":[{"sid":NUMBER,"account_sid":ACCOUNT,"phone_number":LINE,
                    "capabilities":{"voice":true},"voice_url":"https://example.invalid/hello"}]})
            }
            "Calls.json" => {
                if self.lagging {
                    return json!({"calls":[]});
                }
                let incoming = query.contains_key("To");
                let mut unknown = self.row(incoming);
                unknown["account_sid"] = json!("another account");
                let mut third_party = self.row(false);
                third_party["sid"] = json!(OTHER_OUT);
                json!({"calls":[self.row(incoming),unknown,third_party]})
            }
            part if part.contains(OTHER_OUT) || (part.contains(OUT) && self.wrong_recovery_read) => {
                let mut row = self.row(false);
                row["sid"] = json!(OTHER_OUT);
                row
            }
            _ => self.row(part.contains(IN)),
        }
    }
}

struct Fixture {
    owner: Ctx,
    sim: Arc<Mutex<Simulator>>,
    server: tokio::task::JoinHandle<()>,
    line: Value,
    url: String,
}
impl Drop for Fixture {
    fn drop(&mut self) {
        self.server.abort();
    }
}

fn setup() -> Value {
    json!({"account":ACCOUNT,"number":LINE,"auth_token":"fictional-local-only","incoming":true})
}

impl Fixture {
    async fn new() -> Self {
        Self::at_level(Default::default()).await
    }
    async fn at_level(level: chausar_kernel::Autonomy) -> Self {
        Self::with_recovery(level, false).await
    }
    fn modules(
        url: &str,
        level: chausar_kernel::Autonomy,
        recovery: bool,
    ) -> Vec<Box<dyn chausar_kernel::Module>> {
        let connect = Connect::default();
        connect.hub().set_base("twilio", url);
        if recovery {
            connect.hub().set_base("phone_callback_origin", "https://fixture.invalid");
        }
        vec![Box::new(connect), Box::new(chausar_outreach::Outreach), Box::new(privacy::Level(level))]
    }
    async fn with_recovery(level: chausar_kernel::Autonomy, recovery: bool) -> Self {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let sim = Arc::new(Mutex::new(Simulator::default()));
        let state = sim.clone();
        let server = tokio::spawn(async move {
            while let Ok((mut stream, _)) = listener.accept().await {
                let mut raw = vec![];
                let mut buf = [0; 4096];
                loop {
                    let n = stream.read(&mut buf).await.unwrap();
                    if n == 0 {
                        break;
                    }
                    raw.extend_from_slice(&buf[..n]);
                    let Some(at) = raw.windows(4).position(|s| s == b"\r\n\r\n") else { continue };
                    let headers = String::from_utf8_lossy(&raw[..at]);
                    let lower = headers.to_ascii_lowercase();
                    assert!(lower.contains("authorization: basic "));
                    let size = lower
                        .lines()
                        .find_map(|l| l.strip_prefix("content-length: "))
                        .unwrap_or("0")
                        .parse::<usize>()
                        .unwrap();
                    if raw.len() < at + 4 + size {
                        continue;
                    }
                    let mut first = headers.split_whitespace();
                    let method = first.next().unwrap();
                    let path = first.next().unwrap();
                    if path.starts_with("/v2/Voice/Numbers/") {
                        let change = state.lock().unwrap().withdraw_on_price.take();
                        if let Some((owner, input)) = change {
                            owner.call("consent.record", input).await.unwrap();
                        }
                    }
                    let (status, v, malformed) = {
                        let mut sim = state.lock().unwrap();
                        let lookup = method == "GET" && path.ends_with(&format!("/Calls/{OUT}.json"));
                        let status = if lookup { sim.recovery_status.unwrap_or("200 OK") } else { "200 OK" };
                        let v = sim.answer(method, path, std::str::from_utf8(&raw[at + 4..]).unwrap());
                        (status, v, lookup && sim.malformed_lookup)
                    };
                    if v.is_null() {
                        // The provider has already accepted the POST. Close before acknowledging it.
                        break;
                    }
                    let body = if malformed {
                        "{".into()
                    } else if status == "200 OK" {
                        v.to_string()
                    } else {
                        "{}".into()
                    };
                    let response = format!(
                        "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                        body.len()
                    );
                    stream.write_all(response.as_bytes()).await.unwrap();
                    break;
                }
            }
        });
        let k = testkit::kernel(Self::modules(&url, level, recovery)).await;
        let owner = testkit::owner(&k);
        let line = owner.call("phone.connect", setup()).await.unwrap();
        assert!(!line.to_string().contains("fictional-local-only"));
        Self { owner, sim, server, line, url }
    }
    async fn record(&self, yes: bool) {
        let input = json!({
            "address":PEER,"channel":"phone","purpose":"service","granted":yes,
            "evidence":{"given_by":"person","source":"fictional form",
                "text":if yes {"Call once about this repair"} else {"Stop"}}
        });
        self.owner.call("consent.record", input).await.unwrap();
    }
    fn message(&self) -> Value {
        json!({"line_id":self.line["id"],"peer":PEER,"language":"hindi","message":"टिकट <Dial> & समय"})
    }
    async fn quote(&self) -> Value {
        self.owner.call("phone.review", self.message()).await.unwrap()
    }
    async fn recent(&self) -> Value {
        self.owner.call("phone.recent", json!({"id":self.line["id"]})).await.unwrap()
    }
}

#[tokio::test]
async fn a_single_approved_call_is_monitored_and_ended() {
    let f = Fixture::new().await;
    let c = &f.owner;
    assert_eq!(c.call("phone.review", f.message()).await.unwrap_err().code, Code::Denied);
    assert_eq!(f.sim.lock().unwrap().requests, 1);
    f.record(true).await;
    let q = f.quote().await;
    assert_eq!(q["estimate"], json!({"minor":2,"currency":"USD"}));
    assert_eq!(q["from"], LINE);
    assert_eq!(q["to"], PEER);
    assert!(f.sim.lock().unwrap().posts.is_empty());
    let (a, b) = tokio::join!(c.call("phone.speak", q.clone()), c.call("phone.speak", q));
    assert_ne!(a.is_ok(), b.is_ok());
    let call = a.or(b).unwrap();
    assert_eq!(call["parties"]["sid"], OUT);
    f.sim.lock().unwrap().lagging = true;
    let direct = c.call("phone.recent", json!({"id":f.line["id"],"watch":call["parties"]})).await.unwrap();
    assert_eq!(direct["calls"][0]["status"], "in-progress");
    f.sim.lock().unwrap().lagging = false;
    assert!(c.call("phone.review", f.message()).await.is_err());
    let recent = f.recent().await;
    assert_eq!(recent["calls"].as_array().unwrap().len(), 2);
    assert!(!recent.to_string().contains("private provider text"));
    let mut wrong = call["parties"].clone();
    wrong["to"] = json!("+12025550103");
    assert!(c.call("phone.end", wrong).await.is_err());
    assert_eq!(c.call("phone.end", call["parties"].clone()).await.unwrap()["status"], "completed");
    assert!(c.call("phone.end", call["parties"].clone()).await.is_err());
    let recent = f.recent().await;
    assert_eq!(recent["calls"][0]["price"], "0.0130");
    assert_eq!(recent["calls"][0]["seconds"], 12);
    assert_eq!(recent["missing_reference"], false);
    // Simulate a delayed provider read after the acknowledged hangup.
    f.sim.lock().unwrap().ended = false;
    let stale = f.recent().await;
    assert!(
        stale["calls"]
            .as_array()
            .unwrap()
            .iter()
            .any(|row| row["parties"]["sid"] == OUT && row["status"] == "completed")
    );
    assert!(c.call("phone.end", call["parties"].clone()).await.is_err());
    let sim = f.sim.lock().unwrap();
    assert_eq!(sim.posts.len(), 2);
    let (route, post) = &sim.posts[0];
    assert_eq!(route, "Calls.json");
    assert_eq!((post["From"].as_str(), post["To"].as_str()), (LINE, PEER));
    assert_eq!(post["TimeLimit"], "60");
    assert_eq!(post["Record"], "false");
    assert!(post["Twiml"].contains("Polly.Aditi"));
    assert!(post["Twiml"].contains("&lt;Dial&gt; &amp;"));
    assert_eq!(sim.posts[1].1["Status"], "completed");
}

#[tokio::test]
async fn incoming_calls_cannot_become_callbacks_or_target_another_account() {
    let f = Fixture::new().await;
    let c = &f.owner;
    let recent = f.recent().await;
    let calls = recent["calls"].as_array().unwrap();
    assert_eq!(calls.len(), 1);
    let p = &calls[0]["parties"];
    assert_eq!(p["sid"], IN);
    f.record(true).await;
    let mut m = f.message();
    m["incoming_sid"] = json!(IN);
    m["language"] = json!("english");
    let q = c.call("phone.review", m.clone()).await.unwrap();
    assert_eq!(q["from"], PEER);
    assert_eq!(q["to"], LINE);
    f.sim.lock().unwrap().wrong_account = true;
    assert!(c.call("phone.speak", q).await.is_err());
    assert!(c.call("phone.end", p.clone()).await.is_err());
    f.sim.lock().unwrap().wrong_account = false;
    let q = c.call("phone.review", m).await.unwrap();
    c.call("phone.speak", q).await.unwrap();
    f.sim.lock().unwrap().ringing = true;
    c.call("phone.end", p.clone()).await.unwrap();
    let sim = f.sim.lock().unwrap();
    assert_eq!(sim.posts.len(), 2);
    assert_eq!(sim.posts[0].0, format!("Calls/{IN}.json"));
    assert!(sim.posts[0].1["Twiml"].contains("Polly.Joanna"));
    assert!(!sim.posts[0].1.contains_key("To"));
    assert_eq!(sim.posts[1].1["Status"], "canceled");
}

#[tokio::test]
async fn approval_binds_price_words_consent_and_expiry() {
    let f = Fixture::new().await;
    let c = &f.owner;
    f.record(true).await;
    let q = f.quote().await;
    let mut changed = q.clone();
    changed["request"]["message"] = json!("Different words");
    assert!(c.call("phone.speak", changed).await.is_err());
    f.sim.lock().unwrap().expensive = true;
    assert_eq!(c.call("phone.speak", q).await.unwrap_err().code, Code::Conflict);
    let q = f.quote().await;
    c.k.clock().advance(6 * MINUTE);
    assert!(c.call("phone.speak", q).await.is_err());
    let q = f.quote().await;
    f.record(false).await;
    assert_eq!(c.call("phone.speak", q).await.unwrap_err().code, Code::Denied);
    c.k.clock().advance(MINUTE);
    f.record(true).await;
    let q = f.quote().await;
    c.call("suppression.add", json!({"value":"+1 (202) 555-0102","reason":"Stop"})).await.unwrap();
    assert_eq!(c.call("phone.speak", q).await.unwrap_err().code, Code::Denied);
    assert!(f.sim.lock().unwrap().posts.is_empty());
}

#[tokio::test]
async fn ambiguous_success_blocks_new_reviews_even_after_fresh_consent() {
    let f = Fixture::new().await;
    f.record(true).await;
    f.sim.lock().unwrap().uncertain = true;
    let q = f.quote().await;
    let c = &f.owner;
    assert_eq!(c.call("phone.speak", q.clone()).await.unwrap_err().code, Code::Uncertain);
    assert!(c.call("phone.speak", q).await.is_err());
    f.record(true).await;
    assert_eq!(c.call("phone.review", f.message()).await.unwrap_err().code, Code::Uncertain);
    assert_eq!(f.recent().await["unresolved"], true);
    assert_eq!(f.sim.lock().unwrap().posts.len(), 1);
}

#[tokio::test]
async fn the_rolling_limit_includes_old_receipts_confirmed_today() {
    let f = Fixture::new().await;
    let c = &f.owner;
    f.record(true).await;
    f.sim.lock().unwrap().uncertain = true;
    let err = c.call("phone.speak", f.quote().await).await.unwrap_err();
    assert_eq!(err.code, Code::Uncertain);
    c.k.clock().advance(DAY);
    c.call("receipts.settle", json!({"id":err.data.unwrap()["receipt_id"],"happened":true})).await.unwrap();
    f.sim.lock().unwrap().uncertain = false;
    let history = f.recent().await;
    assert_eq!(history["unresolved"], false);
    assert_eq!(history["missing_reference"], true);
    assert!(history["calls"].as_array().unwrap().iter().all(|row| row["incoming"] == true));
    for _ in 0..9 {
        c.k.clock().advance(MINUTE);
        f.record(true).await;
        c.call("phone.speak", f.quote().await).await.unwrap();
    }
    c.k.clock().advance(MINUTE);
    f.record(true).await;
    assert_eq!(c.call("phone.review", f.message()).await.unwrap_err().code, Code::RateLimited);
    assert_eq!(f.sim.lock().unwrap().posts.len(), 10);
    c.k.clock().advance(DAY);
    f.quote().await;
}

#[tokio::test]
async fn a_review_is_private_to_this_owner_workspace_and_line() {
    let f = Fixture::new().await;
    let c = &f.owner;
    f.record(true).await;
    let q = f.quote().await;
    let k = &c.k;
    let ws = c.workspace().unwrap();
    for level in ["suggest", "prepare", "within_limits", "autonomous"] {
        let actor: Actor = serde_json::from_value(
            json!({"kind":"workflow","workflow_id":"flow","run_id":"run","reach":{"autonomy":level}}),
        )
        .unwrap();
        let run = k.ctx(actor, Some(ws));
        for (op, input) in
            [("phone.speak", q.clone()), ("phone.review", f.message()), ("phone.connect", setup())]
        {
            assert_eq!(run.call(op, input).await.unwrap_err().code, Code::Denied);
        }
    }
    assert_eq!(
        testkit::agent(k, "fiction").call("phone.speak", q.clone()).await.unwrap_err().code,
        Code::Denied
    );
    let member = k.ctx(Actor::Person { device_id: "member".into(), role: Role::Member }, Some(ws));
    assert_eq!(member.call("phone.speak", q.clone()).await.unwrap_err().code, Code::Denied);
    let other =
        c.call("workspaces.create", json!({"name":"Fictional second shop","kind":"business"})).await.unwrap();
    let other = k.ctx(Actor::Owner, other["id"].as_str());
    assert!(other.call("phone.connect", setup()).await.is_err());
    assert!(other.call("phone.speak", q.clone()).await.is_err());
    assert!(other.call("phone.line", json!({})).await.unwrap().is_null());
    let id = &f.line["id"];
    let key = format!("phone:{}:token", id.as_str().unwrap());
    assert!(k.vault().get(&key).unwrap().is_some());
    c.call("phone.disconnect", json!({"id":id})).await.unwrap();
    assert!(k.vault().get(&key).unwrap().is_none());
    c.call("phone.connect", setup()).await.unwrap();
    assert!(c.call("phone.speak", q).await.is_err());
    assert!(f.sim.lock().unwrap().posts.is_empty());
}

#[tokio::test]
async fn local_stops_and_missing_rates_fail_closed() {
    let f = Fixture::new().await;
    let c = &f.owner;
    f.record(true).await;
    let mut bulk = f.message();
    bulk["peer"] = json!([PEER, "+12025550103"]);
    assert_eq!(c.call("phone.review", bulk).await.unwrap_err().code, Code::InvalidInput);
    let mut number = f.message();
    number["peer"] = json!("+12025550102,1234");
    assert_eq!(c.call("phone.review", number).await.unwrap_err().code, Code::InvalidInput);
    f.sim.lock().unwrap().missing_rate = true;
    assert_eq!(c.call("phone.review", f.message()).await.unwrap_err().code, Code::Unavailable);
    f.sim.lock().unwrap().missing_rate = false;
    let quote = f.quote().await;
    c.call("inbox.settings_save", json!({"quiet_from":9,"quiet_to":11})).await.unwrap();
    assert_eq!(c.call("phone.speak", quote).await.unwrap_err().code, Code::NotAllowedNow);
    c.call("inbox.settings_save", json!({})).await.unwrap();
    let quote = f.quote().await;
    let ws = c.workspace().unwrap();
    c.write(|tx| {
        tx.execute(
            "INSERT INTO inbox_people(id,workspace_id,name,opted_out_at,created_at,updated_at)
            VALUES('p_test',?,'Fictional',1,1,1)",
            [ws],
        )?;
        tx.execute(
            "INSERT INTO inbox_identities(id,workspace_id,person_id,channel,address,created_at)
            VALUES('i_test',?,'p_test','whatsapp','+1 (202) 555-0102',1)",
            [ws],
        )?;
        Ok(())
    })
    .unwrap();
    assert_eq!(c.call("phone.speak", quote).await.unwrap_err().code, Code::Denied);
    assert!(f.sim.lock().unwrap().posts.is_empty());
}

#[tokio::test]
async fn incoming_is_opt_in_and_forgotten_numbers_stay_hidden() {
    let f = Fixture::new().await;
    let c = &f.owner;
    let ws = c.workspace().unwrap();
    let watched = f.recent().await["calls"][0]["parties"].clone();
    let mut unknown = watched.clone();
    unknown["sid"] = json!("CA33333333333333333333333333333333");
    let fresh = c.call("phone.recent", json!({"id":f.line["id"],"watch":unknown})).await.unwrap();
    assert_eq!(fresh["calls"].as_array().unwrap().len(), 1);
    assert_eq!(fresh["calls"][0]["parties"], watched);
    c.write(|tx| chausar_kernel::forget::mark(tx, ws, &[chausar_kernel::address::key(PEER)?])).unwrap();
    let hidden = c.call("phone.recent", json!({"id":f.line["id"],"watch":watched})).await.unwrap();
    assert!(hidden["calls"].as_array().unwrap().is_empty());
    assert!(!hidden.to_string().contains(PEER));
    c.call("phone.disconnect", json!({"id":f.line["id"]})).await.unwrap();
    let mut config = setup();
    config["incoming"] = json!(false);
    let line = c.call("phone.connect", config).await.unwrap();
    c.write(|tx| chausar_kernel::forget::lift(tx, ws, &[chausar_kernel::address::key(PEER)?])).unwrap();
    let recent = c.call("phone.recent", json!({"id":line["id"]})).await.unwrap();
    assert!(recent["calls"].as_array().unwrap().is_empty());
    let p = json!({"from":PEER,"to":LINE,"sid":IN,"line_id":line["id"]});
    assert!(c.call("phone.end", p).await.is_err());
    assert!(f.sim.lock().unwrap().posts.is_empty());
}
