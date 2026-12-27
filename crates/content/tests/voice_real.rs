//! Speech through the real whisper.cpp and its model, confined as in the app. Runs where
//! `scripts/whisper.sh` built the program and `tools-local/models/ggml-base.bin` is there (a Mac);
//! elsewhere it says that it did not run. The voices are the system's own; nobody real is heard.
#![cfg(target_os = "macos")]

use base64::Engine as _;
use chausar_content::voice::VoiceModule;
use chausar_content::{ContentModule, tools};
use chausar_kernel::testkit::{self, owner};
use serde_json::json;
use std::path::Path;
use std::process::Command;

fn spoken(dir: &Path, voice: &str, words: &str) -> Option<String> {
    let (aiff, wav) = (dir.join("said.aiff"), dir.join("said.wav"));
    let said = Command::new("say").args(["-v", voice, "-o"]).arg(&aiff).arg(words).status().ok()?;
    let args = ["-f", "WAVE", "-d", "LEI16@16000", "-c", "1"];
    let made = Command::new("afconvert").args(args).arg(&aiff).arg(&wav).status().ok()?;
    (said.success() && made.success())
        .then(|| base64::engine::general_purpose::STANDARD.encode(std::fs::read(&wav).unwrap()))
}

#[tokio::test(flavor = "multi_thread")]
async fn english_becomes_text_and_hindi_is_refused_in_plain_words() {
    let here = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tools-local");
    let (program, model) = (here.join("whisper/whisper-cli"), here.join("models/ggml-base.bin"));
    if !program.is_file() || !model.is_file() {
        eprintln!("NOT RUN: whisper.cpp or its model is not in tools-local");
        return;
    }
    let k = testkit::kernel(vec![Box::new(ContentModule), Box::new(VoiceModule)]).await;
    let c = owner(&k);
    let to = k.home().root().join("tools/whisper");
    std::fs::create_dir_all(&to).unwrap();
    std::fs::copy(&program, to.join("whisper-cli")).unwrap();
    let d = tools::catalogue().into_iter().find(|d| d.name == "model:whisper-base").unwrap();
    tools::add_file(&c, &d, &std::fs::read(&model).unwrap(), "a copy in tools-local").unwrap();

    let st = c.call("voice.status", json!({})).await.unwrap();
    assert_eq!((&st["ready"], &st["hindi"]), (&json!(true), &json!(false)), "{st:#}");

    let tmp = tempfile::tempdir().unwrap();
    let Some(audio) =
        spoken(tmp.path(), "Rishi", "How much did we earn last week, and which customers are late?")
    else {
        eprintln!("NOT RUN: this Mac has no Indian English voice");
        return;
    };
    for language in [json!("en"), json!(null)] {
        let h = c.call("voice.hear", json!({ "audio": audio, "language": language })).await.unwrap();
        let text = h["text"].as_str().unwrap().to_lowercase();
        eprintln!("{} ms: {text}", h["ms"]);
        assert!(text.contains("earn last week") && text.contains("customers are late"), "{h:#}");
    }

    let Some(audio) = spoken(tmp.path(), "Lekha", "पिछले हफ़्ते हमने कितना कमाया?")
    else {
        eprintln!("NOT RUN: this Mac has no Hindi voice");
        return;
    };
    for language in [json!("hi"), json!(null)] {
        let e = c.call("voice.hear", json!({ "audio": audio, "language": language })).await.unwrap_err();
        assert!(e.message.contains("cannot write down Hindi") && e.recovery.is_some(), "{e:?}");
    }
}
