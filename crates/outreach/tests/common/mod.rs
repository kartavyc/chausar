//! An inbox that behaves like the real one from outreach's side, and nothing leaves the process:
//! it asks `outreach.preflight` as `system:inbox`, keeps a receipt for every send, remembers keys,
//! and can lose track, refuse, queue or hang.
#![allow(dead_code)]

use chausar_business::Business;
use chausar_kernel::testkit::{self, START};
use chausar_kernel::{
    Actor, Clock, Code, Ctx, Dispatch, Error, Home, Kernel, Module, NewEvent, Op, Result, Setup,
};
use chausar_outreach::Outreach;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::sync::{Arc, Mutex};

#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub enum Mode {
    #[default]
    Works,
    /// It left, but no answer came.
    Loses,
    /// It left, and then we never hear anything: the moment to pull the plug.
    Hangs,
    Unavailable,
    Queues,
}
#[derive(Clone, Debug)]
pub struct Msg {
    pub id: String,
    pub key: String,
    pub thread: String,
    pub out: bool,
    pub to: String,
    pub from: String,
    pub subject: Option<String>,
    pub text: String,
    pub state: String,
    pub receipt: Option<String>,
    pub at: i64,
    pub meta: Value,
    /// Whose call it was.
    pub by: String,
}
#[derive(Default)]
pub struct Box_ {
    pub mode: Mode,
    /// What really left, in order. The one list that must never hold the same thing twice.
    pub left: Vec<Msg>,
    pub messages: Vec<Msg>,
    pub connections: Vec<Value>,
    pub preflights: Vec<Value>,
    pub thread_fails: bool,
    /// Forget to pass on who it goes out from, as an older inbox would.
    pub drops_from: bool,
    /// Something that happens just before the inbox asks whether this may go: the last moment.
    pub before_asking: Option<Arc<dyn Fn() + Send + Sync>>,
    /// What `inbox.thread` answers, whatever the conversation.
    pub thread_is: Option<Value>,
}
#[derive(Clone, Default)]
pub struct Inbox(pub Arc<Mutex<Box_>>);

#[derive(Deserialize, JsonSchema)]
struct Any(Value);
#[derive(Serialize, JsonSchema)]
struct Out(Value);

pub fn connection(id: &str, connector: &str, email: &str) -> Value {
    json!({ "id": id, "connector": connector, "label": connector, "state": "ready", "account": { "id": id, "name": "Desk", "email": email } })
}

impl Inbox {
    /// Say whose a connected account is (`connections.belongs`), or that it is nobody's.
    pub fn belongs(&self, id: &str, whose: Option<(&str, &str)>) {
        for c in self.0.lock().unwrap().connections.iter_mut().filter(|c| c["id"] == id) {
            c["belongs_to"] =
                whose.map_or(Value::Null, |(t, i)| json!({ "type": t, "id": i, "title": "Someone" }));
        }
    }
    /// Connect another account.
    pub fn connect(&self, c: Value) {
        self.0.lock().unwrap().connections.push(c);
    }
    pub fn left(&self) -> Vec<Msg> {
        self.0.lock().unwrap().left.clone()
    }
    /// The templates an account holds as approved: what they say, as WhatsApp has them.
    pub fn templates(&self, id: &str, t: Value) {
        for c in self.0.lock().unwrap().connections.iter_mut().filter(|c| c["id"] == id) {
            c["templates"] = t.clone();
        }
    }
    pub fn thread_is(&self, v: Value) {
        self.0.lock().unwrap().thread_is = Some(v);
    }
    pub fn before_asking(&self, f: impl Fn() + Send + Sync + 'static) {
        self.0.lock().unwrap().before_asking = Some(Arc::new(f));
    }
    pub fn mode(&self, m: Mode) {
        self.0.lock().unwrap().mode = m;
    }
    async fn send(&self, c: Ctx, i: Value) -> Result<Value> {
        let key = i["key"].as_str().unwrap_or_default().to_string();
        let known = self.0.lock().unwrap().messages.iter().find(|m| m.key == key).cloned();
        let m = match known {
            Some(m) if m.state == "sent" => return Ok(answer(&m, None)),
            Some(m) if m.state == "uncertain" => {
                return Err(Error::new(Code::Uncertain, "We can't tell.")
                    .data(json!({ "message_id": m.id, "receipt_id": m.receipt })));
            }
            Some(m) => m,
            None => {
                let mut b = self.0.lock().unwrap();
                let from = i["from"]["connection_id"].as_str().unwrap_or("first").to_string();
                let (to, thread) = match i["thread_id"].as_str() {
                    Some(t) => (
                        b.messages.iter().find(|m| m.thread == t).map(|m| m.to.clone()).unwrap_or_default(),
                        t.to_string(),
                    ),
                    None => (
                        i["to"].as_str().unwrap_or_default().to_string(),
                        format!("thr_{}", b.messages.len()),
                    ),
                };
                let id = format!("msg_{}", b.messages.len());
                let m = Msg {
                    meta: json!({ "message_id": format!("<{id}@desk.example>"), "template": i["template"], "files": i["files"], "expect": i["expect"] }),
                    id,
                    key,
                    thread,
                    out: true,
                    to,
                    from,
                    subject: i["subject"].as_str().map(Into::into),
                    text: i["text"].as_str().unwrap_or_default().into(),
                    state: "draft".into(),
                    receipt: None,
                    at: c.k.now(),
                    by: c.actor.to_string(),
                };
                b.messages.push(m.clone());
                m
            }
        };
        let mode = self.0.lock().unwrap().mode;
        if mode == Mode::Queues {
            self.set(&m.id, "queued", None);
            return Ok(answer(&Msg { state: "queued".into(), ..m }, Some(c.k.now() + 3 * 3_600_000)));
        }
        let channel = if m.to.contains('@') { "gmail" } else { "whatsapp" };
        let mut p = json!({ "channel": channel, "to": m.to, "text": m.text, "subject": m.subject, "reply_to_thread": m.thread, "purpose": i["purpose"], "about": i["about"], "from": i["from"] });
        if self.0.lock().unwrap().drops_from {
            p["from"] = Value::Null;
        }
        let hook = self.0.lock().unwrap().before_asking.clone();
        if let Some(h) = hook {
            h();
        }
        let v = c.k.ctx(Actor::system("inbox"), Some(c.workspace()?)).call("outreach.preflight", p).await?;
        self.0.lock().unwrap().preflights.push(v.clone());
        if v["ok"] != true {
            return Err(Error::new(Code::Denied, "Not sent.").data(json!({ "blocks": v["blocks"] })));
        }
        let me = self.clone();
        // As the real inbox hands it over: who it is for, the words, and the key of the message.
        // The real inbox keeps the caller's key beside the message (`inbox_outbox.key`); here it rides along.
        let request =
            json!({ "to": m.to, "text": m.text, "key": format!("inbox:{}", m.id), "for": i["key"] });
        let (id, now) = (m.id.clone(), c.k.now());
        let r = c
            .external("stub.send", &format!("inbox:{id}"), "Send a message", request, || async move {
                if mode == Mode::Unavailable {
                    return Dispatch::Rejected(Error::unavailable("The mail service is down."));
                }
                {
                    let mut b = me.0.lock().unwrap();
                    let mut gone = b.messages.iter().find(|m| m.id == id).cloned().expect("message");
                    gone.at = now;
                    b.left.push(gone);
                }
                match mode {
                    Mode::Loses => Dispatch::Unknown("The connection dropped.".into()),
                    Mode::Hangs => std::future::pending().await,
                    _ => Dispatch::Confirmed(json!({ "id": "ext" })),
                }
            })
            .await;
        match r {
            Ok(r) => {
                self.set(&m.id, "sent", Some(r.id.clone()));
                Ok(answer(&Msg { state: "sent".into(), receipt: Some(r.id), ..m }, None))
            }
            Err(e) => {
                let receipt = e.data.as_ref().and_then(|d| d["receipt_id"].as_str()).map(str::to_string);
                self.set(
                    &m.id,
                    if e.code == Code::Uncertain { "uncertain" } else { "failed" },
                    receipt.clone(),
                );
                Err(if e.code == Code::Uncertain {
                    e.data(json!({ "message_id": m.id, "receipt_id": receipt }))
                } else {
                    e
                })
            }
        }
    }
    fn set(&self, id: &str, state: &str, receipt: Option<String>) {
        let mut b = self.0.lock().unwrap();
        if let Some(m) = b.messages.iter_mut().find(|m| m.id == id) {
            m.state = state.into();
            m.receipt = receipt.or(m.receipt.take());
        }
    }
    /// A message from them, announced the way the inbox does.
    pub fn receive(
        &self,
        k: &Kernel,
        from: &str,
        thread: Option<&str>,
        text: &str,
        headers: Value,
    ) -> String {
        let id = self.slip_in(k, from, thread, text, headers.clone());
        let m = self.0.lock().unwrap().messages.iter().find(|m| m.id == id).cloned().unwrap();
        let mut data = json!({
            "message_id": id, "thread_id": m.thread, "channel": if from.contains('@') { "gmail" } else { "whatsapp" }, "from": from, "subject": m.subject,
            "rfc_message_id": null, "in_reply_to": null, "references": null, "auto_submitted": null, "precedence": null, "x_autoreply": null, "delivery_failure": false,
            "group": false, "opted_out": false, "untrusted": true, "preview": text.chars().take(200).collect::<String>()
        });
        for (k, v) in headers.as_object().into_iter().flatten() {
            data[k] = v.clone();
        }
        let ws = testkit::first_workspace(k);
        k.db().write(|tx| tx.emit(NewEvent::new(&ws, "inbox", "received", &m.thread, data.clone()))).unwrap();
        id
    }
    /// The same, before the inbox has told anyone.
    pub fn slip_in(
        &self,
        k: &Kernel,
        from: &str,
        thread: Option<&str>,
        text: &str,
        headers: Value,
    ) -> String {
        let mut b = self.0.lock().unwrap();
        let id = format!("msg_{}", b.messages.len());
        let thread = thread.map_or_else(|| format!("thr_{}", b.messages.len()), str::to_string);
        b.messages.push(Msg {
            id: id.clone(),
            key: String::new(),
            thread,
            out: false,
            to: String::new(),
            from: from.into(),
            subject: headers["subject"].as_str().map(Into::into),
            text: text.into(),
            state: String::new(),
            receipt: None,
            at: k.now(),
            meta: headers,
            by: String::new(),
        });
        id
    }
    fn thread(&self, id: &str) -> Result<Value> {
        let b = self.0.lock().unwrap();
        if b.thread_fails {
            return Err(Error::unavailable("The inbox is busy."));
        }
        if let Some(v) = &b.thread_is {
            return Ok(v.clone());
        }
        let all: Vec<&Msg> = b.messages.iter().filter(|m| m.thread == id).collect();
        let ids: Vec<Value> = all
            .iter()
            .filter(|m| !m.out)
            .map(|m| json!({ "id": format!("idn_{}", m.from), "channel": "gmail", "address": m.from }))
            .collect();
        let messages: Vec<Value> = all
            .iter()
            .map(|m| json!({ "id": m.id, "thread_id": id, "direction": if m.out { "out" } else { "in" }, "identity_id": format!("idn_{}", m.from), "text": m.text, "subject": m.subject, "received_at": m.at, "sent_at": m.at, "meta": m.meta }))
            .collect();
        Ok(json!({ "thread": { "id": id }, "person": { "identities": ids }, "messages": messages }))
    }
}
fn answer(m: &Msg, at: Option<i64>) -> Value {
    json!({ "state": m.state, "scheduled_for": at, "message": { "id": m.id, "thread_id": m.thread, "external_id": "ext", "receipt_id": m.receipt, "meta": m.meta } })
}

/// Stands in for the agents module: gives the answer it was told to, and remembers what it was asked.
#[derive(Clone, Default)]
pub struct Reader {
    pub answer: Arc<Mutex<Value>>,
    pub asked: Arc<Mutex<Vec<Value>>>,
}
impl Module for Reader {
    fn name(&self) -> &'static str {
        "stub_agents"
    }
    fn register(&self, s: &mut Setup) {
        let me = self.clone();
        s.ops.add(Op::write("agents.ask", "Ask an agent one thing"), move |_: Ctx, i: Any| {
            let me = me.clone();
            async move {
                me.asked.lock().unwrap().push(i.0);
                let data = me.answer.lock().unwrap().clone();
                if data.is_null() {
                    return Err(Error::unavailable("No agent is connected."));
                }
                Ok(Out(json!({ "run_id": "run_1", "text": "", "data": data })))
            }
        });
    }
}

pub struct Stub(pub Inbox);
impl Module for Stub {
    fn name(&self) -> &'static str {
        "stub_inbox"
    }
    fn register(&self, s: &mut Setup) {
        let o = &mut s.ops;
        let b = self.0.clone();
        o.add(
            Op::new(chausar_kernel::Effect::Send, "inbox.send", "Send a message"),
            move |c: Ctx, i: Any| {
                let b = b.clone();
                async move { b.send(c, i.0).await.map(Out) }
            },
        );
        let b = self.0.clone();
        o.add(Op::read("inbox.thread", "Open a conversation"), move |_: Ctx, i: Any| {
            let b = b.clone();
            async move { b.thread(i.0["id"].as_str().unwrap_or_default()).map(Out) }
        });
        let b = self.0.clone();
        o.add(Op::write("inbox.discard", "Throw away a draft"), move |_: Ctx, i: Any| {
            let b = b.clone();
            async move {
                b.set(i.0["id"].as_str().unwrap_or_default(), "discarded", None);
                Ok(chausar_kernel::DONE)
            }
        });
        let b = self.0.clone();
        o.add(Op::read("connections.list", "List connected accounts"), move |_: Ctx, _: Any| {
            let b = b.clone();
            async move { Ok(Out(json!(b.0.lock().unwrap().connections))) }
        });
    }
}

/// The person at the desk, and everything they can reach.
pub struct Desk {
    pub k: Kernel,
    pub inbox: Inbox,
    pub owner: Ctx,
    pub ws: String,
}
pub fn modules(inbox: &Inbox) -> Vec<Box<dyn Module>> {
    vec![Box::new(Business), Box::new(Stub(inbox.clone())), Box::new(Outreach)]
}
impl Desk {
    pub async fn new() -> Desk {
        let inbox = Inbox::default();
        inbox.0.lock().unwrap().connections = vec![
            connection("con_mail", "gmail", "desk@studio.example"),
            connection("con_wa", "whatsapp", "+442079460000"),
        ];
        inbox.templates(
            "con_wa",
            json!([
                { "name": "appointment_reminder", "language": "en", "text": "Hello {{1}}, your appointment is at {{2}}." },
                { "name": "final_payment_notice", "language": "en", "text": "Final notice: {{1}} is due now. Pay at {{2}}." }
            ]),
        );
        Desk::open(testkit::temp_home(), START, inbox).await
    }
    /// With the files module, so messages can carry files from the workspace.
    pub async fn with_files() -> Desk {
        let inbox = Inbox::default();
        inbox.0.lock().unwrap().connections = vec![
            connection("con_mail", "gmail", "desk@studio.example"),
            connection("con_wa", "whatsapp", "+442079460000"),
        ];
        let mut all = modules(&inbox);
        all.push(Box::new(chausar_files::FilesModule::default()));
        Desk::with(testkit::temp_home(), START, inbox, all).await
    }
    /// A file in the workspace: its id.
    pub async fn file(&self, path: &str, text: &str) -> String {
        self.ok("files.write", json!({ "path": path, "text": text })).await;
        self.ok("files.get", json!({ "path": path })).await["id"].as_str().unwrap().to_string()
    }
    /// With an agent that answers as told.
    pub async fn with_reader(reader: &Reader) -> Desk {
        Desk::with_more(vec![Box::new(reader.clone())]).await
    }
    pub async fn with_more(more: Vec<Box<dyn Module>>) -> Desk {
        let inbox = Inbox::default();
        inbox.0.lock().unwrap().connections = vec![connection("con_mail", "gmail", "desk@studio.example")];
        let mut all = modules(&inbox);
        all.extend(more);
        Desk::with(testkit::temp_home(), START, inbox, all).await
    }
    pub async fn open(home: Home, at: i64, inbox: Inbox) -> Desk {
        let all = modules(&inbox);
        Desk::with(home, at, inbox, all).await
    }
    async fn with(home: Home, at: i64, inbox: Inbox, all: Vec<Box<dyn Module>>) -> Desk {
        let k = testkit::open(home, Clock::manual(at), all);
        k.start().await.expect("starts");
        Desk { owner: testkit::owner(&k), ws: testkit::first_workspace(&k), k, inbox }
    }
    /// Pull the plug and start again on the same data.
    pub async fn restart(self) -> Desk {
        let (home, at) = (Home::new(self.k.home().root()), self.k.now());
        self.k.shutdown().await;
        Desk::open(home, at, self.inbox).await
    }
    pub async fn ok(&self, op: &str, i: Value) -> Value {
        self.owner.call(op, i).await.unwrap_or_else(|e| panic!("{op}: {e:?}"))
    }
    pub async fn err(&self, op: &str, i: Value) -> Error {
        match self.owner.call(op, i).await {
            Err(e) => e,
            Ok(v) => panic!("{op} should be refused, gave {v}"),
        }
    }
    pub async fn get(&self, id: &str) -> Value {
        self.ok("outreach.get", json!({ "id": id })).await
    }
    /// Three emails, two working days apart.
    pub fn plan(&self, to: &str) -> Value {
        json!({
            "recipient": { "name": "Asha Rao", "address": to, "channel": "gmail" }, "purpose": "outreach",
            "steps": [
                { "subject": "Your garden plans", "text": "Hello Asha, I saw your garden plans and would like to help." },
                { "working_days": 2, "text": "Hello Asha, did you have a moment to look at this?" },
                { "working_days": 2, "text": "Hello Asha, this is my last note about it." }
            ]
        })
    }
    pub async fn start(&self, to: &str) -> String {
        self.ok("outreach.start", self.plan(to)).await["id"].as_str().unwrap().to_string()
    }
    pub async fn approve(&self, id: &str, n: usize) -> Value {
        let s = self.get(id).await;
        self.ok(
            "outreach.approve",
            json!({ "id": id, "step": n.to_string(), "fingerprint": s["steps"][n - 1]["fingerprint"] }),
        )
        .await
    }
    /// Move time to when the next message is due. One that is already due may leave before we look.
    pub async fn to_next(&self, id: &str) {
        if let Some(at) = self.get(id).await["next_at"].as_i64() {
            self.k.clock().advance((at - self.k.now()).max(0) + 1);
        }
    }
    pub async fn until(&self, what: &str, f: impl Fn(&Value) -> bool, id: &str) -> Value {
        for _ in 0..400 {
            let v = self.get(id).await;
            if f(&v) {
                return v;
            }
            tokio::time::sleep(std::time::Duration::from_millis(15)).await;
        }
        panic!("timed out waiting for {what}: {:#}", self.get(id).await);
    }
    pub async fn sent(&self, id: &str, n: usize) -> Value {
        self.until("a sent message", |v| v["steps"][n - 1]["state"] == "sent", id).await
    }
    /// Approve the next message and let it go, however often it has to wait for something first.
    pub async fn send_next(&self, id: &str, n: usize) -> Value {
        self.approve(id, n).await;
        for _ in 0..5 {
            let due = self.get(id).await["next_at"].clone();
            self.to_next(id).await;
            let s = self
                .until(
                    "it to go or wait",
                    |v| v["steps"][n - 1]["state"] == "sent" || v["next_at"] != due,
                    id,
                )
                .await;
            if s["steps"][n - 1]["state"] == "sent" {
                return s;
            }
        }
        panic!("it never left: {:#}", self.get(id).await);
    }
    pub async fn settle_down(&self) {
        // Long enough for the job runner, which looks every second.
        tokio::time::sleep(std::time::Duration::from_millis(1300)).await;
    }
    pub fn sql<T: chausar_kernel::rusqlite::types::FromSql>(&self, q: &str) -> T {
        self.k.db().read(|c| Ok(c.query_row(q, [], |r| r.get(0))?)).unwrap()
    }
}
