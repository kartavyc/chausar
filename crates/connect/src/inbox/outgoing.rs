//! What a message really carries when it leaves, and one hash of it (`Facts.content`).
//!
//! A yes covers exactly what leaves (rule 3), so the hash is made from the bytes of every
//! attachment and workspace file, with its name and type, the words, the subject and the whole
//! template. The same function serves `inbox.send`, `inbox.follow_up` and the dispatch itself,
//! before and after a draft row exists, so an unchanged message goes out on one yes. Anything
//! that cannot be read stops the call: it never hashes to something that matches.

pub(super) mod pinned;
use super::mail_output::Reply;
use super::send::{ExpectFile, OutFile, SendInput, Template};
use super::{Message, Thread};
use base64::Engine;
use chausar_kernel::{Code, Ctx, Error, Result};
use serde_json::{Value, json};
use sha2::Digest;

/// The letters, digits and `.-_ ` of a name: how an attachment is kept on disk.
pub(crate) fn safe_name(name: &str) -> String {
    name.chars().filter(|c| c.is_alphanumeric() || ".-_ ".contains(*c)).collect()
}

/// A message's parts before the bytes are read.
pub(crate) struct Parts {
    pub text: String,
    /// The channel it goes out on, and the account when it is known.
    pub channel: String,
    pub connection: Option<String>,
    pub subject: Option<String>,
    pub(super) reply: Option<Reply>,
    pub template: Option<Template>,
    pub attachments: Vec<OutFile>,
    /// Workspace file ids.
    pub files: Vec<String>,
    /// What those files have to be when they are read.
    pub expect: Vec<ExpectFile>,
}

/// What leaves, read and hashed.
pub(crate) struct Loaded {
    /// The words that leave: the template filled in from what the account holds when there is one,
    /// else the words as written.
    pub text: String,
    /// Attachments and workspace files, as the connector will receive them.
    pub files: Vec<OutFile>,
    /// The workspace identity and contents of the loaded files, in connector order.
    pub attachment_proofs: Vec<Option<crate::attach::Attached>>,
    /// What the conversation lists as having gone with it: name, type and size of every file.
    pub listed: Vec<crate::connector::Attachment>,
    pub hash: String,
}

fn unreadable(what: &str) -> Error {
    Error::new(Code::Conflict, format!("{what} cannot be read, so nothing was sent."))
        .recovery("Attach the file again, then ask for the message to be sent.")
}

/// The subject a message leaves with: the one given, or the conversation's own (with "Re:" once
/// they have written).
pub(crate) fn effective_subject(t: Option<&Thread>, given: Option<&String>) -> Option<String> {
    given.cloned().or_else(|| {
        t.and_then(|t| {
            t.subject.as_ref().map(|ts| {
                if t.last_inbound_at.is_some() && !ts.to_lowercase().starts_with("re:") {
                    format!("Re: {ts}")
                } else {
                    ts.clone()
                }
            })
        })
    })
}

pub(super) fn subject(
    thread: Option<&Thread>,
    given: Option<&String>,
    reply: Option<&Reply>,
) -> Option<String> {
    match reply {
        Some(reply) => Some(given.cloned().unwrap_or_else(|| reply.subject.clone())),
        None => effective_subject(thread, given),
    }
}

impl Parts {
    /// From a call that has not made its draft yet.
    pub fn from_input(ctx: &Ctx, i: &SendInput, thread: Option<&Thread>) -> Result<Parts> {
        let channel = thread.map(|t| t.channel.clone()).or_else(|| i.channel.clone()).unwrap_or_default();
        let connection = match thread {
            Some(t) => t.connection_id.clone(),
            None => i
                .from
                .as_ref()
                .map(|f| f.connection_id.clone())
                .or_else(|| crate::who::only_account(ctx, &channel).map(|c| c.id)),
        };
        let reply = ctx.read(|db| Reply::input(db, thread, i))?;
        Ok(Parts {
            channel,
            connection,
            text: i.text.clone().unwrap_or_default(),
            subject: subject(thread, i.subject.as_ref(), reply.as_ref()),
            reply,
            template: i.template.clone(),
            attachments: i.attachments.clone(),
            files: i.files.clone(),
            expect: i.expect.clone(),
        })
    }

    /// From a draft: the attachments are read back from where they were kept.
    pub fn from_draft(ctx: &Ctx, m: &Message) -> Result<Parts> {
        let (files, expect) = pinned::saved(m)?;
        let dir = ctx.k.home().root().join(format!("inbox/{}", m.id));
        let mut attachments = Vec::new();
        for a in m.meta.get("attachments").and_then(Value::as_array).into_iter().flatten() {
            let name = a.get("name").and_then(Value::as_str).unwrap_or_default();
            let b64 = std::fs::read_to_string(dir.join(safe_name(name)))
                .map_err(|_| unreadable(&format!("The attachment \"{name}\"")))?;
            attachments.push(OutFile {
                name: name.into(),
                mime: a.get("mime").and_then(Value::as_str).unwrap_or("application/octet-stream").into(),
                base64: b64,
            });
        }
        let ws = ctx.workspace()?.to_string();
        let (thread, reply) = ctx.read(|c| {
            let thread = super::thread(c, &ws, &m.thread_id)?;
            let reply = Reply::saved(c, &thread, m)?;
            Ok((thread, reply))
        })?;
        Ok(Parts {
            channel: thread.channel.clone(),
            connection: thread.connection_id.clone(),
            text: m.text.clone(),
            subject: m.subject.clone(),
            reply,
            template: m.meta.get("template").cloned().and_then(|v| serde_json::from_value(v).ok()),
            attachments,
            files,
            expect,
        })
    }

    /// Read every byte that will leave and hash it.
    pub async fn load(&self, ctx: &Ctx) -> Result<Loaded> {
        pinned::validate(self)?;
        let mut total = 0;
        let sha = |b: &[u8]| hex::encode(sha2::Sha256::digest(b));
        let mut files = Vec::new();
        let mut attached = Vec::new();
        let mut attachment_proofs = vec![None; self.attachments.len()];
        for a in &self.attachments {
            let bytes = base64::engine::general_purpose::STANDARD
                .decode(&a.base64)
                .map_err(|_| unreadable(&format!("The attachment \"{}\"", a.name)))?;
            attached.push(json!({ "name": a.name, "mime": a.mime, "sha256": sha(&bytes) }));
            files.push(a.clone());
        }
        let mut from_workspace = Vec::new();
        let mut listed: Vec<crate::connector::Attachment> = Vec::new();
        for a in &files {
            let size =
                base64::engine::general_purpose::STANDARD.decode(&a.base64).map_or(0, |b| b.len() as u64);
            listed.push(crate::connector::Attachment {
                name: a.name.clone(),
                mime: a.mime.clone(),
                size,
                reference: None,
            });
        }
        for id in &self.files {
            let what = format!("The file {id}");
            let expected = self.expect.iter().find(|e| e.id == *id);
            let version = expected.and_then(|e| e.version);
            // Read the file as it is now, also when a version was selected. The checks below must see
            // a newer one, and a read by number would describe the old one.
            let request = json!({ "id": id, "encoding": "base64" });
            let v = ctx.call("files.read", request).await.map_err(|_| unreadable(&what))?;
            let b64 = v.get("base64").and_then(Value::as_str).ok_or_else(|| unreadable(&what))?;
            let bytes =
                base64::engine::general_purpose::STANDARD.decode(b64).map_err(|_| unreadable(&what))?;
            let digest = sha(&bytes);
            let name = v.pointer("/file/name").and_then(Value::as_str).unwrap_or(id).to_string();
            let mime = v
                .pointer("/file/mime")
                .and_then(Value::as_str)
                .unwrap_or("application/octet-stream")
                .to_string();
            let name_now = name.clone();
            if v.pointer("/file/state").and_then(Value::as_str).is_some_and(|s| s != "live") {
                return Err(Error::new(
                    Code::Conflict,
                    format!("The file {name_now} was deleted, so nothing was sent."),
                )
                .recovery("Attach the file again, then ask for the message to be sent."));
            }
            if v.pointer("/file/draft").and_then(Value::as_bool) == Some(true)
                || v.pointer("/file/missing").and_then(Value::as_array).is_some_and(|v| !v.is_empty())
                || v.pointer("/file/withheld").and_then(Value::as_str).is_some()
            {
                return Err(pinned::changed());
            }
            if let Some(n) = version {
                total += bytes.len() as u64;
                if total > crate::attach::MOST {
                    return Err(Error::invalid("Email attachments can total up to 20 MB."));
                }
                if v.pointer("/file/version").and_then(Value::as_u64) != Some(n.into())
                    || v.pointer("/file/workspace_id").and_then(Value::as_str) != Some(ctx.workspace()?)
                    || v.pointer("/file/id").and_then(Value::as_str) != Some(id.as_str())
                    || v.pointer("/file/state").and_then(Value::as_str) != Some("live")
                    || v.pointer("/file/sha256").and_then(Value::as_str)
                        != expected.map(|e| e.sha256.as_str())
                    || v.pointer("/file/path").and_then(Value::as_str)
                        != expected.and_then(|e| e.path.as_deref())
                {
                    return Err(pinned::changed());
                }
            }
            // The bytes just read are the bytes checked and the bytes sent: nothing is read twice.
            if let Some(e) = expected {
                if let (Some(was), Some(now)) =
                    (e.path.as_deref(), v.pointer("/file/path").and_then(Value::as_str))
                    && was != now
                {
                    return Err(Error::new(
                        Code::Conflict,
                        format!(
                            "The file {} was moved to {now} after it was approved, so nothing was sent.",
                            e.name
                        ),
                    )
                    .recovery("Read it again, then approve it again."));
                }
                if e.sha256 != digest {
                    return Err(Error::new(
                        Code::Conflict,
                        format!(
                            "The file {} was changed after it was approved, so nothing was sent.",
                            e.name
                        ),
                    )
                    .recovery("Read it again, then approve it again."));
                }
                if e.name != name {
                    return Err(Error::new(
                        Code::Conflict,
                        format!(
                            "The file {} was renamed {name} after it was approved, so nothing was sent.",
                            e.name
                        ),
                    )
                    .recovery("Read it again, then approve it again."));
                }
            }
            let path = v.pointer("/file/path").and_then(Value::as_str);
            // Take the identity from the read and the size and digest from the bytes we send.
            attachment_proofs.push(
                path.filter(|p| {
                    !p.is_empty() && v.pointer("/file/id").and_then(Value::as_str) == Some(id.as_str())
                })
                .map(|path| crate::attach::Attached {
                    id: id.clone(),
                    name: name.clone(),
                    path: path.to_string(),
                    mime: mime.clone(),
                    size: bytes.len() as u64,
                    sha256: digest.clone(),
                }),
            );
            let mut proof = json!({ "id": id, "name": name, "mime": mime, "sha256": digest });
            if let Some(n) = version {
                proof["version"] = json!(n);
                proof["path"] = v["file"]["path"].clone();
            }
            from_workspace.push(proof);
            listed.push(crate::connector::Attachment {
                name: name.clone(),
                mime: mime.clone(),
                size: bytes.len() as u64,
                reference: None,
            });
            files.push(OutFile { name, mime, base64: b64.to_string() });
        }
        // A template has no words of its own: what it says is read from the account, here, every
        // time, so the question, the yes and the send all stand on the same text.
        let text = match &self.template {
            Some(t) => {
                let conn = self.connection.as_deref().ok_or_else(|| {
                    Error::invalid(
                        "Say which WhatsApp account the template is from, so its words can be read.",
                    )
                })?;
                crate::wording::settle(
                    ctx,
                    conn,
                    &self.channel,
                    &crate::wording::Asked { name: &t.name, language: &t.language, params: &t.params },
                    &self.text,
                )
                .await?
            }
            None => self.text.clone(),
        };
        let mut content = json!({
            "text": text.trim(),
            "subject": self.subject,
            "template": self.template,
            "attachments": attached,
            "files": from_workspace,
        });
        if let Some(reply) = &self.reply {
            content["mail_reply"] = serde_json::to_value(reply)?;
        }
        let hash = crate::content_hash(&content);
        Ok(Loaded { text, files, attachment_proofs, listed, hash })
    }
}

/// The parts a call stands for: its draft if it already has one, else the call as given.
pub(crate) fn parts_for(
    ctx: &Ctx,
    existing: Option<&Message>,
    i: &SendInput,
    thread: Option<&Thread>,
) -> Result<Parts> {
    match existing {
        Some(m) => Parts::from_draft(ctx, m),
        None => Parts::from_input(ctx, i, thread),
    }
}

/// An attachment name has to survive being kept on disk, and two must not become one.
pub(crate) fn check_names(i: &SendInput) -> Result<()> {
    let mut seen = std::collections::HashSet::new();
    for a in &i.attachments {
        let s = safe_name(&a.name);
        if s.trim().is_empty() || s.trim_matches('.').is_empty() || !seen.insert(s) {
            return Err(Error::invalid(format!(
                "The attachment name \"{}\" is empty or the same as another once unusual characters are left out.",
                a.name
            ))
            .recovery("Give each attachment its own plain name."));
        }
    }
    Ok(())
}

/// The sealed or approved hash must still be what is about to leave.
pub(crate) fn verify(ctx: &Ctx, m: &Message, hash: &str) -> Result<()> {
    let changed = || {
        Error::new(Code::Conflict, "The message changed after it was agreed, so nothing was sent.")
            .recovery("Look at it again and approve it again.")
    };
    if m.meta.get("sealed").and_then(Value::as_str).is_some_and(|s| s != hash) {
        return Err(changed());
    }
    if let Some(id) = ctx.approval()
        && let Ok(a) = ctx.k.db().read(|c| chausar_kernel::approval::get(c, id))
        && matches!(a.tool.as_str(), "inbox.send" | "inbox.follow_up")
        && a.facts.content.as_deref().is_some_and(|c| c != hash)
    {
        return Err(changed());
    }
    Ok(())
}
