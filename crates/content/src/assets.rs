//! The asset library: import, kinds, tags, rights, provenance, usage, duplicates and collections.

use crate::rights::{self, Problem, Provenance, Rights, Use};
use crate::store;
use base64::Engine as _;
use chausar_kernel::rusqlite::{self, OptionalExtension, params};
use chausar_kernel::{
    Actor, ById, Code, Ctx, DONE, Done, Error, Kernel, Ms, NewEvent, NewJob, Op, Result, Setup, Tx, json_col,
    new_id,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

chausar_kernel::machine! {
    /// Whether an asset is in the library or put away.
    AssetMachine: "content_asset" on "content_assets";
    states AssetState { Active = "active" ("In the library."), Archived = "archived" ("Put away. Projects that use it still render.") }
    events AssetEvent { Archive = "archive", Restore = "restore" }
    Active: Archive => Archived;
    Archived: Restore => Active;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum AssetKind {
    Image,
    Video,
    Audio,
    Font,
    Document,
    Model3d,
    Other,
}
impl AssetKind {
    pub fn from_mime(mime: &str) -> AssetKind {
        match mime.split('/').next().unwrap_or("") {
            "image" => AssetKind::Image,
            "video" => AssetKind::Video,
            "audio" => AssetKind::Audio,
            "font" => AssetKind::Font,
            "model" => AssetKind::Model3d,
            _ if mime == "application/pdf" || mime.starts_with("text/") => AssetKind::Document,
            _ => AssetKind::Other,
        }
    }
}

/// What the analyser learned: thumbnail, waveform, perceptual hash, codecs.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default)]
pub struct AssetMeta {
    /// Hash of a small WebP preview in the content store.
    pub thumb: Option<String>,
    /// Loudness peaks, 0 to 255, evenly spread over the duration.
    pub waveform: Vec<u8>,
    /// 64-bit difference hash in hex, for finding near-duplicate images.
    pub phash: Option<String>,
    pub video_codec: Option<String>,
    pub audio_codec: Option<String>,
    pub fps: Option<String>,
    pub has_audio: Option<bool>,
    /// Set when analysis could not finish, in plain words.
    pub analysis_error: Option<String>,
    pub analysed: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Asset {
    pub id: String,
    pub kind: AssetKind,
    pub name: String,
    pub mime: String,
    pub size: i64,
    pub sha256: String,
    /// The workspace file it was imported from, if any.
    pub file_id: Option<String>,
    pub width: Option<i64>,
    pub height: Option<i64>,
    pub duration_ms: Option<i64>,
    pub tags: Vec<String>,
    pub rights: Rights,
    pub provenance: Provenance,
    pub meta: AssetMeta,
    pub state: AssetState,
    pub by: String,
    pub created_at: Ms,
    pub updated_at: Ms,
}
fn load(r: &rusqlite::Row) -> rusqlite::Result<Asset> {
    Ok(Asset {
        id: r.get("id")?,
        kind: chausar_kernel::enum_col(r, "kind")?,
        name: r.get("name")?,
        mime: r.get("mime")?,
        size: r.get("size")?,
        sha256: r.get("sha256")?,
        file_id: r.get("file_id")?,
        width: r.get("width")?,
        height: r.get("height")?,
        duration_ms: r.get("duration_ms")?,
        tags: json_col(r, "tags")?,
        rights: json_col(r, "rights")?,
        provenance: json_col(r, "provenance")?,
        meta: json_col(r, "meta")?,
        state: chausar_kernel::enum_col(r, "state")?,
        by: r.get("by")?,
        created_at: r.get("created_at")?,
        updated_at: r.get("updated_at")?,
    })
}
pub fn get(c: &rusqlite::Connection, ws: &str, id: &str) -> Result<Asset> {
    c.query_row("SELECT * FROM content_assets WHERE id=? AND workspace_id=?", params![id, ws], load)
        .optional()?
        .ok_or_else(|| Error::not_found("asset", id))
}
pub fn by_hash(c: &rusqlite::Connection, ws: &str, hash: &str) -> Result<Option<Asset>> {
    Ok(c.query_row(
        "SELECT * FROM content_assets WHERE workspace_id=? AND sha256=? ORDER BY created_at LIMIT 1",
        params![ws, hash],
        load,
    )
    .optional()?)
}

/// Bytes of an asset, from the content store.
pub fn bytes(ctx: &Ctx, id: &str) -> Result<(Asset, Vec<u8>)> {
    let ws = ctx.workspace()?;
    let a = ctx.read(|c| get(c, ws, id))?;
    let b = store::get(&ctx.k, &a.sha256)?;
    Ok((a, b))
}
pub fn path(ctx: &Ctx, id: &str) -> Result<(Asset, std::path::PathBuf)> {
    let ws = ctx.workspace()?;
    let a = ctx.read(|c| get(c, ws, id))?;
    let p = store::blob_path(&ctx.k, &a.sha256)?;
    Ok((a, p))
}

/// A new asset from bytes Chausar already holds or made.
#[derive(Debug, Clone, Default)]
pub struct NewAsset {
    pub name: String,
    pub mime: String,
    pub kind: Option<AssetKind>,
    pub tags: Vec<String>,
    pub rights: Rights,
    pub provenance: Provenance,
    pub file_id: Option<String>,
    pub width: Option<i64>,
    pub height: Option<i64>,
    pub duration_ms: Option<i64>,
    pub meta: AssetMeta,
}

/// Record stored bytes as an asset. The same bytes in the same workspace return the existing asset
/// (with `true`), so importing twice never makes a copy.
pub fn record(tx: &Tx, ws: &str, hash: &str, size: i64, a: NewAsset) -> Result<(Asset, bool)> {
    if let Some(old) = by_hash(tx, ws, hash)? {
        return Ok((old, true));
    }
    let id = new_id("ast");
    let kind = a.kind.unwrap_or_else(|| AssetKind::from_mime(&a.mime));
    let mut tags: Vec<String> = a.tags.iter().map(|t| clean_tag(t)).filter(|t| !t.is_empty()).collect();
    tags.sort();
    tags.dedup();
    tx.execute(
        "INSERT INTO content_assets(id,workspace_id,kind,name,mime,size,sha256,file_id,width,height,duration_ms,tags,rights,provenance,meta,state,by,created_at,updated_at)
         VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,'active',?16,?17,?17)",
        params![
            id, ws, chausar_kernel::enum_str(&kind)?, a.name, a.mime, size, hash, a.file_id, a.width, a.height,
            a.duration_ms, serde_json::to_string(&tags)?, serde_json::to_string(&a.rights)?,
            serde_json::to_string(&a.provenance)?, serde_json::to_string(&a.meta)?, tx.actor(), tx.now
        ],
    )?;
    tx.emit(NewEvent::new(ws, "content", "asset_created", &id, json!({"kind": kind, "name": a.name})))?;
    if matches!(kind, AssetKind::Video | AssetKind::Audio | AssetKind::Image) && !a.meta.analysed {
        tx.enqueue(
            NewJob::new(ws, ANALYSE_JOB, json!({"asset_id": id})).dedupe(format!("content-analyse:{id}")),
        )?;
    }
    Ok((get(tx, ws, &id)?, false))
}
pub const ANALYSE_JOB: &str = "content.analyse";

/// The asset once its file has been looked at. Its length is read by a job right after it comes in, and a question asked
/// before that job is done would be answered with a yes to other facts than the ones it was put with. Waits a few
/// seconds at most: a file nobody can read stays without a length, and the question says so.
pub async fn looked_at(c: &chausar_kernel::Ctx, ws: &str, id: &str) -> Result<Asset> {
    for _ in 0..80 {
        let a = c.read(|db| get(db, ws, id))?;
        if a.meta.analysed
            || a.duration_ms.is_some()
            || !matches!(a.kind, AssetKind::Audio | AssetKind::Video)
        {
            return Ok(a);
        }
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    }
    c.read(|db| get(db, ws, id))
}

fn clean_tag(t: &str) -> String {
    t.trim().to_lowercase().split_whitespace().collect::<Vec<_>>().join(" ")
}

pub fn guess_mime(name: &str, bytes: &[u8]) -> String {
    let ext = name.rsplit('.').next().unwrap_or("").to_ascii_lowercase();
    let by_magic = match bytes {
        [0x89, b'P', b'N', b'G', ..] => Some("image/png"),
        [0xFF, 0xD8, 0xFF, ..] => Some("image/jpeg"),
        [b'R', b'I', b'F', b'F', _, _, _, _, b'W', b'E', b'B', b'P', ..] => Some("image/webp"),
        [b'R', b'I', b'F', b'F', _, _, _, _, b'W', b'A', b'V', b'E', ..] => Some("audio/wav"),
        [b'G', b'I', b'F', ..] => Some("image/gif"),
        [b'%', b'P', b'D', b'F', ..] => Some("application/pdf"),
        [b'I', b'D', b'3', ..] => Some("audio/mpeg"),
        [b'F', b'O', b'R', b'M', _, _, _, _, b'A', b'I', b'F', ..] => Some("audio/aiff"),
        [0x1A, 0x45, 0xDF, 0xA3, ..] => Some(if ext == "webm" { "video/webm" } else { "video/x-matroska" }),
        [_, _, _, _, b'f', b't', b'y', b'p', b'M', b'4', b'A', ..] => Some("audio/mp4"),
        [_, _, _, _, b'f', b't', b'y', b'p', ..] => {
            Some(if ext == "mov" { "video/quicktime" } else { "video/mp4" })
        }
        _ => None,
    };
    by_magic.map(str::to_string).unwrap_or_else(|| {
        match ext.as_str() {
            "ttf" => "font/ttf",
            "otf" => "font/otf",
            "ttc" => "font/collection",
            "woff2" => "font/woff2",
            "svg" => "image/svg+xml",
            "mp3" => "audio/mpeg",
            "m4a" => "audio/mp4",
            "srt" => "application/x-subrip",
            "vtt" => "text/vtt",
            "glb" => "model/gltf-binary",
            "gltf" => "model/gltf+json",
            "txt" => "text/plain",
            "json" => "application/json",
            _ => "application/octet-stream",
        }
        .to_string()
    })
}

// ---------- operations ----------

#[derive(Debug, Clone, Default, Deserialize, Serialize, JsonSchema)]
#[serde(default)]
pub struct AssetsQuery {
    pub kind: Option<AssetKind>,
    /// Assets carrying every one of these tags.
    pub tags: Vec<String>,
    /// Words in the name or tags.
    pub search: Option<String>,
    pub collection_id: Option<String>,
    /// Only media made by an AI provider or local model.
    pub generated: Option<bool>,
    pub include_archived: bool,
    pub limit: Option<u32>,
    pub offset: Option<u32>,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct AssetList {
    pub assets: Vec<Asset>,
    pub total: i64,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize, JsonSchema)]
#[serde(default)]
pub struct AssetImport {
    /// A file in the workspace's Files folder, by id.
    pub file_id: Option<String>,
    /// A file in the workspace's Files folder, by path.
    pub file_path: Option<String>,
    /// An absolute path on this computer. Only the owner, at a screen, may import from anywhere.
    pub local_path: Option<String>,
    /// The bytes themselves, base64 encoded (for uploads and small files).
    pub base64: Option<String>,
    pub name: Option<String>,
    pub kind: Option<AssetKind>,
    pub tags: Vec<String>,
    pub rights: Option<Rights>,
    /// Mark media that is already generated or virtually staged.
    pub provenance: Option<Provenance>,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Imported {
    pub asset: Asset,
    /// The same bytes were already in the library; this is that asset.
    pub duplicate: bool,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize, JsonSchema)]
#[serde(default)]
pub struct AssetUpdate {
    pub id: String,
    pub name: Option<String>,
    /// Replace all tags.
    pub tags: Option<Vec<String>>,
    pub add_tags: Vec<String>,
    pub remove_tags: Vec<String>,
    /// Replace the rights record.
    pub rights: Option<Rights>,
    /// Record that the picture was virtually staged (furniture, decor or views added).
    pub virtually_staged: Option<bool>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct AssetDetail {
    pub asset: Asset,
    /// Projects that use it.
    pub used_in: Vec<UsedIn>,
    /// Other assets that look the same.
    pub similar: Vec<String>,
    pub collections: Vec<String>,
    /// What stops it being used publicly, per use.
    pub problems: Vec<Problem>,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct UsedIn {
    pub project_id: String,
    pub title: String,
    pub kind: String,
}

#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
pub struct RightsCheck {
    pub asset_ids: Vec<String>,
    #[serde(rename = "use")]
    pub use_: Use,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct DuplicateGroup {
    /// `exact` (same bytes) or `similar` (looks the same).
    pub kind: String,
    pub asset_ids: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Collection {
    pub id: String,
    pub name: String,
    pub description: Option<String>,
    pub asset_ids: Vec<String>,
    pub updated_at: Ms,
}
#[derive(Debug, Clone, Default, Deserialize, Serialize, JsonSchema)]
#[serde(default)]
pub struct CollectionSave {
    pub id: Option<String>,
    pub name: String,
    pub description: Option<String>,
    /// Replace the members, in this order.
    pub asset_ids: Option<Vec<String>>,
    pub add: Vec<String>,
    pub remove: Vec<String>,
}

fn list(c: &rusqlite::Connection, ws: &str, q: &AssetsQuery) -> Result<AssetList> {
    let mut sql = String::from("FROM content_assets a WHERE a.workspace_id=?1");
    let mut args: Vec<Value> = vec![json!(ws)];
    let arg = |v: Value, args: &mut Vec<Value>| {
        args.push(v);
        format!("?{}", args.len())
    };
    if !q.include_archived {
        sql += " AND a.state='active'";
    }
    if let Some(k) = q.kind {
        let p = arg(json!(chausar_kernel::enum_str(&k)?), &mut args);
        sql += &format!(" AND a.kind={p}");
    }
    for t in &q.tags {
        let p = arg(json!(clean_tag(t)), &mut args);
        sql += &format!(" AND EXISTS (SELECT 1 FROM json_each(a.tags) WHERE value={p})");
    }
    if let Some(s) = q.search.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        let p = arg(json!(format!("%{}%", s.to_lowercase())), &mut args);
        sql += &format!(" AND (lower(a.name) LIKE {p} OR lower(a.tags) LIKE {p})");
    }
    if let Some(cid) = &q.collection_id {
        let p = arg(json!(cid), &mut args);
        sql +=
            &format!(" AND a.id IN (SELECT asset_id FROM content_collection_items WHERE collection_id={p})");
    }
    if let Some(g) = q.generated {
        sql += if g {
            " AND json_extract(a.provenance,'$.origin')='generated'"
        } else {
            " AND json_extract(a.provenance,'$.origin')<>'generated'"
        };
    }
    let params: Vec<rusqlite::types::Value> = args
        .iter()
        .map(|v| match v {
            Value::String(s) => rusqlite::types::Value::Text(s.clone()),
            other => rusqlite::types::Value::Text(other.to_string()),
        })
        .collect();
    let total: i64 =
        c.query_row(&format!("SELECT count(*) {sql}"), rusqlite::params_from_iter(params.iter()), |r| {
            r.get(0)
        })?;
    let page = format!(
        "SELECT a.* {sql} ORDER BY a.created_at DESC, a.id DESC LIMIT {} OFFSET {}",
        q.limit.unwrap_or(100).min(500),
        q.offset.unwrap_or(0)
    );
    let mut st = c.prepare(&page)?;
    let assets =
        st.query_map(rusqlite::params_from_iter(params.iter()), load)?.collect::<rusqlite::Result<_>>()?;
    Ok(AssetList { assets, total })
}

/// Read an import's bytes from wherever it points.
async fn source_bytes(ctx: &Ctx, i: &AssetImport) -> Result<(Vec<u8>, String, Option<String>)> {
    if let Some(b) = &i.base64 {
        let bytes = base64::engine::general_purpose::STANDARD
            .decode(b.trim())
            .map_err(|_| Error::invalid("That upload is not valid base64."))?;
        return Ok((bytes, i.name.clone().unwrap_or_else(|| "Upload".into()), None));
    }
    if let Some(p) = &i.local_path {
        if ctx.actor != Actor::Owner {
            return Err(Error::new(Code::Denied, "Only you can import from anywhere on this computer.")
                .recovery("Put the file in the workspace's Files folder and import it by path."));
        }
        let path = std::path::Path::new(p);
        let bytes = tokio::fs::read(path).await?;
        let name = path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| p.clone());
        return Ok((bytes, i.name.clone().unwrap_or(name), None));
    }
    if i.file_id.is_some() || i.file_path.is_some() {
        let input = match (&i.file_id, &i.file_path) {
            (Some(id), _) => json!({"id": id, "encoding": "base64"}),
            (None, Some(p)) => json!({"path": p, "encoding": "base64"}),
            _ => unreachable_input()?,
        };
        let out = ctx.call("files.read", input).await.map_err(|e| {
            if e.code == Code::NotFound && e.message.contains("no tool") {
                Error::missing("files", "The files area is not available in this engine.")
            } else {
                e
            }
        })?;
        return file_bytes(&out, i);
    }
    Err(Error::invalid("Say what to import: a file, a path or the bytes."))
}
fn unreachable_input<T>() -> Result<T> {
    Err(Error::invalid("Say what to import: a file, a path or the bytes."))
}
/// A preview picture, small enough to send inline.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Thumbnail {
    pub mime: String,
    pub base64: String,
}

/// Accept what `files.read` returns: `{file: {...}, base64}` or `{base64, name, id}`.
fn file_bytes(out: &Value, i: &AssetImport) -> Result<(Vec<u8>, String, Option<String>)> {
    let b64 = out
        .get("base64")
        .or_else(|| out.pointer("/file/base64"))
        .and_then(Value::as_str)
        .ok_or_else(|| Error::internal("files.read did not return bytes"))?;
    let bytes = base64::engine::general_purpose::STANDARD.decode(b64).map_err(Error::internal)?;
    let file = out.get("file").unwrap_or(out);
    let name = i
        .name
        .clone()
        .or_else(|| file.get("name").and_then(Value::as_str).map(str::to_string))
        .unwrap_or_else(|| "File".into());
    let id = file.get("id").and_then(Value::as_str).map(str::to_string).or(i.file_id.clone());
    Ok((bytes, name, id))
}

pub async fn import(ctx: &Ctx, i: AssetImport) -> Result<Imported> {
    let ws = ctx.workspace()?.to_string();
    let (bytes, name, file_id) = source_bytes(ctx, &i).await?;
    if bytes.is_empty() {
        return Err(Error::invalid("That file is empty."));
    }
    let mime = guess_mime(&name, &bytes);
    let (mut width, mut height) = (None, None);
    let mut meta = AssetMeta::default();
    if mime.starts_with("image/") && mime != "image/svg+xml" {
        let probe = crate::media::image_facts(&ctx.k, &bytes);
        if let Ok(f) = probe {
            width = Some(f.width as i64);
            height = Some(f.height as i64);
            meta.thumb = Some(f.thumb);
            meta.phash = Some(f.phash);
            meta.analysed = true;
        }
    }
    let hash = store::put(&ctx.k, &bytes)?;
    let (asset, duplicate) = ctx.write(|tx| {
        record(
            tx,
            &ws,
            &hash,
            bytes.len() as i64,
            NewAsset {
                name,
                mime,
                kind: i.kind,
                tags: i.tags.clone(),
                rights: i.rights.clone().unwrap_or_default(),
                provenance: i.provenance.clone().unwrap_or_default(),
                file_id,
                width,
                height,
                meta,
                ..Default::default()
            },
        )
    })?;
    Ok(Imported { asset, duplicate })
}

fn detail(c: &rusqlite::Connection, ws: &str, id: &str, now: Ms) -> Result<AssetDetail> {
    let asset = get(c, ws, id)?;
    let mut st = c.prepare_cached(
        "SELECT p.id, p.title, p.kind FROM content_usage u JOIN content_projects p ON p.id=u.project_id WHERE u.asset_id=? ORDER BY p.updated_at DESC",
    )?;
    let used_in = st
        .query_map([id], |r| Ok(UsedIn { project_id: r.get(0)?, title: r.get(1)?, kind: r.get(2)? }))?
        .collect::<rusqlite::Result<_>>()?;
    let mut st = c.prepare_cached(
        "SELECT c.name FROM content_collection_items i JOIN content_collections c ON c.id=i.collection_id WHERE i.asset_id=?",
    )?;
    let collections = st.query_map([id], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?;
    let similar = match &asset.meta.phash {
        Some(h) => similar_to(c, ws, id, h)?,
        None => vec![],
    };
    let mut problems = Vec::new();
    for u in [Use::Social, Use::Ads, Use::Web, Use::Print] {
        for p in rights::check(id, &asset.rights, &asset.provenance, u, now) {
            if !problems.iter().any(|x: &Problem| x.message == p.message) {
                problems.push(p);
            }
        }
    }
    Ok(AssetDetail { asset, used_in, similar, collections, problems })
}

fn hamming(a: &str, b: &str) -> u32 {
    match (u64::from_str_radix(a, 16), u64::from_str_radix(b, 16)) {
        (Ok(x), Ok(y)) => (x ^ y).count_ones(),
        _ => 64,
    }
}
fn similar_to(c: &rusqlite::Connection, ws: &str, id: &str, hash: &str) -> Result<Vec<String>> {
    let mut st = c.prepare_cached(
        "SELECT id, json_extract(meta,'$.phash') FROM content_assets WHERE workspace_id=? AND id<>? AND state='active' AND json_extract(meta,'$.phash') IS NOT NULL",
    )?;
    let rows: Vec<(String, String)> =
        st.query_map(params![ws, id], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<rusqlite::Result<_>>()?;
    Ok(rows.into_iter().filter(|(_, h)| hamming(h, hash) <= 5).map(|(i, _)| i).collect())
}

fn duplicates(c: &rusqlite::Connection, ws: &str) -> Result<Vec<DuplicateGroup>> {
    let mut st = c.prepare_cached(
        "SELECT id, json_extract(meta,'$.phash') FROM content_assets WHERE workspace_id=? AND state='active' AND json_extract(meta,'$.phash') IS NOT NULL ORDER BY created_at",
    )?;
    let rows: Vec<(String, String)> =
        st.query_map([ws], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<rusqlite::Result<_>>()?;
    let mut seen = std::collections::HashSet::new();
    let mut out = Vec::new();
    for (i, (id, h)) in rows.iter().enumerate() {
        if seen.contains(id) {
            continue;
        }
        let group: Vec<String> = std::iter::once(id.clone())
            .chain(
                rows[i + 1..]
                    .iter()
                    .filter(|(o, oh)| !seen.contains(o) && hamming(h, oh) <= 5)
                    .map(|(o, _)| o.clone()),
            )
            .collect();
        if group.len() > 1 {
            seen.extend(group.iter().cloned());
            out.push(DuplicateGroup { kind: "similar".into(), asset_ids: group });
        }
    }
    Ok(out)
}

fn load_collection(c: &rusqlite::Connection, ws: &str, id: &str) -> Result<Collection> {
    let (name, description, updated_at) = c
        .query_row(
            "SELECT name, description, updated_at FROM content_collections WHERE id=? AND workspace_id=?",
            params![id, ws],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .optional()?
        .ok_or_else(|| Error::not_found("collection", id))?;
    let mut st = c.prepare_cached(
        "SELECT asset_id FROM content_collection_items WHERE collection_id=? ORDER BY position",
    )?;
    let asset_ids = st.query_map([id], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?;
    Ok(Collection { id: id.into(), name, description, asset_ids, updated_at })
}

fn save_collection(tx: &Tx, ws: &str, i: CollectionSave) -> Result<Collection> {
    let id = match &i.id {
        Some(id) => {
            load_collection(tx, ws, id)?;
            tx.execute(
                "UPDATE content_collections SET name=?, description=coalesce(?,description), updated_at=? WHERE id=?",
                params![i.name.trim(), i.description, tx.now, id],
            )?;
            id.clone()
        }
        None => {
            if i.name.trim().is_empty() {
                return Err(Error::invalid("Give the collection a name."));
            }
            let id = new_id("col");
            tx.execute(
                "INSERT INTO content_collections(id,workspace_id,name,description,created_at,updated_at) VALUES(?,?,?,?,?,?)",
                params![id, ws, i.name.trim(), i.description, tx.now, tx.now],
            )?;
            id
        }
    };
    for a in i.asset_ids.iter().flatten().chain(&i.add) {
        get(tx, ws, a)?;
    }
    if let Some(ids) = &i.asset_ids {
        tx.execute("DELETE FROM content_collection_items WHERE collection_id=?", [&id])?;
        for (n, a) in ids.iter().enumerate() {
            tx.execute(
                "INSERT OR IGNORE INTO content_collection_items VALUES(?,?,?)",
                params![id, a, n as i64],
            )?;
        }
    }
    for a in &i.add {
        tx.execute(
            "INSERT OR IGNORE INTO content_collection_items VALUES(?1,?2,(SELECT coalesce(max(position),-1)+1 FROM content_collection_items WHERE collection_id=?1))",
            params![id, a],
        )?;
    }
    for a in &i.remove {
        tx.execute(
            "DELETE FROM content_collection_items WHERE collection_id=? AND asset_id=?",
            params![id, a],
        )?;
    }
    tx.emit(NewEvent::new(ws, "content", "collection_saved", &id, json!({})))?;
    load_collection(tx, ws, &id)
}

pub fn register(s: &mut Setup) {
    s.machine::<AssetMachine>();
    let o = &mut s.ops;
    o.add(
        Op::read("content.assets", "List assets").describe(
            "List the media library: images, video, audio, fonts and documents, newest first. Filter by kind, tags, words, collection or whether it was generated.",
        ),
        |c: Ctx, q: AssetsQuery| async move {
            let ws = c.workspace()?.to_string();
            c.read(|db| list(db, &ws, &q))
        },
    );
    o.add(
        Op::write("content.asset_import", "Import an asset").describe(
            "Add media to the library from a workspace file (file_id or file_path) or base64 bytes. Importing the same bytes again returns the existing asset. Record rights (owner, licence, who appears and their consent, allowed uses) so exports can be checked.",
        ),
        |c: Ctx, i: AssetImport| async move { import(&c, i).await },
    );
    o.add(
        Op::read("content.asset_get", "Look at an asset").describe(
            "One asset with where it is used, similar-looking assets, its collections and anything in its rights that stops public use.",
        ),
        |c: Ctx, i: ById| async move {
            let ws = c.workspace()?.to_string();
            let now = c.k.now();
            c.read(|db| detail(db, &ws, &i.id, now))
        },
    );
    o.add(
        Op::read("content.thumbnail", "Show an asset's preview picture")
            .describe("A small WebP preview, at most 320 pixels on its longer side, base64 encoded. Missing until the asset has been looked at."),
        |c: Ctx, i: ById| async move {
            let ws = c.workspace()?.to_string();
            let a = c.read(|db| get(db, &ws, &i.id))?;
            let hash = a.meta.thumb.ok_or_else(|| Error::missing("thumbnail", "This asset has no preview yet.").recovery("Wait for it to be looked at, or run content.analyse."))?;
            let bytes = crate::store::get(&c.k, &hash)?;
            Ok(Thumbnail { mime: "image/webp".into(), base64: base64::engine::general_purpose::STANDARD.encode(bytes) })
        },
    );
    o.add(
        Op::write("content.asset_update", "Change an asset's details")
            .describe("Rename, tag, or record rights and consent for an asset. Provenance cannot be edited, except to record virtual staging."),
        |c: Ctx, i: AssetUpdate| async move {
            let ws = c.workspace()?.to_string();
            c.write(|tx| {
                let mut a = get(tx, &ws, &i.id)?;
                if let Some(n) = i.name.as_deref().map(str::trim).filter(|n| !n.is_empty()) {
                    a.name = n.into();
                }
                if let Some(t) = &i.tags {
                    a.tags = t.clone();
                }
                a.tags.extend(i.add_tags.iter().cloned());
                let remove: Vec<String> = i.remove_tags.iter().map(|t| clean_tag(t)).collect();
                a.tags = a.tags.iter().map(|t| clean_tag(t)).filter(|t| !t.is_empty() && !remove.contains(t)).collect();
                a.tags.sort();
                a.tags.dedup();
                if let Some(r) = &i.rights {
                    a.rights = r.clone();
                }
                if let Some(v) = i.virtually_staged {
                    a.provenance.virtually_staged = v;
                }
                tx.execute(
                    "UPDATE content_assets SET name=?, tags=?, rights=?, provenance=?, updated_at=? WHERE id=?",
                    params![a.name, serde_json::to_string(&a.tags)?, serde_json::to_string(&a.rights)?, serde_json::to_string(&a.provenance)?, tx.now, a.id],
                )?;
                tx.emit(NewEvent::new(&ws, "content", "asset_updated", &a.id, json!({})))?;
                get(tx, &ws, &a.id)
            })
        },
    );
    o.add(Op::write("content.asset_archive", "Put an asset away"), |c: Ctx, i: ById| async move {
        let ws = c.workspace()?.to_string();
        c.write(|tx| {
            get(tx, &ws, &i.id)?;
            tx.advance::<AssetMachine>(&i.id, AssetEvent::Archive, None)?;
            Ok::<Done, Error>(DONE)
        })
    });
    o.add(Op::write("content.asset_restore", "Bring an asset back"), |c: Ctx, i: ById| async move {
        let ws = c.workspace()?.to_string();
        c.write(|tx| {
            get(tx, &ws, &i.id)?;
            tx.advance::<AssetMachine>(&i.id, AssetEvent::Restore, None)?;
            Ok::<Done, Error>(DONE)
        })
    });
    o.add(
        Op::read("content.rights_check", "Check rights for a use").describe(
            "Before publishing, check whether these assets may be used for social, ads, web, print, broadcast or internal use. Returns every problem in plain words; blocking ones stop exports.",
        ),
        |c: Ctx, i: RightsCheck| async move {
            let ws = c.workspace()?.to_string();
            let now = c.k.now();
            c.read(|db| {
                let mut out = Vec::new();
                for id in &i.asset_ids {
                    let a = get(db, &ws, id)?;
                    out.extend(rights::check(id, &a.rights, &a.provenance, i.use_, now));
                }
                Ok(out)
            })
        },
    );
    o.add(
        Op::read("content.duplicates", "Find duplicate assets")
            .describe("Groups of images that look the same. Identical bytes are never stored twice, so these are re-saves, resizes and near copies."),
        |c: Ctx, _: chausar_kernel::Empty| async move {
            let ws = c.workspace()?.to_string();
            c.read(|db| duplicates(db, &ws))
        },
    );
    o.add(
        Op::read("content.collections", "List collections"),
        |c: Ctx, _: chausar_kernel::Empty| async move {
            let ws = c.workspace()?.to_string();
            c.read(|db| {
                let ids: Vec<String> = db
                    .prepare_cached(
                        "SELECT id FROM content_collections WHERE workspace_id=? ORDER BY updated_at DESC",
                    )?
                    .query_map([&ws], |r| r.get(0))?
                    .collect::<rusqlite::Result<_>>()?;
                ids.iter().map(|id| load_collection(db, &ws, id)).collect::<Result<Vec<_>>>()
            })
        },
    );
    o.add(
        Op::write("content.collection_save", "Save a collection")
            .describe("Create or change a named group of assets, such as a shoot or a property."),
        |c: Ctx, i: CollectionSave| async move {
            let ws = c.workspace()?.to_string();
            c.write(|tx| save_collection(tx, &ws, i))
        },
    );
}

/// Rebuild the usage rows for a project from every asset id its body mentions.
pub fn record_usage(tx: &Tx, ws: &str, project_id: &str, body: &Value) -> Result<()> {
    let mut ids = std::collections::BTreeSet::new();
    collect_asset_ids(body, &mut ids);
    tx.execute("DELETE FROM content_usage WHERE project_id=?", [project_id])?;
    for id in ids {
        let exists: bool = tx
            .query_row("SELECT 1 FROM content_assets WHERE id=? AND workspace_id=?", params![id, ws], |_| {
                Ok(true)
            })
            .optional()?
            .unwrap_or(false);
        if exists {
            tx.execute(
                "INSERT OR IGNORE INTO content_usage VALUES(?,?,?,?)",
                params![id, project_id, ws, tx.now],
            )?;
        }
    }
    Ok(())
}
fn collect_asset_ids(v: &Value, out: &mut std::collections::BTreeSet<String>) {
    match v {
        Value::String(s) if s.starts_with("ast_") => {
            out.insert(s.clone());
        }
        Value::Array(a) => a.iter().for_each(|x| collect_asset_ids(x, out)),
        Value::Object(m) => m.values().for_each(|x| collect_asset_ids(x, out)),
        _ => {}
    }
}

/// Save bytes Chausar made (a render, a generation) as an asset.
pub fn save_made(k: &Kernel, ws: &str, actor: &str, bytes: &[u8], a: NewAsset) -> Result<Asset> {
    let hash = store::put(k, bytes)?;
    k.db().write_as(actor, |tx| Ok(record(tx, ws, &hash, bytes.len() as i64, a)?.0))
}
