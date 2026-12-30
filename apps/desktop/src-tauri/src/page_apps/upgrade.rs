//! Called under ACCESS for both review and save. The engine reconstructs both
//! versions and checks the current session. Only this shell writes the grant.
use super::{Ability, Registry, Target, UNAVAILABLE};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

#[derive(Deserialize)]
struct View {
    title: String,
    scope: String,
    ask_available: bool,
    audience: Option<Audience>,
    upgrade: Comparison,
}

#[derive(Deserialize, Serialize)]
struct Audience {
    agent: String,
    chat: String,
    group: bool,
}

#[derive(Deserialize)]
struct Comparison {
    from: u32,
    keep_ask: bool,
    keep_notify: bool,
    seen: String,
    revision: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Choices {
    seen: String,
    ask: bool,
    notify: bool,
}

pub(super) fn review(
    registry: &Registry,
    workspace: &str,
    target: &Target,
    id: &str,
    choices: Option<&Choices>,
    check: impl FnOnce(Value) -> Result<Value, &'static str>,
) -> Result<Value, &'static str> {
    let mut grant = registry.read_in(id, Some(workspace), Some(target))?;
    let before = json!(grant);
    let view = check(json!({"target":target, "render":false, "review_launcher":id}))?;
    let view: View = serde_json::from_value(view).map_err(|_| UNAVAILABLE)?;
    let comparison = view.upgrade;
    if grant.target.version != comparison.from
        || comparison.from > target.version
        || comparison.seen.is_empty()
        || comparison.revision.is_empty()
        || json!(registry.read(id)?) != before
    {
        return Err(UNAVAILABLE);
    }
    let Some(choice) = choices else {
        // Neither the native scope nor shortcut details leave the shell.
        return Ok(json!({
            "title": view.title, "from": comparison.from, "seen": comparison.seen,
            "ask": comparison.keep_ask, "notify": comparison.keep_notify,
            "available": view.ask_available, "audience": view.audience
        }));
    };
    if choice.seen != comparison.seen || (!view.ask_available && (choice.ask || choice.notify)) {
        return Err(UNAVAILABLE);
    }
    // Keep the original shortcut name and removal proof. The window uses the
    // current page title returned by the engine.
    grant.target = target.clone();
    grant.scope = view.scope;
    if choice.ask && !comparison.keep_ask {
        grant.ask_epoch = Some(comparison.revision.clone());
    }
    grant.revision = Some(comparison.revision);
    grant.approved.clear();
    if choice.ask {
        grant.approved.insert(Ability::Ask);
    }
    if choice.notify {
        grant.approved.insert(Ability::Notify);
    }
    registry.save(&grant)?;
    Ok(Value::Null)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::page_apps::{Grant, Management, Platform};
    use std::fs;

    const ID: &str = "pageapp_00000000000000000000000000000001";

    #[test]
    fn upgrade_is_in_place_and_requires_fresh_separate_decisions() {
        let root = std::env::temp_dir().join(format!("chausar-upgrade-{}", std::process::id()));
        fs::create_dir(&root).unwrap();
        let registry = Registry(root.join("pages"));
        let mut grant: Grant = serde_json::from_value(json!({
            "id":ID, "workspace":"ws", "target":{"id":"board","page":"first","version":1},
            "title":"Original","scope":"owner:first","hindi":true,"approved":["ask"]
        }))
        .unwrap();
        let folder = root.join("shortcuts");
        grant.shortcut =
            Some(Platform::Linux.write(&folder, &root.join("Chausar"), ID, &grant.title).unwrap());
        registry.save(&grant).unwrap();
        let target = Target { version: 2, ..grant.target.clone() };
        let check = |input: Value| {
            assert_eq!(input, json!({"target":target,"render":false,"review_launcher":ID}));
            Ok(json!({
                "title":"Changed", "scope":"owner:next", "ask_available":true,
                "upgrade":{"from":1,"keep_ask":true,"keep_notify":false,"seen":"fresh","revision":"consent_1"}
            }))
        };
        let inspect = review(&registry, "ws", &target, ID, None, check).unwrap();
        assert_eq!(inspect["ask"], true);
        assert_eq!(inspect["notify"], false);
        assert!(inspect.get("scope").is_none());
        assert_eq!(json!(registry.read(ID).unwrap()), json!(grant));
        for choices in [
            json!({"seen":"fresh","ask":true}),
            json!({"seen":"fresh","notify":true}),
            json!({"seen":"fresh","ask":false,"notify":false,"send":true}),
        ] {
            assert!(
                serde_json::from_value::<Management>(
                    json!({"kind":"update","id":ID,"workspace":"ws","target":target,"choices":choices})
                )
                .is_err()
            );
        }
        let mut choices = Choices { seen: "stale".into(), ask: false, notify: true };
        assert!(review(&registry, "ws", &target, ID, Some(&choices), check).is_err());
        choices.seen = "fresh".into();
        assert!(review(&registry, "other", &target, ID, Some(&choices), check).is_err());
        assert!(
            review(&registry, "ws", &target, ID, Some(&choices), |input| {
                let mut result = check(input)?;
                result["ask_available"] = json!(false);
                Ok(result)
            })
            .is_err()
        );
        assert_eq!(json!(registry.read(ID).unwrap()), json!(grant));
        review(&registry, "ws", &target, ID, Some(&choices), check).unwrap();
        assert!(review(&registry, "ws", &target, ID, Some(&choices), check).is_err());
        let reopened = Registry(root.join("pages"));
        let updated = reopened.read(ID).unwrap();
        assert_eq!(updated.title, "Original");
        assert_eq!(updated.target.version, 2);
        assert_eq!(updated.scope, "owner:next");
        assert_eq!(updated.revision.as_deref(), Some("consent_1"));
        assert!(!updated.approved.contains(&Ability::Ask));
        assert!(updated.approved.contains(&Ability::Notify));
        // A fresh yes rotates the question scope. Later changing just notifications
        // must leave a question that is still allowed in that same scope.
        for (revision, keep_ask, notify) in [("second", false, true), ("third", true, false)] {
            let decisions = Choices { seen: revision.into(), ask: true, notify };
            review(&reopened, "ws", &target, ID, Some(&decisions), |_| {
                Ok(json!({
                    "title":"Changed","scope":"owner:next","ask_available":true,
                    "upgrade":{"from":2,"keep_ask":keep_ask,"keep_notify":true,"seen":revision,"revision":revision}
                }))
            }).unwrap();
            let saved = reopened.read(ID).unwrap();
            assert_eq!(saved.ask_epoch.as_deref(), Some("second"));
            assert_eq!(saved.revision.as_deref(), Some(revision));
            assert!(saved.approved.contains(&Ability::Ask));
            assert_eq!(saved.approved.contains(&Ability::Notify), notify);
        }
        let updated = reopened.read(ID).unwrap();
        assert!(reopened.revoke(&updated, "owner", true, Platform::Linux, &folder, None).unwrap());
        assert!(review(&registry, "ws", &target, ID, Some(&choices), |_| panic!("revoked")).is_err());
        assert_eq!(fs::read_dir(folder).unwrap().count(), 0);
        fs::remove_dir_all(root).unwrap();
    }
}
