//! Owner reads carry a revision of the exact installation. Rebuild it from the
//! same SQLite snapshot that will delete the credentials, never from a label.
use crate::connection::{Connection, ConnectionState};
use crate::mcp::McpServer;
use chausar_kernel::kernel::OwnerDevices;
use chausar_kernel::rusqlite::{Connection as Db, params};
use chausar_kernel::{Actor, Code, Ctx, Error, Result, base};
use schemars::JsonSchema;
use serde::{Deserialize, Deserializer};
use serde_json::{Value, json};

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct RemoveAccount {
    pub id: String,
    /// Pass removal_review from the owner's list/get. Only legacy owner calls omit it.
    #[serde(default, deserialize_with = "provided")]
    #[schemars(with = "String")]
    pub review: Option<String>,
}

// An explicit null must never downgrade a reviewed call to an id-only call.
fn provided<'de, D: Deserializer<'de>>(d: D) -> std::result::Result<Option<String>, D::Error> {
    String::deserialize(d).map(Some)
}

fn denied() -> Error {
    Error::new(Code::Denied, "Ask the owner to do it in Connections.")
}

/// Resolve the workspace and continuous owner grant once per list or write.
pub(crate) struct Review<'a> {
    ctx: &'a Ctx,
    db: &'a Db,
    scope: String,
}

impl<'a> Review<'a> {
    pub(crate) fn current(ctx: &'a Ctx, db: &'a Db) -> Result<Option<Self>> {
        if !matches!(ctx.actor, Actor::Owner) {
            return Ok(None);
        }
        let grant = if ctx.is_paired() {
            let Some(device) = ctx.authenticated_device() else { return Ok(None) };
            let Some(owners) = ctx.k.ext::<OwnerDevices>() else { return Ok(None) };
            let Some(owner) = (owners.0)(db, device)? else { return Ok(None) };
            Some(owner.grant)
        } else {
            None
        };
        Self::scoped(ctx, db, grant)
    }

    // The chat picker binds its own request and recipient separately. Reuse
    // the same account fingerprint when rechecking a queued choice.
    pub(crate) fn scoped(ctx: &'a Ctx, db: &'a Db, grant: Option<String>) -> Result<Option<Self>> {
        let ws = base::workspace(db, ctx.workspace()?)?;
        if ws.state != base::WorkspaceState::Active {
            return Ok(None);
        }
        // Restoring a grant or a workspace must not revive a stale confirmation.
        let seq: i64 = db.query_row(
            "SELECT coalesce(max(seq),0) FROM events WHERE workspace_id=? AND
             (topic='holds' OR (topic='workspaces' AND kind='state') OR
              (topic='mcp_servers' AND kind='policy_changed'))",
            [&ws.id],
            |r| r.get(0),
        )?;
        let scope = crate::content_hash(&json!([ws.id, ws.name, grant, seq]));
        Ok(Some(Self { ctx, db, scope }))
    }

    fn revision(&self, kind: &str, id: &str, record: Value) -> Result<String> {
        // Events distinguish changing back to the same settings in one clock tick.
        let seq: i64 = self.db.query_row(
            "SELECT coalesce(max(seq),0) FROM events WHERE entity_id=? AND workspace_id=?",
            params![id, self.ctx.workspace()?],
            |r| r.get(0),
        )?;
        // A literal prefix range, from ':' to the next character. Never open a
        // credential or return a vault revision, even for a same-tick replacement.
        let mut names =
            self.db.prepare_cached("SELECT name FROM secrets WHERE name>=?1 AND name<?2 ORDER BY name")?;
        let mut versions = Vec::new();
        let bounds = [format!("{kind}:{id}:"), format!("{kind}:{id};")];
        for name in names.query_map(bounds, |r| r.get::<_, String>(0))? {
            let name = name?;
            let version = self.ctx.k.vault().revision_in(self.db, &name)?;
            versions.push((name, version));
        }
        Ok(crate::content_hash(&json!([kind, self.scope, seq, record, versions])))
    }

    pub(crate) fn connection(&self, row: &Connection) -> Result<String> {
        self.revision("connection", &row.id, json!(row))
    }

    pub(crate) fn server(&self, row: &McpServer) -> Result<String> {
        // A new login, client or offer grant can leave the visible server,
        // tool names and updated_at completely unchanged.
        let installation: String = self.db.query_row(
            "SELECT json_array(event_epoch, oauth, client_id, offer_id, offer_grant, agreed, asking)
             FROM mcp_servers WHERE workspace_id=? AND id=?",
            params![row.workspace_id, row.id],
            |r| r.get(0),
        )?;
        self.revision("mcp", &row.id, json!([row, installation]))
    }

    pub(crate) fn require(ctx: &'a Ctx, db: &'a Db) -> Result<Self> {
        Self::current(ctx, db)?.ok_or_else(denied)
    }
}

impl Connection {
    pub(crate) fn check_removal(&self, ctx: &Ctx, db: &Db, review: Option<&str>) -> Result<()> {
        let current = Review::require(ctx, db)?;
        crate::mcp::restrictions::require_personal(db, &self.workspace_id)?;
        if self.state == ConnectionState::Removed {
            return Err(Error::not_found("connection", &self.id));
        }
        if let Some(seen) = review
            && seen != current.connection(self)?
        {
            return Err(Error::conflict("This connection changed during the check. Review it again."));
        }
        Ok(())
    }
}

impl McpServer {
    pub(crate) fn check_removal(&self, ctx: &Ctx, db: &Db, review: Option<&str>) -> Result<()> {
        let current = Review::require(ctx, db)?;
        self.ensure_policy()?;
        if let Some(seen) = review
            && seen != current.server(self)?
        {
            return Err(Error::conflict("The tool server changed. Open it again."));
        }
        Ok(())
    }
}
