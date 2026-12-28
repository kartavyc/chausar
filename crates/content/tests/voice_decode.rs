//! Local synthetic voice notes only. The real converter uses the same FFmpeg as Content.
use base64::{Engine as _, engine::general_purpose::STANDARD};
use chausar_content::{ContentModule, media, tools, voice};
use chausar_kernel::{Actor, Autonomy, Code, Ctx, Error, Kernel, Reach, Role, testkit};
use serde_json::{Value, json};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

const DECODE: &str = "voice.decode_local";

async fn kernel() -> Kernel {
    testkit::kernel(vec![Box::new(ContentModule), Box::new(voice::VoiceModule)]).await
}

fn note(bytes: &[u8]) -> Value {
    json!({"audio": STANDARD.encode(bytes)})
}

fn clean(k: &Kernel) {
    let tmp = k.home().root().join("voice/tmp");
    if tmp.exists() {
        assert_eq!(std::fs::read_dir(tmp).unwrap().count(), 0);
    }
    assert!(!k.home().root().join("voice/kept").exists());
}

#[tokio::test]
async fn only_the_inbox_job_and_local_owner_can_decode() {
    let k = kernel().await;
    let ws = testkit::first_workspace(&k);
    let owner = testkit::owner(&k);
    let mut denied = vec![
        owner.clone().with_paired(true),
        owner.with_remote_origin(true),
        k.ctx(Actor::system("other"), Some(&ws)),
        testkit::agent(&k, "helper"),
    ];
    for role in [Role::Member, Role::Viewer] {
        denied.push(k.ctx(Actor::Person { device_id: "fixture".into(), role }, Some(&ws)));
    }
    for autonomy in [Autonomy::Suggest, Autonomy::Prepare, Autonomy::WithinLimits, Autonomy::Autonomous] {
        let actor = Actor::Workflow {
            workflow_id: "flow".into(),
            run_id: "run".into(),
            step: None,
            reach: Some(Reach { autonomy, agents: vec!["helper".into()], tools: None, author: None }),
        };
        denied.push(k.ctx(actor, Some(&ws)));
    }
    for c in denied {
        assert_eq!(c.call(DECODE, note(b"bad")).await.unwrap_err().code, Code::Denied);
    }
    let absent = k.ctx(Actor::Owner, Some("gone"));
    assert_eq!(absent.call(DECODE, note(b"bad")).await.unwrap_err().code, Code::NotFound);
    let stopped = testkit::owner(&k);
    stopped.cancel.cancel();
    assert_eq!(stopped.call(DECODE, note(b"bad")).await.unwrap_err().code, Code::Cancelled);
    clean(&k);
}

#[tokio::test]
async fn rejects_playlists_other_media_and_oversize_input_before_discovery() {
    let k = kernel().await;
    let c = testkit::owner(&k);
    for input in [
        json!({"audio":"%%%"}),
        json!({"audio":"", "path":"/other"}),
        note(b"#EXTM3U\nfile:///unrelated\n"),
        note(b"ffconcat version 1.0\nfile 'https://example.invalid/a'"),
        note(b"OggS\x00\x02OpusHead"),
        note(b"RIFF....WAVE"),
    ] {
        assert_eq!(c.call(DECODE, input).await.unwrap_err().code, Code::InvalidInput);
    }
    // The first extra byte still fits in the last base64 group. Check both limits.
    let limit = 5 * 1024 * 1024;
    for extra in [1, 2] {
        let error = c.call(DECODE, note(&vec![0; limit + extra])).await.unwrap_err();
        assert_eq!(error.code, Code::InvalidInput);
        assert_eq!(error.data.unwrap()["max_bytes"], limit);
    }
    assert!(!k.home().root().join("voice/tmp").exists());
}

async fn tone(ff: &tools::Ffmpeg, c: &Ctx, seconds: &str) -> Vec<u8> {
    let encoder = if ff.encoders.iter().any(|e| e == "libopus") { "libopus" } else { "opus" };
    let args = [
        "-nostdin",
        "-v",
        "error",
        "-f",
        "lavfi",
        "-i",
        &format!("sine=frequency=330:sample_rate=48000:duration={seconds}"),
        "-ac",
        "2",
        "-c:a",
        encoder,
        "-strict",
        "experimental",
        "-f",
        "ogg",
        "pipe:1",
    ]
    .map(String::from);
    media::run_for(&ff.path, &args, &c.cancel, Duration::from_secs(30)).await.unwrap()
}

#[tokio::test(flavor = "multi_thread")]
async fn stereo_opus_becomes_local_pcm_and_revocation_withholds_the_result() {
    let k = kernel().await;
    let Some(ff) = tools::find_ffmpeg(&k) else {
        eprintln!("No FFmpeg for the local Opus fixture");
        return;
    };
    let owner = testkit::owner(&k);
    owner.call("voice.setup", json!({"listen":"openai","agree_outside":true,"keep":true})).await.unwrap();
    let job = k.ctx(Actor::system("inbox.voice_note"), Some(&testkit::first_workspace(&k)));
    let ogg = tone(&ff, &job, "0.5").await;
    let result = job.call(DECODE, note(&ogg)).await.unwrap();
    assert_eq!(result.as_object().unwrap().len(), 1);
    let wav = STANDARD.decode(result["audio"].as_str().unwrap()).unwrap();
    assert_eq!(voice::check_wav(&wav).unwrap(), 0.5);
    assert_eq!(wav.len(), 44 + 16_000);
    assert!(wav[44..].iter().any(|&byte| byte != 0));
    assert_eq!(owner.call("voice.recordings", json!({})).await.unwrap(), json!([]));
    clean(&k);

    // Admission and permission to start the helper do not cover delivery after revocation.
    let checks = AtomicUsize::new(0);
    let revoked = job.with_write_check(move |_| {
        if checks.fetch_add(1, Ordering::SeqCst) < 2 {
            Ok(())
        } else {
            Err(Error::new(Code::Denied, "Withdrawn."))
        }
    });
    assert_eq!(revoked.call(DECODE, note(&ogg)).await.unwrap_err().code, Code::Denied);
    clean(&k);
}

#[tokio::test(flavor = "multi_thread")]
async fn damaged_and_overlong_notes_never_return_a_playable_prefix() {
    let k = kernel().await;
    let Some(ff) = tools::find_ffmpeg(&k) else {
        eprintln!("No FFmpeg for the local Opus fixture");
        return;
    };
    let c = testkit::owner(&k);
    let mut ogg = tone(&ff, &c, "1.5").await;
    let tail = ogg.len() - 1;
    let chained = [ogg.as_slice(), ogg.as_slice()].concat();
    for bytes in [&ogg[..tail], &chained] {
        assert_eq!(c.call(DECODE, note(bytes)).await.unwrap_err().code, Code::InvalidInput);
    }
    // Destroy the last page checksum while leaving the container and duration intact.
    ogg[tail] ^= 1;
    assert_eq!(c.call(DECODE, note(&ogg)).await.unwrap_err().code, Code::InvalidInput);
    assert!(k.home().root().join("voice/tmp").exists());
    clean(&k);
    let longest = tone(&ff, &c, "120").await;
    let result = c.call(DECODE, note(&longest)).await.unwrap();
    let wav = STANDARD.decode(result["audio"].as_str().unwrap()).unwrap();
    assert_eq!(voice::check_wav(&wav).unwrap(), voice::LONGEST);
    clean(&k);
    for seconds in ["0.1", "120.02"] {
        let bytes = tone(&ff, &c, seconds).await;
        assert_eq!(c.call(DECODE, note(&bytes)).await.unwrap_err().code, Code::InvalidInput);
        clean(&k);
    }
}
