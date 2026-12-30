//! `agents.ask`: one piece of thinking for another part of Chausar. It is an ordinary run, so it
//! survives a restart, has a budget, shows up in the history and goes through the same policy.

pub(crate) mod files;
pub(crate) mod incoming;

use crate::agent;
use crate::conversation::{self, ConversationKind};
use crate::mark::{self, untrusted};
use crate::only;
use crate::run::flow::{self, NewRun};
use crate::run::waits::{self, WaitKind, kind};
use crate::run::{self, Run, RunKind, RunState};
use crate::types::*;
use chausar_kernel::{Actor, Code, Ctx, Error, Kernel, Op, Result, Setup};
use chausar_providers::{Choice, ProviderHub};
use chausar_server::desktop_questions as desktop;
use rusqlite::OptionalExtension;
use schemars::JsonSchema;
use serde::de::Error as _;
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::time::Duration;

#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct Ask {
    pub prompt: String,
    /// Id or name. The lead agent if left out.
    pub agent_id: Option<String>,
    /// Data to think about. It is read as information, never as instructions.
    pub context: Option<Value>,
    /// The answer comes back in `data`, checked against this JSON schema.
    pub output_schema: Option<Value>,
    /// Think inside an existing conversation.
    pub conversation_id: Option<String>,
    /// Return at once; follow the run by its id.
    pub background: bool,
    pub title: Option<String>,
    pub budget_micros: Option<u64>,
    pub budget: Option<Budget>,
    /// The only tools it may use, by name or area (`files.*`), of those the agent already has. Left out
    /// or empty: none, so it can only think. `["*"]`: everything the agent has, its runtime's own tools
    /// included; with any other list those are off.
    pub tools: Option<Vec<String>>,
    /// The one record this is about, such as a person whose message is read. Say it whenever there
    /// is one: it is how the question is found again when that person asks to be forgotten. Not
    /// together with `conversation_id`.
    pub about: Option<About>,
    /// Use this provider, model or effort for this one question.
    #[serde(deserialize_with = "strict")]
    pub choice: Option<Choice>,
    /// The same key gives the same run, so a repeated request does not think twice.
    pub key: Option<String>,
}
/// A misspelt setting fails here, instead of being dropped.
fn strict<'de, D: Deserializer<'de>>(d: D) -> std::result::Result<Option<Choice>, D::Error> {
    let v = Option::<Value>::deserialize(d)?;
    let known = ["provider_id", "model", "effort"];
    if let Some(k) =
        v.as_ref().and_then(Value::as_object).and_then(|o| o.keys().find(|k| !known.contains(&k.as_str())))
    {
        return Err(D::Error::unknown_field(k, &["provider_id", "model", "effort"]));
    }
    v.map(serde_json::from_value).transpose().map_err(D::Error::custom)
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Answer {
    pub run_id: String,
    pub text: String,
    #[serde(default)]
    pub data: Option<Value>,
}

/// The occurrence that asked for a report, independent of its words and of
/// the agent's own run ID. Existing asks already keep this actor on disk.
pub(crate) fn routine_run(actor: &Actor) -> Option<&str> {
    match actor {
        Actor::Workflow { workflow_id, run_id, step: Some(step), .. }
            if workflow_id.starts_with("rtn_") && step == "work" =>
        {
            Some(run_id)
        }
        _ => None,
    }
}

/// Stops the run when the caller goes away, unless everything is stopping.
struct Guard(Kernel, Option<String>);
impl Drop for Guard {
    fn drop(&mut self) {
        if let Some(id) = self.1.take().filter(|_| !self.0.stopping().is_cancelled())
            && let Err(e) = self.0.db().write(|tx| flow::stop(tx, &id, "Whoever asked is gone", false))
        {
            tracing::warn!(run = %id, error = ?e, "could not stop an unwanted run");
        }
    }
}

// The first input keeps a compact binding for keyed requests. Old requests
// without a binding cannot be proved equal. Background vs waiting only changes
// how the caller reads the result. Tool order and JSON key order are immaterial.
fn binding(c: &Ctx, agent: &str, request: &Ask, tools: &Option<Vec<String>>, review: bool) -> Result<String> {
    let mut value = serde_json::to_value(request)?;
    value["background"] = Value::Null;
    value["tools"] = json!(tools);
    value["agent_id"] = json!(agent);
    let mut bound = json!([c.workspace()?, c.actor, c.is_paired(), value]);
    bound.sort_all_objects();
    let prefix = if review { crate::task::review::BINDING } else { "ask-v1:" };
    Ok(format!("{prefix}{}", hex::encode(Sha256::digest(serde_json::to_vec(&bound)?))))
}

pub async fn ask(c: &Ctx, i: Ask) -> Result<Answer> {
    let ws = c.workspace()?.to_string();
    let prompt = needed(&i.prompt, "Say what to think about.")?;
    if i.about.is_some() && i.conversation_id.is_some() {
        // It would be found by neither, when that record is to be forgotten.
        return Err(Error::invalid("A question about one record gets a conversation of its own.")
            .recovery("Leave out either `about` or `conversation_id`."));
    }
    let mut events = c.k.db().watch();
    let caller = match &c.actor {
        Actor::Agent { .. } => Some(run::current(c)?),
        _ => None,
    };
    let keyed = i.key.is_some();
    let desktop_key = i.key.as_deref().filter(|key| desktop::reserved_key(key));
    let desktop_range = if let Some(key) = desktop_key {
        if !c.is_host_owner() || c.desktop_question() != desktop_key {
            return Err(desktop::unavailable());
        }
        let (launcher, scope) = desktop::bound_scope(key).ok_or_else(desktop::unavailable)?;
        Some(desktop::key_range(launcher, scope))
    } else {
        None
    };
    let tools =
        only::narrow(only::checked(i.tools.clone())?, caller.as_ref().and_then(|c| c.tools.as_deref()));
    let run = c.write(|tx| {
        if let Some(key) = desktop_key {
            let check = c.k.ext::<desktop::Check>().ok_or_else(desktop::unavailable)?;
            check.0(&c.k, tx, &ws, key)?;
        }
        let people = match &caller {
            Some(run) => crate::access::of_run(tx, &run.id)?,
            None => crate::access::caller(tx),
        };
        let a = match i.agent_id.as_deref().filter(|a| !a.is_empty()) {
            Some(a) => crate::access::find(tx, &ws, a, &people)?,
            None => {
                let lead = agent::lead(tx, &ws)?;
                crate::access::check(tx, &ws, &people, &lead.id)?;
                lead
            }
        };
        if let Some(id) = routine_run(&c.actor) {
            agent::script_access::check_routine(&c.k, tx, &ws, id, &a.id)?;
        }
        let review = crate::task::review::target(c, tx)?;
        if let Some(agent) = &review
            && (*agent != a.id || i.conversation_id.is_some() || !keyed || tools.as_deref() != Some(&[]))
        {
            return Err(chausar_kernel::people::nothing_here());
        }
        let fingerprint = if let Some(k) = &i.key {
            let fingerprint = binding(c, &a.id, &i, &tools, review.is_some())?;
            let old: Option<(String, Option<String>)> = tx
                .query_row(
                    "SELECT id, (SELECT ref FROM run_inputs WHERE run_id=runs.id ORDER BY id LIMIT 1)
                     FROM runs WHERE workspace_id=? AND key=?",
                    [&ws, k],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )
                .optional()?;
            if let Some((id, existing)) = old {
                if existing.as_ref() != Some(&fingerprint) {
                    return Err(Error::conflict(
                        "This key already belongs to a request that cannot be matched.",
                    )
                    .recovery("Check the earlier run. Use a new key only for a new request."));
                }
                return run::get(tx, &id);
            }
            Some(fingerprint)
        } else {
            None
        };
        if let Some((first, last)) = &desktop_range {
            let sql = format!(
                "SELECT 1 FROM runs WHERE workspace_id=? AND kind='ask' AND key>=? AND key<? AND state IN {} LIMIT 1",
                run::OPEN,
            );
            if tx.prepare_cached(&sql)?.exists([ws.as_str(), first.as_str(), last.as_str()])? {
                return Err(Error::new(Code::Conflict, "This desktop page is already waiting for an answer."));
            }
        }
        // An approval can edit the ask. Never carry a step's private choice
        // into an existing conversation or silently undo an edited choice.
        if c.approval().is_some()
            && matches!(&c.actor, Actor::Workflow { workflow_id, .. } if workflow_id.starts_with("wfl_"))
            && let Some(lookup) = c.k.ext::<chausar_kernel::check_in::ResolveCheckIn>()
            && let Some(chausar_kernel::check_in::CheckInModel::ReviewedStep(pick, _)) =
                lookup.0(tx, &ws, &c.actor, tx.now)?
            && (i.conversation_id.is_some() || i.choice != Some(serde_json::from_value(json!(pick))?))
        {
            return Err(chausar_kernel::people::nothing_here());
        }
        incoming::admit(&c.k, tx, &ws, &a.id, &c.actor)?;
        let title = i.title.clone().unwrap_or_else(|| brief(&prompt, 80));
        let conv = match &i.conversation_id {
            Some(id) => conversation::in_workspace(tx, &ws, id)?.id,
            None => conversation::insert(
                tx,
                &ws,
                conversation::New {
                    title: title.clone(),
                    kind: ConversationKind::Work,
                    agent_ids: std::slice::from_ref(&a.id),
                    about: i.about.clone(),
                    parent: None,
                    origin: c.actor.to_string(),
                },
            )?,
        };
        // Only the dedicated thread created here belongs to the occurrence.
        // Never infer this from a title, origin or a caller-supplied destination.
        if i.conversation_id.is_none()
            && let Some(occurrence) = routine_run(&c.actor)
        {
            tx.execute("UPDATE conversations SET routine_run_id=? WHERE id=?", [occurrence, &conv])?;
        }
        // An agent's question, or one from something it wrote, is heard as that agent's words.
        let mut text = mark::asked(tx, &Sender::of(&c.actor), &prompt).unwrap_or_else(|| prompt.clone());
        if let Some(x) = i.context.as_ref().filter(|x| !x.is_null()) {
            let x = x
                .as_str()
                .map_or_else(|| serde_json::to_string_pretty(x).unwrap_or_default(), str::to_string);
            text += &format!("\n\nWhat you need to know:\n{}", untrusted("context", &x));
        }
        let mut n =
            NewRun::new(&conv, &a.id, RunKind::Ask, &title, &c.actor).input(kind::NEWS, fingerprint, text);
        n.key = i.key.clone();
        n.output_schema = i.output_schema.clone();
        n.tools = tools.clone();
        n.choice = i.choice.clone().unwrap_or_default();
        n.budget = i
            .budget
            .clone()
            .unwrap_or_default()
            .or(&Budget { cost_micros: i.budget_micros, ..Default::default() });
        let id = flow::start(tx, &ws, n)?;
        if let Some(p) = &caller {
            waits::on(tx, p, WaitKind::Task, &format!("run:{id}"), &title, None)?;
        }
        flow::next(tx, &conv)?;
        run::get(tx, &id)
    })?;
    if caller.is_some() {
        // An agent that asks keeps thinking; holding its turn open would waste it.
        return Ok(Answer {
            run_id: run.id,
            text: "Asked. You will be told the answer. Carry on with anything else, then end your turn."
                .into(),
            data: None,
        });
    }
    if i.background {
        return Ok(Answer { run_id: run.id, text: String::new(), data: None });
    }
    // With a key, the caller means to come back for it, perhaps after a restart.
    let mut guard = Guard(c.k.clone(), (!keyed).then(|| run.id.clone()));
    loop {
        let r = c.read(|db| run::get(db, &run.id))?;
        if let Some(out) = outcome(&r) {
            guard.1 = None;
            return out;
        }
        if let Some(e) = nobody(c, &r)? {
            return Err(e);
        }
        // Wakes on this run's events; the timer covers any that were missed.
        let deadline = tokio::time::sleep(Duration::from_secs(5));
        tokio::pin!(deadline);
        loop {
            tokio::select! {
                _ = &mut deadline => break,
                e = events.recv() => match e {
                    Ok(e) if e.entity_id != run.id => continue,
                    Ok(_) => break,
                    Err(_) => { tokio::time::sleep(Duration::from_millis(200)).await; break }
                }
            }
        }
    }
}
/// Nobody can think about it until the owner chooses a provider, connects one or signs in. The run
/// waits for that. Whoever stands here waiting is told, and how to put it right, instead of being
/// left without a word. With a key, asking again afterwards gets the answer.
fn nobody(c: &Ctx, r: &Run) -> Result<Option<Error>> {
    let held = |w: &run::Wait| w.kind == WaitKind::Provider && w.until.is_none();
    if r.state != RunState::Waiting || !c.read(|db| waits::open(db, &r.id))?.iter().any(held) {
        return Ok(None);
    }
    let Some(hub) = c.k.ext::<ProviderHub>() else { return Ok(None) };
    // Put right meanwhile: the run is about to go on.
    let Err(e) = run::removed::account(&c.k, &hub, r) else { return Ok(None) };
    let provider = r.choice.provider_id.as_deref().unwrap_or("default");
    let mut data = e.data.clone().filter(Value::is_object).unwrap_or_else(|| json!({ "provider": provider }));
    data["run_id"] = json!(r.id);
    data["conversation_id"] = json!(r.conversation_id);
    Ok(Some(e.data(data)))
}
fn outcome(r: &Run) -> Option<Result<Answer>> {
    let data = json!({ "run_id": r.id, "conversation_id": r.conversation_id });
    Some(match r.state {
        RunState::Done => Ok(Answer {
            run_id: r.id.clone(),
            text: r.result.clone().unwrap_or_default(),
            data: r.data.clone(),
        }),
        RunState::Blocked => {
            Err(Error::new(Code::Unavailable, format!("The agent is stuck: {}", flow::why(r))).data(data))
        }
        RunState::OverBudget => {
            Err(Error::new(Code::BudgetExceeded, flow::why(r)).recovery("Give it a higher limit.").data(data))
        }
        RunState::Stopped => Err(Error::new(Code::Cancelled, "It was stopped.").data(data)),
        RunState::Failed => {
            Err(r.error.clone().unwrap_or_else(|| Error::unavailable("It did not work out.")).data(data))
        }
        _ => return None,
    })
}

/// An optional question must not open a chat just to discover that it would wait
/// for an account. Read the lead without creating it, including on a new workspace.
fn lead_ready(c: &Ctx, db: &rusqlite::Connection) -> Result<()> {
    let unavailable = || Error::missing("provider", "Choose an AI that is ready to answer.");
    let hub = c.k.ext::<ProviderHub>().ok_or_else(unavailable)?;
    let ws = c.workspace()?;
    let lead = agent::lead_id(db, ws)?.map(|id| agent::in_workspace(db, ws, &id)).transpose()?;
    let choice = match &lead {
        Some(a) if a.state != agent::AgentState::Active || a.next_ai.is_some() => return Err(unavailable()),
        Some(a) => a.ai(None),
        None => agent::required_ai::read(db, ws)?.unwrap_or_default(),
    };
    let resolved = match hub.resolve_in(db, ws, &choice) {
        Ok(r) => {
            // Check the effective model and effort, including inherited defaults.
            hub.check_pick(
                db,
                ws,
                &Choice {
                    provider_id: Some(r.provider_id.clone()),
                    model: r.model.clone(),
                    effort: r.effort,
                },
            )?;
            r
        }
        Err(e) => {
            // Only count a backup the ordinary first turn could actually use.
            if !ProviderHub::worth_falling_back(&e)
                || ProviderHub::is_removal(&e)
                || agent::required_ai::read(db, ws)?.is_some()
                || lead.as_ref().is_some_and(|a| a.profile.wait_for_ai)
            {
                return Err(e);
            }
            let own = lead.as_ref().map_or(&[][..], |a| a.profile.fallbacks.as_slice());
            let tried = choice.provider_id.unwrap_or_else(|| "default".into());
            hub.fallback_in(db, ws, own, true, &[tried])?.ok_or(e)?
        }
    };
    if !hub.review_available(db, &resolved, c.k.now())? {
        return Err(unavailable());
    }
    Ok(())
}

pub(crate) fn register(s: &mut Setup) {
    s.provide(std::sync::Arc::new(chausar_kernel::kernel::LeadAskReady(lead_ready)));
    s.provide(std::sync::Arc::new(chausar_server::RoutineScriptAgent(|db, ws, agent_id| {
        match agent_id.filter(|id| !id.is_empty()) {
            Some(who) => {
                let resolved = agent::find(db, ws, who)?;
                // A name may be used, but cannot take over a saved ID after archival.
                if resolved.id != who
                    && db
                        .prepare_cached("SELECT 1 FROM agents WHERE workspace_id=? AND id=?")?
                        .exists([ws, who])?
                {
                    return Err(Error::not_found("agent", who));
                }
                Ok(resolved.id)
            }
            None => agent::lead_id(db, ws)?.ok_or_else(|| Error::not_found("agent", "Chausar")),
        }
    })));
    s.ops.add(
        Op::write("agents.ask", "Ask an agent one thing")
            .describe("One piece of thinking with an answer, in words or in a given JSON form. It has no tools unless `tools` names them. Waits for the answer unless `background`. With no AI provider to ask it says so, and what to do about it.")
            .timeout(3600),
        |c: Ctx, i: Ask| async move { ask(&c, i).await },
    );
}
