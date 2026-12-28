//! The owner takes a Claude account out of use while an agent works on it in the background. Two
//! small scripts speak Claude Code's protocol from throwaway folders. Nothing here has a sign-in,
//! and nothing leaves this computer.
#![cfg(unix)]
mod common;

use chausar_agents::Agents;
use chausar_kernel::testkit::{self, START, eventually};
use chausar_kernel::{Clock, Ctx, Home, Kernel};
use chausar_providers::backend::{Backend, Found, Health};
use chausar_providers::claude::Claude;
use chausar_providers::manage::{ProviderKind, Providers};
use chausar_providers::process::Launch;
use chausar_providers::testkit::{Account, Scripted, Step, answer, call};
use common::{Fixture, World};
use serde_json::{Value, json};
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

/// What the pretend program does with real work. A connection test is always answered.
enum Plays {
    /// Starts, and then thinks until it is stopped.
    Thinks,
    /// Runs a command of its own, and is stopped before it says how that went.
    Acts,
    Answers,
}
struct Program {
    dir: PathBuf,
    claude: Arc<Claude>,
}
impl Program {
    fn new(home: &Home, name: &str, plays: Plays) -> Self {
        let dir = home.dir("tmp").unwrap().join(name);
        std::fs::create_dir_all(&dir).unwrap();
        let act = json!({ "type": "assistant", "parent_tool_use_id": null, "message": { "id": "m1",
            "content": [{ "type": "tool_use", "id": "t1", "name": "Bash", "input": { "command": "make report" } }] } });
        let work = match plays {
            Plays::Thinks => "exec sleep 600".to_string(),
            Plays::Acts => format!("echo '{act}'; exec sleep 600"),
            Plays::Answers => format!("finish 'Finished by {name}'"),
        };
        let init = json!({ "type": "system", "subtype": "init", "session_id": uuid::Uuid::new_v4().to_string(),
            "model": "claude-opus-5-5", "apiKeySource": "none",
            "mcp_servers": [{ "name": "chausar", "status": "connected" }] });
        let text = format!(
            r#"#!/bin/sh
case "$1" in
--version) echo '2.1.340 (Claude Code)'; exit 0;;
auth) echo '{{"loggedIn":true,"authMethod":"claude.ai","email":"{name}@example.test"}}'; exit 0;;
esac
finish() {{
  echo '{{"type":"result","subtype":"success","is_error":false,"result":"'"$1"'"}}'
  exit 0
}}
IFS= read -r asked
echo '{init}'
case "$asked" in *'This is a connection test.'*) finish ready;; esac
printf '%s\n' "$asked" >> '{dir}/asked'
{work}
"#,
            dir = dir.display()
        );
        let script = dir.join("program");
        std::fs::write(&script, text).unwrap();
        std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
        let claude = Arc::new(Claude::at(Some(Launch::new(script, &[])), dir.join("home")));
        Self { dir, claude }
    }
    /// The work it was given, one line for each time.
    fn asked(&self) -> Vec<String> {
        let all = std::fs::read_to_string(self.dir.join("asked")).unwrap_or_default();
        all.lines().map(str::to_string).collect()
    }
}

/// Two accounts, both connected, the first the usual one. No backup unless a test lists it.
async fn start(home: Home, first: Arc<dyn Backend>, second: Arc<dyn Backend>, world: &Arc<World>) -> Kernel {
    let all = vec![
        ("first", "Claude one", ProviderKind::Program, first),
        ("second", "Claude two", ProviderKind::Program, second),
    ];
    let k = testkit::open(
        home,
        Clock::manual(START),
        vec![Box::new(Providers::only(all)), Box::new(Fixture(world.clone())), Box::new(Agents)],
    );
    k.start().await.unwrap();
    let c = testkit::owner(&k);
    for id in ["first", "second"] {
        assert_eq!(ok(&c, "providers.connect", json!({ "id": id })).await["state"], "ready");
    }
    ok(&c, "providers.set_default", json!({ "id": "first" })).await;
    k
}
async fn two(first: Plays) -> (Kernel, Ctx, Program, Program) {
    let home = testkit::temp_home();
    let (a, b) = (Program::new(&home, "one", first), Program::new(&home, "two", Plays::Answers));
    let k = start(home, a.claude.clone(), b.claude.clone(), &Arc::default()).await;
    let c = testkit::owner(&k);
    (k, c, a, b)
}
async fn ok(c: &Ctx, op: &str, input: Value) -> Value {
    c.call(op, input).await.unwrap_or_else(|e| panic!("{op}: {e:?}"))
}
async fn list_backup(c: &Ctx) {
    ok(c, "providers.set_fallback", json!({ "providers": [{ "id": "second" }] })).await;
}
async fn ask(c: &Ctx, tools: &[&str]) -> String {
    let asked = json!({ "background": true, "prompt": "Write the weekly report.", "tools": tools });
    ok(c, "agents.ask", asked).await["run_id"].as_str().unwrap().to_string()
}
async fn until(c: &Ctx, id: &str, state: &str) -> Value {
    let began = Instant::now();
    loop {
        let r = ok(c, "runs.get", json!({ "id": id })).await;
        if r["state"] == state {
            return r;
        }
        assert!(began.elapsed() < Duration::from_secs(40), "wanted {state}, got {r:#}");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}
/// The one record of what stopped.
fn record(k: &Kernel) -> Value {
    let all = k.db().events_after(0, 10_000).unwrap();
    let found: Vec<_> = all.iter().filter(|e| e.kind == "account_removed").collect();
    assert_eq!(found.len(), 1, "{found:?}");
    found[0].data.clone()
}
async fn said(c: &Ctx, run: &Value) -> String {
    ok(c, "messages.list", json!({ "conversation_id": run["conversation_id"] })).await.to_string()
}

#[tokio::test(flavor = "multi_thread")]
async fn work_that_had_done_nothing_yet_goes_on_with_the_listed_backup() {
    let (k, c, one, two) = two(Plays::Thinks).await;
    list_backup(&c).await;
    let id = ask(&c, &[]).await;
    eventually("the first account to be at work", || one.asked().len() == 1).await;
    ok(&c, "providers.disconnect", json!({ "id": "first" })).await;

    let run = until(&c, &id, "done").await;
    assert_eq!(run["result"], "Finished by two");
    assert_eq!(run["choice"]["provider_id"], "second");
    assert_eq!(run["tried"], json!(["first"]));
    assert_eq!((one.asked().len(), two.asked().len()), (1, 1));
    assert!(two.asked()[0].contains("Write the weekly report."));
    let stopped = record(&k);
    assert_eq!(stopped, json!({ "turn": 1, "provider_id": "first", "calls": 0, "acted": false }));
    let note = "Claude one was taken out of use while it was working on this. Continuing with Claude two.";
    assert!(said(&c, &run).await.contains(note));
    k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_writable_prompt_without_tool_events_requires_review_when_cancelled() {
    let (k, c, one, two) = two(Plays::Thinks).await;
    list_backup(&c).await;
    let id = ask(&c, &["*"]).await;
    eventually("the first account received the writable prompt", || one.asked().len() == 1).await;
    ok(&c, "providers.disconnect", json!({ "id": "first" })).await;

    let run = until(&c, &id, "failed").await;
    assert_eq!(run["error"]["code"], "uncertain");
    assert_eq!(ok(&c, "runs.calls", json!({ "id": id })).await, json!([]));
    assert_eq!(record(&k), json!({ "turn": 1, "provider_id": "first", "calls": 0, "acted": true }));
    assert!(two.asked().is_empty());
    k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn after_a_command_of_its_own_nothing_goes_on_until_the_owner_says_so() {
    let (k, c, one, two) = two(Plays::Acts).await;
    list_backup(&c).await;
    let id = ask(&c, &["*"]).await;
    let sql = "SELECT EXISTS(SELECT 1 FROM message_parts WHERE body LIKE '%make report%')";
    let shown = || k.db().read(|db| Ok(db.query_row(sql, [], |r| r.get::<_, bool>(0))?)).unwrap();
    eventually("the command to be seen", shown).await;
    ok(&c, "providers.disconnect", json!({ "id": "first" })).await;

    let run = until(&c, &id, "failed").await;
    assert_eq!(run["error"]["code"], "uncertain");
    assert_eq!(record(&k)["acted"], true);
    assert_eq!((one.asked().len(), two.asked().len()), (1, 0));

    assert_eq!(
        c.call("runs.resume", json!({ "id": id })).await.unwrap_err().code,
        chausar_kernel::Code::Uncertain
    );
    ok(&c, "providers.set_default", json!({ "id": "second" })).await;
    ok(&c, "runs.resume", json!({ "id": id, "note": "I checked the report. Summarize what remains." })).await;
    assert_eq!(until(&c, &id, "done").await["result"], "Finished by two");
    k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn the_only_account_left_is_not_a_choice_for_work_begun_on_another() {
    let (k, c, one, two) = two(Plays::Thinks).await;
    let id = ask(&c, &[]).await;
    eventually("the first account to be at work", || one.asked().len() == 1).await;
    ok(&c, "providers.disconnect", json!({ "id": "first" })).await;

    let run = until(&c, &id, "waiting").await;
    assert_eq!(run["waiting"][0]["key"], "provider:default");
    // The other one is now the usual AI for new work, and still not for this.
    let all = ok(&c, "providers.list", json!({})).await;
    assert!(all.as_array().unwrap().iter().any(|p| p["id"] == "second" && p["default"] == true));
    for _ in 0..3 {
        k.clock().advance(5 * 60 * 1000);
        tokio::time::sleep(Duration::from_millis(300)).await;
        assert_eq!(ok(&c, "runs.get", json!({ "id": id })).await["state"], "waiting");
    }
    assert!(two.asked().is_empty());

    ok(&c, "providers.set_default", json!({ "id": "second" })).await;
    assert_eq!(until(&c, &id, "done").await["result"], "Finished by two");
    assert_eq!(one.asked().len(), 1);
    k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn an_agent_told_to_wait_does_not_use_the_shared_backup() {
    let (k, c, one, two) = two(Plays::Thinks).await;
    list_backup(&c).await;
    let lead = ok(&c, "agents.lead", json!({})).await["id"].clone();
    ok(&c, "agents.update", json!({ "id": lead, "provider_id": "first", "wait_for_ai": true })).await;
    let id = ask(&c, &[]).await;
    eventually("the first account to be at work", || one.asked().len() == 1).await;
    ok(&c, "providers.disconnect", json!({ "id": "first" })).await;
    let run = until(&c, &id, "waiting").await;
    assert_eq!(run["waiting"][0]["key"], "provider:first");
    assert_eq!(record(&k)["provider_id"], "first");
    assert!(two.asked().is_empty());
    k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_tool_that_ran_is_kept_on_record_and_never_run_again() {
    let first = Scripted::new([answer("ready")]);
    first.then([call("fixture.note", json!({ "text": "one order" })), Step::Hang]);
    let second = Scripted::new([answer("ready")]);
    let account = |s: &Arc<Scripted>| Account::new(s.clone(), Health::new(Found::Proven));
    let world = Arc::new(World::default());
    let k = start(testkit::temp_home(), account(&first), account(&second), &world).await;
    let c = testkit::owner(&k);
    list_backup(&c).await;
    let id = ask(&c, &["*"]).await;
    eventually("the note to be written", || first.last().is_some_and(|s| s.results.len() == 1)).await;
    ok(&c, "providers.disconnect", json!({ "id": "first" })).await;

    until(&c, &id, "failed").await;
    let stopped = record(&k);
    assert_eq!((&stopped["calls"], &stopped["acted"]), (&json!(1), &json!(true)));
    let calls = ok(&c, "runs.calls", json!({ "id": id })).await;
    assert_eq!((&calls[0]["name"], &calls[0]["state"]), (&json!("fixture.note"), &json!("done")));
    assert_eq!(world.noted.load(Ordering::SeqCst), 1);
    assert_eq!(second.seen().len(), 1, "only its connection test");
    k.shutdown().await;
}
