//! What a file is, from its first bytes and then its name. Bytes win: a `.pdf` that is really a
//! zip is a zip.

/// Media type for `name` whose content starts with `head`.
pub fn sniff(name: &str, head: &[u8]) -> String {
    // A UTF-16LE byte order mark is also a possible MPEG frame prefix.
    if (head.starts_with(&[0xff, 0xfe]) || head.starts_with(&[0xfe, 0xff]))
        && let Some(m) = by_ext(name).filter(|m| is_text(m))
    {
        return m.into();
    }
    if let Some(m) = magic(head) {
        // Office files and EPUB are zips; the name tells which.
        if m == "application/zip"
            && let Some(e) = by_ext(name)
            && (e.contains("officedocument") || e == "application/epub+zip")
        {
            return e.into();
        }
        return m.into();
    }
    if let Some(e) = by_ext(name) {
        return e.into();
    }
    if looks_text(head) { "text/plain".into() } else { "application/octet-stream".into() }
}

fn magic(h: &[u8]) -> Option<&'static str> {
    let starts = |m: &[u8]| h.starts_with(m);
    Some(if starts(b"%PDF-") {
        "application/pdf"
    } else if starts(b"\x89PNG\r\n\x1a\n") {
        "image/png"
    } else if starts(b"\xff\xd8\xff") {
        "image/jpeg"
    } else if starts(b"GIF87a") || starts(b"GIF89a") {
        "image/gif"
    } else if h.len() > 12 && &h[..4] == b"RIFF" && &h[8..12] == b"WEBP" {
        "image/webp"
    } else if h.len() > 12 && &h[..4] == b"RIFF" && &h[8..12] == b"WAVE" {
        "audio/wav"
    } else if h.len() > 12 && &h[4..8] == b"ftyp" {
        match &h[8..12] {
            b"heic" | b"heix" | b"mif1" => "image/heic",
            b"M4A " => "audio/mp4",
            b"qt  " => "video/quicktime",
            _ => "video/mp4",
        }
    } else if starts(b"PK\x03\x04") || starts(b"PK\x05\x06") {
        "application/zip"
    } else if starts(b"\x1f\x8b") {
        "application/gzip"
    } else if starts(b"ID3") || (h.len() > 1 && h[0] == 0xff && h[1] & 0xe0 == 0xe0) {
        "audio/mpeg"
    } else if starts(b"OggS") {
        "audio/ogg"
    } else if starts(b"\x1a\x45\xdf\xa3") {
        "video/webm"
    } else if starts(b"SQLite format 3\0") {
        "application/vnd.sqlite3"
    } else if starts(b"\xd0\xcf\x11\xe0\xa1\xb1\x1a\xe1") {
        "application/x-ole-storage"
    } else {
        return None;
    })
}

pub fn by_ext(name: &str) -> Option<&'static str> {
    let ext = name.rsplit_once('.')?.1.to_ascii_lowercase();
    Some(match ext.as_str() {
        "txt" | "log" => "text/plain",
        "md" | "markdown" => "text/markdown",
        "csv" => "text/csv",
        "tsv" => "text/tab-separated-values",
        "html" | "htm" => "text/html",
        "css" => "text/css",
        "js" | "mjs" => "text/javascript",
        "ts" | "tsx" => "text/typescript",
        "json" => "application/json",
        "xml" => "application/xml",
        "yaml" | "yml" => "application/yaml",
        "toml" => "application/toml",
        "rs" | "py" | "go" | "java" | "c" | "h" | "cpp" | "rb" | "sh" | "sql" | "swift" | "kt" => {
            "text/x-source"
        }
        "svg" => "image/svg+xml",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "heic" => "image/heic",
        "pdf" => "application/pdf",
        "docx" => "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
        "xlsx" => "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
        "pptx" => "application/vnd.openxmlformats-officedocument.presentationml.presentation",
        "epub" => "application/epub+zip",
        "zip" => "application/zip",
        "mp3" => "audio/mpeg",
        "wav" => "audio/wav",
        "m4a" => "audio/mp4",
        "mp4" => "video/mp4",
        "mov" => "video/quicktime",
        "webm" => "video/webm",
        _ => return None,
    })
}

/// No NULs and mostly valid UTF-8 in the first bytes.
pub fn looks_text(head: &[u8]) -> bool {
    if head.contains(&0) {
        return false;
    }
    match std::str::from_utf8(head) {
        Ok(_) => true,
        // A multi-byte character cut off at the end of the sample is still text.
        Err(e) => e.valid_up_to() + 4 >= head.len() && e.error_len().is_none(),
    }
}

pub fn is_text(mime: &str) -> bool {
    mime.starts_with("text/")
        || matches!(
            mime,
            "application/json"
                | "application/xml"
                | "application/yaml"
                | "application/toml"
                | "image/svg+xml"
        )
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn bytes_beat_names() {
        assert_eq!(sniff("x.txt", b"%PDF-1.7\n"), "application/pdf");
        assert_eq!(sniff("a.docx", b"PK\x03\x04rest"), by_ext("a.docx").unwrap());
        assert_eq!(sniff("a.pdf", b"PK\x03\x04rest"), "application/zip");
        assert_eq!(sniff("notes", "नमस्ते".as_bytes()), "text/plain");
        assert_eq!(sniff("blob", b"\x00\x01\x02"), "application/octet-stream");
        assert_eq!(sniff("r.md", b"# Title"), "text/markdown");
    }
}
