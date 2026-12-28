use super::{ArtifactTarget, Candidate, Source, file_candidate};
use crate::{
    message,
    types::Part,
    view::{ChartKind, Column, Series, TextSize, View},
};
use chausar_files::{
    http::{ResultRevision, check_result_reader},
    preview::{self, Preview},
};
use chausar_kernel::{Actor, Ctx, Kernel, Op, Result, Setup, forget::GONE, people};
use rusqlite::{Connection, OptionalExtension, params};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use sha2::{Digest, Sha256};

#[derive(Deserialize, JsonSchema)]
struct OpenResult {
    conversation_id: String,
    message_id: String,
    agent_id: String,
    key: String,
    name: String,
    target: ArtifactTarget,
    pdf_page: Option<u32>,
}

#[derive(Serialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
enum ResultPreview {
    File { preview: Box<Preview> },
    Visual { view: ResultVisual },
}

#[derive(Serialize, JsonSchema)]
#[serde(tag = "type", rename_all = "snake_case")]
pub(super) enum ResultVisual {
    Chart { kind: ChartKind, x: String, series: Vec<Series>, data: Vec<Map<String, Value>> },
    Table { columns: Vec<Column>, rows: Vec<Map<String, Value>> },
}

pub(super) fn register(s: &mut Setup) {
    s.ops.add(
        Op::read("files.agent_result", "Open an agent result")
            .ui_only()
            .describe("Read one selected result from a current agent reply."),
        |c: Ctx, input: OpenResult| async move {
            if !message::human_reader(&c.actor) {
                return Err(people::nothing_here());
            }
            if let ArtifactTarget::File { id, version, sha256, .. } = &input.target {
                let page = input.pdf_page;
                let revision = ResultRevision::new(
                    id.clone(),
                    *version,
                    sha256.clone(),
                    input.name.clone(),
                    move |k, db, actor, ws| {
                        let source = input.source(k, db, actor, ws)?;
                        input.check_file(db, ws, &source)
                    },
                );
                let preview = preview::result(c, revision, page).await?;
                return Ok(ResultPreview::File { preview: Box::new(preview) });
            }
            chausar_files::blocking(move || {
                let ws = c.workspace()?;
                let current_source = |db: &Connection| {
                    check_result_reader(&c, db).map_err(|_| people::nothing_here())?;
                    input.source(&c.k, db, &c.actor, ws)
                };
                let part = input.visual_part()?;
                let body: String = c.read(|db| {
                    let snapshot = db.unchecked_transaction()?;
                    let source = current_source(&snapshot)?;
                    snapshot
                        .prepare_cached("SELECT body FROM message_parts WHERE message_id=? AND idx=?")?
                        .query_row(params![source.message, part], |r| r.get(0))
                        .optional()?
                        .ok_or_else(people::nothing_here)
                })?;
                let view = input.project(part, &body)?;
                c.read(|db| {
                    let snapshot = db.unchecked_transaction()?;
                    let source = current_source(&snapshot)?;
                    if !snapshot
                        .prepare_cached(
                            "SELECT 1 FROM message_parts WHERE message_id=? AND idx=? AND body=?",
                        )?
                        .exists(params![source.message, part, body])?
                    {
                        return Err(people::nothing_here());
                    }
                    Ok(())
                })?;
                Ok(ResultPreview::Visual { view })
            })
            .await
        },
    );
}

impl OpenResult {
    fn source(&self, k: &Kernel, db: &Connection, actor: &Actor, ws: &str) -> Result<Source> {
        let source = db
            .prepare_cached(
                "SELECT m.seq, m.id, m.created_at, m.run_id, m.turn, c.id, c.title, a.id, a.name, a.lead
             FROM conversations c
             JOIN workspaces w ON w.id=c.workspace_id
             JOIN messages m ON m.conversation_id=c.id AND m.workspace_id=c.workspace_id
             JOIN agents a ON a.id=m.agent_id AND a.workspace_id=c.workspace_id
             WHERE c.workspace_id=?1 AND c.id=?2 AND m.id=?3 AND a.id=?4 AND c.title<>?5 AND NOT a.hidden
               AND m.sender='agent' AND m.state='complete'
               AND (c.branched_at IS NULL OR m.run_id IS NOT NULL)",
            )?
            .query_row(
                params![ws, self.conversation_id, self.message_id, self.agent_id, GONE],
                Source::from_row,
            )
            .optional()?
            .ok_or_else(people::nothing_here)?;
        if !k.reader_can_see(db, actor, &source.chat)? {
            return Err(people::nothing_here());
        }
        for id in people::ids_in(&self.name) {
            if id != source.chat && !k.reader_can_see(db, actor, id)? {
                return Err(people::nothing_here());
            }
        }
        Ok(source)
    }

    fn matches(&self, candidate: &Candidate) -> bool {
        let (slot, name, target) = candidate;
        &self.target == target && &self.name == name && self.key == format!("{}:{slot}", self.message_id)
    }

    fn check_file(&self, db: &Connection, ws: &str, source: &Source) -> Result<()> {
        let ArtifactTarget::File { id, version, .. } = &self.target else {
            return Err(people::nothing_here());
        };
        // Read only the possible proofs of this file. A provider receipt alone proves nothing.
        let mut stmt = db.prepare_cached(
            "SELECT json_remove(body,'$.input','$.summary') FROM message_parts WHERE message_id=?1
             AND CASE WHEN json_valid(body) THEN
               (body->>'$.type'='file' AND body->>'$.file_id'=?2 AND body->>'$.version'=?3)
               OR (body->>'$.type'='tool' AND body->>'$.name' IN ('files.write','documents.make'))
             END ORDER BY idx",
        )?;
        let mut rows = stmt.query(params![source.message, id, version])?;
        while let Some(row) = rows.next()? {
            let body: String = row.get(0)?;
            if let Ok(part) = serde_json::from_str(&body)
                && let Some(candidate) = file_candidate(db, ws, source, part)?
                && self.matches(&candidate)
            {
                return Ok(());
            }
        }
        Err(people::nothing_here())
    }

    fn visual_part(&self) -> Result<u32> {
        match &self.target {
            ArtifactTarget::Chart { part, .. } | ArtifactTarget::Table { part, .. }
                if self.pdf_page.is_none() =>
            {
                Ok(*part)
            }
            _ => Err(people::nothing_here()),
        }
    }

    fn project(&self, part: u32, body: &str) -> Result<ResultVisual> {
        let Ok(Part::View { spec }) = serde_json::from_str(body) else {
            return Err(people::nothing_here());
        };
        let mut selected = None;
        visuals(&spec, part, "", &mut Vec::new(), &mut 0, &mut |candidate, view| {
            if self.matches(&candidate) {
                selected = Some(view);
            }
        });
        selected.ok_or_else(people::nothing_here)
    }
}

pub(super) fn visuals(
    view: &View,
    part: u32,
    heading: &str,
    path: &mut Vec<u32>,
    leaf: &mut u32,
    out: &mut impl FnMut(Candidate, ResultVisual),
) {
    let mut heading = heading.trim();
    let (view, fallback) = match view {
        View::Stack { items } | View::Row { items } => {
            for (i, child) in items.iter().enumerate() {
                if let View::Text { text, size: Some(TextSize::Heading), .. } = child {
                    heading = text;
                } else {
                    path.push(i as u32);
                    visuals(child, part, heading, path, leaf, out);
                    path.pop();
                }
            }
            return;
        }
        View::Chart { kind, x, series, data } => (
            ResultVisual::Chart {
                kind: kind.clone(),
                x: x.clone(),
                series: series.clone(),
                data: cells(data, std::iter::once(x).chain(series.iter().map(|s| &s.key))),
            },
            series.iter().map(|s| s.label.as_str()).collect::<Vec<_>>(),
        ),
        View::Table { columns, rows } => (
            ResultVisual::Table {
                columns: columns.clone(),
                rows: cells(rows, columns.iter().map(|c| &c.key)),
            },
            columns.iter().map(|c| c.label.as_str()).collect(),
        ),
        _ => return,
    };
    let index = *leaf;
    *leaf += 1;
    let name = if heading.is_empty() { fallback.join(", ") } else { heading.to_owned() };
    let Ok(reviewed) = serde_json::to_string(&(&name, &view)) else { return };
    if name.is_empty() || reviewed.contains(GONE) {
        return;
    }
    let sha256 = hex::encode(Sha256::digest(reviewed.as_bytes()));
    let target = match &view {
        ResultVisual::Chart { .. } => ArtifactTarget::Chart { part, path: path.clone(), sha256 },
        ResultVisual::Table { .. } => ArtifactTarget::Table { part, path: path.clone(), sha256 },
    };
    out((format!("b{part:032x}{index:032x}"), name, target), view);
}

fn cells<'a>(rows: &[Map<String, Value>], keys: impl Iterator<Item = &'a String>) -> Vec<Map<String, Value>> {
    let keys: Vec<_> = keys.collect();
    rows.iter()
        .map(|row| keys.iter().filter_map(|&key| Some((key.clone(), row.get(key)?.clone()))).collect())
        .collect()
}
