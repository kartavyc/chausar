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
        "home.arpa",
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
    for success in 0..3 {
        let seen = Mutex::new(Vec::new());
        let found = lookup(&ctx, input(&before), |r| {
            assert!(r.headers.is_empty() && r.body.is_none());
            assert_eq!(r.method, reqwest::Method::GET);
            assert_eq!(r.max_bytes, 128 * 1024);
            assert_eq!(r.timeout, DEADLINE);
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
    assert_eq!(start.elapsed(), Duration::from_secs(12));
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

fn question(r: &Request) -> (String, u16) {
    assert_eq!(r.method, reqwest::Method::GET);
    assert!(r.headers.is_empty() && r.body.is_none());
    assert_eq!(r.url.host_str(), Some("dns.google"));
    assert_eq!(r.url.scheme(), "https");
    assert_eq!(r.url.path(), "/resolve");
    assert_eq!(r.timeout, Duration::from_millis(1500));
    assert_eq!(r.max_bytes, 32 * 1024);
    let pairs = r.url.query_pairs().collect::<Vec<_>>();
    let name = pairs[0].1.to_string();
    let kind = if name == "shop.example" { 15 } else { 33 };
    assert_eq!(r.url.query().unwrap(), format!("name={name}&type={kind}&edns_client_subnet=0.0.0.0/0"));
    (name, kind)
}

fn dns_reply(r: Request, data: &[&str]) -> Answer {
    let (name, kind) = question(&r);
    let rows: Vec<_> = data.iter().map(|data| json!({"name":name,"type":kind,"data":data})).collect();
    let packet = json!({"Status":0, "TC":false, "Question":[{"name":name,"type":kind}], "Answer":rows});
    reply(r.url, &packet.to_string())
}

#[tokio::test]
async fn service_records_follow_directory_failure_and_stop_before_mx() {
    let k = testkit::kernel(vec![Box::new(crate::Connect::default())]).await;
    let ctx = testkit::owner(&k);
    let row = begin(&ctx).await;
    let calls = Mutex::new(Vec::new());
    let result = lookup(&ctx, input(&row), |r| {
        let mut calls = calls.lock().unwrap();
        calls.push(r.url.to_string());
        if calls.len() <= 3 {
            assert_ne!(r.url.host_str(), Some("dns.google"));
            return std::future::ready(Err(Error::unavailable("Could not reach the mail server.")));
        }
        let data: &[&str] = match question(&r).0.as_str() {
            "_imaps._tcp.shop.example" => &["10 1 993 Read.Host.Example.", "20 5 993 backup.example."],
            "_imap._tcp.shop.example" => &["10 65535 143 imap.example."],
            "_submission._tcp.shop.example" => &["1 0 587 submit.host.example."],
            "_submissions._tcp.shop.example" => &["0 0 0 ."],
            _ => panic!("unexpected request"),
        };
        std::future::ready(Ok(dns_reply(r, data)))
    })
    .await
    .unwrap()
    .unwrap();
    assert_eq!(calls.lock().unwrap().len(), 7);
    assert_eq!(result.source, "srv:shop.example");
    assert_eq!((result.imap_host.as_str(), result.imap_port), ("read.host.example", 993));
    assert_eq!((result.smtp_host.as_str(), result.smtp_port), ("submit.host.example", 587));
    assert_eq!(ctx.call("connections.get", json!({"id":row["id"]})).await.unwrap(), row);
}

#[tokio::test]
async fn incomplete_service_records_need_a_complete_matching_provider_document() {
    let k = testkit::kernel(vec![Box::new(crate::Connect::default())]).await;
    let ctx = testkit::owner(&k);
    let row = begin(&ctx).await;
    let provider =
        XML.replace("shop.example", "host.example").replace("Imap.Shop.Example", "in.host.example");
    for (xml, success, disabled) in [
        (provider.as_str(), true, false),
        (XML, false, false),
        ("invalid", false, false),
        (provider.as_str(), false, true),
    ] {
        let seen = Mutex::new(Vec::new());
        let result = lookup(&ctx, input(&row), |r| {
            assert!(r.headers.is_empty() && r.body.is_none());
            let mut calls = seen.lock().unwrap();
            calls.push(r.url.to_string());
            let answer = match calls.len() {
                1..=3 => reply(r.url, ""),
                4..=7 => match question(&r).0.as_str() {
                    "_imaps._tcp.shop.example" if disabled => dns_reply(r, &["0 0 0 ."]),
                    "_imaps._tcp.shop.example" => dns_reply(r, &["1 0 993 partial.example."]),
                    "_submission._tcp.shop.example" => dns_reply(r, &["0 0 25 relay.example."]),
                    "_submissions._tcp.shop.example" => reply(r.url, "not JSON"),
                    _ => dns_reply(r, &[]),
                },
                8 => {
                    assert_eq!(question(&r).1, 15);
                    dns_reply(r, &["20 mx.backup.example.", "5 mx.host.example."])
                }
                9 => {
                    assert_eq!(r.url.as_str(), "https://autoconfig.thunderbird.net/v1.1/host.example");
                    reply(r.url, xml)
                }
                _ => panic!("never contact a DNS target"),
            };
            std::future::ready(Ok(answer))
        })
        .await
        .unwrap();
        assert_eq!(seen.lock().unwrap().len(), 9);
        assert_eq!(result.is_some(), success);
        if let Some(found) = result {
            assert_eq!(found.source, "mx:host.example");
            assert_eq!(found.imap_host, "in.host.example");
            assert_eq!(found.smtp_host, "smtp.outside.example");
        }
    }
}

#[tokio::test]
async fn missing_mx_and_failed_or_oversized_answers_leave_the_mailbox_alone() {
    let k = testkit::kernel(vec![Box::new(crate::Connect::default())]).await;
    let ctx = testkit::owner(&k);
    let row = begin(&ctx).await;
    for failure in 0..5 {
        let result = lookup(&ctx, input(&row), |r| {
            let mut response = if r.url.host_str() == Some("dns.google") {
                match question(&r).1 {
                    15 if failure == 0 => dns_reply(r, &[]),
                    15 if failure == 1 => dns_reply(r, &["0 ."]),
                    15 => dns_reply(r, &["10 mx.host.example."]),
                    _ => dns_reply(r, &[]),
                }
            } else {
                assert!(!r.url.path().ends_with("/host.example"));
                reply(r.url, "")
            };
            if response.url.host_str() == Some("dns.google") {
                match failure {
                    2 => response.status = 503,
                    3 => response.url = Url::parse("https://elsewhere.example/").unwrap(),
                    4 => response.body.resize(32 * 1024 + 1, b' '),
                    _ => (),
                }
            }
            std::future::ready(Ok(response))
        })
        .await
        .unwrap();
        assert!(result.is_none());
    }
    assert_eq!(ctx.call("connections.get", json!({"id":row["id"]})).await.unwrap(), row);
}

#[tokio::test]
async fn changed_mailbox_stops_dns_even_when_the_last_response_is_empty() {
    let k = testkit::kernel(vec![Box::new(crate::Connect::default())]).await;
    let ctx = testkit::owner(&k);
    for change_at in [4, 8, 9] {
        let row = begin(&ctx).await;
        let count = std::cell::Cell::new(0);
        let error = lookup(&ctx, input(&row), |r| {
            count.set(count.get() + 1);
            if count.get() == change_at {
                ctx.write(|tx| {
                    tx.execute(
                        "UPDATE connections SET label='Replaced' WHERE id=?",
                        [input(&row).connection_id],
                    )?;
                    Ok(())
                })
                .unwrap();
            }
            let answer = if count.get() == 8 && change_at == 9 {
                dns_reply(r, &["10 mx.host.example."])
            } else {
                reply(r.url, "")
            };
            std::future::ready(Ok(answer))
        })
        .await
        .unwrap_err();
        assert_eq!(error.code, Code::Conflict);
        assert_eq!(count.get(), change_at);
    }
}

#[tokio::test(start_paused = true)]
async fn even_a_slow_mx_answer_and_unreachable_provider_fit_the_original_budget() {
    let k = testkit::kernel(vec![Box::new(crate::Connect::default())]).await;
    let ctx = testkit::owner(&k);
    let row = begin(&ctx).await;
    let start = tokio::time::Instant::now();
    let result = lookup(&ctx, input(&row), |r| async move {
        if r.url.host_str() == Some("dns.google") && question(&r).1 == 15 {
            tokio::time::sleep(Duration::from_millis(1400)).await;
            return Ok(dns_reply(r, &["10 mx.provider.example."]));
        }
        std::future::pending().await
    })
    .await
    .unwrap();
    assert!(result.is_none());
    assert_eq!(start.elapsed(), Duration::from_millis(14900));
}
