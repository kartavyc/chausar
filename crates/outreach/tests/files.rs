//! Files that go with a message (docs/design/what-a-yes-covers.md, rules 1 to 4): what the owner
//! reads names every file, the yes is for those bytes, a file that is not the one that was attached
//! stops the message and says which and what changed, and no letter goes without its attachment.

mod common;
use chausar_kernel::testkit::{self, START};
use chausar_kernel::{Code, HOUR};
use common::Desk;
use serde_json::{Value, json};

const TO: &str = "asha@example.com";

fn plan(files: Value) -> Value {
    json!({
        "recipient": { "name": "Asha Rao", "address": TO, "channel": "gmail" }, "purpose": "outreach",
        "steps": [{ "subject": "Your quote", "text": "Hello Asha, the quote is attached.", "files": files }]
    })
}
async fn start(d: &Desk, files: Value) -> String {
    d.ok("outreach.start", plan(files)).await["id"].as_str().unwrap().to_string()
}
fn sha(text: &str) -> String {
    use sha2::Digest;
    hex::encode(sha2::Sha256::digest(text.as_bytes()))
}

#[tokio::test(flavor = "multi_thread")]
async fn a_file_is_part_of_the_message_its_name_and_bytes_are_in_the_fingerprint() {
    let d = Desk::with_files().await;
    let f = d.file("quotes/quote.pdf", "price 100").await;
    let id = start(&d, json!([f])).await;
    let s = d.get(&id).await;
    let step = &s["steps"][0];
    assert_eq!(step["files"][0]["name"], "quote.pdf", "{s:#}");
    assert_eq!(step["files"][0]["sha256"], sha("price 100"), "{s:#}");
    let before = step["fingerprint"].clone();
    // The same words without the file are another message.
    let other = d.ok("outreach.start", json!({
        "recipient": { "name": "Asha Rao", "address": "asha2@example.com", "channel": "gmail" }, "purpose": "outreach",
        "steps": [{ "subject": "Your quote", "text": "Hello Asha, the quote is attached." }]
    })).await;
    assert_ne!(other["steps"][0]["fingerprint"], before);
    // Another file with the same name is another message too.
    let g = d.file("elsewhere/quote.pdf", "price 900").await;
    d.ok("outreach.revise", json!({ "id": id, "step": "1", "files": [g] })).await;
    assert_ne!(d.get(&id).await["steps"][0]["fingerprint"], before);
}

#[tokio::test(flavor = "multi_thread")]
async fn the_question_shows_every_file_and_the_yes_is_for_those_bytes() {
    let d = Desk::with_files().await;
    let f = d.file("quotes/quote.pdf", "price 100").await;
    d.ok("permissions.save", json!({ "policy": { "title": "Ask about writing", "rule": "ask", "scope": { "tools": ["outreach.start"] }, "limits": {}, "enabled": true } })).await;
    let e = testkit::agent(&d.k, "agt_1").call("outreach.start", plan(json!([f]))).await.unwrap_err();
    assert_eq!(e.code, Code::ApprovalRequired, "{e:?}");
    let yes = e.data.unwrap()["approval_id"].as_str().unwrap().to_string();
    let q = d.ok("approvals.get", json!({ "id": yes })).await;
    let shown = q["facts"]["shown"].as_array().unwrap().clone();
    let line = shown
        .iter()
        .find(|s| s["label"] == "File 1")
        .unwrap_or_else(|| panic!("a line for the file: {shown:?}"));
    let text = line["text"].as_str().unwrap();
    assert!(
        text.contains("quote.pdf")
            && text.contains("PDF")
            && text.contains("9 bytes")
            && text.contains("quotes/quote.pdf"),
        "{text}"
    );
    assert_eq!(line["digest"], sha("price 100").as_str());
    // The bytes change after the question: the yes on the old screen is refused.
    let seen = testkit::seen(&yes);
    d.ok("files.write", json!({ "path": "quotes/quote.pdf", "text": "price 900" })).await;
    let e = d
        .owner
        .call("approvals.answer", json!({ "id": yes, "seen": seen, "approve": true }))
        .await
        .unwrap_err();
    assert!(e.message.to_lowercase().contains("changed"), "{e:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_file_that_is_not_the_one_attached_is_not_approved_and_the_refusal_names_it() {
    for (what, change, word) in [
        (
            "changed",
            json!({ "op": "files.write", "i": { "path": "quote.pdf", "text": "price 900" } }),
            "was changed",
        ),
        (
            "renamed",
            json!({ "op": "files.move", "i": { "from": "quote.pdf", "to": "quote-new.pdf" } }),
            "was renamed quote-new.pdf",
        ),
        ("deleted", json!({ "op": "files.remove", "i": { "path": "quote.pdf" } }), "trash"),
    ] {
        let d = Desk::with_files().await;
        let f = d.file("quote.pdf", "price 100").await;
        let id = start(&d, json!([f])).await;
        let fp = d.get(&id).await["steps"][0]["fingerprint"].clone();
        d.ok(change["op"].as_str().unwrap(), change["i"].clone()).await;
        let e = d.err("outreach.approve", json!({ "id": id, "step": "1", "fingerprint": fp })).await;
        assert!(e.message.contains("quote.pdf") && e.message.contains(word), "{what}: {e:?}");
        assert_eq!(d.get(&id).await["steps"][0]["state"], "draft", "{what}: not approved");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_file_swapped_after_the_yes_takes_the_yes_back_and_nothing_is_sent() {
    for (what, change, word) in [
        (
            "changed",
            json!({ "op": "files.write", "i": { "path": "quote.pdf", "text": "price 900" } }),
            "was changed",
        ),
        (
            "moved",
            json!({ "op": "files.move", "i": { "from": "quote.pdf", "to": "other/quote.pdf" } }),
            "moved",
        ),
        ("deleted", json!({ "op": "files.remove", "i": { "path": "quote.pdf" } }), "trash"),
    ] {
        let d = Desk::with_files().await;
        consent(&d).await;
        let f = d.file("quote.pdf", "price 100").await;
        let id = d.ok("outreach.start", json!({
            "recipient": { "name": "Asha Rao", "address": TO, "channel": "gmail" }, "purpose": "outreach",
            "steps": [{ "subject": "Your quote", "text": "Hello Asha, the quote is attached.", "at": START + 3 * HOUR, "files": [f] }]
        })).await["id"].as_str().unwrap().to_string();
        d.approve(&id, 1).await;
        d.ok(change["op"].as_str().unwrap(), change["i"].clone()).await;
        d.k.clock().advance(3 * HOUR + 1);
        let s = d.until("the yes to be taken back", |v| v["steps"][0]["state"] != "approved", &id).await;
        assert_ne!(s["steps"][0]["state"], "sent", "{what}: {s:#}");
        let why = s["steps"][0]["problem"].as_str().unwrap_or_default();
        assert!(why.contains("quote.pdf") && why.contains(word), "{what}: {why}");
        assert!(d.inbox.left().is_empty(), "{what}: nothing left");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn the_inbox_is_given_the_files_and_what_each_has_to_be_and_the_message_goes_once() {
    let d = Desk::with_files().await;
    let f = d.file("quote.pdf", "price 100").await;
    let id = start(&d, json!([f])).await;
    d.send_next(&id, 1).await;
    let left = d.inbox.left();
    assert_eq!(left.len(), 1);
    assert_eq!(left[0].meta["files"], json!([f]));
    assert_eq!(left[0].meta["expect"][0]["name"], "quote.pdf");
    assert_eq!(left[0].meta["expect"][0]["sha256"], sha("price 100").as_str());
    assert_eq!(left[0].meta["expect"][0]["path"], "quote.pdf");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_message_whose_send_is_uncertain_is_never_sent_again_with_its_files() {
    let d = Desk::with_files().await;
    let f = d.file("quote.pdf", "price 100").await;
    let id = start(&d, json!([f])).await;
    d.inbox.mode(common::Mode::Loses);
    d.approve(&id, 1).await;
    d.to_next(&id).await;
    d.until("a person to be asked", |v| v["state"] == "attention", &id).await;
    d.inbox.mode(common::Mode::Works);
    for _ in 0..3 {
        d.k.clock().advance(2 * HOUR);
        d.settle_down().await;
    }
    assert_eq!(d.inbox.left().len(), 1, "never twice: {:?}", d.inbox.left());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_channel_that_cannot_carry_a_file_says_so_when_the_message_is_written() {
    let d = Desk::with_files().await;
    let f = d.file("quote.pdf", "price 100").await;
    d.ok("consent.record", json!({ "address": "+447700900123", "channel": "whatsapp", "purpose": "outreach", "granted": true, "evidence": { "source": "shop form", "text": "Message me on WhatsApp.", "given_by": "person" } })).await;
    let e = d
        .err(
            "outreach.start",
            json!({
                "recipient": { "address": "+447700900123", "channel": "whatsapp" }, "purpose": "outreach",
                "steps": [{ "text": "Hello, the quote is attached.", "files": [f] }]
            }),
        )
        .await;
    assert!(e.message.contains("cannot carry a file"), "{e:?}");
    // Written for email, then changed to a file: the same.
    let id = d.start("asha3@example.com").await;
    let e = d.err("outreach.revise", json!({ "id": id, "step": "1", "files": ["file_nothing"] })).await;
    assert!(e.message.contains("not in this workspace"), "{e:?}");
    // Too many bytes together, and too many files.
    let big = "x".repeat(11 * 1024 * 1024);
    let (a, b) = (d.file("a.bin", &big).await, d.file("b.bin", &big).await);
    let e = d.err("outreach.revise", json!({ "id": id, "step": "1", "files": [a, b] })).await;
    assert!(e.message.contains("at most 20"), "{e:?}");
}

/// A files module whose one file is the PDF of a document that is still a draft: it says so, and
/// what is missing, in what it gives back (`draft`, `missing`).
struct Drafts;
#[derive(serde::Deserialize, schemars::JsonSchema)]
struct Any(Value);
#[derive(serde::Serialize, schemars::JsonSchema)]
struct Out(Value);
impl chausar_kernel::Module for Drafts {
    fn name(&self) -> &'static str {
        "stub_files"
    }
    fn register(&self, s: &mut chausar_kernel::Setup) {
        s.ops.add(chausar_kernel::Op::read("files.get", "Look at a file"), |_: chausar_kernel::Ctx, Any(request): Any| async move {
            assert!(request.is_object());
            Ok::<Out, chausar_kernel::Error>(Out(json!({ "id": "file_draft", "name": "invoice.pdf", "path": "invoice.pdf", "mime": "application/pdf", "size": 100, "sha256": "aa", "state": "live", "draft": true, "missing": ["the customer's tax number", "the due date"] })))
        });
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_draft_document_is_refused_with_what_is_missing() {
    let d = Desk::with_more(vec![Box::new(Drafts)]).await;
    let e = d.err("outreach.start", plan(json!(["file_draft"]))).await;
    assert!(
        e.message.contains("invoice.pdf")
            && e.message.contains("not finished")
            && e.message.contains("tax number")
            && e.message.contains("due date"),
        "{e:?}"
    );
}

async fn consent(d: &Desk) {
    d.ok("consent.record", json!({ "address": TO, "channel": "gmail", "purpose": "outreach", "granted": true, "evidence": { "source": "shop form", "text": "Email me.", "given_by": "person" } })).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn nothing_is_sent_while_a_command_an_agent_started_runs_beside_the_file() {
    let d = Desk::with_files().await;
    consent(&d).await;
    let f = d.file("job/quote.pdf", "price 100").await;
    // An agent's command that reaches the internet, agreed to, running in the folder of the file.
    let agent = testkit::agent(&d.k, "agt_1");
    let e = agent
        .call("terminals.run", json!({ "command": "sleep 5", "cwd": "job", "network": true, "why": "Looks up the exchange rate." }))
        .await
        .unwrap_err();
    assert_eq!(e.code, Code::ApprovalRequired, "{e:?}");
    let ask = e.data.unwrap()["approval_id"].as_str().unwrap().to_string();
    let q = d.ok("approvals.get", json!({ "id": ask })).await;
    d.ok("approvals.answer", json!({ "id": ask, "approve": true, "seen": q["facts"]["bound"] })).await;
    for _ in 0..100 {
        let t = d.ok("terminals.list", json!({})).await;
        if t.as_array().unwrap().iter().any(|t| t["state"] == "running") {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    let id = d.ok("outreach.start", json!({
        "recipient": { "name": "Asha Rao", "address": TO, "channel": "gmail" }, "purpose": "outreach",
        "steps": [{ "subject": "Your quote", "text": "Hello Asha, the quote is attached.", "files": [f] }]
    })).await["id"].as_str().unwrap().to_string();
    d.approve(&id, 1).await;
    d.to_next(&id).await;
    d.settle_down().await;
    assert!(d.inbox.left().is_empty(), "it waits while the command runs");
    assert_eq!(d.get(&id).await["steps"][0]["state"], "approved");
    // Once it has ended, the message goes, with the same file.
    for _ in 0..100 {
        let t = d.ok("terminals.list", json!({})).await;
        if t.as_array().unwrap().iter().all(|t| t["state"] != "running") {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    }
    d.k.clock().advance(30 * 60_000);
    d.settle_down().await;
    assert_eq!(d.inbox.left().len(), 1, "{:#}", d.get(&id).await);
}

#[tokio::test(flavor = "multi_thread")]
async fn exporting_a_playbook_carries_the_steps_and_never_a_file_of_a_customer() {
    let d = Desk::with_more(vec![
        Box::new(chausar_workflows::Workflows),
        Box::new(chausar_files::FilesModule::default()),
    ])
    .await;
    let f = d.file("customers/asha/quote.pdf", "price 100").await;
    let def = json!({
        "nodes": [
            { "id": "start", "kind": "trigger", "config": { "on": "manual" } },
            { "id": "write", "kind": "tool", "config": { "tool": "outreach.start", "input": {
                "recipient": { "name": "Asha Rao", "address": TO, "channel": "gmail" }, "purpose": "outreach",
                "steps": [{ "subject": "Your quote", "text": "Hello Asha, the quote is attached.", "files": [f] }]
            } } }
        ],
        "edges": [{ "from": "start", "to": "write" }]
    });
    let w = d.ok("workflows.save", json!({ "title": "Send the quote", "definition": def })).await;
    let file = d.ok("workflows.export", json!({ "id": w["id"] })).await.to_string();
    assert!(file.contains("Hello Asha, the quote is attached."), "the steps are carried: {file}");
    assert!(
        !file.contains(&f) && !file.contains("quote.pdf") && !file.contains("\"files\""),
        "no file of a customer: {file}"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn the_question_for_a_yes_to_send_shows_every_file_by_name_kind_size_and_place() {
    let d = Desk::with_files().await;
    let (a, b) =
        (d.file("quotes/quote.pdf", "price 100").await, d.file("photos/site.png", "png bytes").await);
    let id = start(&d, json!([a, b])).await;
    let fp = d.get(&id).await["steps"][0]["fingerprint"].clone();
    let ask = json!({ "id": id, "step": "1", "fingerprint": fp });
    let lines = chausar_outreach::shows::approve(d.owner.clone(), ask.clone()).await.unwrap();
    let files: Vec<String> = lines.iter().filter(|l| l.label == "File 1").map(|l| l.text.clone()).collect();
    assert_eq!(files.len(), 2, "{lines:?}");
    assert!(
        files[0].contains("quote.pdf")
            && files[0].contains("PDF")
            && files[0].contains("9 bytes")
            && files[0].contains("quotes/quote.pdf"),
        "{files:?}"
    );
    assert!(files[1].contains("site.png") && files[1].contains("Image"), "{files:?}");
    assert!(
        lines.iter().filter(|l| l.label == "File 1").all(|l| l.digest.is_some()),
        "each is tied by its bytes"
    );
    // A file that is not the one attached is not shown for a yes: the question itself refuses.
    d.ok("files.write", json!({ "path": "quotes/quote.pdf", "text": "price 900" })).await;
    let e = chausar_outreach::shows::approve(d.owner.clone(), ask).await.unwrap_err();
    assert!(e.message.contains("quote.pdf") && e.message.contains("changed"), "{e:?}");
}
