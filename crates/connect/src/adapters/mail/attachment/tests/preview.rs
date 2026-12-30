//! A fictional IMAP service accepts exactly the reads expected for this message.
use super::*;
use tokio::net::TcpListener;

const OP: &str = "inbox.formatted_mail";
const HTML: &str = r#"<head><title>secret</title><style>@import "https://tracker.test"</style></head>
<h2>बिल &amp; सामान</h2><p onclick="call()">Total <b>₹450</b> <em>due</em></p>
<blockquote>Original</blockquote><a href="https://tracker.test">Details</a>
<form><input><p>secret</p><img src="cid:other"></form><svg><text>secret</text></svg>
<script>secret</script><iframe src="https://tracker.test">secret</iframe>
<img src="https://tracker.test"><img src="data:image/png,secret"><img src="CID:logo%40test" alt="Shop">
<img src="cid:logo@test"><img src="cid:vector"><img src="cid:download"><img src="cid:missing">"#;

fn commands(change: bool) -> Vec<(String, String)> {
    let html = STANDARD.encode(HTML);
    let mut image = std::io::Cursor::new(Vec::new());
    image::RgbImage::new(3, 2).write_to(&mut image, image::ImageFormat::Png).unwrap();
    let png = STANDARD.encode(image.into_inner());
    let tree = format!(
        r#"((("text" "plain" NIL NIL NIL "7bit" 5 1)("text" "html" ("charset" "UTF-8") NIL NIL "base64" {} 1) "alternative")("image" "png" NIL "<logo@test>" NIL "base64" {} NIL ("inline" NIL))("image" "svg+xml" NIL "<vector>" NIL "base64" 10)("image" "png" NIL "<download>" NIL "base64" 10 NIL ("attachment" NIL))("image" "png" NIL "<other>" NIL "base64" 10) "related")"#,
        html.len(),
        png.len()
    );
    let meta = metadata(9, HEADER).replace(&structure(), &tree);
    let section = |path: &str, data: &str| {
        let request = META.replace("FLAGS ", &format!("FLAGS BODY.PEEK[{path}]<0.{}> ", data.len() + 1));
        let reply =
            meta.replace("FLAGS ()", &format!("FLAGS () BODY[{path}]<0> {{{}}}\r\n{data}", data.len()));
        (request, reply)
    };
    let mut picture = section("2", &png);
    if change {
        picture.1 = picture.1.replace("<logo@test>", "<else@test>");
    }
    vec![
        (r#"LOGIN "desk@example.test" "fixture""#.into(), String::new()),
        mailbox(81),
        (META.into(), meta.clone()),
        section("1.2", &html),
        picture,
    ]
}

async fn serve(listener: &TcpListener, script: Vec<(String, String)>, before_last: impl FnOnce()) {
    let (socket, _) = listener.accept().await.unwrap();
    let mut peer = BufReader::new(socket);
    peer.get_mut().write_all(b"* OK fictional mail\r\n").await.unwrap();
    let mut before_last = Some(before_last);
    let mut script = script.into_iter();
    while let Some((want, reply)) = script.next() {
        let mut line = String::new();
        peer.read_line(&mut line).await.unwrap();
        let (tag, command) = line.trim_end().split_once(' ').unwrap();
        assert_eq!(command, want);
        if script.len() == 0 {
            before_last.take().unwrap()();
        }
        peer.get_mut().write_all(format!("{reply}{tag} OK done\r\n").as_bytes()).await.unwrap();
    }
    let mut extra = String::new();
    assert_eq!(peer.read_line(&mut extra).await.unwrap(), 0, "unexpected command {extra}");
}

#[tokio::test]
async fn passive_mail_reads_only_matching_sections_and_withholds_changed_or_revoked_results() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let k = testkit::kernel(vec![Box::new(crate::Connect::default())]).await;
    let ws = testkit::first_workspace(&k);
    let owner = testkit::owner(&k);
    let address = "desk@example.test";
    let row = configured(
        &k,
        &ws,
        address,
        json!({
            "address":address, "imap_host":"127.0.0.1","smtp_host":"127.0.0.1",
            "imap_port":listener.local_addr().unwrap().port(),"plain":true
        }),
    );
    let key = folders::source_key(&email::binding(&row), "Orders/Plans");
    // The original poll may have saved only text. A preview never grants a general download.
    let msg = k
        .db()
        .write(|tx| {
            let item = Inbound {
                from: "sender@example.test".into(),
                text: "Plain".into(),
                thread: "<plans@example.test>".into(),
                external_id: format!("folder:{key}:81:9"),
                meta: json!({"message_id":"<plans@example.test>", "folder_ids":["Orders/Plans"]}),
                ..Default::default()
            };
            let filed = crate::inbox::ingest::file_poll(tx, &row, &[item])?;
            crate::inbox::message(tx, &ws, &filed.new_messages[0])
        })
        .unwrap();
    let input = json!({"thread_id":msg.thread_id,"message_id":msg.id});
    let viewer = k.ctx(Actor::Person { device_id: "viewer".into(), role: Role::Viewer }, Some(&ws));
    assert_eq!(viewer.call(OP, input.clone()).await.unwrap_err().code, Code::Denied);
    assert!(testkit::agent(&k, "test").call(OP, input.clone()).await.is_err());
    assert!(owner.call("inbox.mail_attachments", input.clone()).await.is_err());
    assert!(owner.call(OP, json!({"thread_id":"different","message_id":msg.id})).await.is_err());
    let run = async |script, action: &dyn Fn()| {
        tokio::time::timeout(Duration::from_secs(10), async {
            let (result, ()) = tokio::join!(owner.call(OP, input.clone()), serve(&listener, script, action));
            result
        })
        .await
        .unwrap()
    };
    let view = run(commands(false), &|| {}).await.unwrap();
    let text = view.to_string();
    for word in ["बिल & सामान", "₹450", "Original", "Details", "Shop"] {
        assert!(text.contains(word), "{text}");
    }
    for refused in ["secret", "tracker.test", "call()", "logo@test", "cid:", "<img", "href"] {
        assert!(!text.contains(refused), "{text}");
    }
    assert_eq!(view[0]["heading"], true);
    assert_eq!(view[1]["spans"][1]["strong"], true);
    assert_eq!(view[1]["spans"][3]["emphasis"], true);
    assert_eq!(view[2]["quote"], true);
    assert_eq!(text.matches("iVBORw0KGgo").count(), 1);
    let stamp = view
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|block| block["spans"].as_array().unwrap())
        .find(|span| span["png"].is_string())
        .unwrap();
    assert_eq!(stamp["text"], "Shop");
    assert_eq!(run(commands(true), &|| {}).await.unwrap_err().code, Code::Conflict);

    let mut plain = commands(false);
    plain.truncate(3);
    plain[2].1 = metadata(9, HEADER);
    assert_eq!(run(plain, &|| {}).await.unwrap(), json!([]));

    let revoke = || {
        k.db()
            .write(|tx| {
                tx.advance::<ConnectionMachine>(&row.id, ConnectionEvent::Expire, None)?;
                Ok(())
            })
            .unwrap()
    };
    assert!(run(commands(false), &revoke).await.is_err());
    assert!(owner.call(OP, input.clone()).await.is_err());
    assert_eq!(k.db().read(|db| crate::inbox::message(db, &ws, &msg.id)).unwrap().text, "Plain");
    k.shutdown().await;
}
