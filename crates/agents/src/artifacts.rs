//! The Files index projects the parts of current, readable agent replies. It keeps no copy
//! of a name, a result or a chat's audience that could survive erasure or a grant change.

use crate::{
    message,
    types::{Part, ToolState},
    view::{TextSize, View},
};
use chausar_files::paths::{LINKED, RelPath, key_of};
use chausar_kernel::{Code, Ctx, Error, Ms, Op, Result, Setup, forget::GONE, people};
use rusqlite::{Connection, OptionalExtension, params};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::collections::{HashMap, HashSet, hash_map::Entry};

#[derive(Default, Deserialize, JsonSchema)]
#[serde(default)]
struct ArtifactsList {
    query: Option<String>,
    agent_id: Option<String>,
    /// The source reply's creation time, inclusive, in Unix milliseconds.
    created_from: Option<Ms>,
    /// The source reply's creation time, exclusive, in Unix milliseconds.
    created_before: Option<Ms>,
    cursor: Option<String>,
    limit: Option<u32>,
}

#[derive(Serialize, JsonSchema)]
struct ArtifactPage {
    items: Vec<AgentArtifact>,
    next_cursor: Option<String>,
}

#[derive(Serialize, JsonSchema)]
struct AgentArtifact {
    /// Identity within the source message, stable if another part is erased.
    key: String,
    name: String,
    agent_id: String,
    agent_name: String,
    agent_lead: bool,
    conversation_id: String,
    conversation_title: String,
    message_id: String,
    created_at: Ms,
    target: ArtifactTarget,
}

#[derive(Serialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
enum ArtifactTarget {
    File { id: String, version: u32, sha256: String, mime: String, size: u64 },
    Chart { part: u32, path: Vec<u32> },
    Table { part: u32, path: Vec<u32> },
}

struct Cursor {
    ceiling: i64,
    at: Ms,
    seq: i64,
    slot: String,
}

impl Cursor {
    fn parse(token: &str, binding: &str) -> Option<Self> {
        if token.len() > 200 {
            return None;
        }
        let mut fields = token.split(':');
        if fields.next()? != binding {
            return None;
        }
        let cursor = Self {
            ceiling: fields.next()?.parse().ok()?,
            at: fields.next()?.parse().ok()?,
            seq: fields.next()?.parse().ok()?,
            slot: fields.next()?.to_owned(),
        };
        (fields.next().is_none()
            && cursor.seq > 0
            && cursor.seq <= cursor.ceiling
            && cursor.slot.len() == 65
            && cursor.slot.bytes().all(|b| b.is_ascii_hexdigit()))
        .then_some(cursor)
    }

    fn encode(self, binding: &str) -> String {
        format!("{binding}:{}:{}:{}:{}", self.ceiling, self.at, self.seq, self.slot)
    }
}

pub(super) fn register(s: &mut Setup) {
    s.ops.add(
        Op::read("files.agent_results", "Find agent results").ui_only().describe(
            "Find files, charts and tables from readable agent replies in this workspace, newest first.",
        ),
        |c: Ctx, input: ArtifactsList| async move {
            if !message::human_reader(&c.actor) {
                return Err(people::nothing_here());
            }
            chausar_files::blocking(move || {
                let workspace = c.workspace()?;
                let page = c.read(|db| {
                    let snapshot = db.unchecked_transaction()?;
                    list(&c, &snapshot, workspace, input)
                })?;
                if !c.k.theirs(&c.actor, Some(workspace))?.contains(workspace) {
                    return Err(people::nothing_here());
                }
                Ok(page)
            })
            .await
        },
    );
}

fn list(c: &Ctx, db: &Connection, ws: &str, input: ArtifactsList) -> Result<ArtifactPage> {
    if matches!((input.created_from, input.created_before), (Some(from), Some(before)) if from >= before) {
        return Err(Error::invalid("Choose valid dates in order."));
    }
    let query = key_of(input.query.as_deref().unwrap_or_default().trim());
    if query.len() > 1024 {
        return Err(Error::invalid("Enter a shorter name to search."));
    }
    // An anchor can outlive the row it followed. Bind it to the reader, workspace and filters
    // without storing a cache or putting the name of a result in the cursor.
    let binding = hex::encode(Sha256::digest(serde_json::to_vec(&(
        ws,
        c.actor.to_string(),
        &query,
        &input.agent_id,
        input.created_from,
        input.created_before,
    ))?));
    let cursor = input
        .cursor
        .as_deref()
        .map(|token| {
            Cursor::parse(token, &binding)
                .ok_or_else(|| Error::invalid("Refresh the agent results to start again."))
        })
        .transpose()?;
    let ceiling = match &cursor {
        Some(cursor) => cursor.ceiling,
        None => {
            db.query_row("SELECT coalesce(max(seq),0) FROM messages WHERE workspace_id=?", [ws], |r| {
                r.get(0)
            })?
        }
    };
    let limit = input.limit.unwrap_or(30).clamp(1, 100) as usize;
    let mut stmt = db.prepare_cached(
        "SELECT m.seq, m.id, m.created_at, m.run_id, m.turn, c.id, c.title, a.id, a.name, a.lead
         FROM conversations c
         JOIN messages m ON m.conversation_id=c.id AND m.workspace_id=c.workspace_id
         JOIN agents a ON a.id=m.agent_id AND a.workspace_id=c.workspace_id
         WHERE c.workspace_id=?1 AND c.title<>?2 AND NOT a.hidden
           AND m.sender='agent' AND m.state='complete' AND m.seq<=?3
           AND (c.branched_at IS NULL OR m.run_id IS NOT NULL)
           AND (?4 IS NULL OR a.id=?4)
           AND (?5 IS NULL OR m.created_at>=?5) AND (?6 IS NULL OR m.created_at<?6)
           AND (?7 IS NULL OR (m.created_at,m.seq)<=(?7,?8))
           AND EXISTS (SELECT 1 FROM message_parts p WHERE p.message_id=m.id
             AND CASE WHEN json_valid(p.body) THEN
               p.body->>'$.type' IN ('file','view') OR
               (p.body->>'$.type'='tool' AND p.body->>'$.name' IN ('files.write','documents.make'))
             END)
         ORDER BY m.created_at DESC, m.seq DESC",
    )?;
    let mut rows = stmt.query(params![
        ws,
        GONE,
        ceiling,
        input.agent_id,
        input.created_from,
        input.created_before,
        cursor.as_ref().map(|x| x.at),
        cursor.as_ref().map(|x| x.seq)
    ])?;
    let mut chats = HashMap::new();
    let mut items = Vec::new();
    let mut last = None;
    while let Some(row) = rows.next()? {
        if c.cancel.is_cancelled() {
            return Err(Error::new(Code::Cancelled, "Stopped looking for agent results."));
        }
        let source = Source {
            seq: row.get(0)?,
            message: row.get(1)?,
            at: row.get(2)?,
            run: row.get(3)?,
            turn: row.get(4)?,
            chat: row.get(5)?,
            title: row.get(6)?,
            agent: row.get(7)?,
            agent_name: row.get(8)?,
            agent_lead: row.get(9)?,
        };
        let visible = match chats.entry(source.chat.clone()) {
            Entry::Occupied(value) => *value.get(),
            Entry::Vacant(entry) => *entry.insert(c.k.reader_can_see(db, &c.actor, &source.chat)?),
        };
        if !visible {
            continue;
        }
        for (slot, name, target) in candidates(db, ws, &source)? {
            if let Some(cursor) = &cursor
                && source.at == cursor.at
                && source.seq == cursor.seq
                && slot <= cursor.slot
            {
                continue;
            }
            if !query.is_empty() && !key_of(&name).contains(&query) {
                continue;
            }
            let item = AgentArtifact {
                key: format!("{}:{slot}", source.message),
                name,
                agent_id: source.agent.clone(),
                agent_name: source.agent_name.clone(),
                agent_lead: source.agent_lead,
                conversation_id: source.chat.clone(),
                conversation_title: source.title.clone(),
                message_id: source.message.clone(),
                created_at: source.at,
                target,
            };
            if !c.list_item_visible(&item)? || !reader_visible(c, db, &item)? {
                continue;
            }
            if items.len() == limit {
                return Ok(ArtifactPage { items, next_cursor: last.map(|x: Cursor| x.encode(&binding)) });
            }
            items.push(item);
            last = Some(Cursor { ceiling, at: source.at, seq: source.seq, slot });
        }
    }
    Ok(ArtifactPage { items, next_cursor: None })
}

fn reader_visible(c: &Ctx, db: &Connection, item: &AgentArtifact) -> Result<bool> {
    // Match the kernel's answer filter for IDs that happen to occur inside a display name, too.
    let text = serde_json::to_string(item)?;
    for id in people::ids_in(&text).into_iter().collect::<HashSet<_>>() {
        if id != item.conversation_id && !c.k.reader_can_see(db, &c.actor, id)? {
            return Ok(false);
        }
    }
    Ok(true)
}

struct Source {
    seq: i64,
    at: Ms,
    message: String,
    run: Option<String>,
    turn: Option<u32>,
    chat: String,
    title: String,
    agent: String,
    agent_name: String,
    agent_lead: bool,
}

type Candidate = (String, String, ArtifactTarget);

fn file_slot(id: &str, version: u32) -> String {
    // Attachment parts and the write they describe share a slot, even if one part is removed.
    format!("a{}", hex::encode(Sha256::digest(format!("{id}:{version}"))))
}

fn candidates(db: &Connection, ws: &str, source: &Source) -> Result<Vec<Candidate>> {
    let mut stmt = db.prepare_cached("SELECT idx,body FROM message_parts WHERE message_id=? ORDER BY idx")?;
    let mut rows = stmt.query([&source.message])?;
    let mut out = Vec::new();
    let mut files = HashSet::new();
    while let Some(row) = rows.next()? {
        let idx = row.get(0)?;
        let body: String = row.get(1)?;
        match serde_json::from_str::<Part>(&body) {
            Ok(Part::View { spec }) => visuals(&spec, idx, "", &mut Vec::new(), &mut 0, &mut out),
            Ok(Part::File {
                file_id, version: Some(version), sha256: Some(hash), name, mime, size, ..
            }) => {
                let result = WrittenFile { id: file_id, version, name, mime, size };
                if let Some(target) = file(db, ws, source, &result, FileProof::Attachment(&hash))? {
                    out.push((file_slot(&result.id, result.version), result.name, target));
                }
            }
            Ok(Part::Tool { name, state: ToolState::Done, output: Some(output), .. })
                if matches!(name.as_str(), "files.write" | "documents.make") =>
            {
                if let Some(result) = write_result(&name, output)
                    && let Some(target) = file(db, ws, source, &result, FileProof::Tool(&name))?
                {
                    out.push((file_slot(&result.id, result.version), result.name, target));
                }
            }
            _ => {}
        }
    }
    out.retain(|(slot, ..)| files.insert(slot.clone()));
    out.sort_unstable_by(|a, b| a.0.cmp(&b.0));
    Ok(out)
}

#[derive(Deserialize)]
struct WrittenFile {
    id: String,
    version: u32,
    name: String,
    mime: String,
    size: u64,
}

fn write_result(tool: &str, output: Value) -> Option<WrittenFile> {
    match output {
        Value::String(text) => {
            let body =
                text.strip_prefix(&format!("<outside source=\"{tool}\">\n"))?.strip_suffix("\n</outside>")?;
            serde_json::from_str(body).ok()
        }
        object => serde_json::from_value(object).ok(),
    }
}

enum FileProof<'a> {
    Attachment(&'a str),
    Tool(&'a str),
}

fn file(
    db: &Connection,
    ws: &str,
    source: &Source,
    result: &WrittenFile,
    proof: FileProof<'_>,
) -> Result<Option<ArtifactTarget>> {
    let WrittenFile { id, version, name, mime, size } = result;
    if *version == 0 || *size > i64::MAX as u64 || name.contains(GONE) {
        return Ok(None);
    }
    let revision: Option<(String, String, String, Ms)> = db
        .prepare_cached(
            "SELECT v.sha256,v.path,f.path,v.at FROM files f
         JOIN file_versions v ON v.file_id=f.id AND v.version=?3
         WHERE f.workspace_id=?1 AND f.id=?2 AND v.by=?4 AND v.size=?5
           AND f.state='live' AND f.version>=v.version AND NOT f.draft AND f.withheld IS NULL
           AND (f.missing IS NULL OR f.missing='[]')",
        )?
        .query_row(params![ws, id, version, format!("agent:{}", source.agent), *size as i64], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))
        })
        .optional()?;
    let Some((sha256, original, current, written_at)) = revision else { return Ok(None) };
    if !safe_path(&original)
        || !safe_path(&current)
        || original.rsplit('/').next() != Some(name.as_str())
        || sha256.len() != 64
        || !sha256.bytes().all(|b| b.is_ascii_hexdigit())
    {
        return Ok(None);
    }
    let verified = match proof {
        FileProof::Attachment(hash) => hash == sha256,
        // Providers' observations only identify the point in the transcript. A saved, successful
        // host call from that turn must prove the revision actually came from this conversation.
        FileProof::Tool(tool) => db.prepare_cached(
            "SELECT 1 FROM runs r JOIN run_calls call ON call.run_id=r.id AND call.workspace_id=r.workspace_id
             WHERE r.id=?1 AND r.workspace_id=?2 AND r.conversation_id=?3 AND r.agent_id=?4
               AND call.turn=?5 AND call.name=?11 AND call.state='done' AND call.created_at<=?6
               AND CASE WHEN json_valid(call.output) THEN
                 call.output->>'$.id'=?7 AND call.output->>'$.version'=?8 AND call.output->>'$.sha256'=?9
                 AND call.output->>'$.workspace_id'=?2 AND call.output->>'$.path'=?10 AND call.output->>'$.mime'=?12
               END",
        )?.exists(params![source.run, ws, source.chat, source.agent, source.turn, written_at, id, version, sha256, original, tool, mime])?,
    };
    Ok(verified.then(|| ArtifactTarget::File {
        id: id.clone(),
        version: *version,
        sha256,
        mime: mime.clone(),
        size: *size,
    }))
}

fn safe_path(path: &str) -> bool {
    RelPath::parse(path).is_ok_and(|p| {
        p.as_str() == path
            && !p.is_root()
            && !path.contains(GONE)
            && !p.components().any(|x| x.starts_with('.'))
            && !p.components().next().is_some_and(|x| x.eq_ignore_ascii_case(LINKED))
    })
}

fn visuals(
    view: &View,
    part: u32,
    heading: &str,
    path: &mut Vec<u32>,
    leaf: &mut u32,
    out: &mut Vec<Candidate>,
) {
    match view {
        View::Stack { items } | View::Row { items } => {
            let mut heading = heading;
            for (i, child) in items.iter().enumerate() {
                if let View::Text { text, size: Some(TextSize::Heading), .. } = child {
                    heading = text;
                } else {
                    path.push(i as u32);
                    visuals(child, part, heading, path, leaf, out);
                    path.pop();
                }
            }
        }
        View::Chart { series, .. } => {
            let labels = series.iter().map(|s| s.label.as_str());
            push_visual(out, part, leaf, heading, labels, ArtifactTarget::Chart { part, path: path.clone() });
        }
        View::Table { columns, .. } => {
            let labels = columns.iter().map(|s| s.label.as_str());
            push_visual(out, part, leaf, heading, labels, ArtifactTarget::Table { part, path: path.clone() });
        }
        _ => {}
    }
}

fn push_visual<'a>(
    out: &mut Vec<Candidate>,
    part: u32,
    leaf: &mut u32,
    heading: &str,
    labels: impl Iterator<Item = &'a str>,
    target: ArtifactTarget,
) {
    let index = *leaf;
    *leaf += 1;
    let name =
        if heading.trim().is_empty() { labels.collect::<Vec<_>>().join(", ") } else { heading.trim().into() };
    if !name.is_empty() && !name.contains(GONE) {
        out.push((format!("b{part:032x}{index:032x}"), name, target));
    }
}
