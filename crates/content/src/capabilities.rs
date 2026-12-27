//! What Content can do right now on this computer, and the local tools and models behind it.

use crate::generation as provider_gen;
use crate::tools::{self, Download};
use chausar_kernel::{Code, Ctx, Effect, Error, Op, Result, Setup};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Capability {
    pub id: String,
    pub title: String,
    pub ready: bool,
    /// What is missing, and how to get it, when not ready.
    pub missing: Option<String>,
    /// The op that fixes it, such as `connections.start` or `content.tool_install`.
    pub fix_op: Option<String>,
    pub fix_input: Option<serde_json::Value>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Capabilities {
    pub items: Vec<Capability>,
    pub ffmpeg: Option<tools::Ffmpeg>,
}

fn cap(
    id: &str,
    title: &str,
    ready: bool,
    missing: &str,
    fix: Option<(&str, serde_json::Value)>,
) -> Capability {
    Capability {
        id: id.into(),
        title: title.into(),
        ready,
        missing: (!ready).then(|| missing.to_string()),
        fix_op: if ready { None } else { fix.as_ref().map(|f| f.0.to_string()) },
        fix_input: if ready { None } else { fix.map(|f| f.1) },
    }
}

pub fn list(c: &Ctx) -> Result<Capabilities> {
    let ws = c.workspace()?.to_string();
    let ff = tools::find_ffmpeg(&c.k);
    let model = |n: &str| tools::installed(&c.k, n).ok().flatten().is_some();
    let mut items = vec![
        cap("image_edit", "Edit pictures and designs, export PNG, JPEG, WebP and PDF", true, "", None),
        cap(
            "video",
            "Edit and export videos",
            ff.is_some(),
            "Video needs FFmpeg. Install an LGPL build of FFmpeg and Chausar finds it on the PATH, or set CHAUSAR_FFMPEG.",
            None,
        ),
        cap(
            "remove_background",
            "Remove backgrounds on this computer",
            model("model:u2netp"),
            "Needs the background removal model on this computer: a 4.6 MB download, Apache 2.0 licence.",
            Some(("content.tool_install", serde_json::json!({"name": "model:u2netp", "agree": false}))),
        ),
        cap(
            "captions_local",
            "Write captions from speech on this computer",
            tools::whisper_cli(&c.k).is_some() && model("model:whisper-base"),
            "Needs whisper.cpp and its speech model on this computer: a 148 MB download, MIT licence.",
            Some(("content.tool_install", serde_json::json!({"name": "model:whisper-base", "agree": false}))),
        ),
    ];
    for p in provider_gen::providers() {
        let ready = provider_gen::connected(&c.k, &ws, &p);
        items.push(cap(
            &format!("generate:{}", p.id),
            &format!("{}: {}", p.title, p.enables),
            ready,
            &format!("Connect {} to use it. {}", p.title, p.cost_note),
            p.connector.map(|k| ("connections.start", serde_json::json!({"connector": k}))),
        ));
    }
    Ok(Capabilities { items, ffmpeg: ff })
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct ToolState {
    #[serde(flatten)]
    pub download: Download,
    pub installed: bool,
    /// Whether Chausar can fetch it (a checksum is pinned).
    pub installable: bool,
}

#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
pub struct ToolInstall {
    pub name: String,
    /// The owner read the size, source and licence and agrees to the download.
    pub agree: bool,
}

#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
pub struct ToolAddFile {
    pub name: String,
    /// A file on this computer the owner trusts.
    pub path: String,
}

fn download(name: &str) -> Result<Download> {
    tools::catalogue()
        .into_iter()
        .find(|d| d.name == name)
        .ok_or_else(|| Error::invalid(format!("Chausar does not know a tool called \"{name}\".")))
}

pub fn register(s: &mut Setup) {
    let o = &mut s.ops;
    o.add(
        Op::read("content.capabilities", "What Content can do here").describe(
            "Each kind of work, whether it is ready on this computer, and the step that makes it ready.",
        ),
        |c: Ctx, _: chausar_kernel::Empty| async move { list(&c) },
    );
    o.add(Op::read("content.tools", "List local tools and models").describe("Models and tools Content can use on this computer, with their licence, source and whether they are installed."), |c: Ctx, _: chausar_kernel::Empty| async move {
        Result::Ok(
            tools::catalogue()
                .into_iter()
                .map(|d| ToolState { installed: tools::installed(&c.k, &d.name).ok().flatten().is_some(), installable: d.pinned(), download: d })
                .collect::<Vec<_>>(),
        )
    });
    o.add(
        Op::new(Effect::Fetch, "content.tool_install", "Download a model or tool").describe("Fetch a model or tool after the owner agrees, check its checksum and keep its licence notice next to it.").ui_only().timeout(900),
        |c: Ctx, i: ToolInstall| async move {
            if !i.agree {
                return Err(Error::new(Code::InvalidInput, "Nothing was downloaded.").recovery("Read the size, source and licence, then agree to download it."));
            }
            let d = download(&i.name)?;
            let path = tools::install(&c, &d).await?;
            Ok(path.to_string_lossy().to_string())
        },
    );
    o.add(
        Op::write("content.tool_add_file", "Add a model or tool from a file").describe("Use a copy of a model or tool the owner already has. Chausar copies it into its tools folder with its licence notice.").ui_only(),
        |c: Ctx, i: ToolAddFile| async move {
            let d = download(&i.name)?;
            let bytes = std::fs::read(&i.path).map_err(|e| Error::invalid(format!("Could not read {}.", i.path)).detail(e))?;
            Ok(tools::add_file(&c, &d, &bytes, &format!("file chosen by the owner: {}", i.path))?.to_string_lossy().to_string())
        },
    );
}
