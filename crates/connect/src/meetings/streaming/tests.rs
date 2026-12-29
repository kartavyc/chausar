//! Synthetic connection, receipt and signed request. The fixtures make no provider requests.
use super::*;
use crate::{Identity, connection, manifest::SignInKind};
use axum::body::Body;
use axum::extract::{Path, Request, State};
use axum::http::StatusCode;
use base64::{Engine, engine::general_purpose::STANDARD};
use chausar_kernel::{Actor, Migration, Module, testkit};
use hmac::Mac;

mod invalidation;
#[cfg(debug_assertions)]
mod mentions;

const ORIGIN: &str = "https://meetings.example.test";
const INVITE: &str = "https://us01web.zoom.us/j/123456789?pwd=fictional";
const WORDS: &str = "Fictional planets arrive on Tuesday.";
const KEY: &[u8] = b"synthetic-stream-signature-fixture";

fn config(origin: &str) -> Option<Streaming> {
    Streaming::new(origin, Secret::new(format!("whsec_{}", STANDARD.encode(KEY))))
}

struct FixtureModule(bool);
impl Module for FixtureModule {
    fn name(&self) -> &'static str {
        "connect"
    }

    fn migrations(&self) -> Vec<Migration> {
        crate::MIGRATIONS.to_vec()
    }

    fn register(&self, setup: &mut Setup) {
        setup.machine::<connection::ConnectionMachine>();
        crate::meetings::register(setup);
        if self.0 {
            setup.provide(Arc::new(config(ORIGIN).unwrap()));
        }
    }
}

struct Fixture {
    k: Kernel,
    owner: Ctx,
    account: String,
    bot: Uuid,
    visit: Uuid,
    receipt: String,
}

impl Fixture {
    async fn new(configured: bool) -> Self {
        let k = testkit::kernel(vec![Box::new(FixtureModule(configured))]).await;
        Self::on(k, None)
    }

    fn on(k: Kernel, local: Option<String>) -> Self {
        let (region, config, key) = match local {
            Some(base) => {
                ("local-test", json!({"region":"local-test","base_url":base}), "synthetic-loopback")
            }
            // An invalid HTTP header makes even an unexpected provider request fail locally.
            None => ("us-west-2", json!({"region":"us-west-2"}), "synthetic\nfixture"),
        };
        let owner = testkit::owner(&k);
        let account = k
            .db()
            .write(|tx| {
                let ws = owner.workspace()?;
                let row = connection::create(tx, ws, "recall", "Fixture", SignInKind::ApiKey, &config)?;
                tx.advance::<connection::ConnectionMachine>(
                    &row.id,
                    connection::ConnectionEvent::Start,
                    None,
                )?;
                let row = connection::get(tx, ws, &row.id)?;
                let who = Identity { id: region.into(), ..Default::default() };
                let row = connection::ready(tx, &row, &who, None)?;
                tx.execute("DELETE FROM jobs WHERE kind='connect.poll'", [])?;
                k.vault().put(tx, &connection::secret_name(&row.id, "token"), &Secret::new(key))?;
                Ok(row.id)
            })
            .unwrap();
        Self {
            k,
            owner,
            account,
            bot: Uuid::new_v4(),
            visit: Uuid::new_v4(),
            receipt: chausar_kernel::new_id("rct"),
        }
    }

    fn confirm(&self) {
        let ws = self.owner.workspace().unwrap();
        let stream = self.k.ext::<Streaming>().unwrap();
        self.k.db().write(|tx| {
            let binding = recall::binding_in(&self.k, tx, ws, &self.account)?;
            let mut request = json!({"visit":self.visit, "binding":binding, "connection_id":self.account,
                "region":"us-west-2", "everyone_agreed":true, "confirm_cost":true});
            stream.configure(&mut request, &mut json!({"recording_config":{"transcript":{}}}),
                workspace_revision(tx, ws)?.unwrap());
            reserve(&mut request, tx.now);
            tx.execute("INSERT INTO receipts (id,workspace_id,tool,key,summary,request,state,response,attempts,created_at,updated_at)
                        VALUES (?,?, 'meetings.join', ?, 'Synthetic', ?, 'confirmed', ?, 1, ?, ?)",
                params![self.receipt, ws, self.receipt, request.to_string(), json!({"bot":self.bot}).to_string(), tx.now, tx.now])?;
            Ok(())
        }).unwrap();
    }

    fn event(&self, bot: Uuid, words: &str) -> String {
        let spoken = chrono::DateTime::from_timestamp_millis(self.k.now()).unwrap().to_rfc3339();
        json!({"event":"transcript.data","data":{
            "bot":{"id":bot},"recording":{"id":"recording-fixture"},"transcript":{"id":"transcript-fixture"},
            "realtime_endpoint":{"id":"endpoint-fixture"},"data":{"participant":{"id":12,"name":"Ira","email":"ignored@example.test"},
            "language_code":"en","words":[{"text":words,"start_timestamp":{"relative":2.75,"absolute":spoken},
            "end_timestamp":null}]}
        }}).to_string()
    }

    async fn deliver(&self, message: &str, body: &str) -> StatusCode {
        let signed = self.signed(message, body, "webhook", 0);
        webhook::receive(State(self.k.clone()), Path((self.receipt.clone(), self.visit)), signed).await
    }

    fn signed(&self, message: &str, body: &str, family: &str, skew: i64) -> Request {
        let time = self.k.now() / 1000 + skew;
        let mut mac = Hmac::<Sha256>::new_from_slice(KEY).unwrap();
        mac.update(format!("{message}.{time}.").as_bytes());
        mac.update(body.as_bytes());
        let signature = STANDARD.encode(mac.finalize().into_bytes());
        axum::http::Request::builder()
            .header(format!("{family}-id"), message)
            .header(format!("{family}-timestamp"), time)
            .header(format!("{family}-signature"), format!("v2,ignored v1,{signature}"))
            .body(Body::from(body.to_owned()))
            .unwrap()
    }

    fn review(&self) -> String {
        self.owner
            .read(|db| {
                let r = external::get(db, &self.receipt)?;
                Ok(participant::review_token(&r, r.request["binding"].as_str().unwrap(), self.bot))
            })
            .unwrap()
    }

    fn snapshot(&self) -> Value {
        serde_json::to_value(
            snapshot(&self.owner, &self.receipt, &self.review(), MeetingPhase::Recording).unwrap(),
        )
        .unwrap()
    }
}

#[test]
fn configured_streaming_create_is_audio_transcription_with_media_storage_disabled() {
    for invalid in [
        "http://meetings.example.test",
        "https://127.0.0.1",
        "https://name@meetings.example.test",
        "https://meetings.example.test/path",
        "https://meetings.example.test/?key=value",
    ] {
        assert!(config(invalid).is_none(), "{invalid}");
    }
    assert!(Streaming::new(ORIGIN, Secret::new("not-a-signing-secret")).is_none());
    let mut body = recall::create(&url::Url::parse(INVITE).unwrap());
    assert_eq!(body["recording_config"]["retention"]["hours"], 24);
    assert_eq!(body["recording_config"]["transcript"]["provider"], json!({"meeting_captions": {}}));
    let mut request = json!({});
    config(ORIGIN).unwrap().configure(&mut request, &mut body, 0);
    bind_callback(&request, &mut body, "rct_fixture", "visit-fixture");
    let recording = &body["recording_config"];
    for media in
        ["retention", "video_mixed_mp4", "video_separate_mp4", "audio_mixed_raw", "audio_separate_raw"]
    {
        assert_eq!(recording.get(media), Some(&Value::Null), "{media}");
    }
    assert_eq!(
        recording["transcript"]["provider"],
        json!({"recallai_streaming":{"mode":"prioritize_low_latency", "language_code":"en"}})
    );
    assert_eq!(
        recording["realtime_endpoints"],
        json!([{
            "type":"webhook", "url":format!("{ORIGIN}{PATH}/rct_fixture/visit-fixture"), "events":["transcript.data"]
        }])
    );
}

#[tokio::test]
async fn streaming_requires_admin_configuration_separate_consent_and_exact_review() {
    let unconfigured = Fixture::new(false).await;
    assert!(!webhook::routes(&unconfigured.k).has_routes());
    let input = json!({"connection_id": unconfigured.account, "link": INVITE});
    let original = unconfigured.owner.call("meetings.review", input.clone()).await.unwrap();
    assert_eq!(original["live_captions_available"], false);
    let mut opt_in = input;
    opt_in["live_captions"] = json!(true);
    assert_eq!(unconfigured.owner.call("meetings.review", opt_in).await.unwrap_err().code, Code::Unavailable);

    let f = Fixture::new(true).await;
    assert!(webhook::routes(&f.k).has_routes());
    let ordinary = json!({"connection_id": f.account, "link": INVITE});
    let original = f.owner.call("meetings.review", ordinary.clone()).await.unwrap();
    let mut opt_in = ordinary;
    opt_in["live_captions"] = json!(true);
    let live = f.owner.call("meetings.review", opt_in.clone()).await.unwrap();
    assert_eq!(live["live_captions_available"], true);
    assert_ne!(live["review"], original["review"]);
    let mut join =
        json!({"meeting":opt_in,"review":live["review"],"everyone_agreed":true,"confirm_cost":true});
    for field in ["everyone_agreed_live_captions", "confirm_live_captions_cost"] {
        let mut incomplete = join.clone();
        incomplete[if field == "everyone_agreed_live_captions" {
            "confirm_live_captions_cost"
        } else {
            "everyone_agreed_live_captions"
        }] = json!(true);
        assert_eq!(
            f.owner.call("meetings.join", incomplete).await.unwrap_err().code,
            Code::Denied,
            "{field}"
        );
    }
    join["everyone_agreed_live_captions"] = json!(true);
    join["confirm_live_captions_cost"] = json!(true);
    join["review"] = original["review"].clone();
    assert_eq!(f.owner.call("meetings.join", join).await.unwrap_err().code, Code::Conflict);
    let count =
        f.k.db()
            .read(|db| Ok(db.query_row("SELECT count(*) FROM receipts", [], |row| row.get::<_, u32>(0))?))
            .unwrap();
    assert_eq!(count, 0);
}

#[tokio::test]
async fn signed_captions_are_scoped_deduplicated_and_revoked() {
    let f = Fixture::new(true).await;
    let event = f.event(f.bot, WORDS);
    assert_eq!(f.deliver("msg_before_confirmation", &event).await, StatusCode::NO_CONTENT);
    f.confirm();
    assert_eq!(f.snapshot()["live"], "pending");

    let wrong_visit = f.signed("msg_wrong_visit", &event, "webhook", 0);
    assert_eq!(
        webhook::receive(State(f.k.clone()), Path((f.receipt.clone(), Uuid::new_v4())), wrong_visit).await,
        StatusCode::NO_CONTENT
    );
    assert_eq!(f.deliver("msg_wrong_bot", &f.event(Uuid::new_v4(), WORDS)).await, StatusCode::NO_CONTENT);
    assert_eq!(f.snapshot()["lines"], json!([]));

    let svix = f.signed("msg_svix", &event, "svix", 0);
    assert_eq!(
        webhook::receive(State(f.k.clone()), Path((f.receipt.clone(), f.visit)), svix).await,
        StatusCode::NO_CONTENT
    );
    assert_eq!(f.deliver("msg_svix", &event).await, StatusCode::NO_CONTENT);
    assert_eq!(f.deliver("msg_duplicate_caption", &event).await, StatusCode::NO_CONTENT);
    let mut current = f.snapshot();
    let validity = current["lines"][0].as_object_mut().unwrap().remove("valid_for_ms").unwrap();
    assert!((1..=60_000).contains(&validity.as_u64().unwrap()));
    assert_eq!(
        current,
        json!({"live":"ready","incomplete":false,"lines":[{
            "recording":1,"participant_id":12,"name":"Ira","seconds":2,"text":WORDS,"ask":null
        }]})
    );
    let other = f.k.ctx(Actor::Owner, Some("another-workspace"));
    assert!(snapshot(&other, &f.receipt, &f.review(), MeetingPhase::Recording).is_err());
    assert_eq!(
        snapshot(&f.owner, &f.receipt, "wrong-review", MeetingPhase::Recording).unwrap().lines.len(),
        0
    );
    assert_eq!(
        f.owner.call("meetings.revoke_live_captions", json!({"id":f.receipt})).await.unwrap(),
        json!({"ok":true})
    );
    assert_eq!(f.deliver("msg_after_stop", &event).await, StatusCode::NO_CONTENT);
    assert_eq!(f.snapshot(), json!({"live":"unavailable","lines":[],"incomplete":false}));
    f.k.db()
        .read(|db| {
            let receipt = external::get(db, &f.receipt)?;
            assert!(!receipt.request.to_string().contains(WORDS));
            assert!(!receipt.response.unwrap().to_string().contains(WORDS));
            assert!(db.query_row(
                "SELECT NOT EXISTS(SELECT 1 FROM events WHERE instr(data,?)>0)",
                [WORDS],
                |r| r.get::<_, bool>(0)
            )?);
            Ok(())
        })
        .unwrap();
}

#[tokio::test]
async fn invalid_signatures_headers_timestamps_and_bodies_never_enter_the_buffer() {
    let f = Fixture::new(true).await;
    f.confirm();
    let event = f.event(f.bot, WORDS);
    let receive = |request| webhook::receive(State(f.k.clone()), Path((f.receipt.clone(), f.visit)), request);
    let unsigned = Request::new(Body::from("invalid JSON"));
    assert_eq!(receive(unsigned).await, StatusCode::UNAUTHORIZED);
    let (parts, _) = f.signed("msg_modified", &event, "webhook", 0).into_parts();
    assert_eq!(
        receive(Request::from_parts(parts, Body::from("invalid JSON"))).await,
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(receive(f.signed("msg_old", &event, "svix", -301)).await, StatusCode::UNAUTHORIZED);
    assert_eq!(receive(f.signed("msg_future", &event, "webhook", 301)).await, StatusCode::UNAUTHORIZED);
    let mut mixed = f.signed("msg_mixed", &event, "webhook", 0);
    mixed.headers_mut().insert("svix-id", "msg_mixed".parse().unwrap());
    assert_eq!(receive(mixed).await, StatusCode::UNAUTHORIZED);
    let mut duplicate = f.signed("msg_duplicate", &event, "svix", 0);
    duplicate.headers_mut().append("svix-id", "msg_second".parse().unwrap());
    assert_eq!(receive(duplicate).await, StatusCode::UNAUTHORIZED);
    assert_eq!(f.deliver("msg_signed_invalid", "invalid JSON").await, StatusCode::BAD_REQUEST);
    assert_eq!(
        f.deliver("msg_large", &"a".repeat(webhook::MAX_BODY + 1)).await,
        StatusCode::PAYLOAD_TOO_LARGE
    );
    assert_eq!(f.snapshot()["live"], "pending");
}

#[tokio::test]
async fn ingest_and_reads_recheck_grant_expiry_connection_and_departure() {
    for invalidation in ["expiry", "credential", "leave", "terminal"] {
        let f = Fixture::new(true).await;
        f.confirm();
        let event = f.event(f.bot, WORDS);
        assert_eq!(f.deliver("msg_original", &event).await, StatusCode::NO_CONTENT);
        assert_eq!(f.snapshot()["live"], "ready");
        f.k.db().write(|tx| {
            match invalidation {
                "expiry" => f.k.clock().advance(GRANT_MS),
                "credential" => f.k.vault().put(tx, &connection::secret_name(&f.account, "token"), &Secret::new("rotated fixture"))?,
                "leave" => {
                    tx.execute("INSERT INTO receipts(id,workspace_id,tool,key,summary,request,state,attempts,created_at,updated_at)
                                VALUES(?,?,'meetings.leave',?,'Synthetic','{}','sending',1,?,?)",
                        params![chausar_kernel::new_id("rct"), f.owner.workspace()?, format!("meeting:leave:{}", f.receipt), tx.now, tx.now])?;
                }
                "terminal" => {
                    tx.execute("UPDATE receipts SET response=json_set(response,'$.terminal','finished') WHERE id=?", [&f.receipt])?;
                }
                _ => unreachable!(),
            }
            Ok(())
        }).unwrap();
        assert_eq!(f.deliver("msg_after_change", &event).await, StatusCode::NO_CONTENT);
        assert_eq!(f.snapshot()["live"], "unavailable", "{invalidation}");
    }
}

#[test]
fn captions_expire_before_replay_ids() {
    let mut buffer = Buffer::default();
    let scope = Scope {
        workspace: "workspace".into(),
        workspace_revision: 0,
        receipt: "receipt".into(),
        visit: Uuid::new_v4(),
        bot: Uuid::new_v4(),
    };
    let caption = || buffer::Caption {
        chat: false,
        recording: "recording".into(),
        transcript: "transcript".into(),
        speaker: 5,
        name: None,
        milliseconds: 4000,
        text: "Fictional words".into(),
    };
    let now = testkit::START;
    let tick = Instant::now();
    assert!(buffer.insert(scope.clone(), [1; 32], caption(), now, now, tick));
    assert_eq!(buffer.snapshot(&scope, now, tick).lines[0].valid_for_ms, Some(60_000));
    let almost = tick + Duration::from_millis(59_875);
    assert_eq!(buffer.snapshot(&scope, now - 1, almost).lines[0].valid_for_ms, Some(125));
    assert_eq!(buffer.snapshot(&scope, now + 59_995, almost).lines[0].valid_for_ms, Some(5));
    let after = tick + Duration::from_secs(60);
    assert!(buffer.snapshot(&scope, now - 1, after).lines.is_empty());
    let later = now + 60_000;
    assert!(buffer.insert(scope.clone(), [1; 32], caption(), later, later, after));
    assert!(buffer.snapshot(&scope, later, after).lines.is_empty());
}
