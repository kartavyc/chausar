//! What the checking engine is allowed to run, and the stand-ins it runs instead of the world.
//!
//! Checking is what people do before they trust a playbook, so it never runs what it checks
//! against anything real. The checking engine has its own empty home and no keys. It has no
//! terminals, browser, computer, web, content, provider or connector modules: sending goes to
//! stand-in mailboxes ([`super::senders`]), and AI answers come from the scenario's own
//! scripted replies ([`Model`]). On top of that, every operation a test step, a workflow step or
//! a routine would run must be on the list below, so a module added to the assembly later is not
//! reachable by a playbook's tests by mistake.

pub use super::careers::{CAREERS_OUT, Careers};
use crate::format::ScriptedReply;
use chausar_kernel::{Code, Effect, Kernel, Module, Setup};
use chausar_providers::testkit::{self, Scripted, Step};
use std::sync::{Arc, Mutex};

/// The modules the checking engine keeps from the assembly. Everything else is left out.
/// Websites are built, checked and handed over in the engine's own store and home: nothing is
/// published, and the content library (pictures) stays out, so a site with photos is blocked here.
pub const MODULES: &[&str] =
    &["business", "workflows", "outreach", "dashboards", "agents", "market", "sites", "careers"];

/// The file operations the checking engine keeps, all inside its own throwaway home. Nothing
/// that links, brings in, exports or shares a folder of this computer, and no terminals or git.
pub const FILE_OPS: &[&str] = &[
    "files.get",
    "files.read",
    "files.write",
    "files.list",
    "files.mkdir",
    "files.versions",
    "files.preview",
    // Asked by Money (an issued invoice's file put back) and by Outreach (no command is running
    // beside a file about to be sent), always inside this home.
    "files.restore",
    "files.near",
    // Money marks a draft's file as not to be sent. Only by money: no step or test can call it.
    "files.mark",
    "documents.make",
    "documents.table",
    "documents.text",
];

/// The assembly's files module, cut down to [`FILE_OPS`]. Its folders are the checking engine's
/// own home, which is removed after the check, and no folder of this computer can be linked to it.
pub struct Files(pub Box<dyn Module>);

#[async_trait::async_trait]
impl Module for Files {
    fn waking(
        &self,
        c: &chausar_kernel::rusqlite::Connection,
        ws: &str,
    ) -> chausar_kernel::Result<Option<Vec<chausar_kernel::hold::Waking>>> {
        self.0.waking(c, ws)
    }
    fn name(&self) -> &'static str {
        self.0.name()
    }
    fn migrations(&self) -> Vec<chausar_kernel::Migration> {
        self.0.migrations()
    }
    fn forget(
        &self,
        tx: &chausar_kernel::Tx,
        f: &chausar_kernel::Forget,
    ) -> chausar_kernel::Result<Option<Vec<chausar_kernel::Kept>>> {
        self.0.forget(tx, f)
    }
    fn register(&self, s: &mut Setup) {
        self.0.register(s);
        s.ops.retain(|n| {
            !(n.starts_with("files.") || n.starts_with("terminals.") || n.starts_with("documents."))
                || FILE_OPS.contains(&n)
        });
    }
    async fn start(&self, k: &Kernel) -> chausar_kernel::Result<()> {
        self.0.start(k).await
    }
}

/// The content module with its library alone, so a site's photos can be checked by its build.
pub struct Library(pub Box<dyn Module>);

#[async_trait::async_trait]
impl Module for Library {
    fn waking(
        &self,
        c: &chausar_kernel::rusqlite::Connection,
        ws: &str,
    ) -> chausar_kernel::Result<Option<Vec<chausar_kernel::hold::Waking>>> {
        self.0.waking(c, ws)
    }
    fn name(&self) -> &'static str {
        self.0.name()
    }
    fn migrations(&self) -> Vec<chausar_kernel::Migration> {
        self.0.migrations()
    }
    fn forget(
        &self,
        tx: &chausar_kernel::Tx,
        f: &chausar_kernel::Forget,
    ) -> chausar_kernel::Result<Option<Vec<chausar_kernel::Kept>>> {
        self.0.forget(tx, f)
    }
    fn register(&self, s: &mut Setup) {
        self.0.register(s);
        s.ops.retain(|n| !n.starts_with("content.") || CONTENT_OPS.contains(&n));
    }
    // Nothing of the module starts: no links offered, nothing made.
    async fn start(&self, _: &Kernel) -> chausar_kernel::Result<()> {
        Ok(())
    }
}

/// Areas of operations a playbook's tests may run.
const AREAS: &[&str] = &[
    "objects",
    "money",
    "insights",
    "outreach",
    "suppression",
    "consent",
    "conversations",
    "messages",
    "inbox",
    "sandbox",
    "workflows",
    "routines",
    "runs",
    "agents",
    "skills",
    "tasks",
    "notes",
    "dashboards",
    "playbooks",
    "files",
    "documents",
    "sites",
    "careers",
    "content",
];

/// The content library's own records: a client's photo taken into it from the checking engine's own
/// files and looked at. Nothing that asks a model, renders, fetches or publishes.
pub const CONTENT_OPS: &[&str] =
    &["content.asset_import", "content.assets", "content.asset_get", "content.rights_check"];

/// Whether a playbook's test may run `op` in the checking engine, and if not, why.
/// `input` is the call as written, when there is one: its real effect is asked of the engine
/// (`Ctx::facts`), since what a call does can be more than its operation's least effect.
/// Deletions that only touch records in the engine's own store.
const STORE_DELETES: &[&str] = &[
    "objects.erase_fields",
    "outreach.forget_about",
    "inbox.forget_threads",
    "careers.candidate_erase",
    "playbooks.erase_departing_client",
];

/// What a scenario's `owner:` step may do: what only a person does on the screen, after reading
/// what it shows. Nothing else, and only in a scenario of the check.
pub const OWNER_STEPS: &[&str] = &[
    "objects.layout_confirm",
    "objects.import_accept",
    "objects.import_decline",
    "sites.texts_decide",
    "sites.restore",
    "sites.form",
    "sites.form_address",
    "careers.lead_pick",
    "careers.terms_set",
    "careers.flag_decide",
];

/// The input for an owner step: the one the owner would be looking at (the newest waiting, or the
/// `id` given) and the digest of what the screen shows for it, read now by the check. The scenario
/// may not give the digest itself, or it could accept something other than what was shown.
pub async fn as_owner(k: &Kernel, op: &str, input: &serde_json::Value) -> Result<serde_json::Value, String> {
    use serde_json::json;
    if !OWNER_STEPS.contains(&op) {
        return Err(format!("An owner step may do only {}, not {op}.", OWNER_STEPS.join(", ")));
    }
    if input.get("seen").is_some() || input.get("hash").is_some() {
        return Err(format!(
            "Leave out what was shown: the check reads it from what {op} shows the owner, so what is accepted is what was seen."
        ));
    }
    let c = chausar_kernel::testkit::owner(k);
    let given = input.get("id").and_then(|v| v.as_str()).map(str::to_string);
    let failed = |e: chausar_kernel::Error| format!("{op}: {}", e.message);
    if op.starts_with("sites.") {
        return as_site_owner(&c, op, input).await;
    }
    if op.starts_with("careers.") {
        return super::careers::as_owner(&c, op, input).await;
    }
    match op {
        "objects.layout_confirm" => {
            let all = c.call("objects.layouts", json!({})).await.map_err(failed)?;
            let l = all["layouts"]
                .as_array()
                .into_iter()
                .flatten()
                .find(|l| match &given {
                    Some(id) => l["id"] == json!(id),
                    None => l["state"] == "proposed",
                })
                .ok_or_else(|| "No layout is waiting for the owner to confirm.".to_string())?;
            Ok(json!({"id": l["id"], "hash": l["hash"]}))
        }
        _ => {
            let id = match given {
                Some(id) => id,
                None => {
                    let w = c.call("objects.imports", json!({"state": "proposed"})).await.map_err(failed)?;
                    w["imports"][0]["id"]
                        .as_str()
                        .map(str::to_string)
                        .ok_or_else(|| "No client file is waiting for the owner.".to_string())?
                }
            };
            if op == "objects.import_decline" {
                return Ok(json!({"id": id}));
            }
            // What the owner's screen shows of it, and the digest of exactly that.
            let shown = c.call("objects.import_lines", json!({"id": id})).await.map_err(failed)?;
            let digest = shown["import"]["digest"]
                .as_str()
                .ok_or_else(|| format!("{op}: the file shows no digest to accept."))?;
            Ok(json!({"id": id, "seen": digest}))
        }
    }
}

/// A website owner step. The site is the one named (`site_id`, or `$site:<title>`), else the only
/// one. Approving words takes what the site shows waiting now, by key if keys are given; the
/// scenario may not name text ids, so what is approved is what the screen shows. A form address is
/// never a real one in a check.
async fn as_site_owner(
    c: &chausar_kernel::Ctx,
    op: &str,
    input: &serde_json::Value,
) -> Result<serde_json::Value, String> {
    use serde_json::{Value, json};
    let failed = |e: chausar_kernel::Error| format!("{op}: {}", e.message);
    let o = input.as_object().cloned().unwrap_or_default();
    let allowed: &[&str] = match op {
        "sites.texts_decide" => &["site_id", "approve", "keys"],
        "sites.restore" => &["site_id", "n"],
        "sites.form" => &["site_id", "on", "new_address"],
        _ => &["address"],
    };
    if let Some(k) = o.keys().find(|k| !allowed.contains(&k.as_str())) {
        return Err(format!("{op} as the owner takes only {}, not {k}.", allowed.join(", ")));
    }
    if op == "sites.form_address" {
        let a = o.get("address").and_then(Value::as_str).unwrap_or_default().trim().to_string();
        let host = a.trim_start_matches("https://").split(['/', ':']).next().unwrap_or_default().to_string();
        let made_up = [".test", ".example", ".invalid", ".localhost"].iter().any(|t| host.ends_with(t));
        if !a.is_empty() && !made_up {
            return Err(format!(
                "A check never names a real address: give one ending in .test or .example, not {a}."
            ));
        }
        return Ok(json!({"address": a}));
    }
    let site_id = match o.get("site_id").and_then(Value::as_str) {
        Some(id) => id.to_string(),
        None => {
            let all = c.call("sites.list", json!({})).await.map_err(failed)?;
            let all = all.as_array().cloned().unwrap_or_default();
            match all.as_slice() {
                [one] => one["id"].as_str().unwrap_or_default().to_string(),
                [] => return Err("There is no website for the owner to look at.".into()),
                _ => {
                    return Err(format!(
                        "There are {} websites: name one with site_id: $site:<its title>.",
                        all.len()
                    ));
                }
            }
        }
    };
    match op {
        "sites.texts_decide" => {
            let shown = c.call("sites.get", json!({"site_id": site_id})).await.map_err(failed)?;
            let keys: Option<Vec<String>> = o
                .get("keys")
                .and_then(Value::as_array)
                .map(|a| a.iter().filter_map(|k| k.as_str().map(str::to_string)).collect());
            let ids: Vec<Value> = shown["texts"]
                .as_array()
                .into_iter()
                .flatten()
                .filter(|t| t["state"] == "proposed")
                .filter(|t| {
                    keys.as_ref().is_none_or(|ks| {
                        let (k, l) =
                            (t["key"].as_str().unwrap_or_default(), t["lang"].as_str().unwrap_or_default());
                        ks.iter().any(|x| x == k || *x == format!("{k}/{l}"))
                    })
                })
                .map(|t| t["id"].clone())
                .collect();
            if ids.is_empty() {
                return Err("No words of that site wait for the owner.".into());
            }
            Ok(
                json!({"site_id": site_id, "ids": ids, "approve": o.get("approve").cloned().unwrap_or(json!(true))}),
            )
        }
        _ => {
            let mut out = o;
            out.insert("site_id".into(), json!(site_id));
            Ok(Value::Object(out))
        }
    }
}

pub async fn allowed(k: &Kernel, op: &str, input: Option<&serde_json::Value>) -> Result<(), String> {
    let area = op.split('.').next().unwrap_or_default();
    if !AREAS.contains(&area)
        || (matches!(area, "files" | "documents") && !FILE_OPS.contains(&op))
        || (area == "content" && !CONTENT_OPS.contains(&op))
    {
        return Err(format!(
            "{op} is not something a playbook's test may run. Tests run only Chausar's own records, money, workflows, the playbook's own steps and messages to stand-in mailboxes."
        ));
    }
    // A photo comes from the checking engine's own files, never from a folder of this computer.
    if op == "content.asset_import" && input.is_some_and(|v| v.get("local_path").is_some()) {
        return Err("content.asset_import may take a photo only from Files in a test, not from a folder of this computer.".into());
    }
    if matches!(
        op,
        "playbooks.check"
            | "playbooks.install"
            | "playbooks.update"
            | "playbooks.rollback"
            | "playbooks.resume"
            | "playbooks.activate"
            | "playbooks.pause"
            | "playbooks.remove"
    ) {
        return Err(format!("{op} is not something a playbook's test may run."));
    }
    let Some(spec) = k.ops().get(op) else { return Ok(()) };
    // What only a person does on the screen. A scenario's `owner:` step does it, in the check only.
    if !spec.spec.agent && spec.spec.effect > Effect::Fetch && !op.starts_with("sandbox.") {
        return Err(format!(
            "{op} is done only by a person on the screen, so no workflow, routine or test call may run it. In a scenario, an owner step does it as the owner, in the check only."
        ));
    }
    let effect = match input {
        Some(v) => real_effect(k, op, v).await.unwrap_or(spec.spec.effect),
        None => spec.spec.effect,
    };
    match effect {
        Effect::Read | Effect::Write | Effect::Send => Ok(()),
        // Deleting from the throwaway engine's own store reaches nothing outside it, and a
        // playbook that promises a removal has to be seen doing it.
        Effect::Delete if STORE_DELETES.contains(&op) => Ok(()),
        // Issuing gives a throwaway invoice its number in the throwaway store; nothing is published.
        Effect::Publish if op == "money.invoice_issue" => Ok(()),
        e => Err(format!(
            "{op} {}, which a playbook's test may never do, even against stand-ins.",
            crate::install::grants::effect_words(e)
        )),
    }
}

/// The AI answers a scenario scripts. A question none of them matches fails loudly: the check
/// asks no real model.
#[derive(Default)]
pub struct Model(Mutex<State>);

#[derive(Default)]
struct State {
    replies: Vec<ScriptedReply>,
    /// Where the scenario is: its file, the step counted from 1, and what that step does.
    at: Option<(String, usize, String)>,
    /// Questions no reply answered, for the report.
    missed: Vec<String>,
}

impl Model {
    pub fn set(&self, replies: Vec<ScriptedReply>) {
        let mut s = self.0.lock().unwrap_or_else(|e| e.into_inner());
        s.replies = replies;
        s.missed.clear();
    }
    /// The scenario step now running, so a reply can be limited to it and a missing one named.
    pub fn at(&self, file: &str, step: usize, what: &str) {
        self.0.lock().unwrap_or_else(|e| e.into_inner()).at =
            Some((file.to_string(), step, what.to_string()));
    }
    /// Questions that had no scripted reply since the last call, and forget them.
    pub fn missed(&self) -> Vec<String> {
        std::mem::take(&mut self.0.lock().unwrap_or_else(|e| e.into_inner()).missed)
    }
    fn reply(&self, text: &str) -> Vec<Step> {
        let mut s = self.0.lock().unwrap_or_else(|e| e.into_inner());
        let step = s.at.as_ref().map(|a| a.1);
        let found = s
            .replies
            .iter()
            .find(|r| r.step.is_none_or(|n| Some(n) == step) && text.contains(&r.when))
            .cloned();
        match found {
            Some(ScriptedReply { data: Some(d), .. }) => vec![testkit::data(named(d, text))],
            Some(r) => {
                vec![testkit::answer(r.text.as_deref().unwrap_or("Scripted answer for the playbook check."))]
            }
            None => {
                // A scripted answer that did not fit its format comes back as a new question
                // asking again; say why the first one was refused, which is what needs fixing.
                if let Some(why) = text
                    .lines()
                    .find_map(|l| l.trim().strip_prefix("[From Chausar] That answer cannot be used: "))
                {
                    let why = why.split(". Answer again").next().unwrap_or(why);
                    let place = match &s.at {
                        Some((file, n, what)) => format!("{file}, step {n} ({what})"),
                        None => "the scenario".into(),
                    };
                    let msg = format!(
                        "A scripted reply in {place} does not fit the answer asked for: {why}. Check its `data` against the fields the question asks for (in a flow mapping, quote text that holds commas)."
                    );
                    s.missed.push(msg.clone());
                    return vec![testkit::fail(Code::InvalidInput, &msg)];
                }
                // Fails at once, as an answer the run cannot retry: the check asks no real model.
                // The question itself: the last thing said, without the marker Chausar puts before it.
                let last = text
                    .lines()
                    .map(str::trim)
                    // Not the tags around words that are not the owner's.
                    .rfind(|l| !l.is_empty() && !(l.starts_with('<') && l.ends_with('>')))
                    .unwrap_or("");
                let last = match last.strip_prefix('[').and_then(|r| r.split_once("] ")) {
                    Some((_, rest)) => rest,
                    None => last,
                };
                let asked: String = last.chars().take(160).collect();
                let place = match &s.at {
                    Some((file, n, what)) => format!("{file}, step {n} ({what})"),
                    None => "the scenario".into(),
                };
                let msg = format!(
                    "No scripted reply in {place} answers the question that begins \"{asked}\". The check asks no real model. Add one to the scenario's model, with `when` set to words from that question and `step: {}`.",
                    step.unwrap_or(1)
                );
                s.missed.push(msg.clone());
                vec![testkit::fail(Code::InvalidInput, &msg)]
            }
        }
    }
}

/// A scripted answer that has to name something by an id Chausar made, such as the confirmed fact a
/// line of a CV rests on, says `$named:<words>`: the id that stands in square brackets before those
/// words in the question. A real model reads it there too. Words the question does not hold are left
/// as they are, so the answer fails and says which id was not known.
fn named(d: serde_json::Value, question: &str) -> serde_json::Value {
    use serde_json::Value;
    match d {
        Value::String(s) => {
            let id = s.strip_prefix("$named:").and_then(|words| {
                question.match_indices(words).find_map(|(at, _)| {
                    let line = question[..at].rsplit('\n').next().unwrap_or_default();
                    let (id, _) = line[line.rfind('[')? + 1..].split_once(']')?;
                    (!id.is_empty() && !id.contains(char::is_whitespace)).then(|| id.to_string())
                })
            });
            Value::String(id.unwrap_or(s))
        }
        Value::Array(a) => Value::Array(a.into_iter().map(|v| named(v, question)).collect()),
        Value::Object(o) => Value::Object(o.into_iter().map(|(k, v)| (k, named(v, question))).collect()),
        v => v,
    }
}

struct Holder(Arc<Model>);
#[async_trait::async_trait]
impl Module for Holder {
    fn name(&self) -> &'static str {
        "check_model"
    }
    fn register(&self, s: &mut Setup) {
        s.provide(self.0.clone());
    }
}

/// A stand-in printer. Money makes an issued invoice's PDF by asking the browser to print it, and
/// the checking engine has no browser, so this prints a small placeholder PDF made from the page
/// instead: a scenario can then attach an invoice as it would in use. It writes only inside the
/// checking engine's own home, and neither a test nor a workflow may call it ([`AREAS`]).
pub struct Printer;

#[derive(serde::Deserialize, schemars::JsonSchema)]
struct PrintIn {
    html: String,
    out: String,
    #[serde(default)]
    #[allow(dead_code)]
    page_numbers: bool,
}

impl Module for Printer {
    fn name(&self) -> &'static str {
        "check_printer"
    }
    fn register(&self, s: &mut Setup) {
        s.ops.add(
            chausar_kernel::Op::write("browser.pdf", "Print a page (stand-in)")
                .describe("The playbook check's stand-in: a placeholder PDF made from the page, written inside the check's own home."),
            |c: chausar_kernel::Ctx, i: PrintIn| async move {
                let home = c.k.home().root().to_path_buf();
                let out = std::path::PathBuf::from(&i.out);
                let inside = out
                    .parent()
                    .and_then(|d| d.canonicalize().ok())
                    .zip(home.canonicalize().ok())
                    .is_some_and(|(d, h)| d.starts_with(h));
                if !inside {
                    return Err(chausar_kernel::Error::invalid("The check prints only inside its own home."));
                }
                use sha2::Digest;
                let digest = hex::encode(sha2::Sha256::digest(i.html.as_bytes()));
                let pdf = format!("%PDF-1.4\n% A stand-in print made by the playbook check of a page {digest}\n%%EOF\n");
                std::fs::write(&out, pdf)?;
                Ok(serde_json::json!({"out": i.out}))
            },
        );
    }
}

/// The stand-in AI: a providers module holding only a scripted runtime, and the scenario's
/// replies it answers from.
pub fn model() -> Vec<Box<dyn Module>> {
    let m = Arc::new(Model::default());
    let m2 = m.clone();
    let scripted: Arc<Scripted> = Scripted::replying(move |seen| m2.reply(&seen.text()));
    vec![Box::new(testkit::module(scripted)), Box::new(Holder(m))]
}

/// What this call would really do, asked of the engine: the operation's least effect, raised by
/// what the call reaches (guests, a price, addresses). `None` when the input does not fit the
/// operation yet, as with values a workflow fills in later.
pub async fn real_effect(k: &Kernel, op: &str, input: &serde_json::Value) -> Option<Effect> {
    let c = chausar_kernel::testkit::owner(k);
    // Workflows give each call its own key when it runs; one stands in for it here.
    let mut input = input.clone();
    if let Some(o) = input.as_object_mut() {
        o.entry("key").or_insert_with(|| serde_json::json!("playbook-check"));
    }
    c.facts(op, &input).await.ok().and_then(|(_, f)| f.effect)
}
