//! Recall's v1 bot API. See https://docs.recall.ai/reference/bot_create,
//! /docs/meeting-caption-transcription, /docs/download-schemas and /docs/sending-chat-messages.
//! Never pass a provider error body, signed media URL or the echoed link to a receipt or log.
use crate::{Conn, Connector, Identity, connection, connector::unknown_verb, manifest::*};
use chausar_kernel::{Code, Ctx, Dispatch, Error, Kernel, Ms, Result, Secret, rusqlite::Connection};
use reqwest::{Client, RequestBuilder, Response, header};
use serde_json::{Value, json};
use std::time::Duration;
use url::Url;
use uuid::Uuid;

pub(super) struct Recall(Manifest);

pub(crate) fn connector() -> impl Connector {
    Recall(Manifest {
        id: "recall".into(),
        name: "Recall.ai".into(),
        enables: "Join an online meeting from Meeting notes and review speaker captions.".into(),
        category: "communication".into(),
        sign_in: vec![key_sign_in(
            SignInKind::ApiKey,
            "Recall.ai API key",
            vec![
                Field::text(
                    "region",
                    "Recall region",
                    "Use the region in your dashboard address, such as us-west-2.",
                ),
                Field::secret("token", "API key", "Copy a key from your Recall.ai workspace."),
            ],
        )],
        scopes: vec![],
        cost: "Recall.ai charges for the time the participant runs. Check your plan before joining.".into(),
        setup: strings(&[
            "Open API keys in the Recall.ai workspace that will pay for meetings.",
            "Enter its region and key. Signing in checks access without joining a meeting.",
        ]),
        capabilities: strings(&["join meetings", "meeting captions"]),
        triggers: vec![],
        alternatives: vec![],
        keywords: strings(&["meeting", "zoom", "google meet", "microsoft teams", "transcript"]),
        verification: Verification::Documented,
        verification_note: None,
        docs_url: "https://docs.recall.ai/reference/authentication".into(),
        base_url: "https://us-west-2.recall.ai".into(),
        // The owner operates a particular participant through meetings.*, never generic tools.
        verbs: vec![],
    })
}

#[async_trait::async_trait]
impl Connector for Recall {
    fn manifest(&self) -> &Manifest {
        &self.0
    }

    async fn identify(&self, c: &Conn) -> Result<Identity> {
        let api = Api::new(&c.row, c.secret("token")?)?;
        // A filtered list, never a test join. Ignore any bot records.
        let url = format!("{}/api/v1/bot/?metadata__chausar_check={}", api.base, Uuid::new_v4());
        let list = read(api.authorize(api.client.get(url))?, 1024 * 1024).await?;
        if !list["results"].is_array() {
            return Err(bad_response());
        }
        Ok(Identity {
            id: api.region.clone(),
            name: format!("Recall.ai ({})", api.region),
            ..Default::default()
        })
    }

    async fn call(&self, _: &Conn, verb: &str, _: Value) -> Result<Value> {
        Err(unknown_verb("Recall.ai", verb))
    }
}

pub(crate) struct Api {
    base: String,
    pub region: String,
    client: Client,
    key: Secret,
}

fn bad_response() -> Error {
    Error::unavailable("Recall.ai did not return a readable meeting record.")
}

fn unavailable() -> Error {
    Error::new(Code::AuthRequired, "Choose a connected Recall.ai account in this workspace.")
        .data(json!({"connector":"recall"}))
}

// The region alone cannot distinguish two Recall workspaces. Bind the receipt to
// the original connection, endpoint and sealed credential without exposing its revision.
pub(crate) fn account_in(c: &Ctx, db: &Connection, id: &str) -> Result<(Api, String)> {
    let (region, base, token, binding) = connected(&c.k, db, c.workspace()?, id, None)?;
    Ok((Api::at(region, base, token)?, binding))
}

pub(super) fn binding_in(k: &Kernel, db: &Connection, ws: &str, id: &str) -> Result<String> {
    connected(k, db, ws, id, Some(k.now())).map(|(_, _, _, binding)| binding)
}

fn connected(
    k: &Kernel,
    db: &Connection,
    ws: &str,
    id: &str,
    require_valid_at: Option<Ms>,
) -> Result<(String, String, Secret, String)> {
    let row = connection::get(db, ws, id)?;
    if row.connector != "recall"
        || row.state != connection::ConnectionState::Ready
        || row.belongs_to.is_some()
        || row.orphaned
        || row.expires_at.zip(require_valid_at).is_some_and(|(until, now)| until <= now)
    {
        return Err(unavailable());
    }
    let (region, base) = endpoint(&row)?;
    if row.account.is_none_or(|a| a.id != region) {
        return Err(unavailable());
    }
    let (token, revision) =
        k.vault().versioned_in(db, &connection::secret_name(id, "token"))?.ok_or_else(unavailable)?;
    let binding = crate::content_hash(&json!([ws, id, base, revision]));
    Ok((region, base, token, binding))
}

pub(crate) fn create(link: &Url) -> Value {
    json!({
        "meeting_url": link.as_str(),
        "bot_name": "Chausar (taking notes)",
        "recording_config": {
            "video_mixed_mp4": null,
            "video_mixed_layout": "audio_only",
            "participant_events": null,
            "meeting_metadata": null,
            "transcript": {"provider": {"meeting_captions": {}}},
            "retention": {"type": "timed", "hours": 24}
        },
        "automatic_leave": {
            "waiting_room_timeout": 300, "noone_joined_timeout": 300,
            "in_call_not_recording_timeout": 300, "in_call_recording_timeout": 3600
        }
    })
}

fn endpoint(row: &connection::Connection) -> Result<(String, String)> {
    let region = row.config["region"].as_str().unwrap_or_default();
    // A configurable provider URL must never redirect a saved Recall key.
    let base = match (region, row.config.get("base_url")) {
        ("us-west-2" | "us-east-1" | "eu-central-1" | "ap-northeast-1", None) => {
            format!("https://{region}.recall.ai")
        }
        #[cfg(debug_assertions)]
        ("local-test", Some(Value::String(base)))
            if base.strip_prefix("http://127.0.0.1:").is_some_and(|port| port.parse::<u16>().is_ok()) =>
        {
            base.clone()
        }
        _ => {
            return Err(Error::invalid(
                "Use a Recall region such as us-west-2, us-east-1, eu-central-1 or ap-northeast-1.",
            ));
        }
    };
    chausar_net::secret::may_carry_text(&base)?;
    Ok((region.into(), base))
}

impl Api {
    fn new(row: &connection::Connection, key: Secret) -> Result<Self> {
        let (region, base) = endpoint(row)?;
        Self::at(region, base, key)
    }

    fn at(region: String, base: String, key: Secret) -> Result<Self> {
        let client = Client::builder()
            .no_proxy()
            .redirect(reqwest::redirect::Policy::none())
            .retry(reqwest::retry::never())
            .timeout(Duration::from_secs(20))
            .build()
            .map_err(Error::internal)?;
        Ok(Self { base, region, client, key })
    }

    fn authorize(&self, req: RequestBuilder) -> Result<RequestBuilder> {
        let mut header = header::HeaderValue::from_str(self.key.expose()).map_err(|_| unavailable())?;
        header.set_sensitive(true);
        Ok(req.header(header::AUTHORIZATION, header).header(header::ACCEPT, "application/json"))
    }

    pub async fn get(&self, bot: Uuid) -> Result<Value> {
        let url = format!("{}/api/v1/bot/{bot}/", self.base);
        let data = read(self.authorize(self.client.get(url))?, 2 * 1024 * 1024).await?;
        if bot_id(&data) != Some(bot) || !data["status_changes"].is_array() {
            return Err(bad_response());
        }
        Ok(data)
    }

    pub async fn post(&self, path: &str, body: Option<Value>) -> Dispatch {
        let url = format!("{}/api/v1/bot/{path}", self.base);
        let mut request = self.client.post(url);
        if let Some(v) = body {
            request = request.json(&v);
        }
        let request = match self.authorize(request) {
            Ok(r) => r,
            Err(e) => return Dispatch::Rejected(e),
        };
        let unclear = || Dispatch::Unknown("Check the result in Recall.ai before trying again.".into());
        let Ok(response) = request.send().await else { return unclear() };
        match response.status().as_u16() {
            200 | 201 if path.is_empty() => {
                match bounded(response, 2 * 1024 * 1024).await.ok().and_then(|data| {
                    let bot = bot_id(&data)?;
                    let mut saved = json!({"bot":bot.to_string()});
                    if super::participant::denial_in(&data) {
                        saved["recording_denied"] = json!(true);
                    }
                    Some(saved)
                }) {
                    Some(saved) => Dispatch::Confirmed(saved),
                    None => unclear(),
                }
            }
            200 if !path.is_empty() => Dispatch::Confirmed(json!({"accepted":true})),
            code @ (400..=404 | 409 | 410 | 422 | 429) => {
                Dispatch::Rejected(crate::http::status("Recall.ai", "recall", code, "", None))
            }
            _ => unclear(),
        }
    }

    // Signed downloads need no credentials. Check and pin each public destination, including
    // object-storage redirects. The local scripted service can reach only its own origin.
    pub async fn download(&self, raw: &str) -> Result<Value> {
        let mut url = Url::parse(raw).map_err(|_| bad_response())?;
        for _ in 0..4 {
            if !url.username().is_empty() || url.password().is_some() {
                return Err(bad_response());
            }
            let client = if self.region == "local-test" {
                if url.origin().ascii_serialization() != self.base {
                    return Err(bad_response());
                }
                self.client.clone()
            } else {
                if url.scheme() != "https" || url.port().is_some() {
                    return Err(bad_response());
                }
                let addresses =
                    chausar_net::resolve(&url, &Default::default()).await.map_err(|_| bad_response())?;
                chausar_net::pinned(&url, &addresses, Duration::from_secs(20))?
            };
            let response = client.get(url.clone()).send().await.map_err(|_| bad_response())?;
            if response.status().is_redirection() {
                url = response
                    .headers()
                    .get(header::LOCATION)
                    .and_then(|v| v.to_str().ok())
                    .and_then(|v| url.join(v).ok())
                    .ok_or_else(bad_response)?;
            } else if response.status() == 200 {
                return bounded(response, 16 * 1024 * 1024).await;
            } else {
                break;
            }
        }
        Err(Error::unavailable("The transcript link is unavailable. Check the meeting again."))
    }
}

pub(super) fn bot_id(data: &Value) -> Option<Uuid> {
    Uuid::parse_str(data["id"].as_str()?).ok().filter(|id| !id.is_nil())
}

async fn read(request: RequestBuilder, limit: usize) -> Result<Value> {
    let response = request.send().await.map_err(|_| Error::unavailable("Could not reach Recall.ai."))?;
    if response.status() != 200 {
        return Err(crate::http::status("Recall.ai", "recall", response.status().as_u16(), "", None));
    }
    bounded(response, limit).await
}

async fn bounded(mut response: Response, limit: usize) -> Result<Value> {
    let mut out = vec![];
    while let Some(chunk) = response.chunk().await.map_err(|_| bad_response())? {
        if out.len() + chunk.len() > limit {
            return Err(Error::unavailable("The meeting record is too large to open here."));
        }
        out.extend_from_slice(&chunk);
    }
    serde_json::from_slice(&out).map_err(|_| bad_response())
}
