//! OpenCode, Antigravity and Hermes advertise their model choices in a new session.

use super::{Acp, Live, options};
use crate::private::Private;
use crate::runtime::ModelInfo;
use chausar_kernel::Result;
use serde_json::json;
use std::time::Duration;

const CATALOG: Duration = Duration::from_secs(20);

impl Acp {
    pub(super) fn is_opencode(&self) -> bool {
        self.about.id == "opencode"
    }

    pub(super) async fn session_models(&self, live: &mut Live, folder: &Private) -> Result<Vec<ModelInfo>> {
        let params = json!({ "cwd": folder.path(), "mcpServers": [] });
        let (id, about) = self.new_session(live, params, CATALOG).await?;
        let mut models = options::models(&about, &live.hello);
        models.retain(|m| !m.id.trim().is_empty() && m.id != "default");
        if options::deletes(&live.hello) {
            let _ =
                Self::call(live, "session/delete", json!({ "sessionId": id }), Duration::from_secs(2)).await;
        }
        if self.is_hermes() || self.is_antigravity() {
            super::hermes::clean(&mut models);
        }
        Ok(models)
    }
}
