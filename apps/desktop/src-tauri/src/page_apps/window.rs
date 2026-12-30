//! The native shell owns these decisions. The sandboxed report receives no commands.
use super::{Ability, FAILED, Grant, Registry, Session, UNAVAILABLE, WindowRequest, questions};
use serde_json::{Value, json};

pub(super) fn respond(
    registry: &Registry,
    session: &mut Session,
    grant: &mut Grant,
    request: WindowRequest,
    call: impl Fn(&str, &str, Value) -> Result<Value, &'static str>,
    notify: impl FnOnce(&str),
) -> Result<Value, &'static str> {
    let id = &grant.id;
    match &session.shown {
        Some(target) if target != &grant.input() => return Err(UNAVAILABLE),
        None if !matches!(request, WindowRequest::View) => return Err(UNAVAILABLE),
        _ => {}
    }
    let check = |grant: &Grant, render| {
        call(
            &grant.workspace,
            "dashboards.desktop_page",
            json!({ "target": grant.input(), "render": render }),
        )
    };
    let view = check(grant, matches!(request, WindowRequest::View))?;
    let available = view["ask_available"] == true;
    if session.shown.is_none() {
        session.shown = Some(grant.input());
    }
    match request {
        WindowRequest::Decide { ability, allow } => {
            if !available
                || grant.revision.is_some()
                || session.state(&grant.approved, ability) != "undecided"
            {
                return Err(FAILED);
            }
            if allow {
                grant.approved.insert(ability);
                registry.save(grant)?;
            } else {
                session.deferred.insert(ability);
            }
        }
        WindowRequest::Ask { question, request_id } => {
            if !available
                || !grant.approved.contains(&Ability::Ask)
                || request_id.len() != 32
                || !request_id.bytes().all(|c| c.is_ascii_hexdigit())
            {
                return Err(FAILED);
            }
            call(
                &grant.workspace,
                "dashboards.desktop_ask",
                json!({"target": grant.input(), "question": question, "key": format!("{id}:{request_id}")}),
            )
            .map_err(|_| FAILED)?;
        }
        WindowRequest::View | WindowRequest::Status => {}
    }
    let mut answer = Value::Null;
    let mut pending = false;
    let mut waiting = false;
    if available && grant.approved.contains(&Ability::Ask) {
        let result = call(
            &grant.workspace,
            "dashboards.desktop_question",
            json!({"target": grant.input(), "launcher": id}),
        )?;
        if !result.is_null() {
            check(grant, false)?;
            let current = registry.read(id)?;
            if current.input() != grant.input() || current.approved != grant.approved {
                return Err(UNAVAILABLE);
            }
            match result["state"].as_str() {
                Some("done") => {
                    answer = json!({"text": result["text"].as_str().unwrap_or_default()});
                    let first_seen = result["run_id"]
                        .as_str()
                        .is_some_and(|run| questions::claim_notice(registry, run).unwrap_or(false));
                    if first_seen && current.approved.contains(&Ability::Notify) {
                        let notice = if grant.hindi {
                            "आपके सवाल का जवाब तैयार है।"
                        } else {
                            "The answer to your question is ready."
                        };
                        notify(notice);
                    }
                }
                Some("stopped" | "failed" | "over_budget") => answer = json!({"failed": true}),
                Some("waiting" | "blocked") => {
                    pending = true;
                    waiting = true;
                }
                _ => pending = true,
            }
        }
    }
    let state = |ability| {
        if !available || (grant.revision.is_some() && !grant.approved.contains(&ability)) {
            "denied"
        } else {
            session.state(&grant.approved, ability)
        }
    };
    Ok(json!({
        "title": view["title"], "audience": view["audience"], "hindi": grant.hindi, "html": view["html"],
        "ask": state(Ability::Ask),
        "notify": state(Ability::Notify),
        "answer": answer, "pending": pending, "waiting": waiting, "recordsOmitted": view["records_omitted"]
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{cell::Cell, fs};

    #[test]
    fn original_and_reviewed_windows_gate_each_read_question_and_notice() {
        let root = std::env::temp_dir().join(format!("chausar-window-{}", std::process::id()));
        fs::create_dir(&root).unwrap();
        let registry = Registry(root.clone());
        let id = "pageapp_00000000000000000000000000000001";
        let mut grant: Grant = serde_json::from_value(json!({
            "id":id, "workspace":"ws", "target":{"id":"board","page":"first","version":1},
            "title":"Original","scope":"owner:first","hindi":true,"approved":[]
        }))
        .unwrap();
        registry.save(&grant).unwrap();
        let reads = Cell::new(0);
        let asks = Cell::new(0);
        let notices = Cell::new(0);
        let run = Cell::new(1);
        let call = |_: &str, op: &str, _: Value| match op {
            "dashboards.desktop_page" => Ok(json!({"ask_available":true,"title":"Latest"})),
            "dashboards.desktop_question" => {
                reads.set(reads.get() + 1);
                Ok(json!({"state":"done","text":"Private reply","run_id":format!("run_{:032}",run.get())}))
            }
            "dashboards.desktop_ask" => {
                asks.set(asks.get() + 1);
                Ok(Value::Null)
            }
            _ => panic!("unexpected call"),
        };
        let notice = |text: &str| {
            assert_eq!(text, "आपके सवाल का जवाब तैयार है।");
            notices.set(notices.get() + 1);
        };
        let open = |session: &mut Session, request| {
            respond(&registry, session, &mut registry.read(id).unwrap(), request, call, notice)
        };
        let ask = || WindowRequest::Ask { question: "Hello?".into(), request_id: "0".repeat(32) };
        let mut first = Session::default();
        assert!(open(&mut first, ask()).is_err());
        assert_eq!(open(&mut first, WindowRequest::View).unwrap()["ask"], "undecided");
        open(&mut first, WindowRequest::Decide { ability: Ability::Notify, allow: true }).unwrap();
        assert!(open(&mut first, ask()).is_err());
        grant = registry.read(id).unwrap();
        grant.revision = Some("reviewed".into());
        grant.target.version = 2;
        registry.save(&grant).unwrap();
        assert!(open(&mut first, WindowRequest::Status).is_err());
        let mut second = Session::default();
        let view = open(&mut second, WindowRequest::View).unwrap();
        assert_eq!(view["ask"], "denied");
        assert_eq!(view["notify"], "allowed");
        assert_eq!(view["title"], "Latest");
        assert!(open(&mut second, WindowRequest::Decide { ability: Ability::Ask, allow: true }).is_err());
        assert!(open(&mut second, ask()).is_err());
        assert_eq!((reads.get(), asks.get(), notices.get()), (0, 0, 0));

        grant.approved = [Ability::Ask].into();
        grant.revision = Some("questions".into());
        registry.save(&grant).unwrap();
        let mut third = Session::default();
        let view = open(&mut third, WindowRequest::View).unwrap();
        assert_eq!(view["answer"]["text"], "Private reply");
        open(&mut third, ask()).unwrap();
        assert_eq!((reads.get(), asks.get(), notices.get()), (2, 1, 0));
        grant.approved.insert(Ability::Notify);
        grant.revision = Some("both".into());
        registry.save(&grant).unwrap();
        assert!(open(&mut third, ask()).is_err());
        let mut fourth = Session::default();
        open(&mut fourth, WindowRequest::View).unwrap();
        assert_eq!(notices.get(), 0);
        run.set(2);
        open(&mut fourth, WindowRequest::Status).unwrap();
        open(&mut Session::default(), WindowRequest::View).unwrap();
        assert_eq!(notices.get(), 1);
        run.set(3);
        let revoke_during_read = |ws: &str, op: &str, input| {
            let result = call(ws, op, input);
            if op == "dashboards.desktop_question" {
                fs::remove_file(root.join(format!("{id}.json"))).unwrap();
            }
            result
        };
        assert!(
            respond(&registry, &mut fourth, &mut grant, WindowRequest::Status, revoke_during_read, notice)
                .is_err()
        );
        assert_eq!(notices.get(), 1);
        fs::remove_dir_all(root).unwrap();
    }
}
