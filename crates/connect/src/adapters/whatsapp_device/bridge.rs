//! WAHA's documented Sessions and Chats REST APIs. Never follow redirects,
//! inherit proxies, expose provider errors, or save session responses in receipts.
use super::*;
use crate::inbox::send::OutFile;
use base64::{Engine, engine::general_purpose::STANDARD};
use chausar_kernel::{Dispatch, Secret, rusqlite::Connection as Db};
use reqwest::{Client, Method, RequestBuilder, StatusCode, header::HeaderValue};
use std::time::Duration;

pub(crate) struct Bridge {
    client: Client,
    origin: String,
    name: String,
}

pub(super) enum Status {
    Starting,
    Scan,
    Working(Identity),
    Ended,
}

pub(super) enum PairingSession {
    Absent,
    Matches,
    Other,
}

fn unavailable() -> Error {
    Error::unavailable("Could not check WhatsApp. Check that WAHA is running locally with GOWS.")
}

fn refused() -> Error {
    Error::new(Code::AuthRequired, "WAHA refused access. Check your WAHA API key.")
}

pub(super) fn key(row: &Connection) -> String {
    connection::secret_name(&row.id, "api_key")
}

pub(super) fn create_key(row: &Connection, attempt: &str) -> String {
    format!("verified:whatsapp:create:{}:{attempt}", row.id)
}

impl Bridge {
    pub(super) fn new(row: &Connection, port: u16, secret: &Secret) -> Result<Self> {
        let mut auth = HeaderValue::from_str(secret.expose()).map_err(|_| refused())?;
        if port == 0 || secret.expose().is_empty() || secret.expose().len() > 4096 {
            return Err(refused());
        }
        auth.set_sensitive(true);
        let mut headers = reqwest::header::HeaderMap::new();
        headers.insert("X-Api-Key", auth);
        let client = Client::builder()
            .no_proxy()
            .retry(reqwest::retry::never())
            .redirect(reqwest::redirect::Policy::none())
            .default_headers(headers)
            .timeout(Duration::from_secs(10))
            .build()
            .map_err(|_| unavailable())?;
        // No caller-selected session, even if a connection came from a workspace file.
        let digest = match row.config["pairing_attempt"].as_str() {
            Some(attempt) => crate::content_hash(&json!([row.workspace_id, row.id, attempt])),
            None => crate::content_hash(&json!([row.workspace_id, row.id])),
        };
        Ok(Self {
            client,
            origin: format!("http://127.0.0.1:{port}/api"),
            name: format!("chausar_{}", &digest[..32]),
        })
    }

    pub(crate) fn load(ctx: &Ctx, row: &Connection) -> Result<Option<Self>> {
        let Some(secret) = ctx.k.vault().get(&key(row))? else { return Ok(None) };
        let port = row.config["port"].as_u64().and_then(|n| u16::try_from(n).ok()).ok_or_else(expired)?;
        Self::new(row, port, &secret).map(Some)
    }

    pub(crate) fn grant(ctx: &Ctx, db: &Db, row: &Connection) -> Result<String> {
        ctx.k.vault().versioned_in(db, &key(row))?.map(|(_, version)| version).ok_or_else(expired)
    }

    fn session(&self) -> String {
        format!("{}/sessions/{}", self.origin, self.name)
    }

    async fn get(&self, url: String, limit: usize) -> Result<Value> {
        let response = self
            .client
            .get(url)
            .header("Accept", "application/json")
            .send()
            .await
            .map_err(|_| unavailable())?;
        match response.status() {
            StatusCode::NOT_FOUND => return Err(expired()),
            StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN => return Err(refused()),
            StatusCode::OK => {}
            _ => return Err(unavailable()),
        }
        Self::body(response, limit).await
    }

    async fn body(mut response: reqwest::Response, limit: usize) -> Result<Value> {
        let mut body = Vec::new();
        while let Some(chunk) = response.chunk().await.map_err(|_| unavailable())? {
            if body.len() + chunk.len() > limit {
                return Err(unavailable());
            }
            body.extend_from_slice(&chunk);
        }
        serde_json::from_slice(&body).map_err(|_| unavailable())
    }

    pub(super) async fn create(&self, ctx: &Ctx, row: &Connection, attempt: &str) -> Result<()> {
        let request = self.client.post(format!("{}/sessions", self.origin)).json(&json!({
            "name":self.name,
            "config": {
                "metadata":{"chausar_pairing_attempt":attempt},
                "gows":{"storage":{
                    "messages":true, "groups":false, "contacts":false,
                    "labels":false, "messageSecrets":false,
                }},
                "ignore":{"groups":true,"status":true,"broadcast":true,"channels":true}
            }
        }));
        ctx.external(
            "connections.finish",
            &create_key(row, attempt),
            "Start WhatsApp device pairing",
            json!({"connection_id":row.id,"attempt":attempt}),
            || async {
                match request.send().await {
                    Ok(r) if r.status().is_success() => Dispatch::Confirmed(json!({"created":true})),
                    Ok(r) if matches!(r.status(), StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN) => {
                        Dispatch::Rejected(refused())
                    }
                    Err(e) if e.is_connect() => Dispatch::Rejected(unavailable()),
                    _ => Dispatch::Unknown(unavailable().message),
                }
            },
        )
        .await?;
        Ok(())
    }

    pub(super) fn session_name(&self) -> &str {
        &self.name
    }

    pub(super) async fn pairing_session(&self, attempt: Option<&str>) -> Result<PairingSession> {
        let response = self
            .client
            .get(self.session())
            .header("Accept", "application/json")
            .send()
            .await
            .map_err(|_| unavailable())?;
        match response.status() {
            StatusCode::NOT_FOUND => return Ok(PairingSession::Absent),
            StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN => return Err(refused()),
            StatusCode::OK => {}
            _ => return Err(unavailable()),
        }
        let value = Self::body(response, 64 * 1024).await?;
        if value["name"] == self.name
            && attempt.is_some_and(|id| value["config"]["metadata"]["chausar_pairing_attempt"] == id)
        {
            Ok(PairingSession::Matches)
        } else {
            Ok(PairingSession::Other)
        }
    }

    pub(super) async fn delete_pairing(
        &self,
        ctx: &Ctx,
        row: &Connection,
        attempt: &str,
        key: &str,
    ) -> Result<()> {
        ctx.external(
            "connections.whatsapp_pair",
            key,
            "Clear an interrupted WhatsApp pairing",
            json!({"connection_id":row.id,"attempt":attempt}),
            || async {
                match self.client.request(Method::DELETE, self.session()).send().await {
                    Ok(r) if r.status().is_success() || r.status() == StatusCode::NOT_FOUND => {
                        Dispatch::Confirmed(json!({"accepted":true}))
                    }
                    Ok(r) if matches!(r.status(), StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN) => {
                        Dispatch::Rejected(refused())
                    }
                    _ => Dispatch::Unknown(unavailable().message),
                }
            },
        )
        .await?;
        Ok(())
    }

    /// DELETE also logs out and stops a running session. No automatic replays.
    pub(super) async fn delete(&self, ctx: &Ctx, row: &Connection) -> Result<()> {
        ctx.external(
            "connections.remove",
            &format!("whatsapp:delete:{}", row.id),
            "Unlink the WhatsApp device",
            json!({"connection_id":row.id}),
            || async {
                match self.client.request(Method::DELETE, self.session()).send().await {
                    Ok(r) if r.status().is_success() || r.status() == StatusCode::NOT_FOUND => {
                        Dispatch::Confirmed(json!({"deleted":true}))
                    }
                    Ok(r) if r.status().is_client_error() => Dispatch::Rejected(refused()),
                    _ => Dispatch::Unknown(unavailable().message),
                }
            },
        )
        .await?;
        Ok(())
    }

    pub(super) async fn status(&self) -> Result<Status> {
        self.session_status(false).await
    }

    async fn session_status(&self, sending: bool) -> Result<Status> {
        let value = self.get(self.session(), 64 * 1024).await?;
        if value["name"] != self.name {
            return Err(expired());
        }
        match value["status"].as_str() {
            Some("STARTING") => Ok(Status::Starting),
            Some("FAILED" | "STOPPED") => Ok(Status::Ended),
            Some("PASSKEY_REQUIRED" | "PASSKEY_CONFIRMATION_REQUIRED") => Err(Error::invalid(
                "WhatsApp needs a passkey or confirmation code. This connection supports QR pairing only. Cancel setup.",
            )),
            Some("SCAN_QR_CODE" | "WORKING") if value["engine"]["engine"] != "GOWS" => Err(unavailable()),
            Some("SCAN_QR_CODE") => Ok(Status::Scan),
            Some("WORKING") => {
                let Some(number) = value["me"]["id"].as_str().and_then(|id| id.strip_suffix("@c.us")) else {
                    return Ok(Status::Starting);
                };
                if !(5..=15).contains(&number.len()) || !number.bytes().all(|b| b.is_ascii_digit()) {
                    return Err(expired());
                }
                if sending && value["config"]["ignore"]["groups"] != true {
                    return Err(Error::new(
                        Code::NotAllowedNow,
                        "This WhatsApp session cannot confirm that groups are disabled. Reply on your phone.",
                    ));
                }
                Ok(Status::Working(Identity {
                    id: number.into(),
                    name: format!("+{number}"),
                    handle: Some(format!("+{number}")),
                    email: None,
                }))
            }
            _ => Err(unavailable()),
        }
    }

    pub(super) async fn verify(&self, row: &Connection) -> Result<Identity> {
        match self.status().await? {
            Status::Working(who) if row.account.as_ref() == Some(&who) => Ok(who),
            Status::Starting => Err(unavailable()),
            _ => Err(expired()),
        }
    }

    pub(crate) async fn check_sender(&self, row: &Connection) -> Result<()> {
        match self.session_status(true).await? {
            Status::Working(who) if row.account.as_ref() == Some(&who) => Ok(()),
            Status::Starting => Err(unavailable()),
            _ => Err(expired()),
        }
    }

    pub(crate) fn reply(&self, chat: &str, text: &str, file: Option<&OutFile>) -> RequestBuilder {
        // WAHA's sendFile accepts inline base64 and a caption in one document message.
        // The bridge never receives a local path or a URL to fetch.
        let (method, body) = match file {
            Some(file) => (
                "sendFile",
                json!({
                    "session":self.name, "chatId":chat, "caption":text,
                    "file":{"mimetype":file.mime, "filename":file.name, "data":file.base64}
                }),
            ),
            None => (
                "sendText",
                json!({
                    "session":self.name, "chatId":chat, "text":text, "linkPreview":false
                }),
            ),
        };
        self.client.post(format!("{}/{method}", self.origin)).json(&body)
    }

    // Only a full, matching echo can prove acceptance. Never keep a raw bridge
    // response, follow a redirect or try another endpoint after a POST.
    pub(crate) async fn send_reply(
        &self,
        request: RequestBuilder,
        from: &str,
        chat: &str,
        text: &str,
        file: Option<&OutFile>,
    ) -> Dispatch {
        let unknown = || Dispatch::Unknown("Check this reply in WhatsApp before writing again.".into());
        let response = request.send().await;
        let response = match response {
            Ok(r) if r.status().is_success() => r,
            Ok(r) if matches!(r.status(), StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN) => {
                return Dispatch::Rejected(refused());
            }
            Err(e) if e.is_connect() => return Dispatch::Rejected(unavailable()),
            _ => return unknown(),
        };
        let Ok(m) = Self::body(response, 128 * 1024).await else { return unknown() };
        let Some(id) = m["id"].as_str().filter(|id| inbox::valid_id(id)) else { return unknown() };
        let Some(stanza) = id.strip_prefix(&format!("true_{chat}_")).filter(|id| inbox::valid_id(id)) else {
            return unknown();
        };
        let media = match file {
            Some(file) => {
                m["hasMedia"] == true
                    && (m["media"].is_null() || m["media"].is_object())
                    && (m["media"]["filename"].is_null() || m["media"]["filename"] == file.name)
                    && (m["media"]["mimetype"].is_null() || m["media"]["mimetype"] == file.mime)
            }
            None => m["hasMedia"] == false && m["media"].is_null(),
        };
        if m["fromMe"] != true
            || m["from"] != from
            || m["to"] != chat
            || m["body"] != text
            || !media
            || !m["participant"].is_null()
            || (!m["isGroup"].is_null() && m["isGroup"] != false)
            || (!m["chatId"].is_null() && m["chatId"] != chat)
            || (!m["session"].is_null() && m["session"] != self.name)
            || m["ack"].as_i64().is_some_and(|ack| ack < 0)
        {
            return unknown();
        }
        Dispatch::Confirmed(
            json!({"id": inbox::external(chat,id), "whatsapp_stanza":inbox::external(chat,stanza)}),
        )
    }

    pub(super) async fn qr(&self) -> Result<String> {
        let data =
            self.get(format!("{}/{}/auth/qr?format=image", self.origin, self.name), 256 * 1024).await?;
        let png = data["data"].as_str().ok_or_else(unavailable)?;
        if data["mimetype"] != "image/png"
            || !STANDARD.decode(png).is_ok_and(|b| b.starts_with(b"\x89PNG\r\n\x1a\n"))
        {
            return Err(unavailable());
        }
        Ok(png.into())
    }

    pub(super) async fn messages(&self, since: i64, chat: &str, include_sent: bool) -> Result<Value> {
        let incoming = if include_sent && chat != "all" { "" } else { "&filter.fromMe=false" };
        let url = format!(
            "{}/{}/chats/{chat}/messages?limit={}&downloadMedia=false{incoming}&filter.timestamp.gte={since}",
            self.origin,
            self.name,
            inbox::MESSAGE_LIMIT,
        );
        self.get(url, 4 * 1024 * 1024).await
    }

    pub(super) async fn history_page(
        &self,
        since: i64,
        until: i64,
        chat: &str,
        include_sent: bool,
        offset: usize,
    ) -> Result<Value> {
        let incoming = if include_sent && chat != "all" { "" } else { "&filter.fromMe=false" };
        let url = format!(
            "{}/{}/chats/{chat}/messages?limit={}&offset={offset}&sortBy=timestamp&sortOrder=desc&downloadMedia=false{incoming}&filter.timestamp.gte={since}&filter.timestamp.lte={until}",
            self.origin,
            self.name,
            inbox::MESSAGE_LIMIT,
        );
        self.get(url, 4 * 1024 * 1024).await
    }
}
