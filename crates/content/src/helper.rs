//! Every helper program (FFmpeg, the system voice, whisper.cpp) runs through here, confined by
//! `chausar-confine`: it reads only the program and the files named in its arguments, writes only
//! the folders its outputs go to and a private temporary folder, and reaches no network.
//!
//! FFmpeg is also told what each input really is and may open only plain files and pipes. A
//! playlist renamed to `.mp4` would otherwise make it read other files on this computer, or fetch
//! addresses, and put what it found in the output.

use chausar_confine::{Net, Rules, Support};
use chausar_kernel::{Code, Error, Result};
use std::path::{Path, PathBuf};

/// What a confined helper may touch, worked out from its arguments.
#[derive(Debug, Default, PartialEq)]
pub struct Access {
    pub read: Vec<PathBuf>,
    pub write: Vec<PathBuf>,
}

/// Files named in `args` may be read; the folder of an output (a path that does not exist yet, or
/// FFmpeg's last argument) may be written. Text after `--` is data, never a path.
pub fn access(program: &Path, args: &[String]) -> Access {
    let mut a = Access { read: program_files(program), write: vec![] };
    let ffmpeg = is_ffmpeg(program);
    for (n, arg) in args.iter().enumerate() {
        if arg == "--" {
            break;
        }
        let p = Path::new(arg);
        if !p.is_absolute() {
            continue;
        }
        let last = n + 1 == args.len();
        if p.is_file() && !(ffmpeg && last) {
            a.read.push(p.to_path_buf());
        } else if let Some(dir) = p.parent().filter(|d| d.is_dir() && (!p.exists() || (ffmpeg && last))) {
            a.write.push(dir.to_path_buf());
        }
    }
    a.write.dedup();
    a
}

/// The program and, for a build with its own libraries, the `lib` folder beside its `bin`.
fn program_files(program: &Path) -> Vec<PathBuf> {
    let real = program.canonicalize().unwrap_or_else(|_| program.to_path_buf());
    let mut out = vec![real.clone()];
    if let Some(root) = real.parent().filter(|b| b.ends_with("bin")).and_then(Path::parent) {
        let lib = root.join("lib");
        if lib.is_dir() {
            out.push(lib);
        }
    }
    out
}

pub fn is_ffmpeg(program: &Path) -> bool {
    program.file_stem().and_then(|s| s.to_str()).is_some_and(|s| s == "ffmpeg" || s == "ffprobe")
}

/// What a file really is, from its first bytes, as the FFmpeg demuxer to open it with. `None` for
/// anything that is not audio, video or a picture Chausar handles, such as a playlist.
pub fn sniff(head: &[u8]) -> Option<&'static str> {
    let at = |i: usize, m: &[u8]| head.len() >= i + m.len() && &head[i..i + m.len()] == m;
    Some(if at(4, b"ftyp") || at(4, b"moov") || at(4, b"mdat") || at(4, b"wide") {
        "mov"
    } else if at(0, &[0x1A, 0x45, 0xDF, 0xA3]) {
        "matroska"
    } else if at(0, b"RIFF") && at(8, b"WAVE") {
        "wav"
    } else if at(0, b"RIFF") && at(8, b"AVI ") {
        "avi"
    } else if at(0, b"RIFF") && at(8, b"WEBP") {
        "webp_pipe"
    } else if at(0, b"FORM") && (at(8, b"AIFF") || at(8, b"AIFC")) {
        "aiff"
    } else if at(0, b"OggS") {
        "ogg"
    } else if at(0, b"fLaC") {
        "flac"
    } else if at(0, b"ID3")
        || (head.len() > 1 && head[0] == 0xFF && head[1] & 0xE0 == 0xE0 && head[1] & 0x06 != 0)
    {
        "mp3"
    } else if head.len() > 1 && head[0] == 0xFF && head[1] & 0xF6 == 0xF0 {
        "aac"
    } else if at(0, &[0x89, b'P', b'N', b'G']) {
        "png_pipe"
    } else if at(0, &[0xFF, 0xD8, 0xFF]) {
        "jpeg_pipe"
    } else if at(0, b"GIF8") {
        "gif"
    } else {
        return None;
    })
}

/// FFmpeg arguments with every file input opened as what it really is, and every input limited to
/// plain files and pipes. Inputs whose format the caller set (`-f concat`, `-f lavfi`) keep it.
pub fn harden(args: &[String]) -> Result<Vec<String>> {
    let mut out: Vec<String> = Vec::with_capacity(args.len() + 8);
    let mut format_given = false;
    let mut i = 0;
    while i < args.len() {
        let a = &args[i];
        // Options between one input and the next belong to the next, so a `-f` there is its format.
        if a == "-f" && args[i + 1..].iter().any(|x| x == "-i") {
            format_given = true;
        }
        if a == "-i" && i + 1 < args.len() {
            let src = &args[i + 1];
            out.extend(["-protocol_whitelist".into(), "file,pipe".into()]);
            if !format_given && Path::new(src).is_absolute() {
                let mut head = [0u8; 64];
                let n = std::fs::File::open(src)
                    .and_then(|mut f| std::io::Read::read(&mut f, &mut head))
                    .map_err(|e| Error::new(Code::NotFound, "A file this needs is missing.").detail(e))?;
                let Some(fmt) = sniff(&head[..n]) else {
                    return Err(Error::invalid(
                        "This file is not audio, video or a picture Chausar can open, whatever its name says.",
                    ));
                };
                out.extend(["-f".into(), fmt.into()]);
            }
            format_given = false;
        }
        out.push(a.clone());
        i += 1;
    }
    Ok(out)
}

/// What VideoToolbox needs inside the sandbox, found by trying: its encoder service, the code
/// signing check it makes before loading the encoder, and shared frame memory.
const VIDEO_ENCODER: &str = "(allow mach-lookup (global-name \"com.apple.coremedia.videoencoder\") (global-name \"com.apple.trustd.agent\"))\n(allow iokit-open (iokit-user-client-class \"IOSurfaceRootUserClient\"))\n";

/// A helper ready to start: the program and arguments to run, and the private temporary folder
/// that must live as long as it runs.
pub struct Prepared {
    pub program: std::ffi::OsString,
    pub args: Vec<std::ffi::OsString>,
    pub tmp: Option<tempfile::TempDir>,
}

impl Prepared {
    pub fn tokio(&self) -> tokio::process::Command {
        let mut c = tokio::process::Command::new(&self.program);
        c.args(&self.args);
        if let Some(t) = &self.tmp {
            c.env("TMPDIR", t.path());
        }
        c
    }
    pub fn std(&self) -> std::process::Command {
        let mut c = std::process::Command::new(&self.program);
        c.args(&self.args);
        if let Some(t) = &self.tmp {
            c.env("TMPDIR", t.path());
        }
        c
    }
}

/// How to start `program args`: confined where this computer can confine it.
pub fn prepare(program: &Path, args: &[String]) -> Result<Prepared> {
    let args = if is_ffmpeg(program) { harden(args)? } else { args.to_vec() };
    let access = access(program, &args);
    let os: Vec<std::ffi::OsString> = args.iter().map(Into::into).collect();
    if chausar_confine::support() == Support::None {
        // Nothing here can confine a program. FFmpeg still opens only files and pipes, as what
        // they really are.
        return Ok(Prepared { program: program.into(), args: os, tmp: None });
    }
    let tmp = tempfile::Builder::new().prefix("chausar-helper").tempdir()?;
    let rules = Rules {
        work: access.write,
        read: access.read,
        tmp: tmp.path().to_path_buf(),
        net: Net::None,
        ..Default::default()
    };
    if is_ffmpeg(program) && chausar_confine::support() == Support::Seatbelt {
        // FFmpeg encodes with the Mac's own video encoder, which it reaches through one service
        // and one kind of graphics memory; nothing else is added to the confined profile.
        let profile = chausar_confine::profile(&rules) + VIDEO_ENCODER;
        let mut args: Vec<std::ffi::OsString> = vec!["-p".into(), profile.into(), program.into()];
        args.extend(os);
        return Ok(Prepared { program: "/usr/bin/sandbox-exec".into(), args, tmp: Some(tmp) });
    }
    let (program, args) = chausar_confine::wrap(program.as_os_str(), &os, &rules)
        .ok_or_else(|| Error::internal("this computer could not confine the helper program"))?;
    Ok(Prepared { program, args, tmp: Some(tmp) })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn real_content_decides_the_format() {
        assert_eq!(sniff(b"\0\0\0\x20ftypisom"), Some("mov"));
        assert_eq!(sniff(&[0x1A, 0x45, 0xDF, 0xA3, 1]), Some("matroska"));
        assert_eq!(sniff(b"\x89PNG\r\n"), Some("png_pipe"));
        assert_eq!(sniff(b"#EXTM3U\n#EXT-X-VERSION:3\n"), None, "a playlist is never opened");
        assert_eq!(sniff(b"ffconcat version 1.0\n"), None);
    }

    #[test]
    fn a_format_the_caller_chose_is_kept() {
        let a: Vec<String> =
            ["-f", "concat", "-safe", "0", "-i", "/no/such/list.txt", "-c", "copy", "-f", "mp4", "/o.mp4"]
                .map(String::from)
                .to_vec();
        let h = harden(&a).unwrap();
        assert_eq!(h[..6], ["-f", "concat", "-safe", "0", "-protocol_whitelist", "file,pipe"]);
    }
}
