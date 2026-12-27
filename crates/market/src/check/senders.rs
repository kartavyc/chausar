//! Controlled senders for the check's throwaway engine. They stand in for the connect module's
//! mailboxes: outreach asks them to send exactly as it asks a real inbox, they ask
//! `outreach.preflight` as the inbox does. The simulated external mailbox lives in memory;
//! email evidence is filed in the scratch engine's inbox. Nothing leaves the process.

mod evidence;

use chausar_connect::inbox::direct_email::SenderAuthentication;
use chausar_kernel::{Actor, Code, Ctx, Dispatch, Error, Module, NewEvent, Op, Result, Setup};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

#[derive(Default)]
struct State {
    connections: Vec<Value>,
    /// The real connector catalogue, asked of the connect module in an engine of its own.
    catalogue: Option<Value>,
    messages: Vec<Msg>,
    /// Ids handed out so far. Sends run side by side, so each takes its number under the lock
    /// rather than counting the messages, which two of them could count alike.
    issued: usize,
    /// Conversations taken out of the inbox's copy (`inbox.forget_threads`). The messages stay in
    /// `messages`, which also stands for the mailbox outside, the client's own.
    forgotten: std::collections::BTreeSet<String>,
}
#[derive(Clone)]
struct Msg {
    key: String,
    id: String,
    thread: String,
    workspace: String,
    connection: Option<String>,
    receipt: Option<String>,
    /// Theirs: the address it came from. Ours: the address it went to.
    address: String,
    out: bool,
    subject: Option<String>,
    text: String,
    at: i64,
    /// `mail`, `whatsapp` or `telegram`.
    channel: String,
    mail: Option<Mail>,
    /// Ours only: what outreach said it was for, about which record, and from which mailbox.
    meta: Value,
}

#[derive(Clone)]
struct Mail {
    external_id: String,
    message_id: String,
    in_reply_to: Option<String>,
    sent_to: Option<String>,
}

impl Mail {
    fn new(id: &str, in_reply_to: Option<String>) -> Self {
        Self {
            external_id: format!("sandbox-{id}"),
            message_id: format!("<{id}@sandbox.invalid>"),
            in_reply_to,
            sent_to: None,
        }
    }

    fn references(&self) -> &[String] {
        self.in_reply_to.as_slice()
    }
}

impl Msg {
    fn inbox_meta(&self) -> Value {
        let Some(mail) = &self.mail else { return json!({}) };
        let approval_mailbox =
            self.connection.as_deref().map(|account| evidence::mailbox_digest(&self.workspace, account));
        if self.out {
            json!({"message_id": mail.message_id, "sent_to": mail.sent_to, "approval_mailbox": approval_mailbox})
        } else {
            json!({"message_id": mail.message_id, "in_reply_to": mail.in_reply_to,
                "references": mail.references(), "written_at": self.at, "imap_received_at": self.at,
                "approval_mailbox": approval_mailbox})
        }
    }

    fn sent(&self) -> Value {
        json!({"state": "sent", "message": {"id": self.id, "thread_id": self.thread,
            "external_id": self.mail.as_ref().map_or("sandbox", |mail| mail.external_id.as_str()),
            "receipt_id": self.receipt, "meta": self.inbox_meta()}})
    }
}

#[derive(Deserialize, JsonSchema)]
struct Any(Value);
#[derive(Serialize, JsonSchema)]
struct Out(Value);

#[derive(Deserialize, JsonSchema)]
struct Receive {
    from: String,
    text: String,
    to: Option<String>,
    #[serde(default)]
    unrelated: bool,
    reply_to_subject: Option<String>,
    #[serde(default)]
    unverified: bool,
}

/// A conversation as the real inbox gives it, as far as a check has it. Typed, so that a workflow's
/// step can name the messages in it and be checked doing so.
#[derive(Serialize, JsonSchema)]
struct Opened {
    thread: Value,
    person: Value,
    messages: Vec<Said>,
}
#[derive(Serialize, JsonSchema)]
struct Said {
    id: String,
    thread_id: String,
    /// `in` or `out`.
    direction: String,
    identity_id: String,
    text: String,
    subject: Option<String>,
    received_at: i64,
    sent_at: i64,
    #[serde(skip_serializing_if = "Option::is_none")]
    external_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    delivery: Option<String>,
    meta: Value,
}

type AuthenticatedSenders = BTreeMap<(String, String, String), String>;

/// The module. `connections` are the mailboxes the playbook's fixtures name.
#[derive(Clone)]
pub struct Senders {
    state: Arc<Mutex<State>>,
    // The simulated provider attests who sent a delivery separately from the filed message.
    authenticated: Arc<Mutex<AuthenticatedSenders>>,
    // Reuse the schema and privacy hooks without registering or starting any connector.
    storage: Arc<chausar_connect::Connect>,
}

impl Default for Senders {
    fn default() -> Self {
        Self {
            state: Default::default(),
            authenticated: Default::default(),
            storage: Arc::new(chausar_connect::Connect::with(vec![])),
        }
    }
}

impl Senders {
    /// Serve `connectors.list` from the real catalogue.
    pub fn with_catalogue(catalogue: Option<Value>) -> Self {
        let s = Self::default();
        if let Ok(mut b) = s.state.lock() {
            b.catalogue = catalogue;
        }
        s
    }
}

/// A ready mailbox in the sandbox, reached at `<id>@sandbox.invalid`.
pub fn mailbox(id: &str) -> Value {
    json!({"id": id, "connector": "mail", "label": "Sandbox mailbox", "state": "ready",
           "account": {"id": id, "name": "Sandbox mailbox", "email": format!("{id}@sandbox.invalid")}})
}

/// A ready account on another channel, with what that channel allows.
fn account(a: &Value) -> Value {
    let id = a["id"].as_str().unwrap_or_default();
    let ch = a["channel"].as_str().unwrap_or("mail");
    if ch == "mail" {
        return mailbox(id);
    }
    let label = match ch {
        "whatsapp" => "Sandbox WhatsApp number",
        "telegram" => "Sandbox Telegram bot",
        _ => "Sandbox account",
    };
    json!({"id": id, "connector": ch, "label": label, "state": "ready", "templates": a["templates"],
           "account": {"id": id, "name": label}})
}

/// WhatsApp's own limit on a text message, and on a template's body.
const WHATSAPP_TEXT: usize = 4096;
const WHATSAPP_TEMPLATE: usize = 1024;
/// Telegram's limit on one message.
const TELEGRAM_TEXT: usize = 4096;
const DAY_MS: i64 = 86_400_000;

/// The words that leave on a channel other than mail, or why the channel itself would refuse
/// them, as the real service does.
fn channel_rules(
    st: &State,
    conn: Option<&Value>,
    channel: &str,
    to: &str,
    text: &str,
    template: &Value,
    now: i64,
) -> Result<(String, Value)> {
    let wrote = |within: Option<i64>| {
        st.messages.iter().any(|m| {
            !m.out && m.channel == channel && m.address == to && within.is_none_or(|w| now - m.at < w)
        })
    };
    match channel {
        "mail" => Ok((text.to_string(), Value::Null)),
        "whatsapp" => {
            let digits = to.trim_start_matches('+');
            if !to.starts_with('+')
                || !(8..=15).contains(&digits.len())
                || !digits.chars().all(|c| c.is_ascii_digit())
            {
                return Err(Error::invalid(format!(
                    "{to} is not a WhatsApp number. Write it with the country code, such as +919800000000."
                )));
            }
            if template.is_null() {
                if !wrote(Some(DAY_MS)) {
                    return Err(Error::new(
                        Code::NotAllowedNow,
                        "WhatsApp only allows a free message within 24 hours of their last message.",
                    )
                    .recovery("Send an approved template instead (template: name, language, params)."));
                }
                if text.chars().count() > WHATSAPP_TEXT {
                    return Err(Error::invalid(format!(
                        "A WhatsApp message holds at most {WHATSAPP_TEXT} characters."
                    )));
                }
                return Ok((text.to_string(), Value::Null));
            }
            let name = template["name"].as_str().unwrap_or_default();
            let lang = template["language"].as_str().unwrap_or("en");
            let Some(t) = conn
                .and_then(|c| c["templates"].as_array())
                .into_iter()
                .flatten()
                .find(|t| t["name"] == name && t["language"].as_str().unwrap_or("en") == lang)
            else {
                return Err(Error::invalid(format!(
                    "\"{name}\" ({lang}) is not an approved template on this WhatsApp number."
                ))
                .recovery(
                    "Create it in WhatsApp Manager and wait for Meta to approve it, then use its exact name.",
                ));
            };
            let body = t["text"].as_str().unwrap_or_default();
            let params: Vec<String> = template["params"]
                .as_array()
                .into_iter()
                .flatten()
                .map(|p| p.as_str().map_or_else(|| p.to_string(), str::to_string))
                .collect();
            let wants = (1..=20).take_while(|n| body.contains(&format!("{{{{{n}}}}}"))).count();
            if params.len() != wants {
                return Err(Error::invalid(format!(
                    "The template \"{name}\" has {wants} value(s) to fill and was given {}.",
                    params.len()
                )));
            }
            if params.iter().any(|p| p.contains('\n') || p.trim().is_empty()) {
                return Err(Error::invalid("A template's values may not be empty or hold line breaks."));
            }
            let mut out = body.to_string();
            for (n, p) in params.iter().enumerate() {
                out = out.replace(&format!("{{{{{}}}}}", n + 1), p);
            }
            // What leaves is the template Meta holds; the owner approved the text. They must read
            // the same, or the yes was given to other words.
            let squash = |t: &str| t.split_whitespace().collect::<Vec<_>>().join(" ");
            if !text.trim().is_empty() && squash(text) != squash(&out) {
                return Err(Error::invalid(format!(
                    "The template \"{name}\" filled in reads \"{out}\", but the text that was approved reads \"{}\". What leaves must be what was approved.",
                    text.trim()
                )));
            }
            if out.chars().count() > WHATSAPP_TEMPLATE {
                return Err(Error::invalid(format!(
                    "A filled template holds at most {WHATSAPP_TEMPLATE} characters."
                )));
            }
            Ok((out, json!({"name": name, "language": lang})))
        }
        "telegram" => {
            if !wrote(None) {
                return Err(Error::new(
                    Code::Denied,
                    "A Telegram bot can only write to someone who has written to it first.",
                )
                .recovery("Ask them to open the bot and press Start."));
            }
            if text.chars().count() > TELEGRAM_TEXT {
                return Err(Error::invalid(format!(
                    "A Telegram message holds at most {TELEGRAM_TEXT} characters."
                )));
            }
            Ok((text.to_string(), Value::Null))
        }
        "sms" => Err(Error::new(
            Code::Missing,
            "Chausar has no SMS connection yet, so nothing can be sent by SMS.",
        )),
        other => Err(Error::invalid(format!("Messages to people do not go out on {other}."))),
    }
}

/// What goes with a message, as the real inbox reads it: workspace files by id, each read now and
/// held to the digest it was agreed with, and files given inline. Name and size of each, for the
/// correspondence. A file that is missing or is not what was agreed stops the message.
async fn attached(c: &Ctx, i: &Value) -> Result<Vec<Value>> {
    let mut out = vec![];
    for id in i["files"].as_array().into_iter().flatten().filter_map(Value::as_str) {
        let f = c.call("files.get", json!({"id": id})).await.map_err(|_| {
            Error::invalid(format!("The file {id} is not in the workspace, so nothing was sent."))
        })?;
        let sha = f["sha256"].as_str().unwrap_or_default();
        let agreed = i["expect"].as_array().into_iter().flatten().find(|e| e["id"] == id);
        if let Some(e) = agreed
            && e["sha256"].as_str() != Some(sha)
        {
            return Err(Error::invalid(format!(
                "{} is not the file that was agreed to, so nothing was sent.",
                f["name"].as_str().unwrap_or(id)
            )));
        }
        out.push(json!({"name": f["name"], "size": f["size"], "sha256": sha}));
    }
    for a in i["attachments"].as_array().into_iter().flatten() {
        let size = a["data"].as_str().map_or(0, |d| d.trim_end_matches('=').len() * 3 / 4);
        out.push(json!({"name": a["name"], "size": size}));
    }
    Ok(out)
}

impl Senders {
    async fn send(&self, c: Ctx, i: Value) -> Result<Value> {
        let ws = c.workspace()?.to_string();
        let key = i["key"].as_str().unwrap_or_default().to_string();
        let known = self
            .state
            .lock()
            .map_err(Error::internal)?
            .messages
            .iter()
            .find(|m| m.workspace == ws && m.key == key && !key.is_empty() && m.receipt.is_some())
            .cloned();
        if let Some(m) = known {
            return Ok(m.sent());
        }
        let text = i["text"].as_str().unwrap_or_default().to_string();
        let (id, thread, to, channel, text, template, connection) = {
            let mut b = self.state.lock().map_err(Error::internal)?;
            let conn = i["from"]["connection_id"]
                .as_str()
                .and_then(|f| b.connections.iter().find(|c| c["id"] == f))
                .cloned();
            let (thread, to, channel, connection) = match i["thread_id"].as_str() {
                Some(t) => {
                    let m = b
                        .messages
                        .iter()
                        .find(|m| m.workspace == ws && m.thread == t)
                        .ok_or_else(|| Error::not_found("thread", t))?;
                    if m.mail.is_some() {
                        if !c.read(|db| evidence::exists(db, &ws, t))? {
                            return Err(Error::not_found("thread", t));
                        }
                        if let Some(from) = i["from"]["connection_id"].as_str()
                            && m.connection.as_deref() != Some(from)
                        {
                            return Err(Error::invalid(
                                "The conversation belongs to another sandbox mailbox.",
                            ));
                        }
                    }
                    (Some(t.to_string()), m.address.clone(), m.channel.clone(), m.connection.clone())
                }
                None => (
                    None,
                    i["to"].as_str().unwrap_or_default().to_string(),
                    conn.as_ref()
                        .and_then(|c| c["connector"].as_str())
                        .or(i["channel"].as_str())
                        .map_or("mail", |c| if c == "email" { "mail" } else { c })
                        .to_string(),
                    conn.as_ref().and_then(|c| c["id"].as_str()).map(str::to_string),
                ),
            };
            let (text, template) =
                channel_rules(&b, conn.as_ref(), &channel, &to, &text, &i["template"], c.k.now())?;
            let n = b.messages.len().max(b.issued);
            b.issued = n + 1;
            // A chat has one conversation per person and number, as the real inbox keeps it.
            let thread = thread
                .or_else(|| {
                    (channel != "mail")
                        .then(|| {
                            b.messages
                                .iter()
                                .find(|m| m.workspace == ws && m.channel == channel && m.address == to)
                        })
                        .flatten()
                        .map(|m| m.thread.clone())
                })
                .unwrap_or_else(|| format!("thr_{n}"));
            (format!("msg_{n}"), thread, to, channel, text, template, connection)
        };
        let files = attached(&c, &i).await?;
        let p = json!({"channel": channel, "to": to, "text": text, "subject": i["subject"], "reply_to_thread": thread,
                       "purpose": i["purpose"], "about": i["about"], "from": i["from"], "send_key": i["key"]});
        let v = c.k.ctx(Actor::system("inbox"), Some(c.workspace()?)).call("outreach.preflight", p).await?;
        if v["ok"] != true {
            return Err(Error::new(Code::Denied, "Not sent.").data(json!({"blocks": v["blocks"]})));
        }
        let mail = if channel == "mail" {
            let mut mail = Mail::new(&id, None);
            mail.sent_to = Some(evidence::recipient_digest(&to)?);
            Some(mail)
        } else {
            None
        };
        let me = self.clone();
        let m = Msg {
            key,
            id: id.clone(),
            thread,
            workspace: ws.clone(),
            connection,
            receipt: None,
            address: to,
            out: true,
            subject: i["subject"].as_str().map(Into::into),
            text,
            at: c.k.now(),
            mail,
            channel,
            meta: json!({"purpose": i["purpose"], "about": i["about"], "from": i["from"]["connection_id"], "template": template, "files": files}),
        };
        let external_id = m.sent()["message"]["external_id"].clone();
        let receipt_key =
            if m.key.is_empty() { format!("sandbox:{id}") } else { format!("sandbox:key:{}", m.key) };
        let r = c
            .external(
                "sandbox.send",
                &receipt_key,
                "Send a message to a sandbox mailbox",
                json!({}),
                || async move {
                    let mut b = match me.state.lock() {
                        Ok(b) => b,
                        Err(e) => return Dispatch::Rejected(Error::internal(e)),
                    };
                    b.messages.push(m);
                    Dispatch::Confirmed(json!({"id": external_id, "message_id": id}))
                },
            )
            .await?;
        let local_id = r.response.as_ref().and_then(|v| v["message_id"].as_str());
        let mut b = self.state.lock().map_err(Error::internal)?;
        let m = b
            .messages
            .iter_mut()
            .find(|m| m.workspace == ws && Some(m.id.as_str()) == local_id)
            .ok_or_else(|| Error::internal("The sandbox receipt has no mailbox message."))?;
        if m.receipt.is_none() {
            m.at = r.updated_at;
            if m.mail.is_some() {
                c.write(|tx| evidence::file(tx, m, Some(&r.id)))?;
            }
            m.receipt = Some(r.id);
        }
        Ok(m.sent())
    }

    fn thread(&self, c: &Ctx, id: &str) -> Result<Opened> {
        let ws = c.workspace()?;
        if let Some(thread) = c.read(|db| evidence::open_thread(db, ws, id))? {
            return Ok(thread);
        }
        let b = self.state.lock().map_err(Error::internal)?;
        if b.forgotten.contains(id) {
            return Err(Error::not_found("thread", id));
        }
        let all: Vec<&Msg> = b
            .messages
            .iter()
            .filter(|m| {
                m.thread == id && m.workspace == ws && m.mail.is_none() && (!m.out || m.receipt.is_some())
            })
            .collect();
        if all.is_empty() {
            return Err(Error::not_found("thread", id));
        }
        let people: Vec<Value> = all
            .iter()
            .filter(|m| !m.out)
            .map(|m| json!({"id": format!("idn_{}", m.address), "channel": m.channel, "address": m.address}))
            .collect();
        let messages = all
            .iter()
            .map(|m| Said {
                id: m.id.clone(),
                thread_id: id.into(),
                direction: if m.out { "out" } else { "in" }.into(),
                identity_id: format!("idn_{}", m.address),
                text: m.text.clone(),
                subject: m.subject.clone(),
                received_at: m.at,
                sent_at: m.at,
                external_id: None,
                delivery: None,
                meta: json!({}),
            })
            .collect();
        Ok(Opened { thread: json!({ "id": id }), person: json!({ "identities": people }), messages })
    }

    /// Someone answers the last message we sent them, writes first to `to`, or starts a separate
    /// email conversation with `unrelated`.
    fn receive(&self, c: &Ctx, i: &Receive) -> Result<String> {
        let (from, text) = (i.from.as_str(), i.text.as_str());
        let ws = c.workspace()?.to_string();
        let mut b = self.state.lock().map_err(Error::internal)?;
        let n = b.messages.len().max(b.issued);
        let same_sender = |m: &&Msg| {
            m.workspace == ws
                && if m.mail.is_some() {
                    evidence::address(&m.address) == evidence::address(from)
                } else {
                    m.address == from
                }
        };
        let (thread, subject, channel, connection, parent) = match i.to.as_deref() {
            Some(acc) => {
                let Some(conn) = b.connections.iter().find(|x| x["id"] == acc) else {
                    return Err(Error::not_found("connection", acc));
                };
                let ch = conn["connector"].as_str().unwrap_or("mail").to_string();
                let thread = b
                    .messages
                    .iter()
                    .filter(same_sender)
                    .find(|m| m.channel == ch && (ch != "mail" || m.connection.as_deref() == Some(acc)))
                    .map(|m| m.thread.clone());
                (thread, None, ch, Some(acc.to_string()), None)
            }
            None => {
                let mut sent =
                    b.messages.iter().rev().filter(same_sender).filter(|m| m.out && m.receipt.is_some());
                let last = if let Some(subject) = i.reply_to_subject.as_deref() {
                    let mut named = sent.filter(|m| m.subject.as_deref() == Some(subject));
                    let last = named.next();
                    if last.is_none() || named.next().is_some() {
                        return Err(Error::invalid("Choose the subject of exactly one sent sandbox email."));
                    }
                    last
                } else {
                    sent.next()
                };
                let Some(last) = last else {
                    return Err(Error::invalid(format!(
                        "Nothing was sent to {from}, so there is nothing to answer. To write first, name the account (to)."
                    )));
                };
                (
                    Some(last.thread.clone()),
                    last.subject.as_ref().map(|s| format!("Re: {s}")),
                    last.channel.clone(),
                    last.connection.clone(),
                    last.mail.as_ref().map(|mail| mail.message_id.clone()),
                )
            }
        };
        let (thread, subject, parent) = if i.unrelated {
            if channel != "mail" {
                return Err(Error::invalid("Only sandbox email can start an unrelated conversation."));
            }
            (None, None, None)
        } else {
            (thread, subject, parent)
        };
        let id = format!("msg_{n}");
        let mail = (channel == "mail").then(|| Mail::new(&id, parent));
        let mut m = Msg {
            key: String::new(),
            id: id.clone(),
            thread: thread.unwrap_or_else(|| format!("thr_{n}")),
            workspace: ws.clone(),
            connection,
            receipt: None,
            address: from.into(),
            out: false,
            subject,
            text: text.into(),
            at: c.k.now(),
            channel,
            mail,
            meta: Value::Null,
        };
        // Never reuse a provider ID if filing this delivery fails after attestation.
        b.issued = n + 1;
        c.write(|tx| {
            let mut data = json!({
                "message_id": m.id, "channel": m.channel, "from": from, "subject": m.subject,
                "rfc_message_id": null, "in_reply_to": null, "references": null, "auto_submitted": null, "precedence": null,
                "x_autoreply": null, "delivery_failure": false, "group": false, "opted_out": false, "untrusted": true,
                "preview": text.chars().take(200).collect::<String>()
            });
            if let Some(mail) = &m.mail {
                // A new delivery cannot bring back the local copy of a forgotten conversation.
                if !evidence::exists(tx, &ws, &m.thread)? {
                    m.thread = format!("thr_{n}");
                }
                let (person, identity) = evidence::file(tx, &m, None)?;
                data["from"] = json!(evidence::address(from));
                data["person_id"] = json!(person);
                data["identity_id"] = json!(identity);
                data["connection_id"] = json!(m.connection);
                data["external_id"] = json!(mail.external_id);
                data["rfc_message_id"] = json!(mail.message_id);
                data["in_reply_to"] = json!(mail.in_reply_to);
                data["references"] = json!(mail.references());
            }
            data["thread_id"] = json!(m.thread);
            tx.emit(NewEvent::new(&ws, "inbox", "received", &m.thread, data))?;
            if !i.unverified && let Some((mail, account)) = m.mail.as_ref().zip(m.connection.as_ref()) {
                self.authenticated
                    .lock()
                    .map_err(Error::internal)?
                    .insert((ws.clone(), account.clone(), mail.external_id.clone()), evidence::address(from));
            }
            Ok(())
        })?;
        b.messages.push(m);
        Ok(id)
    }
}

impl Module for Senders {
    fn name(&self) -> &'static str {
        "sandbox_senders"
    }
    fn migrations(&self) -> Vec<chausar_kernel::Migration> {
        self.storage.migrations()
    }
    fn also_known(
        &self,
        db: &rusqlite::Connection,
        subject: &chausar_kernel::Forget,
    ) -> Result<chausar_kernel::forget::Known> {
        self.storage.also_known(db, subject)
    }
    fn forget(
        &self,
        tx: &chausar_kernel::Tx,
        subject: &chausar_kernel::Forget,
    ) -> Result<Option<Vec<chausar_kernel::Kept>>> {
        self.storage.forget(tx, subject)
    }
    fn register(&self, s: &mut Setup) {
        let authenticated = self.authenticated.clone();
        s.provide(Arc::new(SenderAuthentication(Box::new(move |ws, connector, account, id| {
            if connector != "mail" {
                return None;
            }
            authenticated.lock().ok()?.get(&(ws.into(), account.into(), id.into())).cloned()
        }))));
        let o = &mut s.ops;
        if let Some(cat) = self.state.lock().ok().and_then(|b| b.catalogue.clone()) {
            o.add(
                Op::read("connectors.list", "Find a connector").describe("The real connector catalogue."),
                move |_: Ctx, _: Any| {
                    let cat = cat.clone();
                    async move { Ok(Out(cat)) }
                },
            );
        }
        let b = self.clone();
        o.add(
            Op::new(chausar_kernel::Effect::Send, "inbox.send", "Send a message"),
            move |c: Ctx, i: Any| {
                let b = b.clone();
                async move { b.send(c, i.0).await.map(Out) }
            },
        );
        o.add(Op::write("inbox.discard", "Throw away a draft"), |_: Ctx, _: Any| async move {
            Ok(chausar_kernel::DONE)
        });
        let b = self.clone();
        o.add(
            Op::new(chausar_kernel::Effect::Delete, "inbox.forget_threads", "Remove conversations"),
            move |c: Ctx, i: Any| {
                let b = b.clone();
                async move {
                    let ws = c.workspace()?;
                    let ids: Vec<String> = i.0["ids"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .filter_map(|v| v.as_str().map(str::to_string))
                        .collect();
                    let mut st = b.state.lock().map_err(Error::internal)?;
                    let mut forgotten = vec![];
                    let (threads, messages) = c.write(|tx| {
                        let (mut threads, mut messages) = (0, 0);
                        tx.execute_batch("PRAGMA secure_delete = ON;")?;
                        for id in ids {
                            if st.forgotten.contains(&id) || forgotten.contains(&id) {
                                continue;
                            }
                            let n = match evidence::forget_thread(tx, ws, &id)? {
                                Some(n) => n,
                                None => st.messages.iter().filter(|m| m.mail.is_none() && m.workspace == ws && m.thread == id).count(),
                            };
                            if n > 0 {
                                forgotten.push(id);
                                threads += 1;
                                messages += n;
                            }
                        }
                        Ok((threads, messages))
                    })?;
                    st.forgotten.extend(forgotten);
                    let kept = if threads > 0 {
                        vec![json!({"what": "Copies in the mail service", "why": "The mailbox the messages went through keeps its own copies; it is the client's."})]
                    } else {
                        vec![]
                    };
                    Ok(Out(json!({"threads": threads, "messages": messages, "follow_ups": 0, "attachment_folders": 0, "kept": kept})))
                }
            },
        );
        let b = self.clone();
        o.add(Op::read("inbox.thread", "Open a conversation"), move |c: Ctx, i: Any| {
            let b = b.clone();
            async move { b.thread(&c, i.0["id"].as_str().unwrap_or_default()) }
        });
        let b = self.clone();
        o.add(
            Op::read("sandbox.outbox", "What left the sandbox mailboxes")
                .describe("For the playbook check only: every message sent so far, in order, from `after` on; only those to `to`, or whose text holds `contains`, when given. `count` says how many, so a scenario can prove that nothing went."),
            move |c: Ctx, i: Any| {
                let b = b.clone();
                async move {
                    let ws = c.workspace()?;
                    let after = i.0["after"].as_u64().unwrap_or(0) as usize;
                    let to = i.0["to"].as_str().map(str::to_string);
                    let holds = i.0["contains"].as_str().map(str::to_string);
                    let all = b.state.lock().map_err(Error::internal)?;
                    let out: Vec<Value> = all
                        .messages
                        .iter()
                        .filter(|m| m.out && m.workspace == ws && m.receipt.is_some())
                        .skip(after)
                        .filter(|m| to.as_ref().is_none_or(|t| &m.address == t))
                        .filter(|m| holds.as_ref().is_none_or(|h| m.text.contains(h.as_str())))
                        .map(|m| json!({"key": m.key, "to": m.address, "channel": m.channel, "subject": m.subject, "text": m.text, "at": m.at, "meta": m.meta}))
                        .collect();
                    Ok(Out(json!({"count": out.len(), "messages": out})))
                }
            },
        );
        let b = self.clone();
        o.add(
            Op::write("sandbox.receive", "A sandbox answer arrives")
                .describe("For the playbook check only: someone answers the last message sent to them. With `unrelated: true`, an email opens a new conversation."),
            move |c: Ctx, i: Receive| {
                let b = b.clone();
                async move {
                    let id = b.receive(&c, &i)?;
                    Ok(Out(json!({"message_id": id})))
                }
            },
        );
        let b = self.clone();
        o.add(Op::read("connections.list", "List connected accounts"), move |_: Ctx, _: Any| {
            let b = b.clone();
            async move { Ok(Out(json!(b.state.lock().map_err(Error::internal)?.connections))) }
        });
        let b = self.clone();
        o.add(
            Op::write("sandbox.belongs", "Say whose a sandbox mailbox is").describe(
                "For the playbook check only: the scenario stands in for the owner's connections.belongs, \
                 which only a person may do, and the transcript says so.",
            ),
            move |c: Ctx, i: Any| {
                let b = b.clone();
                async move {
                    if !matches!(c.actor, Actor::Owner) {
                        return Err(Error::new(Code::Denied, "Only a person can say whose a mailbox is."));
                    }
                    let id = i.0["id"].as_str().unwrap_or_default().to_string();
                    let to = i.0.get("to").cloned().filter(|v| !v.is_null());
                    let title = match &to {
                        Some(t) => {
                            let rec = c.call("objects.get", json!({"id": t["id"]})).await?;
                            if rec["type"] != t["type"] {
                                return Err(Error::invalid("That record is not of the type named."));
                            }
                            rec["title"].clone()
                        }
                        None => Value::Null,
                    };
                    let mut st = b.state.lock().map_err(Error::internal)?;
                    let Some(conn) = st.connections.iter_mut().find(|x| x["id"] == id.as_str()) else {
                        return Err(Error::not_found("connection", &id));
                    };
                    // The Careers guards read the binding in the same transaction as approval
                    // and dispatch. Mirror the sandbox mailbox there, with no credentials.
                    if conn["connector"] == "mail" {
                        let ws = c.workspace()?;
                        c.write(|tx| {
                            let changed = tx.execute(
                                "INSERT INTO connections(id,workspace_id,connector,label,method,state,account,scopes,config,created_at,updated_at,belongs_type,belongs_id)
                                 VALUES (?1,?2,'mail',?3,'api_key','ready',?4,'[]','{}',?5,?5,?6,?7)
                                 ON CONFLICT(id) DO UPDATE SET belongs_type=excluded.belongs_type, belongs_id=excluded.belongs_id,
                                   updated_at=excluded.updated_at
                                 WHERE connections.workspace_id=excluded.workspace_id",
                                chausar_kernel::rusqlite::params![id, ws, conn["label"].as_str(), conn["account"].to_string(),
                                    tx.now, to.as_ref().and_then(|t| t["type"].as_str()),
                                    to.as_ref().and_then(|t| t["id"].as_str())],
                            )?;
                            if changed != 1 {
                                return Err(Error::not_found("connection", &id));
                            }
                            Ok(())
                        })?;
                    }
                    conn["belongs_to"] = match to {
                        Some(t) => json!({"type": t["type"], "id": t["id"], "title": title}),
                        None => Value::Null,
                    };
                    Ok(chausar_kernel::DONE)
                }
            },
        );
        o.add(
            Op::read("sandbox.find_anywhere", "Search the whole store for words").describe(
                "For the playbook check only: every table and column of the throwaway engine's database \
                 that holds this text, with how many rows, so a scenario can prove something was removed. \
                 The stand-in mailboxes are the client's own and are not searched.",
            ),
            |c: Ctx, i: Any| async move {
                let text = i.0["text"].as_str().unwrap_or_default().to_string();
                if text.trim().len() < 3 {
                    return Err(Error::invalid("Give at least three letters to look for."));
                }
                let found = c.read(|db| {
                    let mut out = vec![];
                    let tables: Vec<String> = db
                        .prepare("SELECT name FROM sqlite_master WHERE type='table' ORDER BY name")?
                        .query_map([], |r| r.get(0))?
                        .collect::<chausar_kernel::rusqlite::Result<_>>()?;
                    for t in tables {
                        let cols: Vec<String> = db
                            .prepare(&format!(
                                "SELECT name FROM pragma_table_info('{}')",
                                t.replace('\'', "''")
                            ))?
                            .query_map([], |r| r.get(0))?
                            .collect::<chausar_kernel::rusqlite::Result<_>>()?;
                        for col in cols {
                            let q = format!(
                                "SELECT count(*) FROM \"{}\" WHERE instr(CAST(\"{}\" AS TEXT), ?1) > 0",
                                t.replace('"', "\"\""),
                                col.replace('"', "\"\"")
                            );
                            let n: i64 = db.query_row(&q, [&text], |r| r.get(0)).unwrap_or(0);
                            if n > 0 {
                                out.push(json!({"table": t, "column": col, "rows": n}));
                            }
                        }
                    }
                    Ok(out)
                })?;
                Ok(Out(json!({"found": found})))
            },
        );
        let b = self.clone();
        o.add(
            Op::write("sandbox.disconnect", "Disconnect a sandbox mailbox").describe(
                "For the playbook check only: the scenario stands in for the owner's connections.remove, \
                 which is the owner's alone, and the transcript says so.",
            ),
            move |c: Ctx, i: Any| {
                let b = b.clone();
                async move {
                    if !matches!(c.actor, Actor::Owner) {
                        return Err(Error::new(Code::Denied, "Only the owner can disconnect a mailbox."));
                    }
                    let id = i.0["id"].as_str().unwrap_or_default().to_string();
                    let mut st = b.state.lock().map_err(Error::internal)?;
                    let index = st
                        .connections
                        .iter()
                        .position(|x| x["id"] == id.as_str())
                        .ok_or_else(|| Error::not_found("connection", &id))?;
                    let ws = c.workspace()?;
                    c.write(|tx| {
                        tx.execute("DELETE FROM connections WHERE workspace_id=? AND id=?", [ws, &id])?;
                        Ok(())
                    })?;
                    st.connections.remove(index);
                    Ok(chausar_kernel::DONE)
                }
            },
        );
        let b = self.clone();
        o.add(
            Op::write("sandbox.connect", "Add sandbox mailboxes")
                .describe("For the playbook check only: mailboxes that exist in the sandbox."),
            move |_: Ctx, i: Any| {
                let b = b.clone();
                async move {
                    let mut st = b.state.lock().map_err(Error::internal)?;
                    for id in i.0["ids"].as_array().into_iter().flatten().filter_map(Value::as_str) {
                        if !st.connections.iter().any(|c| c["id"] == id) {
                            st.connections.push(mailbox(id));
                        }
                    }
                    for a in i.0["accounts"].as_array().into_iter().flatten() {
                        if !st.connections.iter().any(|c| c["id"] == a["id"]) {
                            st.connections.push(account(a));
                        }
                    }
                    Ok(chausar_kernel::DONE)
                }
            },
        );
    }
}

#[cfg(test)]
mod t {
    use super::*;
    use sha2::Digest;

    struct AllowSend;

    impl Module for AllowSend {
        fn name(&self) -> &'static str {
            "allow_sandbox_send"
        }

        fn register(&self, s: &mut Setup) {
            s.ops.add(Op::read("outreach.preflight", "Check the message"), |_: Ctx, _: Any| async {
                Ok(Out(json!({"ok": true})))
            });
        }
    }

    #[tokio::test]
    async fn sandbox_email_reply_evidence_names_only_its_actual_parent() {
        let k =
            chausar_kernel::testkit::kernel(vec![Box::new(Senders::default()), Box::new(AllowSend)]).await;
        let c = chausar_kernel::testkit::owner(&k);
        use chausar_connect::inbox::{self, OutboxState};

        let addr = "candidate@example.test";
        let ws = c.workspace().unwrap();
        c.call("sandbox.connect", json!({"ids": ["con_desk", "con_other"]})).await.unwrap();
        let draft = json!({"to": addr, "channel": "mail", "key": "ask", "subject": "Send this email?",
            "text": "May I send it?", "from": {"connection_id": "con_desk"}});
        let sent = c.call("inbox.send", draft.clone()).await.unwrap()["message"].clone();
        let retry = c.call("inbox.send", draft).await.unwrap()["message"].clone();
        assert_eq!(sent, retry);
        let thread_id = &sent["thread_id"];
        let rfc_id = &sent["meta"]["message_id"];
        assert_eq!(*rfc_id, json!(format!("<{}@sandbox.invalid>", sent["id"].as_str().unwrap())));
        assert_eq!(retry["meta"]["message_id"], *rfc_id);

        k.clock().advance(chausar_kernel::HOUR);
        let received = c
            .call("sandbox.receive", json!({"from": "Candidate@example.test", "text": "Yes"}))
            .await
            .unwrap();
        let unrelated =
            c.call("sandbox.receive", json!({"from": addr, "text": "Yes", "unrelated": true})).await.unwrap();
        let events = k.db().events_after(0, 1000).unwrap();
        let arrival = |reply: &Value| {
            &events
                .iter()
                .find(|e| {
                    e.topic == "inbox" && e.kind == "received" && e.data["message_id"] == reply["message_id"]
                })
                .unwrap()
                .data
        };
        let event = arrival(&received);
        let other = arrival(&unrelated);
        assert_eq!(event["thread_id"], *thread_id);
        assert_eq!(event["in_reply_to"], *rfc_id);
        assert_eq!(event["references"], json!([rfc_id]));
        assert_ne!(other["thread_id"], *thread_id);
        assert_eq!(other["in_reply_to"], Value::Null);
        assert_eq!(other["references"], json!([]));

        let opened = c.call("inbox.thread", json!({"id": thread_id})).await.unwrap();
        let messages = opened["messages"].as_array().unwrap();
        assert_eq!(messages.len(), 2);
        assert_eq!(messages[0]["meta"]["message_id"], *rfc_id);
        assert_eq!(messages[0]["delivery"], "sent");
        assert_eq!(messages[0]["external_id"], sent["external_id"]);
        assert_eq!(messages[1]["meta"]["in_reply_to"], *rfc_id);
        assert_eq!(messages[1]["meta"]["references"], event["references"]);
        assert_eq!(messages[1]["meta"]["message_id"], event["rfc_message_id"]);
        assert_eq!(messages[1]["external_id"], event["external_id"]);

        let separate = c.call("inbox.thread", json!({"id": other["thread_id"]})).await.unwrap();
        let first = &separate["messages"][0]["meta"];
        assert_eq!(first["message_id"], other["rfc_message_id"]);
        assert_ne!(first["message_id"], event["rfc_message_id"]);
        assert_eq!(first["in_reply_to"], Value::Null);
        assert_eq!(first["references"], json!([]));

        let (out, reply, unrelated) = c
            .read(|db| {
                let local = |id: &Value| inbox::message(db, ws, id.as_str().unwrap());
                let out = local(&sent["id"])?;
                let reply = local(&received["message_id"])?;
                let unrelated = local(&unrelated["message_id"])?;
                for m in [&out, &reply, &unrelated] {
                    assert_eq!(
                        inbox::thread(db, ws, &m.thread_id)?.connection_id.as_deref(),
                        Some("con_desk")
                    );
                }
                Ok((out, reply, unrelated))
            })
            .unwrap();
        assert_eq!(out.delivery, Some(OutboxState::Sent));
        assert_eq!(out.receipt_id.as_deref(), sent["receipt_id"].as_str());
        assert_eq!(out.external_id.as_deref(), sent["external_id"].as_str());
        assert_eq!(
            out.meta["sent_to"],
            json!(hex::encode(sha2::Sha256::digest(b"\"candidate@example.test\"")))
        );
        assert_eq!(reply.author, messages[1]["identity_id"].as_str().unwrap());
        assert_eq!(reply.identity_id.as_deref(), event["identity_id"].as_str());
        assert_eq!(unrelated.author, reply.author);
        assert_eq!(separate["messages"][0]["identity_id"], event["identity_id"]);
        assert_eq!(reply.subject.as_deref(), Some("Re: Send this email?"));
        assert_eq!(reply.meta["written_at"], reply.sent_at);
        assert_eq!(reply.meta["imap_received_at"], reply.received_at);
        let fingerprint = out.meta["approval_mailbox"].as_str().unwrap();
        assert!(!fingerprint.is_empty());
        assert_eq!(reply.meta["approval_mailbox"], fingerprint);
        assert_eq!(unrelated.meta["approval_mailbox"], fingerprint);
        let wrong_account =
            c.call("sandbox.receive", json!({"from": addr, "to": "con_other", "text": "Yes"})).await.unwrap();
        let wrong_account =
            c.read(|db| inbox::message(db, ws, wrong_account["message_id"].as_str().unwrap())).unwrap();
        assert_ne!(wrong_account.thread_id, out.thread_id);
        assert_ne!(wrong_account.meta["approval_mailbox"], fingerprint);
        assert!(wrong_account.meta["in_reply_to"].is_null());

        c.call("sandbox.receive", json!({"from": addr, "to": "con_desk", "text": "Hi"})).await.unwrap();
        let legacy = c.call("inbox.thread", json!({"id": thread_id})).await.unwrap();
        let unlinked = &legacy["messages"][2]["meta"];
        assert_eq!(unlinked["in_reply_to"], Value::Null);
        assert_eq!(unlinked["references"], json!([]));
        let cleared = c.call("inbox.forget_threads", json!({"ids": [thread_id, thread_id]})).await.unwrap();
        assert_eq!(cleared["threads"], 1);
        assert_eq!(cleared["messages"], 3);
        assert_eq!(c.call("inbox.thread", json!({"id": thread_id})).await.unwrap_err().code, Code::NotFound);
        let other_thread = &other["thread_id"];
        assert!(c.call("inbox.thread", json!({"id": other_thread})).await.is_ok());
        c.read(|db| {
            for (table, id) in
                [("inbox_messages", &out.id), ("inbox_messages", &reply.id), ("inbox_outbox", &out.id)]
            {
                let count: i64 =
                    db.query_row(&format!("SELECT count(*) FROM {table} WHERE id=?"), [id], |r| r.get(0))?;
                assert_eq!(count, 0);
            }
            Ok(())
        })
        .unwrap();
        assert_eq!(c.call("sandbox.outbox", json!({})).await.unwrap()["count"], 1);

        k.forget(
            "owner",
            &chausar_kernel::Forget {
                workspace_id: ws.to_string(),
                addresses: vec![addr.into()],
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(
            c.call("inbox.thread", json!({"id": other_thread})).await.unwrap_err().code,
            Code::NotFound
        );

        k.shutdown().await;
        std::fs::remove_dir_all(k.home().root()).unwrap();
    }

    fn heard(st: &mut State, channel: &str, from: &str, at: i64) {
        st.messages.push(Msg {
            key: String::new(),
            id: "m".into(),
            thread: "t".into(),
            workspace: String::new(),
            connection: None,
            receipt: None,
            address: from.into(),
            out: false,
            subject: None,
            text: "hi".into(),
            at,
            channel: channel.into(),
            mail: None,
            meta: Value::Null,
        });
    }

    #[test]
    fn channels_refuse_what_the_real_service_refuses() {
        let conn = account(&json!({"id": "con_wa", "channel": "whatsapp",
            "templates": [{"name": "visit_reminder", "language": "en", "text": "Hello {{1}}, see you at {{2}}."}]}));
        let mut st = State::default();
        let to = "+919800000001";
        let day = 86_400_000;
        let free = channel_rules(&st, Some(&conn), "whatsapp", to, "Hi", &Value::Null, day);
        assert_eq!(free.unwrap_err().code, Code::NotAllowedNow);
        let t = json!({"name": "visit_reminder", "language": "en", "params": ["Asha", "10:30"]});
        let (text, used) = channel_rules(&st, Some(&conn), "whatsapp", to, "", &t, day).unwrap();
        let same = "Hello Asha,  see you at 10:30.";
        assert!(channel_rules(&st, Some(&conn), "whatsapp", to, same, &t, day).is_ok());
        assert!(channel_rules(&st, Some(&conn), "whatsapp", to, "Hello Asha, bring cash.", &t, day).is_err());
        assert_eq!(text, "Hello Asha, see you at 10:30.");
        assert_eq!(used["name"], "visit_reminder");
        let short = json!({"name": "visit_reminder", "language": "en", "params": ["Asha"]});
        assert!(channel_rules(&st, Some(&conn), "whatsapp", to, "", &short, day).is_err());
        let other = json!({"name": "offer", "language": "en", "params": []});
        assert!(channel_rules(&st, Some(&conn), "whatsapp", to, "", &other, day).is_err());
        assert!(channel_rules(&st, Some(&conn), "whatsapp", "9800000001", "Hi", &t, day).is_err());
        heard(&mut st, "whatsapp", to, day - 1000);
        assert!(channel_rules(&st, Some(&conn), "whatsapp", to, "Hi", &Value::Null, day).is_ok());
        assert!(channel_rules(&st, Some(&conn), "whatsapp", to, "Hi", &Value::Null, 2 * day).is_err());
        assert!(channel_rules(&st, None, "whatsapp", to, &"x".repeat(5000), &Value::Null, day).is_err());
        assert!(channel_rules(&st, None, "telegram", "42", "Hi", &Value::Null, day).is_err());
        heard(&mut st, "telegram", "42", 0);
        assert!(channel_rules(&st, None, "telegram", "42", "Hi", &Value::Null, 9 * day).is_ok());
        assert_eq!(
            channel_rules(&st, None, "sms", to, "Hi", &Value::Null, day).unwrap_err().code,
            Code::Missing
        );
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_file_goes_with_its_name_and_size_or_nothing_goes() {
        let all = chausar_engine::modules().into_iter().filter(|m| m.name() != "market").collect();
        let k = chausar_kernel::testkit::kernel(all).await;
        let c = chausar_kernel::testkit::owner(&k);
        let f = c
            .call("files.write", json!({"path": "Invoices/INV-0001.pdf", "text": "%PDF-1.4 an invoice"}))
            .await
            .expect("write");
        let id = f["id"].as_str().or_else(|| f["file"]["id"].as_str()).expect("file id").to_string();
        let sha = c.call("files.get", json!({"id": id})).await.expect("get")["sha256"].clone();
        let got = attached(
            &c,
            &json!({"files": [id], "expect": [{"id": id, "name": "INV-0001.pdf", "sha256": sha}]}),
        )
        .await
        .expect("attached");
        assert_eq!(got[0]["name"], "INV-0001.pdf");
        assert_eq!(got[0]["size"], 19);
        let other = json!({"files": [id], "expect": [{"id": id, "name": "INV-0001.pdf", "sha256": "0"}]});
        assert!(attached(&c, &other).await.is_err(), "a file that is not the one agreed to went");
        assert!(attached(&c, &json!({"files": ["fil_none"]})).await.is_err(), "a missing file went");
        k.shutdown().await;
    }
}
