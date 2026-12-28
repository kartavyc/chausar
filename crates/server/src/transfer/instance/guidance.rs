//! Portable preferences are an allowlist: browser language and these two plain text fields.
//! Never serialize a settings row, even for a key we know. The agents module owns the saved
//! shape and revision. A cleared value still has a revision, unlike an untouched server.

use super::{InstanceAgents, archive::shareable};
use chausar_kernel::{Result, Tx, base, new_id, rusqlite::Connection};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::json;

#[derive(Clone, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(super) struct InstanceGuidance {
    pub instructions: String,
    pub personality: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct SavedGuidance {
    pub revision: String,
    pub shared: InstanceGuidance,
}

pub(super) fn read(db: &Connection) -> Result<Option<SavedGuidance>> {
    Ok(base::setting(db, base::SERVER_GUIDANCE)?.map(serde_json::from_value).transpose()?)
}

impl InstanceGuidance {
    pub fn blank(&self) -> bool {
        self.instructions.is_empty() && self.personality.is_empty()
    }

    pub fn valid(&self, bridge: &InstanceAgents) -> bool {
        // Match WorkspaceGuidance::checked, refusing any normalization after review.
        !self.blank()
            && self.instructions.chars().count() <= 6000
            && self.personality.chars().count() <= 1200
            && [&self.instructions, &self.personality]
                .into_iter()
                .all(|text| text == text.trim() && shareable(text, bridge))
    }

    /// Only after rechecking the empty destination in this transaction. The settings event
    /// also invalidates prior provider sessions, just like agents.set_server_guidance.
    pub fn add(&self, tx: &Tx) -> Result<()> {
        base::set_setting(tx, base::SERVER_GUIDANCE, &json!({"revision":new_id("guidance"), "shared":self}))
    }
}
