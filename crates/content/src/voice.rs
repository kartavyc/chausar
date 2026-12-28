//! Speaking to Chausar: a recording made on the person's screen becomes text, on this computer with
//! whisper.cpp, or with a connected OpenAI account only when the owner chose that and was told, each
//! time they set it up, that the voice then leaves the computer and is paid per minute.
//!
//! The screen sends 16 kHz mono WAV. Only incoming Ogg voice notes need FFmpeg. A recording is written
//! to a private folder and deleted as soon as it is text, unless the person asked to keep it.
//! Kept recordings live in the engine's home, not in the database, so backups do not hold them; a row
//! says where each is, and forgetting a person deletes those that name them or that they spoke.
//!
//! The screen speaks locally unless the owner chooses live OpenAI audio for this call.
mod decode;
mod live;

use crate::generation as provider_gen;
use crate::tools;
use crate::transcribe::openai_cost;
use base64::Engine as _;
use chausar_kernel::forget::Who;
use chausar_kernel::rusqlite::{self, OptionalExtension, params};
use chausar_kernel::{
    Actor, Code, Ctx, Dispatch, Effect, Error, Facts, Forget, Kept, Kernel, Migration, Module, Op, Result,
    Setup, Tx, new_id,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

/// Longest recording, in seconds. A spoken message, not a meeting.
pub const LONGEST: f64 = 120.0;
const RATE: u32 = 16_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Listen {
    /// whisper.cpp on this computer. Free; the voice stays here.
    #[default]
    ThisComputer,
    /// A connected OpenAI account. The recording is sent to OpenAI and paid per minute.
    Openai,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Missing {
    /// What is missing, in plain words.
    pub what: String,
    /// The step that makes it ready.
    pub step: String,
    /// The operation that takes that step, when Chausar can take it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fix_op: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fix_input: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub size_bytes: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub licence: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct VoiceStatus {
    pub listen: Listen,
    /// A recording can become text now.
    pub ready: bool,
    /// Hindi too. The model on this computer knows only English well enough.
    pub hindi: bool,
    pub missing: Vec<Missing>,
    /// Said every time the voice would leave this computer.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub leaves: Option<String>,
    /// Recordings are kept after they are text.
    pub keep: bool,
    /// How many are kept now.
    pub kept: u32,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct VoiceSetup {
    pub listen: Option<Listen>,
    /// The owner read that their voice is sent to OpenAI and paid per minute, and agrees.
    #[serde(default)]
    pub agree_outside: bool,
    pub keep: Option<bool>,
}

#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Hear {
    /// The recording: 16 kHz mono 16-bit WAV, base64.
    pub audio: String,
    /// `en` or `hi`. Worked out from the sound when left out.
    pub language: Option<String>,
    /// Settings shown at the start of dictation. A changed destination must never get that recording.
    pub expected_listen: Option<Listen>,
    pub expected_keep: Option<bool>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct SpeechText {
    pub text: String,
    pub listen: Listen,
    pub seconds: f64,
    /// Time from the recording arriving to the text, in milliseconds.
    pub ms: u64,
    /// Set when the recording was kept.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kept_id: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct KeptRecording {
    pub id: String,
    pub seconds: f64,
    pub text: String,
    pub created_at: i64,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RemoveRecordings {
    /// Leave out to delete them all.
    pub ids: Option<Vec<String>>,
}

fn key(ws: &str, what: &str) -> String {
    format!("voice.{ws}.{what}")
}
fn setting<T: serde::de::DeserializeOwned>(k: &Kernel, ws: &str, what: &str) -> Result<Option<T>> {
    let v = k.db().read(|c| chausar_kernel::base::setting(c, &key(ws, what)))?;
    Ok(v.and_then(|v| serde_json::from_value(v).ok()))
}

const LEAVES: &str = "Your voice is sent to OpenAI to be written down, and OpenAI charges about US$0.006 a minute. Recordings never leave this computer otherwise.";

/// A program that stands in for whisper.cpp and its model in tests. Development builds only.
fn stand_in(k: &Kernel) -> Option<PathBuf> {
    if !cfg!(debug_assertions) {
        return None;
    }
    let p: Option<String> =
        k.db().read(|c| chausar_kernel::base::setting(c, "voice.stand_in")).ok()??.as_str().map(Into::into);
    p.map(PathBuf::from).filter(|p| p.is_absolute() && p.is_file())
}

fn how_to_install() -> String {
    if cfg!(target_os = "macos") {
        "Install whisper.cpp (MIT licence) with Homebrew: brew install whisper-cpp".into()
    } else if cfg!(windows) {
        "Download whisper.cpp for Windows (MIT licence) from github.com/ggml-org/whisper.cpp/releases and put whisper-cli.exe in Chausar's tools folder, in whisper.".into()
    } else {
        "Install whisper.cpp (MIT licence) from your distribution, or build it from github.com/ggml-org/whisper.cpp, so whisper-cli is on the PATH.".into()
    }
}

pub fn status(c: &Ctx) -> Result<VoiceStatus> {
    let ws = c.workspace()?.to_string();
    let listen = setting(&c.k, &ws, "listen")?.unwrap_or_default();
    let keep = setting(&c.k, &ws, "keep")?.unwrap_or(false);
    status_for(c, listen, keep)
}

fn local_status(c: &Ctx) -> Result<VoiceStatus> {
    status_for(c, Listen::ThisComputer, false)
}

fn status_for(c: &Ctx, listen: Listen, keep: bool) -> Result<VoiceStatus> {
    let ws = c.workspace()?.to_string();
    let mut missing = vec![];
    match listen {
        Listen::ThisComputer if stand_in(&c.k).is_some() => {}
        Listen::ThisComputer => {
            if tools::whisper_cli(&c.k).is_none() {
                missing.push(Missing {
                    what: "whisper.cpp, the free program that turns speech into text on this computer, is not installed.".into(),
                    step: how_to_install(),
                    fix_op: None,
                    fix_input: None,
                    size_bytes: None,
                    licence: Some("MIT".into()),
                });
            }
            if tools::installed(&c.k, "model:whisper-base")?.is_none() {
                let d = tools::catalogue().into_iter().find(|d| d.name == "model:whisper-base");
                missing.push(Missing {
                    what: "The speech model is not on this computer yet.".into(),
                    step: "Download it once: 148 MB from Hugging Face, MIT licence, checked against its published checksum.".into(),
                    fix_op: Some("content.tool_install".into()),
                    fix_input: Some(json!({"name": "model:whisper-base", "agree": true})),
                    size_bytes: d.as_ref().and_then(|d| d.size_bytes),
                    licence: d.map(|d| d.licence),
                });
            }
        }
        Listen::Openai => {
            let p = provider_gen::provider("openai_images")?;
            if !provider_gen::connected(&c.k, &ws, &p) {
                missing.push(Missing {
                    what: "No OpenAI account is connected.".into(),
                    step: "Connect OpenAI, or write down speech on this computer instead.".into(),
                    fix_op: Some("connections.start".into()),
                    fix_input: Some(json!({"connector": "openai"})),
                    size_bytes: None,
                    licence: None,
                });
            }
        }
    }
    let kept = c.read(|db| {
        Ok(db.query_row("SELECT count(*) FROM voice_kept WHERE workspace_id=?", [&ws], |r| {
            r.get::<_, u32>(0)
        })?)
    })?;
    Ok(VoiceStatus {
        listen,
        ready: missing.is_empty(),
        hindi: listen == Listen::Openai || stand_in(&c.k).is_some(),
        missing,
        leaves: (listen == Listen::Openai).then(|| LEAVES.into()),
        keep,
        kept,
    })
}

/// The samples of a 16 kHz mono 16-bit WAV, checked. Anything else is refused before it is written down.
pub fn check_wav(b: &[u8]) -> Result<f64> {
    let bad = || Error::invalid("That recording could not be read.").recovery("Record it again.");
    if b.len() < 44 || &b[0..4] != b"RIFF" || &b[8..12] != b"WAVE" {
        return Err(bad());
    }
    let (mut at, mut fmt, mut data) = (12usize, None, None);
    while at + 8 <= b.len() {
        let id = &b[at..at + 4];
        let len = u32::from_le_bytes(b[at + 4..at + 8].try_into().map_err(|_| bad())?) as usize;
        let body = at + 8;
        if id == b"fmt " && body + 16 <= b.len() {
            fmt = Some(&b[body..body + 16]);
        } else if id == b"data" {
            data = Some(len.min(b.len().saturating_sub(body)));
        }
        at = body.saturating_add(len + (len & 1));
    }
    let (fmt, data) = (fmt.ok_or_else(bad)?, data.ok_or_else(bad)?);
    let u16_at = |i: usize| u16::from_le_bytes([fmt[i], fmt[i + 1]]);
    let rate = u32::from_le_bytes([fmt[4], fmt[5], fmt[6], fmt[7]]);
    if u16_at(0) != 1 || u16_at(2) != 1 || rate != RATE || u16_at(14) != 16 {
        return Err(Error::invalid("Recordings must be 16 kHz mono 16-bit WAV.").recovery("Record it again."));
    }
    let seconds = data as f64 / (RATE as f64 * 2.0);
    if seconds > LONGEST + 1.0 {
        return Err(Error::invalid("That recording is longer than two minutes.")
            .recovery("Say it in shorter parts, or type it."));
    }
    if seconds < 0.2 {
        return Err(Error::invalid("Nothing was recorded.").recovery("Speak a little longer."));
    }
    Ok(seconds)
}

/// A folder only this engine reads, for one recording while it is written down.
fn private_dir(k: &Kernel) -> Result<tempfile::TempDir> {
    let tmp = k.home().dir("voice/tmp")?;
    // A recording left behind by a crash is deleted the next time anyone speaks.
    if let Ok(list) = std::fs::read_dir(&tmp) {
        for e in list.flatten() {
            let old = e.metadata().and_then(|m| m.modified()).ok().and_then(|t| t.elapsed().ok());
            if old.is_some_and(|d| d.as_secs() > 600) {
                let _ = std::fs::remove_dir_all(e.path());
            }
        }
    }
    // Drop also runs when a pending transcription is cancelled or times out.
    let mut dir = tempfile::Builder::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        dir.permissions(std::fs::Permissions::from_mode(0o700));
    }
    Ok(dir.prefix("rec-").tempdir_in(tmp)?)
}

fn language(l: Option<&str>) -> Result<Option<&'static str>> {
    Ok(match l.map(str::trim) {
        None | Some("") | Some("auto") => None,
        Some(l) if l.starts_with("en") => Some("en"),
        Some(l) if l.starts_with("hi") => Some("hi"),
        Some(other) => {
            return Err(Error::invalid(format!("Chausar listens in English and Hindi, not \"{other}\".")));
        }
    })
}

async fn on_this_computer(c: &Ctx, wav: &Path, lang: Option<&str>, dir: &Path) -> Result<String> {
    let (program, model) = match stand_in(&c.k) {
        Some(p) => (p, "stand-in".to_string()),
        None => {
            let st = local_status(c)?;
            if let Some(m) = st.missing.first() {
                return Err(Error::missing("whisper", m.what.clone()).recovery(m.step.clone()));
            }
            let model = tools::installed(&c.k, "model:whisper-base")?.ok_or_else(|| {
                Error::missing("model:whisper-base", "The speech model is not on this computer yet.")
            })?;
            (
                tools::whisper_cli(&c.k)
                    .ok_or_else(|| Error::missing("whisper", "whisper.cpp is not installed."))?,
                model.to_string_lossy().into(),
            )
        }
    };
    let base = dir.join("words");
    let args = vec![
        "-m".to_string(),
        model,
        "-f".into(),
        wav.to_string_lossy().into(),
        "-l".into(),
        lang.unwrap_or("auto").into(),
        "-np".into(),
        "-otxt".into(),
        "-of".into(),
        base.to_string_lossy().into(),
    ];
    crate::media::run_for(&program.to_string_lossy(), &args, &c.cancel, std::time::Duration::from_secs(120))
        .await?;
    Ok(std::fs::read_to_string(base.with_extension("txt"))?)
}

async fn with_openai(c: &Ctx, ws: &str, bytes: Vec<u8>, lang: Option<&str>, seconds: f64) -> Result<String> {
    let p = provider_gen::provider("openai_images")?;
    let key = provider_gen::credential(&c.k, ws, &p)?.ok_or_else(|| {
        Error::new(Code::AuthRequired, "No OpenAI account is connected.").data(json!({"connector": "openai"}))
    })?;
    let base = provider_gen::base_url(&c.k, &p)?;
    let lang = lang.map(str::to_string);
    // The words come back here and nowhere else: the receipt keeps only that it happened.
    let words: Arc<Mutex<Option<String>>> = Arc::default();
    let got = words.clone();
    let summary = format!("Send {:.0} seconds of speech to OpenAI to be written down", seconds.ceil());
    c.external("voice.hear", &new_id("voice-hear"), &summary, json!({"seconds": seconds}), || async move {
        let mut form = reqwest::multipart::Form::new()
            .part(
                "file",
                reqwest::multipart::Part::bytes(bytes)
                    .file_name("speech.wav")
                    .mime_str("audio/wav")
                    .expect("mime"),
            )
            .text("model", "whisper-1")
            .text("response_format", "text");
        if let Some(l) = lang {
            form = form.text("language", l);
        }
        let r = provider_gen::adapters::http()
            .post(format!("{base}/v1/audio/transcriptions"))
            .bearer_auth(key.expose())
            .multipart(form)
            .send()
            .await;
        match r {
            Err(e) if e.is_connect() => {
                Dispatch::Rejected(Error::unavailable("OpenAI could not be reached.").detail(e))
            }
            Err(e) => Dispatch::Unknown(e.to_string()),
            Ok(r) if r.status().is_success() => {
                let text = r.text().await.unwrap_or_default();
                let chars = text.chars().count();
                *got.lock().expect("words") = Some(text);
                Dispatch::Confirmed(json!({"chars": chars}))
            }
            Ok(r) => Dispatch::Rejected(match r.status().as_u16() {
                401 | 403 => Error::new(Code::AuthRequired, "OpenAI refused the saved key.")
                    .data(json!({"connector": "openai"})),
                429 => Error::new(Code::RateLimited, "OpenAI is busy or the account hit its limit."),
                st => Error::invalid(format!("OpenAI would not write this down ({st}).")),
            }),
        }
    })
    .await?;
    words
        .lock()
        .expect("words")
        .take()
        .ok_or_else(|| Error::unavailable("OpenAI's answer was lost.").recovery("Say it again."))
}

/// Keep a recording the person asked to keep: the sound and its words in the engine's home.
fn keep(c: &Ctx, ws: &str, wav: &[u8], text: &str, seconds: f64) -> Result<String> {
    let id = new_id("rec");
    let dir = c.k.home().dir(&format!("voice/kept/{ws}"))?;
    let path = dir.join(format!("{id}.wav"));
    std::fs::write(&path, wav)?;
    std::fs::write(path.with_extension("json"), serde_json::to_vec(&json!({"text": text}))?)?;
    let by = match &c.actor {
        Actor::Person { device_id, .. } => format!("device:{device_id}"),
        _ => "owner".into(),
    };
    c.write(|tx| {
        tx.execute(
            "INSERT INTO voice_kept(id,workspace_id,by,path,seconds,created_at) VALUES(?,?,?,?,?,?)",
            params![id, ws, by, path.to_string_lossy(), seconds, tx.now],
        )?;
        Ok(())
    })?;
    Ok(id)
}

fn read_text(path: &str) -> String {
    std::fs::read(Path::new(path).with_extension("json"))
        .ok()
        .and_then(|b| serde_json::from_slice::<Value>(&b).ok())
        .and_then(|v| v["text"].as_str().map(str::to_string))
        .unwrap_or_default()
}
fn remove(tx: &Tx, id: &str, path: &str) -> Result<()> {
    let p = Path::new(path);
    let _ = std::fs::remove_file(p);
    let _ = std::fs::remove_file(p.with_extension("json"));
    tx.execute("DELETE FROM voice_kept WHERE id=?", [id])?;
    Ok(())
}

pub async fn hear(c: &Ctx, i: Hear) -> Result<SpeechText> {
    transcribe(c, i, status(c)?).await
}

async fn transcribe(c: &Ctx, i: Hear, st: VoiceStatus) -> Result<SpeechText> {
    if i.expected_listen.is_some_and(|v| v != st.listen) || i.expected_keep.is_some_and(|v| v != st.keep) {
        return Err(Error::conflict("Speech settings changed. Check them before recording again."));
    }
    let started = std::time::Instant::now();
    let ws = c.workspace()?.to_string();
    let wav = base64::engine::general_purpose::STANDARD
        .decode(i.audio.trim())
        .map_err(|_| Error::invalid("That recording could not be read.").recovery("Record it again."))?;
    let seconds = check_wav(&wav)?;
    let lang = language(i.language.as_deref())?;
    let text = match st.listen {
        Listen::ThisComputer => {
            // Asked before anything is written to disk, and again about what was heard.
            if st.ready && !st.hindi {
                tools::not_in_hindi(lang, "")?;
            }
            let dir = private_dir(&c.k)?;
            let path = dir.path().join("speech.wav");
            std::fs::write(&path, &wav)?;
            let out = on_this_computer(c, &path, lang, dir.path()).await?;
            if !st.hindi {
                tools::not_in_hindi(None, &out)?;
            }
            out
        }
        Listen::Openai => {
            // The workspace preference could have changed since the initial permission check.
            if !matches!(c.actor, Actor::Owner) {
                return Err(Error::new(Code::Denied, "Only the owner's own devices send speech to OpenAI.")
                    .recovery("Type instead."));
            }
            if let Some(m) = st.missing.first() {
                return Err(Error::new(Code::AuthRequired, m.what.clone())
                    .recovery(m.step.clone())
                    .data(json!({"connector": "openai"})));
            }
            with_openai(c, &ws, wav.clone(), lang, seconds).await?
        }
    };
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    // whisper writes these for silence and noise; they are not words anyone said.
    let text = if matches!(text.as_str(), "[BLANK_AUDIO]" | "[ Silence ]" | "(silence)" | "[MUSIC]") {
        String::new()
    } else {
        text
    };
    let kept_id = match st.keep && !text.is_empty() {
        true => Some(keep(c, &ws, &wav, &text, seconds)?),
        false => None,
    };
    Ok(SpeechText { text, listen: st.listen, seconds, ms: started.elapsed().as_millis() as u64, kept_id })
}

async fn facts(c: Ctx, v: Value) -> Facts {
    let ws = c.workspace().map(str::to_string).unwrap_or_default();
    let listen: Listen = setting(&c.k, &ws, "listen").ok().flatten().unwrap_or_default();
    if listen == Listen::ThisComputer {
        return Facts {
            summary: Some("Write down what was said, on this computer".into()),
            ..Default::default()
        };
    }
    let seconds = v["audio"].as_str().map(|a| (a.len() as f64 * 0.75 - 44.0).max(0.0) / (RATE as f64 * 2.0));
    Facts {
        effect: Some(Effect::Spend),
        amount: seconds.map(openai_cost),
        connector: Some("openai".into()),
        summary: Some("Send a recording to OpenAI to be written down".into()),
        ..Default::default()
    }
}

/// Voice in its own small module: its own table and forgetting, next to the speech tools it shares
/// with Content.
#[derive(Default)]
pub struct VoiceModule;

#[async_trait::async_trait]
impl Module for VoiceModule {
    /// Nothing here starts by itself: speech is written down only while someone speaks.
    fn waking(
        &self,
        _: &chausar_kernel::rusqlite::Connection,
        _: &str,
    ) -> chausar_kernel::Result<Option<Vec<chausar_kernel::hold::Waking>>> {
        Ok(Some(vec![]))
    }
    fn name(&self) -> &'static str {
        "voice"
    }
    fn migrations(&self) -> Vec<Migration> {
        vec![Migration {
            module: "voice",
            version: 1,
            sql: "CREATE TABLE voice_kept(id TEXT PRIMARY KEY, workspace_id TEXT NOT NULL, by TEXT NOT NULL, path TEXT NOT NULL, seconds REAL NOT NULL, created_at INTEGER NOT NULL) STRICT;",
        }]
    }
    fn forget(&self, tx: &Tx, f: &Forget) -> Result<Option<Vec<Kept>>> {
        let who = Who::new(f)?;
        let rows: Vec<(String, String, String)> = {
            let mut q = tx.prepare("SELECT id, by, path FROM voice_kept WHERE workspace_id=?")?;
            q.query_map([&f.workspace_id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
                .collect::<rusqlite::Result<_>>()?
        };
        for (id, by, path) in rows {
            let spoke = by.strip_prefix("device:").is_some_and(|d| who.is(d));
            if spoke || who.is_in(&read_text(&path)) {
                remove(tx, &id, &path)?;
            }
        }
        Ok(Some(vec![]))
    }
    fn register(&self, s: &mut Setup) {
        decode::register(s);
        live::register(s);
        let o = &mut s.ops;
        o.add(
            Op::read("voice.status", "Whether speaking to Chausar is ready")
                .describe(
                    "Where speech is written down, whether it can be now, and the step that makes it ready.",
                )
                .ui_only()
                .for_team(),
            |c: Ctx, _: chausar_kernel::Empty| async move { status(&c) },
        );
        o.add(
            Op::read("voice.local_status", "Check on-device transcription").ui_only().for_team(),
            |c: Ctx, _: chausar_kernel::Empty| async move { local_status(&c) },
        );
        o.add(
            Op::write("voice.hear_local", "Transcribe on this computer without saving audio")
                .ui_only()
                .for_team()
                .timeout(150),
            |c: Ctx, i: Hear| async move { transcribe(&c, i, local_status(&c)?).await },
        );
        o.add(
            Op::write("voice.setup", "Choose how speech is written down").describe("Where speech becomes text (this computer, or a connected OpenAI account after agreeing that the voice leaves the computer), and whether recordings are kept.").ui_only(),
            |c: Ctx, i: VoiceSetup| async move {
                let ws = c.workspace()?.to_string();
                if i.listen == Some(Listen::Openai) && !i.agree_outside {
                    return Err(Error::new(Code::InvalidInput, LEAVES).recovery("Agree to this to use OpenAI, or keep writing down speech on this computer.").data(json!({"need": "agreement"})));
                }
                c.write(|tx| {
                    if let Some(l) = i.listen {
                        chausar_kernel::base::set_setting(tx, &key(&ws, "listen"), &json!(l))?;
                    }
                    if let Some(k) = i.keep {
                        chausar_kernel::base::set_setting(tx, &key(&ws, "keep"), &json!(k))?;
                    }
                    Ok(())
                })?;
                status(&c)
            },
        );
        o.add(
            Op::write("voice.hear", "Write down what was said")
                .describe("Turn a short recording into text. It is deleted as soon as it is text unless recordings are kept.")
                .ui_only()
                .for_team()
                .timeout(150)
                .facts_in(facts)
                .ready(|c: Ctx, _: Value| async move {
                    let ws = c.workspace()?.to_string();
                    let listen: Listen = setting(&c.k, &ws, "listen")?.unwrap_or_default();
                    if listen == Listen::Openai && !matches!(c.actor, Actor::Owner) {
                        return Err(Error::new(Code::Denied, "Only the owner's own devices send speech to OpenAI.").recovery("Type instead."));
                    }
                    Ok(())
                }),
            |c: Ctx, i: Hear| async move { hear(&c, i).await },
        );
        o.add(
            Op::read("voice.recordings", "Kept recordings").describe("Recordings kept after they were written down, newest first.").ui_only(),
            |c: Ctx, _: chausar_kernel::Empty| async move {
                let ws = c.workspace()?.to_string();
                let rows: Vec<(String, f64, String, i64)> = c.read(|db| {
                    let mut q = db.prepare("SELECT id, seconds, path, created_at FROM voice_kept WHERE workspace_id=? ORDER BY created_at DESC, id DESC")?;
                    Ok(q.query_map([&ws], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?.collect::<rusqlite::Result<_>>()?)
                })?;
                Ok(rows.into_iter().map(|(id, seconds, path, created_at)| KeptRecording { id, seconds, text: read_text(&path), created_at }).collect::<Vec<_>>())
            },
        );
        o.add(
            Op::new(Effect::Delete, "voice.recordings_remove", "Delete kept recordings")
                .describe("Delete kept recordings for good, all of them unless ids are given.")
                .ui_only(),
            |c: Ctx, i: RemoveRecordings| async move {
                let ws = c.workspace()?.to_string();
                c.write(|tx| {
                    let rows: Vec<(String, String)> = {
                        let mut q = tx.prepare("SELECT id, path FROM voice_kept WHERE workspace_id=?")?;
                        q.query_map([&ws], |r| Ok((r.get(0)?, r.get(1)?)))?
                            .collect::<rusqlite::Result<_>>()?
                    };
                    let mut n = 0u32;
                    for (id, path) in rows {
                        if i.ids.as_ref().is_none_or(|ids| ids.contains(&id)) {
                            remove(tx, &id, &path)?;
                            n += 1;
                        }
                    }
                    Ok(json!({"removed": n}))
                })
            },
        );
    }
}

/// Whether a kept recording is still on record. For tests.
pub fn kept_path(k: &Kernel, id: &str) -> Result<Option<String>> {
    k.db()
        .read(|c| Ok(c.query_row("SELECT path FROM voice_kept WHERE id=?", [id], |r| r.get(0)).optional()?))
}

#[cfg(test)]
mod tests {
    use super::*;

    pub fn wav(seconds: f64) -> Vec<u8> {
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
        b.resize(b.len() + n as usize * 2, 0);
        b
    }

    #[test]
    fn only_short_plain_recordings() {
        assert!((check_wav(&wav(2.0)).unwrap() - 2.0).abs() < 0.01);
        assert!(check_wav(&wav(0.1)).is_err());
        assert!(check_wav(&wav(125.0)).is_err());
        assert!(check_wav(b"RIFF....WAVEjunk").is_err());
        let mut stereo = wav(1.0);
        stereo[22] = 2;
        assert!(check_wav(&stereo).is_err());
        let mut fast = wav(1.0);
        fast[24..28].copy_from_slice(&44_100u32.to_le_bytes());
        assert!(check_wav(&fast).is_err());
    }

    #[test]
    fn english_and_hindi() {
        assert_eq!(language(Some("hi-IN")).unwrap(), Some("hi"));
        assert_eq!(language(Some("en")).unwrap(), Some("en"));
        assert_eq!(language(None).unwrap(), None);
        assert!(language(Some("fr")).is_err());
    }
}
