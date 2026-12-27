//! The files module against the real kernel: disk, versions, trash, search, snapshots, archives,
//! documents, terminals, git and HTTP.

use chausar_files::FilesModule;
use chausar_kernel::{Code, Kernel, testkit};
use serde_json::{Value, json};

async fn kernel() -> Kernel {
    testkit::kernel(vec![Box::new(FilesModule::default())]).await
}
async fn call(k: &Kernel, op: &str, input: Value) -> chausar_kernel::Result<Value> {
    testkit::owner(k).call(op, input).await
}
fn ws_dir(k: &Kernel) -> std::path::PathBuf {
    k.home().root().join("files").join(testkit::first_workspace(k))
}

#[tokio::test]
async fn machines_are_sound() {
    use chausar_kernel::machine::describe;
    assert!(describe::<chausar_files::model::FileMachine>().audit().is_empty());
    assert!(describe::<chausar_files::terminals::TerminalMachine>().audit().is_empty());
}

#[tokio::test]
async fn write_read_version_trash_restore() {
    let k = kernel().await;
    let f = call(&k, "files.write", json!({"path": "Notes/plan.md", "text": "# Plan\nv1"})).await.unwrap();
    assert_eq!(f["version"], 1);
    assert!(ws_dir(&k).join("Notes/plan.md").is_file(), "a real file on disk");
    let id = f["id"].as_str().unwrap().to_string();
    let f2 =
        call(&k, "files.write", json!({"path": "notes/PLAN.md", "text": "# Plan\nv2", "expect_version": 1}))
            .await
            .unwrap();
    assert_eq!(f2["id"], id.as_str(), "same file whatever the case");
    assert_eq!(f2["version"], 2);
    let stale = call(&k, "files.write", json!({"path": "Notes/plan.md", "text": "x", "expect_version": 1}))
        .await
        .unwrap_err();
    assert_eq!(stale.code, Code::Conflict);
    let r = call(&k, "files.read", json!({"id": id, "version": 1})).await.unwrap();
    assert_eq!(r["text"], "# Plan\nv1");

    // Someone edits it in another program.
    std::fs::write(ws_dir(&k).join("Notes/plan.md"), "# Plan\nfrom outside").unwrap();
    let r = call(&k, "files.read", json!({"path": "Notes/plan.md"})).await.unwrap();
    assert_eq!(r["text"], "# Plan\nfrom outside");
    assert_eq!(r["file"]["by"], "outside");
    let v = call(&k, "files.versions", json!({"id": id})).await.unwrap();
    assert_eq!(v.as_array().unwrap().len(), 3);

    call(&k, "files.remove", json!({"path": "Notes"})).await.unwrap();
    assert!(!ws_dir(&k).join("Notes").exists());
    assert_eq!(call(&k, "files.trash", json!({})).await.unwrap().as_array().unwrap().len(), 1);
    let back = call(&k, "files.restore", json!({"id": id})).await.unwrap();
    assert_eq!(back["state"], "live");
    assert_eq!(std::fs::read_to_string(ws_dir(&k).join("Notes/plan.md")).unwrap(), "# Plan\nfrom outside");
    let old = call(&k, "files.restore", json!({"id": id, "version": 1})).await.unwrap();
    assert_eq!(old["version"], 4);
    assert_eq!(std::fs::read_to_string(ws_dir(&k).join("Notes/plan.md")).unwrap(), "# Plan\nv1");

    // Gone for good only from the trash.
    assert_eq!(call(&k, "files.purge", json!({"id": id})).await.unwrap_err().code, Code::NotAllowedNow);
    call(&k, "files.remove", json!({"path": "Notes/plan.md"})).await.unwrap();
    call(&k, "files.purge", json!({"id": id})).await.unwrap();
    assert_eq!(call(&k, "files.restore", json!({"id": id})).await.unwrap_err().code, Code::NotAllowedNow);
}

#[tokio::test]
async fn paths_cannot_escape() {
    let k = kernel().await;
    for p in ["../evil.txt", "/../../etc/passwd", "a/../../b", "C:/x", "~/x"] {
        let e = call(&k, "files.write", json!({"path": p, "text": "x"})).await.unwrap_err();
        assert_eq!(e.code, Code::InvalidInput, "{p}");
    }
    #[cfg(unix)]
    {
        std::fs::create_dir_all(ws_dir(&k)).unwrap();
        std::os::unix::fs::symlink(std::env::temp_dir(), ws_dir(&k).join("out")).unwrap();
        let e = call(&k, "files.write", json!({"path": "out/x.txt", "text": "x"})).await.unwrap_err();
        assert_eq!(e.code, Code::Denied);
        let list = call(&k, "files.list", json!({})).await.unwrap();
        assert!(list.as_array().unwrap().iter().all(|e| e["name"] != "out"), "links are not listed");
    }
}

#[tokio::test]
async fn move_copy_search_and_snapshots() {
    let k = kernel().await;
    call(
        &k,
        "files.write",
        json!({"path": "Clients/Asha/brief.txt", "text": "Wedding photography in Pune, budget ₹80,000"}),
    )
    .await
    .unwrap();
    call(&k, "files.write", json!({"path": "Clients/Asha/हिंदी.txt", "text": "नमस्ते दुनिया"})).await.unwrap();
    let moved =
        call(&k, "files.move", json!({"from": "Clients/Asha", "to": "Archive/Asha Rao"})).await.unwrap();
    assert_eq!(moved.as_array().unwrap().len(), 2);
    let hits = call(&k, "files.search", json!({"query": "photography pune"})).await.unwrap();
    assert_eq!(hits[0]["file"]["path"], "Archive/Asha Rao/brief.txt");
    assert!(hits[0]["snippet"].as_str().unwrap().contains("[photography]"));
    let names = call(&k, "files.search", json!({"query": "asha bri", "names_only": true})).await.unwrap();
    assert_eq!(names.as_array().unwrap().len(), 1);
    assert_eq!(names[0]["file"]["path"], "Archive/Asha Rao/brief.txt");
    assert_eq!(names[0]["snippet"], "");
    for query in ["photography", "brief photography", "Clients", "नमस्ते"] {
        let bodies = call(&k, "files.search", json!({"query": query, "names_only": true})).await.unwrap();
        assert_eq!(bodies, json!([]));
    }
    let hindi = call(&k, "files.search", json!({"query": "नमस्ते"})).await.unwrap();
    assert_eq!(hindi.as_array().unwrap().len(), 1, "{hindi}");
    // Whole words, vowel signs included, are matched and marked.
    assert!(hindi[0]["snippet"].as_str().unwrap().contains("[नमस्ते]"), "{hindi}");
    let part = call(&k, "files.search", json!({"query": "दुनि"})).await.unwrap();
    assert!(part[0]["snippet"].as_str().unwrap().contains("[दुनिया]"), "{part}");

    call(&k, "files.copy", json!({"from": "Archive/Asha Rao/brief.txt", "to": "brief copy.txt"}))
        .await
        .unwrap();
    let snap = call(&k, "files.snapshot", json!({"path": "Archive", "label": "before edits"})).await.unwrap();
    call(&k, "files.write", json!({"path": "Archive/Asha Rao/brief.txt", "text": "changed"})).await.unwrap();
    call(&k, "files.write", json!({"path": "Archive/new.txt", "text": "added later"})).await.unwrap();
    let r = call(&k, "files.snapshot_restore", json!({"id": snap["id"]})).await.unwrap();
    assert_eq!(
        (r["restored"].as_u64(), r["trashed"].as_u64(), r["unchanged"].as_u64()),
        (Some(1), Some(1), Some(1))
    );
    assert!(
        std::fs::read_to_string(ws_dir(&k).join("Archive/Asha Rao/brief.txt")).unwrap().contains("₹80,000")
    );
    assert!(!ws_dir(&k).join("Archive/new.txt").exists());
}

#[tokio::test]
async fn export_import_and_hostile_zips() {
    let k = kernel().await;
    call(&k, "files.write", json!({"path": "Site/index.html", "text": "<h1>Hi</h1>"})).await.unwrap();
    call(&k, "files.write", json!({"path": "Site/css/a.css", "text": "h1{}"})).await.unwrap();
    let zip = call(&k, "files.export", json!({"path": "Site"})).await.unwrap();
    assert!(zip["path"].as_str().unwrap().starts_with("Exports/Site "));
    let imp = call(&k, "files.import", json!({"id": zip["id"], "into": "Copy"})).await.unwrap();
    assert_eq!(imp["files"].as_array().unwrap().len(), 2);
    assert_eq!(std::fs::read_to_string(ws_dir(&k).join("Copy/css/a.css")).unwrap(), "h1{}");

    // A zip that tries to write outside the folder.
    let mut buf = std::io::Cursor::new(Vec::new());
    {
        use std::io::Write;
        let mut z = zip::ZipWriter::new(&mut buf);
        let o = zip::write::SimpleFileOptions::default();
        z.start_file("../../escape.txt", o).unwrap();
        z.write_all(b"bad").unwrap();
        z.start_file("ok/fine.txt", o).unwrap();
        z.write_all(b"good").unwrap();
        z.finish().unwrap();
    }
    use base64::Engine;
    let b64 = base64::engine::general_purpose::STANDARD.encode(buf.into_inner());
    let evil = call(&k, "files.write", json!({"path": "evil.zip", "base64": b64})).await.unwrap();
    let imp = call(&k, "files.import", json!({"id": evil["id"], "into": "Unpacked"})).await.unwrap();
    assert_eq!(imp["files"].as_array().unwrap().len(), 1);
    assert_eq!(imp["skipped"].as_array().unwrap().len(), 1);
    assert!(!k.home().root().join("files/escape.txt").exists() && !ws_dir(&k).join("escape.txt").exists());
}

#[tokio::test]
async fn quota_is_enforced() {
    let k = kernel().await;
    call(&k, "files.set_quota", json!({"bytes": 1024 * 1024 + 10})).await.unwrap();
    call(&k, "files.write", json!({"path": "a.bin", "text": "x".repeat(1024 * 1024)})).await.unwrap();
    let e = call(&k, "files.write", json!({"path": "b.bin", "text": "y".repeat(100)})).await.unwrap_err();
    assert_eq!(e.code, Code::BudgetExceeded);
    // Identical content costs nothing more.
    call(&k, "files.write", json!({"path": "c.bin", "text": "x".repeat(1024 * 1024)})).await.unwrap();
}

#[tokio::test]
async fn documents_round_trip() {
    let k = kernel().await;
    let resume = "# Asha Rao\n\nPune · asha@example.com · +91 90000 00000\n\n## Experience\n\n### Lead designer, Studio Kala\n\n2021 to now\n\n- Led **12** brand projects\n- Grew revenue to ₹40,00,000\n\n## Languages\n\nहिंदी, English\n\n| Service | Fee |\n|---|--:|\n| Logo | ₹25,000 |\n| Website | ₹1,20,000 |\n";
    let docx = call(
        &k,
        "documents.make",
        json!({"path": "Out/resume", "format": "docx", "content": resume, "style": "resume"}),
    )
    .await
    .unwrap();
    assert_eq!(docx["path"], "Out/resume.docx");
    assert!(docx["mime"].as_str().unwrap().contains("wordprocessingml"));
    let t = call(&k, "documents.text", json!({"file_id": docx["id"]})).await.unwrap();
    let text = t["text"].as_str().unwrap();
    assert!(text.contains("Asha Rao") && text.contains("₹40,00,000") && text.contains("हिंदी"), "{text}");
    assert_eq!(t["untrusted"], true);

    let xlsx =
        call(&k, "documents.make", json!({"path": "Out/fees.xlsx", "format": "xlsx", "content": resume}))
            .await
            .unwrap();
    let t = call(&k, "documents.text", json!({"file_id": xlsx["id"]})).await.unwrap();
    assert!(t["text"].as_str().unwrap().contains("120000"), "{t}");

    let html = call(
        &k,
        "documents.make",
        json!({"path": "Out/resume.html", "format": "html", "content": resume, "style": "resume"}),
    )
    .await
    .unwrap();
    let r = call(&k, "files.read", json!({"id": html["id"]})).await.unwrap();
    let page = r["text"].as_str().unwrap();
    assert!(page.contains("lang=\"hi\"") && page.contains("<td class=\"r\">₹1,20,000</td>"));
    let no_script = call(
        &k,
        "documents.make",
        json!({"path": "Out/x.html", "format": "html", "content": "<script>alert(1)</script>"}),
    )
    .await
    .unwrap();
    assert!(
        !call(&k, "files.read", json!({"id": no_script["id"]})).await.unwrap()["text"]
            .as_str()
            .unwrap()
            .contains("<script>")
    );

    let png = call(&k, "files.write", json!({"path": "scan.png", "base64": "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNkYPhfDwAChwGA60e6kgAAAABJRU5ErkJggg=="})).await.unwrap();
    let t = call(&k, "documents.text", json!({"file_id": png["id"]})).await.unwrap();
    assert!(t["note"].as_str().unwrap().contains("no text layer"));
    // Office files are indexed for search by a background job.
    testkit::eventually("docx indexed", || {
        let n: i64 = k
            .db()
            .read(|c| {
                Ok(c.query_row("SELECT count(*) FROM files_fts WHERE files_fts MATCH '\"Kala\"'", [], |r| {
                    r.get(0)
                })?)
            })
            .unwrap();
        n > 0
    })
    .await;
}

#[tokio::test]
async fn terminals_run_in_a_clean_environment() {
    // Cargo gives the test process its own variables; none may reach the child.
    assert!(std::env::var("CARGO_PKG_NAME").is_ok());
    let k = kernel().await;
    call(&k, "files.mkdir", json!({"path": "work"})).await.unwrap();
    let t = call(
        &k,
        "terminals.run",
        json!({"command": "pwd; echo token=[$CARGO_PKG_NAME]; printf 'नमस्ते\\n'", "cwd": "work"}),
    )
    .await
    .unwrap();
    let id = t["id"].as_str().unwrap().to_string();
    testkit::eventually("process exits", || {
        k.db()
            .read(|c| {
                Ok(c.query_row("SELECT state FROM terminals WHERE id=?", [&id], |r| r.get::<_, String>(0))?)
            })
            .unwrap()
            == "exited"
    })
    .await;
    let logs = call(&k, "terminals.logs", json!({"id": id})).await.unwrap();
    let logs = logs.as_str().unwrap();
    assert!(logs.contains("token=[]"), "secret leaked: {logs}");
    assert!(logs.contains("/work") && logs.contains("नमस्ते"), "{logs}");

    let sh = call(&k, "terminals.open", json!({"cols": 80, "rows": 24})).await.unwrap();
    let sid = sh["id"].as_str().unwrap().to_string();
    let mut sig = k.signals();
    call(&k, "terminals.input", json!({"id": sid, "data": "echo hello-$((40+2))\r"})).await.unwrap();
    let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(10);
    let mut seen = String::new();
    while !seen.contains("hello-42") {
        let s = tokio::time::timeout_at(deadline, sig.recv()).await.expect("output arrives").unwrap();
        if s.channel == sid && s.kind == "output" {
            seen.push_str(s.data["data"].as_str().unwrap());
        }
    }
    call(&k, "terminals.resize", json!({"id": sid, "cols": 120, "rows": 40})).await.unwrap();
    let again = call(&k, "terminals.get", json!({"id": sid})).await.unwrap();
    assert!(again["scrollback"].as_str().unwrap().contains("hello-42"), "scrollback survives a reconnect");
    let stopped = call(&k, "terminals.close", json!({"id": sid})).await.unwrap();
    assert_eq!(stopped["state"], "stopped");
}

#[tokio::test]
async fn git_status_diff_commit() {
    let k = kernel().await;
    call(&k, "files.write", json!({"path": "repo/readme.md", "text": "one\n"})).await.unwrap();
    let dir = ws_dir(&k).join("repo");
    assert!(
        std::process::Command::new("git").args(["init", "-q"]).current_dir(&dir).status().unwrap().success()
    );
    let st = call(&k, "files.git_status", json!({"path": "repo"})).await.unwrap();
    assert_eq!(st["changes"][0]["code"], "??");
    let c = call(&k, "files.git_commit", json!({"path": "repo", "message": "First"})).await.unwrap();
    assert_eq!(c["summary"], "First");
    call(&k, "files.write", json!({"path": "repo/readme.md", "text": "two\n"})).await.unwrap();
    let d = call(&k, "files.git_diff", json!({"path": "repo"})).await.unwrap();
    assert!(d.as_str().unwrap().contains("+two"));
    let list = call(&k, "files.list", json!({})).await.unwrap();
    assert_eq!(list[0]["repository"], true);
    assert_eq!(call(&k, "files.remove", json!({"path": "repo"})).await.unwrap_err().code, Code::Denied);
}

#[tokio::test]
async fn outside_changes_are_noticed_by_the_watcher() {
    let k = kernel().await;
    std::fs::create_dir_all(ws_dir(&k).join("Inbox")).unwrap();
    // Let the watcher settle on the new folder.
    tokio::time::sleep(std::time::Duration::from_millis(300)).await;
    std::fs::write(ws_dir(&k).join("Inbox/dropped.txt"), "from a sync client").unwrap();
    testkit::eventually("watcher records it", || {
        k.db()
            .read(|c| {
                Ok(c.query_row("SELECT count(*) FROM files WHERE path='Inbox/dropped.txt'", [], |r| {
                    r.get::<_, i64>(0)
                })?)
            })
            .unwrap()
            == 1
    })
    .await;
}

#[tokio::test]
async fn upload_and_download_over_http() {
    use chausar_server::Routes;
    let k = kernel().await;
    let token = chausar_server::owner_token(&k).unwrap();
    let ws = testkit::first_workspace(&k);
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let app = chausar_files::FileRoutes.routes(&k);
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    let http = reqwest::Client::new();
    let base = format!("http://{addr}");

    let up: Value = http
        .post(format!("{base}/files?ws={ws}&path=Uploads/rates.csv"))
        .bearer_auth(&token)
        .body("item,fee\nlogo,25000\n")
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let id = up["ok"][0]["id"].as_str().unwrap().to_string();
    assert_eq!(up["ok"][0]["mime"], "text/csv");
    let no = http.post(format!("{base}/files?ws={ws}&path=x.txt")).body("x").send().await.unwrap();
    assert_eq!(no.status(), 401);
    let form = reqwest::multipart::Form::new()
        .part("file", reqwest::multipart::Part::bytes(b"%PDF-1.4 tiny".to_vec()).file_name("scan.pdf"));
    let mp: Value = http
        .post(format!("{base}/files?ws={ws}&path=Uploads"))
        .bearer_auth(&token)
        .multipart(form)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(mp["ok"][0]["path"], "Uploads/scan.pdf");

    assert_eq!(http.get(format!("{base}/files/{id}?ws={ws}")).send().await.unwrap().status(), 401);
    let got = http.get(format!("{base}/files/{id}?ws={ws}")).bearer_auth(&token).send().await.unwrap();
    assert_eq!(got.headers()["content-type"], "text/csv");
    assert_eq!(got.text().await.unwrap(), "item,fee\nlogo,25000\n");
    let link = call(&k, "files.link", json!({"id": id, "minutes": 5})).await.unwrap();
    let url = link["url"].as_str().unwrap();
    let ranged = http.get(format!("{base}{url}")).header("range", "bytes=0-3").send().await.unwrap();
    assert_eq!(ranged.status(), 206);
    assert_eq!(ranged.text().await.unwrap(), "item");
    let forged = url.replace("sig=", "sig=0");
    assert_eq!(http.get(format!("{base}{forged}")).send().await.unwrap().status(), 404);
    let p = call(&k, "files.preview", json!({"id": id})).await.unwrap();
    assert_eq!(p["kind"], "table");
    assert_eq!(p["rows"][1][1], "25000");
}

#[tokio::test]
async fn forgetting_a_person_lists_the_owners_files_and_clears_what_chausar_made() {
    let k = kernel().await;
    let ws = testkit::first_workspace(&k);
    call(&k, "files.write", json!({"path": "Clients/Asha Rao.txt", "text": "Plain notes"})).await.unwrap();
    call(&k, "files.write", json!({"path": "brief.txt", "text": "Call asha rao on asha@example.in"}))
        .await
        .unwrap();
    call(&k, "files.write", json!({"path": "other.txt", "text": "Nothing about anyone"})).await.unwrap();
    let t = call(&k, "terminals.run", json!({"command": "echo meeting Asha Rao"})).await.unwrap();
    let id = t["id"].as_str().unwrap().to_string();
    testkit::eventually("process exits", || {
        k.db()
            .read(|c| {
                Ok(c.query_row("SELECT state FROM terminals WHERE id=?", [&id], |r| r.get::<_, String>(0))?)
            })
            .unwrap()
            == "exited"
    })
    .await;
    let disk = |p: &str| std::fs::read_to_string(k.home().dir("files").unwrap().join(&ws).join(p)).unwrap();
    let before = disk("brief.txt");

    let f = chausar_kernel::Forget {
        workspace_id: ws.clone(),
        record_id: "obj_asha".into(),
        addresses: vec!["asha@example.in".into()],
        names: vec!["Asha Rao".into()],
        ..Default::default()
    };
    let out = k.forget("owner", &f).unwrap();
    let kept: Vec<&str> = out.kept.iter().map(|x| x.what.as_str()).collect();
    assert!(kept.contains(&"Clients/Asha Rao.txt") && kept.contains(&"brief.txt"), "{kept:?}");
    assert!(!kept.iter().any(|w| w.contains("other.txt")), "{kept:?}");

    // The owner's files are untouched; the search text and the terminal log are cleared.
    assert_eq!(disk("brief.txt"), before);
    let found = call(&k, "files.search", json!({"query": "asha"})).await.unwrap();
    assert!(found.as_array().unwrap().is_empty(), "{found}");
    let log = call(&k, "terminals.logs", json!({"id": id})).await.unwrap();
    assert!(
        !log.as_str().unwrap().contains("Asha Rao") && log.as_str().unwrap().contains("[forgotten]"),
        "{log}"
    );
    let term = call(&k, "terminals.get", json!({"id": id})).await.unwrap();
    assert!(!term["terminal"]["command"].as_str().unwrap().contains("Asha"), "{term}");
    assert!(!term["scrollback"].as_str().unwrap().contains("Asha Rao"), "{term}");
}
