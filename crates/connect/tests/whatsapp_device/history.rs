use super::*;
use chausar_kernel::{Kernel, Secret};
use std::time::Duration;

#[derive(Default)]
pub(super) struct Pages {
    pub(super) enabled: AtomicBool,
    offsets: Mutex<Vec<usize>>,
    fail_second: AtomicBool,
    pause_second: AtomicBool,
    shift_second: AtomicBool,
}

pub(super) async fn page(m: &Mock, q: &HashMap<String, String>) -> Response {
    assert_eq!(q["sortBy"], "timestamp");
    assert_eq!(q["sortOrder"], "desc");
    assert_eq!(q["filter.timestamp.lte"], (testkit::START / SECOND + 10).to_string());
    let offset = q["offset"].parse::<usize>().unwrap();
    m.history.offsets.lock().unwrap().push(offset);
    let rows = {
        let shift = offset == 99 && m.history.shift_second.load(Ordering::SeqCst);
        let rows = m.messages.lock().unwrap();
        json!(rows.iter().skip(offset + usize::from(shift)).take(100).collect::<Vec<_>>())
    };
    if offset == 99 {
        if m.history.pause_second.swap(false, Ordering::SeqCst) {
            m.entered.notify_one();
            m.resume.notified().await;
        }
        if m.history.fail_second.swap(false, Ordering::SeqCst) {
            return StatusCode::BAD_GATEWAY.into_response();
        }
    }
    Json(rows).into_response()
}

async fn setup() -> (Kernel, Ctx, Arc<Mock>, String) {
    let (m, port) = server().await;
    let k = common::kernel(None).await;
    let c = testkit::owner(&k);
    let id = start(&c, &port).await;
    link(&c, &m, &id).await;
    k.clock().advance(10 * SECOND);
    m.history.enabled.store(true, Ordering::SeqCst);
    (k, c, m, id)
}

fn incoming(i: usize, chat: &str) -> Value {
    json!({"id":format!("fixture{i}"), "from":chat, "to":PHONE, "body":format!("Fictional text {i}"),
        "fromMe":false,"hasMedia":false,"timestamp":testkit::START/SECOND+1})
}

fn sent() -> Value {
    json!({"id":"sent-fixture", "from":PHONE, "to":CHAT, "body":"Fictional sent text",
        "fromMe":true,"hasMedia":false,"timestamp":testkit::START/SECOND+1})
}

async fn inbox(c: &Ctx) -> Value {
    c.call("inbox.threads", json!({"channel":ID})).await.unwrap()
}

async fn wait_for_page_two(m: &Mock) {
    tokio::time::timeout(Duration::from_secs(5), m.entered.notified())
        .await
        .expect("the selected history should request a second page");
}

#[tokio::test]
async fn discovers_121_chats_and_imports_121_texts_sharing_the_boundary_second() {
    let (k, c, m, id) = setup().await;
    *m.messages.lock().unwrap() = (0..121).map(|i| incoming(i, &format!("{}@lid", 10000 + i))).collect();
    let list = c.call(CHATS, json!({"id":id})).await.unwrap();
    assert_eq!(list["complete"], true);
    assert_eq!(list["chats"].as_array().unwrap().len(), 121);
    assert!(!list.to_string().contains("Fictional text"));
    assert_eq!(inbox(&c).await, json!([]));
    let mut rows: Vec<_> = (0..121).map(|i| incoming(i, CHAT)).collect();
    rows.insert(110, sent());
    rows.push(incoming(121, "12025550103@c.us"));
    *m.messages.lock().unwrap() = rows;
    let input = json!({"id":id, "chat":CHAT});
    assert_eq!(
        c.call(IMPORT, input.clone()).await.unwrap(),
        json!({"added":121,"duplicates":0,"complete":true})
    );
    let threads = inbox(&c).await;
    assert_eq!(threads.as_array().unwrap().len(), 1);
    let thread = json!({"id":threads[0]["id"]});
    let view = c.call("inbox.thread", thread.clone()).await.unwrap();
    assert_eq!(view["messages"].as_array().unwrap().len(), 121);
    assert!(!view.to_string().contains("Fictional sent text"));

    m.expect_sent.store(true, Ordering::SeqCst);
    let both = json!({"id":id, "chat":CHAT, "include_sent":true});
    assert_eq!(c.call(IMPORT, both).await.unwrap(), json!({"added":1,"duplicates":121,"complete":true}));
    let view = c.call("inbox.thread", thread).await.unwrap();
    assert_eq!(view["messages"].as_array().unwrap().len(), 122);
    assert!(view.to_string().contains("Fictional sent text"));

    m.expect_sent.store(false, Ordering::SeqCst);
    assert_eq!(c.call(IMPORT, input).await.unwrap(), json!({"added":0,"duplicates":121,"complete":true}));
    assert_eq!(*m.history.offsets.lock().unwrap(), vec![0, 99, 0, 99, 0, 99, 0, 99]);
    k.shutdown().await;
}

#[tokio::test]
async fn discloses_the_bound_and_rejects_a_shifted_boundary() {
    let (k, c, m, id) = setup().await;
    *m.messages.lock().unwrap() = (0..401).map(|i| incoming(i, CHAT)).collect();
    let input = json!({"id":id, "chat":CHAT});
    m.history.shift_second.store(true, Ordering::SeqCst);
    assert_eq!(c.call(IMPORT, input.clone()).await.unwrap_err().code, Code::Unavailable);
    assert_eq!(inbox(&c).await, json!([]));
    m.history.shift_second.store(false, Ordering::SeqCst);
    let chats = c.call(CHATS, json!({"id":id})).await.unwrap();
    assert_eq!(chats["complete"], false);
    assert_eq!(c.call(IMPORT, input).await.unwrap(), json!({"added":397,"duplicates":0,"complete":false}));
    assert_eq!(*m.history.offsets.lock().unwrap(), vec![0, 99, 0, 99, 198, 297, 0, 99, 198, 297]);
    k.shutdown().await;
}

#[tokio::test]
async fn interruption_on_page_two_restarts_from_page_one_without_reusing_sent_consent() {
    let (k, c, m, id) = setup().await;
    let mut rows: Vec<_> = (0..121).map(|i| incoming(i, CHAT)).collect();
    rows.insert(50, sent());
    *m.messages.lock().unwrap() = rows;
    m.expect_sent.store(true, Ordering::SeqCst);
    m.history.fail_second.store(true, Ordering::SeqCst);
    assert_eq!(
        c.call(IMPORT, json!({"id":id,"chat":CHAT,"include_sent":true})).await.unwrap_err().code,
        Code::Unavailable,
    );
    assert_eq!(inbox(&c).await, json!([]));
    m.expect_sent.store(false, Ordering::SeqCst);
    assert_eq!(
        c.call(IMPORT, json!({"id":id,"chat":CHAT})).await.unwrap(),
        json!({"added":121,"duplicates":0,"complete":true})
    );
    let threads = inbox(&c).await;
    let view = c.call("inbox.thread", json!({"id":threads[0]["id"]})).await.unwrap();
    assert!(!view.to_string().contains("Fictional sent text"));
    assert_eq!(*m.history.offsets.lock().unwrap(), vec![0, 99, 0, 99]);
    k.shutdown().await;
}

#[tokio::test]
async fn revocation_during_page_two_expires_the_connection_and_files_nothing() {
    let (k, c, m, id) = setup().await;
    *m.messages.lock().unwrap() = (0..121).map(|i| incoming(i, CHAT)).collect();
    m.history.pause_second.store(true, Ordering::SeqCst);
    let reading = c.call(IMPORT, json!({"id":id,"chat":CHAT}));
    let revoke = async {
        wait_for_page_two(&m).await;
        m.status("FAILED", None);
        m.resume.notify_one();
    };
    let (result, ()) = tokio::join!(reading, revoke);
    assert_eq!(result.unwrap_err().code, Code::AuthRequired);
    assert_eq!(inbox(&c).await, json!([]));
    assert_eq!(c.call("connections.get", json!({"id":id})).await.unwrap()["state"], "expired");
    assert!(c.call(IMPORT, json!({"id":id,"chat":CHAT})).await.is_err());
    assert_eq!(*m.history.offsets.lock().unwrap(), vec![0, 99]);
    k.shutdown().await;
}

#[tokio::test]
async fn a_changed_local_grant_rejects_page_two_even_if_the_bridge_is_still_working() {
    let (k, c, m, id) = setup().await;
    *m.messages.lock().unwrap() = (0..121).map(|i| incoming(i, CHAT)).collect();
    m.history.pause_second.store(true, Ordering::SeqCst);
    let reading = c.call(IMPORT, json!({"id":id,"chat":CHAT}));
    let replace = async {
        wait_for_page_two(&m).await;
        c.write(|tx| k.vault().put(tx, &secret_name(&id, "api_key"), &Secret::new("different-fixture-key")))
            .unwrap();
        m.resume.notify_one();
    };
    let (result, ()) = tokio::join!(reading, replace);
    assert_eq!(result.unwrap_err().code, Code::Conflict);
    assert_eq!(inbox(&c).await, json!([]));
    k.shutdown().await;
}
