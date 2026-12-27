//! The one rule for saved secrets (`chausar_net::secret`), and its redirects.

use chausar_net::Url;
use chausar_net::secret::{may_carry, redirects};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

#[test]
fn encrypted_or_this_computer_only() {
    for ok in [
        "https://api.example.com/v1",
        "http://localhost:8080/v1",
        "http://LOCALHOST/",
        "http://127.0.0.1:1234",
        "http://[::1]:9/",
    ] {
        assert!(may_carry(&Url::parse(ok).unwrap()).is_ok(), "{ok}");
    }
    for bad in [
        "http://api.example.com",
        "http://192.168.1.5:11434",
        "http://10.0.0.2/",
        "http://studio.local:9",
        "http://localhost.evil.example/",
        "http://127.0.0.1.evil.example/",
        "http://[::ffff:7f00:1]/",
        "ftp://example.com/",
    ] {
        let e = may_carry(&Url::parse(bad).unwrap()).unwrap_err();
        assert!(e.recovery.unwrap_or_default().contains("https://"), "{bad}");
    }
}

/// Answers every request with a redirect to `to`, and counts.
async fn sends_to(to: String) -> (String, Arc<AtomicUsize>) {
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let me = format!("http://{}", l.local_addr().unwrap());
    let n = Arc::new(AtomicUsize::new(0));
    let seen = n.clone();
    tokio::spawn(async move {
        while let Ok((mut s, _)) = l.accept().await {
            seen.fetch_add(1, Ordering::SeqCst);
            let to = to.clone();
            tokio::spawn(async move {
                let mut buf = [0u8; 4096];
                let n = s.read(&mut buf).await.unwrap_or(0);
                let arrived = String::from_utf8_lossy(&buf[..n]).starts_with("GET /done");
                let r = if to.is_empty() || arrived {
                    "HTTP/1.1 200 OK\r\ncontent-length: 2\r\nconnection: close\r\n\r\nok".to_string()
                } else {
                    format!(
                        "HTTP/1.1 302 Found\r\nlocation: {to}\r\ncontent-length: 0\r\nconnection: close\r\n\r\n"
                    )
                };
                let _ = s.write_all(r.as_bytes()).await;
            });
        }
    });
    (me, n)
}

#[tokio::test]
async fn a_secret_does_not_follow_a_redirect_to_another_place() {
    let (there, hits) = sends_to(String::new()).await;
    // Another place, even on this computer: by name instead of address is another origin.
    let (here, _) = sends_to(format!("{}/took", there.replace("127.0.0.1", "localhost"))).await;
    let http = reqwest::Client::builder().redirect(redirects()).build().unwrap();
    let r = http.get(&here).bearer_auth("k").send().await.unwrap();
    assert_eq!(r.status(), 302);
    assert_eq!(hits.load(Ordering::SeqCst), 0);
    // Within the same place it is followed.
    let (same, n) = sends_to("/done".into()).await;
    let r = http.get(&same).bearer_auth("k").send().await.unwrap();
    assert_eq!(r.status(), 200);
    assert_eq!(n.load(Ordering::SeqCst), 2);
}
