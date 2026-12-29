//! Install, use, update, go back and remove, for each kind made from files, from a folder the
//! owner added. The MCP server is the connect module's small test server, so nothing is fetched.

use super::common::*;
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::path::Path;

const ME: (&str, &str) = ("tidy-tools", "Tidy Tools");
const KEY: [u8; 32] = [9; 32];

/// Write 1.0.0, install it, write 1.1.0 from `change`, update, roll back, remove.
async fn round(
    d: &Desk,
    kind: &str,
    files: BTreeMap<String, String>,
    change: impl FnOnce(&mut BTreeMap<String, String>),
) -> (Value, Value, Value) {
    let (src, dir) = d.folder(&format!("{kind}-source")).await;
    let id: Value = serde_norway::from_str(&files["package.yaml"]).unwrap();
    let id = id["id"].as_str().unwrap().to_string();
    let old = write(&dir, files.clone(), ME, "1.0.0", Some(KEY));
    let inst = d.install(kind, &id, Some(&src), json!({})).await;
    let iid = inst["installation"].as_str().unwrap().to_string();
    let mut next = files;
    change(&mut next);
    edit(
        &mut next,
        "package.yaml",
        |m| m["changes"] = json!([{"version": "1.1.0", "text": "Clearer words."}, {"version": "1.0.0", "text": "First version."}]),
    );
    std::fs::remove_dir_all(old).unwrap();
    write(&dir, next, ME, "1.1.0", Some(KEY));
    let page = d.get(kind, &id, Some(&src)).await;
    assert_eq!(page["update"], "1.1.0", "{kind}");
    let content = page["update_changes"]["content"].clone();
    changed_text_is_asked(d, "market.update", json!({"installation": iid, "content": content})).await;
    let up = d
        .ok("market.update", json!({"installation": iid, "content": page["update_changes"]["content"]}))
        .await;
    assert_eq!(up["version"], "1.1.0");
    changed_text_is_asked(d, "market.rollback", json!({"installation": iid})).await;
    let back = d.ok("market.rollback", json!({"installation": iid})).await;
    assert_eq!(back["version"], "1.0.0");
    (inst, up, back)
}

/// Asked by somebody else, the question carries every text that changes whole, before and after, as
/// its author's words (safety finding 77, for a package of one part).
async fn changed_text_is_asked(d: &Desk, op: &str, input: Value) {
    let actor = chausar_kernel::Actor::Agent { agent_id: "agt_x".into(), run_id: "run_x".into() };
    let e = d.k.ctx(actor, d.c.workspace().ok()).call(op, input).await.unwrap_err();
    let id = e.data.as_ref().unwrap()["approval_id"].as_str().unwrap().to_string();
    let asked = d.k.db().read(|db| chausar_kernel::approval::get(db, &id)).unwrap();
    let changed: Vec<_> = asked.facts.shown.iter().filter(|s| s.written && s.before.is_some()).collect();
    assert!(!changed.is_empty(), "{op}: {:#?}", asked.facts.shown);
    assert!(
        changed.iter().any(|s| s.before.as_deref() != Some(s.text.as_str()) && s.text.len() > 20),
        "{op}"
    );
    d.ok("approvals.answer", json!({"id": id, "seen": asked.facts.bound, "approve": false})).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_skill_updates_and_goes_back() {
    let d = Desk::new().await;
    let (inst, _, _) = round(&d, "skill", shipped("skills", "weekly-summary"), |f| {
        f.insert(
            "SKILL.md".into(),
            f["SKILL.md"].replace("Write it to fit on one screen.", "Write it to fit on half a screen."),
        );
    })
    .await;
    let read = d.ok("skills.read", json!({"name": "weekly-summary"})).await;
    assert!(read.to_string().contains("fit on one screen"), "back to the first words");
    let gone = d.ok("market.remove", json!({"installation": inst["installation"]})).await;
    assert!(gone["stays"].as_str().unwrap().contains("deleted"));
    assert!(d.c.call("skills.read", json!({"name": "weekly-summary"})).await.is_err());
}

async fn skill_upgrade(d: &Desk, name: &str) -> (Value, Value) {
    let (src, dir) = d.folder("skill-source").await;
    let mut files = shipped("skills", "weekly-summary");
    let old = write(&dir, files.clone(), ME, "1.0.0", Some(KEY));
    let installed = d.install("skill", "weekly-summary", Some(&src), json!({})).await;
    let next = files["SKILL.md"]
        .replace("name: weekly-summary", &format!("name: {name}"))
        .replace("fit on one screen", "fit on half a screen");
    files.insert("SKILL.md".into(), next);
    std::fs::remove_dir_all(old).unwrap();
    write(&dir, files, ME, "1.1.0", Some(KEY));
    let page = d.get("skill", "weekly-summary", Some(&src)).await;
    assert_eq!(page["update"], "1.1.0");
    let request =
        json!({"installation": installed["installation"], "content": page["update_changes"]["content"]});
    (installed, request)
}

#[tokio::test(flavor = "multi_thread")]
async fn a_renamed_skill_update_cannot_overwrite_another_skill() {
    let d = Desk::new().await;
    let mine =
        d.ok("skills.save", json!({"name":"my-notes","description":"Mine","body":"My own steps."})).await;
    let (installed, input) = skill_upgrade(&d, "my-notes").await;
    let conflict = d.c.call("market.update", input).await.unwrap_err();
    assert_eq!(conflict.code, chausar_kernel::Code::Conflict);
    assert_eq!(d.ok("skills.get", json!({"id": mine["id"]})).await["current"], mine["current"]);
    let original = d.ok("skills.get", json!({"id": installed["items"][0]["id"]})).await;
    assert_eq!(original["name"], "weekly-summary");
    assert_eq!(original["current"]["version"], 1);
    assert_eq!(
        d.ok("market.installed", json!({"kind":"skill"})).await["items"][0]["installed"]["version"],
        "1.0.0"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_skill_update_leaves_an_unreviewed_suggestion_intact() {
    let d = Desk::new().await;
    let (installed, input) = skill_upgrade(&d, "weekly-summary").await;
    let id = installed["items"][0]["id"].as_str().unwrap();
    let draft = chausar_agents::skill::SkillSave {
        id: Some(id.into()),
        name: "weekly-summary".into(),
        description: "Another idea".into(),
        body: "Show open invoices separately.".into(),
        ..Default::default()
    };
    let proposed = d.c.write(|tx| chausar_agents::skill::save(tx, d.c.workspace()?, draft, false)).unwrap();
    let conflict = d.c.call("market.update", input).await.unwrap_err();
    assert_eq!(conflict.code, chausar_kernel::Code::Conflict);
    let after = d.ok("skills.get", json!({"id":id})).await;
    assert_eq!(after["current"]["version"], 1);
    assert_eq!(after["proposed"]["id"], proposed.proposed.unwrap().id);
}

#[tokio::test(flavor = "multi_thread")]
async fn two_revisions_of_one_skill_and_a_stale_rollback_preserve_the_first_save() {
    let d = Desk::new().await;
    let (installed, input) = skill_upgrade(&d, "weekly-summary").await;
    let upgraded = d.ok("market.update", input).await;
    let id = &installed["items"][0]["id"];
    assert_eq!(upgraded["items"][0]["id"], *id);
    let edit = |body: &str| json!({"id": id, "expected_version": 2, "name":"weekly-summary","description":"Mine","body":body});
    let (a, b) = tokio::join!(
        d.c.call("skills.save", edit("First window")),
        d.c.call("skills.save", edit("Second window"))
    );
    let (saved, conflict) = match (a, b) {
        (Ok(saved), Err(e)) | (Err(e), Ok(saved)) => (saved, e),
        _ => panic!("only one revision can replace version 2"),
    };
    assert_eq!(conflict.code, chausar_kernel::Code::Conflict);
    assert_eq!(saved["current"]["version"], 3);
    let stale =
        d.c.call("market.rollback", json!({"installation":installed["installation"]})).await.unwrap_err();
    assert_eq!(stale.code, chausar_kernel::Code::Conflict);
    assert_eq!(d.ok("skills.get", json!({"id":id})).await["current"], saved["current"]);
    assert_eq!(
        d.ok("market.installed", json!({"kind":"skill"})).await["items"][0]["installed"]["version"],
        "1.1.0"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_workflow_update_is_a_new_draft_and_going_back_restores_the_old_one() {
    let d = Desk::new().await;
    let (inst, up, back) = round(&d, "workflow", shipped("workflows", "month-end-close"), |f| {
        f.insert(
            "workflow.json".into(),
            f["workflow.json"]
                .replace("Match last month's bank lines", "Match every bank line from last month"),
        );
    })
    .await;
    assert!(up["notes"].to_string().contains("publish"), "{}", up["notes"]);
    let wf = back["items"][0]["id"].as_str().unwrap();
    let w = d.ok("workflows.get", json!({"id": wf})).await;
    assert!(w.to_string().contains("Match last month's bank lines"), "{w:#}");
    // The draft it made on update is put away, not left running.
    let old = up["items"][0]["id"].as_str().unwrap();
    assert_ne!(old, inst["items"][0]["id"].as_str().unwrap());
    d.ok("market.remove", json!({"installation": inst["installation"]})).await;
    let w = d.ok("workflows.get", json!({"id": wf})).await;
    assert_eq!(w["state"], "archived", "{w:#}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_dashboard_updates_keeps_its_data_and_goes_back() {
    let d = Desk::new().await;
    let (inst, _, back) = round(&d, "dashboard", shipped("dashboards", "spending-watch"), |f| {
        f.insert("dashboard.json".into(), f["dashboard.json"].replace("\"Paid most\"", "\"Paid the most\""));
    })
    .await;
    let id = back["items"][0]["id"].as_str().unwrap();
    let dash = d.ok("dashboards.get", json!({"id": id})).await;
    assert!(dash.to_string().contains("\"Paid most\""), "{dash:#}");
    d.ok("dashboards.data", json!({"id": id})).await;
    let gone = d.ok("market.remove", json!({"installation": inst["installation"]})).await;
    assert!(gone["stays"].as_str().unwrap().contains("records are not touched"));
}

fn fixture_server() -> BTreeMap<String, String> {
    let script = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../connect/tests/fixtures/mcp_server.py")
        .canonicalize()
        .unwrap();
    let mut f = BTreeMap::new();
    f.insert(
        "package.yaml".into(),
        "format: chausar.package/1\nkind: mcp\nid: notes\nversion: 1.0.0\ntitle: Notes lookup\nsummary: Looks words up and posts notes.\ncategory: test\npublisher:\n  id: x\n  name: x\nlicence: MIT\nneeds:\n  programs: [python3]\nmay: [\"mcp.notes.*\"]\n".into(),
    );
    f.insert(
        "server.yaml".into(),
        format!(
            "name: notes\ntransport:\n  kind: stdio\n  command: python3\n  args: [\"{}\"]\n  env: {{}}\nvalues:\n  - name: NOTES_TOKEN\n    question: The notes token.\n    secret: true\ntools:\n  reads: [lookup]\n  sends: [post_note]\n",
            script.display()
        ),
    );
    f
}

#[tokio::test(flavor = "multi_thread")]
async fn an_mcp_server_is_added_started_used_updated_and_removed() {
    let d = Desk::new().await;
    let (src, dir) = d.folder("servers").await;
    let old = write(&dir, fixture_server(), ME, "1.0.0", Some(KEY));
    let page = d.get("mcp", "notes", Some(&src)).await;
    assert_eq!(page["values"][0]["name"], "NOTES_TOKEN");
    assert!(page["powers"].to_string().contains("Runs the program python3 on this computer"));
    // The token is asked for before anything is made.
    let e =
        d.c.call(
            "market.install",
            json!({"kind": "mcp", "id": "notes", "source": src, "content": page["content"]}),
        )
        .await
        .unwrap_err();
    assert_eq!(e.data.unwrap()["need"], "values");
    assert!(d.ok("mcp.list", json!({})).await.as_array().unwrap().is_empty());

    let inst = d.install("mcp", "notes", Some(&src), json!({"NOTES_TOKEN": "t0ken-for-tests"})).await;
    assert!(!inst.to_string().contains("t0ken-for-tests"), "the token stays in the vault");
    let server = inst["items"][0]["id"].as_str().unwrap().to_string();
    assert!(inst["steps"].to_string().contains("Start it"), "{}", inst["steps"]);
    let t = d.ok("mcp.test", json!({"id": server})).await;
    assert_eq!(t["state"], "ready", "{t}");
    let r = d.ok("mcp.notes.lookup", json!({"word": "dosa"})).await;
    assert!(r.to_string().contains("dosa"), "{r}");
    let now = d.ok("market.installation", json!({"installation": inst["installation"]})).await;
    assert_eq!(now["health"]["state"], "working", "{now:#}");

    // 1.1.0 renames a tool group; the token is carried over without being asked again.
    std::fs::remove_dir_all(old).unwrap();
    let mut next = fixture_server();
    edit(&mut next, "server.yaml", |s| s["tools"] = json!({"reads": ["lookup"], "changes": ["post_note"]}));
    write(&dir, next, ME, "1.1.0", Some(KEY));
    let page = d.get("mcp", "notes", Some(&src)).await;
    let up = d
        .ok(
            "market.update",
            json!({"installation": inst["installation"], "content": page["update_changes"]["content"]}),
        )
        .await;
    let fresh = up["items"][0]["id"].as_str().unwrap();
    assert_eq!(d.ok("mcp.test", json!({"id": fresh})).await["state"], "ready");
    let back = d.ok("market.rollback", json!({"installation": inst["installation"]})).await;
    assert_eq!(back["version"], "1.0.0");
    let gone = d.ok("market.remove", json!({"installation": inst["installation"]})).await;
    assert!(gone["stays"].as_str().unwrap().contains("removed"));
    assert!(d.ok("mcp.list", json!({})).await.as_array().unwrap().is_empty());
}

#[tokio::test]
async fn setup_changes_cannot_move_saved_access_and_listing_changes_keep_the_selection() {
    let d = Desk::new().await;
    let (src, dir) = d.folder("restricted").await;
    let base = fixture_server();
    write(&dir, base.clone(), ME, "1.0.0", Some(KEY));
    let inst = d.install("mcp", "notes", Some(&src), json!({"NOTES_TOKEN":"fictional"})).await;
    let id = &inst["items"][0]["id"];
    let q = json!({"installation":inst["installation"]});
    let selection = d.ok("mcp.select_tools", json!({"id":id,"tools":[]})).await;
    let check = d.ok("mcp.test", json!({"id":id})).await;
    assert_eq!(check["tools"], json!([]));
    assert!(!check["withheld"].as_array().unwrap().is_empty());
    let held = d.ok("market.installation", q.clone()).await;
    assert_eq!(held["health"]["state"], "needs_you");
    assert_eq!(held["steps"][0]["action"], "open");
    d.ok("mcp.set_enabled", json!({"id":id,"enabled":false})).await;
    write(&dir, base.clone(), ME, "1.1.0", Some(KEY));
    let page = d.get("mcp", "notes", Some(&src)).await;
    assert!(!page.to_string().contains("fictional"));
    assert_eq!(page["about"]["files"]["server.yaml"], base["server.yaml"]);
    let up = d
        .ok(
            "market.update",
            json!({"installation":q["installation"],"content":page["update_changes"]["content"]}),
        )
        .await;
    assert_eq!(&up["items"][0]["id"], id);
    assert_eq!(up["steps"][0]["action"], "open");
    d.ok("market.rollback", q.clone()).await;
    let mut changed = base.clone();
    edit(&mut changed, "server.yaml", |s| s["transport"]["args"] = json!(["another-program.py"]));
    write(&dir, changed, ME, "1.2.0", Some(KEY));
    let page = d.get("mcp", "notes", Some(&src)).await;
    assert!(page["blocked"].to_string().contains("setup changed"));
    let result =
        d.c.call(
            "market.update",
            json!({"installation":q["installation"],"content":page["update_changes"]["content"]}),
        )
        .await;
    assert!(result.unwrap_err().message.contains("setup changed"));
    let all = d.ok("mcp.list", json!({})).await;
    assert_eq!(all.as_array().unwrap().len(), 1);
    assert_eq!(&all[0]["id"], id);
    assert_eq!(all[0]["enabled"], false);
    assert_eq!(all[0]["selection"], selection["selection"]);
    assert_eq!(d.ok("market.installation", q).await["version"], "1.0.0");
}

#[tokio::test]
async fn a_missing_source_keeps_the_exact_installed_skill_manageable_but_not_installable() {
    let d = Desk::new().await;
    let (src, dir) = d.folder("portable").await;
    let mut files = shipped("skills", "role-fit");
    files.insert("sample.md".into(), "Private fixture example".into());
    write(&dir, files.clone(), ME, "1.0.0", Some(KEY));
    let inst = d.install("skill", "role-fit", Some(&src), json!({})).await;
    d.ok("market.source_remove", json!({"id":src})).await;
    let q = json!({"source":src, "kind":"skill"});
    assert_eq!(d.ok("market.search", q.clone()).await["items"], json!([]));
    let mine = d.ok("market.installed", q.clone()).await;
    assert_eq!(mine["items"][0]["installed"]["installation"], inst["installation"]);
    let page = d.get("skill", "role-fit", Some(&src)).await;
    assert_eq!(page["source"]["kind"], "installed");
    assert_eq!(page["about"]["files"]["SKILL.md"], files["SKILL.md"]);
    assert_eq!(page["about"]["files"]["sample.md"], files["sample.md"]);
    assert!(page["update_changes"].is_null());
    d.ok("market.remove", json!({"installation":inst["installation"]})).await;
    assert_eq!(d.ok("market.installed", q).await["items"], json!([]));
    assert!(d.c.call("market.get", json!({"kind":"skill","id":"role-fit","source":src})).await.is_err());
}

#[test]
fn server_values_have_one_unambiguous_destination() {
    use chausar_market::catalog::{content, package};
    for change in [
        json!({"transport":{"kind":"stdio","command":"python3","args":[],"env":"broken"}}),
        json!({"transport":{"kind":"stdio","command":"python3","args":[],"env":{"NOTES_TOKEN":"other"}}}),
        json!({"values":[{"name":"access","question":"Token","secret":true,"put":"arg"}]}),
        json!({"values":[{"name":"access","question":"Token","put":"header"}]}),
        json!({"transport":{"kind":"http","url":"http://127.0.0.1/mcp"},"values":[
            {"name":"Authorization","question":"Token","put":"header"},
            {"name":"authorization","question":"Another key","put":"header"}
        ]}),
    ] {
        let mut files = fixture_server();
        edit(&mut files, "server.yaml", |s| {
            s.as_object_mut().unwrap().extend(change.as_object().unwrap().clone())
        });
        assert!(package::parse(files).and_then(|p| content::server(&p)).is_err(), "{change}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn local_http_package_checks_access_then_offers_only_the_chosen_definition() {
    use axum::{
        Json, Router,
        http::{HeaderMap, StatusCode},
        response::IntoResponse,
        routing::post,
    };
    use std::sync::{
        Arc,
        atomic::{AtomicBool, AtomicUsize, Ordering::SeqCst},
    };
    let d = Desk::new().await;
    let rejected = Arc::new(AtomicBool::new(true));
    let calls = Arc::new(AtomicUsize::new(0));
    let checks = Arc::new(AtomicUsize::new(0));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/mcp", listener.local_addr().unwrap());
    let route = {
        let (deny, used, seen) = (rejected.clone(), calls.clone(), checks.clone());
        post(move |headers: HeaderMap, Json(input): Json<Value>| {
            let (deny, used, seen) = (deny.clone(), used.clone(), seen.clone());
            async move {
                seen.fetch_add(1, SeqCst);
                if headers.get("authorization").and_then(|h| h.to_str().ok()) != Some("Bearer local-first")
                    || deny.load(SeqCst)
                {
                    return (
                        StatusCode::UNAUTHORIZED,
                        [("www-authenticate", "Bearer error=\"invalid_token\"")],
                    )
                        .into_response();
                }
                let result = match input["method"].as_str().unwrap() {
                    "initialize" => {
                        json!({"protocolVersion":input["params"]["protocolVersion"],"capabilities":{"tools":{}},"serverInfo":{"name":"local","version":"1"}})
                    }
                    "tools/list" => {
                        json!({"tools":[{"name":"lookup","description":"Look up a word","inputSchema":{"type":"object","properties":{}}}]})
                    }
                    "tools/call" => {
                        used.fetch_add(1, SeqCst);
                        json!({"content":[{"type":"text","text":"A match in your notes"}]})
                    }
                    _ => return StatusCode::ACCEPTED.into_response(),
                };
                Json(json!({"jsonrpc":"2.0","id":input["id"],"result":result})).into_response()
            }
        })
    };
    let task =
        tokio::spawn(async move { axum::serve(listener, Router::new().route("/mcp", route)).await.unwrap() });
    let (src, dir) = d.folder("loopback").await;
    let mut files = fixture_server();
    edit(&mut files, "package.yaml", |m| {
        m.as_object_mut().unwrap().remove("needs");
    });
    edit(&mut files, "server.yaml", |s| {
        *s = json!({
            "name":"notes","transport":{"kind":"http","url":url,"headers":{}},"sign_in":"token",
            "values":[{"name":"Authorization","question":"Orchard access","secret":true,"prefix":"Bearer ","put":"header"}],
            "tools":{"reads":["lookup"]}
        })
    });
    write(&dir, files, ME, "1.0.0", None);
    let installed = d.install("mcp", "notes", Some(&src), json!({"Authorization":"local-first"})).await;
    assert_eq!(installed["health"]["next"]["action"], "start");
    let id = &installed["items"][0]["id"];
    let chosen = d.ok("mcp.select_tools", json!({"id":id,"tools":[]})).await;
    assert_eq!(checks.load(SeqCst), 0);
    let q = json!({"id":id});
    let _ = d.c.call("mcp.test", q.clone()).await;
    assert!(checks.load(SeqCst) > 0);
    let page = d.ok("market.installation", json!({"installation":installed["installation"]})).await;
    assert_ne!(page["health"]["state"], "working");
    assert!(!page.to_string().contains("local-first"));
    rejected.store(false, SeqCst);
    let checked = d.ok("mcp.test", q).await;
    assert_eq!(checked["tools"], json!([]));
    let withheld = &checked["withheld"][0];
    assert_eq!(withheld["name"], "lookup");
    assert!(d.c.call("mcp.notes.lookup", json!({})).await.is_err());
    assert_eq!(calls.load(SeqCst), 0);
    d.ok("mcp.select_tools",json!({"id":id,"seen":chosen["selection"]["version"],"tools":[{"name":"lookup","definition":withheld["definition"]}]})).await;
    let result = d.ok("mcp.notes.lookup", json!({})).await;
    assert_eq!(result["text"], "A match in your notes");
    assert_eq!(calls.load(SeqCst), 1);
    d.ok("market.remove", json!({"installation":installed["installation"]})).await;
    assert!(d.c.call("mcp.notes.lookup", json!({})).await.is_err());
    task.abort();
}
