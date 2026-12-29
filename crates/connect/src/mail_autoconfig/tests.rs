//! In-memory HTTP answers only. Never resolve a fixture or contact ISPDB.
use super::*;
use chausar_kernel::{Actor, Autonomy, Code, Module, Role, testkit};
use serde_json::{Value, json};
use std::sync::Mutex;

const XML: &str = r#"<?xml version="1.0"?>
<clientConfig version="1.1">
  <emailProvider id="example.test">
    <domain>shop.example</domain>
    <displayName>Shop &amp; Sons</displayName>
    <incomingServer type="pop3"><hostname>ignored.example</hostname></incomingServer>
    <!-- Only direct children of the matching server are settings. -->
    <incomingServer type="imap">
      <hostname>Imap.Shop.Example</hostname><port>993</port><socketType>SSL</socketType>
      <username>%EMAILADDRESS%</username>
    </incomingServer>
    <outgoingServer type="smtp">
      <hostname>smtp.outside.example</hostname><port>587</port><socketType>STARTTLS</socketType>
    </outgoingServer>
  </emailProvider>
</clientConfig>"#;

#[test]
fn requires_one_matching_provider_and_a_complete_encrypted_pair() {
    let read = |xml: &str| parse(xml.as_bytes(), "shop.example", "shop.example");
    let settings = read(XML).unwrap();
    assert_eq!(settings.imap_host, "imap.shop.example");
    assert_eq!(settings.smtp_host, "smtp.outside.example");
    assert_eq!((settings.imap_port, settings.smtp_port), (993, 587));
    let other = XML.replace("587", "465").replace("STARTTLS", "SSL").replace("993", "143").replacen(
        ">SSL<",
        ">STARTTLS<",
        1,
    );
    assert!(read(&other).is_some());
    for malformed in [
        XML.replace("STARTTLS", "plain"),
        XML.replace("993", "143"),
        XML.replace("587", "465"),
        XML.replace("587", "65536"),
        XML.replace("imap\"", "pop3\""),
        XML.replace("shop.example", "other.example"),
        XML.replace(
            "<outgoingServer",
            "</emailProvider><emailProvider><domain>shop.example</domain><outgoingServer",
        ),
        XML.replace("</hostname>", "</hostname><hostname>extra.example</hostname>"),
        XML.replace("Imap.Shop.Example", "<x>imap.shop.example</x>"),
        XML.replace("</clientConfig>", ""),
        XML.replace("<clientConfig", "<!DOCTYPE x><clientConfig"),
        XML.repeat(2),
        " ".repeat(LIMIT) + XML,
        "<x>".repeat(20) + XML + &"</x>".repeat(20),
    ] {
        assert!(read(&malformed).is_none());
    }
    for invalid in [
        "127.0.0.1",
        "127.0x1",
        "[::1]",
        "localhost",
        "abc.local",
        "host.internal",
        "one@shop.example",
        "shop.example:443",
        "shop.example/?x",
        "shop.example#x",
        "shop.example.",
        "https://shop.example",
        "a..example",
        "a%2eb.example",
        "smtp.123",
        "smtp.home.arpa",
    ] {
        assert!(hostname(invalid).is_none(), "{invalid}");
        assert!(read(&XML.replace("smtp.outside.example", invalid)).is_none());
    }
}

async fn begin(ctx: &Ctx) -> Value {
    let start = ctx.call("connections.start", json!({"connector":"mail"})).await.unwrap();
    ctx.call("connections.get", json!({"id":start["connection_id"]})).await.unwrap()
}

fn input(row: &Value) -> MailLookup {
    MailLookup {
        connection_id: row["id"].as_str().unwrap().into(),
        domain: "Shop.Example".into(),
        review: row["removal_review"].as_str().unwrap().into(),
    }
}

fn reply(url: Url, xml: &str) -> Answer {
    Answer { url, status: 200, body: xml.as_bytes().to_vec(), headers: Default::default() }
}

#[tokio::test]
async fn requests_are_bounded_domain_only_and_stop_at_the_first_usable_result() {
    let k = testkit::kernel(vec![Box::new(crate::Connect::default())]).await;
    let ctx = testkit::owner(&k);
    let before = begin(&ctx).await;
    let paths = [
        "https://autoconfig.shop.example/mail/config-v1.1.xml",
        "https://shop.example/.well-known/autoconfig/mail/config-v1.1.xml",
        "https://autoconfig.thunderbird.net/v1.1/shop.example",
    ];
    for success in 0..=3 {
        let seen = Mutex::new(Vec::new());
        let found = lookup(&ctx, input(&before), |r| {
            assert!(r.headers.is_empty() && r.body.is_none());
            assert_eq!(r.method, reqwest::Method::GET);
            assert_eq!(r.max_bytes, 128 * 1024);
            assert_eq!(r.timeout, Duration::from_secs(5));
            let mut calls = seen.lock().unwrap();
            let index = calls.len();
            calls.push(r.url.to_string());
            let mut response = reply(r.url, XML);
            if index != success {
                match index {
                    0 => response.status = 404,
                    1 => response.url = Url::parse("http://shop.example/").unwrap(),
                    _ => response.body = vec![0; LIMIT + 1],
                }
            }
            std::future::ready(Ok(response))
        })
        .await
        .unwrap();
        assert_eq!(*seen.lock().unwrap(), &paths[..(success + 1).min(3)]);
        assert_eq!(
            found.map(|s| s.source),
            paths.get(success).map(|p| Url::parse(p).unwrap().host_str().unwrap().to_string())
        );
    }
    let after = ctx.call("connections.get", json!({"id":before["id"]})).await.unwrap();
    assert_eq!(before, after);
}

#[tokio::test(start_paused = true)]
async fn hanging_sources_have_a_total_bound() {
    let k = testkit::kernel(vec![Box::new(crate::Connect::default())]).await;
    let ctx = testkit::owner(&k);
    let row = begin(&ctx).await;
    let start = tokio::time::Instant::now();
    assert!(lookup(&ctx, input(&row), |_| std::future::pending()).await.unwrap().is_none());
    assert_eq!(start.elapsed(), 3 * DEADLINE);
}

#[tokio::test]
async fn wrong_installation_and_a_mailbox_changed_during_lookup_are_refused() {
    let k = testkit::kernel(vec![Box::new(crate::Connect::default())]).await;
    let ctx = testkit::owner(&k);
    let first = begin(&ctx).await;
    let second = begin(&ctx).await;
    let mut wrong = input(&first);
    wrong.connection_id = input(&second).connection_id;
    let refused = lookup(&ctx, wrong, |_| -> std::future::Ready<Result<Answer>> { panic!("no request") })
        .await
        .unwrap_err();
    assert_eq!(refused.code, Code::Conflict);
    let changed = lookup(&ctx, input(&first), |request| {
        ctx.write(|tx| {
            tx.execute(
                "UPDATE connections SET account=? WHERE id=?",
                [
                    json!({"name":"Counter","id":"counter@other.example","email":"counter@other.example"})
                        .to_string(),
                    input(&first).connection_id,
                ],
            )?;
            Ok(())
        })
        .unwrap();
        std::future::ready(Ok(reply(request.url, XML)))
    })
    .await
    .unwrap_err();
    assert_eq!(changed.code, Code::Conflict);
    let current = ctx.call("connections.get", json!({"id":first["id"]})).await.unwrap();
    assert_eq!(check(&ctx, &input(&current)).unwrap_err().code, Code::Conflict);
}

struct Level(Autonomy);
#[async_trait::async_trait]
impl Module for Level {
    fn name(&self) -> &'static str {
        "level"
    }
    fn register(&self, s: &mut Setup) {
        let level = self.0;
        s.autonomy(move |_, _, _| Ok(level));
    }
}

#[tokio::test]
async fn only_the_owner_can_initiate_and_the_operation_refuses_an_address() {
    let op = "connections.mail_autoconfig";
    for level in [Autonomy::Suggest, Autonomy::Prepare, Autonomy::WithinLimits, Autonomy::Autonomous] {
        let k = testkit::kernel(vec![Box::new(crate::Connect::default()), Box::new(Level(level))]).await;
        let owner = testkit::owner(&k);
        let row = begin(&owner).await;
        let call = json!({"connection_id":row["id"], "domain":"shop.example", "review":"stale"});
        let person = |role| {
            k.ctx(Actor::Person { device_id: "desk".into(), role }, Some(&testkit::first_workspace(&k)))
        };
        for actor in [testkit::agent(&k, "desk"), person(Role::Viewer), person(Role::Member)] {
            assert_eq!(actor.call(op, call.clone()).await.unwrap_err().code, Code::Denied);
        }
        assert_eq!(owner.call(op, call.clone()).await.unwrap_err().code, Code::Conflict);
        let mut bad = call;
        bad["domain"] = json!("owner@shop.example");
        assert_eq!(owner.call(op, bad.clone()).await.unwrap_err().code, Code::InvalidInput);
        bad["address"] = json!("owner@shop.example");
        assert!(serde_json::from_value::<MailLookup>(bad).is_err());
    }
}
