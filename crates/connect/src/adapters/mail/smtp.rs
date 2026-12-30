//! Probe and send use the same TLS negotiation and login. Never put a
//! server's response to authentication in errors, events or logs.
use super::*;
use base64::{Engine, engine::general_purpose::STANDARD};

async fn reply(l: &mut Line, sent: bool) -> Result<(u16, String)> {
    let mut text = String::new();
    let mut first = None;
    for _ in 0..100 {
        let line = l.read("SMTP", sent).await?;
        let code = line
            .get(..3)
            .and_then(|c| c.parse::<u16>().ok())
            .filter(|n| (200..600).contains(n))
            .ok_or_else(|| net("SMTP", sent, "bad reply"))?;
        if first.replace(code).is_some_and(|prev| prev != code)
            || !matches!(line.as_bytes().get(3), None | Some(b' ' | b'-'))
            || line.len() > 4096
        {
            return Err(net("SMTP", sent, "bad reply"));
        }
        text.push_str(line.get(4..).unwrap_or_default());
        text.push('\n');
        if line.as_bytes().get(3) != Some(&b'-') {
            return Ok((code, text));
        }
    }
    Err(net("SMTP", sent, "too many reply lines"))
}

async fn smtp_cmd(l: &mut Line, cmd: &str, want: u16, sent: bool) -> Result<String> {
    l.write("SMTP", sent, format!("{cmd}\r\n").as_bytes()).await?;
    let (code, text) = reply(l, sent).await?;
    if code == want || (cmd.starts_with("RCPT TO:") && matches!(code, 251 | 252)) {
        return Ok(text);
    }
    if code < 400 {
        return Err(net("SMTP", sent, "unexpected reply"));
    }
    Err(match code {
        535 | 534 | 530 => Error::new(Code::AuthRequired, "The SMTP server refused the sign-in.")
            .recovery("Check the app password, then repair the connection.")
            .data(json!({ "connector":"mail", "sent":false })),
        400..500 => Error::new(Code::Unavailable, "The SMTP server is busy. Try again later.")
            .data(json!({ "sent":false })),
        550 | 551 | 553 if cmd.starts_with("RCPT TO:") => Error::invalid(
            "The mail service rejected a recipient. Check the email addresses. Nothing was sent.",
        )
        .data(json!({ "sent":false })),
        _ => Error::invalid("The SMTP server refused the request. Check the outgoing mail settings.")
            .data(json!({ "sent":false })),
    })
}

async fn login(host: &str, port: u16, plain: bool, user: &str, pass: &str) -> Result<Line> {
    if [user, pass].iter().any(|v| v.contains(['\r', '\n', '\0'])) {
        return Err(Error::invalid("Check the mail server sign-in details."));
    }
    let io = open(host, port, "SMTP", plain).await?;
    let mut l = Line { s: BufReader::new(io) };
    if reply(&mut l, false).await?.0 != 220 {
        return Err(net("SMTP", false, "unexpected greeting"));
    }
    let mut ext = smtp_cmd(&mut l, "EHLO chausar.local", 250, false).await?;
    if !plain && !wrapped(port) {
        if !ext.lines().any(|line| line.trim().eq_ignore_ascii_case("STARTTLS")) {
            return Err(Error::invalid(
                "The mail server does not offer encryption on that port. Try port 465.",
            ));
        }
        smtp_cmd(&mut l, "STARTTLS", 220, false).await?;
        let io = tls(host, l.s.into_inner()).await?;
        l = Line { s: BufReader::new(io) };
        ext = smtp_cmd(&mut l, "EHLO chausar.local", 250, false).await?;
    }
    if !pass.is_empty() {
        let supports = |method: &str| {
            ext.lines().any(|line| {
                let mut words = line.split_ascii_whitespace();
                words.next().is_some_and(|w| w.eq_ignore_ascii_case("AUTH"))
                    && words.any(|w| w.eq_ignore_ascii_case(method))
            })
        };
        if supports("PLAIN") {
            let token = STANDARD.encode(format!("\0{user}\0{pass}"));
            smtp_cmd(&mut l, &format!("AUTH PLAIN {token}"), 235, false).await?;
        } else if supports("LOGIN") {
            smtp_cmd(&mut l, "AUTH LOGIN", 334, false).await?;
            smtp_cmd(&mut l, &STANDARD.encode(user), 334, false).await?;
            smtp_cmd(&mut l, &STANDARD.encode(pass), 235, false).await?;
        } else {
            return Err(Error::invalid("This SMTP server does not offer password sign-in."));
        }
    }
    Ok(l)
}

pub(super) async fn check(k: &Cfg) -> Result<()> {
    let mut l = login(&k.smtp.0, k.smtp.1, k.plain, &k.user, &k.pass).await?;
    smtp_cmd(&mut l, "QUIT", 221, false).await?;
    Ok(())
}

/// Send a raw message. Errors before the final "." are "not sent"; after it, "unknown".
#[allow(clippy::too_many_arguments)]
pub async fn smtp_send(
    host: &str,
    port: u16,
    plain: bool,
    user: &str,
    pass: &str,
    from: &str,
    to: &[String],
    raw: &[u8],
) -> Result<()> {
    let mut l = login(host, port, plain, user, pass).await?;
    smtp_cmd(&mut l, &format!("MAIL FROM:<{from}>"), 250, false).await?;
    for r in to {
        smtp_cmd(&mut l, &format!("RCPT TO:<{r}>"), 250, false).await?;
    }
    smtp_cmd(&mut l, "DATA", 354, false).await?;
    // Dot-stuff and normalise line endings.
    let text = String::from_utf8_lossy(raw);
    let mut body = String::with_capacity(text.len() + 64);
    // DATA needs one final CRLF. Preserve any deliberate blank lines in the MIME body.
    for line in text.lines() {
        if line.starts_with('.') {
            body.push('.');
        }
        body.push_str(line);
        body.push_str("\r\n");
    }
    l.write("SMTP", false, body.as_bytes()).await?;
    // From here the server may have accepted it.
    smtp_cmd(&mut l, ".", 250, true).await?;
    let _ = smtp_cmd(&mut l, "QUIT", 221, true).await;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn conflicting_final_reply_is_never_treated_as_acceptance_or_safe_to_repeat() {
        for answer in ["250-one\r\n550 refused\r\n", "250xyz\r\n", "354 go\r\n"] {
            let (near, mut far) = tokio::io::duplex(256);
            far.write_all(answer.as_bytes()).await.unwrap();
            let mut l = Line { s: BufReader::new(Box::new(near)) };
            let err = smtp_cmd(&mut l, ".", 250, true).await.unwrap_err();
            assert_eq!(err.data.unwrap()["sent"], "unknown");
        }
    }

    #[tokio::test]
    async fn login_only_server_accepts_a_probe_without_any_message_commands() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let task = tokio::spawn(async move {
            let mut stream = BufReader::new(listener.accept().await.unwrap().0);
            stream.get_mut().write_all(b"220 fixture\r\n").await.unwrap();
            for (expected, answer) in [
                ("EHLO chausar.local", "250-fixture\r\n250 AUTH LOGIN"),
                ("AUTH LOGIN", "334 VXNlcm5hbWU6"),
                ("dXNlcg==", "334 UGFzc3dvcmQ6"),
                ("Zml4dHVyZQ==", "235 accepted"),
                ("QUIT", "221 bye"),
            ] {
                let mut line = String::new();
                stream.read_line(&mut line).await.unwrap();
                assert_eq!(line.trim_end(), expected);
                stream.get_mut().write_all(format!("{answer}\r\n").as_bytes()).await.unwrap();
            }
        });
        let mut line = login("127.0.0.1", port, true, "user", "fixture").await.unwrap();
        smtp_cmd(&mut line, "QUIT", 221, false).await.unwrap();
        task.await.unwrap();
    }
}
