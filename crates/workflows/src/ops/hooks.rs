//! Web addresses of workflows, saved web secrets, and calls out.

use crate::def::{Kind, TriggerConfig};
use crate::hooks::{self, Hook};
use crate::http::{self, WebCall, WebSecret, WebSecretSave};
use crate::{hands, library, trigger};
use chausar_kernel::{
    Code, Ctx, DONE, Effect, Empty, Error, NewEvent, Op, Result, Setup, rusqlite::OptionalExtension,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
#[serde(default)]
pub struct HooksQuery {
    pub workflow_id: Option<String>,
}
#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct HookOf {
    pub workflow_id: String,
    /// The Start step.
    pub node_id: String,
    /// The workflow revision reviewed by the owner. Required when replacing a secret.
    #[serde(default)]
    pub revision: Option<u32>,
    /// Make a new secret. The old one stops working at once.
    #[serde(default)]
    pub renew: bool,
    /// Use the secret the other service gave you.
    #[serde(default)]
    pub secret: Option<String>,
}
#[derive(Serialize, JsonSchema)]
pub struct HookSecret {
    pub id: String,
    pub path: String,
    /// Present once, only when Chausar generated the secret.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub secret: Option<String>,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct ByName {
    pub name: String,
}

/// Setup and replacement share the writer with edits, publication and incoming deliveries.
fn setup(ctx: &Ctx, i: HookOf) -> Result<HookSecret> {
    if !hands::is_owner(&ctx.actor) {
        return Err(Error::new(Code::Denied, "Only the owner can set up a webhook secret."));
    }
    let ws = ctx.workspace()?.to_string();
    ctx.write(|tx| {
        let w = library::get(tx, &ws, &i.workflow_id)?;
        let changed = || Error::conflict("Open the latest workflow before changing its secret.");
        if i.revision.is_some_and(|r| r != w.revision) || (i.renew && i.revision.is_none()) {
            return Err(changed());
        }
        let def = library::definition(tx, &w.id, w.version)?;
        let node = def
            .node(&i.node_id)
            .filter(|n| n.kind == Kind::Trigger)
            .ok_or_else(|| Error::not_found("step", &i.node_id))?;
        let config =
            node.config::<TriggerConfig>().ok().filter(|c| matches!(c, TriggerConfig::Webhook { .. }));
        let Some(config) = config else {
            return Err(Error::invalid("This start is not a web address.")
                .recovery("Set it to start from a web address first."));
        };
        let have: Option<String> = tx
            .query_row(
                "SELECT id FROM workflow_triggers WHERE workflow_id=? AND node_id=?",
                [&w.id, &i.node_id],
                |r| r.get(0),
            )
            .optional()?;
        // What runs now is left alone; publishing brings changed settings to it.
        let id = match have {
            Some(id) => id,
            None => trigger::put(tx, &w, &i.node_id, &config)?,
        };
        match (hooks::configured(tx, &id)?, i.renew) {
            (true, false) => {
                return Err(Error::conflict("This secret was already shown.")
                    .recovery("If you lost it, replace it and update the sending app."));
            }
            (false, true) => return Err(changed()),
            _ => {}
        }
        let secret = hooks::rotate(&ctx.k, tx, &id, i.secret.as_deref())?;
        // Two confirmations of the same revision must never invalidate each other's result,
        // even if they arrive in the same millisecond. Only metadata crosses the event feed.
        tx.execute("UPDATE workflows SET revision=revision+1 WHERE id=?", [&w.id])?;
        tx.emit(NewEvent::new(
            &ws,
            "workflows",
            "updated",
            &w.id,
            serde_json::json!({"version": w.version}),
        ))?;
        Ok(HookSecret { path: format!("/hooks/{id}"), id, secret: secret.map(|s| s.expose().to_string()) })
    })
}

pub fn register(s: &mut Setup) {
    let o = &mut s.ops;
    o.add(
        Op::read("workflows.hooks", "List web addresses that start workflows"),
        |c: Ctx, i: HooksQuery| async move {
            let ws = c.workspace()?.to_string();
            c.read(|db| hooks::list(db, &ws, i.workflow_id.as_deref())) as Result<Vec<Hook>>
        },
    );
    o.add(
        Op::new(Effect::Admin, "workflows.hook_secret", "Set up or replace a webhook secret")
            .describe("Owner only. A generated secret is returned once. To replace it, send renew and the reviewed workflow revision.")
            .ui_only()
            .shows(|_| vec![]),
        |c: Ctx, i: HookOf| async move { setup(&c, i) },
    );
    o.add(
        Op::new(Effect::Fetch, "workflows.http", "Call a web address").describe("One HTTP call. Reading an address that Chausar has seen is free. An address that was made up and can carry data, headers or content of your own, and POST, PUT, PATCH and DELETE send something out and need permission. Addresses on the owner's own network are refused. Give `key` to make a repeat harmless.").facts_in(crate::address::facts).shows_or(super::yes::web).timeout(90),
        |c: Ctx, i: WebCall| async move { http::call(c, i).await },
    );
    o.add(
        Op::read("workflows.web_secrets", "List saved web secrets")
            .describe("Names and hosts only. Use a name in the `secrets` of a web call."),
        |c: Ctx, _: Empty| async move {
            let ws = c.workspace()?.to_string();
            c.read(|db| http::secrets(db, &ws)) as Result<Vec<WebSecret>>
        },
    );
    o.add(
        Op::new(Effect::Admin, "workflows.web_secret_save", "Save a web secret")
            .describe(
                "Keeps a header value, such as a token, in the vault. It is only ever sent to its own host.",
            )
            .ui_only(),
        |c: Ctx, i: WebSecretSave| async move { http::save_secret(&c, i) },
    );
    o.add(
        Op::new(Effect::Admin, "workflows.web_secret_remove", "Remove a web secret").ui_only(),
        |c: Ctx, i: ByName| async move {
            http::remove_secret(&c, &i.name)?;
            Ok(DONE)
        },
    );
}
