//! WhatsApp Business through Meta's Cloud API: text inside the 24-hour service window, approved
//! templates outside it, delivery status and incoming messages by webhook.
//! Reference: https://developers.facebook.com/docs/whatsapp/cloud-api

use super::*;
use crate::connection;
use axum::body::Bytes;
use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::IntoResponse;
use chausar_kernel::{Actor, Kernel};
use hmac::{KeyInit, Mac};
use std::collections::HashMap;

pub struct WhatsApp(Manifest);

#[derive(Deserialize, JsonSchema)]
pub struct Send {
    /// Phone number in international format, digits only or with a leading +.
    pub to: String,
    #[serde(default)]
    pub text: Option<String>,
    /// Approved template; required when the person has not written in the last 24 hours.
    #[serde(default)]
    pub template: Option<crate::inbox::send::Template>,
    #[serde(default)]
    pub key: Option<String>,
    #[serde(default)]
    pub thread: Option<String>,
}
#[derive(Deserialize, JsonSchema)]
pub struct Templates {
    #[serde(default)]
    pub cursor: Option<String>,
}

impl WhatsApp {
    pub fn new() -> Self {
        WhatsApp(Manifest {
            id: "whatsapp".into(),
            name: "WhatsApp Business".into(),
            enables: "Message customers on WhatsApp from your business number, with delivery and read receipts.".into(),
            category: "messaging".into(),
            sign_in: vec![key_sign_in(
                SignInKind::ApiKey,
                "Cloud API credentials",
                vec![
                    Field::secret("token", "Access token", "A permanent system user token from Meta Business Settings, with whatsapp_business_messaging."),
                    Field::text("phone_number_id", "Phone number ID", "In the WhatsApp section of your Meta app, under API Setup."),
                    Field::text("business_account_id", "Business account ID", "Needed to list your approved templates.").optional(),
                    Field::secret("app_secret", "App secret", "From the Meta app's Basic settings. Used to check that webhook calls really come from Meta."),
                    Field::secret("verify_token", "Verify token", "Any phrase you choose. Paste the same phrase in the Meta webhook settings."),
                ],
            )],
            scopes: vec![
                scope("whatsapp_business_messaging", "Send and receive messages."),
                scope("whatsapp_business_management", "List approved message templates."),
            ],
            cost: "Meta charges per message for templates outside the 24-hour window; replies inside it are free. Check Meta's current rate card for your country.".into(),
            setup: strings(&[
                "Create a Meta app of type Business at developers.facebook.com and add the WhatsApp product.",
                "Verify your business in Meta Business Settings and add your phone number.",
                "Create a system user, give it the app, and generate a permanent token with whatsapp_business_messaging and whatsapp_business_management.",
                "Paste the token, phone number ID, business account ID, app secret and a verify phrase of your choice here.",
                "Incoming messages need a public web address: point the Meta webhook at https://<your engine address>/hooks/connect/whatsapp/<connection id> through a relay, with the same verify phrase, and subscribe to messages.",
                "Create message templates in WhatsApp Manager for anything you send more than 24 hours after a customer last wrote. Use the Utility category for reminders and invitations.",
            ]),
            capabilities: strings(&["send whatsapp messages", "send templates", "receive whatsapp messages", "delivery and read receipts"]),
            triggers: strings(&["message received", "message delivered", "message read"]),
            alternatives: strings(&["telegram", "gmail"]),
            keywords: strings(&["whatsapp", "message customers", "text customers", "phone", "chat"]),
            verification: Verification::Documented,
            verification_note: Some("Pricing changes dated 2026 are reported inconsistently; check Meta's rate card.".into()),
            docs_url: "https://developers.facebook.com/docs/whatsapp/cloud-api".into(),
            base_url: "https://graph.facebook.com/v23.0".into(),
            verbs: vec![
                verb::<Send>("send", "Send a WhatsApp message", Effect::Send, "Send text (inside 24 hours of their last message) or an approved template.").recipient("to").words("text"),
                verb::<Templates>("templates", "List message templates", Effect::Fetch, "Approved templates with their language and category."),
            ],
        })
    }
}

fn digits(s: &str) -> String {
    s.chars().filter(char::is_ascii_digit).collect()
}

#[async_trait::async_trait]
impl Connector for WhatsApp {
    fn manifest(&self) -> &Manifest {
        &self.0
    }
    async fn identify(&self, c: &Conn) -> Result<Identity> {
        let id =
            c.config_str("phone_number_id").ok_or_else(|| Error::invalid("Paste the phone number ID."))?;
        let token = c.secret("token")?;
        let v = c
            .send(
                c.http()
                    .get(format!("{}/{id}", c.base()))
                    .bearer_auth(token.expose())
                    .query(&[("fields", "display_phone_number,verified_name")]),
            )
            .await?;
        Ok(Identity {
            id: id.clone(),
            name: v["verified_name"].as_str().unwrap_or("WhatsApp number").into(),
            email: None,
            handle: v["display_phone_number"].as_str().map(str::to_string),
        })
    }
    async fn call(&self, c: &Conn, verb: &str, input: Value) -> Result<Value> {
        let token = c.secret("token")?;
        match verb {
            "send" => {
                let i: Send = parse(input)?;
                let id = c
                    .config_str("phone_number_id")
                    .ok_or_else(|| Error::invalid("Paste the phone number ID."))?;
                let to = digits(i.thread.as_deref().unwrap_or(&i.to));
                let body = match (&i.template, &i.text) {
                    (Some(t), _) => json!({
                        "messaging_product": "whatsapp", "to": to, "type": "template",
                        "template": {
                            "name": t.name, "language": { "code": t.language },
                            "components": if t.params.is_empty() { json!([]) } else {
                                json!([{ "type": "body", "parameters": t.params.iter().map(|p| json!({"type": "text", "text": p})).collect::<Vec<_>>() }])
                            },
                        },
                    }),
                    (None, Some(text)) => {
                        json!({ "messaging_product": "whatsapp", "to": to, "type": "text", "text": { "body": text, "preview_url": false } })
                    }
                    (None, None) => return Err(Error::invalid("Write a message or choose a template.")),
                };
                let v = c
                    .send(
                        c.http()
                            .post(format!("{}/{id}/messages", c.base()))
                            .bearer_auth(token.expose())
                            .json(&body),
                    )
                    .await?;
                let mid = v.pointer("/messages/0/id").and_then(Value::as_str).unwrap_or_default();
                Ok(json!({ "id": mid, "thread": to }))
            }
            "templates" => {
                let i: Templates = parse(input)?;
                let waba = c
                    .config_str("business_account_id")
                    .ok_or_else(|| Error::invalid("Add the business account ID to list templates."))?;
                let mut q = vec![
                    ("fields", "name,language,category,status,components".to_string()),
                    ("limit", "100".to_string()),
                ];
                if let Some(a) = i.cursor {
                    q.push(("after", a));
                }
                let v = c
                    .send(
                        c.http()
                            .get(format!("{}/{waba}/message_templates", c.base()))
                            .bearer_auth(token.expose())
                            .query(&q),
                    )
                    .await?;
                Ok(
                    json!({ "templates": v["data"], "next": v.pointer("/paging/cursors/after").filter(|_| v.pointer("/paging/next").is_some()) }),
                )
            }
            v => Err(unknown_verb(&self.0.name, v)),
        }
    }
}

/// Parse a webhook body into messages and delivery news.
pub fn parse_webhook(body: &Value) -> Vec<Inbound> {
    let mut out = Vec::new();
    for change in body["entry"]
        .as_array()
        .into_iter()
        .flatten()
        .flat_map(|e| e["changes"].as_array().into_iter().flatten())
    {
        let v = &change["value"];
        let names: HashMap<String, String> = v["contacts"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|c| {
                Some((c["wa_id"].as_str()?.to_string(), c.pointer("/profile/name")?.as_str()?.to_string()))
            })
            .collect();
        for m in v["messages"].as_array().into_iter().flatten() {
            let from = m["from"].as_str().unwrap_or_default().to_string();
            let text = match m["type"].as_str() {
                Some("text") => {
                    m.pointer("/text/body").and_then(Value::as_str).unwrap_or_default().to_string()
                }
                Some("button") => {
                    m.pointer("/button/text").and_then(Value::as_str).unwrap_or_default().to_string()
                }
                Some("interactive") => m
                    .pointer("/interactive/button_reply/title")
                    .or(m.pointer("/interactive/list_reply/title"))
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_string(),
                Some(other) => m
                    .pointer(&format!("/{other}/caption"))
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_string(),
                None => String::new(),
            };
            let mut attachments = Vec::new();
            for kind in ["image", "document", "audio", "video"] {
                if let Some(a) = m.get(kind) {
                    attachments.push(crate::connector::Attachment {
                        name: a["filename"].as_str().unwrap_or(kind).into(),
                        mime: a["mime_type"].as_str().unwrap_or("application/octet-stream").into(),
                        size: 0,
                        reference: a["id"].as_str().map(str::to_string),
                    });
                }
            }
            // Keep only identifiers from the reply context, never a quoted body.
            let mut meta = json!({
                "context_id": m["context"]["id"].as_str(),
                "phone_number_id": v["metadata"]["phone_number_id"].as_str(),
            });
            if m["type"] != "text"
                || m["context"]["forwarded"] == true
                || m["context"]["frequently_forwarded"] == true
                || m["context"]["from"].as_str().is_some_and(|author| author != from)
                || !m["group_id"].is_null()
            {
                meta["pairing_excluded"] = json!(true);
            }
            out.push(Inbound {
                external_id: m["id"].as_str().unwrap_or_default().into(),
                // Keyed as a message sent to them is (`inbox::ingest::normalise`), so the person who
                // wrote first and the reply to them are one conversation, and its 24 hours count.
                thread: format!("+{from}"),
                from: format!("+{from}"),
                from_name: names.get(&from).cloned(),
                text,
                sent_at: m["timestamp"].as_str().and_then(|t| t.parse::<i64>().ok()).unwrap_or(0) * 1000,
                attachments,
                meta,
                ..Default::default()
            });
        }
        for s in v["statuses"].as_array().into_iter().flatten() {
            out.push(Inbound {
                external_id: s["id"].as_str().unwrap_or_default().into(),
                status: s["status"].as_str().map(str::to_string),
                sent_at: s["timestamp"].as_str().and_then(|t| t.parse::<i64>().ok()).unwrap_or(0) * 1000,
                meta: json!({ "errors": s["errors"] }),
                ..Default::default()
            });
        }
    }
    out
}

/// `X-Hub-Signature-256: sha256=<hex hmac of the raw body with the app secret>`.
pub fn signature_ok(secret: &str, body: &[u8], header: Option<&str>) -> bool {
    let Some(sig) = header.and_then(|h| h.strip_prefix("sha256=")) else { return false };
    let Ok(want) = hex::decode(sig) else { return false };
    let Ok(mut mac) = hmac::Hmac::<sha2::Sha256>::new_from_slice(secret.as_bytes()) else { return false };
    mac.update(body);
    mac.verify_slice(&want).is_ok()
}

fn conn_ctx(k: &Kernel, id: &str) -> Option<(chausar_kernel::Ctx, connection::Connection)> {
    let row = k.db().read(|c| connection::get_any(c, id)).ok()?;
    if row.connector != "whatsapp" {
        return None;
    }
    Some((k.ctx(Actor::system("whatsapp"), Some(&row.workspace_id)), row))
}

async fn verify(
    State(k): State<Kernel>,
    Path(id): Path<String>,
    Query(q): Query<HashMap<String, String>>,
) -> impl IntoResponse {
    let Some((_, row)) = conn_ctx(&k, &id) else { return (StatusCode::NOT_FOUND, String::new()) };
    let want = k.vault().get(&connection::secret_name(&row.id, "verify_token")).ok().flatten();
    let ok = q.get("hub.mode").map(String::as_str) == Some("subscribe")
        && want.is_some_and(|w| q.get("hub.verify_token").is_some_and(|t| t == w.expose()));
    if ok {
        (StatusCode::OK, q.get("hub.challenge").cloned().unwrap_or_default())
    } else {
        (StatusCode::FORBIDDEN, String::new())
    }
}

async fn receive(
    State(k): State<Kernel>,
    Path(id): Path<String>,
    headers: HeaderMap,
    body: Bytes,
) -> StatusCode {
    let Some((ctx, row)) = conn_ctx(&k, &id) else { return StatusCode::NOT_FOUND };
    let key = connection::secret_name(&row.id, "app_secret");
    let Ok(Some((secret, revision))) = k.db().read(|db| k.vault().versioned_in(db, &key)) else {
        return StatusCode::FORBIDDEN;
    };
    let sig = headers.get("x-hub-signature-256").and_then(|h| h.to_str().ok());
    if !signature_ok(secret.expose(), &body, sig) {
        return StatusCode::FORBIDDEN;
    }
    let Ok(v) = serde_json::from_slice::<Value>(&body) else { return StatusCode::BAD_REQUEST };
    let items = parse_webhook(&v);
    match ctx.write(|tx| {
        if k.vault().revision_in(tx, &key)?.as_ref() != Some(&revision) {
            return Ok(StatusCode::FORBIDDEN);
        }
        crate::inbox::ingest::file_whatsapp(&ctx, tx, &row, &items)?;
        Ok(StatusCode::OK)
    }) {
        Ok(status) => status,
        // Meta retries on errors; the inbox table keeps retries from being filed twice.
        Err(_) => StatusCode::SERVICE_UNAVAILABLE,
    }
}

pub fn routes(k: &Kernel) -> axum::Router {
    axum::Router::new()
        .route("/hooks/connect/whatsapp/{id}", axum::routing::get(verify).post(receive))
        .with_state(k.clone())
}
