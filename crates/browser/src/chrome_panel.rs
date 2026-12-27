//! Package the exact panel that this engine recognises, including in offline desktop builds.
//! The bundle is static. No access token, port or pairing code is part of it.
use base64::Engine as _;
use chausar_kernel::{Ctx, Empty, Error, Op, Result, Setup};
use std::io::{Cursor, Write};
use zip::{ZipWriter, write::SimpleFileOptions};

fn archive() -> Result<String> {
    let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
    let options = SimpleFileOptions::default().unix_permissions(0o644);
    for (name, bytes) in [
        ("manifest.json", include_str!("../../../apps/chrome/manifest.json")),
        ("worker.js", include_str!("../../../apps/chrome/worker.js")),
        ("panel.html", include_str!("../../../apps/chrome/panel.html")),
        ("panel.css", include_str!("../../../apps/chrome/panel.css")),
        ("panel.js", include_str!("../../../apps/chrome/panel.js")),
        ("words.js", include_str!("../../../apps/chrome/words.js")),
    ] {
        zip.start_file(name, options).map_err(Error::internal)?;
        zip.write_all(bytes.as_bytes())?;
    }
    let bytes = zip.finish().map_err(Error::internal)?.into_inner();
    Ok(base64::engine::general_purpose::STANDARD.encode(bytes))
}

pub fn register(s: &mut Setup) {
    s.ops.add(
        Op::read("browser.chrome_panel", "Download the Chrome side panel")
            .describe("A zip file for this release, with no user data or sign-in codes.")
            .ui_only(),
        |_: Ctx, _: Empty| async move { archive() },
    );
}
