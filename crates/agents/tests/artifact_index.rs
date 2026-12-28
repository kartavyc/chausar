use axum::{
    body::{Body, to_bytes},
    http::{Request, StatusCode},
    response::Response,
};
use chausar_agents::{
    Agents,
    message::{self, NewMessage},
    types::{Part, Sender, ToolState},
    view::{ChartKind, Column, FieldKind, FormField, Press, Series, TextSize, View},
};
use chausar_files::{FileRoutes, FilesModule, Store, model::File, store::WriteOpts};
use chausar_kernel::{Actor, Clock, Code, Ctx, Forget, Kernel, Role, new_id, testkit};
use chausar_server::{MODEL_CHAT_PREFIX, Routes, ServerModule, devices};
use futures::StreamExt;
use rusqlite::params;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::convert::Infallible;

const START: i64 = testkit::START;
const END: i64 = START + 86_400_000;

fn kernel() -> Kernel {
    testkit::open(
        testkit::temp_home(),
        Clock::manual(START),
        vec![Box::new(Agents), Box::<FilesModule>::default(), Box::<ServerModule>::default()],
    )
}

async fn call(c: &Ctx, op: &str, input: Value) -> Value {
    c.call(op, input).await.unwrap_or_else(|e| panic!("{op}: {e:?}"))
}

async fn agent(c: &Ctx, name: &str) -> String {
    call(c, "agents.create", json!({"name":name})).await["id"].as_str().unwrap().to_owned()
}

async fn chat(c: &Ctx, agent: &str, title: &str) -> String {
    call(c, "conversations.create", json!({"agent_ids":[agent],"title":title})).await["id"]
        .as_str()
        .unwrap()
        .to_owned()
}

fn named_table(heading: &str) -> View {
    View::Stack {
        items: vec![
            View::Text { text: heading.into(), size: Some(TextSize::Heading), tone: None },
            View::Table {
                columns: vec![Column { key: "count".into(), label: "Count".into(), numeric: true }],
                rows: vec![],
            },
        ],
    }
}

fn table(heading: &str) -> Part {
    Part::View { spec: named_table(heading) }
}

fn reply(c: &Ctx, chat: &str, sender: &Sender, at: i64, parts: Vec<Part>, run: Option<&str>) -> String {
    c.write(|tx| {
        let mut draft = NewMessage::new(c.workspace()?, chat, sender, parts);
        draft.run = run.map(|id| (id, 1));
        let id = message::insert(tx, draft)?;
        tx.execute("UPDATE messages SET created_at=?2,updated_at=?2 WHERE id=?1", params![id, at])?;
        Ok(id)
    })
    .unwrap()
}

fn names(page: &Value) -> Vec<&str> {
    page["items"].as_array().unwrap().iter().map(|item| item["name"].as_str().unwrap()).collect()
}

fn open_result(item: &Value) -> Value {
    json!({
        "conversation_id": item["conversation_id"],
        "message_id": item["message_id"],
        "agent_id": item["agent_id"],
        "key": item["key"],
        "name": item["name"],
        "target": item["target"],
    })
}

#[tokio::test]
async fn filters_before_paging_with_inclusive_start_and_exclusive_end() {
    let k = kernel();
    let owner = testkit::owner(&k);
    let first = agent(&owner, "First reviewer").await;
    let second = agent(&owner, "Second reviewer").await;
    let a = chat(&owner, &first, "Supply notes").await;
    let b = chat(&owner, &second, "Delivery notes").await;
    let sender = Sender::Agent { agent_id: first.clone() };
    let older = reply(&owner, &a, &sender, START, vec![table("Report at start")], None);
    let anchor = reply(&owner, &a, &sender, START, vec![table("REPORT at same time")], None);
    reply(&owner, &a, &sender, START, vec![table("Unrelated chart")], None);
    reply(&owner, &a, &sender, START - 1, vec![table("Report before start")], None);
    reply(&owner, &a, &sender, END, vec![table("Report at end")], None);
    reply(&owner, &b, &Sender::Agent { agent_id: second }, END - 1, vec![table("Report other agent")], None);
    reply(&owner, &a, &Sender::Owner, END - 1, vec![table("Report by owner")], None);
    reply(&owner, &a, &sender, END - 1, vec![table("Report before end")], None);

    let other = call(&owner, "workspaces.create", json!({"name":"Other studio","kind":"personal"})).await;
    let other_owner = k.ctx(Actor::Owner, other["id"].as_str());
    let other_agent = agent(&other_owner, "Other reviewer").await;
    let other_chat = chat(&other_owner, &other_agent, "Other workspace").await;
    reply(
        &other_owner,
        &other_chat,
        &Sender::Agent { agent_id: other_agent },
        START,
        vec![table("Report in another workspace")],
        None,
    );
    assert!(!call(&owner, "files.agent_results", json!({})).await.to_string().contains("another workspace"));

    let mut input = json!({
        "agent_id":first,"query":"  report  ","created_from":START,"created_before":END,"limit":2
    });
    let page = call(&owner, "files.agent_results", input.clone()).await;
    assert_eq!(names(&page), ["Report before end", "REPORT at same time"]);
    assert_eq!(page["items"][1]["message_id"], anchor);
    assert_eq!(page["items"][1]["conversation_id"], a);
    let expected = br#"["REPORT at same time",{"type":"table","columns":[{"key":"count","label":"Count","numeric":true}],"rows":[]}]"#;
    let digest = hex::encode(Sha256::digest(expected));
    assert_eq!(page["items"][1]["target"], json!({"kind":"table","part":0,"path":[1],"sha256":digest}));

    // A backdated insertion and erasing the anchor must neither shift nor break the next page.
    reply(&owner, &a, &sender, START, vec![table("Report added after paging")], None);
    owner
        .write(|tx| {
            tx.execute("DELETE FROM messages WHERE id=?", [&anchor])?;
            Ok(())
        })
        .unwrap();
    input["cursor"] = page["next_cursor"].clone();
    let page = call(&owner, "files.agent_results", input.clone()).await;
    assert_eq!(names(&page), ["Report at start"]);
    assert_eq!(page["items"][0]["message_id"], older);
    assert!(page["next_cursor"].is_null());
    input["query"] = json!("unrelated");
    assert_eq!(owner.call("files.agent_results", input).await.unwrap_err().code, Code::InvalidInput);
    assert_eq!(
        owner
            .call("files.agent_results", json!({"created_from":END,"created_before":END}))
            .await
            .unwrap_err()
            .code,
        Code::InvalidInput
    );

    let reply_id = reply(&owner, &a, &sender, START, vec![table("Café sales"), table("Café costs")], None);
    let page = call(&owner, "files.agent_results", json!({"query":"CAFE\u{301}","limit":1})).await;
    assert_eq!(names(&page), ["Café sales"]);
    let page =
        call(&owner, "files.agent_results", json!({"query":"Café","limit":1,"cursor":page["next_cursor"]}))
            .await;
    assert_eq!(names(&page), ["Café costs"]);
    assert_eq!(page["items"][0]["message_id"], reply_id);
    assert_eq!(page["items"][0]["target"]["part"], 1);
    assert!(page["next_cursor"].is_null());
}

fn attachment(f: &File) -> Part {
    Part::File {
        file_id: f.id.clone(),
        name: f.name.clone(),
        mime: f.mime.clone(),
        size: f.size,
        version: Some(f.version),
        sha256: Some(f.sha256.clone()),
        excluded_at: None,
    }
}

fn tool(f: &File) -> Part {
    Part::Tool {
        call: "provider-fixture".into(),
        name: "files.write".into(),
        title: "Write a file".into(),
        summary: None,
        state: ToolState::Done,
        input: None,
        output: Some(json!(f)),
    }
}

#[tokio::test]
async fn indexes_verified_revisions_and_removes_erased_or_unavailable_artifacts() {
    let k = kernel();
    let owner = testkit::owner(&k);
    let ws = owner.workspace().unwrap();
    let first = agent(&owner, "Document reviewer").await;
    let a = chat(&owner, &first, "Original source").await;
    let b = chat(&owner, &first, "Unrelated source").await;
    let sender = Sender::Agent { agent_id: first.clone() };
    let store = Store::new(k.clone());
    let f = store
        .write(&format!("agent:{first}"), ws, "Reports/report.md", b"First copy", WriteOpts::default())
        .unwrap();
    let owner_file =
        store.write("owner", ws, "Reports/owner.md", b"Owner copy", WriteOpts::default()).unwrap();
    let receipt = store
        .write(&format!("agent:{first}"), ws, "Reports/receipt.md", b"Receipt", WriteOpts::default())
        .unwrap();
    let run = new_id("run");
    owner.write(|tx| {
        tx.execute(
            "INSERT INTO runs(id,workspace_id,conversation_id,agent_id,root_run_id,depth,kind,title,state,budget,choice,autonomy,actor,created_at,updated_at)
             VALUES(?1,?2,?3,?4,?1,0,'chat','Review documents','done','{}','{}','prepare',?5,?6,?6)",
            params![run, ws, a, first, json!(Actor::Owner).to_string(), START],
        )?;
        for file in [&f, &receipt] {
            tx.execute(
                "INSERT INTO run_calls(id,workspace_id,run_id,turn,name,title,effect,idempotent,digest,input,output,state,created_at,updated_at)
                 VALUES(?1,?2,?3,1,'files.write','Write a file','write',0,'','{}',?4,'done',?5,?5)",
                params![new_id("call"), ws, run, json!(file).to_string(), START],
            )?;
        }
        Ok(())
    }).unwrap();
    let source = reply(
        &owner,
        &a,
        &sender,
        START,
        vec![tool(&f), attachment(&f), tool(&receipt), attachment(&owner_file)],
        Some(&run),
    );
    reply(&owner, &b, &sender, START + 1, vec![tool(&receipt)], Some(&run));
    let mut bad = f.clone();
    bad.sha256 = "0".repeat(64);
    reply(&owner, &b, &sender, START + 1, vec![attachment(&bad)], None);
    reply(&owner, &b, &sender, START + 1, vec![table("Mira Example summary")], None);
    store.write("owner", ws, &f.path, b"Later owner copy", WriteOpts::default()).unwrap();

    let page = call(&owner, "files.agent_results", json!({"query":".md"})).await;
    assert_eq!(names(&page).len(), 2);
    assert!(names(&page).contains(&"receipt.md"));
    let report = page["items"].as_array().unwrap().iter().find(|item| item["name"] == "report.md").unwrap();
    assert_eq!(report["message_id"], source);
    assert_eq!(report["target"]["id"], f.id);
    assert_eq!(report["target"]["version"], f.version);
    assert_eq!(report["target"]["sha256"], f.sha256);
    let result = open_result(report);
    let preview = call(&owner, "files.agent_result", result.clone()).await;
    assert_eq!(preview["preview"]["text"], "First copy");
    assert_eq!(preview["preview"]["file"]["version"], f.version);
    assert_eq!(preview["preview"]["file"]["sha256"], f.sha256);
    let receipt_result = open_result(
        page["items"].as_array().unwrap().iter().find(|item| item["name"] == "receipt.md").unwrap(),
    );
    assert_eq!(
        call(&owner, "files.agent_result", receipt_result.clone()).await["preview"]["text"],
        "Receipt"
    );
    let mut wrong_digest = result.clone();
    wrong_digest["target"]["sha256"] = json!("1".repeat(64));
    assert_eq!(owner.call("files.agent_result", wrong_digest).await.unwrap_err().code, Code::NotFound);
    let blob = store.blob_path(&f.sha256).unwrap();
    std::fs::write(&blob, b"Other copy").unwrap();
    let owner_token = chausar_server::owner_token(&k).unwrap();
    assert_eq!(
        get_file(&k, preview["preview"]["url"].as_str().unwrap(), Some(&owner_token), ws).await.status(),
        StatusCode::NOT_FOUND
    );
    assert_eq!(owner.call("files.agent_result", result.clone()).await.unwrap_err().code, Code::NotFound);
    std::fs::write(&blob, b"First copy").unwrap();

    for autonomy in ["suggest", "prepare", "within_limits", "autonomous"] {
        owner
            .write(|tx| {
                tx.execute(
                    "UPDATE agents SET profile=json_set(profile,'$.autonomy',?2) WHERE id=?1",
                    params![first, autonomy],
                )?;
                tx.execute("UPDATE runs SET autonomy=?2 WHERE id=?1", params![run, autonomy])?;
                Ok(())
            })
            .unwrap();
        let agent = k.ctx(Actor::Agent { agent_id: first.clone(), run_id: run.clone() }, Some(ws));
        assert_eq!(agent.call("files.agent_results", json!({})).await.unwrap_err().code, Code::Denied);
        assert_eq!(agent.call("files.agent_result", result.clone()).await.unwrap_err().code, Code::Denied);
    }

    assert_eq!(
        names(&call(&owner, "files.agent_results", json!({"query":"Mira Example"})).await),
        ["Mira Example summary"]
    );
    k.forget(
        "owner",
        &Forget { workspace_id: ws.to_owned(), names: vec!["Mira Example".into()], ..Forget::default() },
    )
    .unwrap();
    assert!(names(&call(&owner, "files.agent_results", json!({"query":"Mira Example"})).await).is_empty());
    call(&owner, "files.remove", json!({"path":f.path})).await;
    assert_eq!(owner.call("files.agent_result", result).await.unwrap_err().code, Code::NotFound);
    assert_eq!(names(&call(&owner, "files.agent_results", json!({"query":".md"})).await), ["receipt.md"]);
    owner
        .write(|tx| {
            tx.execute("DELETE FROM conversations WHERE id=?", [&a])?;
            Ok(())
        })
        .unwrap();
    assert!(names(&call(&owner, "files.agent_results", json!({"query":".md"})).await).is_empty());
    assert_eq!(owner.call("files.agent_result", receipt_result).await.unwrap_err().code, Code::NotFound);
}

async fn get_file(k: &Kernel, url: &str, token: Option<&str>, ws: &str) -> Response {
    async fn send(
        mut route: impl axum::ServiceExt<Request<Body>, Response = Response, Error = Infallible>,
        request: Request<Body>,
    ) -> Response {
        route.call(request).await.unwrap()
    }
    let mut request = Request::get(url).header("x-chausar-workspace", ws);
    if let Some(token) = token {
        request = request.header("authorization", format!("Bearer {token}"));
    }
    send(FileRoutes.routes(k), request.body(Body::empty()).unwrap()).await
}

#[tokio::test]
async fn opens_only_the_selected_chart_or_table_and_rejects_a_changed_result() {
    let k = kernel();
    let owner = testkit::owner(&k);
    let first = agent(&owner, "Print reviewer").await;
    let a = chat(&owner, &first, "Print review").await;
    let sender = Sender::Agent { agent_id: first };
    let rows = vec![json!({"count":14,"private_note":"Unused cell material"}).as_object().unwrap().clone()];
    let columns = vec![Column { key: "count".into(), label: "Count".into(), numeric: true }];
    let protected = View::Form {
        fields: vec![FormField {
            name: "notes".into(),
            label: "Review notes".into(),
            kind: FieldKind::Text,
            options: vec![],
            required: false,
            value: Some(json!("Unrelated form value")),
            hint: None,
        }],
        submit: Press {
            op: "files.write".into(),
            input: json!({"path":"private.txt"}),
            does: None,
            effect: None,
        },
        label: "Save notes".into(),
    };
    let chart = View::Chart {
        kind: ChartKind::Bar,
        x: "day".into(),
        series: vec![Series { key: "units".into(), label: "Units".into() }],
        data: vec![
            json!({"day":"Friday","units":9,"extra":"Unused chart material"}).as_object().unwrap().clone(),
        ],
    };
    let visual = |rows| Part::View {
        spec: View::Stack {
            items: vec![View::Table { columns: columns.clone(), rows }, protected.clone(), chart.clone()],
        },
    };
    let msg = reply(
        &owner,
        &a,
        &sender,
        START,
        vec![
            Part::text("Unrelated message text"),
            visual(rows),
            Part::Tool {
                call: "private-tool".into(),
                name: "files.read".into(),
                title: "Read unrelated file".into(),
                summary: None,
                state: ToolState::Done,
                input: Some(json!({"id":"Unrelated tool input"})),
                output: Some(json!({"value":"Unrelated tool result"})),
            },
        ],
        None,
    );
    let items = call(&owner, "files.agent_results", json!({})).await;
    let table_input = open_result(&items["items"][0]);
    let chart_input = open_result(&items["items"][1]);
    assert_eq!(
        call(&owner, "files.agent_result", table_input.clone()).await,
        json!({
            "kind":"visual","view":{"type":"table","columns":[{"key":"count","label":"Count","numeric":true}],
            "rows":[{"count":14}]}
        })
    );
    assert_eq!(
        call(&owner, "files.agent_result", chart_input.clone()).await,
        json!({
            "kind":"visual","view":{"type":"chart","kind":"bar","x":"day","series":[{"key":"units","label":"Units"}],
            "data":[{"day":"Friday","units":9}]}
        })
    );
    owner
        .write(|tx| {
            message::set_part(tx, &msg, 1, &visual(vec![json!({"count":15}).as_object().unwrap().clone()]))?;
            Ok(())
        })
        .unwrap();
    assert_eq!(owner.call("files.agent_result", table_input).await.unwrap_err().code, Code::NotFound);
    assert_eq!(call(&owner, "files.agent_result", chart_input).await["view"]["data"][0]["units"], 9);
}

#[tokio::test]
async fn checks_current_workspace_scope_and_private_chat_grants_before_the_limit() {
    let k = kernel();
    let owner = testkit::owner(&k);
    let ws = owner.workspace().unwrap();
    let first = agent(&owner, "Shared reviewer").await;
    let a = chat(&owner, &first, "Public source").await;
    let private = chat(&owner, &first, "Private source").await;
    let reader = new_id("dev");
    let second = new_id("dev");
    owner
        .write(|tx| {
            for id in [&reader, &second] {
                tx.execute(
                    "INSERT INTO devices(id,name,role,token_hash,created_at,workspaces)
                        VALUES(?1,?1,'member',?1,0,?2)",
                    params![id, json!([ws]).to_string()],
                )?;
            }
            let key = tx.chat_reader_key(ws, &reader)?;
            let digest = Sha256::digest(format!("{ws}\0{key}\0{first}"));
            let origin = format!("{MODEL_CHAT_PREFIX}{}", hex::encode(digest));
            tx.execute("UPDATE conversations SET origin=?2 WHERE id=?1", params![private, origin])?;
            Ok(())
        })
        .unwrap();
    let sender = Sender::Agent { agent_id: first.clone() };
    reply(&owner, &a, &sender, START, vec![table("Public artifact")], None);
    reply(&owner, &private, &sender, START + 1, vec![table("Private artifact")], None);
    let person = |id: &str| k.ctx(Actor::Person { device_id: id.into(), role: Role::Member }, Some(ws));
    for (c, expected) in [
        (&owner, "Public artifact"),
        (&person(&second), "Public artifact"),
        (&person(&reader), "Private artifact"),
    ] {
        let page = call(c, "files.agent_results", json!({"limit":1})).await;
        assert_eq!(names(&page), [expected]);
        assert_eq!(page["next_cursor"].is_null(), expected == "Public artifact");
    }
    owner
        .write(|tx| {
            let grant = json!({(ws):{(first):"view"}}).to_string();
            tx.execute("UPDATE devices SET agent_access=?2 WHERE id=?1", params![second, grant])?;
            tx.execute("UPDATE devices SET revoked_at=?2 WHERE id=?1", params![reader, START])?;
            Ok(())
        })
        .unwrap();
    assert_eq!(person(&second).call("files.agent_results", json!({})).await.unwrap_err().code, Code::Denied);
    assert!(person(&reader).call("files.agent_results", json!({})).await.is_err());
}

#[tokio::test]
async fn result_download_rechecks_reader_grants_and_source_while_the_file_is_open() {
    let k = kernel();
    let owner = testkit::owner(&k);
    let ws = owner.workspace().unwrap();
    let first = agent(&owner, "Proof reviewer").await;
    let a = chat(&owner, &first, "Shared print proof").await;
    let bytes = b"violet proof\n".repeat(100_000);
    let store = Store::new(k.clone());
    let file =
        store.write(&format!("agent:{first}"), ws, "Large proof.txt", &bytes, WriteOpts::default()).unwrap();
    let sender = Sender::Agent { agent_id: first.clone() };
    reply(&owner, &a, &sender, START, vec![attachment(&file)], None);
    let reader = new_id("dev");
    let token = "cd_test_artifact_reader";
    owner
        .write(|tx| {
            tx.execute(
                "INSERT INTO devices(id,name,role,token_hash,created_at,workspaces)
                        VALUES(?1,'Proof reader','member',?2,0,?3)",
                params![reader, devices::hash(token), json!([ws]).to_string()],
            )?;
            Ok(())
        })
        .unwrap();
    let member = k.ctx(Actor::Person { device_id: reader.clone(), role: Role::Member }, Some(ws));
    let page = call(&member, "files.agent_results", json!({})).await;
    let input = open_result(&page["items"][0]);
    let preview = call(&member, "files.agent_result", input.clone()).await;
    let link = preview["preview"]["url"].as_str().unwrap();
    let generic = format!("/files/{}?v={}", file.id, file.version);
    assert_eq!(get_file(&k, link, None, ws).await.status(), StatusCode::NOT_FOUND);
    let owner_token = chausar_server::owner_token(&k).unwrap();
    assert_eq!(get_file(&k, link, Some(&owner_token), ws).await.status(), StatusCode::NOT_FOUND);
    let exact = get_file(&k, link, Some(token), ws).await;
    assert_eq!(to_bytes(exact.into_body(), bytes.len()).await.unwrap().as_ref(), bytes.as_slice());

    let response = get_file(&k, link, Some(token), ws).await;
    assert_eq!(response.status(), StatusCode::OK);
    let mut body = response.into_body().into_data_stream();
    let first_chunk = body.next().await.unwrap().unwrap();
    let mut changed = bytes.clone();
    changed[first_chunk.len()] = b'X';
    let blob = store.blob_path(&file.sha256).unwrap();
    std::fs::write(&blob, &changed).unwrap();
    assert!(body.next().await.unwrap().is_err());
    std::fs::write(&blob, &bytes).unwrap();

    for revocation in ["workspace", "selected agents", "private chat"] {
        let preview = call(&member, "files.agent_result", input.clone()).await;
        let link = preview["preview"]["url"].as_str().unwrap();
        let response = get_file(&k, link, Some(token), ws).await;
        assert_eq!(response.status(), StatusCode::OK);
        let mut body = response.into_body().into_data_stream();
        let first_chunk = body.next().await.unwrap().unwrap();
        assert!(!first_chunk.is_empty() && first_chunk.len() < bytes.len());
        match revocation {
            "workspace" => {
                let other =
                    call(&owner, "workspaces.create", json!({"name":"Separate shop","kind":"personal"}))
                        .await;
                call(&owner, "devices.set_workspaces", json!({"id":reader,"workspaces":[other["id"]]})).await;
            }
            "selected agents" => {
                call(
                    &owner,
                    "devices.set_agents",
                    json!({"id":reader,"workspace_id":ws,"agents":{(first.as_str()):"view"}}),
                )
                .await;
            }
            _ => {
                let origin = format!(
                    "{MODEL_CHAT_PREFIX}{}",
                    hex::encode(Sha256::digest(format!("{ws}\0owner\0{first}")))
                );
                owner
                    .write(|tx| {
                        tx.execute("UPDATE conversations SET origin=? WHERE id=?", params![origin, a])?;
                        Ok(())
                    })
                    .unwrap();
            }
        }
        assert!(body.next().await.unwrap().is_err(), "{revocation}");
        assert_eq!(get_file(&k, link, Some(token), ws).await.status(), StatusCode::NOT_FOUND, "{revocation}");
        assert!(member.call("files.agent_result", input.clone()).await.is_err(), "{revocation}");
        match revocation {
            "workspace" => {
                call(&owner, "devices.set_workspaces", json!({"id":reader,"workspaces":[ws]})).await;
            }
            "selected agents" => {
                call(&owner, "devices.set_agents", json!({"id":reader,"workspace_id":ws,"agents":null}))
                    .await;
            }
            _ => {
                let response = get_file(&k, &generic, Some(token), ws).await;
                assert_eq!(response.status(), StatusCode::OK);
                assert_eq!(
                    to_bytes(response.into_body(), bytes.len()).await.unwrap().as_ref(),
                    bytes.as_slice()
                );
            }
        }
    }
}
