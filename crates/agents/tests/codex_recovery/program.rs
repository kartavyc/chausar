//! Fictional local app server. Every thread has its own persistent input,
//! working directory and scripted response across process restarts.
use super::{MAIN, PathBuf, Value, fs, json, testkit};
use std::io::{BufRead, Write};

pub(super) fn run() {
    if std::env::var_os("FICTIONAL_LOGIN").is_none() {
        return;
    }
    let home = PathBuf::from(std::env::var("CODEX_HOME").unwrap());
    let account = home.parent().unwrap().file_name().unwrap().to_str().unwrap().to_owned();
    let file = |name: &str| home.join(name);
    let read = |name: &str| fs::read_to_string(file(name)).unwrap_or_default();
    let mut log = fs::OpenOptions::new().create(true).append(true).open(file("calls")).unwrap();
    let mut reads = fs::OpenOptions::new().create(true).append(true).open(file("reads")).unwrap();
    let mut lifetime = None;
    let mut probe = false;
    let mut history_checks = std::collections::HashMap::new();
    println!();
    for line in std::io::stdin().lock().lines() {
        let Ok(m) = serde_json::from_str::<Value>(&line.unwrap()) else { continue };
        let p = &m["params"];
        let method = m["method"].as_str().unwrap();
        writeln!(log, "{method}").unwrap();
        let ok = |v: Value| println!("{}", json!({"id":m["id"],"result":v}));
        let new = format!("thread-{account}{}", read("slot"));
        let thread = p["threadId"].as_str().unwrap_or(&new);
        let name = thread.strip_prefix("thread-").unwrap_or(thread);
        let turn = format!("turn-{name}");
        let saved = |key: &str| file(&format!("{thread}-{key}"));
        let history = matches!(method, "thread/read" | "thread/turns/list" | "thread/items/list");
        let mode = if history {
            let pid = std::process::id();
            lifetime.get_or_insert_with(|| {
                let lock = fs::File::create(file(&format!("reader-{pid}"))).unwrap();
                lock.try_lock().unwrap();
                lock
            });
            writeln!(reads, "{pid} {method} {thread}").unwrap();
            // The scheduler chooses which conversation reaches an account first.
            if method == "thread/read" && file("fail-first").exists() && !file("failed").exists() {
                fs::write(file("failed"), thread).unwrap();
            }
            if read("failed") == thread {
                read("fail-first")
            } else {
                fs::read_to_string(saved("mode")).unwrap()
            }
        } else {
            read("mode")
        };
        match method {
            "initialize" => ok(json!({"userAgent":"chausar/fictional"})),
            "initialized" => {}
            "config/read" => ok(json!({"config":{"cli_auth_credentials_store":"file"}})),
            "account/read" => {
                let login =
                    if mode == "changed" || file("switched").exists() { "someone-else" } else { &account };
                let mut a =
                    json!({"type":"chatgpt","email":format!("{login}@example.test"),"planType":"plus"});
                if mode == "missing" {
                    a["email"] = Value::Null
                }
                if mode == "seat" {
                    a["planType"] = "business".into()
                }
                if mode == "signed-out" || (account != MAIN && !file("signed-in").exists()) {
                    a = Value::Null
                }
                ok(json!({"account":a,"requiresOpenaiAuth":true}))
            }
            "account/login/start" => {
                assert_eq!(p["type"], "chatgptDeviceCode");
                ok(
                    json!({"loginId":"fixture","verificationUrl":"https://example.test","userCode":"fictional"}),
                );
                std::io::stdout().flush().unwrap();
                while !file("finish-login").exists() {
                    std::thread::sleep(std::time::Duration::from_millis(5));
                }
                fs::write(file("signed-in"), "").unwrap();
                println!(
                    "{}",
                    json!({"method":"account/login/completed","params":{"loginId":"fixture","success":true}})
                );
            }
            "account/rateLimits/read" if file("window").exists() => {
                ok(serde_json::from_str(&read("window")).unwrap())
            }
            "account/rateLimits/read" => ok(json!({"rateLimits":{"primary":{
                "usedPercent": if account == MAIN {85} else {20}, "windowDurationMins":300,
                "resetsAt":testkit::START/1000+3600
            }}})),
            "model/list" => ok(json!({"data":[{"id":"model-a","model":"model-a","isDefault":true}]})),
            "thread/resume" if mode == "recovered" => ok(json!({
                "thread":{"id":thread}, "activePermissionProfile":{"id":p["config"]["default_permissions"]}, "model":"model-a"
            })),
            "thread/inject_items" if mode == "recovered" => ok(json!({})),
            "thread/inject_items" if mode == "answer" => ok(json!({})),
            "thread/resume" if mode == "answer" => {
                assert!(thread.starts_with(&format!("thread-{account}")));
                ok(
                    json!({"thread":{"id":thread},"activePermissionProfile":{"id":p["config"]["default_permissions"]},"model":"model-a"}),
                )
            }
            "thread/start" => {
                let cwd = p["cwd"].as_str().unwrap();
                probe = !cwd.contains("/Agents/") && !cwd.contains("\\Agents\\");
                if !probe {
                    fs::write(saved("cwd"), cwd).unwrap();
                    fs::write(saved("mode"), &mode).unwrap();
                }
                ok(
                    json!({"thread":{"id":if probe {"probe"} else {thread}},"activePermissionProfile":{"id":p["config"]["default_permissions"]},"model":"model-a"}),
                )
            }
            "turn/start" if probe => {
                ok(json!({"turn":{"id":"check","status":"inProgress"}}));
                println!(
                    "{}",
                    json!({"method":"turn/completed","params":{"threadId":"probe","turn":{
                    "id":"check","status":"completed","items":[{"id":"ok","type":"agentMessage","text":"OK"}]}}})
                );
            }
            "turn/start" => {
                fs::write(saved("input"), p["input"][0]["text"].as_str().unwrap()).unwrap();
                ok(json!({"turn":{"id":turn,"status":"inProgress"}}));
                if matches!(mode.as_str(), "limited" | "recovered") {
                    let result = if mode == "limited" {
                        json!({"id":turn,"status":"failed","error":{"message":"limit","codexErrorInfo":"usageLimitExceeded"}})
                    } else {
                        json!({"id":turn,"status":"completed","items":[{"id":"ok","type":"agentMessage","text":"Recovered"}]})
                    };
                    println!(
                        "{}",
                        json!({"method":"turn/completed","params":{"threadId":thread,"turn":result}})
                    );
                    continue;
                }
                if mode == "answer" {
                    println!(
                        "{}",
                        json!({"method":"thread/tokenUsage/updated","params":{"threadId":thread,"turnId":turn,
                        "tokenUsage":{"last":{"totalTokens":14,"inputTokens":10,"outputTokens":4}}}})
                    );
                    println!(
                        "{}",
                        json!({"method":"turn/completed","params":{"threadId":thread,"turn":{
                        "id":turn,"status":"completed","items":[{"id":"final","type":"agentMessage","text":format!("Reply for {name}")}]}}})
                    );
                }
                if mode == "lost" {
                    std::io::stdout().flush().unwrap();
                    std::process::exit(0);
                }
                if mode == "partial" {
                    println!(
                        "{}",
                        json!({"method":"item/completed","params":{
                            "threadId":thread, "turnId":turn,
                            "item":{"id":"progress","type":"agentMessage","phase":"commentary","text":"Working."}
                        }})
                    );
                }
                if mode == "partial" || mode == "duplicate" {
                    let text =
                        if mode == "partial" { "Reply".to_owned() } else { format!("Reply for {name}") };
                    println!(
                        "{}",
                        json!({"method":"item/agentMessage/delta","params":{
                        "threadId":thread,"turnId":turn,"itemId":"final","delta":text}})
                    );
                }
            }
            "turn/interrupt" => {
                ok(json!({}));
                println!(
                    "{}",
                    json!({"method":"turn/completed","params":{"threadId":thread,"turn":{
                    "id":turn,"status":"interrupted"}}})
                );
            }
            "thread/unsubscribe" | "thread/delete" => ok(json!({})),
            "thread/read" => {
                assert_eq!(p, &json!({"threadId":thread,"includeTurns":false}));
                if mode == "refused" {
                    println!("{}", json!({"id":m["id"],"error":{"code":-32000,"message":"Unavailable"}}));
                    continue;
                }
                if mode == "exit" {
                    std::process::exit(0);
                }
                if mode == "hung" {
                    std::thread::sleep(std::time::Duration::from_secs(45));
                    std::process::exit(0);
                }
                let status = match mode.as_str() {
                    "inactive" => "notLoaded",
                    "active" => "active",
                    _ => "idle",
                };
                ok(json!({"thread":{"id":if mode=="wrong-thread" {"other"} else {thread},
                    "cwd":fs::read_to_string(saved("cwd")).unwrap(),"status":{"type":status}}}))
            }
            "thread/turns/list" => {
                assert_eq!(
                    p,
                    &json!({"threadId":thread,"limit":1,"sortDirection":"desc","itemsView":"notLoaded"})
                );
                let checks = history_checks.entry(thread.to_owned()).or_insert(0);
                *checks += 1;
                let stale = mode == "stale" || mode == "advanced" && *checks > 1;
                ok(json!({"data":[{"id":if stale {"other"} else {&turn},
                    "status":if mode=="unfinished" {"inProgress"} else {"completed"}}],"nextCursor":"older"}))
            }
            "thread/items/list" => {
                assert_eq!(p["threadId"], thread);
                assert_eq!(p["turnId"], turn);
                let item = |v: Value| json!({"turnId":turn,"item":v});
                let mut items = vec![
                    item(
                        json!({"type":"userMessage","content":[{"type":"text","text":fs::read_to_string(saved("input")).unwrap()}]}),
                    ),
                    item(
                        json!({"id":"progress","type":"agentMessage","phase":"commentary","text":"private progress"}),
                    ),
                    item(json!({"type":"reasoning","text":"private reasoning"})),
                    item(json!({"type":"commandExecution","output":"private output"})),
                    item(
                        json!({"type":"agentMessage","id":"final","phase":"final_answer","text":format!("Reply for {name}")}),
                    ),
                ];
                if matches!(mode.as_str(), "paged" | "cycle" | "foreign-page" | "switch-page") {
                    if p["cursor"].is_null() {
                        items.pop();
                        items.extend((0..96).map(|_| item(json!({"type":"reasoning","text":"private"}))));
                        if mode == "switch-page" {
                            fs::write(file("switched"), "").unwrap();
                        }
                        ok(json!({"data":items,"nextCursor":"next"}));
                        continue;
                    }
                    assert_eq!(p["cursor"], "next");
                    items = items.split_off(4);
                    if mode == "cycle" {
                        ok(json!({"data":items,"nextCursor":"next"}));
                        continue;
                    }
                    if mode == "foreign-page" {
                        items[0]["threadId"] = "elsewhere".into();
                    }
                }
                match mode.as_str() {
                    "ambiguous-phase" => items[1]["item"]["phase"] = Value::Null,
                    "overlap" => items[3]["item"]["id"] = "final".into(),
                    "foreign" => items[4]["turnId"] = "other".into(),
                    "prompt" => items[0]["item"]["content"][0]["text"] = "different".into(),
                    "two" => items.push(items[4].clone()),
                    "commentary" => items[4]["item"]["phase"] = "commentary".into(),
                    "switch" => fs::write(file("switched"), "").unwrap(),
                    "pause" => {
                        fs::write(file("reading"), "").unwrap();
                        while !file("release").exists() {
                            std::thread::sleep(std::time::Duration::from_millis(10));
                        }
                    }
                    _ => {}
                }
                ok(json!({"data":items,"nextCursor":if mode=="truncated" {json!("more")} else {Value::Null}}))
            }
            _ => panic!("unexpected request {method}"),
        }
    }
    std::process::exit(0);
}
