use super::*;
use ::ring::{rand::SystemRandom, signature::Ed25519KeyPair};
use rustls::{
    ServerConfig, ServerConnection, StreamOwned, pki_types::PrivatePkcs8KeyDer,
    server::AlwaysResolvesServerRawPublicKeys, sign::CertifiedKey,
};
use serde_json::json;
use std::{
    io::{Read, Write},
    net::TcpListener,
    thread,
};

fn fixture() -> (String, Arc<ServerConfig>) {
    let key = Ed25519KeyPair::generate_pkcs8(&SystemRandom::new()).unwrap();
    let signer =
        ring::sign::any_supported_type(&PrivatePkcs8KeyDer::from(key.as_ref().to_vec()).into()).unwrap();
    let spki = signer.public_key().unwrap().as_ref().to_vec();
    let certified = CertifiedKey::new(vec![spki.clone().into()], signer);
    let mut config = ServerConfig::builder_with_provider(Arc::new(provider()))
        .with_protocol_versions(&[&rustls::version::TLS13])
        .unwrap()
        .with_no_client_auth()
        .with_cert_resolver(Arc::new(AlwaysResolvesServerRawPublicKeys::new(Arc::new(certified))));
    config.alpn_protocols = vec![b"http/1.1".to_vec()];
    (hex::encode(spki), Arc::new(config))
}

#[test]
fn a_replaced_listener_cannot_receive_the_owner_headers_or_request_body() {
    let (pin, server) = fixture();
    let (_, other) = fixture();
    for (config, current, expected) in
        [(other, true, false), (server.clone(), false, false), (server, true, true)]
    {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let endpoint = Endpoint {
            pid: 42,
            engine: "127.0.0.1:4680".parse().unwrap(),
            addr: listener.local_addr().unwrap(),
            spki: pin.clone(),
        };
        let read = thread::spawn(move || {
            let (socket, _) = listener.accept().unwrap();
            socket.set_read_timeout(Some(Duration::from_secs(6))).unwrap();
            let mut stream = StreamOwned::new(ServerConnection::new(config).unwrap(), socket);
            let mut bytes = Vec::new();
            let mut chunk = [0; 1024];
            while bytes.len() < 4096 && !bytes.ends_with(b"fixture-body") {
                match stream.read(&mut chunk) {
                    Ok(0) | Err(_) => break,
                    Ok(n) => bytes.extend_from_slice(&chunk[..n]),
                }
            }
            if !bytes.is_empty() {
                stream.write_all(b"HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: 11\r\nConnection: close\r\n\r\n{\"ok\":true}").unwrap();
                stream.flush().unwrap();
            }
            String::from_utf8(bytes).unwrap()
        });
        let request = endpoint
            .request(Method::Call, "owner-fixture", "fixture-proof", Some("fixture-session"), b"fixture-body")
            .unwrap();
        assert_eq!(request.headers().len(), 5);
        assert_eq!(request.headers()[PROOF], "fixture-proof");
        assert_eq!(request.headers()[SESSION], "fixture-session");
        let result = endpoint.send(request, || current);
        let received = read.join().unwrap();
        if expected {
            assert_eq!(result, Some((200, json!({"ok":true}))));
            assert!(received.starts_with("POST /saved-signins HTTP/1.1"));
            assert!(received.contains("Bearer owner-fixture"));
            assert!(received.ends_with("fixture-body"));
        } else {
            assert!(result.is_none());
            assert!(received.is_empty());
        }
    }
}

#[test]
fn the_private_address_is_bound_to_the_published_engine_and_pid() {
    let listener = Listener {
        pid: 42,
        addr: "127.0.0.1:4680".parse().unwrap(),
        url: "http://127.0.0.1:4680".to_owned(),
        version: "fixture".to_owned(),
        started_at: 1,
    };
    let mut target = Endpoint {
        pid: 42,
        engine: listener.addr,
        addr: "127.0.0.1:4690".parse().unwrap(),
        spki: "aa".repeat(44),
    };
    assert!(target.matches(&listener));
    target.pid = 43;
    assert!(!target.matches(&listener));
    target.pid = 42;
    target.engine.set_port(4681);
    assert!(!target.matches(&listener));
    target.engine = listener.addr;
    for addr in ["192.0.2.1:4690", "127.0.0.1:0", "127.0.0.1:4680", "0.0.0.0:4690"] {
        target.addr = addr.parse().unwrap();
        assert!(!target.matches(&listener));
    }
}
