//! Addresses from outside never reach this computer or its network: not by name, not by an
//! address written another way, and not through a redirect.

use chausar_kernel::Code;
use chausar_net::{Guard, Request, Url, blocked, send, send_same_origin};
use std::net::IpAddr;

#[test]
fn every_inside_address_is_blocked_however_written() {
    for a in [
        "127.0.0.1",
        "10.1.2.3",
        "172.16.0.1",
        "192.168.1.1",
        "169.254.169.254",
        "100.100.100.200",
        "0.0.0.0",
        "100.64.0.1",
        "198.18.0.1",
        "224.0.0.1",
        "255.255.255.255",
        "::1",
        "::",
        "::ffff:127.0.0.1",
        "::ffff:169.254.169.254",
        "::127.0.0.1",
        "::a9fe:a9fe",
        "64:ff9b::7f00:1",
        "64:ff9b:1::1",
        "2002:7f00:1::",
        "2002:c0a8:101::",
        "2001:0:4136:e378::1",
        "fe80::1",
        "fc00::1",
        "fd00:ec2::254",
        "ff02::1",
        "fec0::1",
    ] {
        assert!(blocked(a.parse::<IpAddr>().unwrap()), "{a} must be blocked");
    }
    for a in [
        "93.184.216.34",
        "8.8.8.8",
        "2606:4700::1111",
        "::ffff:8.8.8.8",
        "64:ff9b::808:808",
        "2002:808:808::",
    ] {
        assert!(!blocked(a.parse::<IpAddr>().unwrap()), "{a} is public");
    }
}

async fn inside() -> String {
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = l.local_addr().unwrap().port();
    tokio::spawn(async move {
        axum::serve(
            l,
            axum::Router::new().route("/", axum::routing::get(|| async { "router admin page: secret" })),
        )
        .await
        .ok()
    });
    port.to_string()
}

#[tokio::test]
async fn loopback_by_any_spelling_is_refused() {
    let port = inside().await;
    let g = Guard::default();
    for u in [
        format!("http://127.0.0.1:{port}/"),
        format!("http://localhost:{port}/"),
        format!("http://[::ffff:127.0.0.1]:{port}/"),
        format!("http://[::ffff:7f00:1]:{port}/"),
        format!("http://2130706433:{port}/"),
        format!("http://0x7f.1:{port}/"),
    ] {
        let e = send(Request::get(Url::parse(&u).unwrap()), &g)
            .await
            .err()
            .unwrap_or_else(|| panic!("{u} got through"));
        assert_eq!(e.code, Code::Denied, "{u}: {e:?}");
    }
    let e = send(Request::get(Url::parse("file:///etc/passwd").unwrap()), &g).await.err().unwrap();
    assert_eq!(e.code, Code::InvalidInput);
}

#[tokio::test]
async fn a_redirect_home_is_refused() {
    let port = inside().await;
    let to = format!("http://127.0.0.1:{port}/");
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let outer = format!("http://outer.test:{}/", l.local_addr().unwrap().port());
    tokio::spawn(async move {
        let to = to.clone();
        axum::serve(
            l,
            axum::Router::new().route(
                "/",
                axum::routing::get(move || async move { axum::response::Redirect::temporary(&to) }),
            ),
        )
        .await
        .ok()
    });
    // The first hop stands in for a public page: the owner allowed it by name. The second is refused.
    let g = Guard { allowed_hosts: vec![], allow_private: false };
    let e = send(Request::get(Url::parse(&outer.replace("outer.test", "127.0.0.1")).unwrap()), &g)
        .await
        .err()
        .unwrap();
    assert_eq!(e.code, Code::Denied);
    let g = Guard { allowed_hosts: vec!["127.0.0.1".into()], allow_private: false };
    let r =
        send(Request::get(Url::parse(&outer.replace("outer.test", "127.0.0.1")).unwrap()), &g).await.unwrap();
    assert_eq!(r.text(), "router admin page: secret", "only because the owner named that host");
    let e =
        send_same_origin(Request::get(Url::parse(&outer.replace("outer.test", "127.0.0.1")).unwrap()), &g)
            .await
            .err()
            .unwrap();
    assert_eq!(e.code, Code::InvalidInput, "a different port is a different origin");
    let g = Guard {
        allowed_hosts: vec![format!("127.0.0.1:{}", outer.rsplit(':').next().unwrap().trim_end_matches('/'))],
        allow_private: false,
    };
    let e = send(Request::get(Url::parse(&outer.replace("outer.test", "127.0.0.1")).unwrap()), &g)
        .await
        .err()
        .unwrap();
    assert_eq!(e.code, Code::Denied, "the redirect target is checked on its own: {e:?}");
}

async fn listen(router: axum::Router) -> String {
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let a = format!("http://127.0.0.1:{}", l.local_addr().unwrap().port());
    tokio::spawn(async move { axum::serve(l, router).await.ok() });
    a
}

#[tokio::test]
async fn keys_do_not_follow_a_redirect_to_another_place() {
    let echo = |h: axum::http::HeaderMap| async move {
        let mut names: Vec<String> = h.keys().map(|k| k.to_string()).collect();
        names.sort();
        names.join(",")
    };
    let second = listen(axum::Router::new().route("/", axum::routing::get(echo))).await;
    let to = format!("{second}/");
    let first = listen(
        axum::Router::new()
            .route("/", axum::routing::get(move || async move { axum::response::Redirect::temporary(&to) }))
            .route("/same", axum::routing::get(|| async { axum::response::Redirect::temporary("/echo") }))
            .route("/echo", axum::routing::get(echo)),
    )
    .await;
    let g = Guard { allowed_hosts: vec![], allow_private: true };
    let with_keys = |u: String| {
        let mut r = Request::get(Url::parse(&u).unwrap());
        for (k, v) in [
            ("authorization", "Bearer secret"),
            ("x-api-key", "secret"),
            ("cookie", "s=1"),
            ("accept", "text/plain"),
        ] {
            r.headers.insert(k, v.parse().unwrap());
        }
        r
    };
    let seen = send(with_keys(format!("{first}/")), &g).await.unwrap().text();
    assert!(seen.contains("accept"), "{seen}");
    assert!(
        !seen.contains("authorization") && !seen.contains("x-api-key") && !seen.contains("cookie"),
        "{seen}"
    );
    // Within the same place they stay.
    let same = send(with_keys(format!("{first}/same")), &g).await.unwrap().text();
    assert!(same.contains("authorization") && same.contains("x-api-key"), "{same}");
}
