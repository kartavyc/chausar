//! One stored JSON entry. No archive path, directory, script or file is ever unpacked.
//! Skill attachments are small text records in the database. The same checks run both ways.

use super::{InstanceAgents, bad_file, guidance::InstanceGuidance};
use chausar_kernel::{Error, Result};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use std::io::{Cursor, Read, Write};
use zip::{CompressionMethod, ZipArchive, ZipWriter, write::SimpleFileOptions};

pub(super) const MAX_BYTES: usize = 8 << 20;
const ENTRY: &str = "chausar-transfer.json";
pub(super) const FORMAT: &str = "chausar-instance-transfer";
pub(super) const LANGUAGE: &str = "browser.language";

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Manifest {
    pub format: String,
    pub version: u32,
    pub agents: Vec<Profile>,
    pub skills: Vec<Skill>,
    pub browser_language: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub server_guidance: Option<InstanceGuidance>,
    pub skipped: u32,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Profile {
    pub name: String,
    pub role: String,
    pub description: String,
    pub instructions: String,
    pub personality: String,
    pub icon: Option<String>,
    pub color: Option<String>,
    pub chat_color: Option<String>,
    /// Indices in this document only. Never accept local IDs from another engine.
    pub skills: Vec<u16>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Skill {
    pub name: String,
    pub description: String,
    pub body: String,
    pub files: Vec<TextFile>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TextFile {
    pub path: String,
    pub text: String,
}

pub(super) fn shareable(text: &str, bridge: &InstanceAgents) -> bool {
    if text.chars().any(|c| c.is_control() && !matches!(c, '\n' | '\r' | '\t')) || !(bridge.safe)(text) {
        return false;
    }
    // A path or query can itself be a credential, even without a named secret parameter.
    let lower = text.to_lowercase();
    !["://", "bearer ", "basic ", "private key", "पासवर्ड", "गुप्त कुंजी"]
        .iter()
        .any(|needle| lower.contains(needle))
        && !lower.split_whitespace().any(|word| {
            word.len() >= 24
                && word.bytes().any(|b| b.is_ascii_digit())
                && word.bytes().any(|b| b.is_ascii_alphabetic())
        })
}

impl Profile {
    pub(super) fn valid(&self, bridge: &InstanceAgents) -> bool {
        !self.name.is_empty()
            && self.name == self.name.trim()
            && self.name.chars().count() <= 60
            && !self.name.contains(['/', '\\', ':', '\n', '\r', '\t'])
            && self.role.len() <= 512
            && !self.role.contains(['\n', '\r'])
            && self.description.len() <= 8192
            && self.instructions.len() <= 128 * 1024
            && self.personality.len() <= 16 * 1024
            && self.skills.len() <= 64
            && [&self.name, &self.role, &self.description, &self.instructions, &self.personality]
                .into_iter()
                .all(|s| shareable(s, bridge))
            && self.icon.as_deref().is_none_or(|icon| {
                icon.len() <= 48
                    && icon.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
                    && shareable(icon, bridge)
            })
            && [&self.color, &self.chat_color]
                .into_iter()
                .flatten()
                .all(|c| c.len() == 7 && c.starts_with('#') && c[1..].bytes().all(|b| b.is_ascii_hexdigit()))
    }
}

impl Skill {
    pub(super) fn valid(&self, bridge: &InstanceAgents) -> bool {
        let mut paths = BTreeSet::new();
        !self.name.is_empty()
            && self.name.chars().count() <= 64
            && self.name.chars().any(char::is_alphanumeric)
            && self.name.chars().all(|c| c.is_alphanumeric() || c == '-')
            && !self.description.trim().is_empty()
            && self.description.chars().count() <= 1024
            && !self.body.trim().is_empty()
            && self.body.len() <= 200_000
            && [&self.name, &self.description, &self.body].into_iter().all(|s| shareable(s, bridge))
            && self.files.len() <= 20
            && self.files.iter().all(|f| {
                let path = f.path.to_ascii_lowercase();
                let Some((stem, "txt" | "md")) = path.rsplit_once('.') else { return false };
                !stem.is_empty()
                    && stem.len() <= 96
                    && stem.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
                    && !matches!(stem, "agents" | "claude" | "skill" | "credentials" | "secrets" | "id_rsa")
                    && shareable(&path, bridge)
                    && paths.insert(path)
                    && f.text.len() <= 48_000
                    && shareable(&f.text, bridge)
            })
    }
}

impl Manifest {
    fn valid(&self, bridge: &InstanceAgents) -> bool {
        if self.format != FORMAT
            || self.version != if self.server_guidance.is_some() { 2 } else { 1 }
            || self.server_guidance.as_ref().is_some_and(|g| !g.valid(bridge))
            || self.skipped > 1_000_000
            || self.agents.len() > 500
            || self.skills.len() > 500
            || (self.agents.is_empty() && self.browser_language.is_none() && self.server_guidance.is_none())
            || !matches!(self.browser_language.as_deref(), None | Some("en" | "hi" | "system"))
        {
            return false;
        }
        let mut used = BTreeSet::new();
        for a in &self.agents {
            let mut unique = BTreeSet::new();
            if !a.valid(bridge)
                || !a.skills.iter().all(|&i| usize::from(i) < self.skills.len() && unique.insert(i))
            {
                return false;
            }
            used.extend(unique);
        }
        used.len() == self.skills.len() && self.skills.iter().all(|s| s.valid(bridge))
    }

    pub(super) fn settings(&self) -> Vec<String> {
        self.browser_language.iter().map(|s| format!("{LANGUAGE} = {s}")).collect()
    }

    pub(super) fn encode(&self) -> Result<Vec<u8>> {
        if self.agents.is_empty() && self.browser_language.is_none() && self.server_guidance.is_none() {
            return Err(Error::invalid("There are no eligible agents or settings to export."));
        }
        let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
        let options = SimpleFileOptions::default()
            .compression_method(CompressionMethod::Stored)
            .unix_permissions(0o600);
        zip.start_file(ENTRY, options).map_err(Error::internal)?;
        zip.write_all(&serde_json::to_vec(self)?)?;
        let data = zip.finish().map_err(Error::internal)?.into_inner();
        if data.len() > MAX_BYTES {
            return Err(too_large());
        }
        Ok(data)
    }

    pub(super) fn decode(data: &[u8], bridge: &InstanceAgents) -> Result<Self> {
        // Refuse ZIP64, extra entries and comments before indexing any untrusted directory.
        if data.len() > MAX_BYTES || data.len() < 22 {
            return Err(bad_file());
        }
        let end = &data[data.len() - 22..];
        if &end[..12] != b"PK\x05\x06\0\0\0\0\x01\0\x01\0" || end[20..] != [0, 0] {
            return Err(bad_file());
        }
        let mut zip = ZipArchive::new(Cursor::new(data)).map_err(|_| bad_file())?;
        if zip.len() != 1 || zip.offset() != 0 {
            return Err(bad_file());
        }
        zip.validate_header_consistency().map_err(|_| bad_file())?;
        let file = zip.by_index(0).map_err(|_| bad_file())?;
        let size = file.size();
        if file.name_raw() != ENTRY.as_bytes()
            || !file.is_file()
            || file.encrypted()
            || file.compression() != CompressionMethod::Stored
            || file.compressed_size() != size
            || size > MAX_BYTES as u64
        {
            return Err(bad_file());
        }
        let mut raw = Vec::new();
        file.take(size + 1).read_to_end(&mut raw).map_err(|_| bad_file())?;
        if raw.len() as u64 != size {
            return Err(bad_file());
        }
        let manifest: Self = serde_json::from_slice(&raw).map_err(|_| bad_file())?;
        if !manifest.valid(bridge) {
            return Err(bad_file());
        }
        Ok(manifest)
    }
}

pub(super) fn too_large() -> Error {
    Error::invalid("This server transfer exceeds the limit of 8 MB, 500 agents or 500 skills.")
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};

    fn zip(name: &str, value: &Value, compression: CompressionMethod) -> Vec<u8> {
        let mut writer = ZipWriter::new(Cursor::new(Vec::new()));
        writer.start_file(name, SimpleFileOptions::default().compression_method(compression)).unwrap();
        writer.write_all(&serde_json::to_vec(value).unwrap()).unwrap();
        writer.finish().unwrap().into_inner()
    }

    #[test]
    fn guidance_archives_allow_only_reviewable_plain_text_and_no_identity_or_authority() {
        let bridge = InstanceAgents {
            safe: |text| !text.contains("password="),
            add_agent: |_, _, _, _| unreachable!(),
            add_skill: |_, _, _| unreachable!(),
        };
        let valid = json!({
            "format":FORMAT,"version":2,"agents":[],"skills":[],"skipped":0,
            "server_guidance":{"instructions":"गिनें।","personality":"Keep it short."}
        });
        let decode = |v: &Value| Manifest::decode(&zip(ENTRY, v, CompressionMethod::Stored), &bridge);
        decode(&valid).unwrap();
        for field in ["revision", "account", "user_id", "access", "history", "network", "credentials"] {
            let mut forged = valid.clone();
            forged["server_guidance"][field] = json!("fixture");
            assert!(decode(&forged).is_err(), "{field}");
        }
        let mut forged = valid.clone();
        forged["settings"] = json!({"agents.server_limit":1});
        assert!(decode(&forged).is_err());
        for (pointer, attack) in [
            ("/version", json!(1)),
            ("/server_guidance", json!({"instructions":"","personality":""})),
            ("/server_guidance/instructions", json!(" Leading space")),
            ("/server_guidance/instructions", json!("password=fixture")),
            ("/server_guidance/instructions", json!("क".repeat(6001))),
            ("/server_guidance/personality", json!("x".repeat(1201))),
            ("/server_guidance/personality", json!("https://example.invalid/private")),
            ("/server_guidance/personality", json!("a\0b")),
        ] {
            let mut forged = valid.clone();
            *forged.pointer_mut(pointer).unwrap() = attack;
            assert!(decode(&forged).is_err(), "{pointer}");
        }
    }

    #[test]
    fn only_one_stored_manifest_with_safe_records_and_local_references_is_accepted() {
        let bridge = InstanceAgents {
            safe: |_| true,
            add_agent: |_, _, _, _| unreachable!(),
            add_skill: |_, _, _| unreachable!(),
        };
        let valid = json!({
            "format":FORMAT, "version":1, "skipped":0,
            "agents":[{"name":"Reva","role":"","description":"","instructions":"","personality":"","skills":[0]}],
            "skills":[{"name":"review","description":"Notes","body":"Check notes.",
                       "files":[{"path":"notes.md","text":"Sample"}]}],
            "browser_language":"hi"
        });
        let encoded = |v: &Value| zip(ENTRY, v, CompressionMethod::Stored);
        let doc = Manifest::decode(&encoded(&valid), &bridge).unwrap();
        Manifest::decode(&doc.encode().unwrap(), &bridge).unwrap();
        for (pointer, attack) in [
            ("/version", json!(2)),
            ("/browser_language", json!("other")),
            ("/agents/0/skills", json!([1])),
            ("/agents/0/skills", json!([0, 0])),
            ("/agents/0/skills", json!([])),
            ("/agents/0/instructions", json!("https://example.invalid/private")),
            ("/skills/0/files/0/path", json!("../file.txt")),
            ("/skills/0/files/0/path", json!("C:\\file.txt")),
            ("/skills/0/files/0/path", json!("AGENTS.md")),
            ("/skills/0/files/0/path", json!(".env")),
            ("/skills/0/files/0/path", json!("step.sh")),
            ("/skills/0/files/0/text", json!("a\0b")),
            ("/skills/0/body", json!("x".repeat(200_001))),
        ] {
            let mut v = valid.clone();
            *v.pointer_mut(pointer).unwrap() = attack;
            assert!(Manifest::decode(&encoded(&v), &bridge).is_err(), "{pointer}");
        }
        let mut forged = valid.clone();
        forged["agents"][0]["network"] = json!(true);
        assert!(Manifest::decode(&encoded(&forged), &bridge).is_err());
        for name in ["../chausar-transfer.json", "/chausar-transfer.json", "C:\\chausar-transfer.json"] {
            assert!(Manifest::decode(&zip(name, &valid, CompressionMethod::Stored), &bridge).is_err());
        }
        let compressed = zip(ENTRY, &json!("a".repeat(MAX_BYTES + 1)), CompressionMethod::Deflated);
        assert!(Manifest::decode(&compressed, &bridge).is_err());
        let mut corrupt = encoded(&valid);
        let index = corrupt.windows(4).position(|w| w == b"Reva").unwrap();
        corrupt[index] = b'D';
        assert!(Manifest::decode(&corrupt, &bridge).is_err());
        assert!(Manifest::decode(&vec![0; MAX_BYTES + 1], &bridge).is_err());
    }
}
