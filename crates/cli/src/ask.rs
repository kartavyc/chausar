//! Trusted local owner scripts. A timed-out wait ends this client only.
//! The engine has the original question and the only retry record.
use crate::{admin, logging};
use anyhow::{Context, Result, bail, ensure};
use clap::{Args, Subcommand};
use serde_json::{Value, json};
use std::{io::Read, net::SocketAddr, path::Path, time::Duration};
use tokio::time::{sleep, timeout};

#[derive(Subcommand)]
pub enum Command {
    /// Ask one agent. Pipe the question into stdin. Prints JSON. Trusted local owner scripts only.
    Ask {
        /// Active agent ID or unique name.
        agent: String,
        /// Optional '-' for stdin. Do not put the question on the command line.
        #[arg(value_parser=["-"])]
        stdin: Option<String>,
        /// Reuse this ID only to repeat the same request.
        #[arg(long)]
        id: Option<String>,
        /// Allow a specific tool (repeatable). Defaults to no tools.
        #[arg(long)]
        tool: Vec<String>,
        #[command(flatten)]
        options: Options,
    },
    /// Check an owner's question by run ID. Prints JSON.
    Result {
        run: String,
        #[command(flatten)]
        options: Options,
    },
}

#[derive(Args)]
pub struct Options {
    /// Exact workspace ID. No default workspace.
    #[arg(long)]
    workspace: String,
    /// Wait for the answer, or return early when someone needs to intervene.
    #[arg(long)]
    wait: bool,
    /// Maximum wait in seconds (default 1800). The work continues on timeout.
    #[arg(long, requires="wait", value_parser=clap::value_parser!(u64).range(1..=86400))]
    timeout: Option<u64>,
}

pub fn stdin() -> Result<String> {
    let mut text = String::new();
    let limit = 1024 * 1024;
    std::io::stdin().lock().take(limit + 1).read_to_string(&mut text).context("Read UTF-8 from stdin")?;
    ensure!((text.len() as u64) <= limit, "The input must fit in 1 MiB.");
    Ok(text)
}

struct Local {
    client: reqwest::Client,
    url: String,
    token: String,
    options: Options,
}

impl Local {
    fn open(home: &Path, options: Options) -> Result<Self> {
        ensure!(!options.workspace.trim().is_empty(), "Choose a workspace with --workspace.");
        // Never send this home's credentials to an environment override, proxy or redirect.
        let url = admin::engine_url(home, None)?;
        let local = url.split_once("://").is_some_and(|(scheme, addr)| {
            matches!(scheme, "http" | "https")
                && addr.parse::<SocketAddr>().is_ok_and(|a| a.ip().is_loopback())
        });
        ensure!(local, "This command needs the Chausar engine on this computer.");
        let token = std::fs::read_to_string(home.join("owner.token")).context("Start Chausar first.")?;
        let client = reqwest::Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .no_proxy()
            .timeout(Duration::from_secs(30))
            .build()?;
        Ok(Self { client, url, token, options })
    }

    async fn call(&self, op: &str, input: Value) -> Result<Value> {
        let mut body: Value = self
            .client
            .post(format!("{}/api/op/{op}", self.url))
            .bearer_auth(self.token.trim())
            .header("x-chausar-workspace", &self.options.workspace)
            .json(&input)
            .send()
            .await?
            .json()
            .await?;
        if let Some(ok) = body.get_mut("ok") {
            return Ok(ok.take());
        }
        let err = &body["error"];
        let message = err["message"].as_str().unwrap_or("Unable to confirm this request. Check Chausar.");
        let recovery = err["recovery"].as_str().unwrap_or("");
        bail!("{}", logging::redact(&format!("{message} {recovery}")))
    }

    async fn ask(&self, who: &str, key: Option<String>, tools: Vec<String>) -> Result<String> {
        let prompt = stdin()?;
        ensure!(!prompt.trim().is_empty(), "Pipe the question into stdin.");
        ensure!(tools.iter().all(|s| !s.contains('*')), "Name each tool separately.");
        if let Some(k) = &key {
            ensure!(!k.trim().is_empty() && k.len() <= 256, "Give --id a value of 1 to 256 bytes.");
        }
        let agents = self.call("agents.list", json!({})).await?;
        let id = resolve(agents.as_array().context("Could not read the team.")?, who)?;
        let asked = self
            .call(
                "agents.ask",
                json!({
                    "agent_id":id, "prompt":prompt, "key":key.map(|k| format!("owner-script:{k}")),
                    "tools":tools, "background":true
                }),
            )
            .await?;
        Ok(asked["run_id"].as_str().context("Missing run ID. Check Chausar before trying again.")?.into())
    }

    async fn result(&self, id: &str) -> Result<i32> {
        // Include the time between checks so a slow response cannot extend the deadline.
        let limit = Duration::from_secs(self.options.timeout.unwrap_or(1800));
        if let Ok(answer) = timeout(limit, self.poll(id)).await {
            return answer;
        }
        println!("{}", json!({"run_id":id, "timed_out":true}));
        Ok(3)
    }

    async fn poll(&self, id: &str) -> Result<i32> {
        loop {
            let r = self
                .call("runs.get", json!({"id":id}))
                .await
                .with_context(|| format!("Could not check run {id}."))?;
            ensure!(
                r["id"] == id
                    && r["workspace_id"] == self.options.workspace
                    && r["kind"] == "ask"
                    && r["actor"]["kind"] == "owner",
                "Choose a question the owner asked in this workspace."
            );
            let advancing = advancing(&r);
            if advancing && self.options.wait {
                sleep(Duration::from_millis(500)).await;
                continue;
            }
            let mut out = json!({"run_id": id, "agent_id":r["agent_id"], "state":r["state"]});
            let code = match r["state"].as_str() {
                Some("done") => {
                    out["text"] = json!(logging::redact(r["result"].as_str().unwrap_or_default()));
                    0
                }
                Some("failed" | "stopped") => {
                    if let Some(m) = r["error"]["message"].as_str() {
                        out["error"] = json!(logging::redact(m));
                    }
                    1
                }
                Some("waiting" | "blocked" | "over_budget") => {
                    let waits = r["waiting"].as_array().into_iter().flatten().map(|w| {
                        let mut item = json!({"kind":w["kind"],"title":logging::redact(w["title"].as_str().unwrap_or_default())});
                        if let Some((prefix,id)) = w["key"].as_str().and_then(|s| s.split_once(':'))
                            && matches!(prefix,"approval"|"question") {
                            item["id"] = json!(id);
                        }
                        item
                    }).collect::<Vec<_>>();
                    out["waiting"] = json!(waits);
                    if advancing {
                        0
                    } else {
                        if let Some(reason) = r["stuck"].as_str() {
                            out["reason"] = json!(logging::redact(reason));
                        }
                        4
                    }
                }
                Some("queued" | "working" | "checking") => 0,
                _ => bail!("Unknown run state. Update the command line and check the result again."),
            };
            println!("{out}");
            return Ok(code);
        }
    }
}

fn advancing(run: &Value) -> bool {
    match run["state"].as_str() {
        Some("queued" | "working" | "checking") => true,
        // Answering closes the wait and queues the next turn. The worker changes
        // the run state later, so an empty list here needs no further intervention.
        Some("waiting") if run["stuck"].is_null() => run["waiting"]
            .as_array()
            .is_some_and(|waits| waits.iter().all(|w| matches!(w["kind"].as_str(), Some("time" | "task")))),
        _ => false,
    }
}

fn resolve<'a>(agents: &'a [Value], who: &str) -> Result<&'a str> {
    let who = who.trim();
    let selected = if let Some(a) = agents.iter().find(|a| a["id"] == who) {
        a
    } else {
        let name = who.to_lowercase();
        let mut found =
            agents.iter().filter(|a| a["name"].as_str().is_some_and(|n| n.to_lowercase() == name));
        let first = found.next().context("No matching agent in this workspace. Check agents.list.")?;
        ensure!(found.next().is_none(), "More than one agent has that name. Use the agent ID.");
        first
    };
    selected["id"].as_str().context("Missing agent ID.")
}

pub async fn run(home: &Path, command: Command) -> Result<i32> {
    match command {
        Command::Ask { agent, id, tool, options, .. } => {
            let local = Local::open(home, options)?;
            let run = local.ask(&agent, id, tool).await?;
            if local.options.wait {
                local.result(&run).await
            } else {
                println!("{}", json!({"run_id":run}));
                Ok(0)
            }
        }
        Command::Result { run, options } => Local::open(home, options)?.result(&run).await,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn after_an_answer_the_worker_can_resume_without_more_input() {
        for waits in [json!([]), json!([{"kind":"task"}, {"kind":"time"}])] {
            assert!(advancing(&json!({"state":"waiting", "waiting":waits})));
        }
        for kind in ["owner", "approval", "connection", "provider", "unknown"] {
            assert!(!advancing(&json!({"state":"waiting", "waiting":[{"kind":"time"}, {"kind":kind}]})));
        }
        for state in ["blocked", "over_budget", "done", "failed", "stopped"] {
            assert!(!advancing(&json!({"state":state, "waiting":[]})));
        }
        assert!(!advancing(&json!({"state":"waiting", "waiting":[], "stuck":"Need help"})));
        assert!(!advancing(&json!({"state":"waiting"})));
    }
}
