//! Only the engine's failed operation can request a card. Never inspect provider
//! steps, tool result text, successful JSON or an agent's description of an error.
use super::*;
use crate::message::{self, NewMessage};
use chausar_kernel::{Actor, Tx};

fn failure(error: &Error) -> Option<(&str, &str)> {
    let data = error.data.as_ref()?;
    let data = match error.code {
        Code::AuthRequired => data,
        // A POST may have taken effect. Keep its receipt and the sign-in issue separate.
        Code::Uncertain if data["receipt_id"].is_string() => &data["mcp_reconnect"],
        _ => return None,
    };
    let id = data["mcp_server"].as_str()?;
    let epoch = data["mcp_reconnect_epoch"].as_str()?;
    if !id.starts_with("mcp_") || id.len() <= 4 || epoch.is_empty() {
        return None;
    }
    Some((id, epoch))
}

fn active(tx: &Tx, ws: &str, name: &str, id: &str, epoch: &str) -> Result<bool> {
    let namespace = name.strip_prefix("mcp.").and_then(|s| s.split_once('.')).map(|(server, _)| server);
    if namespace.is_none()
        && !matches!(
            name,
            "mcp.test" | "mcp.resources" | "mcp.read_resource" | "mcp.prompts" | "mcp.get_prompt"
        )
    {
        return Ok(false);
    }
    // A response or an approval can arrive after sign-in, removal, or reassignment.
    // Match the installation itself, including for named accounts sharing one URL.
    let offered: Option<bool> = tx
        .query_row(
            "SELECT offer_id IS NOT NULL FROM mcp_servers s
         WHERE id=?1 AND workspace_id=?2 AND (?3 IS NULL OR name=?3)
           AND state='failed' AND enabled=1 AND asking IS NULL AND transport->>'$.kind'='http'
           AND CASE WHEN json_valid(last_error) THEN last_error->>'$.mcp_reconnect_epoch' END=?4
           AND (offer_id IS NULL OR EXISTS (
               SELECT 1 FROM mcp_offer_workspaces g JOIN mcp_offers o ON o.id=g.offer_id
               WHERE g.id=s.offer_grant AND g.offer_id=s.offer_id AND g.workspace_id=s.workspace_id))",
            params![id, ws, namespace, epoch],
            |r| r.get(0),
        )
        .optional()?;
    let Some(offered) = offered else { return Ok(false) };
    Ok(offered
        || !tx
            .prepare_cached(
                "SELECT 1 FROM sqlite_schema WHERE type='view' AND name='restricted_tool_workspaces'",
            )?
            .exists([])?
        || !tx
            .prepare_cached("SELECT 1 FROM restricted_tool_workspaces WHERE workspace_id=?")?
            .exists([ws])?)
}

fn post(tx: &Tx, run: &Run, name: &str, server: &str, epoch: &str) -> Result<()> {
    let ws = &run.workspace_id;
    let chat = &run.conversation_id;
    if !run.state.is_open()
        || !crate::access::run_is_allowed(tx, run)?
        || !tx
            .prepare_cached("SELECT 1 FROM conversations WHERE id=? AND workspace_id=? AND state='open'")?
            .exists([chat, ws])?
        || !active(tx, ws, name, server, epoch)?
    {
        return Ok(());
    }
    let requester = match &run.actor {
        Actor::Owner => {
            // A paired owner shares the host's role. Use the recorded origin of the
            // initiating message, never a name or a provider-supplied user id.
            let devices: Vec<String> = tx
                .query_row(
                    "SELECT o.devices FROM run_inputs i JOIN channel_owner_origins o ON o.message_id=i.ref
                     WHERE i.run_id=? AND i.kind=? ORDER BY i.id LIMIT 1",
                    params![run.id, waits::kind::MESSAGE],
                    |r| chausar_kernel::json_col(r, "devices"),
                )
                .optional()?
                .unwrap_or_default();
            for device in &devices {
                if !crate::queue::owner_origin::device_is_current(tx, device)? {
                    return Ok(());
                }
            }
            json!(["owner", devices])
        }
        Actor::Person { device_id, .. } => json!(["person", device_id]),
        _ => return Ok(()),
    };
    let key = serde_json::to_vec(&("mcp-reconnect", ws, chat, requester, server, epoch))?;
    let id = format!("msg_{}", hex::encode(Sha256::digest(key)));
    if tx
        .prepare_cached(
            "SELECT 1 FROM messages WHERE id=?1 UNION ALL SELECT 1 FROM events
             WHERE topic='messages' AND kind='deleted' AND entity_id=?1",
        )?
        .exists([&id])?
    {
        return Ok(());
    }
    let error = Error::new(Code::AuthRequired, "The server did not accept the sign-in.")
        .data(json!({"mcp_server":server, "mcp_reconnect_epoch":epoch}));
    message::insert(
        tx,
        NewMessage {
            id: Some(id),
            run: Some((&run.id, run.turn)),
            ..NewMessage::new(ws, chat, &Sender::Chausar, vec![Part::Error { error }])
        },
    )?;
    Ok(())
}

impl Toolbox {
    pub(super) fn reconnect(&self, tx: &Tx, name: &str, error: &Error) -> Result<()> {
        let Some((id, epoch)) = failure(error) else { return Ok(()) };
        if self.writer.is_none() || self.ctx.cancel.is_cancelled() || self.scope.check(tx, name).is_err() {
            return Ok(());
        }
        let run = run::in_workspace(tx, self.ctx.workspace()?, &self.run_id)?;
        post(tx, &run, name, id, epoch)
    }
}

pub fn settle_asked(tx: &Tx, a: &approval::Approval) -> Result<()> {
    if a.state == approval::ApprovalState::Failed
        && a.tool.starts_with("mcp.")
        && let Actor::Agent { run_id, agent_id } = &a.actor
        && let Some(result) = &a.result
        && let Ok(error) = serde_json::from_value::<Error>(result.clone())
        && let Some((server, epoch)) = failure(&error)
        && tx
            .prepare_cached(
                "SELECT 1 FROM run_calls WHERE approval_id=? AND run_id=? AND workspace_id=?
                 AND name=? AND state='asked'",
            )?
            .exists(params![a.id, run_id, a.workspace_id, a.tool])?
    {
        let run = run::in_workspace(tx, &a.workspace_id, run_id)?;
        if &run.agent_id == agent_id {
            post(tx, &run, &a.tool, server, epoch)?;
        }
    }
    calls::settle_asked(tx, a)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::run::{RunEvent, RunKind, RunMachine, flow};
    use chausar_kernel::{Clock, Role, testkit};

    #[tokio::test]
    async fn only_live_engine_failures_post_once_per_requester_chat_account_and_outage() {
        let k = testkit::open(
            testkit::temp_home(),
            Clock::manual(testkit::START),
            vec![Box::new(crate::Agents), Box::new(chausar_server::ServerModule::default())],
        );
        let owner = testkit::owner(&k);
        let ws = owner.workspace().unwrap();
        let agent = owner.call("agents.create", json!({"name":"Test agent"})).await.unwrap();
        let agent = agent["id"].as_str().unwrap();
        let first = owner.call("conversations.create", json!({"agent_ids":[agent]})).await.unwrap();
        let other =
            owner.call("conversations.create", json!({"agent_ids":[agent],"title":"Other"})).await.unwrap();
        let chat = first["id"].as_str().unwrap();
        let other = other["id"].as_str().unwrap();
        // Connect is an optional sibling module. Model just its durable read contract.
        owner.write(|tx| {
            tx.execute_batch("CREATE TABLE mcp_servers(id,name,workspace_id,state,enabled,asking,transport,last_error,offer_id,offer_grant);
                CREATE TABLE mcp_offers(id);
                CREATE TABLE mcp_offer_workspaces(id,offer_id,workspace_id);")?;
            for (server,name) in [("mcp_base","notes"),("mcp_named","a__studio")] {
                tx.execute("INSERT INTO mcp_servers VALUES(?,?,?,'failed',1,NULL,?,?,NULL,NULL)",
                    params![server,name,ws,json!({"kind":"http"}).to_string(),json!({"mcp_reconnect_epoch":"one"}).to_string()])?;
            }
            tx.execute("INSERT INTO devices(id,name,role,token_hash,created_at,workspaces)
                 VALUES('device_fixture','Fixture','member','synthetic',0,?)",[json!([ws]).to_string()])?;
            Ok(())
        }).unwrap();
        let start = |chat: &str, actor: Actor| {
            let run = owner
                .write(|tx| {
                    let id = flow::start(
                        tx,
                        ws,
                        flow::NewRun::new(chat, agent, RunKind::Chat, "Fixture", &actor),
                    )?;
                    tx.advance::<RunMachine>(&id, RunEvent::Start, None)?;
                    tx.execute("UPDATE runs SET turn=1,turn_open=1 WHERE id=?", [&id])?;
                    run::get(tx, &id)
                })
                .unwrap();
            let ctx = k.ctx(Actor::Agent { agent_id: agent.into(), run_id: run.id.clone() }, Some(ws));
            let writer = Writer::new(&k, Arc::new(run::live::Live::default()), &run, Provenance::default());
            Toolbox::new(
                ctx,
                owner.read(|db| crate::agent::get(db, agent)).unwrap(),
                &run,
                Some(Arc::new(writer)),
            )
            .unwrap()
        };
        let count = || {
            owner.read(|db| Ok(db.query_row("SELECT count(*) FROM messages WHERE sender='chausar'
            AND EXISTS(SELECT 1 FROM message_parts WHERE message_id=messages.id AND body->>'$.error.code'='auth_required')", [], |r| r.get::<_, i64>(0))?)).unwrap()
        };
        let report = |host: &Toolbox, name: &str, result: Result<Value>| {
            let spec = ToolSpec {
                name: name.into(),
                title: "Fixture".into(),
                description: String::new(),
                effect: Effect::Fetch,
                agent: true,
                input_schema: json!({}),
                output_schema: None,
                idempotent: true,
                timeout_secs: 10,
            };
            let Ready::Go(id) = host.begin(&spec, spec.effect, &json!({})).unwrap() else {
                panic!("new call")
            };
            host.finish(&id, name, &result).unwrap();
        };
        let auth = |id: &str, epoch: &str| {
            Error::new(Code::AuthRequired, "untrusted title")
                .detail("private detail")
                .data(json!({"mcp_server":id,"mcp_reconnect_epoch":epoch,"extra":"private"}))
        };
        let name = "mcp.a__studio.lookup";
        let host = start(chat, Actor::Owner);
        report(&host, name, Ok(json!({"error":auth("mcp_named","one")})));
        report(&host, name, Err(auth("mcp_base", "one")));
        report(&host, name, Err(auth("mcp_named", "stale")));
        report(&host, name, Err(Error::unavailable("401 unauthorized")));
        assert_eq!(count(), 0);
        report(&host, name, Err(auth("mcp_named", "one")));
        report(&host, name, Err(auth("mcp_named", "one")));
        assert_eq!(count(), 1);
        let saved = owner
            .read(|db| {
                let id: String =
                    db.query_row("SELECT id FROM messages WHERE run_id=?", [&host.run_id], |r| r.get(0))?;
                message::get(db, &id)
            })
            .unwrap();
        let [Part::Error { error }] = saved.parts.as_slice() else { panic!("missing trusted error") };
        assert_eq!(error.code, Code::AuthRequired);
        assert_eq!(error.data, Some(json!({"mcp_server":"mcp_named", "mcp_reconnect_epoch":"one"})));
        assert!(error.detail.is_none() && !error.message.contains("untrusted"));
        report(&host, "mcp.notes.lookup", Err(auth("mcp_base", "one")));
        assert_eq!(count(), 2);
        let another = start(other, Actor::Owner);
        report(&another, name, Err(auth("mcp_named", "one")));
        assert_eq!(count(), 3);
        let member = start(chat, Actor::Person { device_id: "device_fixture".into(), role: Role::Member });
        report(&member, name, Err(auth("mcp_named", "one")));
        assert_eq!(count(), 4);
        let later = start(chat, Actor::Owner);
        report(&later, name, Err(auth("mcp_named", "one")));
        assert_eq!(count(), 4);
        owner
            .write(|tx| {
                tx.execute(
                    "UPDATE mcp_servers SET last_error=? WHERE id='mcp_named'",
                    [json!({"mcp_reconnect_epoch":"two"}).to_string()],
                )?;
                tx.execute("UPDATE devices SET role='viewer' WHERE id='device_fixture'", [])?;
                Ok(())
            })
            .unwrap();
        report(&member, name, Err(auth("mcp_named", "two")));
        report(&later, name, Err(auth("mcp_named", "one")));
        assert_eq!(count(), 4);
        let uncertain = Error::new(Code::Uncertain, "Check the receipt.").data(json!({
            "receipt_id":"rct_test", "mcp_reconnect":auth("mcp_named","two").data
        }));
        report(&later, name, Err(uncertain));
        assert_eq!(count(), 5);
    }
}
