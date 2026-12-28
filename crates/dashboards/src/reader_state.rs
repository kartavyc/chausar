//! Private state belongs to an authenticated reader and a stable page. The
//! link only establishes current access to the snapshot that names that page.
use crate::{doc::Page, hash, render::esc, sharing};
use chausar_kernel::{Ctx, Error, Op, Result, Tx, op::Registry};
use chausar_server::{devices::page_reader, guard};
use rusqlite::{Connection, OptionalExtension, params};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

const OVERVIEW: &str = "overview";
const NOTE_LIMIT: usize = 4_000;
pub(super) const SCRIPT: &str = include_str!("reader_state.js");
pub(super) const STYLES: &str = include_str!("reader_state.css");

#[derive(Deserialize, Serialize)]
struct Target {
    key: String,
    title: String,
}

pub(super) fn targets(pages: &[Page]) -> Result<String> {
    let pages = pages
        .iter()
        .map(|page| Target { key: hash(&page.id), title: page.title.clone() })
        .collect::<Vec<_>>();
    Ok(serde_json::to_string(&pages)?)
}

/// Start with a hidden controls panel. The report remains readable without
/// JavaScript, and the only executable bytes are the fixed, hashed script.
pub(super) fn panel(pages: &str, code_hash: Option<&str>) -> String {
    let pages: Vec<Target> = serde_json::from_str(pages).unwrap_or_default();
    let options = pages
        .iter()
        .map(|target| format!("<option value=\"{}\">{}</option>", esc(&target.key), esc(&target.title)))
        .collect::<String>();
    let proof = code_hash.map(guard::page_reader_proof).unwrap_or_default();
    format!(
        r#"<style>{STYLES}</style>
<section id="reader-state" data-proof="{proof}" aria-labelledby="reader-title" hidden>
  <h2 id="reader-title" data-word="title"></h2>
  <p data-word="private"></p>
  <a id="reader-connect" href="/" target="_blank" rel="noopener noreferrer" data-word="connect" hidden></a>
  <div id="reader-fields" hidden>
    <label id="reader-page-label" for="reader-page" data-word="page"></label>
    <select id="reader-page" aria-labelledby="reader-page-label">
      <option value="{OVERVIEW}" data-word="overview"></option>{options}
    </select>
    <fieldset id="reader-edit">
      <label class="reader-check"><input id="reader-check" type="checkbox"><span data-word="check"></span></label>
      <label for="reader-note" data-word="note"></label>
      <textarea id="reader-note" rows="4" maxlength="{NOTE_LIMIT}" autocomplete="off" spellcheck="false"></textarea>
      <button id="reader-save" type="button" data-word="save"></button>
    </fieldset>
    <div id="reader-conflict" hidden>
      <p data-word="conflict"></p>
      <pre id="reader-other"></pre>
      <button id="reader-use-other" type="button" data-word="useOther"></button>
      <button id="reader-keep" type="button" data-word="keep"></button>
    </div>
  </div>
  <p id="reader-status" role="status"></p>
  <button id="reader-retry" type="button" data-word="retry" hidden></button>
</section>
<script>{SCRIPT}</script>"#
    )
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Share {
    token: String,
    proof: Option<String>,
    page: String,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Save {
    share: Share,
    binding: String,
    change: Change,
}

#[derive(Deserialize, JsonSchema)]
#[serde(tag = "field", rename_all = "snake_case", deny_unknown_fields)]
enum Change {
    Check { checked: bool, revision: u32 },
    Note { note: String, revision: u32 },
}

struct Grant {
    board: String,
    workspace: String,
    reader: String,
}

impl Grant {
    fn binding(&self) -> String {
        hash(&format!("reader-state\0{}\0{}", self.board, self.reader))
    }
}

fn gone() -> Error {
    Error::not_found("Shared page", "")
}

fn grant(c: &Ctx, db: &Connection, now: i64, share: &Share) -> Result<Grant> {
    // Reject internal actors even if they construct this context without the web transport.
    if !matches!(c.actor, chausar_kernel::Actor::Owner | chausar_kernel::Actor::Person { .. })
        || (!c.is_host_owner() && c.protected_device().is_none())
    {
        return Err(page_reader::auth_required());
    }
    let token_hash = sharing::token_hash(&share.token).ok_or_else(gone)?;
    let (board, workspace, code, expires, pages): (String, String, Option<String>, bool, String) = db
        .query_row(
            &format!(
                "SELECT s.dashboard_id,s.workspace_id,s.code_hash,s.expires_at IS NOT NULL,s.reader_pages {}",
                sharing::LIVE_SHARE
            ),
            params![token_hash, now],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
        )
        .optional()?
        .ok_or_else(gone)?;
    match (code.as_deref(), expires, share.proof.as_deref()) {
        (None, false, None) => {}
        (Some(code), true, Some(proof)) if guard::accepts_page_reader_proof(code, proof) => {}
        _ => return Err(gone()),
    }
    if share.page != OVERVIEW
        && !serde_json::from_str::<Vec<Target>>(&pages)?.iter().any(|p| p.key == share.page)
    {
        return Err(gone());
    }
    let reader = page_reader::identity(c, db, &workspace, now)?;
    Ok(Grant { board, workspace, reader })
}

#[derive(Default, Serialize, JsonSchema)]
struct ReaderState {
    checked: bool,
    check_revision: u32,
    note: String,
    note_revision: u32,
}

#[derive(Serialize, JsonSchema)]
struct ReaderView {
    binding: String,
    state: ReaderState,
    conflict: bool,
}

fn state(db: &Connection, grant: &Grant, page: &str) -> Result<ReaderState> {
    Ok(db
        .query_row(
            "SELECT checked,check_revision,note,note_revision FROM dashboard_reader_state
         WHERE dashboard_id=? AND page_key=? AND reader=?",
            params![grant.board, page, grant.reader],
            |r| {
                Ok(ReaderState {
                    checked: r.get(0)?,
                    check_revision: r.get(1)?,
                    note: r.get(2)?,
                    note_revision: r.get(3)?,
                })
            },
        )
        .optional()?
        .unwrap_or_default())
}

fn read(c: &Ctx, share: Share) -> Result<ReaderView> {
    c.read(|db| {
        let snapshot = db.unchecked_transaction()?;
        let grant = grant(c, &snapshot, c.k.now(), &share)?;
        Ok(ReaderView {
            binding: grant.binding(),
            state: state(&snapshot, &grant, &share.page)?,
            conflict: false,
        })
    })
}

fn save(c: &Ctx, input: Save) -> Result<ReaderView> {
    c.write(|tx| {
        let grant = grant(c, tx, tx.now, &input.share)?;
        let binding = grant.binding();
        if input.binding != binding {
            return Err(Error::new(chausar_kernel::Code::AuthRequired, "The reader changed. Open the page again."));
        }
        let page = &input.share.page;
        let mut current = state(tx, &grant, page)?;
        let conflict = match input.change {
            // An identical value is a successful retry even if the first response was lost.
            Change::Check { checked, revision } if checked != current.checked => {
                if revision == current.check_revision {
                    current.checked = checked;
                    current.check_revision += 1;
                    false
                } else {
                    true
                }
            }
            Change::Note { note, revision } if note != current.note => {
                if note.chars().count() > NOTE_LIMIT {
                    return Err(Error::invalid("Keep private notes to 4,000 characters."));
                }
                if revision == current.note_revision {
                    current.note = note;
                    current.note_revision += 1;
                    false
                } else {
                    true
                }
            }
            _ => return Ok(ReaderView { binding, state: current, conflict: false }),
        };
        if !conflict {
            tx.execute(
                "INSERT INTO dashboard_reader_state(dashboard_id,workspace_id,page_key,reader,checked,check_revision,note,note_revision)
                 VALUES(?,?,?,?,?,?,?,?) ON CONFLICT(dashboard_id,page_key,reader) DO UPDATE SET
                 checked=excluded.checked, check_revision=excluded.check_revision,
                 note=excluded.note, note_revision=excluded.note_revision",
                params![grant.board, grant.workspace, page, grant.reader, current.checked, current.check_revision, current.note, current.note_revision],
            )?;
        }
        Ok(ReaderView { binding, state: current, conflict })
    })
}

pub(super) fn register(ops: &mut Registry) {
    ops.add(
        Op::read("dashboards.reader_state", "Read your private shared page notes").ui_only(),
        |c: Ctx, i: Share| async move { read(&c, i) },
    );
    ops.add(
        Op::write("dashboards.reader_save", "Save your private shared page notes").ui_only().for_team(),
        |c: Ctx, i: Save| async move { save(&c, i) },
    );
}

pub(super) fn erase_account(tx: &Tx, account: &str) -> Result<()> {
    tx.execute("DELETE FROM dashboard_reader_state WHERE reader=?", [format!("account:{account}")])?;
    Ok(())
}

pub(super) fn forget(tx: &Tx, f: &chausar_kernel::Forget, who: &chausar_kernel::forget::Who) -> Result<()> {
    let ws = Some(f.workspace_id.as_str());
    chausar_kernel::forget::scrub_table_with(
        tx,
        "dashboard_shares",
        "token_hash",
        &["reader_pages"],
        ws,
        who,
    )?;

    let mut q = tx.prepare("SELECT rowid,reader,note FROM dashboard_reader_state WHERE workspace_id=?")?;
    let rows = q
        .query_map([&f.workspace_id], |r| {
            Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?))
        })?
        .collect::<std::result::Result<Vec<_>, _>>()?;
    let ids = f.ids();
    for (row, reader, note) in rows {
        if reader.split_once(':').is_some_and(|(_, id)| ids.contains(&id)) {
            tx.execute("DELETE FROM dashboard_reader_state WHERE rowid=?", [row])?;
        } else if let Some(note) = who.text(&note) {
            tx.execute(
                "UPDATE dashboard_reader_state SET note=?,note_revision=note_revision+1 WHERE rowid=?",
                params![note, row],
            )?;
        }
    }
    Ok(())
}
