//! Separate programs and local models: FFmpeg (never linked, always a child process), the
//! system speech voice, and models fetched only when the owner agrees, with a pinned checksum and
//! a licence notice kept next to them.

use crate::store;
use chausar_kernel::rusqlite::{OptionalExtension, params};
use chausar_kernel::{Code, Ctx, Error, Kernel, Result};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Ffmpeg {
    pub path: String,
    pub probe: String,
    pub version: String,
    /// `lgpl`, `gpl` or `nonfree`, from how the build was configured.
    pub licence: String,
    /// Hardware H.264 encoder if there is one, such as `h264_videotoolbox`.
    pub hardware_h264: Option<String>,
    /// The H.264 encoder Chausar will use, hardware first.
    pub h264: Option<String>,
    pub encoders: Vec<String>,
}

static CACHE: Mutex<Option<HashMap<PathBuf, Ffmpeg>>> = Mutex::new(None);

/// Places to look, most specific first.
fn candidates(k: &Kernel) -> Vec<PathBuf> {
    let exe = if cfg!(windows) { "ffmpeg.exe" } else { "ffmpeg" };
    let mut out = Vec::new();
    if let Ok(Some(p)) = k.db().read(|c| {
        Ok(c.query_row("SELECT path FROM content_tools WHERE name='ffmpeg'", [], |r| r.get::<_, String>(0))
            .optional()?)
    }) {
        out.push(PathBuf::from(p));
    }
    if let Ok(p) = std::env::var("CHAUSAR_FFMPEG") {
        out.push(PathBuf::from(p));
    }
    if let Some(dir) = std::env::current_exe().ok().as_deref().and_then(Path::parent) {
        out.push(dir.join(exe));
    }
    out.push(k.home().root().join("tools/ffmpeg/bin").join(exe));
    if let Ok(dir) = std::env::var("CHAUSAR_TOOLS_DIR") {
        out.push(Path::new(&dir).join("ffmpeg/bin").join(exe));
    }
    if cfg!(debug_assertions) {
        // Development builds use the checkout's git-ignored tools folder (see tools-local/ffmpeg/SOURCE.txt).
        out.push(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tools-local/ffmpeg/bin").join(exe));
    }
    if let Some(path) = std::env::var_os("PATH") {
        out.extend(std::env::split_paths(&path).map(|d| d.join(exe)));
    }
    out
}

fn inspect(path: &Path) -> Option<Ffmpeg> {
    let run = |args: &[&str]| -> Option<String> {
        let args: Vec<String> = args.iter().map(|a| a.to_string()).collect();
        let o = crate::proc::output_blocking(&crate::helper::prepare(path, &args).ok()?, crate::proc::LOOK)?;
        o.status.success().then(|| String::from_utf8_lossy(&o.stdout).to_string())
    };
    let version_text = run(&["-hide_banner", "-version"])?;
    let version = version_text
        .lines()
        .next()
        .and_then(|l| l.split_whitespace().nth(2))
        .unwrap_or("unknown")
        .to_string();
    let config = version_text.lines().find(|l| l.starts_with("configuration:")).unwrap_or("");
    let licence = if config.contains("--enable-nonfree") {
        "nonfree"
    } else if config.contains("--enable-gpl") {
        "gpl"
    } else {
        "lgpl"
    };
    let enc_text = run(&["-hide_banner", "-encoders"]).unwrap_or_default();
    let encoders: Vec<String> = enc_text
        .lines()
        .filter_map(|l| {
            let mut w = l.split_whitespace();
            let flags = w.next()?;
            (flags.len() == 6 && !flags.contains('=')).then(|| w.next().map(str::to_string)).flatten()
        })
        .collect();
    let has = |e: &str| encoders.iter().any(|x| x == e);
    let hardware_h264 = ["h264_videotoolbox", "h264_nvenc", "h264_qsv", "h264_amf", "h264_mf", "h264_vaapi"]
        .into_iter()
        .find(|e| has(e))
        .map(str::to_string);
    let h264 = hardware_h264
        .clone()
        .or_else(|| ["libopenh264", "libx264"].into_iter().find(|e| has(e)).map(str::to_string));
    let probe = path.with_file_name(if cfg!(windows) { "ffprobe.exe" } else { "ffprobe" });
    Some(Ffmpeg {
        path: path.to_string_lossy().into(),
        probe: probe.to_string_lossy().into(),
        version,
        licence: licence.into(),
        hardware_h264,
        h264,
        encoders,
    })
}

/// The FFmpeg Chausar will run, or `None`.
pub fn find_ffmpeg(k: &Kernel) -> Option<Ffmpeg> {
    for p in candidates(k) {
        if !p.is_file() {
            continue;
        }
        if let Some(hit) = CACHE.lock().ok().and_then(|c| c.as_ref().and_then(|m| m.get(&p).cloned())) {
            return Some(hit);
        }
        if let Some(info) = inspect(&p) {
            if let Ok(mut c) = CACHE.lock() {
                c.get_or_insert_with(HashMap::new).insert(p.clone(), info.clone());
            }
            return Some(info);
        }
    }
    None
}

pub fn need_ffmpeg(k: &Kernel) -> Result<Ffmpeg> {
    find_ffmpeg(k).ok_or_else(|| {
        Error::missing("ffmpeg", "Video work needs FFmpeg, a free video program, and it is not on this computer.")
            .recovery("Install FFmpeg, or let Chausar fetch an LGPL build into its own tools folder from Content settings.")
    })
}

/// macOS ships a speech voice; elsewhere there is none we can rely on.
pub fn system_speech() -> Option<PathBuf> {
    let p = PathBuf::from("/usr/bin/say");
    (cfg!(target_os = "macos") && p.is_file()).then_some(p)
}

/// whisper.cpp's command line: one the owner put in Chausar's tools folder, the one that comes with the
/// app beside the engine (`scripts/whisper.sh`), the PATH, and where Homebrew puts it (a Mac app does
/// not get the shell's PATH).
pub fn whisper_cli(k: &Kernel) -> Option<PathBuf> {
    let exe = if cfg!(windows) { "whisper-cli.exe" } else { "whisper-cli" };
    let mut c = vec![k.home().root().join("tools/whisper").join(exe)];
    if let Some(dir) = std::env::current_exe().ok().as_deref().and_then(Path::parent) {
        c.push(dir.join(exe));
    }
    if let Some(path) = std::env::var_os("PATH") {
        c.extend(std::env::split_paths(&path).map(|d| d.join(exe)));
    }
    if cfg!(target_os = "macos") {
        c.extend(["/opt/homebrew/bin", "/usr/local/bin"].map(|d| Path::new(d).join(exe)));
    }
    c.into_iter().find(|p| p.is_file())
}

/// The base model cannot write Hindi. Tried on 17 December 2026 with spoken sentences: it writes Urdu
/// letters and gets most words wrong, and when told to use Devanagari it makes words up. Saying so is
/// better than words nobody said. `heard` is what it wrote, for when nobody named the language.
pub fn not_in_hindi(language: Option<&str>, heard: &str) -> Result<()> {
    let hindi = |c: &char| matches!(*c, '\u{0600}'..='\u{06FF}' | '\u{0900}'..='\u{097F}');
    let letters = heard.chars().filter(|c| c.is_alphabetic()).count();
    if language.is_some_and(|l| l.starts_with("hi")) || heard.chars().filter(hindi).count() * 3 > letters {
        return Err(Error::invalid("The speech model on this computer cannot write down Hindi.")
            .recovery("Say it in English or type it, or let a connected OpenAI account write it down."));
    }
    Ok(())
}

#[cfg(test)]
mod hindi_tests {
    use super::not_in_hindi;

    #[test]
    fn hindi_is_refused_named_or_heard_and_english_is_not() {
        assert!(not_in_hindi(Some("hi"), "").is_err());
        assert!(not_in_hindi(Some("hi-IN"), "").is_err());
        assert!(not_in_hindi(None, "پجلی حفتی ہم نے کتنا کم آیا").is_err());
        assert!(not_in_hindi(None, "पिछले हफ़्ते हमने कितना कमाया").is_err());
        assert!(not_in_hindi(Some("en"), "Send Meera Textiles the invoice.").is_ok());
        assert!(not_in_hindi(None, "").is_ok());
    }
}

/// Something Chausar may download for the owner. Only entries with a pinned checksum install.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Download {
    pub name: String,
    pub title: String,
    /// What it enables, in plain words.
    pub enables: String,
    pub url: String,
    /// The SHA-256 its publisher lists.
    pub sha256: Option<String>,
    /// The MD5 its publisher lists, for a publisher that lists nothing stronger. Finding another
    /// file with the same MD5 as a given one is still out of reach, so it does pin the copy.
    pub md5: Option<String>,
    /// Where the checksum was published.
    pub checksum_source: Option<String>,
    pub size_bytes: Option<u64>,
    pub licence: String,
    pub licence_url: String,
    /// Path inside the tools folder.
    pub install_as: String,
}

/// What Chausar knows how to fetch: models whose licences allow commercial use, pinned to the
/// checksum their publishers list. One without a published checksum is shown but never fetched.
pub fn catalogue() -> Vec<Download> {
    vec![
        Download {
            name: "model:u2netp".into(),
            title: "Background removal model (U²-Net small)".into(),
            enables: "Remove backgrounds from photos on this computer, with no per-image fee.".into(),
            url: "https://github.com/danielgatis/rembg/releases/download/v0.0.0/u2netp.onnx".into(),
            sha256: None,
            md5: Some("8e83ca70e441ab06c318d82300c84806".into()),
            checksum_source: Some("rembg/sessions/u2netp.py in github.com/danielgatis/rembg, the project that publishes this file".into()),
            size_bytes: Some(4_574_861),
            licence: "Apache-2.0".into(),
            licence_url: "https://github.com/xuebinqin/U-2-Net/blob/master/LICENSE".into(),
            install_as: "models/u2netp.onnx".into(),
        },
        Download {
            name: "model:whisper-base".into(),
            title: "Speech recognition model (Whisper base)".into(),
            enables: "Write captions from speech on this computer, with whisper.cpp installed.".into(),
            url: "https://huggingface.co/ggerganov/whisper.cpp/resolve/main/ggml-base.bin".into(),
            sha256: Some("60ed5bc3dd14eea856493d334349b405782ddcaf0028d4b5df4088345fba2efe".into()),
            md5: None,
            checksum_source: Some("huggingface.co/ggerganov/whisper.cpp, the file's published SHA-256".into()),
            size_bytes: Some(147_951_465),
            licence: "MIT".into(),
            licence_url: "https://github.com/openai/whisper/blob/main/LICENSE".into(),
            install_as: "models/ggml-base.bin".into(),
        },
    ]
}

/// The path of an installed model or tool, only when the file on disk still matches the checksum
/// pinned in the catalogue. Model loaders parse untrusted bytes, so nothing unpinned is ever loaded.
pub fn installed(k: &Kernel, name: &str) -> Result<Option<PathBuf>> {
    let Some(d) = catalogue().into_iter().find(|d| d.name == name).filter(Download::pinned) else {
        return Ok(None);
    };
    let p: Option<String> = k.db().read(|c| {
        Ok(c.query_row("SELECT path FROM content_tools WHERE name=?", [name], |r| r.get(0)).optional()?)
    })?;
    let Some(path) = p.map(PathBuf::from).filter(|p| p.is_file()) else { return Ok(None) };
    Ok(d.matches(&std::fs::read(&path)?).then_some(path))
}

impl Download {
    pub fn pinned(&self) -> bool {
        self.sha256.is_some() || self.md5.is_some()
    }
    /// Whether these bytes are the copy the publisher lists.
    pub fn matches(&self, bytes: &[u8]) -> bool {
        use md5::Digest as _;
        match (&self.sha256, &self.md5) {
            (Some(want), _) => &store::sha256(bytes) == want,
            (None, Some(want)) => &hex::encode(md5::Md5::digest(bytes)) == want,
            _ => false,
        }
    }
}

/// Fetch, verify and record one download. The caller has already checked the owner agreed.
pub async fn install(ctx: &Ctx, d: &Download) -> Result<PathBuf> {
    if !d.pinned() {
        return Err(Error::new(
            Code::Missing,
            format!("{} has no published checksum, so Chausar will not fetch it.", d.title),
        )
        .recovery("Wait for an update that pins one."));
    }
    let resp = reqwest::Client::new()
        .get(&d.url)
        .send()
        .await
        .map_err(|e| Error::unavailable("Could not reach the download.").detail(e))?;
    if !resp.status().is_success() {
        return Err(Error::unavailable(format!("The download answered {}.", resp.status())));
    }
    let bytes = resp.bytes().await.map_err(|e| Error::unavailable("The download stopped.").detail(e))?;
    if !d.matches(&bytes) {
        return Err(Error::new(
            Code::Denied,
            "The download did not match the checksum its publisher lists, so it was thrown away.",
        )
        .detail(format!("{} got sha256 {}", d.url, store::sha256(&bytes))));
    }
    add_file(ctx, d, &bytes, &d.url)
}

/// Record a tool or model from bytes the owner chose, with its licence notice.
pub fn add_file(ctx: &Ctx, d: &Download, bytes: &[u8], source: &str) -> Result<PathBuf> {
    if !d.pinned() {
        return Err(Error::new(
            Code::Missing,
            format!("{} has no published checksum, so Chausar will not load any copy of it.", d.title),
        )
        .recovery("Wait for an update that pins one."));
    }
    if !d.matches(bytes) {
        return Err(Error::new(Code::Denied, format!("That file is not the verified copy of {}.", d.title)));
    }
    let dir = store::tools_dir(&ctx.k)?;
    let path = dir.join(&d.install_as);
    std::fs::create_dir_all(path.parent().expect("tool dir"))?;
    std::fs::write(&path, bytes)?;
    std::fs::write(
        path.with_extension("LICENCE.txt"),
        format!(
            "{}\nLicence: {} ({})\nSource: {source}\nsha256: {}\n",
            d.title,
            d.licence,
            d.licence_url,
            store::sha256(bytes)
        ),
    )?;
    let p = path.to_string_lossy().to_string();
    ctx.write(|tx| {
        tx.execute(
            "INSERT OR REPLACE INTO content_tools(name,path,version,sha256,licence,source,agreed_by,installed_at) VALUES(?,?,?,?,?,?,?,?)",
            params![d.name, p, Option::<String>::None, store::sha256(bytes), d.licence, source, tx.actor(), tx.now],
        )?;
        Ok(())
    })?;
    Ok(path)
}

#[cfg(test)]
mod checksum_tests {
    use super::*;

    #[test]
    fn every_download_is_pinned_and_checked() {
        for d in catalogue() {
            assert!(d.pinned() && d.size_bytes.is_some() && d.checksum_source.is_some(), "{}", d.name);
            assert!(!d.matches(b"not the model"), "{}", d.name);
        }
        let mut d = catalogue().remove(0);
        d.sha256 = None;
        d.md5 = Some("d41d8cd98f00b204e9800998ecf8427e".into());
        assert!(d.matches(b""));
    }
}
