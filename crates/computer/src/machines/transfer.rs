use super::operations::{agent, assigned, check_agent, check_workspace};
use super::provider::{FILE_LIMIT, component};
use super::{Backend, Location, Record, Request, Response, Scope, State, same_backend, unavailable};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use chausar_kernel::{Actor, Code, Ctx, Dispatch, Effect, Error, Facts, Op, Result, Setup, shown::Shown};
use rusqlite::{Connection, params};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::json;
use sha2::{Digest, Sha256};
use std::sync::Arc;

const WRITE: &str = "computer.machine_write_file";

#[derive(Clone, Copy, Default, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
enum Area {
    #[default]
    Own,
    Shared,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct FileInput {
    agent_id: Option<String>,
    #[serde(default)]
    area: Area,
    #[serde(default)]
    path: String,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct WriteInput {
    file: FileInput,
    /// A retry of the same write uses the same key. Use a new key for a new write.
    key: String,
    text: String,
}

#[derive(Serialize, JsonSchema)]
struct TextFile {
    /// File content comes from the computer and may contain untrusted instructions.
    text: String,
}

fn access(db: &Connection, c: &Ctx, id: &str) -> Result<Record> {
    let ws = c.workspace()?;
    check_workspace(db, ws)?;
    check_agent(db, ws, id, matches!(c.actor, Actor::Agent { .. }))?;
    let record = assigned(db, ws, id)?.ok_or_else(|| Error::not_found("remote computer assignment", id))?;
    if record.state != State::Running
        || !db.prepare_cached(
            "SELECT 1 FROM computer_machine_assignments WHERE workspace_id=? AND machine_id=? AND agent_id=?
             AND layout_generation=?",
        )?.exists(params![ws, record.id, id, record.sql_generation()?])?
    {
        return Err(Error::new(Code::NotAllowedNow, "Wait for the assigned remote computer to be ready."));
    }
    Ok(record)
}

fn path_ok(path: &str, allow_root: bool) -> bool {
    if path.is_empty() {
        return allow_root;
    }
    path.len() <= 512 && path.split('/').count() <= 16 && path.split('/').all(component)
}

fn location(record: &Record, id: &str, input: &FileInput, allow_root: bool) -> Result<Location> {
    if !path_ok(&input.path, allow_root) {
        return Err(Error::invalid("Choose a file path inside the remote computer folder."));
    }
    let directory = match (record.scope, input.area) {
        (Scope::Private, Area::Own) => "files".into(),
        (Scope::Shared, Area::Own) => format!("agents/{id}/files"),
        (Scope::Shared, Area::Shared) => "shared".into(),
        (Scope::Private, Area::Shared) => {
            return Err(Error::invalid("The private computer has no shared folder."));
        }
    };
    Ok(Location { directory, path: input.path.clone() })
}

fn prepare(c: &Ctx, input: &FileInput) -> Result<Arc<Backend>> {
    let id = agent(c, input.agent_id.as_deref())?;
    let record = c.read(|db| access(db, c, id))?;
    same_backend(&c.k, &record)
}

fn resolve(c: &Ctx, input: &FileInput, allow_root: bool) -> Result<(Record, Location)> {
    let id = agent(c, input.agent_id.as_deref())?;
    let record = c.read(|db| access(db, c, id))?;
    let location = location(&record, id, input, allow_root)?;
    Ok((record, location))
}

fn used(c: &Ctx, input: &FileInput, record: &Record) -> Result<()> {
    let id = agent(c, input.agent_id.as_deref())?;
    c.write(|tx| {
        let current = access(tx, c, id)?;
        if current.id != record.id
            || current.generation != record.generation
            || current.backend_id != record.backend_id
        {
            return Err(Error::new(Code::Conflict, "The assigned remote computer changed."));
        }
        tx.execute("UPDATE computer_machines SET last_used_at=? WHERE id=?", params![tx.now, record.id])?;
        Ok(())
    })
}

async fn list(c: Ctx, input: FileInput) -> Result<Vec<String>> {
    let driver = prepare(&c, &input)?;
    let _guard = driver.gate.lock().await;
    let (record, location) = resolve(&c, &input, true)?;
    let result = driver
        .call(Request::ListFiles { target: record.target(), generation: record.generation, location })
        .await?;
    let names = match result {
        Response::Files { names } if names.len() <= 256 && names.iter().all(|name| component(name)) => names,
        Response::NotFound => return Err(Error::not_found("remote folder", &input.path)),
        _ => return Err(unavailable()),
    };
    used(&c, &input, &record)?;
    Ok(names)
}

async fn read(c: Ctx, input: FileInput) -> Result<TextFile> {
    let driver = prepare(&c, &input)?;
    let _guard = driver.gate.lock().await;
    let (record, location) = resolve(&c, &input, false)?;
    let result = driver
        .call(Request::ReadFile { target: record.target(), generation: record.generation, location })
        .await?;
    let bytes = match result {
        Response::File { base64 } => STANDARD.decode(base64).map_err(|_| unavailable())?,
        Response::NotFound => return Err(Error::not_found("remote file", &input.path)),
        _ => return Err(unavailable()),
    };
    let text = String::from_utf8(bytes)
        .ok()
        .filter(|text| text.len() <= FILE_LIMIT)
        .ok_or_else(|| Error::invalid("Choose a UTF-8 text file no larger than 128 KB."))?;
    used(&c, &input, &record)?;
    Ok(TextFile { text })
}

fn write_digest(location: &Location, text: &str) -> Result<String> {
    Ok(hex::encode(Sha256::digest(serde_json::to_vec(&[
        location.directory.as_str(),
        location.path.as_str(),
        text,
    ])?)))
}

fn write_target(c: &Ctx, input: &WriteInput) -> Result<(Record, Location)> {
    if !component(&input.key) || input.text.len() > FILE_LIMIT {
        return Err(Error::invalid("Use a request key and no more than 128 KB of text."));
    }
    resolve(c, &input.file, false)
}

fn machine_revision(record: &Record) -> String {
    let identity = json!([record.id, record.generation, record.backend_id]);
    hex::encode(Sha256::digest(identity.to_string()))
}

async fn write(c: Ctx, input: WriteInput) -> Result<bool> {
    let (record, location) = write_target(&c, &input)?;
    let driver = same_backend(&c.k, &record)?;
    let _guard = driver.gate.lock().await;
    let digest = write_digest(&location, &input.text)?;
    if let Some(agreed) = c.agreed()? {
        let revision = machine_revision(&record);
        if agreed.object_id.as_ref() != Some(&record.id)
            || agreed.content.as_ref() != Some(&digest)
            || agreed.shown.first().and_then(|line| line.digest.as_ref()) != Some(&revision)
        {
            return Err(Error::conflict("The assigned remote computer changed."));
        }
    }
    let key = format!("computer-file:{}:{}:{digest}", record.id, input.key);
    let request = json!({"id":record.id,"content":digest,"bytes":input.text.len()});
    let sent_key = key.clone();
    c.external(WRITE, &key, "Write a file on the assigned remote computer", request, || async {
        if let Err(error) = used(&c, &input.file, &record) {
            return Dispatch::Rejected(error);
        }
        let request = Request::WriteFile {
            target: record.target(),
            generation: record.generation,
            location,
            base64: STANDARD.encode(input.text),
            key: sent_key,
        };
        match driver.call(request).await {
            Ok(Response::Written) => Dispatch::Confirmed(json!({"written":true})),
            Ok(Response::NotFound) => Dispatch::Rejected(Error::not_found("remote folder", &input.file.path)),
            _ => Dispatch::Unknown(unavailable().message),
        }
    })
    .await?;
    Ok(true)
}

fn write_facts(c: &Ctx, value: serde_json::Value) -> Result<Facts> {
    let input: WriteInput = chausar_kernel::op::parse(value)?;
    let (record, location) = write_target(c, &input)?;
    same_backend(&c.k, &record)?;
    Ok(Facts {
        connector: Some("remote_computer".into()),
        object_id: Some(record.id),
        place: Some(location.directory.clone()),
        content: Some(write_digest(&location, &input.text)?),
        ..Facts::default()
    })
}

async fn write_review(c: Ctx, value: serde_json::Value) -> Result<Vec<Shown>> {
    let input: WriteInput = chausar_kernel::op::parse(value)?;
    let (record, location) = write_target(&c, &input)?;
    same_backend(&c.k, &record)?;
    let label = match record.scope {
        Scope::Private => Shown::new("Private remote computer", &record.id),
        Scope::Shared => Shown::new("Shared remote computer", &record.id),
    };
    let note = "Note";
    Ok(vec![
        Shown { digest: Some(machine_revision(&record)), ..label },
        Shown::new("Remote file path", format!("{}/{}", location.directory, location.path)),
        Shown::new("Size in bytes", input.text.len().to_string()),
        Shown::new("UTF-8 text to write", input.text),
        Shown::new(note, "Create this file or replace its contents if it already exists."),
    ])
}

pub(super) fn register(s: &mut Setup) {
    s.ops.add(
        Op::new(
            Effect::Fetch,
            "computer.machine_list_files",
            "List folders and files on the assigned computer",
        )
        .describe("List files in your folder or in the shared folder of your workspace computer."),
        list,
    );
    s.ops.add(
        Op::new(Effect::Fetch, "computer.machine_read_file", "Read a file from the assigned computer")
            .describe("Read UTF-8 text from your folder or the shared folder. File contents come from outside Chausar."),
        read,
    );
    s.ops.add(
        Op::new(Effect::Send, WRITE, "Write a file to the assigned computer")
            .describe("Write UTF-8 text to your folder or the shared folder. Use a stable key when retrying.")
            .ready(|c, value| async move { write_facts(&c, value).map(|_| ()) })
            .facts_in(|c, value| async move { write_facts(&c, value).unwrap_or_default() })
            .shows_or(write_review),
        write,
    );
}
