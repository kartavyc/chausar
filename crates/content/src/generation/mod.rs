//! Generation through real providers. Every paid call shows its cost first, carries
//! `Effect::Spend` with the amount when the price is known, runs inside a receipt so it is never
//! paid for twice, and saves the provider's job id so a restart resumes instead of resubmitting.

pub mod adapters;
mod draft;
mod options;
mod spend;
pub use options::GenerationOptions;
mod yes;

use crate::assets::{self, AssetKind, NewAsset};
use crate::rights::{Origin, Provenance, Rights};
use crate::{pin, store, tools};
use adapters::Queue;
use chausar_kernel::rusqlite::{self, OptionalExtension, params};
use chausar_kernel::{
    ById, Code, Ctx, Dispatch, Effect, Error, Facts, JobCtx, JobHandler, Kernel, Money, Ms, NewEvent, NewJob,
    Op, Outcome, Result, SECOND, Secret, Setup, json_col, new_id,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

chausar_kernel::machine! {
    /// One request to a generation provider.
    GenerationMachine: "content_generation" on "content_generations";
    states GenerationState {
        Queued = "queued" ("About to be sent."),
        Submitted = "submitted" ("The provider is working on it."),
        Done = "done" final ("Finished; results are in the library."),
        Failed = "failed" ("Did not work. Nothing more will be charged for it."),
        Uncertain = "uncertain" ("We cannot tell whether the provider received it. It will not be sent again until you check."),
        Cancelled = "cancelled" final ("Stopped on request."),
    }
    events GenerationEvent { Submit = "submit", Finish = "finish", Fail = "fail", LoseTrack = "lose_track", Retry = "retry", Cancel = "cancel" }
    Queued: Submit => Submitted, Finish => Done, Fail => Failed, LoseTrack => Uncertain, Cancel => Cancelled;
    Submitted: Finish => Done, Fail => Failed, Cancel => Cancelled;
    Uncertain: Retry => Queued, Fail => Failed;
    Failed: Retry => Queued;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum GenKind {
    #[default]
    Image,
    Video,
    /// Speech from text.
    Voice,
    /// A 3D model.
    #[serde(rename = "3d")]
    ThreeD,
}

#[derive(Debug, Clone, Default)]
pub struct GenRequest {
    pub kind: GenKind,
    pub prompt: String,
    pub model: Option<String>,
    pub refs: Vec<(String, Vec<u8>)>,
    /// Public addresses of references, for providers that only take URLs.
    pub ref_urls: Vec<String>,
    pub aspect: Option<String>,
    pub seconds: Option<u32>,
    pub voice: Option<String>,
    pub count: u32,
}

pub enum Output {
    Bytes { mime: String, bytes: Vec<u8> },
    Url { url: String, auth: bool },
}
pub enum Submitted {
    Done(Vec<Output>, Option<Money>),
    Queued { job_id: String, status_url: Option<String>, result_url: Option<String> },
}
pub enum Poll {
    Pending,
    Done(Vec<Output>, Option<Money>),
    Failed(String, Option<Money>),
}

/// A provider Chausar can generate with.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct Provider {
    pub id: &'static str,
    pub title: &'static str,
    pub kinds: Vec<GenKind>,
    /// Connector to connect with `connections.start`; none for local ones.
    pub connector: Option<&'static str>,
    /// What connecting it enables, in plain words.
    pub enables: &'static str,
    pub paid: bool,
    pub default_base: &'static str,
    pub cost_note: &'static str,
}

pub fn providers() -> Vec<Provider> {
    vec![
        Provider {
            id: "system_speech",
            title: "This Mac's voice",
            kinds: vec![GenKind::Voice],
            connector: None,
            enables: "Free voiceover from text, made on this computer.",
            paid: false,
            default_base: "",
            cost_note: "Free.",
        },
        Provider {
            id: "openai_images",
            title: "OpenAI images",
            kinds: vec![GenKind::Image],
            connector: Some("openai"),
            enables: "Pictures from a description, and edits of your photos from a description.",
            paid: true,
            default_base: "https://api.openai.com",
            cost_note: "Charged by tokens; the price per picture depends on size and quality.",
        },
        Provider {
            id: "gemini_images",
            title: "Google Gemini images",
            kinds: vec![GenKind::Image],
            connector: Some("gemini"),
            enables: "Pictures from a description, with your photos as references.",
            paid: true,
            default_base: "https://generativelanguage.googleapis.com",
            cost_note: "About $0.03 to $0.24 a picture by model and size (Google pricing, 2026-12-16).",
        },
        Provider {
            id: "higgsfield",
            title: "Higgsfield",
            kinds: vec![GenKind::Image, GenKind::Video],
            connector: Some("higgsfield"),
            enables: "Pictures and short videos from a photo and a description.",
            paid: true,
            default_base: "https://api.higgsfield.ai",
            cost_note: "Paid from your Higgsfield balance; per-model prices are not published.",
        },
        Provider {
            id: "fal",
            title: "fal",
            kinds: vec![GenKind::Image, GenKind::Video, GenKind::ThreeD],
            connector: Some("fal"),
            enables: "Pictures, short videos and 3D models from many open and commercial models.",
            paid: true,
            default_base: "https://queue.fal.run",
            cost_note: "Per picture, per megapixel or per video second, by model (fal pricing, 2026-12-16).",
        },
        Provider {
            id: "replicate",
            title: "Replicate",
            kinds: vec![GenKind::Image, GenKind::Video, GenKind::Voice, GenKind::ThreeD],
            connector: Some("replicate"),
            enables: "Pictures, videos, speech and 3D from models hosted on Replicate.",
            paid: true,
            default_base: "https://api.replicate.com",
            cost_note: "Per picture or per second of computer time, by model (Replicate pricing, 2026-12-16).",
        },
        Provider {
            id: "elevenlabs",
            title: "ElevenLabs",
            kinds: vec![GenKind::Voice],
            connector: Some("elevenlabs"),
            enables: "Natural voiceover in many languages and voices.",
            paid: true,
            default_base: "https://api.elevenlabs.io",
            cost_note: "About $0.08 per 1,000 characters for multilingual voices (ElevenLabs pricing, 2026-12-16).",
        },
    ]
}
pub fn provider(id: &str) -> Result<Provider> {
    providers().into_iter().find(|p| p.id == id).ok_or_else(|| {
        Error::invalid(format!("There is no provider called \"{id}\"."))
            .recovery("Use content.providers to see them.")
    })
}

/// Published prices, in millionths of a US dollar per unit, from the providers' pages on 2026-12-16.
fn list_price(provider: &str, model: &str) -> Option<(i64, &'static str)> {
    Some(match (provider, model) {
        ("gemini_images", "gemini-2.5-flash-image") => (39_000, "picture"),
        ("gemini_images", "gemini-3.1-flash-image") => (67_000, "picture"),
        ("gemini_images", "gemini-3.1-flash-lite-image") => (33_600, "picture"),
        ("gemini_images", "gemini-3-pro-image") => (134_000, "picture"),
        ("gemini_images", "gemini-nano-banana-3") => (33_600, "picture"),
        ("fal", "fal-ai/flux/schnell") => (3_000, "picture"),
        ("fal", "fal-ai/flux/dev") => (25_000, "picture"),
        ("fal", "fal-ai/nano-banana") => (39_800, "picture"),
        ("fal", "fal-ai/kling-video/v2.6/pro/image-to-video") => (70_000, "second"),
        ("replicate", "black-forest-labs/flux-schnell") => (3_000, "picture"),
        ("replicate", "black-forest-labs/flux-dev") => (25_000, "picture"),
        ("replicate", "black-forest-labs/flux-1.1-pro") => (40_000, "picture"),
        ("elevenlabs", "eleven_multilingual_v2") => (80, "character"),
        ("elevenlabs", "eleven_flash_v2_5") | ("elevenlabs", "eleven_turbo_v2_5") => (40, "character"),
        _ => return None,
    })
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Quote {
    pub provider: String,
    pub model: String,
    /// What it will cost, when the price is known. Rounded up to the cent.
    pub amount: Option<Money>,
    /// How the figure was worked out, or why there is none.
    pub basis: String,
    /// The figure comes from a published price list, not the provider's own bill.
    pub estimate: bool,
    pub paid: bool,
}

/// Pure, so policy can use it before the call runs.
pub fn quote(i: &GenerateInput) -> Result<Quote> {
    let p = provider(&pick_provider_id(i))?;
    p.check(i)?;
    let model = i.model.clone().unwrap_or_else(|| default_model(p.id, i.kind).into());
    if !p.paid {
        return Ok(Quote {
            provider: p.id.into(),
            model,
            amount: None,
            basis: "Free.".into(),
            estimate: false,
            paid: false,
        });
    }
    let count = i.count.unwrap_or(1).max(1) as i64;
    let Some((micros, unit)) = list_price(p.id, &model) else {
        return Ok(Quote {
            provider: p.id.into(),
            model,
            amount: None,
            basis: format!("{} The provider charges your account directly.", p.cost_note),
            estimate: true,
            paid: true,
        });
    };
    let units = match unit {
        "second" => i.seconds.unwrap_or(5).max(1) as i64 * count,
        "character" => i.prompt.chars().count() as i64,
        _ => count,
    };
    let cents = (micros * units + 9_999) / 10_000;
    Ok(Quote {
        provider: p.id.into(),
        model,
        amount: Some(Money::new(cents, "USD")?),
        basis: format!(
            "{units} {unit}{} at ${:.4} each, from the provider's published prices (2026-12-16).",
            if units == 1 { "" } else { "s" },
            micros as f64 / 1e6
        ),
        estimate: true,
        paid: true,
    })
}
fn default_model(provider: &str, kind: GenKind) -> &'static str {
    match provider {
        "openai_images" => "gpt-image-2",
        "gemini_images" => "gemini-3.1-flash-image",
        "higgsfield" => adapters::default_model(Queue::Higgsfield, kind),
        "fal" => adapters::default_model(Queue::Fal, kind),
        "replicate" => adapters::default_model(Queue::Replicate, kind),
        "elevenlabs" => "eleven_multilingual_v2",
        _ => "system",
    }
}
fn pick_provider_id(i: &GenerateInput) -> String {
    i.provider.clone().unwrap_or_else(|| match i.kind {
        GenKind::Voice => "system_speech".into(),
        _ => String::new(),
    })
}

#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
pub struct GenerateInput {
    pub kind: GenKind,
    /// What to make. For voice, the words to say.
    pub prompt: String,
    /// Library assets to use as references (pictures for image and video).
    #[serde(default)]
    pub refs: Vec<String>,
    /// A provider id from content.providers. Leave out to use the first connected one.
    pub provider: Option<String>,
    pub model: Option<String>,
    /// Such as `9:16` or `1:1`.
    pub aspect: Option<String>,
    /// Video length.
    pub seconds: Option<u32>,
    /// Voice name or id, for speech.
    pub voice: Option<String>,
    /// How many pictures. Default 1.
    pub count: Option<u32>,
    /// Name for the results in the library.
    pub name: Option<String>,
    /// Set after seeing the quote, to agree to pay.
    #[serde(default)]
    pub confirm_cost: bool,
    /// The quote viewed before confirming. A change requires a fresh decision.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expected_quote: Option<Quote>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Generation {
    pub id: String,
    pub kind: GenKind,
    pub provider: String,
    pub model: String,
    pub prompt: String,
    pub quote: Quote,
    /// An actual provider charge or an owner-entered amount, separate from the original estimate.
    pub charge: Option<spend::GenerationCharge>,
    pub state: GenerationState,
    /// The provider's own id for the work, kept so a restart checks on it instead of paying again.
    pub provider_job_id: Option<String>,
    pub receipt_id: Option<String>,
    pub asset_ids: Vec<String>,
    pub error: Option<String>,
    pub created_at: Ms,
    pub updated_at: Ms,
}
fn load(r: &rusqlite::Row) -> rusqlite::Result<Generation> {
    Ok(Generation {
        id: r.get("id")?,
        kind: chausar_kernel::enum_col(r, "kind")?,
        provider: r.get("provider")?,
        model: r.get("model")?,
        prompt: r.get("prompt")?,
        quote: json_col(r, "quote")?,
        charge: spend::load(r)?,
        state: chausar_kernel::enum_col(r, "state")?,
        provider_job_id: r.get("provider_job_id")?,
        receipt_id: r.get("receipt_id")?,
        asset_ids: json_col(r, "asset_ids")?,
        error: r.get("error")?,
        created_at: r.get("created_at")?,
        updated_at: r.get("updated_at")?,
    })
}
pub fn get(c: &rusqlite::Connection, ws: &str, id: &str) -> Result<Generation> {
    c.query_row("SELECT * FROM content_generations WHERE id=? AND workspace_id=?", params![id, ws], load)
        .optional()?
        .ok_or_else(|| Error::not_found("generation", id))
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct GenerateOutcome {
    /// Nothing was sent: look at the quote and call again with `confirm_cost: true` to go ahead.
    pub needs_confirmation: bool,
    pub quote: Quote,
    pub generation: Option<Generation>,
}

/// Where a provider lives: its public address, or one the owner set (a proxy or test server).
pub(crate) fn base_url(k: &Kernel, p: &Provider) -> Result<String> {
    let key = format!("content.provider.{}.base_url", p.id);
    let set: Option<String> = k.db().read(|c| {
        Ok(c.query_row("SELECT value FROM settings WHERE key=?", [&key], |r| r.get(0)).optional()?)
    })?;
    let base = set
        .and_then(|v| serde_json::from_str::<String>(&v).ok())
        .unwrap_or_else(|| p.default_base.to_string())
        .trim_end_matches('/')
        .to_string();
    // Asked each time a key is sent, so an address set after the key was saved is caught too.
    if p.connector.is_some() {
        chausar_net::secret::may_carry_text(&base)?;
    }
    Ok(base)
}
/// The connector's saved key. The connect module keeps one row per connection in `connections`
/// and its secrets in the vault as `connection:{connection_id}:{field}`; API-key connectors use
/// the field `token`.
pub(crate) fn credential(k: &Kernel, ws: &str, p: &Provider) -> Result<Option<Secret>> {
    let Some(connector) = p.connector else { return Ok(Some(Secret::new(""))) };
    let id: Option<String> = k.db().read(|c| {
        let has: bool = c.query_row("SELECT count(*) FROM sqlite_master WHERE type='table' AND name='connections'", [], |r| r.get::<_, i64>(0))? > 0;
        if !has {
            return Ok(None);
        }
        Ok(c.query_row(
            "SELECT id FROM connections WHERE workspace_id=? AND connector=? AND state IN ('ready','needs_attention') ORDER BY state='ready' DESC, coalesce(last_ok_at,0) DESC LIMIT 1",
            params![ws, connector],
            |r| r.get(0),
        )
        .optional()?)
    })?;
    match id {
        Some(id) => k.vault().get(&format!("connection:{id}:token")),
        None => Ok(None),
    }
}
pub fn connected(k: &Kernel, ws: &str, p: &Provider) -> bool {
    match p.id {
        "system_speech" => tools::system_speech().is_some(),
        _ => credential(k, ws, p).ok().flatten().is_some(),
    }
}
pub(crate) fn not_connected(kind: GenKind, wanted: Option<&Provider>) -> Error {
    let options: Vec<Value> = providers()
        .into_iter()
        .filter(|p| p.kinds.contains(&kind) && p.connector.is_some())
        .map(|p| json!({"provider": p.id, "connector": p.connector, "title": p.title, "enables": p.enables, "cost": p.cost_note}))
        .collect();
    let (msg, connector) = match wanted {
        Some(p) => (
            format!("{} is not connected. Connecting it enables: {}", p.title, p.enables.to_lowercase()),
            p.connector.map(str::to_string),
        ),
        None => (
            nothing_connected(kind),
            options.first().and_then(|o| o["connector"].as_str()).map(str::to_string),
        ),
    };
    Error::new(Code::AuthRequired, msg)
        .recovery("Connect one with connections.start, then try again. Everything else in Content works without an account.")
        .data(json!({"connector": connector, "options": options}))
}

/// What the owner agrees to, and what a later run must still find the same: the price, and a hash of
/// the exact prompt, the settings and the bytes of every reference picture. Nothing in it changes
/// with time, so the same request always gives the same hash.
async fn facts(c: Ctx, v: Value) -> Facts {
    let Ok(i) = serde_json::from_value::<GenerateInput>(v) else { return Facts::default() };
    let provider_id = match (&i.provider, i.kind) {
        (Some(p), _) => p.clone(),
        (None, GenKind::Voice) => "system_speech".to_string(),
        // Left out, the first connected provider makes it, so which one is part of what was agreed.
        (None, _) => c
            .workspace()
            .ok()
            .and_then(|ws| {
                providers().into_iter().find(|p| p.kinds.contains(&i.kind) && connected(&c.k, ws, p))
            })
            .map(|p| p.id.to_string())
            .unwrap_or_default(),
    };
    let mut resolved = i.clone();
    resolved.provider = Some(provider_id.clone()).filter(|p| !p.is_empty());
    let Ok(q) = quote(&resolved) else { return Facts::default() };
    let mut parts = vec![
        format!("kind={}", kind_word(i.kind)),
        format!("provider={}", q.provider),
        format!("model={}", q.model),
        format!("prompt={}", i.prompt),
        format!("aspect={}", i.aspect.clone().unwrap_or_default()),
        format!("seconds={}", i.seconds.map(|s| s.to_string()).unwrap_or_default()),
        format!("voice={}", i.voice.clone().unwrap_or_default()),
        format!("count={}", i.count.unwrap_or(1).max(1)),
        format!("name={}", i.name.clone().unwrap_or_default()),
    ];
    for r in &i.refs {
        parts.push(format!("ref={r}:{}", pin::asset_file(&c, r).await));
    }
    Facts {
        amount: q.amount.clone(),
        connector: provider(&q.provider).ok().and_then(|p| p.connector.map(str::to_string)),
        content: Some(pin::digest(&parts)),
        summary: Some({
            // The provider's name as people know it ("Google Gemini images"), never its id.
            let provider = provider(&q.provider).map_or(q.provider.as_str(), |p| p.title);
            let prompt = i.prompt.chars().take(80).collect::<String>();
            // Whole for each kind, so it can be put into another language.
            match i.kind {
                GenKind::Image => format!("Generate a picture with {provider}: {prompt}"),
                GenKind::Video => format!("Generate a video with {provider}: {prompt}"),
                GenKind::Voice => format!("Generate speech with {provider}: {prompt}"),
                GenKind::ThreeD => format!("Generate a 3D model with {provider}: {prompt}"),
            }
        }),
        // Only an agreed, paid request spends; a quote or a free voice does not.
        effect: (q.paid && i.confirm_cost).then_some(Effect::Spend),
        ..Default::default()
    }
}
/// Only for the request's fingerprint, which must not change; never shown.
fn kind_word(k: GenKind) -> &'static str {
    match k {
        GenKind::Image => "a picture",
        GenKind::Video => "a video",
        GenKind::Voice => "speech",
        GenKind::ThreeD => "a 3D model",
    }
}

// Each sentence is written whole for each kind, so it can be put into another language.
fn nothing_connected(k: GenKind) -> String {
    match k {
        GenKind::Image => "Nothing that can make a picture is connected yet.",
        GenKind::Video => "Nothing that can make a video is connected yet.",
        GenKind::Voice => "Nothing that can make speech is connected yet.",
        GenKind::ThreeD => "Nothing that can make a 3D model is connected yet.",
    }
    .to_string()
}
pub async fn generate(c: &Ctx, mut i: GenerateInput) -> Result<GenerateOutcome> {
    let ws = c.workspace()?.to_string();
    if i.prompt.trim().is_empty() {
        return Err(Error::invalid("Say what to make."));
    }
    if i.provider.is_none() && i.kind != GenKind::Voice {
        let first = providers().into_iter().find(|p| p.kinds.contains(&i.kind) && connected(&c.k, &ws, p));
        match first {
            Some(p) => i.provider = Some(p.id.into()),
            None => return Err(not_connected(i.kind, None)),
        }
    }
    let p = provider(&pick_provider_id(&i))?;
    if !p.kinds.contains(&i.kind) {
        let provider = p.title;
        return Err(Error::invalid(match i.kind {
            GenKind::Image => format!("{provider} cannot make a picture."),
            GenKind::Video => format!("{provider} cannot make a video."),
            GenKind::Voice => format!("{provider} cannot make speech."),
            GenKind::ThreeD => format!("{provider} cannot make a 3D model."),
        }));
    }
    if !connected(&c.k, &ws, &p) {
        return Err(not_connected(i.kind, Some(&p)));
    }
    for r in &i.refs {
        let asset = c.read(|db| assets::get(db, &ws, r))?;
        if i.expected_quote.is_some() && asset.state != assets::AssetState::Active {
            return Err(Error::conflict(
                "A reference picture is unavailable. Restore it before making another version.",
            ));
        }
        if asset.kind != AssetKind::Image {
            return Err(Error::invalid("Choose a picture from the library as your reference."));
        }
    }
    let q = quote(&i)?;
    if (q.paid && !i.confirm_cost) || i.expected_quote.take().is_some_and(|prior| prior != q) {
        return Ok(GenerateOutcome { needs_confirmation: true, quote: q, generation: None });
    }
    let input = serde_json::to_value(&i)?;
    let g = c.write(|tx| {
        let id = new_id("gen");
        let run = c.actor.run_id();
        let units = spend::reserve(tx, &ws, run, &i, &q)?;
        tx.execute(
            "INSERT INTO content_generations(id,workspace_id,kind,provider,model,prompt,input,quote,state,asset_ids,by,created_at,updated_at) VALUES(?,?,?,?,?,?,?,?,'queued','[]',?,?,?)",
            params![id, ws, chausar_kernel::enum_str(&i.kind)?, q.provider, q.model, i.prompt, input.to_string(), serde_json::to_string(&q)?, tx.actor(), tx.now, tx.now],
        )?;
        let job = tx.enqueue(NewJob::new(&ws, JOB, json!({"generation_id": id})).attempts(4).dedupe(format!("content-gen:{id}")))?;
        tx.execute("UPDATE content_generations SET job_id=?,paid_run=?,paid_units=? WHERE id=?", params![job, run, units, id])?;
        tx.emit(NewEvent::new(&ws, "content", "generation_created", &id, json!({"provider": q.provider})))?;
        get(tx, &ws, &id)
    })?;
    Ok(GenerateOutcome { needs_confirmation: false, quote: q, generation: Some(g) })
}

pub const JOB: &str = "content.generation";

pub struct Generate;
#[async_trait::async_trait]
impl JobHandler for Generate {
    async fn run(&self, job: JobCtx) -> Result<Outcome> {
        let ws = job.workspace()?.to_string();
        let id = job.job.payload.get("generation_id").and_then(Value::as_str).unwrap_or_default().to_string();
        let g = job.read(|c| get(c, &ws, &id))?;
        let input: GenerateInput = job.read(|c| {
            Ok(c.query_row("SELECT input FROM content_generations WHERE id=?", [&id], |r| {
                json_col(r, "input")
            })?)
        })?;
        let p = provider(&g.provider)?;
        let key = credential(&job.k, &ws, &p)?.ok_or_else(|| not_connected(g.kind, Some(&p)))?;
        let base = base_url(&job.k, &p)?;
        let queue = match p.id {
            "higgsfield" => Some(Queue::Higgsfield),
            "fal" => Some(Queue::Fal),
            "replicate" => Some(Queue::Replicate),
            _ => None,
        };
        match g.state {
            GenerationState::Done
            | GenerationState::Cancelled
            | GenerationState::Failed
            | GenerationState::Uncertain => return Outcome::done(),
            GenerationState::Submitted => {
                let q = queue.ok_or_else(|| Error::internal("submitted generation without a queue"))?;
                let (status, result) = job.read(|c| {
                    Ok(c.query_row("SELECT json_extract(input,'$._status_url'), json_extract(input,'$._result_url') FROM content_generations WHERE id=?", [&id], |r| Ok((r.get::<_, Option<String>>(0)?, r.get::<_, Option<String>>(1)?)))?)
                })?;
                let pj = g.provider_job_id.clone().unwrap_or_default();
                return match adapters::queue_poll(q, &base, &key, &pj, status.as_deref(), result.as_deref())
                    .await?
                {
                    Poll::Pending => Ok(Outcome::Again { at: job.k.now() + 3 * SECOND }),
                    Poll::Failed(why, amount) => {
                        spend::provider_charge(&job, &id, &amount)?;
                        job.write(|tx| {
                            tx.execute(
                                "UPDATE content_generations SET error=? WHERE id=?",
                                params![why, id],
                            )?;
                            tx.advance::<GenerationMachine>(&id, GenerationEvent::Fail, Some(&why))
                                .map(|_| ())
                        })?;
                        Outcome::done()
                    }
                    Poll::Done(outs, amount) => {
                        spend::provider_charge(&job, &id, &amount)?;
                        let hashes =
                            store_outputs(&job.k, outs, (q == Queue::Replicate).then_some(&key)).await?;
                        finish(&job, &ws, &g, &input, &hashes)?;
                        Outcome::done()
                    }
                };
            }
            GenerationState::Queued => {}
        }
        let req = GenRequest {
            kind: g.kind,
            prompt: g.prompt.clone(),
            model: Some(g.model.clone()),
            refs: input
                .refs
                .iter()
                .map(|r| assets::bytes(&job, r).map(|(a, b)| (a.mime, b)))
                .collect::<Result<_>>()?,
            ref_urls: vec![],
            aspect: input.aspect.clone(),
            seconds: input.seconds,
            voice: input.voice.clone(),
            count: input.count.unwrap_or(1).max(1),
        };
        let (provider, prompt) = (p.title, g.prompt.chars().take(60).collect::<String>());
        let summary = match g.kind {
            GenKind::Image => format!("{provider} picture: {prompt}"),
            GenKind::Video => format!("{provider} video: {prompt}"),
            GenKind::Voice => format!("{provider} speech: {prompt}"),
            GenKind::ThreeD => format!("{provider} 3D model: {prompt}"),
        };
        let request = json!({"provider": p.id, "model": g.model, "kind": g.kind, "prompt": g.prompt, "refs": input.refs, "quote": g.quote});
        let (k, cancel) = (job.k.clone(), job.cancel.clone());
        let ff = tools::find_ffmpeg(&job.k).map(|f| f.path);
        let work = store::work_dir(&job.k, &id)?;
        let gid = id.clone();
        let current = &job;
        // Recheck old queued requests on the first dispatch only. An existing receipt
        // must still resume from its result even if the supported options changed.
        let valid = p.check(&input);
        let receipt = job
            .external("content.generate", &format!("content-gen:{id}"), &summary, request, || async move {
                if let Err(e) = valid {
                    return Dispatch::Rejected(e);
                }
                let sent = match p.id {
                    "openai_images" => adapters::openai_images(&base, &key, &req).await,
                    "gemini_images" => adapters::gemini_images(&base, &key, &req).await,
                    "elevenlabs" => adapters::eleven_speech(&base, &key, &req).await,
                    "system_speech" => adapters::system_speech(&req, &work, ff.as_deref(), &cancel).await,
                    _ => {
                        adapters::queue_submit(queue.expect("queue provider"), &base, &key, &req, &gid).await
                    }
                };
                match sent {
                    Ok(Submitted::Queued { job_id, status_url, result_url }) => Dispatch::Confirmed(
                        json!({"job_id": job_id, "status_url": status_url, "result_url": result_url}),
                    ),
                    Ok(Submitted::Done(outs, amount)) => {
                        // A download failure cannot erase a reported bill or justify a second dispatch.
                        if let Err(e) = spend::provider_charge(current, &gid, &amount) {
                            return Dispatch::Unknown(e.message);
                        }
                        match store_outputs(&k, outs, None).await {
                            Ok(h) => Dispatch::Confirmed(json!({"hashes": h,"charge":amount})),
                            Err(e) => Dispatch::Unknown(format!("results could not be saved: {}", e.message)),
                        }
                    }
                    Err(e) if matches!(e.code, Code::Timeout) => Dispatch::Unknown(e.message),
                    Err(e)
                        if e.code == Code::Unavailable
                            && e.detail.as_deref().is_some_and(|d| !d.contains("connect")) =>
                    {
                        Dispatch::Unknown(e.message)
                    }
                    Err(e) => Dispatch::Rejected(e),
                }
            })
            .await;
        let _ = std::fs::remove_dir_all(store::work_dir(&job.k, &id)?);
        let receipt = match receipt {
            Ok(r) => r,
            Err(e) if e.code == Code::Uncertain => {
                job.write(|tx| {
                    tx.execute("UPDATE content_generations SET error=? WHERE id=?", params![e.message, id])?;
                    tx.advance::<GenerationMachine>(&id, GenerationEvent::LoseTrack, Some(&e.message))
                        .map(|_| ())
                })?;
                return Outcome::done();
            }
            Err(e) if e.code.is_transient() => return Err(e),
            Err(e) => {
                job.write(|tx| {
                    tx.execute("UPDATE content_generations SET error=? WHERE id=?", params![e.message, id])?;
                    tx.advance::<GenerationMachine>(&id, GenerationEvent::Fail, Some(&e.message)).map(|_| ())
                })?;
                return Outcome::done();
            }
        };
        let resp = receipt.response.clone().unwrap_or(Value::Null);
        if let Some(pj) = resp.get("job_id").and_then(Value::as_str) {
            job.write(|tx| {
                tx.execute(
                    "UPDATE content_generations SET provider_job_id=?, receipt_id=?, input=json_set(input,'$._status_url',?,'$._result_url',?) WHERE id=?",
                    params![pj, receipt.id, resp.get("status_url").and_then(Value::as_str), resp.get("result_url").and_then(Value::as_str), id],
                )?;
                tx.advance::<GenerationMachine>(&id, GenerationEvent::Submit, None).map(|_| ())
            })?;
            return Ok(Outcome::Again { at: job.k.now() + 2 * SECOND });
        }
        let hashes: Vec<(String, String, i64)> =
            serde_json::from_value(resp.get("hashes").cloned().unwrap_or(json!([])))?;
        job.write(|tx| {
            Ok(tx
                .execute("UPDATE content_generations SET receipt_id=? WHERE id=?", params![receipt.id, id])?)
        })?;
        finish(&job, &ws, &g, &input, &hashes)?;
        Outcome::done()
    }
}

/// Save outputs in the content store: `(hash, mime, size)`.
async fn store_outputs(
    k: &Kernel,
    outs: Vec<Output>,
    key: Option<&Secret>,
) -> Result<Vec<(String, String, i64)>> {
    let mut out = Vec::new();
    for o in outs {
        let (mime, bytes) = match o {
            Output::Bytes { mime, bytes } => (mime, bytes),
            Output::Url { url, auth } => adapters::fetch(&url, if auth { key } else { None }).await?,
        };
        let mime = if mime.is_empty() || mime == "application/octet-stream" {
            assets::guess_mime("", &bytes)
        } else {
            mime
        };
        out.push((store::put(k, &bytes)?, mime, bytes.len() as i64));
    }
    Ok(out)
}

fn finish(
    job: &JobCtx,
    ws: &str,
    g: &Generation,
    input: &GenerateInput,
    hashes: &[(String, String, i64)],
) -> Result<()> {
    let by: String = job
        .read(|c| Ok(c.query_row("SELECT by FROM content_generations WHERE id=?", [&g.id], |r| r.get(0))?))?;
    job.k.db().write_as(&by, |tx| {
        let mut ids = Vec::new();
        for (n, (hash, mime, size)) in hashes.iter().enumerate() {
            let ext = mime.split('/').nth(1).unwrap_or("bin").replace("mpeg", "mp3");
            let name = format!(
                "{}{}.{ext}",
                input.name.clone().unwrap_or_else(|| g.prompt.chars().take(40).collect()),
                if hashes.len() > 1 { format!(" {}", n + 1) } else { String::new() }
            );
            let kind = match g.kind {
                GenKind::ThreeD => Some(AssetKind::Model3d),
                _ => None,
            };
            let (a, _) = assets::record(
                tx,
                ws,
                hash,
                *size,
                NewAsset {
                    name,
                    mime: mime.clone(),
                    kind,
                    tags: vec!["generated".into()],
                    rights: Rights {
                        licence: Some("generated".into()),
                        notes: Some(format!(
                            "Made with {}; check the provider's terms for commercial use.",
                            g.provider
                        )),
                        ..Default::default()
                    },
                    provenance: Provenance {
                        origin: Origin::Generated,
                        provider: Some(g.provider.clone()),
                        model: Some(g.model.clone()),
                        prompt: Some(g.prompt.clone()),
                        generation_id: Some(g.id.clone()),
                        derived_from: input.refs.clone(),
                        synthetic: g.provider != "system_speech",
                        ..Default::default()
                    },
                    ..Default::default()
                },
            )?;
            ids.push(a.id);
        }
        tx.execute(
            "UPDATE content_generations SET asset_ids=?, error=NULL WHERE id=?",
            params![serde_json::to_string(&ids)?, g.id],
        )?;
        tx.advance::<GenerationMachine>(&g.id, GenerationEvent::Finish, None)?;
        tx.emit(NewEvent::new(ws, "content", "generation_done", &g.id, json!({"asset_ids": ids})))?;
        Ok(())
    })
}

#[derive(Debug, Clone, Serialize, JsonSchema)]
#[schemars(rename = "GenerationProvider")]
pub struct ProviderState {
    #[serde(flatten)]
    pub provider: Provider,
    pub connected: bool,
    pub options: Vec<GenerationOptions>,
}

pub fn register(s: &mut Setup) {
    s.machine::<GenerationMachine>();
    spend::register(s);
    draft::register(s);
    s.job(JOB, Generate);
    let o = &mut s.ops;
    o.add(
        Op::read("content.providers", "List generation providers").describe("Which providers can make pictures, video, speech or 3D, whether each is connected, what connecting enables and what it costs."),
        |c: Ctx, _: chausar_kernel::Empty| async move {
            let ws = c.workspace()?.to_string();
            Result::Ok(providers().into_iter().map(|p| ProviderState { connected: connected(&c.k, &ws, &p), options: p.kinds.iter().map(|k|p.options(*k)).collect(), provider: p }).collect::<Vec<_>>())
        },
    );
    o.add(
        Op::read("content.generate_quote", "Price a generation")
            .describe("What a generation would cost, without sending anything."),
        |_c: Ctx, i: GenerateInput| async move { quote(&i) },
    );
    o.add(
        Op::write("content.generate", "Generate media")
            .describe(
                "Make a picture, video, speech or 3D model with a provider. Paid providers first return a quote with needs_confirmation; call again with confirm_cost: true to go ahead. Results arrive in the library with provenance; follow content.generation_get. Speech with provider system_speech is free on a Mac.",
            )
            .facts_in(facts)
            .shows_or(yes::generate)
            .timeout(60),
        |c: Ctx, i: GenerateInput| async move { generate(&c, i).await },
    );
    o.add(Op::read("content.generation_get", "Check a generation"), |c: Ctx, i: ById| async move {
        let ws = c.workspace()?.to_string();
        c.read(|db| get(db, &ws, &i.id))
    });
    o.add(Op::read("content.generations", "List generations"), |c: Ctx, _: chausar_kernel::Empty| async move {
        let ws = c.workspace()?.to_string();
        c.read(|db| {
            let mut st = db.prepare_cached("SELECT * FROM content_generations WHERE workspace_id=? ORDER BY created_at DESC LIMIT 100")?;
            Ok(st.query_map([&ws], load)?.collect::<rusqlite::Result<Vec<_>>>()?)
        })
    });
    o.add(
        Op::write("content.generation_cancel", "Stop a generation")
            .describe("Stops Chausar waiting for it. A provider that already started may still charge."),
        |c: Ctx, i: ById| async move {
            let ws = c.workspace()?.to_string();
            c.write(|tx| {
                get(tx, &ws, &i.id)?;
                tx.advance::<GenerationMachine>(&i.id, GenerationEvent::Cancel, Some("stopped on request"))?;
                get(tx, &ws, &i.id)
            })
        },
    );
}
