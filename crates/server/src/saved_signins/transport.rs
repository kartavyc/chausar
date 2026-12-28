//! A per-start TLS identity lets the native shell authenticate the listener before sending proofs.

use super::{Grant, attachment_unavailable, no_store, routes};
use crate::{ApiError, App, guard, headers, tls};
use axum::extract::{Request, State, connect_info::Connected};
use axum::middleware::{Next, from_fn, from_fn_with_state, map_response};
use axum::response::{IntoResponse, Response};
use axum::serve::{IncomingStream, Listener};
use chausar_kernel::{Error, Result};
use futures::{StreamExt, future::BoxFuture, stream::FuturesUnordered};
use serde::Serialize;
use std::fs::{self, File};
use std::future::Future;
use std::io::{self, Write};
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;
use tokio::net::{TcpListener, TcpStream};
use tokio_rustls::rustls::{self, pki_types::CertificateDer};
use tokio_rustls::{TlsAcceptor, server::TlsStream};
use tokio_util::sync::CancellationToken;

const ENDPOINT: &str = "saved-signins.endpoint";
const ALPN: &[u8] = b"http/1.1";
const MAX_HANDSHAKES: usize = 16;
const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(5);

#[derive(Serialize)]
struct Endpoint {
    pid: u32,
    engine: SocketAddr,
    addr: SocketAddr,
    spki: String,
}

pub(crate) async fn bind(
    app: App,
    engine: SocketAddr,
    stop: CancellationToken,
) -> Result<impl Future<Output = ()> + Send + 'static> {
    let home = app.k.home().root();
    let endpoint = home.join(ENDPOINT);
    match fs::remove_file(&endpoint) {
        Ok(()) => {}
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(error) => return Err(error.into()),
    }
    let tcp = TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0)).await?;
    let (acceptor, spki) = identity()?;
    let grant = Grant::publish(home)?;
    let service = routes(app, grant)
        .layer(from_fn_with_state(stop.clone(), while_running))
        .layer(from_fn_with_state(Arc::new(guard::Allowed::default()), guard::check))
        .layer(from_fn(tls::peer_addr))
        .layer(from_fn(headers::guard))
        .layer(map_response(no_store))
        .into_make_service_with_connect_info::<tls::Peer>();
    let info = Endpoint { pid: std::process::id(), engine, addr: tcp.local_addr()?, spki };
    let endpoint = EndpointFile::publish(endpoint, &info)?;
    let listener = PrivateListener { tcp, acceptor, pending: FuturesUnordered::new(), _endpoint: endpoint };
    let cancel_on_drop = stop.clone().drop_guard();
    Ok(async move {
        let _cancel_on_drop = cancel_on_drop;
        if let Err(error) =
            axum::serve(listener, service).with_graceful_shutdown(stop.cancelled_owned()).await
        {
            tracing::warn!(%error, "saved sign-in listener stopped");
        }
    })
}

async fn while_running(State(stop): State<CancellationToken>, request: Request, next: Next) -> Response {
    tokio::select! {
        biased;
        _ = stop.cancelled() => ApiError(attachment_unavailable()).into_response(),
        response = next.run(request) => response,
    }
}

fn identity() -> Result<(TlsAcceptor, String)> {
    use aws_lc_rs::{rand::SystemRandom, signature::Ed25519KeyPair};
    use rustls::crypto::aws_lc_rs::{default_provider, sign::any_supported_type};
    use rustls::pki_types::PrivatePkcs8KeyDer;
    use rustls::server::{AlwaysResolvesServerRawPublicKeys, NoServerSessionStorage};
    use rustls::sign::CertifiedKey;

    let unavailable = || Error::internal("saved sign-in TLS identity unavailable");
    let pkcs8 = Ed25519KeyPair::generate_pkcs8v1(&SystemRandom::new()).map_err(|_| unavailable())?;
    let key = any_supported_type(&PrivatePkcs8KeyDer::from(pkcs8.as_ref()).into())
        .map_err(|error| unavailable().detail(error))?;
    let public = key.public_key().ok_or_else(unavailable)?;
    let spki = hex::encode(public.as_ref());
    let certified = CertifiedKey::new(vec![CertificateDer::from(public.as_ref().to_vec())], key);
    let mut config = rustls::ServerConfig::builder_with_provider(Arc::new(default_provider()))
        .with_protocol_versions(&[&rustls::version::TLS13])
        .map_err(|error| unavailable().detail(error))?
        .with_no_client_auth()
        .with_cert_resolver(Arc::new(AlwaysResolvesServerRawPublicKeys::new(Arc::new(certified))));
    config.alpn_protocols = vec![ALPN.to_vec()];
    config.session_storage = Arc::new(NoServerSessionStorage {});
    config.send_tls13_tickets = 0;
    config.max_early_data_size = 0;
    Ok((TlsAcceptor::from(Arc::new(config)), spki))
}

type TlsPeer = (TlsStream<TcpStream>, SocketAddr);

struct PrivateListener {
    tcp: TcpListener,
    acceptor: TlsAcceptor,
    // Owning the futures here bounds accepted sockets and drops every handshake with the listener.
    pending: FuturesUnordered<BoxFuture<'static, Option<TlsPeer>>>,
    _endpoint: EndpointFile,
}

impl Listener for PrivateListener {
    type Io = TlsStream<TcpStream>;
    type Addr = SocketAddr;

    async fn accept(&mut self) -> TlsPeer {
        loop {
            tokio::select! {
                result = self.pending.next(), if !self.pending.is_empty() => {
                    if let Some(Some(peer)) = result {
                        return peer;
                    }
                }
                (stream, peer) = Listener::accept(&mut self.tcp), if self.pending.len() < MAX_HANDSHAKES => {
                    let acceptor = self.acceptor.clone();
                    self.pending.push(Box::pin(async move {
                        let tls = tokio::time::timeout(HANDSHAKE_TIMEOUT, acceptor.accept(stream))
                            .await.ok()?.ok()?;
                        (tls.get_ref().1.alpn_protocol() == Some(ALPN)).then_some((tls, peer))
                    }));
                }
            }
        }
    }

    fn local_addr(&self) -> io::Result<SocketAddr> {
        self.tcp.local_addr()
    }
}

impl Connected<IncomingStream<'_, PrivateListener>> for tls::Peer {
    fn connect_info(stream: IncomingStream<'_, PrivateListener>) -> Self {
        Self(*stream.remote_addr())
    }
}

struct EndpointFile(PathBuf);

impl EndpointFile {
    fn publish(path: PathBuf, info: &Endpoint) -> Result<Self> {
        publish_owner_file(&path, &serde_json::to_vec(info)?)?;
        Ok(Self(path))
    }
}

impl Drop for EndpointFile {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

pub(super) fn publish_owner_file(path: &Path, content: &[u8]) -> io::Result<()> {
    let temporary = path.with_file_name(format!(".chausar-saved-signins-{}", uuid::Uuid::new_v4()));
    let mut file = create_owner_file(&temporary)?;
    let written = file.write_all(content);
    drop(file);
    let result = written.and_then(|()| fs::rename(&temporary, path));
    if result.is_err() {
        let _ = fs::remove_file(temporary);
    }
    result
}

#[cfg(unix)]
fn create_owner_file(path: &Path) -> io::Result<File> {
    use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};

    let file = fs::OpenOptions::new().create_new(true).write(true).mode(0o600).open(path)?;
    let checked = file.set_permissions(fs::Permissions::from_mode(0o600)).and_then(|()| {
        if file.metadata()?.permissions().mode() & 0o777 == 0o600 {
            Ok(())
        } else {
            Err(io::Error::new(io::ErrorKind::Unsupported, "saved sign-in files require mode 0600"))
        }
    });
    if let Err(error) = checked {
        drop(file);
        let _ = fs::remove_file(path);
        return Err(error);
    }
    Ok(file)
}

#[cfg(windows)]
#[allow(unsafe_code)]
fn create_owner_file(path: &Path) -> io::Result<File> {
    use std::os::windows::{ffi::OsStrExt, io::FromRawHandle};
    use std::ptr::{null, null_mut};
    use windows_sys::Win32::Foundation::{GENERIC_READ, GENERIC_WRITE, INVALID_HANDLE_VALUE, LocalFree};
    use windows_sys::Win32::Security::Authorization::{
        ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1,
    };
    use windows_sys::Win32::Security::SECURITY_ATTRIBUTES;
    use windows_sys::Win32::Storage::FileSystem::{
        CREATE_NEW, CreateFileW, FILE_ATTRIBUTE_NORMAL, GetVolumeInformationByHandleW,
    };
    use windows_sys::Win32::System::SystemServices::FILE_PERSISTENT_ACLS;

    let full_path = fs::canonicalize(path.parent().expect("publication directory"))?
        .join(path.file_name().expect("publication filename"));
    let name: Vec<u16> = full_path.as_os_str().encode_wide().chain([0]).collect();
    // Protect the DACL from inheritance and give full access only to the file's owner.
    let dacl: Vec<u16> = "D:P(A;;FA;;;OW)".encode_utf16().chain([0]).collect();
    let mut descriptor = null_mut();
    // SAFETY: The strings are NUL terminated and the descriptor output is writable.
    if unsafe {
        ConvertStringSecurityDescriptorToSecurityDescriptorW(
            dacl.as_ptr(),
            SDDL_REVISION_1,
            &mut descriptor,
            null_mut(),
        )
    } == 0
    {
        return Err(io::Error::last_os_error());
    }
    let attributes = SECURITY_ATTRIBUTES {
        nLength: std::mem::size_of::<SECURITY_ATTRIBUTES>() as u32,
        lpSecurityDescriptor: descriptor,
        bInheritHandle: 0,
    };
    // SAFETY: Both the security descriptor and the filename live through this call.
    let handle = unsafe {
        CreateFileW(
            name.as_ptr(),
            GENERIC_READ | GENERIC_WRITE,
            0,
            &attributes,
            CREATE_NEW,
            FILE_ATTRIBUTE_NORMAL,
            null_mut(),
        )
    };
    let open_error = (handle == INVALID_HANDLE_VALUE).then(io::Error::last_os_error);
    // SAFETY: The conversion allocated the descriptor with LocalAlloc and it is no longer needed.
    unsafe { LocalFree(descriptor) };
    if let Some(error) = open_error {
        return Err(error);
    }
    // SAFETY: CreateFileW returned a valid owned handle. Transfer it exactly once.
    let file = unsafe { File::from_raw_handle(handle) };
    let mut flags = 0;
    // SAFETY: The handle is live, flags is writable, and all other outputs are optional.
    let checked = unsafe {
        GetVolumeInformationByHandleW(
            handle,
            null_mut(),
            0,
            null_mut(),
            null_mut(),
            &mut flags,
            null_mut(),
            0,
        )
    };
    if checked == 0 || flags & FILE_PERSISTENT_ACLS == 0 {
        let error = if checked == 0 {
            io::Error::last_os_error()
        } else {
            io::Error::new(io::ErrorKind::Unsupported, "saved sign-in files require persistent ACLs")
        };
        drop(file);
        let _ = fs::remove_file(path);
        return Err(error);
    }
    Ok(file)
}

#[cfg(not(any(unix, windows)))]
fn create_owner_file(_: &Path) -> io::Result<File> {
    Err(io::Error::new(io::ErrorKind::Unsupported, "owner-only files are unavailable"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
    use rustls::pki_types::{ServerName, SubjectPublicKeyInfoDer, UnixTime};
    use rustls::{DigitallySignedStruct, SignatureScheme, SupportedProtocolVersion};
    use tokio_rustls::TlsConnector;

    #[derive(Debug)]
    struct Pin(Vec<u8>);

    impl ServerCertVerifier for Pin {
        fn requires_raw_public_keys(&self) -> bool {
            true
        }

        fn verify_server_cert(
            &self,
            key: &CertificateDer<'_>,
            chain: &[CertificateDer<'_>],
            _: &ServerName<'_>,
            _: &[u8],
            _: UnixTime,
        ) -> std::result::Result<ServerCertVerified, rustls::Error> {
            if key.as_ref() == self.0.as_slice() && chain.is_empty() {
                Ok(ServerCertVerified::assertion())
            } else {
                Err(rustls::Error::InvalidCertificate(rustls::CertificateError::UnknownIssuer))
            }
        }

        fn verify_tls12_signature(
            &self,
            _: &[u8],
            _: &CertificateDer<'_>,
            _: &DigitallySignedStruct,
        ) -> std::result::Result<HandshakeSignatureValid, rustls::Error> {
            Err(rustls::Error::General("test client only verifies TLS 1.3 signatures".into()))
        }

        fn verify_tls13_signature(
            &self,
            message: &[u8],
            key: &CertificateDer<'_>,
            signature: &DigitallySignedStruct,
        ) -> std::result::Result<HandshakeSignatureValid, rustls::Error> {
            rustls::crypto::verify_tls13_signature_with_raw_key(
                message,
                &SubjectPublicKeyInfoDer::from(key.as_ref()),
                signature,
                &rustls::crypto::aws_lc_rs::default_provider().signature_verification_algorithms,
            )
        }

        fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
            vec![SignatureScheme::ED25519]
        }
    }

    async fn handshake(
        acceptor: TlsAcceptor,
        pin: &str,
        version: &'static SupportedProtocolVersion,
    ) -> io::Result<tokio_rustls::client::TlsStream<tokio::io::DuplexStream>> {
        let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
        let mut config = rustls::ClientConfig::builder_with_provider(provider)
            .with_protocol_versions(&[version])
            .unwrap()
            .dangerous()
            .with_custom_certificate_verifier(Arc::new(Pin(hex::decode(pin).unwrap())))
            .with_no_client_auth();
        config.alpn_protocols = vec![ALPN.to_vec()];
        let connector = TlsConnector::from(Arc::new(config));
        let (client, server) = tokio::io::duplex(64 * 1024);
        let name = ServerName::try_from("127.0.0.1").unwrap();
        let (client, server) = tokio::time::timeout(Duration::from_secs(2), async {
            tokio::join!(connector.connect(name, client), acceptor.accept(server))
        })
        .await
        .expect("the in-memory handshake finished");
        let client = client?;
        assert!(server.is_ok());
        Ok(client)
    }

    #[tokio::test]
    async fn published_ed25519_pin_authenticates_the_tls13_listener() {
        let (server, pin) = identity().unwrap();
        let (_, replacement_pin) = identity().unwrap();
        assert_ne!(pin, replacement_pin);
        let client = handshake(server.clone(), &pin, &rustls::version::TLS13).await.unwrap();
        assert_eq!(client.get_ref().1.alpn_protocol(), Some(ALPN));
        assert_eq!(client.get_ref().1.protocol_version(), Some(rustls::ProtocolVersion::TLSv1_3));
        assert!(handshake(server.clone(), &replacement_pin, &rustls::version::TLS13).await.is_err());
        assert!(handshake(server, &pin, &rustls::version::TLS12).await.is_err());
    }

    #[test]
    fn endpoint_descriptor_is_a_private_regular_file_and_is_removed_on_drop() {
        let home = tempfile::tempdir().unwrap();
        let path = home.path().join(ENDPOINT);
        let (_, spki) = identity().unwrap();
        let info = Endpoint {
            pid: std::process::id(),
            engine: "[::1]:4444".parse().unwrap(),
            addr: "127.0.0.1:5555".parse().unwrap(),
            spki,
        };
        let file = EndpointFile::publish(path.clone(), &info).unwrap();
        let metadata = path.symlink_metadata().unwrap();
        assert!(metadata.is_file());
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(metadata.permissions().mode() & 0o777, 0o600);
        }
        let json: serde_json::Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        assert_eq!(
            json,
            serde_json::json!({
                "pid": info.pid, "engine": "[::1]:4444", "addr": "127.0.0.1:5555", "spki": info.spki,
            })
        );
        drop(file);
        assert!(!path.exists());
    }

    #[test]
    fn a_failed_publication_leaves_no_temporary_file() {
        let home = tempfile::tempdir().unwrap();
        let path = home.path().join(ENDPOINT);
        fs::create_dir(&path).unwrap();
        assert!(publish_owner_file(&path, b"synthetic endpoint").is_err());
        assert!(path.is_dir());
        assert_eq!(fs::read_dir(home.path()).unwrap().count(), 1);
    }
}
