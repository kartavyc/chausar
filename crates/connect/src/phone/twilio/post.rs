//! A dedicated HTTP/1.1 connection lets the phone operation authorize the actual
//! socket write. An HTTP client's request future can return Pending while
//! connecting, and it can hand writes to a task outside the caller's guard.
use super::unreadable;
use chausar_kernel::Result;
use reqwest::Request;
use rustls_platform_verifier::ConfigVerifierExt;
use std::io::{ErrorKind, Write as _};
use std::sync::Arc;
use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::net::TcpStream;
use tokio_rustls::{TlsConnector, client::TlsStream};

pub(in crate::phone) struct Submission {
    socket: Socket,
    wire: Vec<u8>,
    offset: usize,
}

enum Socket {
    Plain(TcpStream),
    Tls(Box<TlsStream<TcpStream>>),
}

impl Socket {
    fn tcp(&self) -> &TcpStream {
        match self {
            Self::Plain(tcp) => tcp,
            Self::Tls(tls) => tls.get_ref().0,
        }
    }
}

impl Submission {
    pub async fn connect(request: Request) -> Result<Self> {
        let url = request.url();
        chausar_net::secret::may_carry(url)?;
        let host = url.host_str().ok_or_else(unreadable)?;
        let port = url.port_or_known_default().ok_or_else(unreadable)?;
        let body = request.body().and_then(reqwest::Body::as_bytes).ok_or_else(unreadable)?;
        let auth = request.headers().get("authorization").ok_or_else(unreadable)?.as_bytes();
        let mut wire = Vec::new();
        write!(
            wire,
            "POST {} HTTP/1.1\r\nHost: {host}:{port}\r\nConnection: close\r\nContent-Type: application/x-www-form-urlencoded\r\nContent-Length: {}\r\nAuthorization: ",
            url.path(),
            body.len()
        )
        .map_err(|_| unreadable())?;
        wire.extend_from_slice(auth);
        wire.extend_from_slice(b"\r\n\r\n");
        wire.extend_from_slice(body);

        let tcp = TcpStream::connect((host, port)).await.map_err(|_| unreadable())?;
        let socket = if url.scheme() == "https" {
            let cfg = rustls::ClientConfig::with_platform_verifier().map_err(|_| unreadable())?;
            let name = rustls::pki_types::ServerName::try_from(host.to_owned()).map_err(|_| unreadable())?;
            let mut tls =
                TlsConnector::from(Arc::new(cfg)).connect(name, tcp).await.map_err(|_| unreadable())?;
            tls.flush().await.map_err(|_| unreadable())?;
            // Stage the encrypted request in memory. Handing plaintext to an
            // async TLS stream can buffer it for a later, unauthorized flush.
            let session = tls.get_mut().1;
            session.writer().write_all(&wire).map_err(|_| unreadable())?;
            wire.clear();
            while session.wants_write() {
                session.write_tls(&mut wire).map_err(|_| unreadable())?;
            }
            Socket::Tls(Box::new(tls))
        } else {
            Socket::Plain(tcp)
        };
        Ok(Self { socket, wire, offset: 0 })
    }

    pub async fn writable(&self) -> Result<()> {
        self.socket.tcp().writable().await.map_err(|_| unreadable())
    }

    pub fn started(&self) -> bool {
        self.offset != 0
    }

    pub fn complete(&self) -> bool {
        self.offset == self.wire.len()
    }

    // Only called under the current consent, workspace and grant checks.
    // Readiness can be spurious. The next attempt must acquire a fresh guard.
    pub fn try_send(&mut self) -> Result<()> {
        match self.socket.tcp().try_write(&self.wire[self.offset..]) {
            Ok(0) => Err(unreadable()),
            Ok(n) => {
                self.offset += n;
                Ok(())
            }
            Err(e) if e.kind() == ErrorKind::WouldBlock => Ok(()),
            Err(_) => Err(unreadable()),
        }
    }

    pub async fn response(self) -> Result<Reply> {
        match self.socket {
            Socket::Plain(tcp) => response(tcp).await,
            Socket::Tls(tls) => response(tls).await,
        }
    }
}

pub(in crate::phone) struct Reply {
    pub status: u16,
    pub body: Vec<u8>,
}

const MAX_RESPONSE: usize = 64 * 1024;

async fn line(reader: &mut BufReader<impl AsyncRead + Unpin>, remaining: &mut usize) -> Result<String> {
    let mut line = Vec::new();
    let n = reader.take(*remaining as u64).read_until(b'\n', &mut line).await.map_err(|_| unreadable())?;
    *remaining -= n;
    line.strip_suffix(b"\r\n")
        .and_then(|line| std::str::from_utf8(line).ok())
        .map(str::to_owned)
        .ok_or_else(unreadable)
}

async fn response(io: impl AsyncRead + Unpin) -> Result<Reply> {
    let mut reader = BufReader::new(io);
    let mut header_budget = MAX_RESPONSE;
    let (status, length, chunked) = loop {
        let first = line(&mut reader, &mut header_budget).await?;
        let mut fields = first.split(' ');
        if !matches!(fields.next(), Some("HTTP/1.0" | "HTTP/1.1")) {
            return Err(unreadable());
        }
        let status = fields.next().and_then(|s| s.parse::<u16>().ok()).ok_or_else(unreadable)?;
        let mut length = None;
        let mut chunked = false;
        loop {
            let header = line(&mut reader, &mut header_budget).await?;
            if header.is_empty() {
                break;
            }
            let (name, value) = header.split_once(':').ok_or_else(unreadable)?;
            if name.eq_ignore_ascii_case("content-length") {
                if length.is_some() {
                    return Err(unreadable());
                }
                length = Some(value.trim().parse::<usize>().map_err(|_| unreadable())?);
            }
            if name.eq_ignore_ascii_case("transfer-encoding") {
                if chunked || !value.trim().eq_ignore_ascii_case("chunked") {
                    return Err(unreadable());
                }
                chunked = true;
            }
        }
        if status == 101 || (chunked && length.is_some()) {
            return Err(unreadable());
        }
        if !(100..200).contains(&status) {
            break (status, length, chunked);
        }
    };
    let mut body = Vec::new();
    if !(200..300).contains(&status) || matches!(status, 204 | 205) {
        return Ok(Reply { status, body });
    }
    if chunked {
        loop {
            let size = line(&mut reader, &mut header_budget).await?;
            let size = size.split(';').next().unwrap_or_default();
            let n = usize::from_str_radix(size, 16).map_err(|_| unreadable())?;
            if n == 0 {
                while !line(&mut reader, &mut header_budget).await?.is_empty() {}
                break;
            }
            append(&mut reader, &mut body, n).await?;
            if !line(&mut reader, &mut header_budget).await?.is_empty() {
                return Err(unreadable());
            }
        }
    } else if let Some(n) = length {
        append(&mut reader, &mut body, n).await?;
    } else {
        reader.take((MAX_RESPONSE + 1) as u64).read_to_end(&mut body).await.map_err(|_| unreadable())?;
        if body.len() > MAX_RESPONSE {
            return Err(unreadable());
        }
    }
    Ok(Reply { status, body })
}

async fn append(reader: &mut (impl AsyncRead + Unpin), body: &mut Vec<u8>, n: usize) -> Result<()> {
    let start = body.len();
    let end = start.checked_add(n).filter(|n| *n <= MAX_RESPONSE).ok_or_else(unreadable)?;
    body.resize(end, 0);
    reader.read_exact(&mut body[start..]).await.map_err(|_| unreadable())?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn reads_bounded_fixed_length_and_chunked_acknowledgements() {
        for wire in [
            b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\n{}" as &[u8],
            b"HTTP/1.1 100 Continue\r\n\r\nHTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n1\r\n{\r\n1\r\n}\r\n0\r\n\r\n",
        ] {
            let reply = response(wire).await.unwrap();
            assert_eq!(reply.status, 200);
            assert_eq!(reply.body, b"{}");
        }
        assert!(response(&b"HTTP/1.1 200 OK\r\nContent-Length: 3\r\n\r\n{}"[..]).await.is_err());
        assert!(response(&b"HTTP/1.1 200 OK\r\nContent-Length: 999999\r\n\r\n"[..]).await.is_err());
    }
}
