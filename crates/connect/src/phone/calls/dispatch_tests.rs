use super::*;
use chausar_kernel::testkit;
use tokio::io::AsyncReadExt;
use tokio::net::TcpListener;
use tokio::sync::Notify;
use tokio_util::sync::CancellationToken;

async fn context() -> Ctx {
    let k = testkit::kernel(vec![]).await;
    let c = testkit::owner(&k);
    c.write(|tx| {
        tx.execute_batch(
            "CREATE TABLE phone_test_permission (allowed INTEGER NOT NULL);
                          INSERT INTO phone_test_permission VALUES (1);",
        )?;
        Ok(())
    })
    .unwrap();
    c
}

fn fixtures() -> (PhoneLine, PhoneParties) {
    let line = PhoneLine {
        id: "fictional-line".into(),
        account: "AC11111111111111111111111111111111".into(),
        number: "+12025550101".into(),
        number_sid: "PN11111111111111111111111111111111".into(),
        incoming: false,
        connected_at: 0,
    };
    let p = PhoneParties {
        line_id: line.id.clone(),
        from: line.number.clone(),
        to: "+12025550102".into(),
        sid: String::new(),
    };
    (line, p)
}

fn request(listener: &TcpListener) -> reqwest::Request {
    reqwest::Client::new()
        .post(format!("http://{}/Calls.json", listener.local_addr().unwrap()))
        .basic_auth("fictional-account", Some("fictional-test-only"))
        .form(&[("To", "+12025550102")])
        .build()
        .unwrap()
}

fn authorize(tx: &Tx, _: Option<&str>, post: &mut twilio::Submission) -> Result<()> {
    if !tx.query_row("SELECT allowed FROM phone_test_permission", [], |r| r.get::<_, bool>(0))? {
        return Err(Error::new(Code::Denied, "Permission withdrawn in the fixture."));
    }
    post.try_send()
}

fn revoke(c: &Ctx) {
    c.write(|tx| {
        tx.execute("UPDATE phone_test_permission SET allowed=0", [])?;
        Ok(())
    })
    .unwrap();
}

#[tokio::test]
async fn a_post_cannot_leave_after_consent_is_revoked_during_connection_setup() {
    let c = context().await;
    let (l, p) = fixtures();
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let connecting = Notify::new();
    let connected = Notify::new();
    let connect = async {
        connecting.notify_one();
        connected.notified().await;
        twilio::Submission::connect(request(&listener)).await
    };
    let change = async {
        connecting.notified().await;
        revoke(&c);
        connected.notify_one();
        let (mut peer, _) = listener.accept().await.unwrap();
        let mut wire = Vec::new();
        peer.read_to_end(&mut wire).await.unwrap();
        assert!(wire.is_empty());
    };
    let (result, ()) = tokio::time::timeout(Duration::from_secs(5), async {
        tokio::join!(submit(&c, connect, &l, &p, None, authorize), change)
    })
    .await
    .unwrap();
    assert!(matches!(result, Dispatch::Rejected(e) if e.code == Code::Denied));
}

#[tokio::test]
async fn cancellation_after_a_post_leaves_preserves_the_uncertain_outcome() {
    let stop = CancellationToken::new();
    let c = context().await.with_cancel(stop.clone());
    let (l, p) = fixtures();
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let wire = request(&listener);
    let peer = async {
        let (mut peer, _) = listener.accept().await.unwrap();
        let mut received = Vec::new();
        let mut chunk = [0; 4096];
        while !received.ends_with(b"To=%2B12025550102") {
            let n = peer.read(&mut chunk).await.unwrap();
            assert_ne!(n, 0);
            received.extend_from_slice(&chunk[..n]);
        }
        // The acknowledgement is withheld while another request writes its revocation.
        revoke(&c);
        stop.cancel();
        let mut rest = Vec::new();
        peer.read_to_end(&mut rest).await.unwrap();
        assert!(rest.is_empty());
    };
    let (result, ()) = tokio::time::timeout(Duration::from_secs(5), async {
        tokio::join!(submit(&c, twilio::Submission::connect(wire), &l, &p, None, authorize), peer)
    })
    .await
    .unwrap();
    assert!(matches!(result, Dispatch::Unknown(_)));
}
