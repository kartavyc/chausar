//! Finding 67 of the safety review: one stranger must not close a client's enquiry form for others.
//! Behind this computer's own tunnel everyone comes from the same address, and a forwarded address
//! is whatever the sender wrote, so neither may decide who is who unless the owner named the proxy.

#[path = "support/sites.rs"]
mod fixture;
mod support;

use chausar_content::ContentModule;
use chausar_content::site::web::{self, NETWORK_ASIDE, PER_NETWORK, PER_SENDER, SENDER_ASIDE, WINDOW};
use chausar_content::site::{SiteRoutes, SitesModule};
use chausar_kernel::testkit::{self, owner};
use chausar_kernel::{Ctx, Kernel, MINUTE};
use serde_json::json;
use std::net::{IpAddr, SocketAddr};
use support::call;

const GOOD: &str = "lang=en&name=Somebody&phone=%2B91+90000+55555&consent=yes&message=Hello";

async fn site() -> (Kernel, Ctx, String, String, String) {
    let k = testkit::kernel(vec![Box::new(ContentModule), Box::new(SitesModule)]).await;
    let c = owner(&k);
    let s = call(&c, "sites.save", json!({"title": "Sahyadri Realty", "body": fixture::body(None, "plain")}))
        .await;
    let id = s["site"]["id"].as_str().unwrap().to_string();
    call(&c, "sites.texts_propose", json!({"site_id": id, "texts": fixture::texts()})).await;
    call(&c, "sites.texts_decide", json!({"site_id": id, "approve": true})).await;
    call(&c, "sites.form_address", json!({"address": "https://enquiries.sahyadri-realty.test"})).await;
    call(&c, "sites.build", json!({"site_id": id})).await;
    let key = call(&c, "sites.get", json!({"site_id": &id})).await["site"]["form_key"]
        .as_str()
        .unwrap()
        .to_string();
    let app = chausar_server::Routes::routes(&SiteRoutes, &k);
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let a = l.local_addr().unwrap();
    tokio::spawn(async move {
        axum::serve(l, app.into_make_service_with_connect_info::<SocketAddr>()).await.unwrap();
    });
    (k, c, id, key, format!("http://{a}"))
}

/// Post `n` enquiries at once, each with its own made-up first forwarded address.
async fn flood(base: &str, key: &str, n: usize, tail: &str) -> Vec<u16> {
    let http = reqwest::Client::builder().redirect(reqwest::redirect::Policy::none()).build().unwrap();
    let all = (0..n).map(|i| {
        let (http, url) = (http.clone(), format!("{base}/f/{key}"));
        let from = format!("10.9.{}.{}{tail}", i / 200, i % 200);
        async move {
            http.post(url).header("x-forwarded-for", from).body(GOOD).send().await.unwrap().status().as_u16()
        }
    });
    many(all).await
}
/// Many at once, as many connections as a small server takes.
async fn many(all: impl Iterator<Item = impl std::future::Future<Output = u16>>) -> Vec<u16> {
    use futures::StreamExt;
    futures::stream::iter(all).buffer_unordered(64).collect().await
}
async fn one(base: &str, key: &str, from: &str, name: &str) -> u16 {
    reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .unwrap()
        .post(format!("{base}/f/{key}"))
        .header("x-forwarded-for", from)
        .body(GOOD.replace("Somebody", name))
        .send()
        .await
        .unwrap()
        .status()
        .as_u16()
}
fn rows(k: &Kernel, id: &str) -> (i64, i64) {
    k.db()
        .read(|c| {
            Ok(c.query_row(
                "SELECT count(*), coalesce(sum(aside),0) FROM sites_enquiries WHERE site_id=?",
                [id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )?)
        })
        .unwrap()
}

fn busy(k: &Kernel) -> i64 {
    k.db()
        .read(|c| {
            Ok(c.query_row("SELECT count(*) FROM events WHERE topic='sites' AND kind='busy'", [], |r| {
                r.get(0)
            })?)
        })
        .unwrap()
}
async fn newest(c: &Ctx, id: &str) -> serde_json::Value {
    call(c, "sites.enquiries", json!({"site_id": id})).await[0].clone()
}

/// Third attack, 67 again: 35 from one sender shut the form for a real customer, ten minutes at a time.
/// Now a flood from one sender, or from one network, uses up its own share; everybody else is kept
/// as usual, every time, for two hours.
#[tokio::test(flavor = "multi_thread")]
async fn a_flood_from_one_sender_or_network_never_shuts_the_form_for_anybody_else() {
    let (k, c, id, key, base) = site().await;
    call(&c, "settings.set", json!({"key": web::PROXIES, "value": ["127.0.0.1"]})).await;
    for round in 0..10 {
        // 500 in a minute: from one address, or every other time from 500 addresses in one network.
        let tail = if round % 2 == 0 { ", 203.0.113.9".to_string() } else { String::new() };
        let codes = if round % 2 == 0 {
            flood(&base, &key, 500, &tail).await
        } else {
            let http =
                reqwest::Client::builder().redirect(reqwest::redirect::Policy::none()).build().unwrap();
            let all = (0..500).map(|i| {
                let (http, url) = (http.clone(), format!("{base}/f/{key}"));
                let from = format!("198.18.{}.{}", 7, i % 250 + 1);
                async move {
                    http.post(url)
                        .header("x-forwarded-for", from)
                        .body(GOOD)
                        .send()
                        .await
                        .unwrap()
                        .status()
                        .as_u16()
                }
            });
            many(all).await
        };
        assert!(codes.iter().all(|s| [303, 429].contains(s)), "{codes:?}");
        let (taken, waits) =
            (codes.iter().filter(|s| **s == 303).count(), codes.iter().filter(|s| **s == 429).count());
        let share = if round % 2 == 0 { PER_SENDER + SENDER_ASIDE } else { PER_NETWORK + NETWORK_ASIDE };
        assert_eq!((taken, waits), (share, 500 - share), "round {round}: its own share, then it alone waits");
        // A real customer, somewhere else, is kept as usual, not put aside.
        let name = format!("A real customer {round}");
        assert_eq!(one(&base, &key, "192.0.2.44", &name).await, 303, "round {round}");
        let e = newest(&c, &id).await;
        assert_eq!(
            (e["fields"]["fields"]["name"].as_str(), e["aside"].as_bool()),
            (Some(name.as_str()), Some(false)),
            "{e}"
        );
        k.clock().advance(12 * MINUTE);
    }
    // The owner heard once that there is a flood, and the flood cost little: a fixed share a round.
    assert_eq!(busy(&k), 1);
    assert!(rows(&k, &id).0 <= 10 * (PER_NETWORK + NETWORK_ASIDE) as i64 + 10);
}

/// Behind this computer's own tunnel nobody can be told apart: past the gentle limit everything is
/// taken and put aside, nobody is refused, and a real customer's enquiry is among them.
#[tokio::test(flavor = "multi_thread")]
async fn behind_the_tunnel_everything_is_taken_and_put_aside_never_refused() {
    let (k, c, id, key, base) = site().await;
    let codes = flood(&base, &key, 40, "").await;
    assert!(codes.iter().all(|s| *s == 303), "{codes:?}");
    assert_eq!(one(&base, &key, "198.51.100.77", "A real customer").await, 303);
    let e = newest(&c, &id).await;
    assert_eq!(e["fields"]["fields"]["name"], "A real customer");
    assert_eq!(rows(&k, &id), (41, 41 - PER_SENDER as i64));
    assert_eq!(busy(&k), 1);
    // Ten minutes on, the gentle limit is fresh again.
    k.clock().advance(WINDOW + 1);
    assert_eq!(one(&base, &key, "198.51.100.77", "Next morning").await, 303);
    assert_eq!(newest(&c, &id).await["aside"], false);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_forwarded_address_counts_only_from_the_proxy_the_owner_named() {
    let (k, c, id, key, base) = site().await;
    call(&c, "settings.set", json!({"key": web::PROXIES, "value": ["127.0.0.1"]})).await;
    // The proxy adds the real address last; what the sender wrote in front of it is not believed.
    let codes = flood(&base, &key, PER_SENDER + 3, ", 203.0.113.9").await;
    assert!(codes.iter().all(|s| *s == 303));
    assert_eq!(rows(&k, &id).1, 3, "one sender however many first addresses it invents");
    // Somebody else behind the same proxy is somebody else.
    assert_eq!(one(&base, &key, "198.51.100.77", "Another customer").await, 303);
    let list = call(&c, "sites.enquiries", json!({"site_id": &id})).await;
    assert_eq!(list[0]["aside"], false);
}

#[test]
fn who_sent_it() {
    let local: IpAddr = "127.0.0.1".parse().unwrap();
    let proxy: IpAddr = "10.0.0.2".parse().unwrap();
    // No proxy named: the peer, whatever the header says.
    assert_eq!(web::sender_of(Some(local), Some("1.2.3.4"), &[]), "127.0.0.1");
    // From a named proxy: the last address that is not one of the owner's proxies.
    assert_eq!(web::sender_of(Some(proxy), Some("1.2.3.4, 5.6.7.8"), &[proxy]), "5.6.7.8");
    assert_eq!(web::sender_of(Some(proxy), Some("1.2.3.4, 5.6.7.8, 10.0.0.2"), &[proxy]), "5.6.7.8");
    // Nonsense from a named proxy: the proxy itself.
    assert_eq!(web::sender_of(Some(proxy), Some("not an address"), &[proxy]), "10.0.0.2");
    // Its network, and whether anybody can be told apart there.
    assert_eq!(
        web::who(Some(proxy), Some("5.6.7.8"), &[proxy]),
        ("5.6.7.8".into(), "5.6.7.0/24".into(), true)
    );
    assert!(!web::who(Some(local), Some("5.6.7.8"), &[]).2, "the tunnel: everyone looks the same");
    assert!(!web::who(Some(proxy), Some("junk"), &[proxy]).2, "a proxy with nobody named behind it");
    let v6: IpAddr = "2001:db8:1:2::9".parse().unwrap();
    assert_eq!(web::who(Some(v6), None, &[]).1, "2001:db8:1::/48");
}

fn sent(from: &str, name: &str) -> web::Sent {
    said(from, name, "Hello")
}
fn said(from: &str, name: &str, message: &str) -> web::Sent {
    let fields = [
        ("lang", "en"),
        ("name", name),
        ("phone", "+91 90000 55555"),
        ("consent", "yes"),
        ("message", message),
    ]
    .into_iter()
    .map(|(a, b)| (a.to_string(), b.to_string()))
    .collect();
    web::Sent { fields, from: from.into(), network: "net".into(), apart: false, test: false }
}
fn aside_size(k: &Kernel) -> (i64, i64) {
    k.db()
        .read(|c| {
            Ok(c.query_row(
                "SELECT count(*), coalesce(sum(length(fields)+length(consent)+coalesce(length(page),0)),0) FROM sites_enquiries WHERE aside=1",
                [],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )?)
        })
        .unwrap()
}
fn kind(k: &Kernel, kind: &str) -> i64 {
    k.db()
        .read(|c| {
            Ok(c.query_row("SELECT count(*) FROM events WHERE topic='sites' AND kind=?", [kind], |r| {
                r.get(0)
            })?)
        })
        .unwrap()
}

/// What a flood can store is bounded, in rows and bytes: at the bound what looks most like the flood
/// goes first, an enquiry kept as usual is never touched, and the owner hears once.
#[tokio::test(flavor = "multi_thread")]
async fn a_flood_past_the_bound_stays_under_it_and_real_customers_stay() {
    let (k, c, id, key, _) = site().await;
    let real = web::take(&k, &key, sent("someone", "A real customer"), web::Judged::Usual).unwrap();
    assert!(matches!(real, web::Took::Kept { aside: false, .. }));
    // The same words from one sender, past the bound: always taken, the bound always kept.
    for _ in 0..web::ASIDE_SITE_ROWS + 150 {
        let t = web::take(&k, &key, sent("flood", "Flood"), web::Judged::Aside).unwrap();
        assert!(matches!(t, web::Took::Kept { aside: true, .. }));
    }
    let (rows, bytes) = aside_size(&k);
    assert!(rows <= web::ASIDE_SITE_ROWS && bytes <= web::ASIDE_SITE_BYTES, "{rows} rows, {bytes} bytes");
    assert_eq!(usual(&k, &id), 1, "the real customer, kept as usual");
    assert_eq!((kind(&k, "busy"), kind(&k, "full")), (1, 0));
    // Nothing alike at all (other words, other senders, other minutes): the flood is gone first,
    // then the form turns visitors away and the owner is told plainly, once, to name the proxy.
    let mut refused = 0;
    for i in 0..web::ASIDE_SITE_ROWS + 20 {
        k.clock().advance(61 * 1000);
        match web::take(
            &k,
            &key,
            said(
                &format!("s{i}"),
                &format!("Person {i}"),
                &format!("Words of their own {}", words(i as usize)),
            ),
            web::Judged::Aside,
        ) {
            Ok(_) => {}
            Err(e) => {
                assert_eq!(e.recovery.as_deref(), Some("Call or WhatsApp the business."));
                refused += 1;
            }
        }
    }
    assert!(refused > 0 && aside_size(&k).0 <= web::ASIDE_SITE_ROWS);
    assert_eq!(kind(&k, "full"), 1);
    let note: String = k
        .db()
        .read(|c| {
            Ok(c.query_row("SELECT data FROM events WHERE topic='sites' AND kind='full'", [], |r| r.get(0))?)
        })
        .unwrap();
    assert!(note.contains("sites.proxies"), "{note}");
    assert_eq!(usual(&k, &id), 1, "still there");
    let _ = c;
}
fn usual(k: &Kernel, id: &str) -> i64 {
    k.db()
        .read(|c| {
            Ok(c.query_row(
                "SELECT count(*) FROM sites_enquiries WHERE site_id=? AND aside=0 AND fields LIKE '%A real customer%'",
                [id],
                |r| r.get(0),
            )?)
        })
        .unwrap()
}

/// Words unlike any other's for every number, without digits (those do not count as words).
fn words(i: usize) -> String {
    let w = [
        "ochre", "plinth", "garnet", "tamarind", "lattice", "cobalt", "mango", "veranda", "saffron",
        "harbour",
    ];
    format!("{} {} {} {}", w[i % 10], w[i / 10 % 10], w[i / 100 % 10], w[i / 1000 % 10])
}

/// Safety finding 80: whoever was thanked is kept. Behind the tunnel everybody shares one sender and
/// often one minute, so only the same words mark the flood; a real customer amid a flood with the
/// same words, or with random words, is kept to the end or told at once, never thanked and lost.
#[tokio::test(flavor = "multi_thread")]
async fn whoever_was_thanked_is_kept_even_when_the_store_is_full() {
    let (k, _c, id, key, _) = site().await;
    let left = |name: &str| -> i64 {
        k.db()
            .read(|c| {
                Ok(c.query_row(
                    "SELECT count(*) FROM sites_enquiries WHERE site_id=? AND fields LIKE ?",
                    [id.as_str(), &format!("%{name}%")],
                    |r| r.get(0),
                )?)
            })
            .unwrap()
    };
    // The reviewer's case: the store full of one flood, the same minute, the same sender (the tunnel).
    for i in 0..web::ASIDE_SITE_ROWS {
        web::take(&k, &key, said("tunnel", &format!("Bot {i}"), "Cheap loans call 9000"), web::Judged::Aside)
            .unwrap();
    }
    let real = web::take(
        &k,
        &key,
        said("tunnel", "Meera Shah", "Is the 2BHK in Baner still free?"),
        web::Judged::Aside,
    );
    assert!(real.is_ok(), "room is kept for words unlike all others: {:?}", real.err());
    for i in 0..500 {
        web::take(
            &k,
            &key,
            said("tunnel", &format!("Bot x{i}"), "Cheap loans call 9100"),
            web::Judged::Aside,
        )
        .unwrap();
    }
    assert_eq!(left("Meera Shah"), 1, "thanked, so kept");
    assert!(aside_size(&k).0 <= web::ASIDE_SITE_ROWS);
    // A flood with random words fills what is left: then each new one is refused at once, before
    // any thank-you, and whoever was thanked stays.
    let mut thanked = vec![];
    for i in 0..web::ASIDE_SITE_ROWS as usize {
        let name = format!("Visitor {i}");
        if web::take(&k, &key, said("tunnel", &name, &words(i)), web::Judged::Aside).is_ok() && i % 97 == 0 {
            thanked.push(name);
        }
        if i == 1000 {
            match web::take(
                &k,
                &key,
                said("tunnel", "Arjun Rao", "Do you have shops to let?"),
                web::Judged::Aside,
            ) {
                Ok(_) => thanked.push("Arjun Rao".into()),
                Err(e) => assert_eq!(e.recovery.as_deref(), Some("Call or WhatsApp the business.")),
            }
        }
    }
    for i in 0..300 {
        let _ = web::take(
            &k,
            &key,
            said("tunnel", &format!("Bot y{i}"), "Cheap loans call 9200"),
            web::Judged::Aside,
        );
    }
    for name in thanked.iter().chain(["Meera Shah".to_string()].iter()) {
        assert_eq!(left(&format!("\"{name}\"")), 1, "{name} was thanked and must still be there");
    }
    assert!(aside_size(&k).0 <= web::ASIDE_SITE_ROWS);
    assert_eq!(kind(&k, "full"), 1);
}
