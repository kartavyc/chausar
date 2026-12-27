//! Delegated Microsoft Graph access to same-tenant, one-to-one Teams text chats.

use super::*;
use crate::{
    connection::{self, ConnectionState},
    poll::teams::Enrollment,
};
use chausar_kernel::{Ctx, Dispatch, Ms, Secret};
use std::sync::LazyLock;
use url::Url;

pub(crate) const ID: &str = "teams";
const NAME: &str = "Microsoft Teams";
const LOGIN: &str = "https://login.microsoftonline.com/organizations/oauth2/v2.0";
const MAX_RESPONSE_BYTES: usize = 4 * 1024 * 1024;
const MAX_PASS_BYTES: usize = 8 * 1024 * 1024;
const PERMISSIONS: [&str; 3] = ["User.Read", "Chat.Read", "ChatMessage.Send"];
const UNKNOWN: &str =
    "Check the other service, then mark it as done or not done. Chausar will not repeat it until then.";
static HTTP: LazyLock<reqwest::Client> = LazyLock::new(|| {
    reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(std::time::Duration::from_secs(30))
        .build()
        .expect("Teams HTTP client")
});

pub struct Teams(Manifest);

impl Teams {
    pub fn new() -> Self {
        let scopes = vec![
            ScopeNote {
                scope: "User.Read".into(),
                why: "Check which Microsoft account is connected.".into(),
            },
            ScopeNote {
                scope: "Chat.Read".into(),
                why: "Read new messages from your one-to-one chats.".into(),
            },
            ScopeNote { scope: "ChatMessage.Send".into(), why: "Send a reviewed reply as you.".into() },
            scope("offline_access", "Stay signed in without asking every hour."),
        ];
        Self(Manifest {
            id: ID.into(),
            name: NAME.into(),
            enables: "Bring new one-to-one Teams text messages into Inbox and review replies before sending."
                .into(),
            category: "messaging".into(),
            sign_in: vec![SignIn {
                kind: SignInKind::Oauth,
                title: "Sign in with Microsoft".into(),
                fields: vec![Field::text(
                    "client_id",
                    "Application (client) ID",
                    "From your app registration in the Microsoft Entra admin center.",
                )],
                oauth: Some(OauthSpec {
                    authorize_url: format!("{LOGIN}/authorize"),
                    token_url: format!("{LOGIN}/token"),
                    device_url: None,
                    scopes: scopes.iter().map(|s| s.scope.clone()).collect(),
                    extra: vec![("prompt".into(), "select_account".into())],
                    owner_client: true,
                }),
            }],
            scopes,
            setup: strings(&[
                "Register an app in the Microsoft Entra admin center for work or school accounts.",
                "Under Authentication, add Mobile and desktop applications with the redirect address http://localhost.",
                "Under API permissions, add delegated Microsoft Graph permissions User.Read, Chat.Read and ChatMessage.Send. Your organisation may require admin consent.",
                "Paste the Application (client) ID, sign in, then switch on Teams inbox sync.",
            ]),
            cost: "Requires a work or school account with Microsoft Teams access.".into(),
            capabilities: strings(&["read Teams direct messages", "reply to Teams direct messages"]),
            triggers: strings(&["message received"]),
            alternatives: vec![],
            keywords: strings(&["teams", "microsoft", "direct messages", "chat"]),
            verification: Verification::Untested,
            verification_note: Some("Microsoft Teams has not been checked with a live account.".into()),
            docs_url: "https://learn.microsoft.com/en-us/graph/api/resources/chat".into(),
            base_url: "https://graph.microsoft.com/v1.0".into(),
            verbs: vec![],
        })
    }
}

pub(crate) fn owner(ctx: &Ctx) -> Result<()> {
    if !matches!(ctx.actor, chausar_kernel::Actor::Owner) {
        return Err(owner_required());
    }
    Ok(())
}

pub(crate) fn owner_required() -> Error {
    Error::new(Code::Denied, "Only the owner can manage Teams inbox sync and replies.")
}

pub(crate) fn auth() -> Error {
    Error::new(Code::AuthRequired, "Connect the original Microsoft Teams work or school account.")
        .recovery("Sign in again and check the delegated permissions in Microsoft Entra.")
}

pub(crate) fn changed() -> Error {
    Error::conflict("Check the latest Teams conversation and connected account, then review the reply again.")
}

pub(crate) fn read_only() -> Error {
    Error::invalid("Review and send one-to-one Teams replies from Inbox.")
}

fn unavailable() -> Error {
    Error::unavailable("Microsoft Teams did not return a usable chat response. Try again shortly.")
}

fn guid(value: &Value) -> Option<String> {
    let parsed = uuid::Uuid::parse_str(value.as_str()?).ok()?;
    (!parsed.is_nil()).then(|| parsed.hyphenated().to_string())
}

fn opaque(value: &Value) -> Option<&str> {
    value.as_str().filter(|id| {
        !id.is_empty()
            && id.len() <= 256
            && id.bytes().all(|b| b.is_ascii_alphanumeric() || b"-_:@.".contains(&b))
            && !matches!(*id, "." | "..")
    })
}

fn label(v: &Value) -> Option<String> {
    v.as_str().map(str::trim).filter(|s| !s.is_empty()).map(|s| s.chars().take(256).collect())
}

pub(crate) struct Graph<'a> {
    conn: &'a Conn,
    token: Secret,
}

impl<'a> Graph<'a> {
    pub(crate) async fn open(conn: &'a Conn) -> Result<Self> {
        let check = || {
            conn.ctx.read(|db| {
                let current = connection::get(db, &conn.row.workspace_id, &conn.row.id)?;
                crate::mcp::restrictions::require_personal(db, &conn.row.workspace_id)?;
                if current.state != conn.row.state
                    || current.updated_at != conn.row.updated_at
                    || !connection::free(&current)
                    || !matches!(
                        current.state,
                        ConnectionState::SigningIn | ConnectionState::Ready | ConnectionState::NeedsAttention
                    )
                    || !PERMISSIONS.iter().all(|scope| {
                        current.scopes.iter().any(|given| {
                            given
                                .strip_prefix("https://graph.microsoft.com/")
                                .unwrap_or(given)
                                .eq_ignore_ascii_case(scope)
                        })
                    })
                {
                    return Err(auth());
                }
                Ok(())
            })
        };
        check()?;
        let token = conn.bearer().await?;
        check()?;
        Ok(Self { conn, token })
    }

    fn endpoint(&self, tail: &[&str]) -> Result<Url> {
        let base = self.conn.hub.base_override(ID).unwrap_or_else(|| self.conn.manifest.base_url.clone());
        chausar_net::secret::may_carry_text(&base)?;
        let mut url = Url::parse(&base).map_err(|_| unavailable())?;
        url.path_segments_mut().map_err(|_| unavailable())?.pop_if_empty().extend(tail);
        Ok(url)
    }

    fn request(&self, method: reqwest::Method, url: Url) -> reqwest::RequestBuilder {
        self.conn.timed(HTTP.request(method, url).bearer_auth(self.token.expose()))
    }

    async fn get(&self, url: Url) -> Result<Value> {
        let response = self
            .request(reqwest::Method::GET, url)
            .send()
            .await
            .map_err(|e| crate::http::transport(NAME, e.without_url()))?;
        match response.status().as_u16() {
            401 | 403 => Err(auth()),
            code if !(200..300).contains(&code) => Err(status(&response)),
            _ => bounded_json(response).await,
        }
    }

    pub(crate) async fn account(&self) -> Result<Identity> {
        let v = self.get(self.endpoint(&["me"])?).await?;
        let id = guid(&v["id"]).ok_or_else(auth)?;
        let email = label(&v["userPrincipalName"]).ok_or_else(auth)?;
        Ok(Identity {
            id,
            name: label(&v["displayName"]).unwrap_or_else(|| email.clone()),
            email: Some(email),
            handle: None,
        })
    }

    pub(crate) async fn verify_account(&self) -> Result<Identity> {
        let actual = self.account().await?;
        if self.conn.row.account.as_ref().is_none_or(|saved| saved.id != actual.id) {
            return Err(auth());
        }
        Ok(actual)
    }

    fn chats_url(&self, expanded: bool, top: &str) -> Result<Url> {
        let mut url = self.endpoint(&["me", "chats"])?;
        url.query_pairs_mut().append_pair("$top", top);
        if expanded {
            url.query_pairs_mut().append_pair("$expand", "members");
        }
        Ok(url)
    }

    pub(crate) async fn check_access(&self) -> Result<()> {
        let response = self.get(self.chats_url(false, "1")?).await?;
        values(&response)?;
        Ok(())
    }

    async fn pages(
        &self,
        endpoint: Url,
        remaining: &mut usize,
        enrollment: &str,
        mut visit: impl FnMut(&[Value]) -> Result<()>,
    ) -> Result<()> {
        let mut next = endpoint.clone();
        loop {
            if *remaining == 0 {
                return Err(Error::unavailable(
                    "Microsoft Teams returned too many pages to check in one pass.",
                ));
            }
            *remaining -= 1;
            self.conn.ctx.read(|db| {
                let row = connection::get(db, &self.conn.row.workspace_id, &self.conn.row.id)?;
                let cursor = connection::cursor(db, &row.id)?;
                if row.state != self.conn.row.state
                    || !connection::free(&row)
                    || crate::poll::teams::enrollment(cursor, &row).is_none_or(|on| on.id != enrollment)
                {
                    return Err(changed());
                }
                crate::mcp::restrictions::require_personal(db, &row.workspace_id)
            })?;
            let page = self.get(next).await?;
            visit(values(&page)?)?;
            if page["@odata.nextLink"].is_null() {
                return Ok(());
            }
            next = continuation(&endpoint, page["@odata.nextLink"].as_str().ok_or_else(unavailable)?)?;
        }
    }

    pub(crate) async fn scan(
        &self,
        account: &str,
        after: Ms,
        through: Ms,
        enrollment: &Enrollment,
    ) -> Result<Vec<Inbound>> {
        let mut remaining = 160;
        let mut chats = std::collections::BTreeMap::new();
        self.pages(self.chats_url(true, "50")?, &mut remaining, &enrollment.id, |values| {
            for row in values {
                if let Some(chat) = DirectChat::read(row, account) {
                    if chats.insert(chat.id.clone(), chat.clone()).is_some_and(|prior| prior != chat) {
                        return Err(unavailable());
                    }
                }
            }
            Ok(())
        })
        .await?;

        let mut items = Vec::new();
        let mut bytes = 0;
        let since = chrono::DateTime::from_timestamp_millis(after).ok_or_else(unavailable)?.to_rfc3339();
        for chat in chats.values() {
            let mut url = self.messages_url(&chat.id, "50", "lastModifiedDateTime desc")?;
            url.query_pairs_mut().append_pair("$filter", &format!("lastModifiedDateTime gt {since}"));
            self.pages(url, &mut remaining, &enrollment.id, |values| {
                for v in values {
                    if let Some(item) = chat.inbound(v, &enrollment.id) {
                        let changed = v["lastModifiedDateTime"]
                            .as_str()
                            .and_then(rfc3339)
                            .max(item.meta["teams_edited_at"].as_i64())
                            .unwrap_or(item.sent_at);
                        if item.sent_at <= enrollment.after
                            || item.sent_at > through
                            || changed <= after
                            || changed > through
                        {
                            continue;
                        }
                        bytes += item.text.len();
                        if bytes > MAX_PASS_BYTES {
                            return Err(unavailable());
                        }
                        items.push(item);
                    }
                }
                Ok(())
            })
            .await?;
        }
        items.sort_by(|a, b| {
            (a.sent_at, &a.external_id, a.meta["teams_edited_at"].as_i64()).cmp(&(
                b.sent_at,
                &b.external_id,
                b.meta["teams_edited_at"].as_i64(),
            ))
        });
        Ok(items)
    }

    fn messages_url(&self, id: &str, top: &str, order: &str) -> Result<Url> {
        let mut url = self.endpoint(&["chats", id, "messages"])?;
        url.query_pairs_mut().append_pair("$orderby", order).append_pair("$top", top);
        Ok(url)
    }

    pub(crate) async fn latest(&self, account: &str, id: &str, enrollment: &str) -> Result<Inbound> {
        let mut chat = self.get(self.endpoint(&["chats", id])?).await?;
        if chat["id"] != id || chat["chatType"] != "oneOnOne" {
            return Err(changed());
        }
        let members = self.get(self.endpoint(&["chats", id, "members"])?).await?;
        if !members["@odata.nextLink"].is_null() {
            return Err(changed());
        }
        chat["members"] = members["value"].clone();
        let chat = DirectChat::read(&chat, account).ok_or_else(changed)?;
        let response = self.get(self.messages_url(id, "1", "createdDateTime desc")?).await?;
        let [latest] = values(&response)? else { return Err(changed()) };
        chat.inbound(latest, enrollment).ok_or_else(changed)
    }

    pub(crate) async fn send_reply(&self, chat: &str, text: &str) -> Dispatch {
        let url = match self.endpoint(&["chats", chat, "messages"]) {
            Ok(url) => url,
            Err(e) => return Dispatch::Rejected(e),
        };
        let posted = self
            .request(reqwest::Method::POST, url)
            .json(&json!({"body":{"contentType":"text","content":text}}))
            .send()
            .await;
        let response = match posted {
            Ok(r) => r,
            Err(e) if e.is_connect() || e.is_builder() => {
                return Dispatch::Rejected(crate::http::transport(NAME, e.without_url()));
            }
            Err(_) => return Dispatch::Unknown(UNKNOWN.into()),
        };
        match response.status().as_u16() {
            201 => {}
            401 | 403 => return Dispatch::Rejected(auth()),
            400 | 404 | 410 | 422 | 429 => return Dispatch::Rejected(status(&response)),
            _ => return Dispatch::Unknown(UNKNOWN.into()),
        }
        if let Ok(v) = bounded_json(response).await
            && let Some(id) = opaque(&v["id"])
            && v["chatId"] == chat
            && guid(&v["from"]["user"]["id"]).as_ref() == self.conn.row.account.as_ref().map(|a| &a.id)
        {
            return Dispatch::Confirmed(json!({"id": message_key(chat, id)}));
        }
        Dispatch::Unknown(UNKNOWN.into())
    }
}

async fn bounded_json(mut response: reqwest::Response) -> Result<Value> {
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(|_| unavailable())? {
        if bytes.len() + chunk.len() > MAX_RESPONSE_BYTES {
            return Err(unavailable());
        }
        bytes.extend_from_slice(&chunk);
    }
    serde_json::from_slice(&bytes).map_err(|_| unavailable())
}

fn status(response: &reqwest::Response) -> Error {
    let retry =
        response.headers().get("retry-after").and_then(|v| v.to_str().ok()).and_then(|v| v.parse().ok());
    crate::http::status(NAME, ID, response.status().as_u16(), "", retry)
}

fn values(v: &Value) -> Result<&[Value]> {
    v["value"].as_array().map(Vec::as_slice).ok_or_else(unavailable)
}

fn continuation(endpoint: &Url, link: &str) -> Result<Url> {
    let url = Url::parse(link).map_err(|_| unavailable())?;
    let path = |url: &Url| {
        url.path_segments()
            .into_iter()
            .flatten()
            .map(|segment| {
                let escaped = format!("path={}", segment.replace('+', "%2B").replace('&', "%26"));
                url::form_urlencoded::parse(escaped.as_bytes()).next().map(|(_, value)| value.into_owned())
            })
            .collect::<Vec<_>>()
    };
    if endpoint.origin() != url.origin()
        || path(endpoint) != path(&url)
        || !url.username().is_empty()
        || url.password().is_some()
        || url.fragment().is_some()
        || url.query().is_none_or(str::is_empty)
    {
        return Err(unavailable());
    }
    Ok(url)
}

#[derive(Clone, PartialEq)]
struct DirectChat {
    id: String,
    peer: String,
    name: Option<String>,
    tenant: String,
}

impl DirectChat {
    fn read(chat: &Value, account: &str) -> Option<Self> {
        if chat["chatType"] != "oneOnOne" || !chat["members@odata.nextLink"].is_null() {
            return None;
        }
        let [a, b] = chat["members"].as_array()?.as_slice() else { return None };
        if [a, b].iter().any(|m| m["@odata.type"] != "#microsoft.graph.aadUserConversationMember") {
            return None;
        }
        let (a_id, b_id) = (guid(&a["userId"])?, guid(&b["userId"])?);
        let tenant = guid(&a["tenantId"])?;
        if a_id == b_id || guid(&b["tenantId"])? != tenant {
            return None;
        }
        let (peer, member) = if a_id == account {
            (b_id, b)
        } else if b_id == account {
            (a_id, a)
        } else {
            return None;
        };
        Some(Self { id: opaque(&chat["id"])?.into(), peer, name: label(&member["displayName"]), tenant })
    }

    fn inbound(&self, v: &Value, enrollment: &str) -> Option<Inbound> {
        let sender = &v["from"]["user"];
        if v["messageType"] != "message"
            || v["chatId"] != self.id
            || !v["deletedDateTime"].is_null()
            || !v["from"]["application"].is_null()
            || !matches!(sender["userIdentityType"].as_str(), None | Some("aadUser"))
            || guid(&sender["id"])? != self.peer
            || (!sender["tenantId"].is_null() && guid(&sender["tenantId"])? != self.tenant)
        {
            return None;
        }
        let body = v["body"]["content"].as_str()?;
        if body.len() > 64_000 {
            return None;
        }
        let text = match v["body"]["contentType"].as_str()? {
            "text" => body.to_string(),
            "html" => mail_parser::html_to_text(body),
            _ => return None,
        };
        if text.trim().is_empty() {
            return None;
        }
        Some(Inbound {
            external_id: message_key(&self.id, opaque(&v["id"])?),
            thread: self.id.clone(),
            from: self.peer.clone(),
            from_name: self.name.clone(),
            sent_at: rfc3339(v["createdDateTime"].as_str()?)?,
            meta: json!({
                "teams_enrollment": enrollment,
                "teams_edited_at": v["lastEditedDateTime"].as_str().and_then(rfc3339),
                "teams_message": crate::content_hash(&json!([self.tenant, v["lastEditedDateTime"], v["body"]])),
            }),
            text,
            ..Default::default()
        })
    }
}

fn message_key(chat: &str, id: &str) -> String {
    // Graph message IDs are scoped to their chat.
    crate::content_hash(&json!([chat, id]))
}

#[async_trait::async_trait]
impl Connector for Teams {
    fn manifest(&self) -> &Manifest {
        &self.0
    }

    async fn identify(&self, c: &Conn) -> Result<Identity> {
        let graph = Graph::open(c).await?;
        let account = graph.account().await?;
        graph.check_access().await?;
        Ok(account)
    }

    async fn call(&self, _: &Conn, verb: &str, _: Value) -> Result<Value> {
        Err(unknown_verb(NAME, verb))
    }

    async fn poll(&self, c: &Conn, cursor: Option<Value>) -> Result<Option<Batch>> {
        crate::poll::teams::poll(c, cursor).await
    }
}
