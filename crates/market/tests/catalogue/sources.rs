//! Where packages come from: the shipped catalogue is whole and clean, folders count, nothing is
//! fetched from an address the owner did not add, and a shared file comes back as it left.

use super::common::*;
use chausar_market::catalog::{package, shipped};
use serde_json::json;
use std::path::Path;

#[test]
fn the_built_in_list_matches_the_catalogue_folder_and_every_package_reads() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../catalog");
    let mut on_disk = vec![];
    fn walk(base: &Path, d: &Path, out: &mut Vec<String>) {
        for e in std::fs::read_dir(d).unwrap().flatten() {
            let p = e.path();
            if e.file_name().to_string_lossy().starts_with('.') {
                continue;
            }
            if p.is_dir() {
                walk(base, &p, out);
            } else {
                out.push(p.strip_prefix(base).unwrap().to_string_lossy().to_string());
            }
        }
    }
    walk(&root, &root, &mut on_disk);
    on_disk.sort();
    let listed: Vec<String> = shipped::FILES.iter().map(|(p, _)| p.to_string()).collect();
    assert_eq!(listed, on_disk, "regenerate crates/market/src/catalog/shipped.rs");
    let dirs: std::collections::BTreeSet<String> =
        on_disk.iter().map(|p| p.rsplit_once('/').unwrap().0.to_string()).collect();
    assert_eq!(shipped::packages().len(), dirs.len(), "a shipped package does not read");
    for p in shipped::packages() {
        assert_eq!(p.manifest.publisher.id, "chausar");
        assert!(package::compatible(&p.manifest), "{}", p.manifest.id);
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn nothing_shipped_has_findings_or_hidden_powers() {
    let d = Desk::new().await;
    let all = d.ok("market.search", json!({})).await;
    for it in all["items"].as_array().unwrap() {
        if it["source"]["id"] != "chausar"
            || !["agent", "skill", "workflow", "dashboard", "mcp"].contains(&it["kind"].as_str().unwrap())
        {
            continue;
        }
        let page = d.get(it["kind"].as_str().unwrap(), it["id"].as_str().unwrap(), None).await;
        assert!(page["blocked"].as_array().unwrap().is_empty(), "{}: {}", it["id"], page["blocked"]);
        assert!(page["findings"].as_array().unwrap().is_empty(), "{}: {}", it["id"], page["findings"]);
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn an_address_must_be_added_and_be_https() {
    let d = Desk::new().await;
    let e = d
        .c
        .call("market.source_add", json!({"kind": "address", "location": "http://example.invalid/packages"}))
        .await
        .unwrap_err();
    assert!(e.message.contains("https"), "{}", e.message);
    // Search never reaches out by itself: no sources, nothing but what ships and what is here.
    let found = d.ok("market.search", json!({})).await;
    assert!(found["problems"].as_array().unwrap().is_empty());
    assert!(found["items"].as_array().unwrap().iter().all(|i| i["source"]["id"] == "chausar"));
}

#[tokio::test(flavor = "multi_thread")]
async fn an_agent_shared_as_a_signed_file_comes_back_as_it_left() {
    let d = Desk::new().await;
    let me = d.ok("market.identity_make", json!({"name": "Tidy Books Co"})).await;
    let a = d.ok("agents.create", json!({"name": "Desk helper", "role": "Front desk", "instructions": "Greet people and take their name.", "tools": ["objects.query"]})).await;
    let out = d.ok("market.export", json!({"kind": "agent", "item": a["id"]})).await;
    assert_eq!(out["signed"], true);
    assert!(!out["text"].as_str().unwrap().contains("market:signing"));

    // Another Chausar brings it in and sees who made it and that it is unchanged.
    let other = Desk::new().await;
    let got = other.ok("market.import", json!({"text": out["text"]})).await;
    assert_eq!(got["source"], "imported");
    let page = other.get("agent", got["id"].as_str().unwrap(), Some("imported")).await;
    assert_eq!(page["identity"]["kind"], "signed", "{page:#}");
    assert_eq!(page["publisher"]["id"], me["publisher_id"]);
    assert!(page["blocked"].as_array().unwrap().is_empty(), "{}", page["blocked"]);
    let inst = other.install("agent", got["id"].as_str().unwrap(), Some("imported"), json!({})).await;
    let made = other.ok("agents.get", json!({"id": inst["items"][0]["id"]})).await;
    assert_eq!(made["instructions"], "Greet people and take their name.");
    assert_eq!(made["autonomy"], "prepare");
}

#[tokio::test(flavor = "multi_thread")]
async fn standalone_agent_packages_do_not_drop_skill_restrictions() {
    let d = Desk::new().await;
    let a = d.ok("agents.create", json!({"name": "Restricted", "skills":["@none"]})).await;
    let e = d.c.call("market.export", json!({"kind": "agent", "item": a["id"]})).await.unwrap_err();
    assert!(e.message.contains("skill restrictions"), "{e:?}");
    let bundle = d.ok("agents.export", json!({"ids":[a["id"]]})).await;
    assert_eq!(bundle["agents"][0]["skills"], json!(["@none"]));
}

#[tokio::test(flavor = "multi_thread")]
async fn standalone_agent_packages_do_not_silently_enable_backup_accounts() {
    let d = Desk::new().await;
    let a = d.ok("agents.create", json!({"name":"No backups","wait_for_ai":true})).await;
    let e = d.c.call("market.export", json!({"kind":"agent","item":a["id"]})).await.unwrap_err();
    assert!(e.message.contains("switching off"), "{e:?}");
    let bundle = d.ok("agents.export", json!({"ids":[a["id"]]})).await;
    assert_eq!(bundle["format"], "chausar.agents/3");
    assert_eq!(bundle["agents"][0]["agent"]["wait_for_ai"], true);
}

#[tokio::test(flavor = "multi_thread")]
async fn suggestions_only_pin_a_shipped_package_even_if_someone_installed_a_namesake() {
    let d = Desk::new().await;
    let (source, dir) = d.folder("Other").await;
    let name = "payment-reminder";
    write(&dir, super::common::shipped("skills", name), ("other", "Other Tools"), "4.1.0", None);
    let ask = json!({"kind":"skill","id":name});
    let detail = d.get("skill", name, Some("chausar")).await;
    let offer = d.ok("market.suggest", ask.clone()).await;
    assert_eq!(offer["reference"], format!("skill/{name}@chausar~{}", detail["content"].as_str().unwrap()));
    assert_eq!(offer["installed"], false);
    assert_eq!(offer["another_source_installed"], false);
    assert_eq!(d.ok("market.installed", json!({"kind":"skill"})).await["items"], json!([]));
    for bad in [
        json!({"kind":"skill","id":name,"source":source}),
        json!({"kind":"skill","id":"not-shipped"}),
        json!({"kind":"agent","id":"bookkeeper"}),
        json!({"kind":"mcp","id":"fetch","url":"http://localhost/"}),
        json!({"kind":"workflow","id":name}),
    ] {
        assert!(d.c.call("market.suggest", bad).await.is_err());
    }
    d.install("skill", name, Some(&source), json!({})).await;
    let after = d.ok("market.suggest", ask).await;
    assert_eq!(after["reference"], offer["reference"]);
    assert_eq!(after["installed"], false);
    assert_eq!(after["another_source_installed"], true);
    d.ok("market.source_remove", json!({"id":source})).await;
    let removed = d.ok("market.suggest", json!({"kind":"skill","id":name})).await;
    assert_eq!(removed, after);
    assert!(d.get("skill", name, Some("chausar")).await["installed"].is_null());
    for (kind, id) in [("workflow", "friday-money-note"), ("mcp", "fetch"), ("dashboard", "lead-sources")] {
        let x = d.ok("market.suggest", json!({"kind":kind,"id":id})).await;
        let built = d.get(kind, id, Some("chausar")).await;
        assert_eq!(x["reference"], format!("{kind}/{id}@chausar~{}", built["content"].as_str().unwrap()));
    }
}
