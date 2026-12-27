//! FFmpeg opens files that came from outside. A playlist renamed to `.mp4` must not make it read
//! other files on this computer or fetch addresses: the input is opened as what it really is, and
//! the program runs confined, reading only what it was given and reaching no network.

mod support;

use chausar_content::helper;
use std::io::Read;
use std::net::TcpListener;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

/// A local server that remembers whether anything connected to it.
fn listener() -> (u16, Arc<AtomicBool>) {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = l.local_addr().unwrap().port();
    let hit = Arc::new(AtomicBool::new(false));
    let h = hit.clone();
    std::thread::spawn(move || {
        for s in l.incoming().flatten() {
            h.store(true, Ordering::SeqCst);
            drop(s);
        }
    });
    (port, hit)
}

fn ffmpeg() -> Option<std::path::PathBuf> {
    let p = std::env::var("CHAUSAR_FFMPEG").map(Into::into).unwrap_or_else(|_| {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tools-local/ffmpeg/bin/ffmpeg")
    });
    p.is_file().then_some(p)
}

fn s(a: &[&str]) -> Vec<String> {
    a.iter().map(|x| x.to_string()).collect()
}

#[tokio::test]
async fn a_playlist_dressed_as_a_video_reaches_nothing() {
    let Some(ff) = ffmpeg() else {
        eprintln!("FFmpeg is not installed here; nothing to check");
        return;
    };
    let outside = tempfile::tempdir().unwrap();
    let secret = outside.path().join("secret.txt");
    std::fs::write(&secret, "planted-secret-7f3a").unwrap();
    let (port, hit) = listener();
    let work = tempfile::tempdir().unwrap();
    let fake = work.path().join("holiday.mp4");
    std::fs::write(
        &fake,
        format!(
            "#EXTM3U\n#EXT-X-TARGETDURATION:1\n#EXTINF:1,\n{}\n#EXTINF:1,\nhttp://127.0.0.1:{port}/a.ts\n#EXT-X-ENDLIST\n",
            secret.display()
        ),
    )
    .unwrap();

    // Through the way Chausar runs FFmpeg: refused before it starts, by what the file is.
    let out = work.path().join("out.mp4");
    let cancel = tokio_util::sync::CancellationToken::new();
    let args = s(&["-y", "-i", &fake.to_string_lossy(), "-c", "copy", &out.to_string_lossy()]);
    let err = chausar_content::media::run(&ff.to_string_lossy(), &args, &cancel).await.unwrap_err();
    assert!(err.message.contains("not audio, video or a picture"), "{err:?}");
    assert!(!out.exists());

    if chausar_confine::support() != chausar_confine::Support::Seatbelt {
        eprintln!("this computer cannot confine programs; the sandbox half is checked on macOS");
        return;
    }
    // Then the sandbox on its own, with FFmpeg asked outright to read the secret and fetch the
    // server: a copy of FFmpeg under another name, so its arguments are left as they are.
    let alias = work.path().join("tool");
    std::os::unix::fs::symlink(&ff, &alias).unwrap();
    let leak = work.path().join("leak.bin");
    // Named indirectly, as a playlist would name it: only files given as arguments may be read.
    let named = format!("file:{}", secret.display());
    let grab = s(&[
        "-y",
        "-f",
        "data",
        "-i",
        &named,
        "-map",
        "0",
        "-c",
        "copy",
        "-f",
        "data",
        &leak.to_string_lossy(),
    ]);
    let fetch = s(&[
        "-y",
        "-protocol_whitelist",
        "http,tcp",
        "-i",
        &format!("http://127.0.0.1:{port}/a.ts"),
        "-f",
        "null",
        "-",
    ]);

    // Unconfined, both work, so the checks below mean something.
    let run = |args: &[String], confined: bool| {
        let mut c = if confined {
            helper::prepare(&alias, args).unwrap().std()
        } else {
            let mut c = std::process::Command::new(&ff);
            c.args(args);
            c
        };
        c.stdin(std::process::Stdio::null()).output().unwrap()
    };
    run(&grab, false);
    let mut got = String::new();
    std::fs::File::open(&leak).unwrap().read_to_string(&mut got).unwrap();
    assert!(got.contains("planted-secret"), "the unconfined control should read the file");
    std::fs::remove_file(&leak).unwrap();
    run(&fetch, false);
    std::thread::sleep(std::time::Duration::from_millis(300));
    assert!(hit.swap(false, Ordering::SeqCst), "the unconfined control should reach the server");

    let o = run(&grab, true);
    assert!(!o.status.success());
    let read = std::fs::read(&leak).unwrap_or_default();
    assert!(!String::from_utf8_lossy(&read).contains("planted-secret"), "the secret was read");
    let o = run(&fetch, true);
    assert!(!o.status.success());
    std::thread::sleep(std::time::Duration::from_millis(300));
    assert!(!hit.load(Ordering::SeqCst), "the local server was reached");
}

#[tokio::test]
async fn real_media_still_renders_confined() {
    let Some(ff) = ffmpeg() else { return };
    let work = tempfile::tempdir().unwrap();
    let png = work.path().join("p.png");
    std::fs::write(&png, support::photo(64, 48, 3)).unwrap();
    let out = work.path().join("clip.mp4");
    let args = s(&[
        "-hide_banner",
        "-nostdin",
        "-y",
        "-loop",
        "1",
        "-i",
        &png.to_string_lossy(),
        "-t",
        "1",
        "-pix_fmt",
        "yuv420p",
        "-c:v",
        if cfg!(target_os = "macos") { "h264_videotoolbox" } else { "mpeg4" },
        &out.to_string_lossy(),
    ]);
    chausar_content::media::run(&ff.to_string_lossy(), &args, &tokio_util::sync::CancellationToken::new())
        .await
        .unwrap();
    assert!(std::fs::metadata(&out).unwrap().len() > 0);
}
