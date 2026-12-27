//! Who had a hand in something, and what only the owner may do.
//!
//! Work runs with the least freedom of everyone who wrote it, changed it, started it or gave it its
//! words. Their names travel with every version, routine and run; none means that all of it is the
//! owner's. What an agent may do is looked up again at every step.

use chausar_kernel::{Actor, Autonomy, Ctx, Error, Kernel, Reach, Result, Role, Tx};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
#[schemars(rename = "WorkflowHandPart")]
pub enum Part {
    /// Wrote or changed what it does.
    Wrote,
    /// Gave it something to work on.
    Gave,
    /// Set it going, and no more.
    Started,
}
/// Somebody other than the owner.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[schemars(rename = "WorkflowHand")]
pub struct Hand {
    /// Their name as an actor: `agent:...`, `person:...`, or `import`.
    pub who: String,
    pub part: Part,
    /// How far they could go at that time.
    pub autonomy: Autonomy,
    /// The only tools they had. None is no limit.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tools: Option<Vec<String>>,
}
/// In the order they came.
pub type Hands = Vec<Hand>;

impl Hand {
    pub fn new(who: impl Into<String>, part: Part, autonomy: Autonomy) -> Hand {
        Hand { who: who.into(), part, autonomy, tools: None }
    }
}
/// Read a stored list. One that is missing or cannot be read is somebody unknown, never the owner.
pub fn read(stored: Option<String>) -> Hands {
    let known = stored.and_then(|s| serde_json::from_str(&s).ok());
    known.unwrap_or_else(|| vec![Hand::new("unknown", Part::Wrote, Autonomy::Suggest)])
}
/// Somebody not known, for a list that was left out: never the owner.
pub fn unknown() -> Hands {
    read(None)
}
/// Add people. Someone who is there already comes last, with the least of both times.
pub fn join(all: &mut Hands, more: impl IntoIterator<Item = Hand>) {
    for mut h in more {
        if let Some(i) = all.iter().position(|x| x.who == h.who && x.part == h.part) {
            let old = all.remove(i);
            h.autonomy = h.autonomy.min(old.autonomy);
            h.tools = both(old.tools, h.tools);
        }
        all.push(h);
    }
}
/// The same people, seen from work that this work starts: their words reach it as what it is given.
pub fn onward(hands: &[Hand]) -> Hands {
    let mut out = vec![];
    let part = |p| if p == Part::Wrote { Part::Gave } else { p };
    join(&mut out, hands.iter().map(|h| Hand { part: part(h.part), tools: None, ..h.clone() }));
    out
}
/// Nobody but the owner wrote or changed what it does.
pub fn owners(hands: &[Hand]) -> bool {
    hands.iter().all(|h| h.part != Part::Wrote)
}

/// What a package brought is its author's words, whoever installs it (safety finding 69): its
/// workflows and routines keep a hand for it, as an imported file does, through install, update,
/// switching on and rollback. Only the owner reading every step on its own screen takes it away.
/// Anyone may name one: a hand only ever holds back.
pub fn package(origin: Option<&str>) -> Hands {
    origin
        .map(str::trim)
        .filter(|o| o.starts_with("playbook:"))
        .map(|o| vec![Hand::new(o, Part::Wrote, Autonomy::Prepare)])
        .unwrap_or_default()
}
/// The package hands in a list; what stays when the owner agrees to something without reading it.
pub fn packages(hands: &[Hand]) -> Hands {
    hands.iter().filter(|h| h.who.starts_with("playbook:")).cloned().collect()
}
/// The owner, on the thing's own screen, where every step is read in words, says it is theirs now:
/// asked by nobody, under no yes to something else.
pub fn read_it(ctx: &Ctx, read: bool) -> bool {
    read && is_owner(&ctx.actor) && ctx.approval().is_none()
}
/// What stays of the hands when the owner agrees: nothing, or the packages' when it was not read.
pub fn after_yes(hands: &[Hand], read: bool) -> Hands {
    if read { vec![] } else { packages(hands) }
}

/// The caller as a hand in what they are doing; nobody when it is the owner or Chausar itself.
pub async fn caller(ctx: &Ctx, part: Part) -> Hands {
    let level = || ctx.autonomy().unwrap_or(Autonomy::Suggest);
    let who = ctx.actor.to_string();
    match &ctx.actor {
        a if is_owner(a) => vec![],
        Actor::System { .. } => vec![],
        Actor::Agent { agent_id, run_id } => {
            let mut h = Hand::new(who, part, level());
            if part == Part::Wrote {
                match tools_of(ctx, agent_id, run_id).await {
                    Ok(t) => h.tools = t,
                    Err(_) => h.autonomy = Autonomy::Suggest,
                }
            }
            let mut out = vec![h];
            // Whoever asked this agent for it, or joined in, has a hand in it as well.
            for a in ctx.read(|c| ctx.hands(c)).unwrap_or_default().iter().filter(|a| *a != agent_id) {
                let level = ctx.workspace().map_or(Autonomy::Suggest, |ws| level_of(&ctx.k, ws, a));
                out.push(Hand::new(format!("agent:{a}"), part, level));
            }
            out
        }
        Actor::Workflow { reach: Some(r), .. } => {
            let tools = r.tools.clone().filter(|_| part == Part::Wrote);
            let named = |who: String| Hand { tools: tools.clone(), ..Hand::new(who, part, r.autonomy) };
            let mut out: Hands = r.agents.iter().map(|a| named(format!("agent:{a}"))).collect();
            if out.is_empty() {
                out.push(named(r.author.clone().unwrap_or(who)));
            }
            out
        }
        // The owner's workflow may start another, but what it writes the owner has not seen.
        Actor::Workflow { .. } if part != Part::Wrote => vec![],
        // A paired person asks for things as a person does: what leaves is the owner's to allow.
        _ => vec![Hand::new(who, part, level().min(Autonomy::Prepare))],
    }
}
/// The only tools an agent has in this piece of work, if there is a limit.
async fn tools_of(ctx: &Ctx, agent: &str, run: &str) -> Result<Option<Vec<String>>> {
    let house = ctx.k.ctx(Actor::system("workflows"), Some(ctx.workspace()?));
    let list = async |op: &str, id: &str| -> Result<Option<Vec<String>>> {
        if ctx.k.ops().get(op).is_none() {
            return Ok(None);
        }
        let v: Value = house.call(op, json!({"id": id})).await?;
        Ok(serde_json::from_value(v["tools"].clone())?)
    };
    // An agent whose own list is empty has every tool. A piece of work whose list is empty has none.
    let own = list("agents.get", agent).await?.filter(|t| !t.is_empty());
    Ok(both(own, list("runs.get", run).await?))
}
/// What both lists allow.
fn both(a: Option<Vec<String>>, b: Option<Vec<String>>) -> Option<Vec<String>> {
    let (a, b) = match (a, b) {
        (Some(a), Some(b)) => (a, b),
        (one, other) => return one.or(other),
    };
    let covers = |wide: &str, narrow: &str| {
        wide == "*"
            || wide == narrow
            || wide.strip_suffix('*').is_some_and(|p| p.ends_with('.') && narrow.starts_with(p))
    };
    let within = |these: &[String], those: &[String]| -> Vec<String> {
        these.iter().filter(|t| those.iter().any(|w| covers(w, t))).cloned().collect()
    };
    let mut out = within(&a, &b);
    out.extend(within(&b, &a));
    out.sort();
    out.dedup();
    Some(out)
}
/// Whoever made a record or an event that sets a workflow off.
pub fn behind(k: &Kernel, ws: &str, actor: &str) -> Hands {
    match actor.split_once(':') {
        Some(("agent", id)) => vec![Hand::new(actor, Part::Gave, level_of(k, ws, id))],
        Some(("person", _)) => vec![Hand::new(actor, Part::Gave, Autonomy::Prepare)],
        _ => vec![],
    }
}
fn level_of(k: &Kernel, ws: &str, agent: &str) -> Autonomy {
    let a = Actor::Agent { agent_id: agent.into(), run_id: String::new() };
    k.ctx(a, Some(ws)).autonomy().unwrap_or(Autonomy::Suggest)
}

/// How far work goes with these hands in it. `None` when everything in it is the owner's.
pub fn reach(k: &Kernel, ws: &str, hands: &[Hand]) -> Option<Reach> {
    let last = hands.iter().rev().find(|h| h.part != Part::Started);
    let mut r = Reach {
        autonomy: hands.iter().map(|h| h.autonomy).min()?,
        agents: vec![],
        // Only whoever wrote the steps is held to their own tools. The owner's steps are the owner's.
        tools: hands.iter().filter(|h| h.part == Part::Wrote).fold(None, |t, h| both(t, h.tools.clone())),
        author: last.map(|h| h.who.clone()),
    };
    for id in hands.iter().filter_map(|h| h.who.strip_prefix("agent:")) {
        if !r.agents.iter().any(|a| a == id) {
            r.agents.push(id.into());
            r.autonomy = r.autonomy.min(level_of(k, ws, id));
        }
    }
    Some(r)
}

pub fn is_owner(a: &Actor) -> bool {
    matches!(a, Actor::Owner | Actor::Person { role: Role::Owner, .. })
}

/// The caller's word for where something came from, when the caller may say so.
pub fn origin(tx: &Tx, given: Option<String>) -> String {
    let trusted = tx.actor() == "owner" || tx.actor().starts_with("system:");
    given.filter(|_| trusted).unwrap_or_else(|| tx.actor().into())
}

/// Whether the caller means what is there now. Only the owner may leave the fingerprint out, and
/// one that is given must fit whoever gives it: what was looked at is what goes on.
pub fn same(actor: &Actor, given: Option<&str>, now: &str) -> Result<()> {
    match given {
        Some(h) if h == now => Ok(()),
        Some(_) => Err(Error::conflict("It was changed since you looked at it.")
            .recovery("Open it again, check the change, then repeat this with the new hash.")),
        None if is_owner(actor) || matches!(actor, Actor::System { .. }) => Ok(()),
        None => Err(Error::invalid("Say exactly what should go on.")
            .recovery("Open it first and send back its `hash`.")),
    }
}

/// Whether the owner has seen this call and agreed to it, so that what it puts there is theirs.
pub fn agreed(ctx: &Ctx) -> bool {
    is_owner(&ctx.actor) || matches!(ctx.actor, Actor::System { .. }) || ctx.approval().is_some()
}

#[cfg(test)]
mod tests {
    use super::*;
    fn list(t: &[&str]) -> Option<Vec<String>> {
        Some(t.iter().map(|s| s.to_string()).collect())
    }
    #[test]
    fn two_limits_leave_what_both_allow() {
        assert_eq!(both(None, list(&["a.b"])), list(&["a.b"]));
        assert_eq!(both(list(&["*"]), list(&["a.b", "c.*"])), list(&["a.b", "c.*"]));
        assert_eq!(both(list(&["a.*", "x.y"]), list(&["a.b", "c.d"])), list(&["a.b"]));
        assert_eq!(both(list(&["a.b"]), list(&["ab.c"])), list(&[]), "nothing left is nothing allowed");
    }
    #[test]
    fn the_least_of_both_times_stays() {
        let mut h = vec![Hand::new("agent:a", Part::Wrote, Autonomy::Suggest)];
        join(&mut h, [Hand::new("agent:b", Part::Wrote, Autonomy::Prepare)]);
        join(&mut h, [Hand::new("agent:a", Part::Wrote, Autonomy::Autonomous)]);
        assert_eq!(h.iter().map(|h| h.who.as_str()).collect::<Vec<_>>(), ["agent:b", "agent:a"]);
        assert_eq!(h[1].autonomy, Autonomy::Suggest);
        assert_eq!(read(None)[0].autonomy, Autonomy::Suggest);
        assert!(read(Some("[]".into())).is_empty());
    }
}
