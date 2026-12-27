//! Real WebSocket protocol with no external accounts, microphone or internet access.
use base64::{Engine as _, engine::general_purpose::STANDARD};
use chausar_content::{ContentModule, voice::VoiceModule};
use chausar_kernel::{Actor, Autonomy, Code, Kernel, Reach, Role, Secret, testkit};
use futures::{SinkExt, StreamExt};
use serde_json::{Value, json};
use tokio::net::{TcpListener, TcpStream};
use tokio::time::{Duration, timeout};
use tokio_tungstenite::{WebSocketStream, accept_async, tungstenite::Message};

async fn fixture() -> (Kernel, TcpListener) {
    let k = testkit::kernel(vec![Box::new(ContentModule), Box::new(VoiceModule)]).await;
    let socket = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", socket.local_addr().unwrap());
    let ws = testkit::first_workspace(&k);
    k.db().write(|tx| {
        tx.execute_batch("CREATE TABLE IF NOT EXISTS connections(id TEXT PRIMARY KEY, workspace_id TEXT NOT NULL, connector TEXT NOT NULL, state TEXT NOT NULL, last_ok_at INTEGER, belongs_type TEXT, belongs_id TEXT, orphaned INTEGER DEFAULT 0, config TEXT DEFAULT '{}')")?;
        tx.execute("INSERT INTO connections(id,workspace_id,connector,state) VALUES('con_voice',?,'openai','ready')", [&ws])?;
        k.vault().put(tx, "connection:con_voice:token",&Secret::new("fixture-only"))?;
        chausar_kernel::base::set_setting(tx,"content.provider.openai_images.base_url",&json!(base))?;
        Ok(())
    }).unwrap();
    (k, socket)
}
type Conn = WebSocketStream<TcpStream>;
async fn read(s: &mut Conn) -> Value {
    let m = timeout(Duration::from_secs(5), s.next()).await.unwrap().unwrap().unwrap();
    serde_json::from_str(m.to_text().unwrap()).unwrap()
}
async fn send(s: &mut Conn, v: Value) {
    s.send(Message::Text(v.to_string().into())).await.unwrap();
}
async fn accept(socket: &TcpListener, mode: &str) -> Conn {
    let (stream, _) = timeout(Duration::from_secs(10), socket.accept()).await.unwrap().unwrap();
    let mut s = accept_async(stream).await.unwrap();
    let config = read(&mut s).await;
    assert_eq!(config["session"]["type"], mode);
    if mode == "realtime" {
        assert_eq!(config["session"]["audio"]["output"]["voice"], "cedar");
        assert_eq!(config["session"]["tools"], json!([]));
    } else {
        assert_eq!(config["session"]["audio"]["input"]["transcription"]["model"], "gpt-live-transcribe");
    }
    send(&mut s, json!({"type":"session.updated"})).await;
    s
}

#[tokio::test]
async fn owner_gesture_required_even_at_full_autonomy() {
    let (k, socket) = fixture().await;
    let ws = testkit::first_workspace(&k);
    let id = uuid::Uuid::new_v4().to_string();
    let mut actors = vec![
        Actor::Person { device_id: "guest".into(), role: Role::Member },
        Actor::Person { device_id: "view".into(), role: Role::Viewer },
        testkit::agent(&k, "helper").actor,
    ];
    for autonomy in [Autonomy::Suggest, Autonomy::Prepare, Autonomy::WithinLimits, Autonomy::Autonomous] {
        actors.push(Actor::Workflow {
            workflow_id: "flow".into(),
            run_id: "demo".into(),
            step: None,
            reach: Some(Reach { autonomy, agents: vec!["helper".into()], tools: None, author: None }),
        });
    }
    for actor in actors {
        let c = k.ctx(actor.clone(), Some(&ws));
        for (op, input) in [
            ("voice.live_status", json!({})),
            ("voice.live", json!({"id":id,"agree_outside":true})),
            ("voice.live_frames", json!({"id":id,"stop":true})),
        ] {
            assert_eq!(c.call(op, input).await.unwrap_err().code, Code::Denied, "{actor:?} {op}");
        }
    }
    let c = testkit::owner(&k);
    assert_eq!(
        c.call("voice.live", json!({"id":id,"agree_outside":false})).await.unwrap_err().code,
        Code::InvalidInput
    );
    assert!(timeout(Duration::from_millis(25), socket.accept()).await.is_err());
}

#[tokio::test(flavor = "multi_thread")]
async fn partial_words_are_never_treated_as_a_sent_turn_and_audio_is_never_saved() {
    let (k, socket) = fixture().await;
    let c = testkit::owner(&k);
    let owner = c.clone();
    let id = uuid::Uuid::new_v4().to_string();
    let input = json!({"id":id,"agree_outside":true});
    let turn = tokio::spawn(async move { owner.call("voice.live", input).await.unwrap() });
    let mut s = accept(&socket, "transcription").await;
    let audio = STANDARD.encode(vec![3; 9600]);
    let other = k.ctx(Actor::Owner, Some("other-business"));
    assert_eq!(other.call("voice.live_frames", json!({"id":id,"stop":true})).await.unwrap()["ready"], false);
    c.call("voice.live_frames", json!({"id":id,"audio":audio})).await.unwrap();
    assert_eq!(read(&mut s).await["audio"], audio);
    send(&mut s,json!({"type":"conversation.item.input_audio_transcription.delta","item_id":"a","delta":"Partial words"})).await;
    timeout(Duration::from_secs(3), async {
        while c.call("voice.live_frames", json!({"id":id})).await.unwrap()["transcript"] != "Partial words" {
            tokio::time::sleep(Duration::from_millis(15)).await;
        }
    })
    .await
    .unwrap();
    c.call("voice.live_frames", json!({"id":id,"commit":true})).await.unwrap();
    assert_eq!(read(&mut s).await["type"], "input_audio_buffer.commit");
    send(&mut s,json!({"type":"conversation.item.input_audio_transcription.completed","item_id":"a","transcript":"Final sentence."})).await;
    send(&mut s, json!({"type":"input_audio_buffer.committed","item_id":"a"})).await;
    assert_eq!(turn.await.unwrap()["transcript"], "Final sentence.");
    assert_eq!(c.call("voice.live_frames", json!({"id":id})).await.unwrap()["ready"], false);
    let receipt: String = k
        .db()
        .read(|db| {
            Ok(db.query_row(
                "SELECT key || summary || request || response FROM receipts WHERE tool='voice.live'",
                [],
                |r| r.get(0),
            )?)
        })
        .unwrap();
    for private in [&audio, &id, "Partial words", "Final sentence.", "fixture-only"] {
        assert!(!receipt.contains(private));
    }
    assert!(receipt.contains("input_ms"));
}

#[tokio::test(flavor = "multi_thread")]
async fn reading_streams_before_done_and_interrupt_closes_the_socket() {
    let (k, socket) = fixture().await;
    for stop in [true, false] {
        let c = testkit::owner(&k);
        let owner = c.clone();
        let id = uuid::Uuid::new_v4().to_string();
        let input =
            json!({"id":id,"agree_outside":true,"read":{"voice":"cedar","text":"Your report is ready."}});
        let turn = tokio::spawn(async move { owner.call("voice.live", input).await.unwrap() });
        let mut s = accept(&socket, "realtime").await;
        let r = read(&mut s).await;
        assert_eq!(r["response"]["conversation"], "none");
        assert_eq!(r["response"]["tools"], json!([]));
        assert_eq!(r["response"]["input"][0]["content"][0]["text"], "Your report is ready.");
        let pcm = STANDARD.encode(vec![9; 960]);
        send(&mut s, json!({"type":"response.output_audio.delta","delta":pcm})).await;
        timeout(Duration::from_secs(3), async {
            while c.call("voice.live_frames", json!({"id":id})).await.unwrap()["audio"] != pcm {
                tokio::time::sleep(Duration::from_millis(15)).await;
            }
        })
        .await
        .unwrap();
        assert!(!turn.is_finished());
        if stop {
            c.call("voice.live_frames", json!({"id":id,"stop":true})).await.unwrap();
            assert!(!matches!(
                timeout(Duration::from_secs(3), s.next()).await.unwrap(),
                Some(Ok(Message::Text(_)))
            ));
        } else {
            send(&mut s, json!({"type":"response.done","response":{"status":"completed"}})).await;
        }
        let answer = turn.await.unwrap();
        assert_eq!(answer["stopped"], stop);
        assert_eq!(answer["audio"], "");
    }
}

#[tokio::test]
async fn a_custom_or_client_connection_is_not_workspace_voice_authority() {
    let (k, socket) = fixture().await;
    let c = testkit::owner(&k);
    assert_eq!(c.call("voice.live_status", json!({})).await.unwrap()["connected"], true);
    for update in [
        "UPDATE connections SET belongs_type='client', belongs_id='private-client'",
        "UPDATE connections SET belongs_type=NULL, belongs_id=NULL, orphaned=1",
        r#"UPDATE connections SET orphaned=0, config='{"base_url":"https://other.example"}'"#,
    ] {
        k.db()
            .write(|tx| {
                tx.execute_batch(update)?;
                Ok(())
            })
            .unwrap();
        assert_eq!(c.call("voice.live_status", json!({})).await.unwrap()["connected"], false);
        let id = uuid::Uuid::new_v4().to_string();
        assert_eq!(
            c.call("voice.live", json!({"id":id,"agree_outside":true})).await.unwrap_err().code,
            Code::AuthRequired
        );
    }
    assert!(timeout(Duration::from_millis(25), socket.accept()).await.is_err());
}
