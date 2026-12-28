//! Keys for the content studio's generators: OpenAI, Google Gemini, Higgsfield, fal, Replicate and
//! ElevenLabs. Connect only holds and checks the key (`connection:{id}:token`); the studio makes
//! the paid calls, quotes them first and runs them as spending.
//!
//! Each key is checked with a call that costs nothing, and the connection is ready only when that
//! call succeeds. fal and Higgsfield publish no free check: we ask about a request id that does not
//! exist, which their APIs answer without charging, and a refused key is told apart from an unknown
//! request. That way of checking is not confirmed against the live services, so both are labelled.

use super::*;
use crate::manifest::Verification;
use chausar_kernel::Secret;

/// How a key is sent and checked.
#[derive(Clone, Copy)]
enum Check {
    /// `GET {base}{path}` with `Authorization: Bearer <key>`; success means accepted.
    Bearer(&'static str),
    /// `GET {base}{path}` with the key in this header.
    Header(&'static str, &'static str),
    /// `GET {base}{path}` with `Authorization: Key <key>`; 404 (no such request) means accepted.
    KeyUnknownRequest(&'static str),
}

pub struct Studio {
    m: Manifest,
    check: Check,
}

struct Spec {
    id: &'static str,
    name: &'static str,
    enables: &'static str,
    key_help: &'static str,
    cost: &'static str,
    setup: &'static [&'static str],
    capabilities: &'static [&'static str],
    keywords: &'static [&'static str],
    alternatives: &'static [&'static str],
    docs: &'static str,
    base: &'static str,
    check: Check,
    unverified: Option<&'static str>,
}

const NO_REQUEST: &str = "00000000-0000-4000-8000-000000000000";

fn specs() -> Vec<Spec> {
    vec![
        Spec {
            id: "openai",
            name: "OpenAI",
            enables: "Make images, speech and transcripts in the content studio with your OpenAI key.",
            key_help: "From platform.openai.com, API keys. Starts with sk-.",
            cost: "Costs money: OpenAI charges your account for every image, minute of speech or transcript. Chausar quotes each one and asks before spending.",
            setup: &[
                "Sign in at platform.openai.com and add a payment method under Billing.",
                "Open API keys, create a key, and paste it here.",
            ],
            capabilities: &["make images", "edit images", "text to speech", "transcribe audio"],
            keywords: &["openai", "dall-e", "gpt image", "image generation", "voice over", "transcription"],
            alternatives: &["gemini", "fal", "replicate"],
            docs: "https://platform.openai.com/docs/api-reference/models/list",
            base: "https://api.openai.com",
            check: Check::Bearer("/v1/models"),
            unverified: None,
        },
        Spec {
            id: "gemini",
            name: "Google Gemini",
            enables: "Make images and video in the content studio with your Gemini API key.",
            key_help: "From aistudio.google.com, Get API key.",
            cost: "Costs money once you leave the free tier: Google charges per image and per second of video. Chausar quotes each one and asks before spending.",
            setup: &[
                "Sign in at aistudio.google.com and choose Get API key.",
                "Turn on billing for the project if you need more than the free tier.",
                "Paste the key here.",
            ],
            capabilities: &["make images", "edit images", "make video"],
            keywords: &["gemini", "imagen", "veo", "nano banana", "image generation", "video generation"],
            alternatives: &["openai", "fal", "higgsfield"],
            docs: "https://ai.google.dev/api/models#method:-models.list",
            base: "https://generativelanguage.googleapis.com",
            check: Check::Header("/v1beta/models?pageSize=1", "x-goog-api-key"),
            unverified: None,
        },
        Spec {
            id: "higgsfield",
            name: "Higgsfield",
            enables: "Make short videos and images in the content studio with Higgsfield.",
            key_help: "From cloud.higgsfield.ai, API keys. Paste it as KEY_ID:KEY_SECRET.",
            cost: "Costs money: Higgsfield takes credits for every image and video. Chausar quotes each one and asks before spending.",
            setup: &[
                "Sign in at cloud.higgsfield.ai and buy credits.",
                "Create an API key. It has a key id and a secret, and the secret is shown once.",
                "Paste them here as KEY_ID:KEY_SECRET.",
            ],
            capabilities: &["make video", "animate an image", "make images"],
            keywords: &["higgsfield", "video generation", "ugc video", "ad video"],
            alternatives: &["fal", "replicate", "gemini"],
            docs: "https://docs.higgsfield.ai/docs/authentication",
            base: "https://platform.higgsfield.ai",
            check: Check::KeyUnknownRequest("/requests/{id}/status"),
            unverified: Some(
                "Higgsfield has no free key check. Chausar asks about a request that does not exist, which costs nothing; a refused key and an unknown request are told apart, but this has not been tried against the live service.",
            ),
        },
        Spec {
            id: "fal",
            name: "fal",
            enables: "Make images, video and audio in the content studio with models hosted on fal.",
            key_help: "From fal.ai, Keys. Paste the whole key.",
            cost: "Costs money: fal charges per image, per second of video or per run, depending on the model. Chausar quotes each one and asks before spending.",
            setup: &[
                "Sign in at fal.ai and add credit under Billing.",
                "Open Keys, create a key with the API scope, and paste it here.",
            ],
            capabilities: &[
                "make images",
                "make video",
                "upscale images",
                "remove backgrounds",
                "make audio",
            ],
            keywords: &["fal", "flux", "image generation", "video generation", "upscale"],
            alternatives: &["replicate", "openai", "higgsfield"],
            docs: "https://docs.fal.ai/model-apis/authentication/key-based",
            base: "https://queue.fal.run",
            check: Check::KeyUnknownRequest("/fal-ai/flux/requests/{id}/status"),
            unverified: Some(
                "fal has no free key check. Chausar asks the queue about a request that does not exist, which costs nothing; a refused key and an unknown request are told apart, but this has not been tried against the live service.",
            ),
        },
        Spec {
            id: "replicate",
            name: "Replicate",
            enables: "Run image, video and audio models from Replicate in the content studio.",
            key_help: "From replicate.com, Account, API tokens. Starts with r8_.",
            cost: "Costs money: Replicate charges per second of computer time or per output, by model. Chausar quotes each one and asks before spending.",
            setup: &[
                "Sign in at replicate.com and set up billing.",
                "Open API tokens, create one, and paste it here.",
            ],
            capabilities: &["make images", "make video", "upscale images", "make audio"],
            keywords: &["replicate", "stable diffusion", "flux", "image generation", "video generation"],
            alternatives: &["fal", "openai"],
            docs: "https://replicate.com/docs/reference/http#accounts.get",
            base: "https://api.replicate.com",
            check: Check::Bearer("/v1/account"),
            unverified: None,
        },
        Spec {
            id: "elevenlabs",
            name: "ElevenLabs",
            enables: "Make voice-overs, sound effects and music in the content studio with ElevenLabs.",
            key_help: "From elevenlabs.io, Developers, API keys.",
            cost: "Costs money beyond the free monthly characters: ElevenLabs charges per character of speech and per sound. Chausar quotes each one and asks before spending.",
            setup: &[
                "Sign in at elevenlabs.io and choose a plan.",
                "Open Developers, API keys, create a key that may read your user details, and paste it here.",
            ],
            capabilities: &["voice over", "text to speech", "sound effects", "make music", "clone a voice"],
            keywords: &["elevenlabs", "voice", "voice over", "narration", "speech", "sound effect"],
            alternatives: &["openai"],
            docs: "https://elevenlabs.io/docs/api-reference/user/get",
            base: "https://api.elevenlabs.io",
            check: Check::Header("/v1/user", "xi-api-key"),
            unverified: None,
        },
    ]
}

/// Every studio key connector.
pub fn all() -> Vec<Studio> {
    specs()
        .into_iter()
        .map(|s| Studio {
            check: s.check,
            m: Manifest {
                id: s.id.into(),
                name: s.name.into(),
                enables: s.enables.into(),
                category: "content".into(),
                sign_in: vec![key_sign_in(
                    SignInKind::ApiKey,
                    &format!("{} API key", s.name),
                    vec![Field::secret("token", "API key", s.key_help)],
                )],
                scopes: vec![],
                cost: s.cost.into(),
                setup: strings(s.setup),
                capabilities: strings(s.capabilities),
                triggers: vec![],
                alternatives: strings(s.alternatives),
                keywords: strings(s.keywords),
                verification: if s.unverified.is_some() { Verification::Unverified } else { Verification::Documented },
                verification_note: Some(
                    s.unverified
                        .unwrap_or("The key is checked with a call that costs nothing, and shown as connected only when it is accepted.")
                        .into(),
                ),
                docs_url: s.docs.into(),
                base_url: s.base.into(),
                // The studio makes the calls; agents reach them through content.generate.
                verbs: vec![],
            },
        })
        .collect()
}

/// Ids whose key may already be saved for chat models under Settings.
pub fn settings_provider(connector: &str) -> Option<&'static str> {
    match connector {
        "openai" => Some("openai"),
        "gemini" => Some("gemini"),
        _ => None,
    }
}

impl Studio {
    fn request(&self, http: &reqwest::Client, base: &str, key: &Secret) -> reqwest::RequestBuilder {
        let (path, req) = match self.check {
            Check::Bearer(p) => (p.to_string(), None),
            Check::Header(p, h) => (p.to_string(), Some(h)),
            Check::KeyUnknownRequest(p) => (p.replace("{id}", NO_REQUEST), None),
        };
        let url = format!("{}{path}", base.trim_end_matches('/'));
        let r = http.get(url);
        match (self.check, req) {
            (Check::Bearer(_), _) => r.bearer_auth(key.expose()),
            (_, Some(h)) => r.header(h, key.expose()),
            _ => r.header("Authorization", format!("Key {}", key.expose())),
        }
    }
}

#[async_trait::async_trait]
impl Connector for Studio {
    fn manifest(&self) -> &Manifest {
        &self.m
    }
    async fn check_studio_key(&self, key: &Secret) -> Result<(), Code> {
        if settings_provider(&self.m.id).is_none() {
            return Err(Code::Denied);
        }
        let http = reqwest::Client::builder()
            .no_proxy()
            .redirect(reqwest::redirect::Policy::none())
            .timeout(std::time::Duration::from_secs(12))
            .build()
            .map_err(|_| Code::Unavailable)?;
        let response =
            self.request(&http, &self.m.base_url, key).send().await.map_err(|_| Code::Unavailable)?;
        // Neither model list identifies an account. Ignore all returned text.
        match response.status().as_u16() {
            200 => Ok(()),
            400 | 401 | 403 => Err(Code::AuthRequired),
            _ => Err(Code::Unavailable),
        }
    }
    async fn identify(&self, c: &Conn) -> Result<Identity> {
        let key = c.secret("token")?;
        let name = &self.m.name;
        let r = self.request(c.http(), &c.base(), &key);
        let resp = c.timed(r).send().await.map_err(|e| crate::http::transport(name, e.without_url()))?;
        let status = resp.status().as_u16();
        // A later connection check must not echo a model-list response either.
        if settings_provider(&self.m.id).is_some() {
            return match status {
                200 => {
                    Ok(Identity { id: self.m.id.clone(), name: format!("{name} key"), ..Default::default() })
                }
                400 | 401 | 403 => {
                    Err(Error::new(Code::AuthRequired, format!("{name} did not accept that key.")))
                }
                _ => Err(crate::http::status(name, &self.m.id, status, "", None)),
            };
        }
        let body = resp.text().await.unwrap_or_default();
        let refused = || {
            Error::new(Code::AuthRequired, format!("{name} did not accept that key."))
                .recovery("Check that the whole key was pasted, that it has not been revoked, and that billing is set up.")
        };
        match (self.check, status) {
            (_, 401 | 403) => Err(refused()),
            (Check::KeyUnknownRequest(_), 404) => {
                Ok(Identity { id: self.m.id.clone(), name: format!("{name} key"), ..Default::default() })
            }
            (Check::KeyUnknownRequest(_), s) => Err(Error::new(
                Code::Unavailable,
                format!(
                    "{name} gave an answer Chausar does not recognise ({s}), so the key is not known to work."
                ),
            )
            .recovery("Try again later. Nothing was charged.")),
            (_, 200..=299) => {
                let v: Value = serde_json::from_str(&body).unwrap_or(Value::Null);
                // Replicate and ElevenLabs say whose key it is; the others only accept it.
                let handle = v.get("username").and_then(Value::as_str).map(str::to_string);
                let email = v.get("email").and_then(Value::as_str).map(str::to_string);
                Ok(Identity {
                    id: handle.clone().unwrap_or_else(|| self.m.id.clone()),
                    name: v
                        .get("name")
                        .and_then(Value::as_str)
                        .map(str::to_string)
                        .unwrap_or(format!("{name} key")),
                    email,
                    handle,
                })
            }
            (_, s) => Err(crate::http::status(name, &self.m.id, s, &body, None)),
        }
    }
    async fn call(&self, _c: &Conn, verb: &str, _input: Value) -> Result<Value> {
        Err(unknown_verb(&self.m.name, verb))
    }
}
