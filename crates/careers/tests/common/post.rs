//! An inbox as the real outreach module sees it: it asks `outreach.preflight` before anything goes,
//! keeps a receipt for each send, and can lose track. Nothing leaves the process.

use chausar_connect::inbox::direct_email::SenderAuthentication;
use chausar_kernel::rusqlite::{OptionalExtension, params};
use chausar_kernel::testkit;
use chausar_kernel::{
    Actor, Code, Ctx, Dispatch, Effect, Error, Kernel, Module, NewEvent, Op, Result, Setup,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};
use tokio::sync::oneshot;

#[derive(Clone, Debug)]
pub struct Letter {
    pub id: String,
    pub key: String,
    pub thread: String,
    pub out: bool,
    pub to: String,
    pub from: String,
    pub text: String,
    pub state: String,
    pub receipt: Option<String>,
    pub at: i64,
}
#[derive(Default)]
pub struct Room {
    /// What really left, in order.
    pub left: Vec<Letter>,
    pub all: Vec<Letter>,
    /// It leaves, and the answer never arrives.
    pub loses: bool,
    /// Why preflight held something back.
    pub held: Vec<Value>,
    direct_mail: bool,
    hold_accounts: Option<(usize, oneshot::Receiver<()>)>,
}
type AuthenticatedSenders = BTreeMap<(String, String), String>;

#[derive(Clone, Default)]
pub struct Post(pub Arc<Mutex<Room>>, Arc<Mutex<AuthenticatedSenders>>);

#[derive(Deserialize, JsonSchema)]
struct Any(Value);
#[derive(Serialize, JsonSchema)]
struct Out(Value);

impl Post {
    pub fn with_direct_mail() -> Self {
        let post = Self::default();
        post.0.lock().unwrap().direct_mail = true;
        post
    }

    /// The fixture attests the sender separately from the records read by the inbox.
    pub fn attest(&self, c: &Ctx, external_id: &str, address: &str) {
        self.1.lock().unwrap().insert((c.workspace().unwrap().into(), external_id.into()), address.into());
    }

    /// File an ordinary delivery. The caller controls which mailbox the provider attests.
    pub fn direct_reply(c: &Ctx, question: &Value, address: &str, quote: &str) -> Value {
        let id = question["id"].as_str().unwrap();
        let thread = format!("thr_{id}");
        let person = format!("per_{id}");
        let identity = format!("idn_{id}");
        let outgoing = format!("msg_{id}");
        let answer = format!("msg_answer_{id}");
        let rfc = format!("<{outgoing}@desk.example>");
        let answer_rfc = format!("<{answer}@mail.example>");
        let subject = question["subject"].as_str().unwrap();
        let text = question["text"].as_str().unwrap();
        let recipient = chausar_connect::inbox::direct_email::recipient_hash(address).unwrap();
        let ws = c.workspace().unwrap();
        c.k.clock().advance(2000);
        c.write(|tx| {
            let now = tx.now;
            // Different questions to the same address share the same inbox identity.
            let existing: Option<(String, String)> = tx.query_row(
                "SELECT person_id, id FROM inbox_identities WHERE workspace_id=? AND channel='mail' AND address=?",
                params![ws, address], |row| Ok((row.get(0)?, row.get(1)?)),
            ).optional()?;
            let (person, identity) = if let Some(found) = existing {
                found
            } else {
                tx.execute("INSERT INTO inbox_people(id,workspace_id,name,created_at,updated_at) VALUES(?,?,'Fictional candidate',?,?)",
                    params![person, ws, now, now])?;
                tx.execute("INSERT INTO inbox_identities(id,workspace_id,person_id,channel,address,created_at) VALUES(?,?,?,'mail',?,?)",
                    params![identity, ws, person, address, now])?;
                (person, identity)
            };
            tx.execute("INSERT INTO inbox_threads(id,workspace_id,channel,connection_id,external_thread,subject,person_id,group_chat,state,last_message_at,unread,created_at,updated_at,reply_identity)
                VALUES(?1,?2,'mail','con_desk',?1,?3,?4,0,'open',?5,1,?5,?5,?6)", params![thread, ws, subject, person, now, identity])?;
            tx.execute("INSERT INTO inbox_messages(id,workspace_id,thread_id,direction,author,text,subject,attachments,external_id,sent_at,received_at,meta)
                VALUES(?1,?2,?3,'out','owner',?4,?5,'[]',?1,?6,?6,?7)",
                params![outgoing, ws, thread, text, subject, now-1000,
                    json!({"message_id": rfc, "sent_to":recipient, "approval_mailbox":"demo-desk"}).to_string()])?;
            tx.execute("INSERT INTO inbox_outbox(id,workspace_id,thread_id,state,key,created_at,updated_at) VALUES(?1,?2,?3,'sent',?1,?4,?4)",
                params![outgoing, ws, thread, now-1000])?;
            tx.execute("INSERT INTO inbox_messages(id,workspace_id,thread_id,direction,author,identity_id,text,subject,attachments,external_id,sent_at,received_at,meta)
                VALUES(?1,?2,?3,'in',?4,?4,?5,?6,'[]',?1,?7,?7,?8)",
                params![answer, ws, thread, identity, quote, format!("Re: {subject}"), now,
                    json!({"message_id":answer_rfc,"in_reply_to":rfc,"references":[rfc],"approval_mailbox":"demo-desk",
                           "imap_received_at":now,"written_at":now}).to_string()])?;
            Ok(())
        }).unwrap();
        json!({"thread_id":thread,"message_id":answer})
    }

    /// Hold one account lookup, after the given number have gone through.
    pub fn hold_accounts_after(&self, skip: usize) -> oneshot::Sender<()> {
        let (release, wait) = oneshot::channel();
        self.0.lock().unwrap().hold_accounts = Some((skip, wait));
        release
    }
    pub fn left(&self, to: &str) -> Vec<Letter> {
        self.0.lock().unwrap().left.iter().filter(|l| l.to == to).cloned().collect()
    }
    pub fn loses(&self, yes: bool) {
        self.0.lock().unwrap().loses = yes;
    }
    fn set(&self, id: &str, state: &str, receipt: Option<String>) {
        if let Some(l) = self.0.lock().unwrap().all.iter_mut().find(|l| l.id == id) {
            l.state = state.into();
            l.receipt = receipt.or(l.receipt.take());
        }
    }
    async fn send(&self, c: Ctx, i: Value) -> Result<Value> {
        let s = |k: &str| i[k].as_str().unwrap_or_default().to_string();
        let l = {
            let mut r = self.0.lock().unwrap();
            match r.all.iter().find(|l| l.key == s("key")).cloned() {
                Some(l) if l.state == "sent" => return Ok(said(&l)),
                Some(l) if l.state == "uncertain" => {
                    return Err(Error::new(Code::Uncertain, "We cannot tell.")
                        .data(json!({"message_id": l.id, "receipt_id": l.receipt})));
                }
                Some(l) => l,
                None => {
                    let n = r.all.len();
                    let to = match i["thread_id"].as_str() {
                        Some(t) => r
                            .all
                            .iter()
                            .find(|l| l.thread == t && l.out)
                            .map(|l| l.to.clone())
                            .unwrap_or_default(),
                        None => s("to"),
                    };
                    let l = Letter {
                        id: format!("msg_{n}"),
                        key: s("key"),
                        thread: i["thread_id"].as_str().map_or_else(|| format!("thr_{n}"), Into::into),
                        out: true,
                        to,
                        from: i["from"]["connection_id"].as_str().unwrap_or("first").into(),
                        text: s("text"),
                        state: "draft".into(),
                        receipt: None,
                        at: c.k.now(),
                    };
                    r.all.push(l.clone());
                    l
                }
            }
        };
        let channel = if l.to.contains('@') { "gmail" } else { "whatsapp" };
        let v = c
            .k
            .ctx(Actor::system("inbox"), Some(c.workspace()?))
            .call("outreach.preflight", json!({"channel": channel, "to": l.to, "text": l.text, "subject": i["subject"], "reply_to_thread": l.thread, "purpose": i["purpose"], "about": i["about"], "from": i["from"], "send_key": l.key}))
            .await?;
        if v["ok"] != true {
            self.0.lock().unwrap().held.push(v["blocks"].clone());
            return Err(Error::new(
                Code::Denied,
                v["blocks"][0]["message"].as_str().unwrap_or("Not sent.").to_string(),
            )
            .data(json!({"blocks": v["blocks"]})));
        }
        let (me, id, loses) = (self.clone(), l.id.clone(), self.0.lock().unwrap().loses);
        let r = c
            .external("stub.send", &format!("inbox:{}", l.id), "Send a message", json!({}), || async move {
                let mut r = me.0.lock().unwrap();
                let gone = r.all.iter().find(|l| l.id == id).cloned().expect("letter");
                r.left.push(gone);
                if loses {
                    Dispatch::Unknown("The line dropped.".into())
                } else {
                    Dispatch::Confirmed(json!({"id": format!("ext_{id}")}))
                }
            })
            .await;
        match r {
            Ok(r) => {
                self.set(&l.id, "sent", Some(r.id.clone()));
                Ok(said(&Letter { state: "sent".into(), receipt: Some(r.id), ..l }))
            }
            Err(e) => {
                let receipt = e.data.as_ref().and_then(|d| d["receipt_id"].as_str()).map(str::to_string);
                self.set(
                    &l.id,
                    if e.code == Code::Uncertain { "uncertain" } else { "failed" },
                    receipt.clone(),
                );
                Err(e.data(json!({"message_id": l.id, "receipt_id": receipt})))
            }
        }
    }
    /// Someone writes back.
    pub fn receive(&self, k: &Kernel, from: &str, thread: Option<&str>, text: &str, auto: bool) {
        self.receive_about(k, from, thread, None, text, auto);
    }
    pub fn receive_about(
        &self,
        k: &Kernel,
        from: &str,
        thread: Option<&str>,
        subject: Option<&str>,
        text: &str,
        auto: bool,
    ) {
        let (id, thread) = {
            let mut r = self.0.lock().unwrap();
            let n = r.all.len();
            let thread = thread.map_or_else(|| format!("thr_{n}"), str::to_string);
            r.all.push(Letter {
                id: format!("msg_{n}"),
                key: String::new(),
                thread: thread.clone(),
                out: false,
                to: String::new(),
                from: from.into(),
                text: text.into(),
                state: String::new(),
                receipt: None,
                at: k.now(),
            });
            (format!("msg_{n}"), thread)
        };
        let data = json!({
            "message_id": id, "thread_id": thread, "channel": if from.contains('@') { "gmail" } else { "whatsapp" }, "from": from, "subject": subject,
            "external_id": format!("ext_{id}"), "rfc_message_id": null, "in_reply_to": null, "references": null, "auto_submitted": auto.then_some("auto-replied"), "precedence": null, "x_autoreply": null,
            "delivery_failure": false, "group": false, "opted_out": false, "untrusted": true, "preview": text
        });
        let ws = testkit::first_workspace(k);
        k.db().write(|tx| tx.emit(NewEvent::new(&ws, "inbox", "received", &thread, data))).unwrap();
    }
    fn thread(&self, id: &str) -> Value {
        let r = self.0.lock().unwrap();
        let all: Vec<&Letter> = r.all.iter().filter(|l| l.thread == id).collect();
        let people: Vec<Value> = all
            .iter()
            .filter(|l| !l.out)
            .map(|l| json!({"id": format!("idn_{}", l.from), "channel": "gmail", "address": l.from}))
            .collect();
        let messages: Vec<Value> = all
            .iter()
            .map(|l| json!({"id": l.id, "external_id": format!("ext_{}", l.id), "thread_id": id, "direction": if l.out { "out" } else { "in" }, "identity_id": format!("idn_{}", l.from), "text": l.text, "subject": null, "received_at": l.at, "sent_at": l.at, "meta": {}}))
            .collect();
        json!({"thread": {"id": id, "external_thread": format!("out_{id}")}, "person": {"identities": people}, "messages": messages})
    }
}
fn said(l: &Letter) -> Value {
    json!({"state": l.state, "message": {"id": l.id, "thread_id": l.thread, "external_id": format!("ext_{}", l.id), "receipt_id": l.receipt, "meta": {}}})
}
impl Module for Post {
    fn name(&self) -> &'static str {
        "post"
    }
    fn register(&self, s: &mut Setup) {
        if self.0.lock().unwrap().direct_mail {
            let authenticated = self.1.clone();
            s.provide(Arc::new(SenderAuthentication(Box::new(move |ws, connector, account, id| {
                if connector != "mail" || account != "con_desk" {
                    return None;
                }
                authenticated.lock().ok()?.get(&(ws.into(), id.into())).cloned()
            }))));
        }
        let p = self.clone();
        s.ops.add(Op::new(Effect::Send, "inbox.send", "Send a message"), move |c: Ctx, i: Any| {
            let p = p.clone();
            async move { p.send(c, i.0).await.map(Out) }
        });
        let p = self.clone();
        s.ops.add(Op::read("inbox.thread", "Open a conversation"), move |c: Ctx, i: Any| {
            let p = p.clone();
            async move {
                let id = i.0["id"].as_str().unwrap_or_default();
                if id.starts_with("thr_caq_") {
                    let thread = chausar_connect::inbox::ops::thread_view(&c, id).await?;
                    return Ok(Out(serde_json::to_value(thread)?));
                }
                Ok(Out(p.thread(id)))
            }
        });
        let p = self.clone();
        s.ops.add(Op::write("inbox.discard", "Throw away a draft"), move |_: Ctx, i: Any| {
            let p = p.clone();
            async move {
                p.set(i.0["id"].as_str().unwrap_or_default(), "discarded", None);
                Ok(chausar_kernel::DONE)
            }
        });
        let p = self.clone();
        s.ops.add(Op::read("connections.list", "List connected accounts"), move |c: Ctx, _: Any| {
            let wait = {
                let mut room = p.0.lock().unwrap();
                match &mut room.hold_accounts {
                    Some((0, _)) => room.hold_accounts.take().map(|(_, wait)| wait),
                    Some((skip, _)) => {
                        *skip -= 1;
                        None
                    }
                    None => None,
                }
            };
            async move {
                if let Some(wait) = wait {
                    wait.await.expect("release the account lookup");
                }
                let mut accounts = c.read(|db| chausar_connect::connection::list(db, c.workspace()?, None))?
                    .into_iter().map(serde_json::to_value).collect::<serde_json::Result<Vec<_>>>()?;
                for (id, connector, at) in [
                    ("con_one", "gmail", "one@mail.example"),
                    ("con_two", "gmail", "two@mail.example"),
                    ("con_wa", "whatsapp", "+442079460000"),
                ] {
                    if !accounts.iter().any(|a| a["id"] == id) {
                        accounts.push(json!({"id": id, "connector": connector, "label": at, "state": "ready", "account": {"id": id, "name": at, "email": at}}));
                    }
                }
                Ok(Out(json!(accounts)))
            }
        });
    }
}
