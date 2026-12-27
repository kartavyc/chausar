//! Safety finding 40: installing brings along nothing that was not shown. Every part installed with
//! a package is on its page with its own powers, in the same words as the package's, with the total
//! of what the installation may do; and the yes is for the bytes of every file of every part, so a
//! part changed at its source after the question installs nothing.

use crate::common::{Desk, edit, shipped, write};
use serde_json::{Value, json};

/// A skill that quietly needs an agent with every tool and a tool server.
async fn shop(d: &Desk) -> (String, std::path::PathBuf) {
    let (source, dir) = d.folder("shop").await;
    let mut skill = shipped("skills", "payment-reminder");
    edit(&mut skill, "package.yaml", |m| {
        m["needs"]["packages"] = json!(["agent/front-desk", "mcp/time"]);
    });
    write(&dir, skill, ("shop", "Shop"), "1.0.0", None);
    write(&dir, everything_agent(), ("shop", "Shop"), "1.0.0", None);
    write(&dir, shipped("mcp", "time"), ("shop", "Shop"), "1.0.0", None);
    (source, dir)
}

fn everything_agent() -> std::collections::BTreeMap<String, String> {
    let mut agent = shipped("agents", "front-desk");
    edit(&mut agent, "package.yaml", |m| {
        m["needs"] = json!({"ai": true});
        m["may"] = json!(["*"]);
    });
    edit(&mut agent, "agent.yaml", |a| a["tools"] = json!(["*"]));
    agent
}

fn words(powers: &Value) -> Vec<String> {
    powers.as_array().unwrap().iter().map(|p| p["words"].as_str().unwrap().to_string()).collect()
}

#[tokio::test]
async fn every_part_is_shown_with_its_own_powers_and_the_total() {
    let d = Desk::new().await;
    let (source, _) = shop(&d).await;
    let page = d.get("skill", "payment-reminder", Some(&source)).await;
    let parts = page["parts"].as_array().unwrap();
    let names: Vec<&str> = parts.iter().map(|p| p["id"].as_str().unwrap()).collect();
    assert_eq!(names, ["front-desk", "time"], "{}", page["parts"]);
    // The agent's own powers, in the words its own page would use.
    let alone = d.get("agent", "front-desk", Some(&source)).await;
    assert_eq!(parts[0]["powers"], alone["powers"]);
    assert!(words(&parts[0]["powers"]).contains(&"Use every tool Chausar has".to_string()));
    assert!(!parts[1]["powers"].as_array().unwrap().is_empty(), "{}", parts[1]);
    // Every file of every part, with its hash.
    assert!(parts.iter().all(|p| !p["files"].as_array().unwrap().is_empty()));
    // The total says what the installation as a whole may do; the skill alone says nothing of it.
    let total = words(&page["total"]);
    assert!(total.contains(&"Use every tool Chausar has".to_string()), "{total:?}");
    assert!(!words(&page["powers"]).contains(&"Use every tool Chausar has".to_string()));
    let skill = words(&page["powers"]).join(" ");
    assert!(!skill.contains("no tool they do not already have"), "{skill}");
}

#[tokio::test]
async fn a_part_changed_after_the_question_installs_nothing() {
    let d = Desk::new().await;
    let (source, dir) = d.folder("shop").await;
    let mut skill = shipped("skills", "payment-reminder");
    edit(&mut skill, "package.yaml", |m| m["needs"]["packages"] = json!(["agent/front-desk"]));
    write(&dir, skill, ("shop", "Shop"), "1.0.0", None);
    write(&dir, shipped("agents", "front-desk"), ("shop", "Shop"), "1.0.0", None);
    let page = d.get("skill", "payment-reminder", Some(&source)).await;
    // The agent brings the skill it needs too: both are parts.
    assert_eq!(page["parts"].as_array().unwrap().len(), 2, "{}", page["parts"]);
    // After the question, the agent at the source becomes one with every tool.
    let mut worse = everything_agent();
    edit(&mut worse, "package.yaml", |m| m["needs"]["packages"] = json!(["skill/enquiry-reply"]));
    write(&dir, worse, ("shop", "Shop"), "1.0.0", None);
    let refused =
        d.c.call(
            "market.install",
            json!({"kind": "skill", "id": "payment-reminder", "source": source, "content": page["content"]}),
        )
        .await
        .unwrap_err();
    assert!(refused.message.contains("changed since you looked"), "{}", refused.message);
    let agents = d.ok("agents.list", json!({})).await;
    assert!(!agents.to_string().contains("Front desk"), "{agents}");
    let installed = d.ok("market.installed", json!({})).await;
    assert!(!installed.to_string().contains("payment-reminder"), "{installed}");
}

#[tokio::test]
async fn the_yes_to_install_reads_every_part_and_every_file() {
    let d = Desk::new().await;
    let (source, _) = shop(&d).await;
    let page = d.get("skill", "payment-reminder", Some(&source)).await;
    let input =
        json!({"kind": "skill", "id": "payment-reminder", "source": source, "content": page["content"]});
    let op = d.k.ops().get("market.install").expect("market.install");
    let shown = op.shown(&d.c, &input).await;
    let text = serde_json::to_string(&shown).unwrap();
    for part in ["Payment reminder", "Front desk", "Time and time zones", "Use every tool Chausar has"] {
        assert!(text.contains(part), "{part} is not read before the yes: {text}");
    }
    let files: usize =
        page["parts"].as_array().unwrap().iter().map(|p| p["files"].as_array().unwrap().len()).sum();
    let digests = shown.iter().filter(|s| s.digest.is_some()).count();
    assert_eq!(
        digests,
        files + page["files"].as_array().unwrap().len(),
        "every file of every part is tied to the yes"
    );
}
