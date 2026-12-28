//! A loopback address is reusable after a crash. Require the engine to prove
//! possession of this launch's private key before sending any HTTP bytes.
use super::{Listener, MAX_REPLY, PROOF, SESSION, read_small, reply, session::Method};
use http_body_util::{BodyExt, Full, Limited};
use hyper::{Request, body::Bytes, client::conn::http1};
use hyper_util::rt::TokioIo;
use serde::Deserialize;
use serde_json::Value;
use std::{net::SocketAddr, path::Path, sync::Arc, time::Duration};
use tokio_rustls::{
    TlsConnector,
    rustls::{
        self, ClientConfig, DigitallySignedStruct, Error, SignatureScheme,
        client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier},
        crypto::{ring, verify_tls13_signature_with_raw_key},
        pki_types::{CertificateDer, ServerName, SubjectPublicKeyInfoDer, UnixTime},
    },
};

#[expect(deprecated, reason = "Keep one rustls provider across the desktop HTTP stack and this local socket")]
fn provider() -> rustls::crypto::CryptoProvider {
    ring::default_provider()
}

#[derive(Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(super) struct Endpoint {
    pid: u32,
    engine: SocketAddr,
    addr: SocketAddr,
    spki: String,
}

impl Endpoint {
    pub(super) fn read(home: &Path, listener: &Listener) -> Option<Self> {
        let bytes = read_small(home, "saved-signins.endpoint", 1024)?;
        let endpoint: Self = serde_json::from_slice(&bytes).ok()?;
        endpoint.matches(listener).then_some(endpoint)
    }

    fn matches(&self, listener: &Listener) -> bool {
        self.pid == listener.pid
            && self.engine == listener.addr
            && self.addr.ip() == std::net::Ipv4Addr::LOCALHOST
            && self.addr.port() != 0
            && self.addr != self.engine
            // Ed25519 SubjectPublicKeyInfo is a 12-byte prefix and a 32-byte key.
            && self.spki.len() == 88
            && self.spki.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
    }

    pub(super) fn request(
        &self,
        method: Method,
        owner: &str,
        direct: &str,
        session: Option<&str>,
        body: &[u8],
    ) -> Option<Request<Full<Bytes>>> {
        let verb = match method {
            Method::Attach => hyper::Method::PUT,
            Method::Call => hyper::Method::POST,
            Method::Detach => hyper::Method::DELETE,
        };
        let mut request = Request::builder()
            .method(verb)
            .uri("/saved-signins")
            .header("host", self.addr.to_string())
            .header("authorization", format!("Bearer {owner}"))
            .header(PROOF, direct)
            .header("content-type", "application/json");
        if let Some(session) = session {
            request = request.header(SESSION, session);
        }
        request.body(Full::new(Bytes::copy_from_slice(body))).ok()
    }

    // Only called from the native blocking worker or attachment keeper.
    // A single TCP connection, no proxy, retry, redirect, DNS or early data.
    pub(super) fn send(
        &self,
        request: Request<Full<Bytes>>,
        admit: impl FnOnce() -> bool,
    ) -> Option<(u16, Value)> {
        let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().ok()?;
        runtime.block_on(async {
            tokio::time::timeout(Duration::from_secs(5), self.exchange(request, admit)).await.ok()?
        })
    }

    async fn exchange(
        &self,
        request: Request<Full<Bytes>>,
        admit: impl FnOnce() -> bool,
    ) -> Option<(u16, Value)> {
        let pin = PinnedKey(hex::decode(&self.spki).ok()?);
        let mut config = ClientConfig::builder_with_provider(Arc::new(provider()))
            .with_protocol_versions(&[&rustls::version::TLS13])
            .ok()?
            .dangerous()
            .with_custom_certificate_verifier(Arc::new(pin))
            .with_no_client_auth();
        config.alpn_protocols = vec![b"http/1.1".to_vec()];
        config.resumption = rustls::client::Resumption::disabled();
        let socket = tokio::net::TcpStream::connect(self.addr).await.ok()?;
        let tls = TlsConnector::from(Arc::new(config))
            .connect(ServerName::from(self.addr.ip()), socket)
            .await
            .ok()?;
        if tls.get_ref().1.alpn_protocol() != Some(b"http/1.1") {
            return None;
        }
        let (mut http, connection) = http1::handshake(TokioIo::new(tls)).await.ok()?;
        let _driver = tokio::spawn(connection);
        if !admit() {
            return None;
        }
        let response = http.send_request(request).await.ok()?;
        let status = response.status().as_u16();
        let bytes = Limited::new(response.into_body(), MAX_REPLY as usize).collect().await.ok()?.to_bytes();
        reply(status, serde_json::from_slice(&bytes).ok()?).map(|value| (status, value))
    }
}

/// RFC 7250. The pin comes from the local engine home, never the socket.
/// Rustls verifies the peer's signature over this specific handshake.
#[derive(Debug)]
struct PinnedKey(Vec<u8>);

impl ServerCertVerifier for PinnedKey {
    fn requires_raw_public_keys(&self) -> bool {
        true
    }
    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        vec![SignatureScheme::ED25519]
    }

    fn verify_server_cert(
        &self,
        key: &CertificateDer<'_>,
        intermediates: &[CertificateDer<'_>],
        _: &ServerName<'_>,
        _: &[u8],
        _: UnixTime,
    ) -> Result<ServerCertVerified, Error> {
        if key.as_ref() != self.0 || !intermediates.is_empty() {
            return Err(Error::General("Unexpected desktop engine key".into()));
        }
        Ok(ServerCertVerified::assertion())
    }

    fn verify_tls12_signature(
        &self,
        _: &[u8],
        _: &CertificateDer<'_>,
        _: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, Error> {
        Err(Error::General("The desktop engine requires TLS 1.3".into()))
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        key: &CertificateDer<'_>,
        signature: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, Error> {
        if key.as_ref() != self.0 || signature.scheme != SignatureScheme::ED25519 {
            return Err(Error::General("Unexpected desktop engine signature".into()));
        }
        verify_tls13_signature_with_raw_key(
            message,
            &SubjectPublicKeyInfoDer::from(key.as_ref()),
            signature,
            &provider().signature_verification_algorithms,
        )
    }
}

#[cfg(test)]
mod tests;
