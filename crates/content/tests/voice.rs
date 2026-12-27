//! Speaking to Chausar. whisper.cpp is replaced by a small stand-in program (development builds only),
//! and OpenAI by a local fixture server shaped like its transcription API. Nothing leaves this computer.
//! Invented people only.

use axum::Router;
use axum::body::Bytes;
use axum::extract::State;
use axum::http::HeaderMap;
use axum::routing::post;
use base64::Engine as _;
use chausar_content::ContentModule;
use chausar_content::voice::VoiceModule;
use chausar_kernel::testkit::{self, first_workspace, owner};
use chausar_kernel::{Code, Forget, Kernel, Secret};
use serde_json::{Value, json};
use std::sync::{Arc, Mutex};

const RATE: u32 = 16_000;

async fn kernel() -> Kernel {
    testkit::kernel(vec![Box::new(ContentModule), Box::new(VoiceModule)]).await
}

/// A short WAV of a quiet hum, the shape the screen sends.
fn wav(seconds: f64) -> Vec<u8> {
    let n = (seconds * RATE as f64) as u32;
    let mut b = Vec::new();
    b.extend(b"RIFF");
    b.extend((36 + n * 2).to_le_bytes());
    b.extend(b"WAVEfmt ");
    b.extend(16u32.to_le_bytes());
    b.extend([1, 0, 1, 0]);
    b.extend(RATE.to_le_bytes());
    b.extend((RATE * 2).to_le_bytes());
    b.extend([2, 0, 16, 0]);
    b.extend(b"data");
    b.extend((n * 2).to_le_bytes());
    for i in 0..n {
        let v = ((i as f64 / RATE as f64 * 220.0 * std::f64::consts::TAU).sin() * 900.0) as i16;
        b.extend(v.to_le_bytes());
    }
    b
}
fn b64(b: &[u8]) -> String {
    base64::engine::general_purpose::STANDARD.encode(b)
}

/// Stands in for whisper-cli: checks it was given a recording and writes fixed words for the language.
fn stand_in(k: &Kernel) -> std::path::PathBuf {
    let p = k.home().root().join("stand-in-whisper");
    std::fs::write(
        &p,
        "#!/bin/sh\nout=''; lang=''; wav=''\nwhile [ $# -gt 0 ]; do case \"$1\" in -of) out=\"$2\"; shift;; -l) lang=\"$2\"; shift;; -f) wav=\"$2\"; shift;; esac; shift; done\n[ -s \"$wav\" ] || exit 3\nif [ \"$lang\" = hi ]; then echo 'मई का बिल मीरा टेक्सटाइल्स को भेज दो' > \"$out.txt\"; else echo ' Send Meera Textiles the May invoice.' > \"$out.txt\"; fi\n",
    )
    .unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    k.db()
        .write(|tx| chausar_kernel::base::set_setting(tx, "voice.stand_in", &json!(p.to_string_lossy())))
        .unwrap();
    p
}

/// Recordings waiting to be written down. Should always be none once an answer is back.
fn waiting(k: &Kernel) -> usize {
    std::fs::read_dir(k.home().root().join("voice/tmp")).map(|d| d.count()).unwrap_or(0)
}

/// Every text value in the database, to look for what must not be there.
fn everything(k: &Kernel) -> String {
    k.db()
        .read(|c| {
            let tables: Vec<String> = c
                .prepare("SELECT name FROM sqlite_master WHERE type='table' AND name NOT LIKE 'sqlite_%' AND sql NOT LIKE '%VIRTUAL%'")?
                .query_map([], |r| r.get(0))?
                .collect::<Result<_, _>>()?;
            let mut all = String::new();
            for t in tables {
                let cols: Vec<String> = c
                    .prepare(&format!("SELECT name FROM pragma_table_info('{t}')"))?
                    .query_map([], |r| r.get(0))?
                    .collect::<Result<_, _>>()?;
                for col in cols {
                    let mut q = c.prepare(&format!("SELECT CAST(\"{col}\" AS TEXT) FROM \"{t}\""))?;
                    for v in q.query_map([], |r| r.get::<_, Option<String>>(0))?.flatten().flatten() {
                        all.push_str(&v);
                        all.push('\n');
                    }
                }
            }
            Ok(all)
        })
        .unwrap()
}

#[tokio::test(flavor = "multi_thread")]
async fn not_ready_says_what_is_missing_and_the_step() {
    let k = kernel().await;
    let c = owner(&k);
    let st = c.call("voice.status", json!({})).await.unwrap();
    assert_eq!((st["ready"].clone(), st["listen"].clone()), (json!(false), json!("this_computer")), "{st:#}");
    let model = st["missing"]
        .as_array()
        .unwrap()
        .iter()
        .find(|m| m["fix_op"] == "content.tool_install")
        .expect("the model");
    assert_eq!(model["size_bytes"], 147_951_465);
    assert_eq!(model["licence"], "MIT");
    let e = c.call("voice.hear", json!({ "audio": b64(&wav(1.0)) })).await.unwrap_err();
    assert_eq!(e.code, Code::Missing, "{e:?}");
    assert!(e.recovery.is_some());
    assert_eq!(waiting(&k), 0, "nothing stays behind when it could not be written down");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_recording_becomes_text_and_is_gone() {
    let k = kernel().await;
    stand_in(&k);
    let c = owner(&k);
    assert_eq!(c.call("voice.status", json!({})).await.unwrap()["ready"], true);
    let audio = b64(&wav(2.5));
    let h = c.call("voice.hear", json!({ "audio": audio, "language": "en" })).await.unwrap();
    assert_eq!(h["text"], "Send Meera Textiles the May invoice.");
    assert!((h["seconds"].as_f64().unwrap() - 2.5).abs() < 0.01);
    assert!(h["kept_id"].is_null());
    let h = c.call("voice.hear", json!({ "audio": b64(&wav(1.0)), "language": "hi-IN" })).await.unwrap();
    assert_eq!(h["text"], "मई का बिल मीरा टेक्सटाइल्स को भेज दो");
    assert_eq!(waiting(&k), 0, "the recording is deleted once it is text");
    let db = everything(&k);
    assert!(!db.contains(&audio[..40]) && !db.contains("UklGR"), "the sound is not in the database");
    assert!(!db.contains("Meera Textiles"), "neither are the words");
    assert!(c.call("voice.hear", json!({ "audio": b64(&wav(1.0)), "language": "fr" })).await.is_err());
    assert!(c.call("voice.hear", json!({ "audio": b64(b"not a recording") })).await.is_err());
}

#[tokio::test(flavor = "multi_thread")]
async fn kept_recordings_stay_out_of_the_database_and_go_when_a_person_is_forgotten() {
    let k = kernel().await;
    stand_in(&k);
    let c = owner(&k);
    c.call("voice.setup", json!({ "keep": true })).await.unwrap();
    let h = c.call("voice.hear", json!({ "audio": b64(&wav(1.5)), "language": "en" })).await.unwrap();
    let id = h["kept_id"].as_str().expect("kept").to_string();
    let path = chausar_content::voice::kept_path(&k, &id).unwrap().expect("on record");
    assert!(std::path::Path::new(&path).is_file());
    assert_eq!(
        c.call("voice.recordings", json!({})).await.unwrap()[0]["text"],
        "Send Meera Textiles the May invoice."
    );
    assert!(
        !everything(&k).contains("Meera Textiles"),
        "the words of a kept recording sit beside it, not in the database"
    );
    let ws = first_workspace(&k);
    k.forget(
        "owner",
        &Forget {
            workspace_id: ws,
            record_id: "rec_meera".into(),
            names: vec!["Meera Textiles".into()],
            ..Default::default()
        },
    )
    .unwrap();
    assert!(!std::path::Path::new(&path).exists(), "the recording is gone");
    assert_eq!(chausar_content::voice::kept_path(&k, &id).unwrap(), None);
    // And the person can delete the rest whenever they like.
    c.call("voice.hear", json!({ "audio": b64(&wav(1.0)) })).await.unwrap();
    assert_eq!(c.call("voice.recordings_remove", json!({})).await.unwrap()["removed"], 1);
    assert_eq!(c.call("voice.status", json!({})).await.unwrap()["kept"], 0);
}

#[derive(Default)]
struct OpenAi {
    got: Mutex<Vec<(String, usize)>>,
}
async fn transcriptions(State(f): State<Arc<OpenAi>>, h: HeaderMap, body: Bytes) -> String {
    let auth = h.get("authorization").and_then(|v| v.to_str().ok()).unwrap_or("").to_string();
    f.got.lock().unwrap().push((auth, body.len()));
    "Send Meera Textiles the May invoice.\n".into()
}

#[tokio::test(flavor = "multi_thread")]
async fn openai_only_when_chosen_and_said_each_time() {
    let k = kernel().await;
    let c = owner(&k);
    let e = c.call("voice.setup", json!({ "listen": "openai" })).await.unwrap_err();
    assert!(e.message.contains("sent to OpenAI"), "{e:?}");
    assert_eq!(
        c.call("voice.status", json!({})).await.unwrap()["listen"],
        "this_computer",
        "nothing changed"
    );
    let st = c.call("voice.setup", json!({ "listen": "openai", "agree_outside": true })).await.unwrap();
    assert!(st["leaves"].as_str().unwrap().contains("sent to OpenAI"));
    assert_eq!(st["missing"][0]["fix_op"], "connections.start");
    let e = c.call("voice.hear", json!({ "audio": b64(&wav(1.0)) })).await.unwrap_err();
    assert_eq!(e.code, Code::AuthRequired);

    let f = Arc::new(OpenAi::default());
    let app = Router::new().route("/v1/audio/transcriptions", post(transcriptions)).with_state(f.clone());
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", l.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(l, app).await.unwrap() });
    let ws = first_workspace(&k);
    k.db()
        .write(|tx| {
            tx.execute_batch("CREATE TABLE IF NOT EXISTS connections(id TEXT PRIMARY KEY, workspace_id TEXT NOT NULL, connector TEXT NOT NULL, state TEXT NOT NULL, last_ok_at INTEGER)")?;
            tx.execute("INSERT INTO connections(id,workspace_id,connector,state) VALUES('con_openai',?,'openai','ready')", [&ws])?;
            k.vault().put(tx, "connection:con_openai:token", &Secret::new("sk-test-voice"))?;
            chausar_kernel::base::set_setting(tx, "content.provider.openai_images.base_url", &json!(base))?;
            Ok(())
        })
        .unwrap();
    let h = c.call("voice.hear", json!({ "audio": b64(&wav(3.0)), "language": "en" })).await.unwrap();
    assert_eq!(
        (h["text"].clone(), h["listen"].clone()),
        (json!("Send Meera Textiles the May invoice."), json!("openai"))
    );
    let got = f.got.lock().unwrap().clone();
    assert_eq!(got.len(), 1);
    assert_eq!(got[0].0, "Bearer sk-test-voice");
    assert!(got[0].1 > 96_000, "the recording itself was sent");
    let db = everything(&k);
    assert!(
        !db.contains("Meera Textiles") && !db.contains("UklGR"),
        "the receipt says it happened, not what was said"
    );
    assert!(db.contains("Send 3 seconds of speech to OpenAI"), "and it is on record");
    // Setting it up again says it again.
    let e = c.call("voice.setup", json!({ "listen": "openai" })).await.unwrap_err();
    assert!(e.message.contains("sent to OpenAI"));
    let _: Value = c.call("voice.setup", json!({ "listen": "this_computer" })).await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn local_only_never_uses_the_configured_service_or_saves_the_meeting() {
    let k = kernel().await;
    stand_in(&k);
    let c = owner(&k);
    c.call("voice.setup", json!({"listen":"openai","agree_outside":true,"keep":true})).await.unwrap();
    let st = c.call("voice.local_status", json!({})).await.unwrap();
    assert_eq!(st["listen"], "this_computer");
    assert_eq!(st["keep"], false);
    assert_eq!(st["ready"], true);
    assert!(st["leaves"].is_null());
    let input = json!({"audio": b64(&wav(1.0)), "language":"en", "expected_listen":"this_computer", "expected_keep":false});
    assert!(c.call("voice.hear", input.clone()).await.is_err());
    let h = c.call("voice.hear_local", input.clone()).await.unwrap();
    assert_eq!(h["text"], "Send Meera Textiles the May invoice.");
    assert_eq!(h["listen"], "this_computer");
    assert!(h["kept_id"].is_null());
    c.call("voice.setup", json!({"listen":"this_computer"})).await.unwrap();
    assert!(c.call("voice.hear", input).await.is_err());
    assert_eq!(c.call("voice.status", json!({})).await.unwrap()["kept"], 0);
    assert_eq!(waiting(&k), 0);
    assert!(!everything(&k).contains("Meera Textiles"));
}
