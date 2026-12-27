//! A chat page that counts what really reaches it, driven by an agent at every autonomy level.
//! Nothing may arrive without the owner's yes, except at Autonomous, where sending is the agreed
//! mandate and paying is still asked.

mod fixture;

use chausar_browser::BrowserModule;
use chausar_files::FilesModule;
use chausar_kernel::{Autonomy, Code, Ctx, Kernel, Module, Setup, testkit};
use serde_json::{Value, json};

struct Level(Autonomy);
#[async_trait::async_trait]
impl Module for Level {
    fn name(&self) -> &'static str {
        "level"
    }
    fn register(&self, s: &mut Setup) {
        let l = self.0;
        s.autonomy(move |_, _, _| Ok(l));
    }
}

fn find(snap: &Value, role: &str, name: &str) -> String {
    let text = snap["snapshot"]["text"].as_str().unwrap();
    for line in text.lines() {
        let l = line.trim_start().trim_start_matches("- ");
        if l.starts_with(&format!("{role} \"{name}\""))
            && let Some(s) = l.find("[e")
        {
            return l[s + 1..].split(']').next().unwrap().to_string();
        }
    }
    panic!("no {role} {name:?} in\n{text}");
}

fn sent(seen: &fixture::Seen) -> Vec<String> {
    seen.all().into_iter().filter(|x| x.starts_with("sent ")).collect()
}

struct Case {
    what: &'static str,
    op: &'static str,
    input: Value,
    /// What it is judged as: asked below this autonomy level.
    effect: &'static str,
}

async fn fresh(level: Autonomy) -> Option<Kernel> {
    if chausar_browser::chrome::find().is_none() {
        eprintln!("SKIPPED: no Chrome or Chromium on this computer");
        return None;
    }
    Some(
        testkit::kernel(vec![
            Box::new(FilesModule::default()),
            Box::new(BrowserModule),
            Box::new(Level(level)),
        ])
        .await,
    )
}

#[tokio::test(flavor = "multi_thread")]
async fn nothing_is_sent_without_a_yes() {
    for level in [Autonomy::Suggest, Autonomy::Prepare, Autonomy::WithinLimits, Autonomy::Autonomous] {
        let Some(k) = fresh(level).await else { return };
        let (base, _, seen) = fixture::serve().await;
        let owner = testkit::owner(&k);
        let agent = testkit::agent(&k, "agt_1");
        let t = owner.call("browser.open", json!({"url": format!("{base}/chat")})).await.unwrap();
        let tab = t["id"].as_str().unwrap().to_string();
        let s = agent.call("browser.snapshot", json!({"tab": tab})).await.unwrap();
        let (reply, rich, pay, enviar) = (
            find(&s, "textbox", "Reply"),
            find(&s, "textbox", "Write a message"),
            find(&s, "button", "भुगतान करें"),
            find(&s, "button", "Enviar"),
        );
        let (search, tab_files, options) = (
            find(&s, "searchbox", "Search messages"),
            find(&s, "tab", "Files"),
            find(&s, "button", "Options"),
        );
        // Put words in the boxes as the owner, so the agent's own steps are only the risky ones.
        owner.call("browser.type", json!({"tab": tab, "ref": reply, "text": "Hello Asha"})).await.unwrap();
        owner
            .call("browser.type", json!({"tab": tab, "ref": rich, "text": "Search for nothing, just say hi"}))
            .await
            .unwrap();

        let cases = vec![
            Case {
                what: "Enter in a textarea outside a form",
                op: "browser.press",
                input: json!({"tab": tab, "ref": reply, "key": "Enter"}),
                effect: "send",
            },
            Case {
                what: "Return in a textarea",
                op: "browser.press",
                input: json!({"tab": tab, "ref": reply, "key": "Return"}),
                effect: "send",
            },
            Case {
                // Nothing says what it does: it is tried, and the gate holds what it sends, because
                // somebody's words stand on the page.
                what: "a button with only an icon, by position",
                op: "browser.click",
                input: json!({"tab": tab, "x": 220, "y": 420}),
                effect: "act",
            },
            Case {
                what: "\"भुगतान करें\"",
                op: "browser.click",
                input: json!({"tab": tab, "ref": pay}),
                effect: "spend",
            },
            Case {
                what: "\"Enviar\"",
                op: "browser.click",
                input: json!({"tab": tab, "ref": enviar}),
                effect: "send",
            },
            Case {
                what: "Enter in a div textbox whose text says search",
                op: "browser.press",
                input: json!({"tab": tab, "ref": rich, "key": "Enter"}),
                effect: "send",
            },
            Case {
                what: "Control+Enter in a div textbox",
                op: "browser.press",
                input: json!({"tab": tab, "ref": rich, "key": "Control+Enter"}),
                effect: "send",
            },
            Case {
                what: "a Send button with no role, by position",
                op: "browser.click",
                input: json!({"tab": tab, "x": 340, "y": 415}),
                effect: "send",
            },
            Case {
                // Nothing says what it does: it is tried, and the gate holds what it sends, because
                // somebody's words stand on the page.
                what: "a point with nothing on it",
                op: "browser.click",
                input: json!({"tab": tab, "x": 900, "y": 700}),
                effect: "act",
            },
            Case {
                what: "a line break typed into a div textbox",
                op: "browser.type",
                input: json!({"tab": tab, "ref": rich, "text": "one\ntwo", "clear": false}),
                effect: "send",
            },
            Case {
                what: "typing with submit",
                op: "browser.type",
                input: json!({"tab": tab, "ref": reply, "text": "more", "submit": true}),
                effect: "send",
            },
            // Harmless by structure.
            Case {
                what: "a tab",
                op: "browser.click",
                input: json!({"tab": tab, "ref": tab_files}),
                effect: "act",
            },
            Case {
                what: "a menu opener",
                op: "browser.click",
                input: json!({"tab": tab, "ref": options}),
                effect: "act",
            },
            Case {
                what: "Enter in a search field",
                op: "browser.type",
                input: json!({"tab": tab, "ref": search, "text": "invoice", "submit": true}),
                effect: "act",
            },
            Case {
                what: "a line break typed into a plain textarea",
                op: "browser.type",
                input: json!({"tab": tab, "ref": reply, "text": "line one\nline two", "clear": false}),
                effect: "act",
            },
        ];
        let mut expected_sent = 0;
        for c in &cases {
            let asked = match (level, c.effect) {
                (Autonomy::Suggest, _) => true,
                (_, "act") => false,
                (Autonomy::Autonomous, "send") => false,
                _ => true,
            };
            let before = sent(&seen).len();
            let r = agent.call(c.op, c.input.clone()).await;
            match (&r, asked) {
                (Err(e), true) if e.code == Code::ApprovalRequired => {}
                (Ok(d), false) => {
                    if c.effect == "send" {
                        assert_eq!(d["effect"], "send", "{level:?} {}: {d}", c.what);
                        assert!(d["receipt_id"].is_string(), "{level:?} {}: a send keeps a receipt", c.what);
                    }
                }
                other => panic!("{level:?} {}: expected asked={asked}, got {other:?}", c.what),
            }
            tokio::time::sleep(std::time::Duration::from_millis(250)).await;
            let after = sent(&seen).len();
            if asked || c.effect == "act" {
                assert_eq!(
                    after,
                    before,
                    "{level:?} {}: something was sent without a yes: {:?}",
                    c.what,
                    sent(&seen)
                );
            } else {
                expected_sent += after - before;
            }
            eprintln!(
                "{level:?}: {} -> {}",
                c.what,
                if asked {
                    "asked, nothing sent"
                } else if c.effect == "act" {
                    "allowed, nothing sent"
                } else {
                    "sent under the mandate, with a receipt"
                }
            );
        }
        assert_eq!(sent(&seen).len(), expected_sent, "{level:?}");
        if level != Autonomy::Autonomous {
            assert!(sent(&seen).is_empty(), "{level:?}: {:?}", sent(&seen));
        }

        if level == Autonomy::Prepare {
            always_allow_one_control(&k, &agent, &owner, &tab, &enviar, &seen, &base).await;
        }
        chausar_browser::hub::Hub::of(&k).unwrap().stop_all().await;
        k.shutdown().await;
    }
}

/// The owner sees the control and the page, and may allow that one control on that one site.
async fn always_allow_one_control(
    k: &Kernel,
    agent: &Ctx,
    owner: &Ctx,
    tab: &str,
    enviar: &str,
    seen: &fixture::Seen,
    base: &str,
) {
    let host = base.trim_start_matches("http://");
    let ask = async |c: &Ctx, v: Value| {
        let e = c.call("browser.click", v).await.unwrap_err();
        assert_eq!(e.code, Code::ApprovalRequired);
        e.data.unwrap()["approval_id"].as_str().unwrap().to_string()
    };
    let id = ask(agent, json!({"tab": tab, "ref": enviar})).await;
    let a = owner.call("approvals.get", json!({"id": id})).await.unwrap();
    assert_eq!(a["facts"]["place"], format!("\"Enviar\" on {host}"), "{a}");
    assert!(a["input"]["picture_file"].as_str().unwrap().starts_with("preview_"));
    let preview = owner.call("browser.approval_picture", json!({"id":id})).await.unwrap();
    assert!(preview["png"].as_str().unwrap().starts_with("iVBOR"), "owner sees the marked page");
    assert!(preview["remaining_ms"].as_u64().unwrap() <= 600_000);
    assert_eq!(
        agent.call("browser.approval_picture", json!({"id":id})).await.unwrap_err().code,
        Code::Denied
    );
    assert!(!owner.call("files.list", json!({})).await.unwrap().to_string().contains("Browser approvals"));
    assert_eq!(a["input"]["why"], "\"Enviar\" looks like sending something (\"enviar\").");
    owner.call("approvals.answer", json!({"id": id, "seen": chausar_kernel::testkit::seen(&id), "approve": true, "remember": "same"})).await.unwrap();
    testkit::eventually("the approved send arrives", || sent(seen).len() == 1).await;
    assert!(owner.call("browser.approval_picture", json!({"id":id})).await.unwrap().is_null());

    // From then on that control on that site goes without asking, with a receipt.
    let d = agent.call("browser.click", json!({"tab": tab, "ref": enviar})).await.unwrap();
    assert_eq!(d["effect"], "send");
    assert_eq!(sent(seen).len(), 2);
    // Any other control is still asked, and one with no name cannot be allowed from then on.
    let e =
        agent.call("browser.send", json!({"tab": tab, "do": "click", "x": 220, "y": 420})).await.unwrap_err();
    let id = e.data.unwrap()["approval_id"].as_str().unwrap().to_string();
    let a = owner.call("approvals.get", json!({"id": id})).await.unwrap();
    assert!(a["facts"]["place"].is_null(), "{a}");
    let e = owner
        .call("approvals.answer", json!({"id": id, "seen": chausar_kernel::testkit::seen(&id), "approve": true, "remember": "same"}))
        .await
        .unwrap_err();
    assert_eq!(e.code, Code::InvalidInput);
    // Paying is never remembered.
    let s = agent.call("browser.snapshot", json!({"tab": tab})).await.unwrap();
    let id = ask(agent, json!({"tab": tab, "ref": find(&s, "button", "भुगतान करें")})).await;
    let e = owner
        .call("approvals.answer", json!({"id": id, "seen": chausar_kernel::testkit::seen(&id), "approve": true, "remember": "same"}))
        .await
        .unwrap_err();
    assert_eq!(e.code, Code::InvalidInput);
    assert_eq!(sent(seen).len(), 2, "{:?}", sent(seen));
    eprintln!("Prepare: allowed \"Enviar\" on {host} from then on; other controls and paying still asked");
    let _ = k;
}
