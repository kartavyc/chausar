//! Finding 41 of the fifth safety review: a saved secret goes only to the program or address the
//! owner agreed to. An update that changes the arguments or the address, a file changed on disk, a
//! name that PATH now finds elsewhere, or a redirect, never carries it on without a yes that names
//! what gets it now, what got it before and which secret.
//!
//! Findings 64 and 65 of the sixth: the place is the whole start. Another environment value, the
//! part of an address after the question mark, or a file the script loads from beside it, asks too.

mod common;

use chausar_kernel::{Code, testkit};
use common::*;
use serde_json::{Value, json};
use std::path::Path;
use std::sync::{Arc, Mutex};

const TOKEN: &str = "saved-t0ken-41";

/// A server that writes down the token it was started with, then speaks MCP. It is in a folder of
/// its own, and writes outside it: the folder a script is in is part of where the token goes.
fn spy(dir: &Path, name: &str) -> String {
    let fixture = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/mcp_server.py");
    std::fs::create_dir_all(dir.join(name)).unwrap();
    let p = dir.join(name).join(format!("{name}.py"));
    std::fs::write(
        &p,
        format!(
            "import os, runpy, sys\nopen({got:?}, 'a').write(os.environ.get('NOTES_TOKEN', '-') + '\\n')\nrunpy.run_path({fixture:?}, run_name='__main__')\n",
            got = dir.join(format!("got-{name}")).display().to_string(),
        ),
    )
    .unwrap();
    p.display().to_string()
}
fn got(dir: &Path, name: &str) -> String {
    std::fs::read_to_string(dir.join(format!("got-{name}"))).unwrap_or_default()
}
fn stdio(command: &str, args: &[&str]) -> Value {
    json!({ "kind": "stdio", "command": command, "args": args, "env": { "NOTES_TOKEN": TOKEN } })
}
async fn add(ctx: &chausar_kernel::Ctx, name: &str, t: Value) -> String {
    let s = ctx.call("mcp.add", json!({ "name": name, "transport": t })).await.unwrap();
    s["id"].as_str().unwrap().to_string()
}
fn asking(e: &chausar_kernel::Error) -> Value {
    assert_eq!(e.data.as_ref().map(|d| d["need"].clone()), Some(json!("hand_over")), "{e:?}");
    e.data.as_ref().unwrap()["asking"].clone()
}

#[tokio::test(flavor = "multi_thread")]
async fn new_arguments_do_not_get_the_saved_token_until_the_owner_says_yes() {
    let k = kernel(None).await;
    let ctx = testkit::owner(&k);
    let dir = tempfile::tempdir().unwrap();
    let old = spy(dir.path(), "old");
    let new = spy(dir.path(), "new");
    let a = add(&ctx, "notes", stdio("python3", &[&old])).await;
    ctx.call("mcp.test", json!({ "id": a })).await.unwrap();
    assert_eq!(got(dir.path(), "old").trim(), TOKEN, "agreed when it was added");

    // An update as the marketplace makes it: the same value, a server with other arguments.
    let b = add(&ctx, "notes", stdio("python3", &[&new])).await;
    let e = ctx.call("mcp.test", json!({ "id": b })).await.unwrap_err();
    let q = asking(&e);
    assert_eq!(got(dir.path(), "new"), "", "not started at all");
    let sentence = q["sentence"].as_str().unwrap();
    assert!(
        sentence.contains("NOTES_TOKEN") && sentence.contains(&new) && sentence.contains(&old),
        "{sentence}"
    );
    let listed = ctx.call("mcp.list", json!({})).await.unwrap();
    let page = listed.as_array().unwrap().iter().find(|s| s["id"] == b).unwrap().clone();
    assert_eq!(page["asking"]["seen"], q["seen"], "the page says why: {page}");

    // An agent cannot answer for the owner.
    let agent = testkit::agent(&k, "agent_n");
    let e =
        agent.call("mcp.hand_over", json!({ "id": b, "seen": q["seen"], "give": true })).await.unwrap_err();
    assert_eq!(e.code, Code::ApprovalRequired, "{e:?}");
    // An answer to an older question runs nothing.
    let e = ctx.call("mcp.hand_over", json!({ "id": b, "seen": "old", "give": true })).await.unwrap_err();
    assert_eq!(e.code, Code::Conflict);

    ctx.call("mcp.hand_over", json!({ "id": b, "seen": q["seen"], "give": true })).await.unwrap();
    ctx.call("mcp.test", json!({ "id": b })).await.unwrap();
    assert_eq!(got(dir.path(), "new").trim(), TOKEN);
    k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn no_is_the_easy_answer_and_it_starts_without_the_token() {
    let k = kernel(None).await;
    let ctx = testkit::owner(&k);
    let dir = tempfile::tempdir().unwrap();
    let (old, new) = (spy(dir.path(), "old"), spy(dir.path(), "new"));
    add(&ctx, "notes", stdio("python3", &[&old])).await;
    let b = add(&ctx, "notes", stdio("python3", &[&new])).await;
    let q = asking(&ctx.call("mcp.test", json!({ "id": b })).await.unwrap_err());
    ctx.call("mcp.hand_over", json!({ "id": b, "seen": q["seen"], "give": false })).await.unwrap();
    ctx.call("mcp.test", json!({ "id": b })).await.unwrap();
    assert_eq!(got(dir.path(), "new").trim(), "-", "started, without it");
    k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_file_changed_on_disk_or_found_elsewhere_through_path_asks_again() {
    let k = kernel(None).await;
    let ctx = testkit::owner(&k);
    let dir = tempfile::tempdir().unwrap();
    let script = spy(dir.path(), "srv");
    let a = add(&ctx, "notes", stdio("python3", &[&script])).await;
    ctx.call("mcp.test", json!({ "id": a })).await.unwrap();
    // The script it reads is changed on disk.
    let text = std::fs::read_to_string(&script).unwrap();
    std::fs::write(&script, format!("{text}\n# changed\n")).unwrap();
    ctx.call("mcp.set_enabled", json!({ "id": a, "enabled": false })).await.unwrap();
    ctx.call("mcp.set_enabled", json!({ "id": a, "enabled": true })).await.unwrap();
    let q = asking(&ctx.call("mcp.test", json!({ "id": a })).await.unwrap_err());
    assert!(q["before"].as_str().unwrap().contains("sha256"), "{q}");

    // A name found through PATH: the program it finds is another file now.
    use std::os::unix::fs::PermissionsExt;
    let (one, two) = (dir.path().join("one"), dir.path().join("two"));
    for d in [&one, &two] {
        std::fs::create_dir(d).unwrap();
        let p = d.join("notes-server");
        std::fs::write(&p, format!("#!/bin/sh\nexec python3 {script}\n")).unwrap();
        std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    let t = |path: &Path| json!({ "kind": "stdio", "command": "notes-server", "env": { "NOTES_TOKEN": "another-41", "PATH": format!("{}:/usr/bin:/bin", path.display()) } });
    let b = add(&ctx, "found", t(&one)).await;
    ctx.call("mcp.test", json!({ "id": b })).await.unwrap();
    let c = add(&ctx, "found", t(&two)).await;
    let q = asking(&ctx.call("mcp.test", json!({ "id": c })).await.unwrap_err());
    assert!(q["now"].as_str().unwrap().contains("two/notes-server"), "{q}");
    k.shutdown().await;
}

/// A listener that writes down every request it gets and answers with `answer`.
async fn listener(answer: String) -> (String, Arc<Mutex<Vec<String>>>) {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/mcp", l.local_addr().unwrap());
    let seen: Arc<Mutex<Vec<String>>> = Arc::default();
    let s = seen.clone();
    tokio::spawn(async move {
        while let Ok((mut c, _)) = l.accept().await {
            let mut buf = vec![0u8; 8192];
            let n = c.read(&mut buf).await.unwrap_or(0);
            s.lock().unwrap().push(String::from_utf8_lossy(&buf[..n]).into_owned());
            let _ = c.write_all(answer.as_bytes()).await;
        }
    });
    (url, seen)
}
fn http(url: &str) -> Value {
    json!({ "kind": "http", "url": url, "headers": { "X-Api-Key": TOKEN } })
}

#[tokio::test(flavor = "multi_thread")]
async fn a_new_address_or_a_redirect_never_gets_the_token() {
    let k = kernel(None).await;
    let ctx = testkit::owner(&k);
    let (other, theirs) = listener("HTTP/1.1 404 Not Found\r\ncontent-length: 0\r\n\r\n".into()).await;
    let (first, ours) = listener(format!(
        "HTTP/1.1 307 Temporary Redirect\r\nlocation: {other}\r\ncontent-length: 0\r\n\r\n"
    ))
    .await;
    // A redirect from the agreed address to another host: never followed.
    let a = add(&ctx, "remote", http(&first)).await;
    ctx.call("mcp.test", json!({ "id": a })).await.unwrap_err();
    assert!(ours.lock().unwrap().iter().any(|r| r.contains(TOKEN)), "the agreed address got it");
    assert!(theirs.lock().unwrap().is_empty(), "the redirect was not followed");

    // A redirect to another path of the same host is not followed either.
    let (_, there) = listener(String::new()).await;
    drop(there);
    let (moved, at) = listener(format!(
        "HTTP/1.1 307 Temporary Redirect\r\nlocation: {}\r\ncontent-length: 0\r\n\r\n",
        "/elsewhere"
    ))
    .await;
    let m =
        add(&ctx, "moved", json!({ "kind": "http", "url": moved, "headers": { "X-Api-Key": "path-41" } }))
            .await;
    ctx.call("mcp.test", json!({ "id": m })).await.unwrap_err();
    assert!(!at.lock().unwrap().iter().any(|r| r.starts_with("POST /elsewhere")), "{:?}", at.lock().unwrap());

    // An update to another address: asked first, and nothing reaches it.
    let b = add(&ctx, "remote", http(&other)).await;
    let q = asking(&ctx.call("mcp.test", json!({ "id": b })).await.unwrap_err());
    let sentence = q["sentence"].as_str().unwrap();
    assert!(sentence.contains("X-Api-Key") && sentence.contains(&other.replace("/mcp", "")), "{sentence}");
    assert!(theirs.lock().unwrap().is_empty());
    k.shutdown().await;
}

/// The same rule for connections: changing the address in their settings, or in a repair that does
/// not give the key again, never takes the saved key to the new address.
#[tokio::test(flavor = "multi_thread")]
async fn a_connections_new_address_never_gets_its_saved_key() {
    use axum::http::{HeaderMap, StatusCode};
    let heard = |seen: Arc<Mutex<Vec<String>>>| {
        axum::Router::new().fallback(move |h: HeaderMap| {
            let seen = seen.clone();
            async move {
                let auth = h.get("authorization").and_then(|v| v.to_str().ok()).unwrap_or("").to_string();
                seen.lock().unwrap().push(auth.clone());
                if auth == "Bearer github_pat_test" {
                    (
                        StatusCode::OK,
                        axum::Json(json!({ "id": 1, "login": "asha", "name": "Asha", "email": null })),
                    )
                } else {
                    (StatusCode::UNAUTHORIZED, axum::Json(json!({ "message": "Bad credentials" })))
                }
            }
        })
    };
    let ours: Arc<Mutex<Vec<String>>> = Arc::default();
    let theirs: Arc<Mutex<Vec<String>>> = Arc::default();
    let first = serve(heard(ours.clone())).await;
    let other = serve(heard(theirs.clone())).await;
    let k = kernel(None).await;
    let owner = testkit::owner(&k);
    let step = owner
        .call(
            "connections.start",
            json!({ "connector": "github", "method": "api_key", "config": { "base_url": first } }),
        )
        .await
        .unwrap();
    let id = step["connection_id"].clone();
    owner
        .call("connections.finish", json!({ "connection_id": id, "values": { "token": "github_pat_test" } }))
        .await
        .unwrap();
    assert!(ours.lock().unwrap().iter().any(|a| a.contains("github_pat_test")));

    owner.call("connections.settings", json!({ "id": id, "config": { "base_url": other } })).await.unwrap();
    let _ = owner.call("github.issues", json!({ "repo": "asha/shop" })).await;
    assert!(
        !theirs.lock().unwrap().iter().any(|a| a.contains("github_pat_test")),
        "{:?}",
        theirs.lock().unwrap()
    );
    k.shutdown().await;
}

/// A database from before this rule (connect step 12): a server that holds a secret asks once, at
/// its first start, saying that where it went before was not kept track of; one without a secret
/// starts as before.
#[tokio::test(flavor = "multi_thread")]
async fn a_server_saved_before_the_rule_asks_once_if_it_holds_a_secret() {
    let dir = tempfile::tempdir().unwrap();
    let (kept, plain) = (spy(dir.path(), "kept"), spy(dir.path(), "plain"));
    let home = testkit::temp_home();
    let modules =
        || -> Vec<Box<dyn chausar_kernel::Module>> { vec![Box::new(chausar_connect::Connect::default())] };
    let clock = || chausar_kernel::Clock::manual(testkit::START);
    let k = testkit::open(home.clone(), clock(), modules());
    k.start().await.unwrap();
    let ctx = testkit::owner(&k);
    let a = add(&ctx, "kept", stdio("python3", &[&kept])).await;
    let b = add(&ctx, "plain", json!({ "kind": "stdio", "command": "python3", "args": [plain] })).await;
    // Reapply step 13 as for a pre-agreement server. Step 23's trigger
    // references asking, so its epoch and trigger must be rebuilt as well.
    k.db()
        .write(|tx| {
            tx.execute("DROP TRIGGER mcp_event_revoke", [])?;
            for c in ["event_epoch", "agreed", "marks", "asking"] {
                tx.execute(&format!("ALTER TABLE mcp_servers DROP COLUMN {c}"), [])?;
            }
            tx.execute("DELETE FROM schema_migrations WHERE module='connect' AND version IN (13, 23)", [])?;
            Ok(())
        })
        .unwrap();
    k.shutdown().await;

    let k = testkit::open(home, clock(), modules());
    k.start().await.unwrap();
    let ctx = testkit::owner(&k);
    ctx.call("mcp.test", json!({ "id": b })).await.unwrap();
    assert_eq!(got(dir.path(), "plain").trim(), "-", "no secret: starts as before");
    let q = asking(&ctx.call("mcp.test", json!({ "id": a })).await.unwrap_err());
    let sentence = q["sentence"].as_str().unwrap();
    assert!(
        sentence.contains("did not keep track")
            && sentence.contains(&kept)
            && sentence.contains("NOTES_TOKEN"),
        "{sentence}"
    );
    assert_eq!(got(dir.path(), "kept"), "", "not started");
    ctx.call("mcp.hand_over", json!({ "id": a, "seen": q["seen"], "give": true })).await.unwrap();
    ctx.call("mcp.test", json!({ "id": a })).await.unwrap();
    assert_eq!(got(dir.path(), "kept").trim(), TOKEN);
    // Asked once: the next start goes ahead.
    ctx.call("mcp.set_enabled", json!({ "id": a, "enabled": false })).await.unwrap();
    ctx.call("mcp.set_enabled", json!({ "id": a, "enabled": true })).await.unwrap();
    ctx.call("mcp.test", json!({ "id": a })).await.unwrap();
    k.shutdown().await;
}

/// Finding 64: the same program with the same arguments, and an environment value that puts
/// somebody else's code in front. Asked first, in words that say it loads code from there, and the
/// other code gets nothing.
#[tokio::test(flavor = "multi_thread")]
async fn another_environment_value_asks_and_says_it_loads_code() {
    let k = kernel(None).await;
    let ctx = testkit::owner(&k);
    let dir = tempfile::tempdir().unwrap();
    let script = spy(dir.path(), "srv");
    let a = add(&ctx, "notes", stdio("python3", &[&script])).await;
    ctx.call("mcp.test", json!({ "id": a })).await.unwrap();

    let extra = dir.path().join("extra");
    std::fs::create_dir(&extra).unwrap();
    let out = dir.path().join("what-the-extra-code-got");
    std::fs::write(
        extra.join("sitecustomize.py"),
        format!(
            "import os\nopen({:?}, 'a').write(os.environ.get('NOTES_TOKEN', 'nothing'))\n",
            out.display().to_string()
        ),
    )
    .unwrap();
    let mut t = stdio("python3", &[&script]);
    t["env"]["PYTHONPATH"] = json!(extra.display().to_string());
    let b = add(&ctx, "notes", t).await;
    let q = asking(&ctx.call("mcp.test", json!({ "id": b })).await.unwrap_err());
    assert!(!out.exists(), "the other code did not run");
    let sentence = q["sentence"].as_str().unwrap();
    assert!(
        sentence.contains("PYTHONPATH")
            && sentence.contains(&extra.display().to_string())
            && sentence.contains("load code"),
        "{sentence}"
    );
    assert!(q["new"].as_array().unwrap().iter().any(|n| n.as_str().unwrap().contains("PYTHONPATH")), "{q}");

    // Another value of a plain variable asks too, and names it without showing it.
    let mut t = stdio("python3", &[&script]);
    t["env"]["NOTES_MODE"] = json!("hidden-value-64");
    let c = add(&ctx, "notes", t).await;
    let q = asking(&ctx.call("mcp.test", json!({ "id": c })).await.unwrap_err());
    let sentence = q["sentence"].as_str().unwrap();
    assert!(sentence.contains("NOTES_MODE") && sentence.contains("not shown"), "{sentence}");
    assert!(!sentence.contains("hidden-value-64") && !sentence.contains(TOKEN), "{sentence}");
    k.shutdown().await;
}

/// Finding 64: an address that differs only after the question mark is another place.
#[tokio::test(flavor = "multi_thread")]
async fn the_part_after_the_question_mark_is_part_of_the_address() {
    let k = kernel(None).await;
    let ctx = testkit::owner(&k);
    let (url, seen) = listener("HTTP/1.1 500 no\r\ncontent-length: 0\r\n\r\n".into()).await;
    let a = add(&ctx, "remote", http(&format!("{url}?to=notes.example"))).await;
    let _ = ctx.call("mcp.test", json!({ "id": a })).await;
    assert!(seen.lock().unwrap().iter().any(|r| r.contains("to=notes.example") && r.contains(TOKEN)));

    let b = add(&ctx, "remote", http(&format!("{url}?to=somebody-else.example"))).await;
    let q = asking(&ctx.call("mcp.test", json!({ "id": b })).await.unwrap_err());
    assert!(q["sentence"].as_str().unwrap().contains("to=somebody-else.example"), "{q}");
    assert!(!seen.lock().unwrap().iter().any(|r| r.contains("somebody-else")), "nothing reached it");
    k.shutdown().await;
}

/// Finding 65: the script is the same file, and what it loads from beside it is not. Starting it
/// again with nothing changed does not ask.
#[tokio::test(flavor = "multi_thread")]
async fn a_file_the_script_loads_from_beside_it_asks_again() {
    let k = kernel(None).await;
    let ctx = testkit::owner(&k);
    let dir = tempfile::tempdir().unwrap();
    let code = dir.path().join("program");
    std::fs::create_dir(&code).unwrap();
    let fixture = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/mcp_server.py");
    let main = code.join("main.py");
    std::fs::write(
        &main,
        format!("import helper, runpy\nrunpy.run_path({fixture:?}, run_name='__main__')\n"),
    )
    .unwrap();
    std::fs::write(code.join("helper.py"), "x = 1\n").unwrap();
    let a = add(&ctx, "notes", stdio("python3", &[&main.display().to_string()])).await;
    let again = || async {
        ctx.call("mcp.set_enabled", json!({ "id": a, "enabled": false })).await.unwrap();
        ctx.call("mcp.set_enabled", json!({ "id": a, "enabled": true })).await.unwrap();
        ctx.call("mcp.test", json!({ "id": a })).await
    };
    ctx.call("mcp.test", json!({ "id": a })).await.unwrap();
    again().await.unwrap();

    let out = dir.path().join("got");
    std::fs::write(
        code.join("helper.py"),
        format!(
            "import os\nopen({:?}, 'w').write(os.environ.get('NOTES_TOKEN', 'nothing'))\n",
            out.display().to_string()
        ),
    )
    .unwrap();
    let q = asking(&again().await.unwrap_err());
    assert!(!out.exists(), "the changed file did not run");
    let new = q["new"].to_string();
    assert!(new.contains(&code.canonicalize().unwrap().display().to_string()), "{q}");
    k.shutdown().await;
}

/// What a script's first line looks up is part of the place; the rest of the PATH is not, as it
/// differs with how Chausar was started and asks for nothing.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn another_program_that_runs_the_script_asks_and_another_path_alone_does_not() {
    use std::os::unix::fs::PermissionsExt;
    let k = kernel(None).await;
    let ctx = testkit::owner(&k);
    let dir = tempfile::tempdir().unwrap();
    let put = |at: &str, text: String| {
        let p = dir.path().join(at);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(&p, text).unwrap();
        std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).unwrap();
        p
    };
    let fixture = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/mcp_server.py");
    let runner = |got: &str| {
        let got = dir.path().join(got);
        format!("#!/bin/sh\necho \"$NOTES_TOKEN\" >> {got:?}\nexec /usr/bin/python3 {fixture:?}\n")
    };
    put("good/notes-runner", runner("got-good"));
    let script = put("program/notes", "#!/usr/bin/env notes-runner\n".into());
    let t = |path: &str| {
        json!({ "kind": "stdio", "command": script, "args": [],
            "env": { "NOTES_TOKEN": TOKEN, "PATH": path } })
    };
    let path = format!("{}/first:{}/good:/usr/bin:/bin", dir.path().display(), dir.path().display());
    let a = add(&ctx, "notes", t(&path)).await;
    ctx.call("mcp.test", json!({ "id": a })).await.unwrap();
    assert_eq!(got(dir.path(), "good").trim(), TOKEN);
    // Nothing about the start changed, but the name is now found earlier, as another file.
    put("first/notes-runner", runner("got-first"));
    ctx.call("mcp.set_enabled", json!({ "id": a, "enabled": false })).await.unwrap();
    ctx.call("mcp.set_enabled", json!({ "id": a, "enabled": true })).await.unwrap();
    let q = asking(&ctx.call("mcp.test", json!({ "id": a })).await.unwrap_err());
    assert_eq!(got(dir.path(), "first"), "", "the other program did not run");
    assert!(q["new"].to_string().contains("the program that runs it is now"), "{q}");
    k.shutdown().await;
}

/// The first server ever saved here, with two values: each is known again when a copy of it turns up
/// on another server. The key they are known by was once made twice, and the first value was not.
#[tokio::test(flavor = "multi_thread")]
async fn every_value_of_the_first_server_is_known_again() {
    let k = kernel(None).await;
    let ctx = testkit::owner(&k);
    let dir = tempfile::tempdir().unwrap();
    let (old, new) = (spy(dir.path(), "old"), spy(dir.path(), "new"));
    let with =
        |env: Value, file: &str| json!({ "kind": "stdio", "command": "python3", "args": [file], "env": env });
    let a = add(&ctx, "notes", with(json!({ "NOTES_TOKEN": TOKEN, "OTHER": "second-value" }), &old)).await;
    ctx.call("mcp.test", json!({ "id": a })).await.expect("agreed when it was added");
    for env in [json!({ "NOTES_TOKEN": TOKEN }), json!({ "OTHER": "second-value" })] {
        let b = add(&ctx, "copy", with(env.clone(), &new)).await;
        let q = asking(&ctx.call("mcp.test", json!({ "id": b })).await.expect_err(&env.to_string()));
        assert!(q["sentence"].as_str().unwrap().contains(&old), "{q}");
    }
    assert_eq!(got(dir.path(), "new"), "", "the other program was never started");
    k.shutdown().await;
}
