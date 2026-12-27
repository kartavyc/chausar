//! Provider adapters. Request and response shapes follow each provider's official documentation as
//! read on 2026-12-16 (see docs/verification/content/README.md); tests run them against local
//! fixture servers. None has been run against a real account from this repository.

use super::{GenKind, GenRequest, Output, Poll, Submitted};
use base64::Engine as _;
use chausar_kernel::{Code, Error, Result, Secret};
use serde_json::{Value, json};

/// For requests that carry the provider's key: redirected only within the same site, and never
/// onto plain http elsewhere (`chausar_net::secret`).
pub fn http() -> reqwest::Client {
    reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(120))
        .redirect(chausar_net::secret::redirects())
        .build()
        .expect("http client")
}

fn b64(s: &str) -> Result<Vec<u8>> {
    base64::engine::general_purpose::STANDARD
        .decode(s)
        .map_err(|e| Error::internal(format!("provider sent bad base64: {e}")))
}
fn data_url(mime: &str, bytes: &[u8]) -> String {
    format!("data:{mime};base64,{}", base64::engine::general_purpose::STANDARD.encode(bytes))
}

/// Turn an HTTP answer into JSON, or an error people can act on.
async fn answer(r: reqwest::Result<reqwest::Response>, connector: &str) -> Result<Value> {
    let r = r.map_err(|e| Error::new(Code::Unavailable, "The provider did not answer.").detail(e))?;
    let status = r.status();
    let text = r.text().await.unwrap_or_default();
    match status.as_u16() {
        200..=299 => serde_json::from_str(&text)
            .map_err(|e| Error::new(Code::Uncertain,"The provider returned an unreadable answer. Check the original account before ordering again.").detail(e)),
        401 | 403 => Err(Error::new(Code::AuthRequired, "The provider refused the saved key.")
            .recovery("Connect the account again with a working key.")
            .data(json!({"connector": connector}))),
        402 => Err(Error::new(Code::BudgetExceeded, "The provider account has no credit left.")
            .recovery("Add credit with the provider, then try again.")),
        429 => Err(Error::new(Code::RateLimited, "The provider is busy or the account hit its limit.")),
        400 | 404 | 422 => Err(Error::invalid("The provider would not accept this request.")
            .detail(status)),
        _ => Err(Error::unavailable(format!("The provider had a problem ({status}).")).detail(status)),
    }
}

/// OpenAI-style image API (`/v1/images/generations`, `/v1/images/edits`). Returns base64.
pub async fn openai_images(base: &str, key: &Secret, r: &GenRequest) -> Result<Submitted> {
    let c = http();
    let model = r.model.clone().unwrap_or_else(|| "gpt-image-2".into());
    let size = match r.aspect.as_deref() {
        Some("16:9") | Some("3:2") | Some("4:3") => "1536x1024",
        Some("9:16") | Some("2:3") | Some("3:4") | Some("4:5") => "1024x1536",
        Some(_) => "1024x1024",
        None => "auto",
    };
    let v = if r.refs.is_empty() {
        answer(
            c.post(format!("{base}/v1/images/generations"))
                .bearer_auth(key.expose())
                .json(&json!({"model": model, "prompt": r.prompt, "n": r.count, "size": size}))
                .send()
                .await,
            "openai",
        )
        .await?
    } else {
        let images: Vec<Value> = r.refs.iter().map(|(m, b)| json!({"image_url": data_url(m, b)})).collect();
        answer(
            c.post(format!("{base}/v1/images/edits")).bearer_auth(key.expose()).json(&json!({"model": model, "prompt": r.prompt, "n": r.count, "size": size, "images": images})).send().await,
            "openai",
        )
        .await?
    };
    let outs = v
        .get("data")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|d| d.get("b64_json").and_then(Value::as_str))
        .map(|s| Ok(Output::Bytes { mime: "image/png".into(), bytes: b64(s)? }))
        .collect::<Result<Vec<_>>>()?;
    if outs.is_empty() {
        return Err(Error::internal("openai returned no images"));
    }
    Ok(Submitted::Done(outs, super::spend::reported(&v)))
}

/// Gemini `generateContent` with image output.
pub async fn gemini_images(base: &str, key: &Secret, r: &GenRequest) -> Result<Submitted> {
    let model = r.model.clone().unwrap_or_else(|| "gemini-3.1-flash-image".into());
    let mut parts = vec![json!({"text": r.prompt})];
    for (m, b) in &r.refs {
        parts.push(json!({"inlineData": {"mimeType": m, "data": base64::engine::general_purpose::STANDARD.encode(b)}}));
    }
    let mut config = json!({"responseModalities": ["TEXT", "IMAGE"]});
    if let Some(a) = &r.aspect {
        config["imageConfig"] = json!({"aspectRatio": a});
    }
    let v = answer(
        http()
            .post(format!("{base}/v1beta/models/{model}:generateContent"))
            .header("x-goog-api-key", key.expose())
            .json(&json!({"contents": [{"parts": parts}], "generationConfig": config}))
            .send()
            .await,
        "gemini",
    )
    .await?;
    let mut outs = Vec::new();
    for c in v.get("candidates").and_then(Value::as_array).into_iter().flatten() {
        for p in c.pointer("/content/parts").and_then(Value::as_array).into_iter().flatten() {
            if let Some(d) = p.get("inlineData").or_else(|| p.get("inline_data")) {
                let mime = d
                    .get("mimeType")
                    .or_else(|| d.get("mime_type"))
                    .and_then(Value::as_str)
                    .unwrap_or("image/png");
                outs.push(Output::Bytes {
                    mime: mime.into(),
                    bytes: b64(d.get("data").and_then(Value::as_str).unwrap_or_default())?,
                });
            }
        }
    }
    if outs.is_empty() {
        return Err(Error::invalid("Gemini answered without a picture. It may have refused the prompt.")
            .detail(v.to_string()));
    }
    Ok(Submitted::Done(outs, super::spend::reported(&v)))
}

/// Queue providers: Higgsfield, fal and Replicate share submit, poll, fetch.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Queue {
    Higgsfield,
    Fal,
    Replicate,
}
impl Queue {
    fn auth(self, rb: reqwest::RequestBuilder, key: &Secret) -> reqwest::RequestBuilder {
        match self {
            Queue::Higgsfield | Queue::Fal => rb.header("Authorization", format!("Key {}", key.expose())),
            Queue::Replicate => rb.bearer_auth(key.expose()),
        }
    }
    fn name(self) -> &'static str {
        match self {
            Queue::Higgsfield => "higgsfield",
            Queue::Fal => "fal",
            Queue::Replicate => "replicate",
        }
    }
}

pub fn default_model(q: Queue, kind: GenKind) -> &'static str {
    match (q, kind) {
        (Queue::Higgsfield, GenKind::Video) => "kling-video/v2.6/pro/image-to-video",
        (Queue::Higgsfield, _) => "higgsfield-ai/soul/standard",
        (Queue::Fal, GenKind::Video) => "fal-ai/kling-video/v2.6/pro/image-to-video",
        (Queue::Fal, _) => "fal-ai/flux/schnell",
        (Queue::Replicate, _) => "black-forest-labs/flux-schnell",
    }
}

pub async fn queue_submit(
    q: Queue,
    base: &str,
    key: &Secret,
    r: &GenRequest,
    idempotency: &str,
) -> Result<Submitted> {
    let model = r.model.clone().unwrap_or_else(|| default_model(q, r.kind).into());
    let image_url = r.ref_urls.first().cloned().or_else(|| r.refs.first().map(|(m, b)| data_url(m, b)));
    let mut input = json!({"prompt": r.prompt});
    if let Some(a) = &r.aspect {
        input["aspect_ratio"] = json!(a);
    }
    if r.kind == GenKind::Video {
        input["duration"] = json!(r.seconds.unwrap_or(5));
        if q == Queue::Higgsfield {
            input["sound"] = json!("off");
        }
    }
    if let Some(u) = image_url {
        input[if q == Queue::Higgsfield && r.kind != GenKind::Video {
            "image_reference_url"
        } else {
            "image_url"
        }] = json!(u);
    }
    let (url, body) = match q {
        Queue::Replicate => (format!("{base}/v1/models/{model}/predictions"), json!({"input": input})),
        _ => (format!("{base}/{model}"), input),
    };
    let rb = q.auth(http().post(url), key).header("Idempotency-Key", idempotency).json(&body);
    let v = answer(rb.send().await, q.name()).await?;
    let id = v
        .get("request_id")
        .or_else(|| v.get("id"))
        .and_then(Value::as_str)
        .filter(|id| !id.is_empty() && id.len()<=512 && id.chars().all(|c|c.is_ascii_alphanumeric() || "_-.".contains(c)) && *id!="." && *id!="..")
        .ok_or_else(|| Error::new(Code::Uncertain,"The provider did not return a job reference. Check the original account before ordering again."))?;
    // Receipts may be reviewed later. Never retain a signed query, fragment or user info.
    // Keep an unusable address distinct from an absent one so polling does not guess a fallback.
    let plain = |v: &Value| {
        v.as_str()
            .and_then(|s| reqwest::Url::parse(s).ok())
            .filter(|url| {
                url.username().is_empty()
                    && url.password().is_none()
                    && url.query().is_none()
                    && url.fragment().is_none()
            })
            .map(|url| url.to_string())
            .unwrap_or_default()
    };
    let status_url =
        v.get("status_url").or_else(|| v.pointer("/urls/get")).filter(|v| !v.is_null()).map(plain);
    let result_url = v.get("response_url").filter(|v| !v.is_null()).map(plain);
    Ok(Submitted::Queued { job_id: id.into(), status_url, result_url })
}

pub async fn queue_poll(
    q: Queue,
    base: &str,
    key: &Secret,
    job_id: &str,
    status_url: Option<&str>,
    result_url: Option<&str>,
) -> Result<Poll> {
    let status_url = status_url.map(str::to_string).unwrap_or_else(|| match q {
        Queue::Replicate => format!("{base}/v1/predictions/{job_id}"),
        Queue::Higgsfield => format!("{base}/requests/{job_id}/status"),
        Queue::Fal => format!("{base}/requests/{job_id}/status"),
    });
    // Never send a key to another account or site named by a response. Both the
    // status and any separate result endpoint must refer to the accepted job.
    let original = reqwest::Url::parse(base).ok();
    for endpoint in std::iter::once(status_url.as_str()).chain(result_url) {
        if !reqwest::Url::parse(endpoint).is_ok_and(|url| {
            original.as_ref().is_some_and(|base| base.origin() == url.origin())
                && url.username().is_empty()
                && url.password().is_none()
                && url.path_segments().is_some_and(|mut segments| segments.any(|s| s == job_id))
        }) {
            return Err(Error::conflict(
                "The provider returned a different job address. Check the original account.",
            ));
        }
    }
    chausar_net::secret::may_carry_text(&status_url)?;
    let v = answer(q.auth(http().get(&status_url), key).send().await, q.name()).await?;
    if v.get("request_id").or_else(|| v.get("id")).and_then(Value::as_str).is_some_and(|id| id != job_id) {
        return Err(Error::conflict(
            "The provider returned a different job reference. Check the original account.",
        ));
    }
    let status = v.get("status").and_then(Value::as_str).unwrap_or("").to_ascii_lowercase();
    let amount = super::spend::reported(&v);
    match status.as_str() {
        "completed" | "succeeded" => {}
        "failed" | "canceled" | "cancelled" | "nsfw" | "error" => {
            return Ok(Poll::Failed(
                "The provider stopped this generation. Check the original account for details.".into(),
                amount,
            ));
        }
        _ => return Ok(Poll::Pending),
    }
    // fal keeps the result at a separate address; the others put it in the status answer.
    let result = match (q, result_url) {
        (Queue::Fal, Some(u)) => {
            chausar_net::secret::may_carry_text(u)?;
            answer(q.auth(http().get(u), key).send().await, q.name()).await?
        }
        (Queue::Fal, None) => {
            answer(q.auth(http().get(format!("{base}/requests/{job_id}")), key).send().await, q.name())
                .await?
        }
        _ => v,
    };
    let amount = super::spend::reported(&result).or(amount);
    let mut urls = Vec::new();
    collect_urls(result.get("output").unwrap_or(&result), &mut urls);
    if urls.is_empty() {
        return Ok(Poll::Failed("The provider finished but sent nothing back.".into(), amount));
    }
    if q == Queue::Replicate
        && urls.iter().any(|s| {
            !reqwest::Url::parse(s).is_ok_and(|url| {
                original.as_ref().is_some_and(|base| base.origin() == url.origin())
                    || (url.scheme() == "https"
                        && url
                            .host_str()
                            .is_some_and(|h| h == "replicate.delivery" || h.ends_with(".replicate.delivery")))
            })
        })
    {
        return Err(Error::conflict("The result address does not belong to the original provider."));
    }
    Ok(Poll::Done(
        urls.into_iter().map(|u| Output::Url { url: u, auth: q == Queue::Replicate }).collect(),
        amount,
    ))
}
fn collect_urls(v: &Value, out: &mut Vec<String>) {
    match v {
        Value::String(s) if s.starts_with("http") => out.push(s.clone()),
        Value::Array(a) => a.iter().for_each(|x| collect_urls(x, out)),
        Value::Object(m) => {
            for k in ["images", "image", "video", "videos", "audio", "audios", "url", "output"] {
                if let Some(x) = m.get(k) {
                    collect_urls(x, out);
                }
            }
        }
        _ => {}
    }
}

/// Fetch a result file. Replicate's file addresses need the key.
pub async fn fetch(url: &str, key: Option<&Secret>) -> Result<(String, Vec<u8>)> {
    let rb = match key {
        Some(k) => {
            chausar_net::secret::may_carry_text(url)?;
            http().get(url).bearer_auth(k.expose())
        }
        None => reqwest::Client::builder()
            .timeout(std::time::Duration::from_secs(120))
            .build()
            .map_err(Error::internal)?
            .get(url),
    };
    let r = rb.send().await.map_err(|e| Error::unavailable("Could not download the result.").detail(e))?;
    if !r.status().is_success() {
        return Err(Error::unavailable(format!("The result could not be downloaded ({}).", r.status())));
    }
    let mime = r
        .headers()
        .get("content-type")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("application/octet-stream")
        .split(';')
        .next()
        .unwrap_or("")
        .to_string();
    Ok((mime, r.bytes().await.map_err(|e| Error::unavailable("The download stopped.").detail(e))?.to_vec()))
}

/// ElevenLabs-style text to speech. Returns MP3 bytes.
pub async fn eleven_speech(base: &str, key: &Secret, r: &GenRequest) -> Result<Submitted> {
    let voice = r.voice.clone().ok_or_else(|| {
        Error::invalid("Choose a voice for ElevenLabs.").recovery("Pass voice as an ElevenLabs voice id.")
    })?;
    let model = r.model.clone().unwrap_or_else(|| "eleven_multilingual_v2".into());
    let resp = http()
        .post(format!("{base}/v1/text-to-speech/{voice}?output_format=mp3_44100_128"))
        .header("xi-api-key", key.expose())
        .json(&json!({"text": r.prompt, "model_id": model}))
        .send()
        .await
        .map_err(|e| Error::new(Code::Unavailable, "ElevenLabs did not answer.").detail(e))?;
    if !resp.status().is_success() {
        let st = resp.status();
        return Err(match st.as_u16() {
            401 | 403 => Error::new(Code::AuthRequired, "ElevenLabs refused the saved key.")
                .data(json!({"connector": "elevenlabs"})),
            429 => Error::new(Code::RateLimited, "ElevenLabs is busy or the plan limit is reached."),
            _ => Error::invalid(format!("ElevenLabs would not make this speech ({st})."))
                .detail(resp.text().await.unwrap_or_default()),
        });
    }
    let amount = super::spend::header(resp.headers());
    Ok(Submitted::Done(
        vec![Output::Bytes {
            mime: "audio/mpeg".into(),
            bytes: resp
                .bytes()
                .await
                .map_err(|e| Error::unavailable("The audio stopped downloading.").detail(e))?
                .to_vec(),
        }],
        amount,
    ))
}

/// macOS's built-in voice: free, offline, no account.
pub async fn system_speech(
    r: &GenRequest,
    work: &std::path::Path,
    ffmpeg: Option<&str>,
    cancel: &tokio_util::sync::CancellationToken,
) -> Result<Submitted> {
    let say = crate::tools::system_speech().ok_or_else(|| {
        Error::missing("system_speech", "This computer has no built-in voice Chausar can use.")
    })?;
    let aiff = work.join("speech.aiff");
    let mut args = vec!["-o".to_string(), aiff.to_string_lossy().into()];
    if let Some(v) = &r.voice {
        args.extend(["-v".into(), v.clone()]);
    }
    args.extend(["--".into(), r.prompt.clone()]);
    crate::media::run(&say.to_string_lossy(), &args, cancel).await?;
    // AIFF plays everywhere Chausar runs FFmpeg; convert to AAC when it can for smaller files.
    if let Some(ff) = ffmpeg {
        let m4a = work.join("speech.m4a");
        crate::media::run(
            ff,
            &[
                "-hide_banner",
                "-nostdin",
                "-y",
                "-i",
                &aiff.to_string_lossy(),
                "-c:a",
                "aac",
                "-b:a",
                "128k",
                &m4a.to_string_lossy(),
            ]
            .map(String::from),
            cancel,
        )
        .await?;
        return Ok(Submitted::Done(
            vec![Output::Bytes { mime: "audio/mp4".into(), bytes: std::fs::read(&m4a)? }],
            None,
        ));
    }
    Ok(Submitted::Done(vec![Output::Bytes { mime: "audio/aiff".into(), bytes: std::fs::read(&aiff)? }], None))
}
