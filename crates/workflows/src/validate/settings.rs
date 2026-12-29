//! The settings of one step.

use super::values::{Compared, filter, never};
use super::{Check, ProblemCode, Severity, tools::tool};
use crate::def::*;
use crate::expr;
use crate::schedule::span;
use crate::shape::{self, Look};
use schemars::schema_for;
use serde_json::Value;
use std::collections::{BTreeSet, HashMap, HashSet};
use std::sync::LazyLock;

pub(super) fn settings(c: &mut Check, i: usize) {
    use ProblemCode::*;
    let n = c.plan.node(i).clone();
    unused(c, i, &n);
    if n.config.contains_key("step_ai")
        && let Err(e) = crate::step_ai::selection(&c.plan.def, &n)
    {
        c.error(BadSettings, i, "step_ai", e.message, e.recovery.unwrap_or_default());
    }
    // A message start's mailbox is bound to its fixed values separately, below.
    let values = (n.kind != Kind::Trigger).then_some(&c.plan.def.settings.values);
    if let Err(e) = crate::portable::check_accounts(&n.config, values) {
        c.error(
            MissingInput,
            i,
            if n.kind == Kind::Trigger { "mailbox" } else { "input" },
            e.message,
            e.recovery.unwrap_or_default(),
        );
    }
    if let Some(x) = crate::fixed::chosen_later(&n, &c.plan.def.settings.values) {
        c.error(ChosenLater, i, &x.field, x.message(), x.fix());
    }
    macro_rules! config {
        ($t:ty) => {
            match n.config::<$t>() {
                Ok(v) => v,
                Err(e) => return unreadable(c, i, &n, &e.0),
            }
        };
    }
    let empty = |s: &str| s.trim().is_empty();
    match n.kind {
        Kind::Trigger => match config!(TriggerConfig) {
            TriggerConfig::Message { mailbox, .. } => {
                if let Some(mut mailbox) = mailbox
                    && !mailbox.connection_id.is_empty()
                    && !mailbox.account_id.is_empty()
                    && let Err(e) = crate::portable::bind_mailbox(&mut mailbox, &c.plan.def.settings.values)
                {
                    c.error(MissingInput, i, "mailbox", e.message, e.recovery.unwrap_or_default());
                }
                if let Err(e) = crate::trigger::bot_mail::check(c.plan, i, c.cat.agents.as_ref()) {
                    c.error(BadSettings, i, "bot_address", e.message, e.recovery.unwrap_or_default());
                }
                if let Err(e) = crate::portable::check_folder(&n.config) {
                    c.error(MissingInput, i, "folder_id", e.message, e.recovery.unwrap_or_default());
                }
            }
            TriggerConfig::Schedule { schedule, .. } => {
                if let Err(e) = schedule.check(&c.cat.timezone, c.cat.now) {
                    c.error(
                        BadSchedule,
                        i,
                        "schedule",
                        e.message,
                        e.recovery.unwrap_or_else(|| "Choose when it should run.".into()),
                    );
                } else if schedule.at.is_some()
                    && let Ok(None) = schedule.next(&c.cat.timezone, 0, c.cat.now)
                {
                    c.warn(
                        BadSchedule,
                        i,
                        "schedule",
                        "That moment has already passed.",
                        "Choose a later one.",
                    );
                }
            }
            TriggerConfig::Webhook { only, .. } if !crate::hooks::valid(&only) => {
                c.error(
                    BadSettings,
                    i,
                    "only",
                    "An event filter is incomplete or repeated.",
                    "Use up to 16 different fields such as type or data.city, each with text to match.",
                );
            }
            TriggerConfig::Object { object_type, change, filter: only } => {
                for x in &change {
                    if !matches!(
                        x.as_str(),
                        "created"
                            | "updated"
                            | "state"
                            | "archived"
                            | "restored"
                            | "linked"
                            | "unlinked"
                            | "merged"
                    ) {
                        c.error(
                            NeverHappens,
                            i,
                            "change",
                            format!("Nothing is ever \"{x}\"."),
                            "Choose added, changed, moved to another stage or put away.",
                        );
                    }
                }
                let start = shape::record(&object_type, c.cat);
                filter(c, i, &only, &start);
                if empty(&object_type) {
                    c.error(
                        MissingInput,
                        i,
                        "type",
                        "It does not say which kind of record to watch.",
                        "Choose one, such as customer or invoice.",
                    );
                } else if !c.cat.types.is_empty() && !c.cat.types.contains_key(&object_type) {
                    c.error(
                        MissingInput,
                        i,
                        "type",
                        format!("There is no kind of record called \"{object_type}\"."),
                        "Choose one from the list.",
                    );
                }
            }
            TriggerConfig::Event { topic, event_kind, filter: only } => {
                event(c, i, "event", &topic, event_kind.as_deref(), &only);
                if empty(&topic) {
                    c.error(
                        MissingInput,
                        i,
                        "topic",
                        "It does not say which events to watch.",
                        "Choose a topic.",
                    );
                } else if topic.starts_with("workflow_") || topic == "jobs" {
                    c.warn(
                        BadSettings,
                        i,
                        "topic",
                        "This watches Chausar's own workings, so it can set itself off.",
                        "Choose a topic about your work instead.",
                    );
                }
            }
            _ => {}
        },
        Kind::Agent | Kind::Model => {
            let a = config!(AgentConfig);
            if empty(&a.prompt) {
                c.error(MissingInput, i, "prompt", "It has no instructions.", "Write what it should do.");
            }
            if let (Some(id), Some(known)) = (&a.agent_id, &c.cat.agents)
                && !known.contains(id)
                && !expr::is_template(id)
            {
                c.error(
                    UnknownAgent,
                    i,
                    "agent_id",
                    "The agent chosen here is no longer there.",
                    "Choose another agent.",
                );
            }
            form(c, i, "answer", &a.answer);
        }
        k if k.is_tool() => tool(c, i, &n, config!(ToolConfig)),
        Kind::Condition => condition(c, i, "", &config!(ConditionConfig)),
        Kind::Switch => {
            let s = config!(SwitchConfig);
            if s.cases.is_empty() {
                c.error(
                    MissingInput,
                    i,
                    "cases",
                    "There are no paths to choose from.",
                    "Add at least one case.",
                );
            }
            let mut ids = HashSet::new();
            for x in &s.cases {
                if empty(&x.id) || !ids.insert(&x.id) || matches!(x.id.as_str(), "other" | "error") {
                    c.error(
                        BadId,
                        i,
                        "cases",
                        "Each case needs its own short name.",
                        "Rename it. \"other\" and \"error\" are taken.",
                    );
                }
                let name = if empty(&x.label) { &x.id } else { &x.label };
                let what = format!("The path \"{name}\"");
                let x = Compared { field: "cases", op: x.op, to: &x.to, what, severity: Severity::Error };
                never(c, i, &s.value, &x);
            }
        }
        Kind::Each => {
            let e = config!(EachConfig);
            match (&e.items, &e.until) {
                (Some(v), None) => {
                    if let Some(p) = v.as_str().and_then(expr::plain_path) {
                        if let Look::Known(s) = shape::at(c.plan, i, &p, c.cat)
                            && let Some(t) = s.types().filter(|t| !t.contains("array"))
                        {
                            c.error(
                                WrongType,
                                i,
                                "items",
                                format!("It needs a list, but {} is {}.", c.friendly(&p), shape::words(&t)),
                                "Choose a value that is a list.",
                            );
                        }
                    } else if v.as_str().is_some_and(|s| !expr::is_template(s)) {
                        c.error(
                            WrongType,
                            i,
                            "items",
                            "It needs a list.",
                            "Choose a list from an earlier step.",
                        );
                    }
                }
                (None, Some(u)) => condition(c, i, "until.", u),
                (Some(_), Some(_)) => c.error(
                    BadSettings,
                    i,
                    "items",
                    "It has both a list and an ending.",
                    "Keep one: a list to go through, or when to stop.",
                ),
                (None, None) => c.error(
                    MissingInput,
                    i,
                    "items",
                    "It does not say what to repeat for.",
                    "Choose a list, or say when to stop.",
                ),
            }
            if e.max == Some(0) || e.max.is_some_and(|m| m > 10_000) {
                c.error(
                    BadSettings,
                    i,
                    "max",
                    "It can go round 1 to 10,000 times.",
                    "Choose a number in that range.",
                );
            }
            if e.concurrency.is_some_and(|m| m == 0 || m > 20) {
                c.error(
                    BadSettings,
                    i,
                    "concurrency",
                    "It can work on 1 to 20 items at once.",
                    "Choose a number from 1 to 20.",
                );
            }
        }
        Kind::Wait => {
            let w = config!(WaitConfig);
            let given =
                [w.duration.is_some(), w.until.is_some(), w.event.is_some()].iter().filter(|x| **x).count();
            if given != 1 {
                c.error(
                    MissingInput,
                    i,
                    "for",
                    "It does not say what to wait for.",
                    "Choose one: a length of time, a moment, or an event.",
                );
            }
            for (f, v) in [("for", &w.duration), ("timeout", &w.timeout)] {
                if let Some(Err(e)) = v.as_ref().filter(|v| !expr::is_template(v)).map(|v| span(v)) {
                    c.error(BadSettings, i, f, e.message, e.recovery.unwrap_or_default());
                }
            }
            if w.event.as_ref().is_some_and(|e| empty(&e.topic)) {
                c.error(
                    MissingInput,
                    i,
                    "event.topic",
                    "It does not say which event to wait for.",
                    "Choose one.",
                );
            }
            if let Some(e) = &w.event {
                event(c, i, "event.event", &e.topic, e.event_kind.as_deref(), &e.filter);
            }
            if w.event.is_some() && w.timeout.is_none() {
                c.warn(
                    BadSettings,
                    i,
                    "timeout",
                    "If the event never comes, this waits for ever.",
                    "Set how long to wait.",
                );
            }
        }
        Kind::Human => {
            let h = config!(HumanConfig);
            if empty(&h.question) {
                c.error(MissingInput, i, "question", "It has no question.", "Write what you want to ask.");
            }
            let mut ids = HashSet::new();
            for x in &h.choices {
                if empty(&x.id) || !ids.insert(&x.id) || matches!(x.id.as_str(), "out" | "timeout" | "error")
                {
                    c.error(
                        BadId,
                        i,
                        "choices",
                        "Each choice needs its own short name.",
                        "Rename it. \"out\", \"timeout\" and \"error\" are taken.",
                    );
                }
            }
            if let Some(Err(e)) = h.deadline.as_ref().filter(|v| !expr::is_template(v)).map(|v| span(v)) {
                c.error(BadSettings, i, "deadline", e.message, e.recovery.unwrap_or_default());
            }
            form(c, i, "fields", &h.fields);
        }
        Kind::Transform => {
            config!(TransformConfig);
        }
        Kind::Workflow => {
            let w = config!(SubworkflowConfig);
            if empty(&w.workflow_id) {
                c.error(
                    MissingInput,
                    i,
                    "workflow_id",
                    "It does not say which workflow to run.",
                    "Choose one.",
                );
            } else if !c.cat.workflows.contains_key(&w.workflow_id) && !expr::is_template(&w.workflow_id) {
                c.error(
                    UnknownWorkflow,
                    i,
                    "workflow_id",
                    "The workflow chosen here is no longer there.",
                    "Choose another one.",
                );
            }
        }
        Kind::Http => {
            let h = config!(HttpConfig);
            if empty(&h.url) {
                c.error(
                    MissingInput,
                    i,
                    "url",
                    "It has no web address.",
                    "Enter one that starts with https://.",
                );
            } else if !expr::is_template(&h.url)
                && !h.url.starts_with("https://")
                && !h.url.starts_with("http://")
            {
                c.error(
                    BadSettings,
                    i,
                    "url",
                    "That is not a web address.",
                    "It should start with https://.",
                );
            }
        }
        Kind::Code => {
            let k = config!(CodeConfig);
            if empty(&k.code) {
                c.error(MissingInput, i, "code", "There is no code.", "Write the code, or remove the step.");
            } else if let Err(e) = crate::code::check(&k.code) {
                c.error(BadExpression, i, "code", "The code cannot be read.", e);
            }
        }
        Kind::End => {
            config!(EndConfig);
        }
        _ => {}
    }
}
/// A missing or misshapen setting, said without the word "deserialize".
/// What each kind of step can be told, read from the types themselves so that the two cannot drift.
static SETTINGS: LazyLock<HashMap<Kind, BTreeSet<String>>> = LazyLock::new(|| {
    fn names(s: schemars::Schema) -> BTreeSet<String> {
        let v = s.to_value();
        let one = |v: &Value| {
            v["properties"].as_object().into_iter().flat_map(|o| o.keys().cloned()).collect::<Vec<_>>()
        };
        let mut all: BTreeSet<String> = one(&v).into_iter().collect();
        for x in ["oneOf", "anyOf"].iter().filter_map(|k| v[*k].as_array()).flatten() {
            all.extend(one(x));
        }
        all
    }
    Kind::ALL
        .iter()
        .map(|k| {
            (
                *k,
                names(match k {
                    Kind::Trigger => schema_for!(TriggerConfig),
                    Kind::Agent | Kind::Model => schema_for!(AgentConfig),
                    Kind::Tool | Kind::Browser | Kind::Computer | Kind::Media => schema_for!(ToolConfig),
                    Kind::Condition => schema_for!(ConditionConfig),
                    Kind::Switch => schema_for!(SwitchConfig),
                    Kind::Each => schema_for!(EachConfig),
                    Kind::Wait => schema_for!(WaitConfig),
                    Kind::Human => schema_for!(HumanConfig),
                    Kind::Transform => schema_for!(TransformConfig),
                    Kind::Workflow => schema_for!(SubworkflowConfig),
                    Kind::Http => schema_for!(HttpConfig),
                    Kind::Code => schema_for!(CodeConfig),
                    Kind::End => schema_for!(EndConfig),
                }),
            )
        })
        .collect()
});
/// A setting that nothing reads is nearly always a slip by whoever wrote the definition.
fn unused(c: &mut Check, i: usize, n: &Node) {
    let known = &SETTINGS[&n.kind];
    for k in n.config.keys().filter(|k| !known.contains(*k)) {
        c.warn(
            ProblemCode::UnknownInput,
            i,
            k,
            format!("This step has no setting called \"{k}\", so nothing uses it."),
            format!("Remove it, or use one of: {}.", known.iter().cloned().collect::<Vec<_>>().join(", ")),
        );
    }
}

fn unreadable(c: &mut Check, i: usize, n: &Node, why: &str) {
    let named = why.split('`').nth(1).unwrap_or("");
    let (code, message, fix) = if why.starts_with("missing field") {
        let what = match named {
            "on" => "what sets it off",
            "prompt" => "its instructions",
            "tool" => "which tool to use",
            "workflow_id" => "which workflow to run",
            "question" => "the question",
            "url" => "the web address",
            "code" => "the code",
            "type" => "which kind of record to watch",
            "topic" => "which events to watch",
            "cases" => "the paths to choose from",
            other => other,
        };
        (ProblemCode::MissingInput, format!("It does not say {what}."), "Fill this in.".to_string())
    } else {
        (ProblemCode::BadSettings, "One of its settings cannot be read.".to_string(), why.to_string())
    };
    let _ = n;
    c.error(code, i, if code == ProblemCode::MissingInput { named } else { "" }, message, fix);
}
fn form(c: &mut Check, i: usize, at: &str, fields: &[Field]) {
    let mut ids = HashSet::new();
    for f in fields {
        let ok = !f.id.is_empty() && f.id.chars().all(|c| c.is_ascii_alphanumeric() || c == '_');
        if !ok || !ids.insert(&f.id) {
            c.error(
                ProblemCode::BadId,
                i,
                at,
                "Each field needs its own short name.",
                "Use letters, digits and underscores.",
            );
        }
        if matches!(f.kind, FieldKind::Choice | FieldKind::Choices) && f.options.is_empty() {
            c.error(
                ProblemCode::MissingInput,
                i,
                at,
                format!(
                    "\"{}\" has nothing to choose from.",
                    if f.label.is_empty() { &f.id } else { &f.label }
                ),
                "Add its options.",
            );
        }
    }
}
fn condition(c: &mut Check, i: usize, at: &str, x: &ConditionConfig) {
    if let Some(e) = x.expression.as_deref().filter(|e| !e.trim().is_empty()) {
        if let Err(why) = expr::expression_paths(e) {
            c.error(
                ProblemCode::BadExpression,
                i,
                &format!("{at}expression"),
                "The check is not written correctly.",
                format!("{}.", shape::title_case(&why)),
            );
        }
    } else if x.rules.is_empty() {
        c.error(
            ProblemCode::MissingInput,
            i,
            &format!("{at}rules"),
            "It does not say what to check.",
            "Add a check, such as: total is more than 100.",
        );
    }
    for r in &x.rules {
        if r.value.is_null() || r.value.as_str().is_some_and(|s| s.trim().is_empty()) {
            c.error(
                ProblemCode::MissingInput,
                i,
                &format!("{at}rules"),
                "One of the checks has no value to look at.",
                "Choose a value from an earlier step.",
            );
        }
        // Not refused: a check may be there to be sure.
        let what = expr::plain_path(r.value.as_str().unwrap_or_default());
        let what =
            format!("What is checked about {}", what.as_deref().map_or_else(String::new, expr::friendly));
        let field = &format!("{at}rules");
        never(c, i, &r.value, &Compared { field, op: r.op, to: &r.to, what, severity: Severity::Warning });
    }
}
/// An event to start from or to wait for.
fn event(c: &mut Check, i: usize, field: &str, topic: &str, kind: Option<&str>, only: &[Match]) {
    let known = crate::events::kinds(topic);
    if let Some(k) = kind
        && !known.is_empty()
        && !known.contains(&k)
    {
        return c.warn(
            ProblemCode::NeverHappens,
            i,
            field,
            format!("We do not know of \"{k}\" ever happening in {topic}."),
            format!("What happens there: {}.", known.join(", ")),
        );
    }
    let s = shape::event_fields(topic, kind);
    filter(c, i, only, &s);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::validate::{Catalog, validate};
    use serde_json::json;

    #[test]
    fn a_setting_nothing_reads_is_pointed_out() {
        let def: Definition = serde_json::from_value(json!({
            "nodes": [
                {"id": "start", "kind": "trigger", "config": {"on": "manual"}},
                {"id": "read", "kind": "model", "title": "Read it", "config": {"prompt": "What is it?", "output": [{"id": "topic"}]}},
                {"id": "done", "kind": "end", "config": {"result": "{{ nodes.read.output.topic }}"}}
            ],
            "edges": [{"from": "start", "to": "read"}, {"from": "read", "to": "done"}]
        }))
        .unwrap();
        let p = validate(&def, &Catalog::default());
        assert_eq!(p.len(), 2, "{p:?}");
        assert_eq!(p[1].message, "This step has no setting called \"output\", so nothing uses it.");
        assert!(p[1].severity == Severity::Warning && p[1].fix.contains("answer"), "{p:?}");
        // Errors come first, and steps are called what they are called on screen.
        assert_eq!(p[0].message, "\"Read it\" has no value called \"topic\".");
    }
    #[test]
    fn every_kind_knows_its_settings() {
        assert!(Kind::ALL.iter().all(|k| !SETTINGS[k].is_empty()), "{:?}", *SETTINGS);
        assert!(SETTINGS[&Kind::Trigger].contains("schedule") && SETTINGS[&Kind::Trigger].contains("where"));
    }
}
