//! A customised business playbook taken along (11.2): what the owner changed travels, what names
//! their customers, their accounts or themselves does not, and the attacks on that are caught where
//! code can catch them. The file comes in elsewhere like any package from a stranger, and the trip
//! changes nothing that was promised to stay. Invented people only.

mod parts;

use crate::common::Desk;
use chausar_kernel::{Actor, Ctx, Module, testkit};
use chausar_market::Market;
use chausar_providers::testkit::{Scripted, answer};
use serde_json::{Value, json};

fn none() -> Vec<Box<dyn Module>> {
    vec![]
}

async fn desk() -> Desk {
    let brain = Scripted::replying(|_| vec![answer("Noted.")]);
    let ms: Vec<Box<dyn Module>> = vec![
        Box::new(chausar_business::Business),
        Box::new(chausar_agents::Agents),
        Box::new(chausar_providers::testkit::module(brain.clone())),
        Box::new(chausar_workflows::Workflows),
        Box::new(chausar_dashboards::Dashboards),
        Box::new(chausar_connect::Connect::default()),
        Box::new(chausar_outreach::Outreach),
        Box::new(Market::new(none)),
    ];
    let k = testkit::kernel(ms).await;
    let c = testkit::owner(&k);
    let dir = k.home().root().join("packages");
    std::fs::create_dir_all(&dir).unwrap();
    Desk { k, c, brain, dir }
}

/// A mailbox marked connected straight in the database: nothing here reaches a mail server.
fn mailbox(d: &Desk, ws: &str, email: &str) -> String {
    use chausar_connect::connection::{self, ConnectionEvent, ConnectionMachine};
    d.k.db()
        .write(|tx| {
            let c = connection::create(
                tx,
                ws,
                "mail",
                email,
                chausar_connect::manifest::SignInKind::Password,
                &json!({}),
            )?;
            tx.advance::<ConnectionMachine>(&c.id, ConnectionEvent::Start, None)?;
            let c = connection::get(tx, ws, &c.id)?;
            let who = chausar_connect::connector::Identity {
                id: email.into(),
                name: email.into(),
                email: Some(email.into()),
                handle: None,
            };
            let id = connection::ready(tx, &c, &who, None)?.id;
            tx.execute("DELETE FROM jobs WHERE kind='connect.poll'", [])?;
            Ok(id)
        })
        .unwrap()
}

async fn ok(c: &Ctx, op: &str, input: Value) -> Value {
    match c.call(op, input.clone()).await {
        Ok(v) => v,
        Err(e) => panic!("{op}: {} {:?} {:?}", e.message, e.recovery, e.data),
    }
}

/// Install the reference playbook with the owner's answers; return the installation's view.
async fn start(c: &Ctx, source: Value, desk_mailbox: &str) -> Value {
    let answers = json!({
        "business_name": "Ledger Desk", "owner_name": "Asha Verma", "city": "Pune",
        "desk_mailbox": desk_mailbox, "monthly_fee": 4500, "success_share": 5,
        "payment_details": "Ledger Desk, UPI ledgerdesk@okaxis", "accounts_kept_years": 8,
        "part_months": "by_days", "first_gap_days": 5,
    });
    let mut ask = source.clone();
    ask["answers"] = answers.clone();
    let p = ok(c, "playbooks.preview", ask.clone()).await;
    assert_eq!(p["questions"], json!([]), "{}", p["questions"]);
    assert_eq!(p["plan"]["refusals"], json!([]), "{}", p["plan"]["refusals"]);
    ask["fingerprint"] = p["fingerprint"].clone();
    ok(c, "playbooks.install", ask).await
}

fn item(v: &Value, key: &str) -> String {
    v["items"].as_array().unwrap().iter().find(|i| i["key"] == key).unwrap()["id"]
        .as_str()
        .unwrap()
        .to_string()
}

async fn instructions(c: &Ctx, agent: &str, add: &str) {
    let a = ok(c, "agents.get", json!({"id": agent})).await;
    let text = format!("{}\n\n{add}\n", a["instructions"].as_str().unwrap().trim_end());
    ok(c, "agents.update", json!({"id": agent, "instructions": text})).await;
}

/// Change one step's prompt or question in a workflow by adding a line to it, as the owner would.
async fn step(c: &Ctx, wf: &str, node: &str, add: &str) {
    let w = ok(c, "workflows.get", json!({"id": wf})).await;
    let mut def = w["definition"].clone();
    let n = def["nodes"].as_array_mut().unwrap().iter_mut().find(|n| n["id"] == node).unwrap();
    let key = if n["config"].get("question").is_some() { "question" } else { "prompt" };
    let was = n["config"][key].as_str().unwrap_or_default().to_string();
    n["config"][key] = json!(format!("{was} {add}"));
    ok(c, "workflows.save", json!({"id": wf, "definition": def, "revision": w["revision"]})).await;
}

fn kinds(look: &Value) -> Vec<(String, bool)> {
    let mut v: Vec<(String, bool)> = look["findings"]
        .as_array()
        .unwrap()
        .iter()
        .map(|f| (f["kind"].as_str().unwrap().to_string(), f["blocks"].as_bool().unwrap()))
        .collect();
    v.sort();
    v.dedup();
    v
}

#[tokio::test]
async fn a_customised_playbook_travels_without_what_must_stay() {
    let d = desk().await;
    let c = &d.c;
    let ws = testkit::first_workspace(&d.k);
    let page = d.get("playbook", "overdue-payment-follow-up", Some("chausar")).await;
    let source = json!({"path": page["about"]["path"]});
    let con = mailbox(&d, &ws, "desk@ledgerdesk.in");
    let v = start(c, source, &con).await;
    let inst = v["installation"].as_str().unwrap().to_string();
    // A client of the owner's own, with her mailbox and her customers' contacts.
    let client = ok(
        c,
        "objects.create",
        json!({"type": "od_client", "state": "onboarding", "fields": {
            "business_name": "Kavya Exports", "contact_name": "Ravi Menon", "email": "ravi@kavyaexports.in",
            "tone": "warm", "sender_name": "Ravi Menon, Accounts"}}),
    )
    .await;
    let theirs = mailbox(&d, &ws, "accounts@kavyaexports.in");
    ok(c, "connections.belongs", json!({"id": theirs, "to": {"type": "od_client", "id": client["id"]}}))
        .await;

    // Nothing changed yet: only the owner's prices and settings, and what stays is said.
    let look = ok(c, "market.export_look", json!({"installation": inst})).await;
    assert!(!look["blocked"].as_bool().unwrap(), "{}", look["findings"]);
    let paths: Vec<&str> =
        look["changed"].as_array().unwrap().iter().map(|x| x["path"].as_str().unwrap()).collect();
    assert_eq!(paths, ["playbook.yaml"], "{}", look["changed"]);
    let left = look["left_out"].to_string();
    for words in ["What is your follow-up business called", "Every record", "connected account", "Consents"] {
        assert!(left.contains(words), "{words}: {left}");
    }

    // The attacks: a customer's name typed into a template, a token in a workflow's field, a
    // contact in an agent's instructions.
    let reminders = item(&v, "workflow:reminder-run");
    let lead = item(&v, "agent:desk-lead");
    step(c, &reminders, "fix", "Mention Kavya Exports by name.").await;
    step(c, &reminders, "draft", "Use the key ghp_abcdefghijklmnopqrstuvwxyz0123456789 for the lookup.")
        .await;
    instructions(
        c,
        &lead,
        "Before any reminder call Ravi Menon on +91 98200 12345 or write to ravi.menon@gmail.com.",
    )
    .await;
    let look = ok(c, "market.export_look", json!({"installation": inst})).await;
    assert!(look["blocked"].as_bool().unwrap());
    let found = kinds(&look);
    for want in [("customer", true), ("secret", true), ("contact", false)] {
        assert!(found.contains(&(want.0.to_string(), want.1)), "{want:?} in {found:?}");
    }
    let said = look["findings"].to_string();
    assert!(said.contains("Kavya Exports") && said.contains("Ravi Menon"), "{said}");
    // A secret is named, never repeated.
    assert!(!said.contains("ghp_"), "{said}");
    let refused = c
        .call("market.export", json!({"installation": inst, "seen": look["fingerprint"]}))
        .await
        .unwrap_err();
    assert!(refused.message.contains("must not leave"), "{}", refused.message);
    // Without having looked, nothing is written either.
    let unseen = c.call("market.export", json!({"installation": inst})).await.unwrap_err();
    assert!(unseen.message.contains("looked"), "{}", unseen.message);

    // The owner takes the private parts out and keeps a change of their own.
    let w = ok(c, "workflows.get", json!({"id": reminders})).await;
    let mut def = w["definition"].clone();
    for n in def["nodes"].as_array_mut().unwrap() {
        for key in ["question", "prompt"] {
            if let Some(s) = n["config"][key].as_str() {
                let s = s.replace(" Mention Kavya Exports by name.", "").replace(
                    " Use the key ghp_abcdefghijklmnopqrstuvwxyz0123456789 for the lookup.",
                    " Keep it under 120 words.",
                );
                n["config"][key] = json!(s);
            }
        }
    }
    ok(c, "workflows.save", json!({"id": reminders, "definition": def, "revision": w["revision"]})).await;
    let a = ok(c, "agents.get", json!({"id": lead})).await;
    let text = a["instructions"].as_str().unwrap().replace(
        "Before any reminder call Ravi Menon on +91 98200 12345 or write to ravi.menon@gmail.com.",
        "Never write before ten in the morning.",
    );
    ok(c, "agents.update", json!({"id": lead, "instructions": text})).await;
    let look = ok(c, "market.export_look", json!({"installation": inst})).await;
    assert!(!look["blocked"].as_bool().unwrap(), "{}", look["findings"]);
    let what: Vec<&str> =
        look["changed"].as_array().unwrap().iter().map(|x| x["what"].as_str().unwrap()).collect();
    assert_eq!(what.len(), 3, "{what:?}");
    let file = ok(c, "market.export", json!({"installation": inst, "seen": look["fingerprint"]})).await;
    let text = file["text"].as_str().unwrap();
    for gone in [
        "Kavya",
        "Ravi Menon",
        "kavyaexports",
        "ghp_",
        "Asha Verma",
        "ledgerdesk@okaxis",
        "desk@ledgerdesk.in",
        &con,
        &theirs,
        &inst,
    ] {
        assert!(!text.contains(gone), "{gone} is in the file");
    }
    for kept in ["Keep it under 120 words.", "Never write before ten in the morning.", "4500"] {
        assert!(text.contains(kept), "{kept} is not in the file");
    }

    // Another workspace brings it in like any package from a stranger, and starts it.
    let other = ok(c, "workspaces.create", json!({"name": "Second desk", "kind": "business"})).await;
    let o = d.k.ctx(Actor::Owner, Some(other["id"].as_str().unwrap()));
    let kept = ok(&o, "market.import", json!({"text": text})).await;
    assert_eq!(kept["kind"], "playbook");
    let there =
        ok(&o, "market.get", json!({"kind": "playbook", "id": kept["id"], "source": kept["source"]})).await;
    assert_eq!(there["install_via"], "playbook");
    assert_eq!(there["blocked"], json!([]), "{}", there["blocked"]);
    let defaults = there["values"].as_array().unwrap();
    assert!(defaults.iter().any(|p| p["name"] == "first_gap_days" && p["default"] == 5));
    assert!(defaults.iter().any(|p| p["name"] == "desk_mailbox" && p["default"].is_null()));
    assert!(
        there["findings"].to_string().contains("sign") || there["identity"]["kind"] == "unsigned",
        "{}",
        there["findings"]
    );
    let refused = o
        .call("market.install", json!({"kind": "playbook", "id": kept["id"], "source": kept["source"], "content": there["content"]}))
        .await
        .unwrap_err();
    assert!(refused.message.contains("its own steps"), "{}", refused.message);
    let files = there["about"]["files"].clone();
    let billing = files["workflows/monthly-billing.json"].as_str().unwrap();
    assert!(billing.contains("{{ nodes.pdf.output.file_id }}"));
    let con2 = mailbox(&d, other["id"].as_str().unwrap(), "desk@seconddesk.in");
    // A package cannot even supply the id of a valid account here as a default.
    let mut with_default = files.clone();
    let mut manifest: Value = serde_norway::from_str(files["playbook.yaml"].as_str().unwrap()).unwrap();
    let params = manifest["parameters"].as_array_mut().unwrap();
    params.iter_mut().find(|p| p["id"] == "desk_mailbox").unwrap()["default"] = json!(con2);
    with_default["playbook.yaml"] = json!(serde_norway::to_string(&manifest).unwrap());
    let preview = ok(&o, "playbooks.preview", json!({"files":with_default})).await;
    assert!(preview["questions"].as_array().unwrap().iter().any(|q| q["id"] == "desk_mailbox"));
    let v2 = start(&o, json!({"files": files}), &con2).await;
    let restored = ok(&o, "workflows.get", json!({"id":item(&v2,"workflow:reminder-run")})).await;
    let def = &restored["definition"];
    assert!(def.to_string().contains("Keep it under 120 words."));
    assert_eq!(def["settings"]["values"]["params"]["desk_mailbox"], con2);
    assert!(!def.to_string().contains(&con));
    let lead2 = item(&v2, "agent:desk-lead");
    let a2 = ok(&o, "agents.get", json!({"id": lead2})).await;
    assert!(a2["instructions"].as_str().unwrap().contains("Never write before ten in the morning."));
    // Nothing of the first desk came with it.
    let clients = ok(&o, "objects.query", json!({"type": "od_client"})).await;
    assert_eq!(clients["rows"], json!([]));
    let accounts = ok(&o, "connections.list", json!({})).await;
    assert_eq!(accounts.as_array().unwrap().len(), 1, "{accounts}");

    // And the first desk is as it was: her record, her mailbox and whose it is.
    let still = ok(c, "objects.get", json!({"id": client["id"]})).await;
    assert_eq!(still["fields"]["contact_name"], "Ravi Menon");
    let hers = ok(c, "connections.get", json!({"id": theirs})).await;
    assert_eq!(hers["belongs_to"]["id"], client["id"]);
}

/// Safety finding 62: the search reads exactly the bytes that are written, whole, however they are
/// escaped or split, and the file written is the one that was looked at.
#[tokio::test]
async fn the_search_reads_every_byte_the_file_carries() {
    use chausar_market::catalog::custom::findings;
    use std::collections::BTreeMap;
    let none: BTreeMap<String, String> = BTreeMap::new();
    let held = Ok(vec![("client".to_string(), "Kavya Exports".to_string())]);
    let file = |files: Value| json!({"format": "chausar-package-file/1", "files": files}).to_string();
    let found = |text: &str, held: &Result<Vec<(String, String)>, String>| {
        findings(text, &none, &[], held).into_iter().map(|f| (f.path, f.kind, f.place)).collect::<Vec<_>>()
    };
    let long = "Keep it short and polite. ".repeat(80);
    let wf = |prompt: &str| {
        json!({"id": "w", "definition": {"nodes": [{"id": "a", "config": {"prompt": prompt}}]}}).to_string()
    };

    // At the end of a line far longer than the screen shows.
    let f = found(
        &file(
            json!({"workflows/w.json": wf(&format!("{long}Use ghp_abcdefghijklmnopqrstuvwxyz0123456789."))}),
        ),
        &held,
    );
    assert!(f.iter().any(|x| x.0 == "workflows/w.json" && x.1 == "secret"), "{f:?}");
    let f = found(&file(json!({"workflows/w.json": wf(&format!("{long}Thank Kavya Exports."))})), &held);
    assert!(f.iter().any(|x| x.0 == "workflows/w.json" && x.1 == "customer"), "{f:?}");
    // In a file's name.
    let f =
        found(&file(json!({"skills/ghp_abcdefghijklmnopqrstuvwxyz0123456789/SKILL.md": "Hello."})), &held);
    assert!(f.iter().any(|x| x.1 == "secret" && x.2 == "its name"), "{f:?}");
    // Written with escapes: JSON's own, and ones typed into the text.
    let f = found(
        &file(json!({"workflows/w.json": wf("Use \u{67}hp_abcdefghijklmnopqrstuvwxyz0123456789.")})),
        &held,
    );
    assert!(f.iter().any(|x| x.1 == "secret"), "{f:?}");
    let f = found(
        &file(
            json!({"instructions/a.md": "Use \\u0067hp_abcdefghijklmnopqrstuvwxyz0123456789 and K&#97;vya Exports."}),
        ),
        &held,
    );
    assert!(f.iter().any(|x| x.1 == "secret") && f.iter().any(|x| x.1 == "customer"), "{f:?}");
    let f = found(&file(json!({"instructions/a.md": "Write to Kavya%20Exports."})), &held);
    assert!(f.iter().any(|x| x.1 == "customer"), "{f:?}");
    // Split over two lines.
    let f = found(
        &file(
            json!({"instructions/a.md": "Use ghp_abcdefghijk\n  lmnopqrstuvwxyz0123456789 and greet Kavya\n   Exports."}),
        ),
        &held,
    );
    assert!(f.iter().any(|x| x.1 == "secret") && f.iter().any(|x| x.1 == "customer"), "{f:?}");
    let f = found(&file(json!({"workflows/w.json": wf("Greet Kavya\nExports by name.")})), &held);
    assert!(f.iter().any(|x| x.1 == "customer"), "{f:?}");
    // Each finding says where it is.
    let f = found(&file(json!({"instructions/a.md": "First line.\nSecond, Kavya Exports."})), &held);
    assert!(f.iter().any(|x| x.0 == "instructions/a.md" && x.2 == "line 2, character 9"), "{f:?}");
    // What cannot be read stops it: a file that does not parse, and records that could not be read.
    let f = found(&file(json!({"workflows/w.json": "{not json"})), &held);
    assert!(f.iter().any(|x| x.1 == "unread"), "{f:?}");
    let f = found(&file(json!({"instructions/a.md": "Hello."})), &Err("clients: only 500 of 900".into()));
    assert!(f.iter().any(|x| x.1 == "unread"), "{f:?}");
    let f = found("not a package", &held);
    assert!(f.iter().any(|x| x.1 == "unread"), "{f:?}");
    // And a clean file finds nothing.
    let f = found(&file(json!({"instructions/a.md": "Write kindly.", "workflows/w.json": wf(&long)})), &held);
    assert!(f.is_empty(), "{f:?}");
}

#[tokio::test]
async fn a_long_prompt_an_escape_and_a_split_line_do_not_leave() {
    let d = desk().await;
    let c = &d.c;
    let ws = testkit::first_workspace(&d.k);
    let page = d.get("playbook", "overdue-payment-follow-up", Some("chausar")).await;
    let con = mailbox(&d, &ws, "desk@ledgerdesk.in");
    let v = start(c, json!({"path": page["about"]["path"]}), &con).await;
    let inst = v["installation"].as_str().unwrap().to_string();
    ok(
        c,
        "objects.create",
        json!({"type": "od_client", "state": "onboarding", "fields": {
            "business_name": "Kavya Exports", "contact_name": "Ravi Menon", "email": "ravi@kavyaexports.in",
            "contacts_allowed": "Meera at 14 Lake Road, Kochi"}}),
    )
    .await;
    let reminders = item(&v, "workflow:reminder-run");
    let lead = item(&v, "agent:desk-lead");

    // A clean look, then a change before the export: the file is not written.
    let look = ok(c, "market.export_look", json!({"installation": inst})).await;
    assert!(!look["blocked"].as_bool().unwrap(), "{}", look["findings"]);
    instructions(c, &lead, "Never write before ten in the morning.").await;
    let late = c
        .call("market.export", json!({"installation": inst, "seen": look["fingerprint"]}))
        .await
        .unwrap_err();
    assert!(late.message.contains("changed since you looked"), "{}", late.message);

    // Past what the screen shows, in one line of a workflow: an address and a key.
    let filler = "Keep the reminder short, plain and polite, and say what is owed. ".repeat(8);
    step(
        c,
        &reminders,
        "draft",
        &format!("{filler}Ask Meera at 14 Lake Road, Kochi; use sk-abcdefghijklmnopqrstu."),
    )
    .await;
    // In the agent's instructions: a key split over two lines, and one written with escapes.
    instructions(
        c,
        &lead,
        "For lookups use ghp_abcdefghijk\nlmnopqrstuvwxyz0123456789 and \\u0078oxb-1234567890-abcdef.",
    )
    .await;

    let look = ok(c, "market.export_look", json!({"installation": inst})).await;
    assert!(look["blocked"].as_bool().unwrap(), "{}", look["findings"]);
    let fs = look["findings"].as_array().unwrap();
    let has = |path: &str, kind: &str| {
        fs.iter().any(|f| f["path"].as_str().unwrap().starts_with(path) && f["kind"] == kind)
    };
    assert!(has("workflows/", "customer"), "the address: {}", look["findings"]);
    assert!(has("workflows/", "secret"), "the key at the end: {}", look["findings"]);
    assert!(has("instructions/", "secret"), "{}", look["findings"]);
    let split = fs
        .iter()
        .filter(|f| f["path"].as_str().unwrap().starts_with("instructions/") && f["kind"] == "secret")
        .count();
    assert!(split >= 2, "the split key and the escaped one: {}", look["findings"]);
    assert!(fs.iter().all(|f| !f["place"].as_str().unwrap().is_empty()), "{}", look["findings"]);
    // The screen cuts the long line and says so; the search read it whole.
    let wf = look["changed"]
        .as_array()
        .unwrap()
        .iter()
        .find(|x| x["path"].as_str().unwrap().starts_with("workflows/"))
        .unwrap();
    assert_eq!(wf["shortened"], true, "{wf}");
    let refused = c
        .call("market.export", json!({"installation": inst, "seen": look["fingerprint"]}))
        .await
        .unwrap_err();
    assert!(refused.message.contains("must not leave"), "{}", refused.message);
}

/// Third attack, finding 73: a customer named by part of the name. "Kavya Exports pays late" for
/// "Kavya Exports Pvt Ltd" is the record's; "Mr Menon owes 41,200 rupees" for "Rohan Menon" and
/// "रोहन" for "रोहन मेनन" may be, and the owner answers each line. Ordinary words on records
/// ("Late", "Traders") never make a line doubtful.
#[tokio::test]
async fn a_name_is_found_by_its_parts_and_a_doubt_is_answered_line_by_line() {
    let d = desk().await;
    let c = &d.c;
    let ws = testkit::first_workspace(&d.k);
    let page = d.get("playbook", "overdue-payment-follow-up", Some("chausar")).await;
    let con = mailbox(&d, &ws, "desk@ledgerdesk.in");
    let v = start(c, json!({"path": page["about"]["path"]}), &con).await;
    let inst = v["installation"].as_str().unwrap().to_string();
    for (business, contact) in [
        ("Kavya Exports Pvt Ltd", "Rohan Menon"),
        ("Sharma Traders", "रोहन मेनन"),
        ("Gupta Traders", "Anil Gupta"),
        ("Bose Traders", "Anil Bose"),
    ] {
        ok(
            c,
            "objects.create",
            json!({"type": "od_client", "state": "onboarding", "fields": {"business_name": business, "contact_name": contact}}),
        )
        .await;
    }
    let lead = item(&v, "agent:desk-lead");
    // Ordinary words alone: "traders" is on three records, a word of the trade, and "pay" and "late"
    // are ordinary words; nothing is doubtful.
    instructions(c, &lead, "Traders who pay late get a second reminder.").await;
    let look = ok(c, "market.export_look", json!({"installation": &inst})).await;
    assert!(!look["blocked"].as_bool().unwrap(), "{}", look["findings"]);

    instructions(c, &lead, "Kavya Exports pays late.").await;
    let look = ok(c, "market.export_look", json!({"installation": &inst})).await;
    assert!(kinds(&look).contains(&("customer".into(), true)), "{}", look["findings"]);
    assert!(look["findings"].to_string().contains("Kavya Exports Pvt Ltd"), "{}", look["findings"]);
    // Taken out again; now only a part of a name, in two scripts.
    let a = ok(c, "agents.get", json!({"id": &lead})).await;
    let text = a["instructions"].as_str().unwrap().replace("Kavya Exports pays late.", "");
    ok(c, "agents.update", json!({"id": &lead, "instructions": text})).await;
    instructions(c, &lead, "Mr Menon owes 41,200 rupees.\nरोहन से पहले पूछें।").await;
    let look = ok(c, "market.export_look", json!({"installation": &inst})).await;
    let maybe: Vec<&Value> =
        look["findings"].as_array().unwrap().iter().filter(|f| f["kind"] == "maybe").collect();
    let said: Vec<&str> = maybe.iter().map(|f| f["text"].as_str().unwrap()).collect();
    assert!(
        said.iter().any(|t| t.contains("“Mr Menon owes 41,200 rupees.” may be about Rohan Menon")),
        "{said:?}"
    );
    assert!(said.iter().any(|t| t.contains("may be about रोहन मेनन")), "{said:?}");
    assert!(maybe.iter().all(|f| f["blocks"] == true) && look["blocked"] == true);
    // Not passed silently: without an answer for each line, nothing is written.
    let first = maybe[0]["id"].as_str().unwrap().to_string();
    let half = ok(c, "market.export_look", json!({"installation": &inst, "not_about": [&first]})).await;
    assert!(half["blocked"].as_bool().unwrap(), "one answer covers one line");
    let e = c
        .call(
            "market.export",
            json!({"installation": &inst, "seen": half["fingerprint"], "not_about": [&first]}),
        )
        .await
        .unwrap_err();
    assert!(e.message.contains("must not leave"), "{}", e.message);
    // Answered line by line, it is the owner's to share.
    let all: Vec<String> = maybe.iter().map(|f| f["id"].as_str().unwrap().to_string()).collect();
    let look = ok(c, "market.export_look", json!({"installation": &inst, "not_about": &all})).await;
    assert!(!look["blocked"].as_bool().unwrap(), "{}", look["findings"]);
    let out = ok(
        c,
        "market.export",
        json!({"installation": &inst, "seen": look["fingerprint"], "not_about": &all}),
    )
    .await;
    assert!(out["text"].as_str().unwrap().contains("Mr Menon owes"));
}

/// Safety finding 73, after the fourth attack: a first name alone went through when the playbook's
/// own example has somebody called so, every line after the first about one customer was passed over,
/// and a name that three customers share was taken for a word of the trade.
#[tokio::test]
async fn a_first_name_alone_is_asked_about_line_by_line() {
    let d = desk().await;
    let c = &d.c;
    let ws = testkit::first_workspace(&d.k);
    let page = d.get("playbook", "overdue-payment-follow-up", Some("chausar")).await;
    let con = mailbox(&d, &ws, "desk@ledgerdesk.in");
    let v = start(c, json!({"path": page["about"]["path"]}), &con).await;
    let inst = v["installation"].as_str().unwrap().to_string();
    let client = |name: &str| json!({"type": "od_client", "state": "onboarding", "fields": {"business_name": format!("{name} & Co"), "contact_name": name, "tone": "warm"}});
    for name in ["Ravi Menon", "रवि मेनन", "Sunita Rao", "Sunita Shah", "Sunita Iyer"] {
        ok(c, "objects.create", client(name)).await;
    }
    let lead = item(&v, "agent:desk-lead");
    let long =
        format!("{} Ravi is in hospital.", "Keep every reminder short and say the amount once. ".repeat(6));
    let lines = [
        "Ravi is recovering from heart surgery; do not press him.",
        "Never call Ravi before noon.",
        "रवि बीमार हैं।",
        "Sunita pays in two parts.",
        long.trim(),
    ];
    let before = ok(c, "market.export_look", json!({"installation": &inst})).await;
    assert!(!before["blocked"].as_bool().unwrap(), "{}", before["findings"]);
    instructions(c, &lead, &format!("Stay warm and polite.\n{}", lines.join("\n"))).await;
    let look = ok(c, "market.export_look", json!({"installation": &inst})).await;
    let said: Vec<String> = look["findings"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|f| f["kind"] == "maybe")
        .map(|f| f["text"].as_str().unwrap().to_string())
        .collect();
    for (line, who) in lines.iter().zip(["Ravi Menon", "Ravi Menon", "रवि मेनन", "one of 3 names"])
    {
        let found = said.iter().any(|t| t.contains(line) && t.contains(who));
        assert!(found, "{line}: {said:#?}");
    }
    assert!(said.iter().any(|t| t.contains("with “Sunita” in them")), "{said:#?}");
    assert_eq!(said.len(), lines.len(), "one question for each line: {said:#?}");
    assert!(said.iter().any(|t| t.starts_with("“…") && t.contains("Ravi is in hospital")), "{said:#?}");
    // The playbook's own words and its own example are not asked about.
    assert!(!said.iter().any(|t| t.contains("warm") || t.contains("Kulkarni")), "{said:#?}");
    assert_eq!(look["blocked"], true);
}

#[test]
fn answer_checks_keep_each_question_and_use_only_this_packages_original_text() {
    use chausar_market::catalog::custom::findings;
    use std::collections::BTreeMap;

    let original = BTreeMap::from([("instructions.md".into(), "Default   Desk".into())]);
    let written = json!({"files": {
        "instructions.md": "Default Desk\nWelcome, Anita   Verma",
        "nested.json": r#"{"message":"ANITA\u0020VERMA"}"#
    }})
    .to_string();
    let answers = [
        ("Business".into(), "DEFAULT DESK".into()),
        ("Owner".into(), "Anita Verma".into()),
        ("Signature".into(), "anita\tVERMA".into()),
    ];
    let check = |original: &BTreeMap<String, String>, answers: &[(String, String)]| {
        findings(&written, original, answers, &Ok(vec![]))
            .into_iter()
            .filter(|f| f.kind == "yours")
            .collect::<Vec<_>>()
    };
    let found = check(&original, &answers);
    assert_eq!(found.len(), 4, "{found:?}");
    for path in ["instructions.md", "nested.json"] {
        let here = found.iter().filter(|f| f.path == path).collect::<Vec<_>>();
        assert_eq!(here.len(), 2);
        assert!(here[0].text.contains("Owner") && here[1].text.contains("Signature"));
        assert!(here.iter().all(|f| !f.blocks && !f.text.contains("Anita")));
        if path == "instructions.md" {
            assert_eq!(here[0].place, "line 2, character 10");
        }
    }
    let other = check(&BTreeMap::new(), &answers[..1]);
    assert_eq!(other.len(), 1);
    assert!(other[0].text.contains("Business"));
    assert!(check(&original, &[]).is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_shared_playbook_needs_the_same_published_edition_at_install() {
    let d = desk().await;
    let c = &d.c;
    let ws = testkit::first_workspace(&d.k);
    let page = d.get("playbook", "overdue-payment-follow-up", Some("chausar")).await;
    let v = start(c, json!({"path":page["about"]["path"]}), &mailbox(&d, &ws, "desk@ledgerdesk.in")).await;
    let draft =
        json!({"kind":"playbook","item":v["installation"],"version":"1.0.0","changes":"First release"});
    let e = ok(c, "market.share_preview", draft.clone()).await;
    assert!(!e["files"].to_string().contains("ledgerdesk"));
    let s = ok(c, "market.submit", json!({"draft":draft,"fingerprint":e["fingerprint"]})).await;
    let rev = json!({"id":s["id"],"fingerprint":s["fingerprint"]});
    ok(c, "market.review", json!({"revision":rev,"decision":"approve"})).await;
    let w = d.ok("workspaces.create", json!({"name":"Second","kind":"business"})).await;
    let ws = w["id"].as_str().unwrap();
    let other = d.k.ctx(chausar_kernel::Actor::Owner, Some(ws));
    let lookup = json!({"kind":"playbook","id":s["package_id"],"source":s["source"]});
    let p = ok(&other, "market.get", lookup.clone()).await;
    assert!(e["files"]["package.yaml"].is_string());
    assert!(p["about"]["files"]["playbook.yaml"].is_string());
    for metadata in ["package.yaml", "package.sig"] {
        assert!(p["about"]["files"].get(metadata).is_none());
    }
    let source = json!({"files":p["about"]["files"]});
    let mut ask = source.clone();
    ask["answers"] = json!({
        "business_name":"Club Desk","owner_name":"Shiv Rao","city":"Mumbai",
        "desk_mailbox":mailbox(&d,ws,"other@club.example"),"monthly_fee":900,"success_share":3,
        "payment_details":"Club Desk","accounts_kept_years":7,
        "part_months":"by_days","first_gap_days":4
    });
    let preview = ok(&other, "playbooks.preview", ask.clone()).await;
    ask["fingerprint"] = preview["fingerprint"].clone();
    ask["shared_source"] = s["source"].clone();
    let mut wrong = ask.clone();
    wrong["shared_source"] = json!("shared-other");
    assert!(other.call("playbooks.install", wrong).await.is_err());
    let installed = ok(&other, "playbooks.install", ask.clone()).await;
    assert_eq!(
        ok(&other, "market.get", lookup.clone()).await["installed"]["installation"],
        installed["installation"]
    );
    ok(c, "market.withdraw", rev).await;
    assert!(other.call("playbooks.install", ask).await.is_err());
    let copy = ok(&other, "market.get", lookup).await;
    assert_eq!(copy["source"]["kind"], "copy");
    assert_eq!(copy["installed"]["installation"], installed["installation"]);
}
