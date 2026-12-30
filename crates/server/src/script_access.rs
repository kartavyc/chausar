//! A host-local ceiling on existing client grants. Never copied into agent profiles or workspace exports.
use chausar_kernel::rusqlite::Connection;
use chausar_kernel::{Code, Error, Result, Tx, base, new_id};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::collections::BTreeMap;

// The kernel reserves account:* against both generic settings operations.
const KEY: &str = "account:script_access";

#[derive(Clone, Copy, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ScriptChoice {
    #[default]
    Default,
    On,
    Off,
}

#[derive(Default, Serialize, Deserialize)]
struct Setting {
    choice: ScriptChoice,
    revision: String,
}

#[derive(Default, Serialize, Deserialize)]
pub struct Policy {
    #[serde(skip)]
    host: Option<String>,
    server: Setting,
    agents: BTreeMap<String, Setting>,
    revision: String,
}

#[derive(PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ScriptAccess {
    #[serde(deserialize_with = "Deserialize::deserialize")]
    pub agent_id: Option<String>,
    pub choice: ScriptChoice,
    pub default_on: bool,
    pub effective_on: bool,
    revision: String,
}

impl Policy {
    pub fn read(db: &Connection) -> Result<Self> {
        let mut saved: Self =
            base::setting(db, KEY)?.map(serde_json::from_value).transpose()?.unwrap_or_default();
        saved.host = chausar_kernel::mark::lineage(db)?;
        Ok(saved)
    }

    pub fn enabled(&self, agent: &str) -> bool {
        match self.agents.get(agent).map(|s| s.choice).unwrap_or_default() {
            ScriptChoice::Default => self.server.choice != ScriptChoice::Off,
            ScriptChoice::On => true,
            ScriptChoice::Off => false,
        }
    }

    pub fn view(&self, agent: Option<&str>) -> ScriptAccess {
        // With no preference, keep the existing key, approval and rate-limit behaviour.
        let default_on = self.server.choice != ScriptChoice::Off;
        let choice = match agent {
            Some(id) => self.agents.get(id).map(|s| s.choice).unwrap_or_default(),
            None if default_on => ScriptChoice::On,
            None => ScriptChoice::Off,
        };
        ScriptAccess {
            agent_id: agent.map(String::from),
            choice,
            default_on,
            effective_on: agent.map_or(default_on, |id| self.enabled(id)),
            revision: crate::devices::hash(&json!([self.host, self.revision, agent]).to_string()),
        }
    }

    pub fn change(&mut self, tx: &Tx, previous: &ScriptAccess, choice: ScriptChoice) -> Result<()> {
        let agent = previous.agent_id.as_deref();
        if self.view(agent) != *previous {
            return Err(changed());
        }
        if previous.choice == choice {
            return Ok(());
        }
        self.revision = new_id("scripts");
        let next = Setting { choice, revision: self.revision.clone() };
        match agent {
            Some(id) => {
                // Keep a revision even when rejoining, so old queued starts cannot come back.
                self.agents.insert(id.into(), next);
            }
            None if choice == ScriptChoice::Default => {
                return Err(Error::invalid("Choose on or off for this server."));
            }
            None => self.server = next,
        }
        base::set_setting(tx, KEY, &serde_json::to_value(self)?)
    }

    pub(crate) fn configured(&self) -> bool {
        !self.revision.is_empty()
    }

    pub fn require(&self, agent: &str) -> Result<()> {
        if !self.enabled(agent) {
            return Err(Error::new(Code::Denied, "Local scripts are off for this agent."));
        }
        Ok(())
    }

    // A pinned choice does not depend on the server default or any other agent.
    pub fn binding(&self, agent: &str) -> Result<Binding> {
        self.require(agent)?;
        let own = self.agents.get(agent);
        let inherited = own.is_none_or(|s| s.choice == ScriptChoice::Default);
        // Do not expose host identity or private exceptions through a shared workflow input.
        let stamp =
            json!([self.host, agent, own.map(|s| &s.revision), inherited.then_some(&self.server.revision)]);
        Ok(Binding { agent: agent.into(), revision: crate::devices::hash(&stamp.to_string()) })
    }

    pub fn original_binding(db: &Connection, agent: &str) -> Result<Binding> {
        Self { host: chausar_kernel::mark::lineage(db)?, ..Self::default() }.binding(agent)
    }
}

pub fn changed() -> Error {
    Error::conflict("Local script access changed. Check the setting again.")
}

#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub struct Binding {
    pub agent: String,
    revision: String,
}

impl Binding {
    pub fn check(&self, db: &Connection, agent: &str) -> Result<()> {
        if Policy::read(db)?.binding(agent)? != *self {
            return Err(changed());
        }
        Ok(())
    }
}

/// Workflows identifies script-backed occurrences from the saved start, including approval replay.
pub type Lookup = fn(&chausar_kernel::Kernel, &Tx, &str, &str, &str) -> Result<Option<Binding>>;
pub struct RoutineBinding(pub Lookup);
