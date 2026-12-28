//! A local mailbox alias belongs to one live message start and one named agent.
use super::{Trigger, TriggerConfig, Workflow};
use crate::def::{AgentConfig, Kind};
use crate::graph::Plan;
use chausar_kernel::address::{Address, BotMail, domain};
use chausar_kernel::rusqlite::{OptionalExtension, params};
use chausar_kernel::{Code, Error, Event, Kernel, Result, Tx};
use serde_json::Value;
use std::collections::BTreeSet;

pub(crate) fn configured(t: &Trigger) -> bool {
    matches!(t.config, TriggerConfig::Message { bot_address: Some(_), .. })
}

fn exact(s: &str) -> bool {
    !crate::expr::is_template(s)
        && Address::parse(s, Some("email")).is_ok_and(|a| a.text().eq_ignore_ascii_case(s))
}

/// An empty or null local binding (including after import) must never mean all mail.
pub(crate) fn check(plan: &Plan, i: usize, agents: Option<&BTreeSet<String>>) -> Result<()> {
    let config = &plan.node(i).config;
    let Some(address) = config.get("bot_address") else { return Ok(()) };
    let field = |key: &str| config.get(key).and_then(Value::as_str).unwrap_or_default();
    let sender = field("sender").trim();
    let valid_sender = sender
        .strip_prefix('@')
        .map_or_else(|| exact(sender), |host| domain(host).is_ok_and(|d| d.eq_ignore_ascii_case(host)));
    if !address.as_str().is_some_and(exact)
        || !valid_sender
        || !config.get("mailbox").is_some_and(Value::is_object)
        || !matches!(field("channel"), "" | "any_email" | "gmail" | "mail" | "outlook")
    {
        return Err(Error::invalid("This agent email rule is incomplete.").recovery(
            "Choose a mailbox, enter the exact agent address and give a sender address or @domain.",
        ));
    }

    let mut steps = plan.edges_out(i);
    let agent = steps.next().filter(|(port, _)| *port == crate::def::OUT).map(|(_, j)| plan.node(j));
    let id = agent
        .filter(|n| n.kind == Kind::Agent && !n.paused)
        .and_then(|n| n.config::<AgentConfig>().ok())
        .and_then(|a| a.agent_id);
    if steps.next().is_some()
        || plan.def.nodes.iter().filter(|n| n.kind == Kind::Agent).count() != 1
        || id.as_deref().is_none_or(|a| {
            a.trim().is_empty() || crate::expr::is_template(a) || !agents.is_some_and(|all| all.contains(a))
        })
    {
        return Err(Error::invalid("Mail to this address needs one named agent.")
            .recovery("Connect this start to one active agent step and choose its agent."));
    }
    Ok(())
}

/// Run after installation in the same writer transaction. The binding and event
/// boundary are private to the installed trigger, never taken from the draft.
pub(crate) fn pin(k: &Kernel, tx: &Tx, w: &Workflow) -> Result<()> {
    let unavailable = || {
        Error::new(Code::NotAllowedNow, "This mailbox cannot verify senders for agent mail.")
            .recovery("Choose a mailbox with independent sender verification or remove the agent address.")
    };
    let proof = k.ext::<BotMail>().ok_or_else(unavailable)?;
    for t in super::of_workflow(tx, &w.id)? {
        let TriggerConfig::Message { bot_address: Some(address), mailbox: Some(a), .. } = t.config else {
            continue;
        };
        let binding = (proof.binding)(k, tx, &w.workspace_id, &a.connection_id, &a.account_id)?
            .ok_or_else(unavailable)?;
        let claimed: bool = tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM workflow_triggers WHERE workspace_id=? AND enabled=1 AND topic='inbox'
             AND id<>? AND json_extract(config,'$.mailbox.connection_id')=?
             AND json_extract(config,'$.mailbox.account_id')=?
             AND json_extract(config,'$.bot_address')=? COLLATE NOCASE)",
            params![w.workspace_id, t.id, a.connection_id, a.account_id, address], |r| r.get(0))?;
        if claimed {
            return Err(Error::conflict("This address already starts another workflow on this mailbox.")
                .recovery("Pause the other workflow or choose a different address."));
        }
        tx.execute(
            "UPDATE workflow_triggers SET config=json_set(config,'$._mail_binding',?,
            '$._mail_after',(SELECT coalesce(max(seq),0) FROM events)) WHERE id=?",
            params![binding, t.id],
        )?;
    }
    Ok(())
}

pub(super) fn accepts(k: &Kernel, tx: &Tx, t: &Trigger, e: &Event) -> Result<bool> {
    let TriggerConfig::Message { bot_address: Some(address), mailbox: Some(a), sender: Some(_), .. } =
        &t.config
    else {
        return Ok(false);
    };
    let Some(proof) = k.ext::<BotMail>() else { return Ok(false) };
    let Some(binding) = (proof.binding)(k, tx, &t.workspace_id, &a.connection_id, &a.account_id)? else {
        return Ok(false);
    };
    let current = tx
        .query_row(
            "SELECT 1 FROM workflow_triggers WHERE id=? AND workspace_id=? AND enabled=1
          AND json_extract(config,'$._mail_binding')=? AND json_extract(config,'$._mail_after')<?",
            params![t.id, t.workspace_id, binding, e.seq],
            |_| Ok(()),
        )
        .optional()?
        .is_some();
    if !current {
        return Ok(false);
    }
    match (proof.accepts)(k, tx, e, address, &binding) {
        Err(err) if err.code == Code::NotFound => Ok(false),
        other => other,
    }
}
