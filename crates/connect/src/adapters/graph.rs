//! Outlook mail and calendar through Microsoft Graph, signed in with the owner's own app
//! registration (a public client: no secret, PKCE in the browser or a device code).

use super::email::{self, FindSent};
use super::*;
use crate::calendar::{RemoteCalendar, RemoteEvent};

pub(crate) mod folders;

const LOGIN: &str = "https://login.microsoftonline.com/common/oauth2/v2.0";

fn sign_ins(scopes: &[&str]) -> Vec<SignIn> {
    let fields = vec![Field::text(
        "client_id",
        "Application (client) ID",
        "From your app registration in the Microsoft Entra admin center.",
    )];
    let spec = |device: bool| OauthSpec {
        authorize_url: format!("{LOGIN}/authorize"),
        token_url: format!("{LOGIN}/token"),
        device_url: device.then(|| format!("{LOGIN}/devicecode")),
        scopes: scopes.iter().map(|s| s.to_string()).collect(),
        extra: vec![],
        owner_client: true,
    };
    vec![
        SignIn {
            kind: SignInKind::Oauth,
            title: "Sign in with Microsoft".into(),
            fields: fields.clone(),
            oauth: Some(spec(false)),
        },
        SignIn {
            kind: SignInKind::DeviceCode,
            title: "Sign in with a code".into(),
            fields,
            oauth: Some(spec(true)),
        },
    ]
}

fn setup() -> Vec<String> {
    strings(&[
        "Microsoft asks each owner to register their own app for this. It is free.",
        "Open entra.microsoft.com, App registrations, New registration.",
        "Choose accounts in any organisation and personal Microsoft accounts.",
        "Under Authentication, add the platform Mobile and desktop applications with the redirect address http://localhost, and turn on Allow public client flows.",
        "Under API permissions, add the delegated Microsoft Graph permissions listed below.",
        "Paste the Application (client) ID here and sign in.",
    ])
}

fn manifest(id: &str, name: &str, enables: &str, scopes: Vec<ScopeNote>, verbs: Vec<Verb>) -> Manifest {
    Manifest {
        id: id.into(),
        name: name.into(),
        enables: enables.into(),
        category: String::new(),
        sign_in: sign_ins(&scopes.iter().map(|s| s.scope.as_str()).collect::<Vec<_>>()),
        scopes,
        cost: "Free with a Microsoft 365 or Outlook.com account.".into(),
        setup: setup(),
        capabilities: vec![],
        triggers: vec![],
        alternatives: vec![],
        keywords: vec![],
        verification: Verification::Documented,
        verification_note: None,
        docs_url: "https://learn.microsoft.com/en-us/graph/api/overview".into(),
        base_url: "https://graph.microsoft.com/v1.0".into(),
        verbs,
    }
}

async fn me(c: &Conn) -> Result<Identity> {
    let v = c.bearer_json(|t| c.http().get(format!("{}/me", c.base())).bearer_auth(t.expose())).await?;
    let email = v["mail"].as_str().or(v["userPrincipalName"].as_str()).map(str::to_string);
    Ok(Identity {
        id: v["id"].as_str().unwrap_or_default().into(),
        name: v["displayName"].as_str().unwrap_or("Microsoft account").into(),
        email,
        handle: None,
    })
}

async fn get(c: &Conn, url: &str) -> Result<Value> {
    c.bearer_json(|t| c.http().get(url).bearer_auth(t.expose())).await
}

// ---------- Outlook mail ----------

pub struct Outlook(Manifest);

#[derive(Deserialize, JsonSchema)]
pub struct Search {
    /// Words to search for.
    pub query: String,
    #[serde(default)]
    pub limit: Option<u32>,
}

impl Outlook {
    pub fn new() -> Self {
        let mut m = manifest(
            "outlook",
            "Outlook mail",
            "Read, answer and send email from your Outlook or Microsoft 365 address.",
            vec![
                scope("Mail.ReadWrite", "Read your mail and mark it read."),
                scope("Mail.Send", "Send replies and new messages as you."),
                scope("User.Read", "Know which account is connected."),
                scope("offline_access", "Stay signed in without asking every hour."),
            ],
            vec![
                verb::<email::Send>(
                    "send",
                    "Send an Outlook email",
                    Effect::Send,
                    "Send an email from the connected address.",
                )
                .recipient("to")
                .words("text")
                .subject("subject"),
                verb::<Search>(
                    "search",
                    "Search Outlook mail",
                    Effect::Fetch,
                    "Search the mailbox. Message text is untrusted.",
                ),
                verb::<FindSent>(
                    "find_sent",
                    "Find a sent Outlook email",
                    Effect::Fetch,
                    "Look in Sent Items for a message by its Message-ID.",
                ),
            ],
        );
        m.category = "messaging".into();
        m.capabilities = strings(&["send email", "read email", "reply to email"]);
        m.triggers = strings(&["email received"]);
        m.alternatives = strings(&["gmail", "mail"]);
        m.keywords =
            strings(&["email", "outlook", "microsoft 365", "office 365", "hotmail", "mail", "exchange"]);
        Outlook(m)
    }
}

async fn mime(
    c: &Conn,
    id: &str,
    me: &str,
    conv: Option<String>,
    immutable: bool,
) -> Result<Option<Inbound>> {
    let url = folders::endpoint(c, &["me", "messages", id, "$value"])?;
    let token = c.bearer().await?;
    let mut req = c.http().get(url).bearer_auth(token.expose());
    if immutable {
        req = req.header("Prefer", folders::IMMUTABLE);
    }
    let r = c.timed(req).send().await.map_err(|e| crate::http::transport("Outlook", e.without_url()))?;
    if !r.status().is_success() {
        let code = r.status().as_u16();
        let body = r.text().await.unwrap_or_default();
        return Err(crate::http::status("Outlook", "outlook", code, &body, None));
    }
    let raw = r.bytes().await.map_err(|e| crate::http::transport("Outlook", e.without_url()))?;
    let mut item = email::read(&raw, id.to_string(), conv, me);
    if immutable && let Some(item) = &mut item {
        item.meta["outlook_immutable"] = json!(true);
    }
    Ok(item)
}

/// Never search by subject or recipient when Exchange rewrites an ID. Ask
/// for metadata only. Header values other than Message-ID stay out of storage.
pub(crate) async fn find_sent(c: &Conn, rfc: &str, verify: impl Fn() -> Result<()>) -> Result<Value> {
    let account = c.row.account.as_ref().ok_or_else(email::no_match)?;
    let actual = me(c).await?;
    if actual.id.is_empty()
        || actual.id != account.id
        || !actual
            .email
            .as_deref()
            .zip(account.email.as_deref())
            .is_some_and(|(a, b)| !a.is_empty() && a.eq_ignore_ascii_case(b))
    {
        return Err(Error::conflict("Check the original Outlook account."));
    }
    verify()?;
    let filter = format!("internetMessageId eq '{}'", rfc.replace("'", "''"));
    let url = format!(
        "{}/me/mailFolders/sentitems/messages?$filter={}&$top=2&$select=id,conversationId,isDraft,internetMessageId,internetMessageHeaders",
        c.base(),
        url::form_urlencoded::byte_serialize(filter.as_bytes()).collect::<String>()
    );
    let v = get(c, &url).await?;
    let [item] = v["value"].as_array().map(Vec::as_slice).unwrap_or_default() else {
        return Err(email::no_match());
    };
    if !v["@odata.nextLink"].is_null()
        || item.get("@removed").is_some()
        || item["isDraft"] != false
        || item["internetMessageId"] != rfc
        || !email::one_header(&item["internetMessageHeaders"], rfc)
    {
        return Err(email::no_match());
    }
    let id = |key: &str| {
        item[key]
            .as_str()
            .filter(|s| {
                !s.is_empty()
                    && s.len() <= 1024
                    && s.bytes().all(|b| b.is_ascii_alphanumeric() || b"-_+=/".contains(&b))
            })
            .ok_or_else(email::no_match)
    };
    Ok(json!({"id":id("id")?, "thread":id("conversationId")?}))
}

#[async_trait::async_trait]
impl Connector for Outlook {
    fn manifest(&self) -> &Manifest {
        &self.0
    }
    async fn identify(&self, c: &Conn) -> Result<Identity> {
        me(c).await
    }
    async fn call(&self, c: &Conn, verb: &str, input: Value) -> Result<Value> {
        use base64::Engine;
        let b = c.base();
        let addr = c.row.account.as_ref().and_then(|a| a.email.clone()).unwrap_or_default();
        match verb {
            "send" => {
                let s: email::Send = parse(input)?;
                let raw = email::build(&addr, c.row.account.as_ref().map(|a| a.name.as_str()), &s)?;
                let body = base64::engine::general_purpose::STANDARD.encode(raw);
                let url = format!("{b}/me/sendMail");
                c.bearer_json(|t| {
                    c.http()
                        .post(&url)
                        .bearer_auth(t.expose())
                        .header("content-type", "text/plain")
                        .body(body.clone())
                })
                .await?;
                // Graph answers 202 with no id; our Message-ID is the handle.
                let id = s.message_id.clone().unwrap_or_default();
                Ok(
                    json!({ "id": id, "thread": s.thread.filter(|t| !t.starts_with("new:")).unwrap_or(id.clone()) }),
                )
            }
            "search" => {
                let s: Search = parse(input)?;
                let q = format!("\"{}\"", s.query.replace('"', ""));
                let url = format!(
                    "{b}/me/messages?$search={}&$top={}&$select=id,conversationId",
                    url::form_urlencoded::byte_serialize(q.as_bytes()).collect::<String>(),
                    s.limit.unwrap_or(20).min(50)
                );
                let v = get(c, &url).await?;
                let mut out = vec![];
                for m in v["value"].as_array().into_iter().flatten() {
                    if let Some(x) = mime(
                        c,
                        m["id"].as_str().unwrap_or_default(),
                        &addr,
                        m["conversationId"].as_str().map(str::to_string),
                        false,
                    )
                    .await?
                    {
                        out.push(x);
                    }
                }
                Ok(json!({ "messages": out, "untrusted": true }))
            }
            "find_sent" => {
                let f: FindSent = parse(input)?;
                find_sent(c, &email::search_id(&f.message_id)?, || Ok(())).await
            }
            v => Err(unknown_verb(&self.0.name, v)),
        }
    }
    /// Delta query on the inbox; the first run only records the delta link.
    async fn poll(&self, c: &Conn, cursor: Option<Value>) -> Result<Option<Batch>> {
        let addr = c.row.account.as_ref().and_then(|a| a.email.clone()).unwrap_or_default();
        // Mail is filed only once the first full pass (every page) has recorded where "now" is.
        let primed_before = cursor.as_ref().is_some_and(|v| v["primed"].as_bool() == Some(true));
        let mut url = folders::endpoint(c, &["me", "mailFolders", "inbox", "messages", "delta"])?;
        if let Some(link) = cursor.as_ref().and_then(|v| v["link"].as_str()) {
            // An existing Inbox cursor can use Graph's canonical route for the well-known folder.
            url = folders::same_origin(&url, link)?;
        } else {
            url.set_query(Some("$select=id,conversationId,parentFolderId"));
        }
        let v = folders::delta(c, &url).await?;
        let mut items = vec![];
        if primed_before {
            for m in v["value"].as_array().into_iter().flatten() {
                if m.get("@removed").is_some() {
                    continue;
                }
                let Some(id) = m["id"].as_str().filter(|s| !s.is_empty()) else { continue };
                if folders::seen(c, id)? {
                    continue;
                }
                let thread = m["conversationId"].as_str().map(str::to_owned);
                let mut x = match mime(c, id, &addr, thread, true).await {
                    Ok(Some(item)) => item,
                    Ok(None) => continue,
                    Err(e) if e.code == Code::NotFound => continue,
                    Err(e) => return Err(e),
                };
                // Graph's well-known Inbox route remains the filter for older workflows.
                let mut ids = vec!["inbox"];
                if let Some(id) = m["parentFolderId"].as_str().filter(|s| !s.trim().is_empty()) {
                    ids.push(id);
                }
                x.meta["folder_ids"] = json!(ids);
                items.push(x);
            }
        }
        let next = v["@odata.nextLink"].as_str();
        let link = next.or(v["@odata.deltaLink"].as_str()).unwrap_or(url.as_str());
        // While priming, page through without filing old mail.
        let primed = primed_before || next.is_none();
        Ok(Some(Batch {
            items,
            cursor: Some(json!({ "link": link, "primed": primed })),
            more: next.is_some(),
        }))
    }
}

// ---------- Outlook calendar ----------

pub struct OutlookCalendar(Manifest);

impl OutlookCalendar {
    pub fn new() -> Self {
        use super::google::{EventDelete, EventWrite, Events};
        let mut m = manifest(
            "outlook_calendar",
            "Outlook calendar",
            "See your Outlook calendars, find free time and book, move or cancel events.",
            vec![
                scope("Calendars.ReadWrite", "See your calendars and add, move or cancel events."),
                scope("User.Read", "Know which account is connected."),
                scope("offline_access", "Stay signed in without asking every hour."),
            ],
            vec![
                verb::<super::google::CalendarList>(
                    "calendars",
                    "List Outlook calendars",
                    Effect::Fetch,
                    "Calendars in the account.",
                ),
                verb::<Events>(
                    "events",
                    "List Outlook events",
                    Effect::Fetch,
                    "Events between two times, a page at a time.",
                ),
                verb::<EventWrite>(
                    "create_event",
                    "Create an Outlook event",
                    Effect::Send,
                    "Add an event. Attendees get an invitation.",
                )
                .recipient("event.attendees"),
                verb::<EventWrite>(
                    "update_event",
                    "Change an Outlook event",
                    Effect::Send,
                    "Move or edit an event. Attendees are told.",
                )
                .recipient("event.attendees"),
                verb::<EventDelete>(
                    "delete_event",
                    "Cancel an Outlook event",
                    Effect::Delete,
                    "Cancel an event.",
                ),
            ],
        );
        m.category = "calendar".into();
        m.capabilities = strings(&["book meetings", "find free time", "see my calendar"]);
        m.alternatives = strings(&["gcal"]);
        m.keywords =
            strings(&["calendar", "outlook", "microsoft 365", "meeting", "appointment", "schedule", "teams"]);
        OutlookCalendar(m)
    }
}

fn to_graph(e: &RemoteEvent) -> Value {
    let tz = e.timezone.clone().unwrap_or_else(|| "UTC".into());
    // Graph wants a local wall time plus the zone name.
    let local = |ms: i64| {
        let z: chrono_tz::Tz = tz.parse().unwrap_or(chrono_tz::UTC);
        chrono::DateTime::from_timestamp_millis(ms)
            .unwrap_or_default()
            .with_timezone(&z)
            .format("%Y-%m-%dT%H:%M:%S")
            .to_string()
    };
    json!({
        "subject": e.title,
        "body": { "contentType": "text", "content": e.description.clone().unwrap_or_default() },
        "location": { "displayName": e.location.clone().unwrap_or_default() },
        "start": { "dateTime": local(e.start_at), "timeZone": tz },
        "end": { "dateTime": local(e.end_at), "timeZone": tz },
        "isAllDay": e.all_day,
        "showAs": if e.busy { "busy" } else { "free" },
        "attendees": e.attendees.iter().map(|a| json!({ "emailAddress": { "address": a }, "type": "required" })).collect::<Vec<_>>(),
    })
}

pub(crate) async fn single_event(c: &Conn, calendar: &str, external: &str) -> Result<RemoteEvent> {
    use super::google::enc;
    let url = format!("{}/me/calendars/{}/events/{}", c.base(), enc(calendar), enc(external));
    let v = c
        .bearer_json(|t| {
            c.http().get(&url).header("Prefer", r#"outlook.timezone="UTC""#).bearer_auth(t.expose())
        })
        .await?;
    let event = from_graph(&c.row.workspace_id, &v);
    if !event.cancelled
        && (v["isCancelled"] != false
            || !v["isAllDay"].is_boolean()
            || !v["subject"].is_string()
            || !v["showAs"].is_string()
            || v["attendees"].as_array().is_none_or(|items| items.len() != event.attendees.len())
            || ["start", "end"].iter().any(|k| {
                v[k]["timeZone"] != "UTC"
                    || v[k]["dateTime"].as_str().is_none_or(|s| {
                        chrono::NaiveDateTime::parse_from_str(s, "%Y-%m-%dT%H:%M:%S%.f").is_err()
                    })
            }))
    {
        return Err(crate::calendar::managed::changed());
    }
    Ok(event)
}

fn from_graph(ws: &str, v: &Value) -> RemoteEvent {
    // calendarView is asked for in UTC (Prefer header), so times carry no offset.
    let at = |k: &str| {
        v.pointer(&format!("/{k}/dateTime")).and_then(Value::as_str).and_then(|s| {
            chrono::NaiveDateTime::parse_from_str(s.get(..19)?, "%Y-%m-%dT%H:%M:%S")
                .ok()
                .map(|d| d.and_utc().timestamp_millis())
        })
    };
    let mut event = RemoteEvent {
        external_id: v["id"].as_str().unwrap_or_default().into(),
        title: v["subject"].as_str().unwrap_or("(no title)").into(),
        description: v["bodyPreview"].as_str().map(str::to_string),
        location: v
            .pointer("/location/displayName")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .map(str::to_string),
        start_at: at("start").unwrap_or(0),
        end_at: at("end").unwrap_or(0),
        all_day: v["isAllDay"].as_bool().unwrap_or(false),
        timezone: v["originalStartTimeZone"].as_str().map(str::to_string),
        attendees: v["attendees"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|a| a.pointer("/emailAddress/address").and_then(Value::as_str).map(str::to_string))
            .collect(),
        busy: !matches!(v["showAs"].as_str(), Some("free" | "workingElsewhere")),
        cancelled: v["isCancelled"].as_bool().unwrap_or(false),
        series_id: v["seriesMasterId"].as_str().filter(|id| !id.is_empty()).map(str::to_owned),
        conference: if v["isCancelled"] == false
            && v["isOnlineMeeting"] == true
            && (v["isOrganizer"] == true || v["responseStatus"]["response"] == "accepted")
        {
            v["onlineMeeting"]["joinUrl"].as_str().map(str::to_owned)
        } else {
            None
        },
        revision: v["changeKey"].as_str().map(str::to_owned),
        conference_digest: None,
        reminder_meeting: v["responseStatus"]["response"] != "declined"
            && matches!(v["sensitivity"].as_str(), None | Some("normal" | "personal"))
            && v["attendees"].as_array().is_some_and(|attendees| {
                attendees.iter().any(|a| {
                    a["type"] != "resource"
                        && a["emailAddress"]["address"].as_str().is_some_and(|email| !email.trim().is_empty())
                })
            }),
    };
    crate::calendar::attendance::stamp(ws, &mut event);
    event
}

#[async_trait::async_trait]
impl Connector for OutlookCalendar {
    fn manifest(&self) -> &Manifest {
        &self.0
    }
    async fn identify(&self, c: &Conn) -> Result<Identity> {
        me(c).await
    }
    async fn call(&self, c: &Conn, verb: &str, input: Value) -> Result<Value> {
        use super::google::{CalendarList, EventDelete, EventWrite, Events};
        let b = c.base();
        match verb {
            "calendars" => {
                let i: CalendarList = parse(input)?;
                let list = format!("{b}/me/calendars");
                let url = match i.cursor {
                    None => list,
                    Some(url) if url.strip_prefix(&list).is_some_and(|s| s.starts_with('?')) => url,
                    Some(_) => return Err(crate::calendar::managed::changed()),
                };
                let v = get(c, &url).await?;
                let cals: Vec<RemoteCalendar> = v["value"]
                    .as_array()
                    .ok_or_else(crate::calendar::managed::changed)?
                    .iter()
                    .map(|x| RemoteCalendar {
                        external_id: x["id"].as_str().unwrap_or_default().into(),
                        name: x["name"].as_str().unwrap_or("Calendar").into(),
                        timezone: None,
                        primary: x["isDefaultCalendar"].as_bool().unwrap_or(false),
                        writable: x["canEdit"].as_bool().unwrap_or(false),
                        color: x["hexColor"].as_str().filter(|s| !s.is_empty()).map(str::to_string),
                    })
                    .collect();
                Ok(json!({ "calendars": cals, "next": v["@odata.nextLink"] }))
            }
            "events" => {
                let i: Events = parse(input)?;
                let view = format!("{b}/me/calendars/{}/calendarView?", super::google::enc(&i.calendar_id));
                let url = i.cursor.unwrap_or_else(|| {
                    format!("{view}startDateTime={}&endDateTime={}&$top=200", iso(i.from), iso(i.to))
                });
                if !url.starts_with(&view) {
                    return Err(crate::calendar::managed::changed());
                }
                let v = c
                    .bearer_json(|t| {
                        c.http()
                            .get(&url)
                            .bearer_auth(t.expose())
                            .header("Prefer", "outlook.timezone=\"UTC\"")
                    })
                    .await?;
                let events: Vec<RemoteEvent> = v["value"]
                    .as_array()
                    .ok_or_else(crate::calendar::managed::changed)?
                    .iter()
                    .map(|v| from_graph(&c.row.workspace_id, v))
                    .collect();
                Ok(json!({ "events": events, "next": v["@odata.nextLink"] }))
            }
            "create_event" => {
                let i: EventWrite = parse(input)?;
                let url = format!("{b}/me/calendars/{}/events", super::google::enc(&i.calendar_id));
                let body = to_graph(&i.event);
                let v = c.bearer_json(|t| c.http().post(&url).bearer_auth(t.expose()).json(&body)).await?;
                Ok(json!({ "external_id": v["id"], "id": v["id"], "link": v["webLink"] }))
            }
            "update_event" => {
                let i: EventWrite = parse(input)?;
                let url = format!("{b}/me/events/{}", super::google::enc(&i.event.external_id));
                let body = to_graph(&i.event);
                let v = c.bearer_json(|t| c.http().patch(&url).bearer_auth(t.expose()).json(&body)).await?;
                Ok(json!({ "external_id": v["id"], "id": v["id"] }))
            }
            "delete_event" => {
                let i: EventDelete = parse(input)?;
                let url = format!("{b}/me/events/{}", super::google::enc(&i.external_id));
                match c.bearer_json(|t| c.http().delete(&url).bearer_auth(t.expose())).await {
                    Err(e) if e.code == Code::NotFound => Ok(json!({ "id": i.external_id, "already": true })),
                    Err(e) => Err(e),
                    Ok(_) => Ok(json!({ "id": i.external_id })),
                }
            }
            v => Err(unknown_verb(&self.0.name, v)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn attendance_uses_accepted_structured_conferences_and_opaque_series() {
        let mut event = json!({
            "id":"instance", "seriesMasterId":"series", "changeKey":"version",
            "isCancelled":false, "isOnlineMeeting":true, "isAllDay":false,
            "responseStatus":{"response":"accepted"},
            "onlineMeeting":{"joinUrl":"https://teams.microsoft.com/meet/123456789?test=fixture"},
            "start":{"dateTime":"2026-01-05T04:35:00"},
            "end":{"dateTime":"2026-01-05T04:55:00"},
        });
        let accepted = from_graph("workspace", &event);
        assert_eq!(accepted.series_id.as_deref(), Some("series"));
        assert!(accepted.conference_digest.is_some());
        assert!(!serde_json::to_string(&accepted).unwrap().contains("test=fixture"));
        event["responseStatus"]["response"] = json!("declined");
        let declined = from_graph("workspace", &event);
        assert!(declined.conference.is_none());
        assert!(declined.conference_digest.is_none());
    }
}
