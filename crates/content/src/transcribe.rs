//! Automatic captions: speech to timed text on this computer with whisper.cpp (after the owner
//! installs it and agrees to the model download), or through a connected OpenAI-style provider.

use crate::assets::{self, AssetKind};
use crate::generation as provider_gen;
use crate::pin;
use crate::projects::{self, ProjectKind, ProjectSave};
use crate::store;
use crate::tools;
use crate::video::captions::{self, Captions, Cue};
use crate::video::timeline::Timeline;
use chausar_kernel::{Code, Ctx, Dispatch, Effect, Error, Facts, Money, Op, Result, Setup};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Engine {
    /// whisper.cpp on this computer. Free; needs it installed.
    #[default]
    Local,
    /// A connected OpenAI account. Paid per minute.
    Openai,
}

#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
pub struct TranscribeInput {
    /// An audio or video asset.
    pub asset_id: String,
    /// Put the captions on this video project.
    pub project_id: Option<String>,
    #[serde(default)]
    pub engine: Engine,
    /// Such as `en` or `hi`. Detected when left out.
    pub language: Option<String>,
    /// Length in seconds, for the price. Filled from the asset when known.
    pub seconds: Option<f64>,
    #[serde(default)]
    pub confirm_cost: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Transcript {
    pub cues: Vec<Cue>,
    pub engine: Engine,
    /// Set when nothing was sent: the price to agree to first.
    pub needs_confirmation: bool,
    pub cost: Option<Money>,
    pub project: Option<projects::Project>,
}

/// whisper-1 is $0.006 a minute (OpenAI pricing page, 2026-12-16), billed by the second here.
pub fn openai_cost(seconds: f64) -> Money {
    let cents = ((seconds.max(1.0) / 60.0) * 0.6).ceil() as i64;
    Money { minor: cents.max(1), currency: "USD".into() }
}

/// The price, and a hash of the exact audio file and settings. The input only points at an asset, and
/// what leaves is its sound, so the hash is of the file as it is on disk now.
async fn facts(c: Ctx, v: Value) -> Facts {
    let Ok(i) = serde_json::from_value::<TranscribeInput>(v) else { return Facts::default() };
    if i.engine != Engine::Openai {
        return Facts::default();
    }
    let asset = match c.workspace() {
        Ok(ws) => assets::looked_at(&c, ws, &i.asset_id).await.ok(),
        Err(_) => None,
    };
    // The same length the run will bill: the one given, else the asset's own.
    let seconds = asset.as_ref().and_then(|a| a.duration_ms).map(|d| d as f64 / 1000.0).or(i.seconds);
    let file = pin::asset_file(&c, &i.asset_id).await;
    let parts = vec![
        "engine=openai".to_string(),
        format!("file={file}"),
        format!("language={}", i.language.clone().unwrap_or_default()),
        format!("seconds={}", seconds.map(|s| s.to_string()).unwrap_or_default()),
        format!("project={}", i.project_id.clone().unwrap_or_default()),
    ];
    Facts {
        amount: seconds.map(openai_cost),
        connector: Some("openai".into()),
        content: Some(pin::digest(&parts)),
        summary: Some(format!(
            "Send the audio of {} to OpenAI for captions",
            asset.map(|a| a.name).unwrap_or_else(|| "a file".into())
        )),
        effect: i.confirm_cost.then_some(Effect::Spend),
        ..Default::default()
    }
}

/// Mono 16 kHz audio, which both engines take.
async fn extract(c: &Ctx, src: &std::path::Path, out: &std::path::Path, codec: &[&str]) -> Result<()> {
    let ff = tools::need_ffmpeg(&c.k)?;
    let mut args: Vec<String> = ["-hide_banner", "-nostdin", "-y", "-i"].map(String::from).to_vec();
    args.push(src.to_string_lossy().into());
    args.extend(["-vn", "-ac", "1", "-ar", "16000"].map(String::from));
    args.extend(codec.iter().map(|s| s.to_string()));
    args.push(out.to_string_lossy().into());
    crate::media::run(&ff.path, &args, &c.cancel).await.map(|_| ())
}

async fn local(
    c: &Ctx,
    src: &std::path::Path,
    language: Option<&str>,
    dir: &std::path::Path,
) -> Result<Vec<Cue>> {
    let cli = tools::whisper_cli(&c.k).ok_or_else(|| {
        Error::missing("whisper", "Captions on this computer need whisper.cpp, which is not installed.").recovery("Install whisper.cpp (MIT licence) so whisper-cli is on the PATH, or use a connected OpenAI account.")
    })?;
    let model = tools::installed(&c.k, "model:whisper-base")?.ok_or_else(|| {
        Error::missing("model:whisper-base", "The speech model is not on this computer yet.").recovery("Agree to download it with content.tool_install, or add a copy you trust with content.tool_add_file.")
    })?;
    tools::not_in_hindi(language, "")?;
    let wav = dir.join("speech.wav");
    extract(c, src, &wav, &["-c:a", "pcm_s16le"]).await?;
    let base = dir.join("speech");
    let mut args = vec![
        "-m".to_string(),
        model.to_string_lossy().into(),
        "-f".into(),
        wav.to_string_lossy().into(),
        "-osrt".into(),
        "-of".into(),
        base.to_string_lossy().into(),
    ];
    args.extend(["-l".to_string(), language.unwrap_or("auto").to_string()]);
    crate::media::run(&cli.to_string_lossy(), &args, &c.cancel).await?;
    let srt = std::fs::read_to_string(base.with_extension("srt"))?;
    tools::not_in_hindi(None, &srt)?;
    captions::parse(&srt)
}

async fn openai(
    c: &Ctx,
    ws: &str,
    asset: &assets::Asset,
    src: &std::path::Path,
    language: Option<&str>,
    dir: &std::path::Path,
) -> Result<Vec<Cue>> {
    let p = provider_gen::provider("openai_images")?;
    let key = provider_gen::credential(&c.k, ws, &p)?
        .ok_or_else(|| provider_gen::not_connected(provider_gen::GenKind::Image, Some(&p)))?;
    let base = provider_gen::base_url(&c.k, &p)?;
    let m4a = dir.join("speech.m4a");
    extract(c, src, &m4a, &["-c:a", "aac", "-b:a", "48k"]).await?;
    let bytes = std::fs::read(&m4a)?;
    if bytes.len() > 25 * 1024 * 1024 {
        return Err(Error::invalid("That recording is too long to send in one piece (over 25 MB of audio).")
            .recovery("Split the video and caption each part."));
    }
    let lang = language.map(str::to_string);
    let summary = format!("Captions for {} by OpenAI", asset.name);
    let receipt = c
        .external(
            "content.transcribe",
            &format!("content-transcribe:{}:openai:{}", asset.sha256, lang.clone().unwrap_or_default()),
            &summary,
            json!({"asset_id": asset.id, "engine": "openai"}),
            || async move {
                let mut form = reqwest::multipart::Form::new()
                    .part(
                        "file",
                        reqwest::multipart::Part::bytes(bytes)
                            .file_name("speech.m4a")
                            .mime_str("audio/mp4")
                            .expect("mime"),
                    )
                    .text("model", "whisper-1")
                    .text("response_format", "srt");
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
                        Dispatch::Confirmed(json!({"srt": r.text().await.unwrap_or_default()}))
                    }
                    Ok(r) => {
                        let st = r.status().as_u16();
                        let body = r.text().await.unwrap_or_default();
                        Dispatch::Rejected(match st {
                            401 | 403 => Error::new(Code::AuthRequired, "OpenAI refused the saved key.")
                                .data(json!({"connector": "openai"})),
                            429 => {
                                Error::new(Code::RateLimited, "OpenAI is busy or the account hit its limit.")
                            }
                            _ => {
                                Error::invalid(format!("OpenAI would not caption this ({st}).")).detail(body)
                            }
                        })
                    }
                }
            },
        )
        .await?;
    let srt =
        receipt.response.as_ref().and_then(|v| v.get("srt")).and_then(Value::as_str).unwrap_or_default();
    captions::parse(srt)
}

pub async fn transcribe(c: &Ctx, mut i: TranscribeInput) -> Result<Transcript> {
    let ws = c.workspace()?.to_string();
    let (asset, src) = assets::path(c, &i.asset_id)?;
    if !matches!(asset.kind, AssetKind::Audio | AssetKind::Video) {
        return Err(Error::invalid(format!("{} has no sound to caption.", asset.name)));
    }
    // The file's own length, when it is known, over the one given: the price is for what is sent.
    if let Some(d) = asset.duration_ms {
        i.seconds = Some(d as f64 / 1000.0);
    }
    if i.engine == Engine::Openai && !i.confirm_cost {
        return Ok(Transcript {
            cues: vec![],
            engine: i.engine,
            needs_confirmation: true,
            cost: i.seconds.map(openai_cost),
            project: None,
        });
    }
    let dir = store::work_dir(&c.k, &format!("transcribe-{}", chausar_kernel::new_id("t")))?;
    let cues = match i.engine {
        Engine::Local => local(c, &src, i.language.as_deref(), &dir).await,
        Engine::Openai => openai(c, &ws, &asset, &src, i.language.as_deref(), &dir).await,
    };
    let _ = std::fs::remove_dir_all(&dir);
    let cues = captions::rebalance(&cues?, 42);
    let project = match &i.project_id {
        Some(pid) => {
            let p = c.read(|db| projects::get(db, &ws, pid))?;
            if p.kind != ProjectKind::Video {
                return Err(Error::invalid("Captions go on video projects."));
            }
            let mut t = Timeline::parse(&p.body)?;
            let old = t.captions.take().unwrap_or_default();
            t.captions = Some(Captions {
                language: i.language.clone().or(old.language),
                cues: cues.clone(),
                style: old.style,
                burn_in: old.burn_in,
            });
            Some(c.write(|tx| {
                projects::save(
                    tx,
                    &ws,
                    ProjectSave {
                        id: Some(p.id.clone()),
                        kind: None,
                        title: None,
                        body: serde_json::to_value(&t)?,
                        version: None,
                        brand_id: None,
                        parent_id: None,
                        note: Some("Captions written from speech".into()),
                    },
                )
            })?)
        }
        None => None,
    };
    Ok(Transcript {
        cues,
        engine: i.engine,
        needs_confirmation: false,
        cost: (i.engine == Engine::Openai).then(|| i.seconds.map(openai_cost)).flatten(),
        project,
    })
}

pub fn register(s: &mut Setup) {
    s.ops.add(
        Op::write("content.transcribe", "Write captions from speech")
            .describe("Turn the speech in an audio or video file into timed captions, and optionally put them on a video. engine local uses whisper.cpp on this computer; engine openai sends the audio to a connected OpenAI account after you agree to the price.")
            .facts_in(facts)
            .shows_or(shown)
            .timeout(900),
        |c: Ctx, i: TranscribeInput| async move { transcribe(&c, i).await },
    );
}

/// What the owner reads before captions are written (docs/design/what-a-yes-covers.md): the file by
/// name, size and sha256, where its sound goes and at what price, and the captions it replaces.
async fn shown(c: Ctx, v: Value) -> Result<Vec<chausar_kernel::shown::Shown>> {
    use chausar_kernel::shown::Shown;
    let i: TranscribeInput = chausar_kernel::op::parse(v)?;
    let ws = c.workspace()?.to_string();
    let asset = assets::looked_at(&c, &ws, &i.asset_id).await?;
    if !matches!(asset.kind, AssetKind::Audio | AssetKind::Video) {
        return Err(Error::invalid(format!("{} has no sound to caption.", asset.name)));
    }
    let own = asset.duration_ms.map(|d| d as f64 / 1000.0);
    let size = chausar_kernel::shown::size(asset.size.max(0) as u64);
    let mut out = vec![Shown {
        digest: Some(asset.sha256.clone()),
        ..Shown::new("Recording", format!("{}, {size}", asset.name))
    }];
    match own {
        Some(s) => {
            out.push(Shown::new("Length", format!("{} seconds, as the recording itself says", s.round())))
        }
        None => out.push(Shown::new("Length", "Not known to Chausar")),
    }
    out.push(match &i.language {
        Some(l) => Shown::new("Language", l.clone()),
        None => Shown::new("Language", "Found from the speech"),
    });
    match i.engine {
        Engine::Local => {
            out.push(Shown::new("Done by", "This computer, with its own speech program. Nothing leaves it."));
            out.push(Shown::new("Price", "Free"));
        }
        Engine::Openai => {
            out.push(Shown::new(
                "Sent to",
                "OpenAI, with the connected account: the sound of the recording, as compressed audio. Not the picture.",
            ));
            match own.or(i.seconds) {
                Some(s) => out.push(Shown::money("Price", &openai_cost(s))),
                None => {
                    out.push(Shown::new("Price", "Not known, since the length of the recording is not known"))
                }
            }
            if let (Some(own), Some(said)) = (own, i.seconds)
                && (own - said).abs() >= 1.0
            {
                out.push(Shown::new(
                    "Length given",
                    format!("{} seconds were given, but the recording is {} seconds long. The price is for the recording.", said.round(), own.round()),
                ));
            }
        }
    }
    match &i.project_id {
        Some(pid) => {
            let p = c.read(|db| projects::get(db, &ws, pid))?;
            if p.kind != ProjectKind::Video {
                return Err(Error::invalid("Captions go on video projects."));
            }
            let had = Timeline::parse(&p.body).ok().and_then(|t| t.captions).map_or(0, |c| c.cues.len());
            out.push(Shown::new("Captions go on", p.title.clone()));
            if had > 0 {
                out.push(Shown::new("Replaces", format!("The {had} caption lines it has now")));
            }
        }
        None => out.push(Shown::new("Captions go on", "Nothing: they are given back to read")),
    }
    if i.engine == Engine::Openai && !i.confirm_cost {
        out.push(Shown::new(
            "After your yes",
            "Nothing is sent yet: the price is shown, and sending is asked again.",
        ));
    } else {
        out.push(Shown::new("After your yes", "The captions are written once from this recording."));
    }
    Ok(out)
}
