//! A small world around the careers module. The kernel, its database, jobs and events are real. The
//! other modules are stand-ins that keep every call, so a test can say exactly what was asked of
//! them and that nothing else was. Nothing leaves the process.
#![allow(dead_code)]

pub mod hermes;
pub mod moves;
pub mod phone;
pub mod post;
pub mod site;
pub mod steady;
pub mod switch;

use chausar_careers::Careers;
use chausar_careers::applications::Submitter;
use chausar_careers::sources::adapters::Bases;
use chausar_kernel::testkit;
pub use chausar_kernel::testkit::START;
use chausar_kernel::{
    Actor, Autonomy, Clock, Code, Ctx, DAY, Effect, Error, Facts, Home, Kernel, Module, NewEvent, Op, Result,
    Setup,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

pub const HOUR: i64 = 3_600_000;

/// Addresses and records, purpose, granted, when.
type Said = (Vec<String>, String, bool, i64);

type Answer = Box<dyn Fn(&Value) -> Result<Value> + Send + Sync>;
#[derive(Default)]
pub struct Others {
    pub calls: Mutex<Vec<(String, String, Value)>>,
    /// The consent ledger: the addresses and records it is about, purpose, granted, when.
    consent: Mutex<Vec<Said>>,
    blocked: Mutex<Vec<String>>,
    /// What `agents.ask` answers.
    ask: Mutex<Option<Answer>>,
    /// What `documents.text` finds in a file.
    files: Mutex<BTreeMap<String, Result<String>>>,
    sequences: Mutex<BTreeMap<String, Value>>,
    /// Conversations, as `inbox.thread` shows them.
    threads: Mutex<BTreeMap<String, Value>>,
    /// Files that were made, with what is in them now.
    pub made: Mutex<BTreeMap<String, String>>,
    bytes: Mutex<BTreeMap<String, String>>,
    /// How freely each run may act. Anything else has the usual level.
    pub levels: Mutex<BTreeMap<String, Autonomy>>,
    /// Somebody added a guest to every event in the calendar.
    pub guests: std::sync::atomic::AtomicBool,
    /// Nobody connected an AI provider.
    pub no_provider: std::sync::atomic::AtomicBool,
    /// What `inbox.send` answers instead of "sent", when a test says so.
    sends: Mutex<Option<Answer>>,
}
impl Others {
    /// Every call of one operation, in order.
    pub fn called(&self, op: &str) -> Vec<Value> {
        self.calls.lock().unwrap().iter().filter(|c| c.0 == op).map(|c| c.2.clone()).collect()
    }
    pub fn forget(&self) {
        self.calls.lock().unwrap().clear();
    }
    pub fn answers(&self, f: impl Fn(&Value) -> Result<Value> + Send + Sync + 'static) {
        *self.ask.lock().unwrap() = Some(Box::new(f));
    }
    /// Let the inbox answer like this from now on.
    pub fn sends(&self, f: impl Fn(&Value) -> Result<Value> + Send + Sync + 'static) {
        *self.sends.lock().unwrap() = Some(Box::new(f));
    }
    /// When this number last wrote to us.
    pub fn last_from(&self, from: &str) -> Option<i64> {
        let all = self.threads.lock().unwrap();
        all.values()
            .filter(|t| t["person"]["identities"][0]["address"] == from)
            .flat_map(|t| t["messages"].as_array().cloned().unwrap_or_default())
            .filter(|m| m["direction"] == "in")
            .filter_map(|m| m["sent_at"].as_i64())
            .max()
    }
    pub fn file(&self, id: &str, text: Result<&str>) {
        self.files.lock().unwrap().insert(id.into(), text.map(Into::into));
    }
    pub fn is_blocked(&self, v: &str) -> bool {
        self.blocked.lock().unwrap().iter().any(|b| b == v)
    }
    pub fn consents(&self, who: &str, purpose: &str, granted: bool, at: i64) {
        self.consent.lock().unwrap().push((vec![who.into()], purpose.into(), granted, at));
    }
    /// Who asked for each call of one operation, in order.
    pub fn callers(&self, op: &str) -> Vec<String> {
        self.calls.lock().unwrap().iter().filter(|c| c.0 == op).map(|c| c.1.clone()).collect()
    }
    /// A message in the inbox, in or out, from a number or address. Gives what points at it.
    pub fn wrote(&self, from: &str, text: &str, inbound: bool, at: i64) -> Value {
        let mut all = self.threads.lock().unwrap();
        let (t, m) = (format!("thr_{}", all.len()), format!("in_{}", all.len()));
        all.insert(t.clone(), json!({
            "thread": {"id": t}, "untrusted": true,
            "person": {"id": "per_1", "identities": [{"id": "idn_1", "channel": "whatsapp", "address": from}]},
            "messages": [{"id": m, "thread_id": t, "direction": if inbound { "in" } else { "out" }, "identity_id": "idn_1", "text": text, "sent_at": at}]
        }));
        json!({"thread_id": t, "message_id": m})
    }
    /// Things that would reach someone.
    pub fn reached(&self) -> usize {
        ["inbox.send", "outreach.start", "calendar.book"].iter().map(|o| self.called(o).len()).sum()
    }
}
fn subjects(i: &Value) -> Vec<String> {
    [&i["about"]["id"], &i["address"]].into_iter().filter_map(|v| v.as_str()).map(Into::into).collect()
}

#[derive(Deserialize, JsonSchema)]
struct Any(Value);
#[derive(Serialize, JsonSchema)]
struct Out(Value);

type Does = fn(&Others, &Ctx, &Value) -> Result<Value>;
fn outreach(s: &mut Setup, op: &dyn Fn(&mut Setup, &'static str, Does)) {
    op(s, "consent.record", |o, c, i| {
        // The real ledger knows one word for "every channel" and "everything", and it is `*`.
        assert!(i["channel"] != "any" && i["purpose"] != "any", "{i}");
        assert!(i["granted"] != true || i["channel"].is_string(), "a yes names its channel: {i}");
        o.consent.lock().unwrap().push((
            subjects(i),
            i["purpose"].as_str().unwrap_or_default().into(),
            i["granted"] == true,
            c.k.now(),
        ));
        Ok(json!({ "id": "cns_1" }))
    });
    op(s, "consent.check", |o, _, i| {
        assert!(i["channel"].is_string(), "a question names its channel: {i}");
        let (who, want) = (subjects(i), i["purpose"].as_str().unwrap_or_default());
        let log = o.consent.lock().unwrap();
        let last = log
            .iter()
            .rev()
            .find(|r| r.0.iter().any(|a| who.contains(a)) && (r.1 == want || (r.1 == "*" && !r.2)));
        Ok(match last {
            Some(r) if r.2 => {
                json!({"allowed": true, "why": "They agreed to this.", "record": {"evidence": {"at": r.3}, "recorded_at": r.3}})
            }
            Some(_) => {
                json!({"allowed": false, "why": "They said no. Only a new yes from them changes that."})
            }
            None => json!({"allowed": false, "why": "There is no record that they agreed to this."}),
        })
    });
    op(s, "suppression.add", |o, _, i| {
        o.blocked.lock().unwrap().push(i["value"].as_str().unwrap_or_default().into());
        Ok(json!({ "already": false }))
    });
    op(s, "suppression.list", |o, _, _| {
        let all: Vec<Value> = o
            .blocked
            .lock()
            .unwrap()
            .iter()
            .map(|v| json!({"value": v, "reason": "asked to stop", "source": "careers"}))
            .collect();
        Ok(json!({"total": all.len(), "entries": all}))
    });
    op(s, "suppression.check", |o, _, i| {
        let all = i["addresses"].as_array().cloned().unwrap_or_default();
        Ok(json!(
            all.iter()
                .map(|a| json!({"address": a, "suppressed": o.is_blocked(a.as_str().unwrap_or_default())}))
                .collect::<Vec<_>>()
        ))
    });
    op(s, "outreach.rules", |_, _, _| Ok(json!({"purposes": [{"name": "outreach"}]})));
    op(s, "outreach.purpose_save", |_, _, i| Ok(i.clone()));
    op(s, "outreach.exclusions_save", |_, _, i| Ok(i.clone()));
    op(s, "outreach.start", |o, c, i| {
        let from = if let Some(id) = i["from"]["connection_id"].as_str() {
            id.to_owned()
        } else {
            c.read(|db| {
                Ok(db.query_row(
                    "SELECT id FROM connections WHERE workspace_id=? AND belongs_id=?",
                    [c.workspace()?, i["from"]["whose"]["id"].as_str().unwrap()],
                    |r| r.get(0),
                )?)
            })?
        };
        let mut all = o.sequences.lock().unwrap();
        let id = format!("seq_{}", all.len() + 1);
        let v = json!({"id": id, "state": "waiting", "fingerprint": format!("print_{id}"), "input": i, "from": {"connection_id": from}, "ended_by": null});
        all.insert(id, v.clone());
        Ok(v)
    });
    op(s, "outreach.approve", |_, c, i| {
        if !matches!(c.actor, Actor::Owner) {
            return Err(Error::new(Code::Denied, "Only a person can approve a message."));
        }
        Ok(json!({"id": i["id"], "state": "active"}))
    });
    op(s, "outreach.get", |o, _, i| {
        o.sequences
            .lock()
            .unwrap()
            .get(i["id"].as_str().unwrap_or_default())
            .cloned()
            .ok_or_else(|| Error::not_found("sequence", "x"))
    });
    op(s, "outreach.stop", |o, _, i| {
        if let Some(v) = o.sequences.lock().unwrap().get_mut(i["id"].as_str().unwrap_or_default()) {
            v["ended_by"] = json!("by_hand");
        }
        Ok(json!({}))
    });
    op(s, "inbox.thread", |o, _, i| {
        let all = o.threads.lock().unwrap();
        all.get(i["id"].as_str().unwrap_or_default())
            .cloned()
            .ok_or_else(|| Error::not_found("conversation", "x"))
    });
    op(s, "inbox.send", |o, _, i| match &*o.sends.lock().unwrap() {
        Some(f) => f(i),
        None => Ok(json!({"state": "sent", "message": {"id": format!("msg_{}", i["key"])}})),
    });
}

/// Which web addresses were seen. The tables come with the `connect` module.
struct Net;
impl Module for Net {
    fn name(&self) -> &'static str {
        "net"
    }
    fn migrations(&self) -> Vec<chausar_kernel::Migration> {
        chausar_net::seen::MIGRATIONS.to_vec()
    }
    fn register(&self, _: &mut Setup) {}
}

/// Stands in for agents, documents and calendar, with their shapes, and for outreach and the inbox
/// unless the real outreach module is there.
pub struct Stand(pub Arc<Others>, pub bool, pub Option<Arc<chausar_connect::Hub>>);
impl Module for Stand {
    fn name(&self) -> &'static str {
        "stand"
    }
    fn migrations(&self) -> Vec<chausar_kernel::Migration> {
        chausar_connect::MIGRATIONS.to_vec()
    }
    fn register(&self, s: &mut Setup) {
        let op = |s: &mut Setup, name: &'static str, f: fn(&Others, &Ctx, &Value) -> Result<Value>| {
            let (o, seen) = (self.0.clone(), self.0.clone());
            // The same seriousness as the real ones, so permissions treat them alike.
            let how = match name {
                "inbox.send" => Op::new(Effect::Send, name, name).facts(|v| Facts {
                    recipient: v["to"].as_str().map(Into::into),
                    summary: v["text"].as_str().map(Into::into),
                    ..Default::default()
                }),
                "inbox.thread" | "files.get" | "files.read" => Op::read(name, name),
                "calendar.cancel" => Op::write(name, name).facts(move |_| Facts {
                    effect: seen.guests.load(std::sync::atomic::Ordering::SeqCst).then_some(Effect::Delete),
                    ..Default::default()
                }),
                _ => Op::write(name, name),
            };
            s.ops.add(how, move |c: Ctx, i: Any| {
                let o = o.clone();
                async move {
                    o.calls.lock().unwrap().push((name.into(), c.actor.to_string(), i.0.clone()));
                    f(&o, &c, &i.0).map(Out)
                }
            });
        };
        if !self.1 {
            outreach(s, &op);
        }
        let o = self.0.clone();
        s.autonomy(move |_, actor, _| {
            let all = o.levels.lock().unwrap();
            Ok(actor.run_id().and_then(|r| all.get(r).copied()).unwrap_or_default())
        });
        op(s, "providers.list", |o, _, _| {
            let off = o.no_provider.load(std::sync::atomic::Ordering::SeqCst);
            Ok(json!([{"id": "codex", "connected": !off}, {"id": "openai", "connected": false}]))
        });
        op(s, "agents.ask", |o, c, i| {
            assert_eq!(i["tools"], json!([]), "a question about strangers' words comes with no tools");
            assert!(
                !matches!(c.actor, Actor::Agent { .. }),
                "a question asked as an agent gets no answer back"
            );
            match &*o.ask.lock().unwrap() {
                Some(f) => Ok(json!({"run_id": "run_x", "text": "", "data": f(i)?})),
                None => Err(Error::unavailable("No model in this test.")),
            }
        });
        op(s, "documents.text", |o, _, i| {
            match o.files.lock().unwrap().get(i["file_id"].as_str().unwrap_or_default()) {
                Some(Ok(t)) => Ok(json!({"text": t, "kind": "pdf", "untrusted": true})),
                Some(Err(e)) => Err(e.clone()),
                None => Err(Error::not_found("file", "x")),
            }
        });
        op(s, "documents.make", |o, _, i| {
            let body = i["content"].as_str().unwrap_or_default();
            let sha = chausar_careers::text::sha(body);
            use base64::Engine;
            o.bytes.lock().unwrap().insert(
                format!("file_{}", &sha[..8]),
                base64::engine::general_purpose::STANDARD.encode(body),
            );
            o.made.lock().unwrap().insert(format!("file_{}", &sha[..8]), sha);
            Ok(
                json!({"id": format!("file_{}", &chausar_careers::text::sha(body)[..8]), "sha256": chausar_careers::text::sha(body), "path": i["path"]}),
            )
        });
        if let Some(hub) = &self.2 {
            s.provide(hub.clone());
            chausar_connect::calendar::register(s);
        } else {
            op(s, "calendar.book", |_, _, i| {
                assert!(i["key"].is_string(), "the calendar books nothing without a key: {i}");
                Ok(json!({"id": format!("evt_{}", i["start_at"]), "title": i["title"]}))
            });
            op(s, "calendar.cancel", |_, _, _| Ok(json!({})));
        }
        op(s, "files.read", |o, _, i| {
            assert_eq!(i["encoding"], "base64");
            let id = i["id"].as_str().unwrap();
            let bytes = o.bytes.lock().unwrap().get(id).cloned();
            let sha = o.made.lock().unwrap().get(id).cloned();
            Ok(json!({"file":{"id":id,"sha256":sha},"base64":bytes}))
        });
        op(s, "files.near", |_, _, _| Ok(json!({"running": []})));
        op(s, "files.get", |o, _, i| {
            let sha = o.made.lock().unwrap().get(i["id"].as_str().unwrap_or_default()).cloned();
            Ok(json!({"id": i["id"], "path": format!("CVs/{}", i["id"]), "sha256": sha}))
        });
        op(s, "files.remove", |_, _, _| Ok(json!({"trashed": 1})));
        op(s, "files.purge", |_, _, _| Ok(json!({})));
    }
}

pub struct World {
    pub k: Kernel,
    pub c: Ctx,
    pub o: Arc<Others>,
    home: Home,
    site: Option<String>,
}
#[derive(Default)]
pub struct Make {
    pub site: Option<String>,
    pub submitters: Vec<Arc<dyn Submitter>>,
    pub bridge: Option<chausar_careers::applications::Bridge>,
    /// Add the real business module, so copies can be looked at.
    pub business: bool,
    pub home: Option<Home>,
    pub at: Option<i64>,
    pub others: Option<Arc<Others>>,
    /// Use the real outreach module, with this inbox.
    pub post: Option<post::Post>,
    /// A WhatsApp number and search services are connected.
    pub phone: Option<phone::Phone>,
    pub calendar: Option<Arc<chausar_connect::Hub>>,
}
impl Make {
    pub async fn go(self) -> World {
        let o = self.others.unwrap_or_default();
        let bases = self.site.as_deref().map(Bases::all_at).unwrap_or_default();
        let mut m: Vec<Box<dyn Module>> = vec![
            Box::new(Careers { timers: false, bases, submitters: self.submitters, bridge: self.bridge }),
            Box::new(Net),
            Box::new(Stand(o.clone(), self.post.is_some(), self.calendar)),
        ];
        if let Some(p) = &self.post {
            m.push(Box::new(p.clone()));
            m.push(Box::new(chausar_outreach::Outreach));
        }
        if let Some(p) = self.phone {
            m.push(Box::new(p));
        }
        if self.business || self.post.is_some() {
            m.push(Box::new(chausar_business::Business));
        }
        let home = self.home.unwrap_or_else(testkit::temp_home);
        let k = testkit::open(home.clone(), Clock::manual(self.at.unwrap_or(START)), m);
        k.start().await.expect("starts");
        let c = testkit::owner(&k);
        World { k, c, o, home, site: self.site }
    }
}
pub async fn world() -> World {
    Make::default().go().await
}
impl World {
    /// With a careers-site server. Keep the returned server alive.
    pub async fn with_site() -> (World, site::Site) {
        let s = site::Site::open(START).await;
        let w = Make { site: Some(s.base.clone()), ..Default::default() }.go().await;
        (w, s)
    }
    /// Stop and open again on the same home, as after a crash or an update.
    pub async fn restart(self) -> World {
        let at = self.now();
        self.k.shutdown().await;
        Make {
            calendar: self.k.ext::<chausar_connect::Hub>(),
            home: Some(self.home),
            at: Some(at),
            others: Some(self.o),
            site: self.site,
            ..Default::default()
        }
        .go()
        .await
    }
    pub fn now(&self) -> i64 {
        self.k.now()
    }
    pub async fn ok(&self, op: &str, i: Value) -> Value {
        self.as_(&self.c, op, i)
            .await
            .unwrap_or_else(|e| panic!("{op}: {:?} {} {:?}", e.code, e.message, e.detail))
    }
    pub async fn no(&self, op: &str, i: Value) -> Error {
        match self.as_(&self.c, op, i).await {
            Ok(v) => panic!("{op} should have been refused, but answered {v}"),
            Err(e) => e,
        }
    }
    pub async fn as_(&self, c: &Ctx, op: &str, i: Value) -> Result<Value> {
        c.call(op, i).await
    }
    /// Requests waiting for the owner: what for, and the sentence shown.
    pub fn waiting(&self) -> Vec<(String, String, String)> {
        let ws = self.c.workspace().unwrap().to_string();
        self.k
            .db()
            .read(|c| {
                let mut q = c.prepare("SELECT id, tool, summary FROM approvals WHERE workspace_id=? AND state='pending' ORDER BY created_at, id")?;
                let r = q.query_map([&ws], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?.collect::<std::result::Result<_, _>>()?;
                Ok(r)
            })
            .unwrap()
    }
    /// Answer every waiting request for one operation, and let what follows happen.
    pub async fn answer(&self, tool: &str, yes: bool) -> usize {
        let all: Vec<_> = self.waiting().into_iter().filter(|w| w.1 == tool).collect();
        for (id, ..) in &all {
            self.ok(
                "approvals.answer",
                json!({"id": id, "seen": chausar_kernel::testkit::seen(id), "approve": yes}),
            )
            .await;
        }
        self.calm().await;
        all.len()
    }
    /// An agent whose run has this level.
    pub fn at(&self, run: &str, level: Autonomy) -> Ctx {
        self.o.levels.lock().unwrap().insert(run.into(), level);
        self.agent(run)
    }
    /// An agent, as a run would call.
    pub fn agent(&self, run: &str) -> Ctx {
        self.k.ctx(
            Actor::Agent { agent_id: "agt_helper".into(), run_id: run.into() },
            Some(self.c.workspace().unwrap()),
        )
    }
    pub fn one<T: chausar_kernel::rusqlite::types::FromSql>(&self, sql: &str) -> T {
        self.k
            .db()
            .read(|c| Ok(c.query_row(sql, [], |r| r.get(0))?))
            .unwrap_or_else(|e| panic!("{sql}: {} {:?}", e.message, e.detail))
    }
    /// Every table, of any module, that holds a piece of text.
    pub fn holding(&self, what: &str) -> Vec<String> {
        let names: String = self.one("SELECT group_concat(name) FROM sqlite_master WHERE type='table' AND name NOT LIKE 'sqlite_%' AND sql NOT LIKE 'CREATE VIRTUAL%'");
        names
            .split(',')
            .filter(|t| {
                let cols: String = self.one(&format!(
                    "SELECT group_concat('coalesce(CAST(\"'||name||'\" AS TEXT),'''')', '||') FROM pragma_table_info('{t}')"
                ));
                self.one::<i64>(&format!("SELECT count(*) FROM \"{t}\" WHERE ({cols}) GLOB '*{what}*'")) > 0
            })
            .map(Into::into)
            .collect()
    }
    /// Wait until no job is queued or running and every event has been seen.
    pub async fn calm(&self) {
        let quiet = || {
            self.k
                .db()
                .read(|c| Ok(c.query_row("SELECT (SELECT count(*) FROM jobs WHERE state='running' OR (state='queued' AND run_at<=?1) OR (state='waiting' AND run_at BETWEEN 1 AND ?1)) + (SELECT count(*) FROM event_cursors WHERE seq<(SELECT coalesce(max(seq),0) FROM events))", [self.k.now()], |r| r.get::<_, i64>(0))?))
                .unwrap_or(1)
                == 0
        };
        for _ in 0..3 {
            testkit::eventually("everything to settle", quiet).await;
            tokio::time::sleep(std::time::Duration::from_millis(25)).await;
        }
    }
    /// Move the clock and let what is due happen.
    pub async fn later(&self, ms: i64) {
        self.k.clock().advance(ms);
        self.ok("careers.tick", json!({})).await;
        self.calm().await;
    }
    /// Time passing with the clock running, an hour at a time.
    pub async fn hours(&self, n: i64) {
        for _ in 0..n {
            self.later(HOUR).await;
        }
    }
    pub async fn event(&self, topic: &str, kind: &str, id: &str, data: Value) {
        let ws = self.c.workspace().unwrap().to_string();
        self.k
            .db()
            .write_as("system:outreach", |tx| tx.emit(NewEvent::new(&ws, topic, kind, id, data)).map(drop))
            .unwrap();
        self.calm().await;
    }
    /// They write to us, and the inbox says so the way it does. Gives what points at the message.
    pub async fn hears(&self, from: &str, text: &str) -> Value {
        let h = self.o.wrote(from, text, true, self.now());
        let preview: String = text.chars().take(200).collect();
        let mail = from.contains('@');
        self.event("inbox", "received", h["thread_id"].as_str().unwrap(), json!({
            "message_id": h["message_id"], "thread_id": h["thread_id"], "channel": if mail { "gmail" } else { "whatsapp" }, "person_id": "per_1",
            "from": from, "subject": null, "auto_submitted": null, "delivery_failure": false, "group": false, "opted_out": false,
            "untrusted": true, "preview": preview
        })).await;
        h
    }
    /// Say how a sequence ended, the way outreach does.
    pub async fn sequence_ended(&self, id: &str, kind: &str, by: &str) {
        self.o.sequences.lock().unwrap().get_mut(id).expect("sequence")["ended_by"] = json!(by);
        self.event("outreach", kind, id, json!({"sequence_id": id, "reason": by})).await;
    }

    pub async fn person(&self, name: &str, phone: &str) -> String {
        self.ok("careers.candidate_create", json!({"name": name, "phone": phone, "email": format!("{}@mail.example", name.split(' ').next().unwrap().to_lowercase())})).await["id"].as_str().unwrap().into()
    }
    pub async fn opt_in(&self, id: &str) {
        self.ok("careers.candidate_opt_in", json!({"id": id, "words": "Yes, go ahead", "notice": "We will look for jobs for you and message you about them.", "notice_version": "v1", "channel": "whatsapp"})).await;
    }
    pub async fn says(&self, id: &str, text: &str) -> String {
        self.ok("careers.statement_add", json!({"candidate_id": id, "kind": "chat", "text": text})).await["id"].as_str().unwrap().into()
    }
    pub async fn approve_email(&self, id: &Value, step: usize) -> Value {
        let candidate: String = self
            .k
            .db()
            .read(|db| {
                Ok(db.query_row(
                    "SELECT candidate_id FROM careers_outreach WHERE sequence_id=?",
                    [id.as_str().unwrap()],
                    |r| r.get(0),
                )?)
            })
            .unwrap();
        let s = self.ok("outreach.get", json!({"id": id})).await;
        let fingerprint = &s["steps"][step - 1]["fingerprint"];
        let question = self
            .ok(
                "careers.approach_question",
                json!({
                    "sequence_id": id, "step": step, "fingerprint": fingerprint, "direct": true,
                }),
            )
            .await;
        self.k.clock().advance(1);
        let quote = format!("Yes {}", question["code"].as_str().unwrap());
        let yes = self.says(&candidate, &quote).await;
        self.ok(
            "careers.approach_approve",
            json!({
                "sequence_id": id, "step": step, "fingerprint": fingerprint, "question_id": question["id"],
                "statement_id": yes, "quote": quote
            }),
        )
        .await
    }
    pub async fn claim(&self, id: &str, text: &str, quote: &str) -> String {
        let s = self.says(id, quote).await;
        self.ok("careers.evidence_add", json!({"candidate_id": id, "kind": "achievement", "text": text, "statement_id": s, "quote": quote})).await["id"].as_str().unwrap().into()
    }
    pub async fn prefer(&self, id: &str, slot: &str, value: Value, quote: &str) -> Value {
        let s = self.says(id, quote).await;
        self.ok("careers.candidate_prefer", json!({"candidate_id": id, "slot": slot, "value": value, "source": "chat", "explicit": true, "statement_id": s, "quote": quote})).await
    }
    pub async fn confirm_profile(&self, id: &str) {
        let card = self.ok("careers.profile_card", json!({ "id": id })).await;
        let a = self
            .ok(
                "careers.profile_answer",
                json!({"candidate_id": id, "card_id": card["id"], "answer": "looks right"}),
            )
            .await;
        assert_eq!(a["confirmed"], true);
    }
    /// Someone ready for roles: agreed, confirmed two claims, wants product jobs in Bengaluru, and
    /// works at Zenith.
    pub async fn ready(&self, name: &str, phone: &str) -> Ready {
        let id = self.person(name, phone).await;
        self.opt_in(&id).await;
        let led = self
            .claim(
                &id,
                "Managed the billing product at Orbit Labs for 3 years",
                "I managed the billing product at Orbit Labs for 3 years",
            )
            .await;
        let cut =
            self.claim(&id, "Cut refund time by 18% using SQL", "We cut refund time by 18% using SQL").await;
        self.prefer(&id, "roles", json!(["Product Manager"]), "I want product manager jobs").await;
        self.prefer(&id, "cities", json!(["Bengaluru"]), "Bengaluru only").await;
        let s = self.says(&id, "I work at Zenith Corp now").await;
        self.ok("careers.employer_set", json!({"candidate_id": id, "domains": [{"domain": "zenith.example", "name": "Zenith Corp"}], "statement_id": s, "quote": "I work at Zenith Corp now"})).await;
        self.confirm_profile(&id).await;
        self.calm().await;
        Ready { id, led, cut }
    }
    pub async fn role(&self, title: &str, company: &str, city: &str, days_old: i64) -> String {
        let dom = format!("{}.example", company.to_lowercase().replace(' ', ""));
        let slug = title.to_lowercase().replace(' ', "-");
        let v = self
            .ok(
                "careers.role_add",
                json!({"company": company, "company_domain": dom, "title": title, "city": city, "url": format!("https://{dom}/jobs/{slug}"), "posted_on": chausar_careers::time::day(self.now() - days_old * DAY, "Asia/Kolkata"),
                       "text": format!("{title} in {city}. You will own billing and payments and work with SQL every day. We want three years of product experience.")}),
            )
            .await;
        v["role"]["id"].as_str().unwrap().into()
    }
    /// Grade everything the same way, with a reason that stands up.
    pub fn grades(&self, grade: &'static str, evidence: &str) {
        let e = evidence.to_string();
        self.o.answers(move |_| Ok(json!({"grade": grade, "summary": "You have run billing before.", "gaps": [], "reasons": [{"says": "You managed billing for three years.", "posting_quote": "own billing and payments", "evidence_ids": [e]}]})));
    }
    /// A role the candidate has chosen.
    pub async fn chosen(&self, p: &Ready, company: &str) -> String {
        self.role("Product Manager", company, "Bengaluru", 2).await;
        self.grades("strong", &p.led);
        self.ok("careers.match", json!({ "candidate_id": p.id })).await;
        let l = self.ok("careers.shortlist_build", json!({ "candidate_id": p.id })).await;
        let o = l["roles"]
            .as_array()
            .unwrap()
            .iter()
            .find(|r| r["company"] == company)
            .unwrap_or_else(|| panic!("no {company} in {l}"))["id"]
            .as_str()
            .unwrap()
            .to_string();
        self.ok("careers.shortlist_answer", json!({"opportunity_id": o, "answer": "accept"})).await;
        self.calm().await;
        o
    }
    /// The stand-in signs in to a fictional mailbox and the fixture assigns it to the candidate.
    pub fn bind_mailbox(&self, opportunity: &str, id: &str) {
        let ws = self.c.workspace().unwrap();
        self.c.write(|tx| {
            let record: String = tx.query_row(
                "SELECT r.id FROM objects r JOIN careers_opportunities o ON r.project_key=o.candidate_id AND r.workspace_id=o.workspace_id
                 WHERE o.id=? AND r.type='candidate'",
                [opportunity], |r| r.get(0),
            )?;
            let email = match id {
                "con_one" => "one@mail.example".to_owned(),
                "con_two" => "two@mail.example".to_owned(),
                _ => format!("{id}@mail.example"),
            };
            let account = json!({"id":id,"email":email,"name":email}).to_string();
            tx.execute(
                "INSERT INTO connections(id,workspace_id,connector,label,method,state,account,scopes,config,created_at,updated_at,belongs_type,belongs_id)
                 VALUES (?1,?2,'gmail',?3,'oauth','ready',?4,'[]','{}',?5,?5,'candidate',?6)
                 ON CONFLICT(id) DO UPDATE SET belongs_id=excluded.belongs_id",
                chausar_kernel::rusqlite::params![id, ws, email, account, tx.now, record],
            )?;
            Ok(())
        }).unwrap();
    }
    pub async fn cv(&self, p: &Ready, opportunity: &str) -> Value {
        self.ok(
            "careers.document_draft",
            json!({"candidate_id": p.id, "opportunity_id": opportunity, "kind": "cv", "lines": [
                {"kind": "heading", "text": "Experience"},
                {"kind": "claim", "text": "Managed the billing product at Orbit Labs for 3 years", "evidence_ids": [p.led]},
                {"kind": "claim", "text": "Cut refund time by 18% using SQL", "evidence_ids": [p.cut]}
            ]}),
        )
        .await
    }
    pub async fn stage(&self, id: &str) -> String {
        self.ok("careers.candidate", json!({ "id": id })).await["candidate"]["stage"].as_str().unwrap().into()
    }
    pub async fn todos(&self, kind: &str) -> Vec<Value> {
        self.ok("careers.todos", json!({}))
            .await
            .as_array()
            .unwrap()
            .iter()
            .filter(|t| t["kind"] == kind)
            .cloned()
            .collect()
    }
    pub async fn flags(&self, kind: &str) -> Vec<Value> {
        self.ok("careers.flags", json!({}))
            .await
            .as_array()
            .unwrap()
            .iter()
            .filter(|t| t["kind"] == kind && t["state"] == "open")
            .cloned()
            .collect()
    }
}
pub struct Ready {
    pub id: String,
    /// "Managed the billing product at Orbit Labs for 3 years"
    pub led: String,
    /// "Cut refund time by 18% using SQL"
    pub cut: String,
}
