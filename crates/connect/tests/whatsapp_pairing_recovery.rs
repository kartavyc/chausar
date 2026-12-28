//! The first WAHA request creates a synthetic session and drops its HTTP reply.
use axum::{
    Json, Router,
    extract::{Path, State},
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Response},
    routing::{get, post},
};
use chausar_connect::{Connect, connection};
use chausar_kernel::{Actor, Clock, Code, Ctx, Kernel, MINUTE, external, testkit};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    sync::{Arc, Mutex},
};
use tokio::{
    io::{AsyncBufReadExt, AsyncReadExt, BufReader},
    net::{TcpListener, TcpStream},
};

const PAIR: &str = "connections.whatsapp_pair";
const KEY: &str = "fake-waha-pairing-fixture";

#[derive(Default)]
struct Waha {
    sessions: BTreeMap<String, Value>,
    creates: Vec<String>,
    deletes: Vec<String>,
    fail_delete: bool,
    leave_after_delete: bool,
}

impl Waha {
    fn create(&mut self, input: Value) -> String {
        let name = input["name"].as_str().unwrap().to_owned();
        assert!(input["config"]["metadata"]["chausar_pairing_attempt"].is_string());
        self.creates.push(name.clone());
        self.sessions.insert(
            name.clone(),
            json!({"name":name,"config":input["config"],"status":"WORKING",
                   "engine":{"engine":"GOWS"},"me":{"id":"12025550101@c.us"}}),
        );
        name
    }
}

type Fixture = Arc<Mutex<Waha>>;

// Read the create completely, mutate the fixture, and close without sending headers.
async fn lose_create_reply(socket: TcpStream, fixture: &Fixture) {
    let mut socket = BufReader::new(socket);
    let mut line = String::new();
    socket.read_line(&mut line).await.unwrap();
    assert_eq!(line.trim_end(), "POST /api/sessions HTTP/1.1");
    let mut length = None;
    let mut authenticated = false;
    loop {
        line.clear();
        assert!(socket.read_line(&mut line).await.unwrap() > 0);
        if line == "\r\n" {
            break;
        }
        let (header, value) = line.split_once(':').unwrap();
        if header.eq_ignore_ascii_case("content-length") {
            length = Some(value.trim().parse().unwrap());
        }
        if header.eq_ignore_ascii_case("x-api-key") {
            authenticated = value.trim() == KEY;
        }
    }
    assert!(authenticated);
    let mut body = vec![0; length.unwrap()];
    socket.read_exact(&mut body).await.unwrap();
    fixture.lock().unwrap().create(serde_json::from_slice(&body).unwrap());
}

async fn create(State(waha): State<Fixture>, headers: HeaderMap, Json(input): Json<Value>) -> StatusCode {
    assert_eq!(headers["x-api-key"], KEY);
    waha.lock().unwrap().create(input);
    StatusCode::CREATED
}

async fn status(State(waha): State<Fixture>, Path(name): Path<String>, headers: HeaderMap) -> Response {
    assert_eq!(headers["x-api-key"], KEY);
    match waha.lock().unwrap().sessions.get(&name) {
        Some(value) => Json(value.clone()).into_response(),
        None => StatusCode::NOT_FOUND.into_response(),
    }
}

async fn delete(State(waha): State<Fixture>, Path(name): Path<String>, headers: HeaderMap) -> StatusCode {
    assert_eq!(headers["x-api-key"], KEY);
    let mut waha = waha.lock().unwrap();
    waha.deletes.push(name.clone());
    if waha.fail_delete {
        return StatusCode::BAD_GATEWAY;
    }
    if !waha.leave_after_delete {
        assert!(waha.sessions.remove(&name).is_some());
    }
    StatusCode::NO_CONTENT
}

async fn waha_fixture() -> (Fixture, String) {
    let server = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = server.local_addr().unwrap().port().to_string();
    let fixture = Arc::new(Mutex::new(Waha::default()));
    let waha = fixture.clone();
    tokio::spawn(async move {
        let (socket, _) = server.accept().await.unwrap();
        lose_create_reply(socket, &waha).await;
        let routes = Router::new()
            .route("/api/sessions", post(create))
            .route("/api/sessions/{name}", get(status).delete(delete))
            .with_state(waha);
        axum::serve(server, routes).await.unwrap();
    });
    (fixture, port)
}

async fn form(c: &Ctx) -> String {
    let step = c.call("connections.start", json!({"connector":"whatsapp_device"})).await.unwrap();
    assert_eq!(step["step"], "form");
    step["connection_id"].as_str().unwrap().into()
}

async fn finish(c: &Ctx, id: &str, port: &str) -> chausar_kernel::Result<Value> {
    c.call("connections.finish", json!({"connection_id":id,"values":{"api_key":KEY,"port":port}})).await
}

fn receipts(c: &Ctx) -> Vec<external::Receipt> {
    c.read(|db| external::list(db, c.workspace()?, None, 20)).unwrap()
}

#[tokio::test]
async fn interrupted_create_survives_restart_and_cleanup_retries_only_the_exact_session() {
    let (waha, port) = waha_fixture().await;
    let home = testkit::temp_home();
    let clock = Clock::manual(testkit::START);
    let open = || testkit::open(home.clone(), clock.clone(), vec![Box::new(Connect::default())]);
    let k = open();
    k.start().await.unwrap();
    let c = testkit::owner(&k);
    let id = form(&c).await;
    assert_eq!(finish(&c, &id, &port).await.unwrap()["step"], "qr");
    let pending = receipts(&c);
    assert_eq!(pending.len(), 1);
    assert_eq!(pending[0].state, external::ReceiptState::Uncertain);
    assert!(c.read(|db| connection::cursor(db, &id)).unwrap().is_none());
    let input = json!({"id":id});
    let review = c.call(PAIR, input.clone()).await.unwrap();
    assert_eq!(review["state"], "recovery");
    assert!(review.get("png").is_none());
    k.shutdown().await;
    drop(c);
    drop(k);

    clock.advance(3 * MINUTE);
    let k = open();
    k.start().await.unwrap();
    let c = testkit::owner(&k);
    assert_eq!(c.call("connections.repair", input.clone()).await.unwrap()["step"], "qr");
    assert_eq!(c.call(PAIR, input.clone()).await.unwrap(), review);
    assert_eq!(c.call("connections.remove", input.clone()).await.unwrap_err().code, Code::Conflict);
    let next = form(&c).await;
    assert_eq!(finish(&c, &next, &port).await.unwrap_err().code, Code::Conflict);

    let cleanup = json!({"id":id,"cleanup_attempt":review["attempt"]});
    let stale = json!({"id":id,"cleanup_attempt":"different-attempt"});
    assert_eq!(c.call(PAIR, stale).await.unwrap_err().code, Code::Conflict);
    let other_workspace = k.ctx(Actor::Owner, Some("different"));
    assert_eq!(other_workspace.call(PAIR, cleanup.clone()).await.unwrap_err().code, Code::NotFound);
    assert!(testkit::agent(&k, "helper").call(PAIR, cleanup.clone()).await.is_err());
    let name = review["session"].as_str().unwrap();
    let original = {
        let mut waha = waha.lock().unwrap();
        let original = waha.sessions[name].clone();
        waha.sessions.get_mut(name).unwrap()["config"]["metadata"] =
            json!({"chausar_pairing_attempt":"different-attempt"});
        waha.sessions.insert("another-session".into(), json!({"name":"another-session","status":"WORKING"}));
        original
    };
    assert_eq!(c.call(PAIR, cleanup.clone()).await.unwrap_err().code, Code::Conflict);
    {
        let mut waha = waha.lock().unwrap();
        assert!(waha.deletes.is_empty());
        assert_eq!(waha.creates, [name]);
        waha.sessions.insert(name.into(), original);
        waha.fail_delete = true;
    }

    assert!(c.call(PAIR, cleanup.clone()).await.is_err());
    assert_eq!(c.call(PAIR, input.clone()).await.unwrap(), review);
    assert!(k.vault().get(&connection::secret_name(&id, "api_key")).unwrap().is_some());
    let row = c.call("connections.get", input.clone()).await.unwrap();
    assert_eq!(row["state"], "signing_in");
    assert!(row["account"].is_null());
    assert_eq!(finish(&c, &next, &port).await.unwrap_err().code, Code::Conflict);
    waha.lock().unwrap().fail_delete = false;
    assert_eq!(c.call(PAIR, cleanup.clone()).await.unwrap()["state"], "cleaned");
    assert!(c.call(PAIR, cleanup).await.is_err());
    assert!(k.vault().get(&connection::secret_name(&id, "api_key")).unwrap().is_none());
    {
        let waha = waha.lock().unwrap();
        assert_eq!(waha.creates, [name]);
        assert_eq!(waha.deletes, [name, name]);
        assert!(!waha.sessions.contains_key(name));
        assert!(waha.sessions.contains_key("another-session"));
    }
    let settled = receipts(&c);
    assert_eq!(settled.len(), 2);
    assert!(settled.iter().all(|r| r.state == external::ReceiptState::Confirmed));
    assert_eq!(settled.iter().find(|r| r.tool == "connections.finish").unwrap().attempts, 1);
    assert_eq!(settled.iter().find(|r| r.tool == PAIR).unwrap().attempts, 2);
    assert_eq!(finish(&c, &next, &port).await.unwrap()["step"], "qr");
    assert_ne!(waha.lock().unwrap().creates[1], name);
    k.shutdown().await;
}

#[tokio::test]
async fn a_delete_acknowledgement_does_not_clear_an_interrupted_attempt_until_waha_shows_it_gone() {
    let (waha, port) = waha_fixture().await;
    let k = testkit::kernel(vec![Box::new(Connect::default())]).await;
    let c = testkit::owner(&k);
    let id = form(&c).await;
    finish(&c, &id, &port).await.unwrap();
    let review = c.call(PAIR, json!({"id":id})).await.unwrap();
    let name = review["session"].as_str().unwrap();
    let cleanup = json!({"id":id,"cleanup_attempt":review["attempt"]});
    waha.lock().unwrap().leave_after_delete = true;

    assert_eq!(c.call(PAIR, cleanup.clone()).await.unwrap_err().code, Code::Unavailable);
    assert_eq!(c.call(PAIR, cleanup.clone()).await.unwrap_err().code, Code::Unavailable);
    let next = form(&c).await;
    assert_eq!(finish(&c, &next, &port).await.unwrap_err().code, Code::Conflict);
    {
        let mut waha = waha.lock().unwrap();
        assert_eq!(waha.creates, [name]);
        assert_eq!(waha.deletes, [name]);
        assert!(waha.sessions.remove(name).is_some());
    }
    assert_eq!(c.call(PAIR, cleanup).await.unwrap()["state"], "cleaned");
    k.shutdown().await;
}
