//! The record types whose mailboxes installed playbooks send from (`from: {whose: {type, id}}`),
//! so the Connections page can offer them when the owner says whose mailbox one is.

use crate::{load, report::Report, store};
use chausar_kernel::{Ctx, Op, Setup};
use serde_json::{Value, json};
use std::collections::BTreeMap;

/// Every `whose.type` named anywhere in a workflow step's configuration.
fn named(v: &Value, out: &mut Vec<String>) {
    match v {
        Value::Object(m) => {
            if let Some(t) = m.get("whose").and_then(|w| w.get("type")).and_then(Value::as_str) {
                out.push(t.to_string());
            }
            m.values().for_each(|x| named(x, out));
        }
        Value::Array(a) => a.iter().for_each(|x| named(x, out)),
        _ => {}
    }
}

pub fn register(s: &mut Setup) {
    s.ops.add(
        Op::read("playbooks.client_types", "Client record types")
            .describe("The record types installed playbooks send messages for from that client's own mailbox, each with its title: the kinds of record a connection can be marked as belonging to. Removed installations are left out."),
        |c: Ctx, _i: Value| async move {
            let ws = c.workspace()?.to_string();
            let list = c.read(|db| store::list(db, &ws, Some("playbook")))?;
            let mut types: BTreeMap<String, String> = BTreeMap::new();
            for x in list.into_iter().filter(|x| x.state != "removed" && x.state != "removing") {
                let Some(pb) = load::load(&x.files, &mut Report::default()) else { continue };
                let mut out = vec![];
                for w in &pb.workflows {
                    w.definition.nodes.iter().for_each(|n| named(&n.config, &mut out));
                }
                for t in out {
                    if let Some(ty) = pb.objects.types.iter().find(|ty| ty.name == t) {
                        types.entry(t).or_insert_with(|| ty.title.clone());
                    }
                }
            }
            Ok(json!({"types": types.into_iter().map(|(t, title)| json!({"type": t, "title": title})).collect::<Vec<_>>()}))
        },
    );
}
