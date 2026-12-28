//! The inbox supplies the bytes, never a path or a URL. A failed conversion leaves the
//! original attachment with the inbox. No provider, recognition or retention settings apply here.

use super::{LONGEST, RATE, check_wav, private_dir};
use crate::{helper, media, tools};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use chausar_kernel::{Actor, Code, Ctx, Error, Op, Result, Setup, base};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::io::Read;
use std::path::Path;
use std::time::Duration;

const MAX_INPUT: usize = 5 * 1024 * 1024;
const HEADER: usize = 44;
const MAX_WAV: usize = HEADER + LONGEST as usize * RATE as usize * 2;
const OPUS_RATE: u64 = 48_000;

#[derive(Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Recording {
    audio: String,
}

pub(super) fn register(s: &mut Setup) {
    s.ops.add(
        Op::write("voice.decode_local", "Convert a voice note on this computer").ui_only().timeout(20),
        decode,
    );
}

fn access(c: &Ctx) -> Result<()> {
    if !c.is_host_owner() && !matches!(&c.actor, Actor::System { name } if name == "inbox.voice_note") {
        return Err(Error::new(Code::Denied, "Only the owner on this computer can convert voice notes."));
    }
    let ws = c.workspace()?;
    if c.read(|db| Ok(base::workspace(db, ws)?.state))? != base::WorkspaceState::Active {
        return Err(Error::not_found("workspace", ws));
    }
    if c.cancel.is_cancelled() || c.k.stopping().is_cancelled() {
        return Err(Error::new(Code::Cancelled, "Stopped."));
    }
    c.before_acting()
}

fn invalid() -> Error {
    Error::invalid("That recording could not be read.").recovery("Record it again.")
}

fn too_long() -> Error {
    Error::invalid("That recording is longer than two minutes.")
        .recovery("Say it in shorter parts, or type it.")
}

/// FFmpeg can return a playable prefix for a broken or chained stream. Require one complete
/// mono or stereo Opus stream and compare its final sample position with the decoded audio.
fn opus_samples(mut bytes: &[u8]) -> Result<u64> {
    if bytes.len() < 47
        || !bytes.starts_with(b"OggS\x00\x02")
        || &bytes[26..37] != b"\x01\x13OpusHead\x01"
        || !matches!(bytes[37], 1 | 2)
        || bytes[46] != 0
    {
        return Err(invalid());
    }
    let serial = &bytes[14..18];
    let skip = u16::from_le_bytes([bytes[38], bytes[39]]) as u64;
    for sequence in 0u32.. {
        let header = bytes.get(..27).ok_or_else(invalid)?;
        let flags = header[5];
        if !header.starts_with(b"OggS\x00")
            || &header[14..18] != serial
            || header[18..22] != sequence.to_le_bytes()
            || (sequence > 0 && flags & 2 != 0)
        {
            return Err(invalid());
        }
        let sizes = bytes.get(27..27 + header[26] as usize).ok_or_else(invalid)?;
        let payload = sizes.iter().map(|&size| size as usize).sum::<usize>();
        bytes = bytes.get(27 + sizes.len() + payload..).ok_or_else(invalid)?;
        if flags & 4 != 0 {
            if !bytes.is_empty() {
                return Err(invalid());
            }
            let end = u64::from_le_bytes(header[6..14].try_into().map_err(|_| invalid())?);
            let samples = end.checked_sub(skip).ok_or_else(invalid)?;
            if samples > LONGEST as u64 * OPUS_RATE {
                return Err(too_long());
            }
            if samples < OPUS_RATE / 5 {
                return Err(Error::invalid("Nothing was recorded.").recovery("Speak a little longer."));
            }
            return Ok(samples);
        }
    }
    Err(invalid())
}

async fn decode(c: Ctx, input: Recording) -> Result<Recording> {
    access(&c)?;
    let too_large = || invalid().data(serde_json::json!({"max_bytes": MAX_INPUT}));
    if input.audio.len() > MAX_INPUT.div_ceil(3) * 4 {
        return Err(too_large());
    }
    let bytes = STANDARD.decode(input.audio).map_err(|_| invalid())?;
    if bytes.len() > MAX_INPUT {
        return Err(too_large());
    }
    let samples = opus_samples(&bytes)?;
    // Discovery can run a version check. Do not block the inbox's cancellation or time budget.
    let k = c.k.clone();
    let ff = tokio::task::spawn_blocking(move || tools::need_ffmpeg(&k)).await??;
    if !helper::is_ffmpeg(Path::new(&ff.path)) {
        return Err(invalid()); // Only a recognised helper gets the protocol restrictions.
    }
    access(&c)?;
    let dir = private_dir(&c.k)?;
    let source = dir.path().join("note.ogg");
    let output = dir.path().join("speech.wav");
    std::fs::write(&source, bytes)?;
    // One byte beyond the limit makes hitting the output guard a failure, never a successful
    // two-minute excerpt. Bitexact PCM with no metadata has a 44-byte WAV header.
    let args = [
        "-nostdin",
        "-v",
        "quiet",
        "-max_alloc",
        "16777216",
        "-xerror",
        "-err_detect",
        "explode",
        "-max_streams",
        "1",
        "-codec_whitelist",
        "opus,libopus",
        "-f",
        "ogg",
        "-i",
        source.to_str().ok_or_else(invalid)?,
        "-map",
        "0:a:0",
        "-map_metadata",
        "-1",
        "-map_chapters",
        "-1",
        "-ac",
        "1",
        "-ar",
        &RATE.to_string(),
        "-c:a",
        "pcm_s16le",
        "-bitexact",
        "-fs",
        &(MAX_WAV + 1).to_string(),
        "-f",
        "wav",
        output.to_str().ok_or_else(invalid)?,
    ]
    .map(String::from);
    media::run_for(&ff.path, &args, &c.cancel, Duration::from_secs(15))
        .await
        .map_err(|e| if e.code == Code::Internal { invalid() } else { e })?;
    let mut wav = Vec::new();
    std::fs::File::open(output)?.take((MAX_WAV + 1) as u64).read_to_end(&mut wav)?;
    dir.close()?;
    if wav.len() > MAX_WAV {
        return Err(too_long());
    }
    check_wav(&wav)?;
    let data = wav.len() - HEADER;
    if wav[4..8] != ((wav.len() - 8) as u32).to_le_bytes()
        || &wav[36..40] != b"data"
        || wav[40..44] != (data as u32).to_le_bytes()
        || !data.is_multiple_of(2)
        || (data as u64 / 2).abs_diff(samples.div_ceil(OPUS_RATE / RATE as u64)) > 1
    {
        return Err(invalid());
    }
    let audio = STANDARD.encode(wav);
    access(&c)?;
    Ok(Recording { audio })
}
