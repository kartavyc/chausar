//! An operator's local adapter for one employer. The posting identifies the job, never a server
//! to contact. See docs/application-bridge.md for the protocol and the adapter's obligations.

use super::{Application, Pack};
use crate::sources::adapters::Platform;
use crate::{db, text};
use base64::{Engine, engine::general_purpose::STANDARD};
use chausar_kernel::{Ctx, Dispatch, Error, Result};
use serde::Deserialize;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

#[derive(Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Bridge {
    workspace: String,
    board: String,
}

impl Bridge {
    pub(crate) fn configured() -> Option<Self> {
        let raw = std::env::var("CHAUSAR_APPLICATION_BRIDGE").ok()?;
        let configured = Self::parse(&raw);
        if configured.is_none() {
            tracing::warn!("Application bridge disabled: check the workspace and board settings");
        }
        configured
    }

    pub fn parse(raw: &str) -> Option<Self> {
        let b: Self = serde_json::from_str(raw).ok()?;
        (cfg!(unix)
            && !b.workspace.is_empty()
            && !b.board.is_empty()
            && b.board.len() <= 80
            && b.board.bytes().all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_')))
        .then_some(b)
    }

    pub(super) fn board(&self, ws: &str, platform: &str, slug: &str) -> bool {
        ws == self.workspace && platform == Platform::Greenhouse.as_str() && slug == self.board
    }

    pub(super) fn supports(&self, ws: &str, pack: &Pack) -> bool {
        let prefix = format!("https://job-boards.greenhouse.io/{}/jobs/", self.board);
        self.workspace == ws
            && pack
                .link
                .as_deref()
                .and_then(|l| l.strip_prefix(&prefix))
                .is_some_and(|job| (1..=20).contains(&job.len()) && job.bytes().all(|n| n.is_ascii_digit()))
    }
}

/// Stored with the receipt. A stale reply for another version, applicant or job cannot match.
pub(super) fn binding(ws: &str, a: &Application) -> Value {
    json!({
        "protocol":"chausar.application/1", "workspace":ws, "key":super::delivery::key(a),
        "application":a.id, "candidate":a.candidate_id, "opportunity":a.opportunity_id,
        "posting":a.pack.link, "fingerprint":a.fingerprint
    })
}

pub(super) fn verified<'a>(answer: &'a Value, expected: &Value) -> Option<&'a str> {
    let reference = answer["reference"].as_str()?;
    (answer["binding"] == *expected
        && answer["status"] == "accepted"
        && (1..=128).contains(&reference.len())
        && reference
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'/' | b':')))
    .then_some(reference)
}

/// Read as the owner who is sending. No attachment bytes, internal notes, evidence or login
/// details are saved to receipts or sent in a status request.
pub(super) async fn payload(c: &Ctx, a: &Application) -> Result<Value> {
    let mut files = json!({});
    for (kind, attached) in [("cv", &a.pack.cv), ("letter", &a.pack.letter)] {
        let Some(d) = attached else { continue };
        let changed = || Error::conflict("A document in this application is not the one that was approved.");
        let id = d.file_id.as_ref().ok_or_else(changed)?;
        let sha = d.file_sha.as_ref().ok_or_else(changed)?;
        let f = db::need(c, "files.read", "Looking at files", json!({"id":id,"encoding":"base64"})).await?;
        let encoded = f["base64"].as_str().ok_or_else(changed)?;
        let bytes = STANDARD.decode(encoded).map_err(|_| changed())?;
        if f["file"]["id"] != *id
            || f["file"]["sha256"] != *sha
            || bytes.is_empty()
            || hex::encode(Sha256::digest(bytes)) != *sha
        {
            return Err(changed());
        }
        files[kind] = json!({"base64":encoded,"sha256":sha});
    }
    let answers: Vec<_> =
        a.pack.answers.iter().map(|a| json!({"question":a.question,"answer":a.answer})).collect();
    Ok(json!({"files":files,"answers":answers}))
}

/// Status is a read from the adapter's own journal. Only a positive, bound receipt settles it.
pub(super) async fn exchange(c: &Ctx, binding: &Value, payload: Option<Value>) -> Result<Option<Value>> {
    let request = match payload {
        Some(body) => json!({"operation":"submit","binding":binding,"payload":body}),
        None => json!({"operation":"status","binding":binding}),
    };
    let reply = tokio::time::timeout(std::time::Duration::from_secs(30), local(c, request))
        .await
        .unwrap_or(Ok(None))?;
    let Some(reference) = reply.as_ref().and_then(|v| verified(v, binding)) else {
        return Ok(None);
    };
    Ok(Some(json!({"binding":binding,"status":"accepted","reference":reference})))
}

pub(super) async fn send(c: &Ctx, binding: &Value, payload: Value) -> Dispatch {
    match exchange(c, binding, Some(payload)).await {
        Ok(Some(v)) => Dispatch::Confirmed(v),
        Ok(None) => Dispatch::Unknown("The employer has not confirmed this application.".into()),
        Err(e) => Dispatch::Rejected(e),
    }
}

pub(super) fn offline() -> Error {
    Error::unavailable("The employer’s application connection is unavailable.")
        .recovery("Ask the operator to check the connection.")
}

#[cfg(unix)]
async fn local(c: &Ctx, request: Value) -> Result<Option<Value>> {
    use std::os::unix::fs::MetadataExt;
    let root = c.k.home().root();
    let socket = root.join("applications.sock");
    let stream = tokio::net::UnixStream::connect(socket).await.map_err(|_| offline())?;
    // A different local account cannot receive a CV by taking over the socket.
    if stream.peer_cred().map_err(|_| offline())?.uid() != root.metadata().map_err(|_| offline())?.uid() {
        return Err(offline());
    }
    let mut data = serde_json::to_vec(&request)?;
    data.push(b'\n');
    // From the first write onward, even a partial write must be treated as uncertain.
    Ok(transfer(stream, &data).await)
}

#[cfg(unix)]
async fn transfer(mut stream: tokio::net::UnixStream, data: &[u8]) -> Option<Value> {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    stream.write_all(data).await.ok()?;
    stream.shutdown().await.ok()?;
    let mut bytes = Vec::new();
    stream.take(8193).read_to_end(&mut bytes).await.ok()?;
    if bytes.len() > 8192 {
        return None;
    }
    serde_json::from_slice(&bytes).ok()
}

#[cfg(not(unix))]
async fn local(_: &Ctx, _: Value) -> Result<Option<Value>> {
    Err(offline())
}

pub(super) fn fingerprint(ws: &str, candidate: &str, opportunity: &str, body: &str) -> String {
    text::sha(&json!(["bridge", ws, candidate, opportunity, body]).to_string())
}

/// A page tap is bound to the pack by the candidate page. For a yes given directly to the
/// owner, require the whole answer, given after preparation and used for this version alone.
pub(super) fn candidate_yes(
    c: &Ctx,
    tx: &chausar_kernel::Tx,
    a: &Application,
    i: &super::Approve,
    since: i64,
    about: &str,
) -> Result<()> {
    crate::heard::owner_only(c, "record the candidate's approval")?;
    let refuse = || {
        Error::conflict("The candidate has not approved this exact application.")
            .recovery("Ask them to answer yes, or to approve it on their page.")
    };
    let (Some(id), Some(quote)) = (&i.statement_id, &i.quote) else { return Err(refuse()) };
    let said = crate::evidence::own_words(tx, &a.candidate_id, id, quote)?;
    if !said.sure
        || said.at < since
        || said.at > tx.now
        || said.text.trim() != quote.trim()
        || !matches!(
            text::squash(quote).trim_end_matches(['.', '!']),
            "yes" | "haan" | "हाँ" | "yes, submit this application"
        )
        || tx.execute(
            "UPDATE careers_statements SET used_for=?1 WHERE id=?2 AND (used_for IS NULL OR used_for=?1)",
            [about, id],
        )? != 1
    {
        return Err(refuse());
    }
    Ok(())
}
