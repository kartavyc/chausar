//! Render a pinned PDF to pixels in a short-lived helper. The child receives only the PDF bytes
//! on stdin and returns only a page count and PNG. It never receives workspace paths or secrets.

use chausar_kernel::Result;
use sha2::{Digest, Sha256};
use std::{path::Path, time::Duration};
use tokio::io::AsyncReadExt;

const INPUT_MAX: u64 = 24 * 1024 * 1024;
static RENDERER: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(1);

pub fn available() -> bool {
    cfg!(target_os = "macos")
        && Path::new("/usr/bin/sandbox-exec").is_file()
        && Path::new("/usr/bin/osascript").is_file()
}

/// Render an already bounded IMAP part without writing it to a workspace or
/// handing a document URL to a webview. Share the renderer limit with files.
pub async fn mail_page(bytes: &[u8], page: u32) -> Option<(u32, String)> {
    if !available() || page == 0 || bytes.len() as u64 > INPUT_MAX || !bytes.starts_with(b"%PDF-") {
        return None;
    }
    let _slot = tokio::time::timeout(Duration::from_secs(1), RENDERER.acquire()).await.ok()?.ok()?;
    rasterize(bytes, page).await
}

pub async fn render(path: &Path, page: u32) -> Result<Option<(u32, String)>> {
    if !available() || page == 0 {
        return Ok(None);
    }
    let Ok(Ok(_slot)) = tokio::time::timeout(Duration::from_secs(1), RENDERER.acquire()).await else {
        return Ok(None);
    };
    let src = tokio::fs::File::open(path).await?;
    let size = src.metadata().await?.len();
    if size > INPUT_MAX {
        return Ok(None);
    }
    let mut bytes = Vec::with_capacity(size as usize);
    src.take(INPUT_MAX + 1).read_to_end(&mut bytes).await?;
    if bytes.len() as u64 > INPUT_MAX || !bytes.starts_with(b"%PDF-") {
        return Ok(None);
    }
    if path.file_name().and_then(|name| name.to_str()) != Some(hex::encode(Sha256::digest(&bytes)).as_str()) {
        return Err(crate::http::no_such_file());
    }
    Ok(rasterize(&bytes, page).await)
}

#[cfg(not(target_os = "macos"))]
async fn rasterize(_: &[u8], _: u32) -> Option<(u32, String)> {
    None
}

#[cfg(target_os = "macos")]
const PROFILE: &str = r#"
(version 1)
(deny default)
(allow process-exec (literal "/usr/bin/osascript"))
(allow sysctl-read)
; PDFKit and the JavaScript bridge load system frameworks and executable metadata.
(allow file-read-metadata (literal "/System/Volumes") (literal "/System/Volumes/Data"))
(allow file-read* (subpath "/System/Library") (subpath "/usr/lib") (subpath "/usr/bin")
                  (literal "/System") (literal "/dev/null") (literal "/dev/urandom") (literal "/"))
"#;

#[cfg(target_os = "macos")]
async fn rasterize(bytes: &[u8], page: u32) -> Option<(u32, String)> {
    use std::process::Stdio;
    use tokio::{io::AsyncWriteExt, process::Command, time::timeout};

    const OUTPUT_MAX: u64 = 6 * 1024 * 1024;
    let mut child = Command::new("/bin/sh")
        .args([
            "-c",
            // These bounds are inherited across exec. Document data is never shell input.
            "ulimit -c 0 && ulimit -t 6 && exec \"$@\"",
            "pdf-page",
            "/usr/bin/sandbox-exec",
            "-p",
            PROFILE,
            "/usr/bin/osascript",
            "-l",
            "JavaScript",
            "-e",
            include_str!("pdf-page.js"),
            &page.to_string(),
        ])
        .env_clear()
        .env("HOME", "/dev/null")
        .current_dir("/")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true)
        .spawn()
        .ok()?;
    let mut input = child.stdin.take()?;
    let mut output = child.stdout.take()?.take(OUTPUT_MAX + 1);
    let mut data = Vec::new();
    let status = timeout(Duration::from_secs(8), async {
        tokio::try_join!(
            async move {
                input.write_all(bytes).await?;
                input.shutdown().await
            },
            output.read_to_end(&mut data),
            child.wait(),
        )
    })
    .await
    .ok()?
    .ok()?
    .2;
    if !status.success() || data.len() as u64 > OUTPUT_MAX {
        return None;
    }
    let result = String::from_utf8(data).ok()?;
    let (count, png) = result.trim_end().split_once('\n')?;
    let count = count.parse::<u32>().ok()?;
    if page == 0 || page > count || !png.starts_with("iVBORw0KGgo") {
        return None;
    }
    Some((count, png.to_owned()))
}
