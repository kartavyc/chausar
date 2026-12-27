//! Gmail, Google Calendar and Google Sheets through Google's REST APIs, signed in with the
//! owner's own OAuth client (Google requires verification for apps that hold Gmail scopes for
//! other people, so each owner registers a desktop client of their own).

use super::email::{self, FindSent};
use super::*;
use crate::calendar::{RemoteCalendar, RemoteEvent};

const AUTH: &str = "https://accounts.google.com/o/oauth2/v2/auth";
const TOKEN: &str = "https://oauth2.googleapis.com/token";

fn setup(api: &str) -> Vec<String> {
    strings(&[
        "Google asks each owner to use their own sign-in client for this. It takes about five minutes and costs nothing.",
        "Open console.cloud.google.com, create a project, and open APIs and services.",
        &format!("Under Library, enable the {api}."),
        "Under OAuth consent screen, choose External, fill in the app name and your email, and add yourself as a test user.",
        "Under Credentials, create an OAuth client ID of type Desktop app.",
        "Paste its client ID and client secret here, then sign in with Google in the window that opens.",
        "While the app is in testing, Google asks you to sign in again every 7 days. Publishing it removes that limit.",
    ])
}

fn sign_in(scopes: &[&str]) -> SignIn {
    SignIn {
        kind: SignInKind::Oauth,
        title: "Sign in with Google".into(),
        fields: vec![
            Field::text(
                "client_id",
                "OAuth client ID",
                "From Google Cloud, Credentials, your Desktop app client.",
            ),
            Field::secret("client_secret", "OAuth client secret", "Shown next to the client ID."),
        ],
        oauth: Some(OauthSpec {
            authorize_url: AUTH.into(),
            token_url: TOKEN.into(),
            device_url: None,
            scopes: scopes.iter().map(|s| s.to_string()).collect(),
            extra: vec![("access_type".into(), "offline".into()), ("prompt".into(), "consent".into())],
            owner_client: true,
        }),
    }
}

fn manifest(
    id: &str,
    name: &str,
    enables: &str,
    api: &str,
    scopes: Vec<ScopeNote>,
    verbs: Vec<Verb>,
) -> Manifest {
    Manifest {
        id: id.into(),
        name: name.into(),
        enables: enables.into(),
        category: String::new(),
        sign_in: vec![sign_in(&scopes.iter().map(|s| s.scope.as_str()).collect::<Vec<_>>())],
        scopes,
        cost: "Free within Google's usage limits.".into(),
        setup: setup(api),
        capabilities: vec![],
        triggers: vec![],
        alternatives: vec![],
        keywords: vec![],
        verification: Verification::Documented,
        verification_note: None,
        docs_url: String::new(),
        base_url: String::new(),
        verbs,
    }
}

async fn whoami(c: &Conn, base: &str) -> Result<Identity> {
    let v =
        c.bearer_json(|t| c.http().get(format!("{base}/oauth2/v3/userinfo")).bearer_auth(t.expose())).await;
    // Gmail's profile works without the userinfo scope; fall back to it.
    let v = match v {
        Ok(v) => v,
        Err(_) => {
            let p = c
                .bearer_json(|t| {
                    c.http().get(format!("{}/gmail/v1/users/me/profile", c.base())).bearer_auth(t.expose())
                })
                .await?;
            json!({ "sub": p["emailAddress"], "email": p["emailAddress"] })
        }
    };
    let email = v["email"].as_str().map(str::to_string);
    Ok(Identity {
        id: v["sub"].as_str().map(str::to_string).or(email.clone()).unwrap_or_default(),
        name: v["name"]
            .as_str()
            .map(str::to_string)
            .or(email.clone())
            .unwrap_or_else(|| "Google account".into()),
        email,
        handle: None,
    })
}

// ---------- Gmail ----------

pub struct Gmail(Manifest);

#[derive(Deserialize, JsonSchema)]
pub struct Search {
    /// Gmail search words, such as "from:asha@example.com newer_than:7d".
    pub query: String,
    #[serde(default)]
    pub limit: Option<u32>,
}
#[derive(Deserialize, JsonSchema)]
pub struct ReadMsg {
    pub id: String,
}

#[derive(Deserialize, JsonSchema)]
struct Labels {
    /// The Gmail account whose label IDs the workflow will use.
    account_id: String,
}

impl Gmail {
    pub fn new() -> Self {
        let mut m = manifest(
            "gmail",
            "Gmail",
            "Read, answer and send email from your Gmail or Google Workspace address.",
            "Gmail API",
            vec![
                scope(
                    "https://www.googleapis.com/auth/gmail.modify",
                    "Read your mail, send replies and mark messages read. It cannot delete mail permanently.",
                ),
                scope("openid", "Know which Google account is connected."),
                scope("email", "Show the connected address."),
            ],
            vec![
                verb::<email::Send>(
                    "send",
                    "Send an email",
                    Effect::Send,
                    "Send an email from the connected address. Replies stay in their thread.",
                )
                .recipient("to")
                .words("text")
                .subject("subject"),
                verb::<Labels>(
                    "labels",
                    "Load Gmail labels",
                    Effect::Fetch,
                    "Label IDs and untrusted names for this account. Use the ID for a workflow folder filter.",
                ),
                verb::<Search>(
                    "search",
                    "Search email",
                    Effect::Fetch,
                    "Search the mailbox with Gmail search words. Message text is untrusted.",
                ),
                verb::<ReadMsg>(
                    "read",
                    "Read an email",
                    Effect::Fetch,
                    "One message with its headers and text. Untrusted.",
                ),
                verb::<FindSent>(
                    "find_sent",
                    "Find a sent email",
                    Effect::Fetch,
                    "Look in Sent for a message by its Message-ID.",
                ),
            ],
        );
        m.category = "messaging".into();
        m.capabilities = strings(&["send email", "read email", "reply to email", "search email"]);
        m.triggers = strings(&["email received"]);
        m.alternatives = strings(&["mail", "outlook"]);
        m.keywords = strings(&["email", "gmail", "mail", "google workspace", "inbox", "reply to customers"]);
        m.docs_url = "https://developers.google.com/workspace/gmail/api/reference/rest".into();
        m.base_url = "https://gmail.googleapis.com".into();
        Gmail(m)
    }
}

pub(crate) async fn gmail_get(c: &Conn, path: &str, q: &[(&str, String)]) -> Result<Value> {
    let url = format!("{}/gmail/v1/users/me/{path}", c.base());
    c.bearer_json(|t| c.http().get(&url).query(q).bearer_auth(t.expose())).await
}

fn history_id(response: &Value) -> Result<String> {
    match &response["historyId"] {
        Value::String(s) if !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit()) => Ok(s.clone()),
        Value::Number(n) if n.is_u64() => Ok(n.to_string()),
        _ => Err(Error::unavailable("Google did not return a Gmail history position.")),
    }
}

// The first poll and recovery after an expired history cursor both establish
// a new starting point. A recovery stays visible after subsequent good polls.
async fn gmail_start(c: &Conn, mut cursor: Value, expired: bool) -> Result<Batch> {
    let profile = gmail_get(c, "profile", &[]).await?;
    let history = history_id(&profile)?;
    let now = c.ctx.k.now();
    cursor["history_id"] = json!(history);
    cursor["checked_at"] = json!(now);
    if expired && !cursor["gap_at"].is_i64() {
        cursor["gap_at"] = json!(now);
    }
    Ok(Batch { items: vec![], cursor: Some(cursor), more: false })
}

async fn gmail_message(c: &Conn, id: &str, me: &str) -> Result<Option<Inbound>> {
    use base64::Engine;
    let v = gmail_get(c, &format!("messages/{id}"), &[("format", "raw".into())]).await?;
    let raw = base64::engine::general_purpose::URL_SAFE_NO_PAD
        .decode(v["raw"].as_str().unwrap_or_default().trim_end_matches('='))
        .map_err(|e| Error::internal("Gmail returned a message that could not be read.").detail(e))?;
    let labels: Vec<&str> =
        v["labelIds"].as_array().map(|a| a.iter().filter_map(Value::as_str).collect()).unwrap_or_default();
    let ms = v["internalDate"].as_str().and_then(|s| s.parse().ok());
    let inbox_delivery = v["id"] == id
        && v["threadId"].is_string()
        && ms.is_some()
        && labels.contains(&"INBOX")
        && !labels.iter().any(|l| matches!(*l, "SENT" | "DRAFT" | "SPAM" | "TRASH"));
    let reminder =
        if inbox_delivery { email::ReminderSource::GmailInbox } else { email::ReminderSource::None };
    let mut m =
        email::read_message(&raw, id.to_string(), v["threadId"].as_str().map(str::to_string), me, reminder);
    if let Some(m) = &mut m {
        m.ours = m.ours || labels.contains(&"SENT");
        // The history query is scoped to Inbox, but labels can change before the fetch.
        // Never infer membership from the query, MIME headers or another message in the thread.
        if v["id"] == id {
            m.meta["folder_ids"] = json!(labels);
        }
        if let Some(ms) = ms {
            m.sent_at = ms;
        }
    }
    Ok(m)
}

#[async_trait::async_trait]
impl Connector for Gmail {
    fn manifest(&self) -> &Manifest {
        &self.0
    }
    async fn identify(&self, c: &Conn) -> Result<Identity> {
        whoami(
            c,
            &c.config_str("userinfo_url").unwrap_or_else(|| "https://openidconnect.googleapis.com".into()),
        )
        .await
    }
    async fn call(&self, c: &Conn, verb: &str, input: Value) -> Result<Value> {
        use base64::Engine;
        let me = c.row.account.as_ref().and_then(|a| a.email.clone()).unwrap_or_default();
        match verb {
            "send" => {
                let s: email::Send = parse(input)?;
                let raw = email::build(&me, c.row.account.as_ref().map(|a| a.name.as_str()), &s)?;
                let mut body = json!({ "raw": base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(raw) });
                if let Some(t) = s.thread.as_ref().filter(|t| !t.starts_with("new:")) {
                    body["threadId"] = json!(t);
                }
                let url = format!("{}/gmail/v1/users/me/messages/send", c.base());
                let v = c.bearer_json(|t| c.http().post(&url).bearer_auth(t.expose()).json(&body)).await?;
                if v["id"].as_str().is_none_or(|s| s.trim().is_empty()) {
                    return Err(Error::new(
                        chausar_kernel::Code::Uncertain,
                        "Gmail did not return a message reference. Check Sent before writing again.",
                    ));
                }
                Ok(json!({ "id": v["id"], "thread": v["threadId"] }))
            }
            "labels" => {
                let expected: Labels = parse(input)?;
                if expected.account_id.trim().is_empty()
                    || c.row.account.as_ref().is_none_or(|a| a.id != expected.account_id)
                {
                    return Err(Error::conflict("Check the original email account."));
                }
                let v = gmail_get(c, "labels", &[("fields", "labels(id,name,type)".into())]).await?;
                let labels = v["labels"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(|label| {
                        let id = label["id"].as_str()?;
                        let name = label["name"].as_str()?;
                        (!id.trim().is_empty() && !name.trim().is_empty())
                            .then(|| json!({"id":id, "name":name, "type":label["type"]}))
                    })
                    .collect::<Vec<_>>();
                Ok(
                    json!({"account_id": c.row.account.as_ref().map(|a| &a.id), "labels":labels, "untrusted":true}),
                )
            }
            "search" => {
                let s: Search = parse(input)?;
                let v = gmail_get(
                    c,
                    "messages",
                    &[("q", s.query), ("maxResults", s.limit.unwrap_or(20).min(100).to_string())],
                )
                .await?;
                let mut out = vec![];
                for m in v["messages"].as_array().into_iter().flatten() {
                    if let Some(id) = m["id"].as_str()
                        && let Some(msg) = gmail_message(c, id, &me).await?
                    {
                        out.push(msg);
                    }
                }
                Ok(json!({ "messages": out, "untrusted": true }))
            }
            "read" => {
                let r: ReadMsg = parse(input)?;
                Ok(json!({ "message": gmail_message(c, &r.id, &me).await?, "untrusted": true }))
            }
            "find_sent" => {
                let f: FindSent = parse(input)?;
                let v = gmail_get(
                    c,
                    "messages",
                    &[("q", format!("in:sent rfc822msgid:{}", email::bare_id(&f.message_id)))],
                )
                .await?;
                Ok(json!({ "id": v.pointer("/messages/0/id"), "thread": v.pointer("/messages/0/threadId") }))
            }
            v => Err(unknown_verb(&self.0.name, v)),
        }
    }
    /// The history API from the last seen point; the first run only records where to start.
    async fn poll(&self, c: &Conn, cursor: Option<Value>) -> Result<Option<Batch>> {
        let me = c.row.account.as_ref().and_then(|a| a.email.clone()).unwrap_or_default();
        let mut next_cursor = json!({});
        if let Some(old) = &cursor {
            for key in ["gap_at", "checked_at", "unavailable_at", "unavailable"] {
                if let Some(at) = old[key].as_i64() {
                    next_cursor[key] = json!(at);
                }
            }
        }
        let Some(start) = cursor.as_ref().and_then(|v| v["history_id"].as_str().map(str::to_string)) else {
            return gmail_start(c, next_cursor, false).await.map(Some);
        };
        let mut q = vec![
            ("startHistoryId", start.clone()),
            ("historyTypes", "messageAdded".into()),
            ("labelId", "INBOX".into()),
        ];
        if let Some(p) = cursor.as_ref().and_then(|v| v["page"].as_str()) {
            q.push(("pageToken", p.to_string()));
        }
        let v = match gmail_get(c, "history", &q).await {
            // History too old (404): start again from now.
            Err(e) if e.code == Code::NotFound => {
                return gmail_start(c, next_cursor, true).await.map(Some);
            }
            other => other?,
        };
        let mut items = vec![];
        let mut seen = std::collections::HashSet::new();
        let mut missing = 0;
        for h in v["history"].as_array().into_iter().flatten() {
            for added in h["messagesAdded"].as_array().into_iter().flatten() {
                let id = added
                    .pointer("/message/id")
                    .and_then(Value::as_str)
                    .filter(|s| {
                        !s.is_empty()
                            && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
                    })
                    .ok_or_else(|| Error::unavailable("Google did not return a Gmail history position."))?;
                if !seen.insert(id) {
                    continue;
                }
                // A message can disappear after it was added. Only a missing individual
                // message is an omission. Other errors must leave the entire page pending.
                match gmail_message(c, id, &me).await {
                    Ok(Some(m)) => items.push(m),
                    Ok(None) => {
                        return Err(Error::unavailable("Gmail returned a message that could not be read."));
                    }
                    Err(e) if e.code == Code::NotFound => missing += 1,
                    Err(e) => return Err(e),
                }
            }
        }
        if missing != 0 {
            let total = next_cursor["unavailable"].as_i64().unwrap_or(0);
            next_cursor["unavailable"] = json!(total.saturating_add(missing));
            if !next_cursor["unavailable_at"].is_i64() {
                next_cursor["unavailable_at"] = json!(c.ctx.k.now());
            }
        }
        let next = v["nextPageToken"].as_str();
        if let Some(page) = next {
            if page.is_empty() || cursor.as_ref().is_some_and(|previous| previous["page"] == page) {
                return Err(Error::unavailable("Google did not return a Gmail history position."));
            }
            next_cursor["history_id"] = json!(start);
            next_cursor["page"] = json!(page);
        } else {
            next_cursor["history_id"] = json!(history_id(&v)?);
            next_cursor["checked_at"] = json!(c.ctx.k.now());
        }
        Ok(Some(Batch { items, cursor: Some(next_cursor), more: next.is_some() }))
    }
}

// ---------- Google Calendar ----------

pub struct GoogleCalendar(Manifest);

#[derive(Deserialize, JsonSchema)]
pub struct Events {
    pub calendar_id: String,
    pub from: i64,
    pub to: i64,
    #[serde(default)]
    pub cursor: Option<String>,
}
#[derive(Deserialize, JsonSchema)]
pub struct EventWrite {
    pub calendar_id: String,
    pub event: RemoteEvent,
    #[serde(default)]
    pub key: Option<String>,
}
#[derive(Deserialize, JsonSchema)]
pub struct EventDelete {
    pub calendar_id: String,
    pub external_id: String,
    #[serde(default)]
    pub key: Option<String>,
}
#[derive(Deserialize, JsonSchema)]
pub struct NoInput {}

#[derive(Deserialize, JsonSchema)]
pub(super) struct CalendarList {
    pub cursor: Option<String>,
}

impl GoogleCalendar {
    pub fn new() -> Self {
        let mut m = manifest(
            "gcal",
            "Google Calendar",
            "See your Google calendars, find free time and book, move or cancel events.",
            "Google Calendar API",
            vec![
                scope("https://www.googleapis.com/auth/calendar.events", "Create, move and cancel events."),
                scope(
                    "https://www.googleapis.com/auth/calendar.readonly",
                    "See your calendars and when you are busy.",
                ),
                scope("openid", "Know which Google account is connected."),
                scope("email", "Show the connected address."),
            ],
            vec![
                verb::<CalendarList>(
                    "calendars",
                    "List Google calendars",
                    Effect::Fetch,
                    "Calendars in the account.",
                ),
                verb::<Events>(
                    "events",
                    "List Google events",
                    Effect::Fetch,
                    "Events between two times, a page at a time.",
                ),
                verb::<EventWrite>(
                    "create_event",
                    "Create a Google event",
                    Effect::Send,
                    "Add an event. Attendees get an invitation from Google.",
                )
                .recipient("event.attendees"),
                verb::<EventWrite>(
                    "update_event",
                    "Change a Google event",
                    Effect::Send,
                    "Move or edit an event. Attendees are told.",
                )
                .recipient("event.attendees"),
                verb::<EventDelete>(
                    "delete_event",
                    "Cancel a Google event",
                    Effect::Delete,
                    "Cancel an event. Attendees are told.",
                ),
            ],
        );
        m.category = "calendar".into();
        m.capabilities =
            strings(&["book meetings", "find free time", "see my calendar", "schedule appointments"]);
        m.alternatives = strings(&["outlook_calendar"]);
        m.keywords = strings(&[
            "calendar",
            "google calendar",
            "meeting",
            "appointment",
            "schedule",
            "book",
            "availability",
        ]);
        m.docs_url = "https://developers.google.com/workspace/calendar/api/v3/reference".into();
        m.base_url = "https://www.googleapis.com/calendar/v3".into();
        GoogleCalendar(m)
    }
}

fn to_google(e: &RemoteEvent) -> Value {
    let tz = e.timezone.clone().unwrap_or_else(|| "UTC".into());
    let when = |ms: i64| {
        if e.all_day {
            json!({ "date": iso(ms).get(..10) })
        } else {
            json!({ "dateTime": iso(ms), "timeZone": tz })
        }
    };
    json!({
        "summary": e.title, "description": e.description, "location": e.location,
        "start": when(e.start_at), "end": when(e.end_at),
        "attendees": e.attendees.iter().map(|a| json!({ "email": a })).collect::<Vec<_>>(),
        "transparency": if e.busy { "opaque" } else { "transparent" },
    })
}

/// A single owner-requested read. Never exposed as a generic provider tool.
pub(crate) async fn single_event(c: &Conn, calendar: &str, external: &str) -> Result<RemoteEvent> {
    let url = format!("{}/calendars/{}/events/{}", c.base(), enc(calendar), enc(external));
    let v = c.bearer_json(|t| c.http().get(&url).bearer_auth(t.expose())).await?;
    let event = from_google(&c.row.workspace_id, &v);
    if !event.cancelled
        && (v["status"] != "confirmed"
            || v.get("attendeesOmitted").is_some_and(|b| b != false)
            || v.get("attendees")
                .is_some_and(|a| a.as_array().is_none_or(|items| items.len() != event.attendees.len()))
            || ["summary", "description", "location"]
                .iter()
                .any(|key| !v[key].is_null() && !v[key].is_string()))
    {
        return Err(crate::calendar::managed::changed());
    }
    Ok(event)
}

fn from_google(ws: &str, v: &Value) -> RemoteEvent {
    let at = |k: &str| {
        v.pointer(&format!("/{k}/dateTime")).and_then(Value::as_str).and_then(rfc3339).or_else(|| {
            v.pointer(&format!("/{k}/date")).and_then(Value::as_str).and_then(|d| {
                chrono::NaiveDate::parse_from_str(d, "%Y-%m-%d")
                    .ok()
                    .map(|d| d.and_hms_opt(0, 0, 0).unwrap_or_default().and_utc().timestamp_millis())
            })
        })
    };
    let invited = v["attendees"]
        .as_array()
        .is_some_and(|items| items.iter().any(|a| a["self"] == true && a["responseStatus"] == "accepted"));
    let conference = (v["status"] == "confirmed"
        && v["attendeesOmitted"] != true
        && (v["organizer"]["self"] == true || invited))
        .then(|| google_conference(v))
        .flatten();
    let mut event = RemoteEvent {
        external_id: v["id"].as_str().unwrap_or_default().into(),
        title: v["summary"].as_str().unwrap_or("(no title)").into(),
        description: v["description"].as_str().map(str::to_string),
        location: v["location"].as_str().map(str::to_string),
        start_at: at("start").unwrap_or(0),
        end_at: at("end").unwrap_or(0),
        all_day: v.pointer("/start/date").is_some(),
        timezone: v.pointer("/start/timeZone").and_then(Value::as_str).map(str::to_string),
        attendees: v["attendees"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|a| a["email"].as_str().map(str::to_string))
            .collect(),
        busy: v["transparency"].as_str() != Some("transparent"),
        cancelled: v["status"].as_str() == Some("cancelled"),
        series_id: v["recurringEventId"].as_str().filter(|id| !id.is_empty()).map(str::to_owned),
        conference,
        revision: v["etag"].as_str().map(str::to_owned),
        conference_digest: None,
        reminder_meeting: v["attendees"].as_array().is_some_and(|attendees| {
            !attendees.iter().any(|a| a["self"] == true && a["responseStatus"] == "declined")
                && attendees.iter().any(|a| {
                    a["self"] != true
                        && a["resource"] != true
                        && a["email"].as_str().is_some_and(|email| !email.trim().is_empty())
                })
        }) && !matches!(v["visibility"].as_str(), Some("private" | "confidential"))
            && !matches!(
                v["eventType"].as_str(),
                Some("outOfOffice" | "focusTime" | "workingLocation" | "birthday")
            ),
    };
    crate::calendar::attendance::stamp(ws, &mut event);
    event
}

// Use only the calendar's structured video entry. Descriptions and locations
// are outside text and can contain unrelated or misleading links.
fn google_conference(v: &Value) -> Option<String> {
    if let Some(entries) = v.pointer("/conferenceData/entryPoints").and_then(Value::as_array) {
        let mut video = entries.iter().filter(|e| e["entryPointType"] == "video");
        let link = video.next()?["uri"].as_str()?;
        return video.next().is_none().then(|| link.to_owned());
    }
    v["hangoutLink"].as_str().map(str::to_owned)
}

pub(super) fn enc(s: &str) -> String {
    url::form_urlencoded::byte_serialize(s.as_bytes()).collect()
}

#[async_trait::async_trait]
impl Connector for GoogleCalendar {
    fn manifest(&self) -> &Manifest {
        &self.0
    }
    async fn identify(&self, c: &Conn) -> Result<Identity> {
        whoami(
            c,
            &c.config_str("userinfo_url").unwrap_or_else(|| "https://openidconnect.googleapis.com".into()),
        )
        .await
    }
    async fn call(&self, c: &Conn, verb: &str, input: Value) -> Result<Value> {
        let b = c.base();
        match verb {
            "calendars" => {
                let i: CalendarList = parse(input)?;
                let v = c
                    .bearer_json(|t| {
                        let request =
                            c.http().get(format!("{b}/users/me/calendarList")).bearer_auth(t.expose());
                        match &i.cursor {
                            Some(cursor) => request.query(&[("pageToken", cursor)]),
                            None => request,
                        }
                    })
                    .await?;
                let cals: Vec<RemoteCalendar> = v["items"]
                    .as_array()
                    .ok_or_else(crate::calendar::managed::changed)?
                    .iter()
                    .map(|x| RemoteCalendar {
                        external_id: x["id"].as_str().unwrap_or_default().into(),
                        name: x["summaryOverride"]
                            .as_str()
                            .or(x["summary"].as_str())
                            .unwrap_or("Calendar")
                            .into(),
                        timezone: x["timeZone"].as_str().map(str::to_string),
                        primary: x["primary"].as_bool().unwrap_or(false),
                        writable: matches!(x["accessRole"].as_str(), Some("owner" | "writer")),
                        color: x["backgroundColor"].as_str().map(str::to_string),
                    })
                    .collect();
                Ok(json!({ "calendars": cals, "next": v["nextPageToken"] }))
            }
            "events" => {
                let i: Events = parse(input)?;
                let mut q = vec![
                    ("timeMin", iso(i.from)),
                    ("timeMax", iso(i.to)),
                    ("singleEvents", "true".into()),
                    ("showDeleted", "true".into()),
                    ("maxResults", "250".into()),
                ];
                if let Some(p) = i.cursor {
                    q.push(("pageToken", p));
                }
                let url = format!("{b}/calendars/{}/events", enc(&i.calendar_id));
                let v = c.bearer_json(|t| c.http().get(&url).query(&q).bearer_auth(t.expose())).await?;
                let events: Vec<RemoteEvent> = v["items"]
                    .as_array()
                    .ok_or_else(crate::calendar::managed::changed)?
                    .iter()
                    .map(|v| from_google(&c.row.workspace_id, v))
                    .collect();
                Ok(json!({ "events": events, "next": v["nextPageToken"] }))
            }
            "create_event" | "update_event" => {
                let i: EventWrite = parse(input)?;
                let notify = if i.event.attendees.is_empty() { "none" } else { "all" };
                let body = to_google(&i.event);
                let v = if verb == "create_event" {
                    let url = format!("{b}/calendars/{}/events?sendUpdates={notify}", enc(&i.calendar_id));
                    c.bearer_json(|t| c.http().post(&url).bearer_auth(t.expose()).json(&body)).await?
                } else {
                    let url = format!(
                        "{b}/calendars/{}/events/{}?sendUpdates={notify}",
                        enc(&i.calendar_id),
                        enc(&i.event.external_id)
                    );
                    c.bearer_json(|t| c.http().patch(&url).bearer_auth(t.expose()).json(&body)).await?
                };
                Ok(json!({ "external_id": v["id"], "id": v["id"], "link": v["htmlLink"] }))
            }
            "delete_event" => {
                let i: EventDelete = parse(input)?;
                let url = format!(
                    "{b}/calendars/{}/events/{}?sendUpdates=all",
                    enc(&i.calendar_id),
                    enc(&i.external_id)
                );
                match c.bearer_json(|t| c.http().delete(&url).bearer_auth(t.expose())).await {
                    // Already gone counts as done.
                    Err(e) if e.code == Code::NotFound => Ok(json!({ "id": i.external_id, "already": true })),
                    Err(e) => Err(e),
                    Ok(_) => Ok(json!({ "id": i.external_id })),
                }
            }
            v => Err(unknown_verb(&self.0.name, v)),
        }
    }
}

// ---------- Google Sheets ----------

pub struct Sheets(Manifest);

#[derive(Deserialize, JsonSchema)]
pub struct SheetRead {
    /// The id in the sheet's address: docs.google.com/spreadsheets/d/<id>/edit
    pub spreadsheet_id: String,
    /// Range such as "Sheet1!A1:F200".
    pub range: String,
}
#[derive(Deserialize, JsonSchema)]
pub struct SheetAppend {
    pub spreadsheet_id: String,
    pub range: String,
    /// Rows to add at the end, each a list of cell values.
    pub rows: Vec<Vec<Value>>,
    #[serde(default)]
    pub key: Option<String>,
}

impl Sheets {
    pub fn new() -> Self {
        let mut m = manifest(
            "sheets",
            "Google Sheets",
            "Read rows from your spreadsheets and add rows to them.",
            "Google Sheets API",
            vec![
                scope(
                    "https://www.googleapis.com/auth/spreadsheets",
                    "Read and add rows in your spreadsheets.",
                ),
                scope("openid", "Know which Google account is connected."),
                scope("email", "Show the connected address."),
            ],
            vec![
                verb::<SheetRead>(
                    "read",
                    "Read spreadsheet rows",
                    Effect::Fetch,
                    "Cells in a range, as rows.",
                ),
                verb::<SheetAppend>(
                    "append",
                    "Add spreadsheet rows",
                    Effect::Send,
                    "Add rows after the last row of a range.",
                ),
            ],
        );
        m.category = "data".into();
        m.capabilities = strings(&["read a spreadsheet", "add rows to a spreadsheet", "import a list"]);
        m.alternatives = strings(&["notion"]);
        m.keywords = strings(&["spreadsheet", "google sheets", "sheet", "rows", "excel", "table"]);
        m.docs_url = "https://developers.google.com/workspace/sheets/api/reference/rest".into();
        m.base_url = "https://sheets.googleapis.com".into();
        Sheets(m)
    }
}

#[async_trait::async_trait]
impl Connector for Sheets {
    fn manifest(&self) -> &Manifest {
        &self.0
    }
    async fn identify(&self, c: &Conn) -> Result<Identity> {
        whoami(
            c,
            &c.config_str("userinfo_url").unwrap_or_else(|| "https://openidconnect.googleapis.com".into()),
        )
        .await
    }
    async fn call(&self, c: &Conn, verb: &str, input: Value) -> Result<Value> {
        let b = c.base();
        match verb {
            "read" => {
                let i: SheetRead = parse(input)?;
                let url = format!("{b}/v4/spreadsheets/{}/values/{}", enc(&i.spreadsheet_id), enc(&i.range));
                let v = c.bearer_json(|t| c.http().get(&url).bearer_auth(t.expose())).await?;
                // Google leaves `values` out when the range is empty.
                Ok(
                    json!({ "range": v["range"], "rows": v.get("values").cloned().unwrap_or(json!([])), "untrusted": true }),
                )
            }
            "append" => {
                let i: SheetAppend = parse(input)?;
                let url = format!(
                    "{b}/v4/spreadsheets/{}/values/{}:append?valueInputOption=USER_ENTERED&insertDataOption=INSERT_ROWS",
                    enc(&i.spreadsheet_id),
                    enc(&i.range)
                );
                let body = json!({ "values": i.rows });
                let v = c.bearer_json(|t| c.http().post(&url).bearer_auth(t.expose()).json(&body)).await?;
                Ok(
                    json!({ "id": v.pointer("/updates/updatedRange"), "updated_rows": v.pointer("/updates/updatedRows") }),
                )
            }
            v => Err(unknown_verb(&self.0.name, v)),
        }
    }
}
