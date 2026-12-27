//! Explicit, persisted state machines.
//!
//! `machine!` declares states, events and the full transition table in one place. The table drives
//! the `next` function, the diagrams in `docs/machines`, the audit tests and what the UI may say.
//! Persist a change only through `Tx::advance`, which checks the table and records the transition.

use crate::error::{Code, Error, Result};
use serde::{Deserialize, Serialize};

pub trait Machine: 'static {
    type State: Copy + Eq + std::fmt::Debug + Send + Sync + 'static;
    type Event: Copy + Eq + std::fmt::Debug + Send + Sync + 'static;
    /// Stable name used in the transition log and diagrams.
    const NAME: &'static str;
    /// Table that owns the `state` column for this machine.
    const TABLE: &'static str;
    const STATES: &'static [Self::State];
    const EVENTS: &'static [Self::Event];
    const TRANSITIONS: &'static [(Self::State, Self::Event, Self::State)];
    fn state_str(s: Self::State) -> &'static str;
    fn event_str(e: Self::Event) -> &'static str;
    fn parse(s: &str) -> Option<Self::State>;
    fn is_terminal(s: Self::State) -> bool;
    /// One sentence for the owner.
    fn explain(s: Self::State) -> &'static str;

    fn next(from: Self::State, event: Self::Event) -> Option<Self::State> {
        Self::TRANSITIONS.iter().find(|(f, e, _)| *f == from && *e == event).map(|t| t.2)
    }
    fn step(from: Self::State, event: Self::Event) -> Result<Self::State> {
        Self::next(from, event).ok_or_else(|| {
            let can: Vec<_> = Self::TRANSITIONS
                .iter()
                .filter(|(f, _, _)| *f == from)
                .map(|(_, e, _)| Self::event_str(*e))
                .collect();
            Error::new(Code::NotAllowedNow, format!("That is not possible now. {}", Self::explain(from)))
                .recovery(if can.is_empty() {
                    "This is final.".into()
                } else {
                    format!("Possible next: {}.", can.join(", "))
                })
                .detail(format!("{}: {} on {}", Self::NAME, Self::event_str(event), Self::state_str(from)))
        })
    }
}

/// A machine described as data, for the inventory, diagrams and the UI.
#[derive(Debug, Clone, Serialize, Deserialize, schemars::JsonSchema)]
pub struct MachineInfo {
    pub name: String,
    pub table: String,
    pub states: Vec<StateInfo>,
    pub events: Vec<String>,
    pub transitions: Vec<(String, String, String)>,
}
#[derive(Debug, Clone, Serialize, Deserialize, schemars::JsonSchema)]
pub struct StateInfo {
    pub name: String,
    pub terminal: bool,
    pub explain: String,
}

pub fn describe<M: Machine>() -> MachineInfo {
    MachineInfo {
        name: M::NAME.into(),
        table: M::TABLE.into(),
        states: M::STATES
            .iter()
            .map(|s| StateInfo {
                name: M::state_str(*s).into(),
                terminal: M::is_terminal(*s),
                explain: M::explain(*s).into(),
            })
            .collect(),
        events: M::EVENTS.iter().map(|e| M::event_str(*e).into()).collect(),
        transitions: M::TRANSITIONS
            .iter()
            .map(|(f, e, t)| (M::state_str(*f).into(), M::event_str(*e).into(), M::state_str(*t).into()))
            .collect(),
    }
}

impl MachineInfo {
    /// Structural problems: unreachable states, dead ends, terminal states with exits, ambiguity.
    pub fn audit(&self) -> Vec<String> {
        let mut problems = Vec::new();
        let Some(first) = self.states.first() else { return vec![format!("{}: no states", self.name)] };
        let mut seen = std::collections::BTreeSet::from([first.name.clone()]);
        loop {
            let before = seen.len();
            for (f, _, t) in &self.transitions {
                if seen.contains(f) {
                    seen.insert(t.clone());
                }
            }
            if seen.len() == before {
                break;
            }
        }
        for s in &self.states {
            let exits = self.transitions.iter().filter(|(f, _, _)| *f == s.name).count();
            if !seen.contains(&s.name) {
                problems.push(format!("{}: {} is unreachable", self.name, s.name));
            }
            if s.terminal && exits > 0 {
                problems.push(format!("{}: terminal {} has exits", self.name, s.name));
            }
            if !s.terminal && exits == 0 {
                problems.push(format!("{}: {} is a dead end", self.name, s.name));
            }
        }
        let mut keys = std::collections::BTreeSet::new();
        for (f, e, _) in &self.transitions {
            if !keys.insert((f, e)) {
                problems.push(format!("{}: {f} + {e} is ambiguous", self.name));
            }
        }
        for e in &self.events {
            if !self.transitions.iter().any(|(_, x, _)| x == e) {
                problems.push(format!("{}: event {e} is never used", self.name));
            }
        }
        problems
    }
    pub fn mermaid(&self) -> String {
        let mut out = String::from("stateDiagram-v2\n");
        if let Some(s) = self.states.first() {
            out += &format!("    [*] --> {}\n", s.name);
        }
        for (f, e, t) in &self.transitions {
            out += &format!("    {f} --> {t}: {e}\n");
        }
        for s in self.states.iter().filter(|s| s.terminal) {
            out += &format!("    {} --> [*]\n", s.name);
        }
        out
    }
}

/// ```ignore
/// machine! {
///     JobMachine: "job" on "jobs";
///     states JobState { Queued = "queued" ("Waiting its turn."), Done = "done" final ("Finished.") }
///     events JobEvent { Claim = "claim" }
///     Queued: Claim => Done;
/// }
/// ```
#[macro_export]
macro_rules! machine {
    (
        $(#[$meta:meta])*
        $name:ident : $label:literal on $table:literal;
        states $S:ident { $( $sv:ident = $ss:literal $($fin:ident)? ($ex:literal) ),+ $(,)? }
        events $E:ident { $( $ev:ident = $es:literal ),+ $(,)? }
        $( $from:ident : $( $on:ident => $to:ident ),+ ; )+
    ) => {
        $(#[$meta])*
        pub struct $name;
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize, schemars::JsonSchema)]
        pub enum $S { $( #[serde(rename = $ss)] $sv ),+ }
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize, schemars::JsonSchema)]
        pub enum $E { $( #[serde(rename = $es)] $ev ),+ }
        impl $S {
            pub fn as_str(self) -> &'static str { match self { $( $S::$sv => $ss ),+ } }
        }
        impl $crate::machine::Machine for $name {
            type State = $S;
            type Event = $E;
            const NAME: &'static str = $label;
            const TABLE: &'static str = $table;
            const STATES: &'static [$S] = &[ $( $S::$sv ),+ ];
            const EVENTS: &'static [$E] = &[ $( $E::$ev ),+ ];
            const TRANSITIONS: &'static [($S, $E, $S)] = &[ $( $( ($S::$from, $E::$on, $S::$to) ),+ ),+ ];
            fn state_str(s: $S) -> &'static str { s.as_str() }
            fn event_str(e: $E) -> &'static str { match e { $( $E::$ev => $es ),+ } }
            fn parse(s: &str) -> Option<$S> { match s { $( $ss => Some($S::$sv), )+ _ => None } }
            fn is_terminal(s: $S) -> bool { match s { $( $S::$sv => $crate::machine!(@fin $($fin)?) ),+ } }
            fn explain(s: $S) -> &'static str { match s { $( $S::$sv => $ex ),+ } }
        }
    };
    (@fin final) => { true };
    (@fin) => { false };
}
