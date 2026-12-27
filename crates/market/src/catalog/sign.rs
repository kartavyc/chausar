//! Who made a package. A publisher signs the package's hash with an ed25519 key; the key and the
//! signature are written in our own short text formats so a person can read and compare them.
//! A package without a valid signature is from an unknown publisher, whatever name it gives.

use super::package::{Package, SIGNATURE};
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as B64;
use ed25519_dalek::{Signature, Signer, SigningKey, VerifyingKey};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

pub const KEY_PREFIX: &str = "chausar-key-1:";
pub const SIG_FORMAT: &str = "chausar.signature/1";

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[schemars(rename = "MarketSignatureFile")]
pub struct SignatureFile {
    pub format: String,
    /// The publisher id the signature vouches for.
    pub publisher: String,
    pub key: String,
    pub signature: String,
}

/// What can be said about who made a package.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case", tag = "kind")]
#[schemars(rename = "MarketIdentity")]
pub enum Identity {
    /// Came with Chausar, inside the program itself.
    BuiltIn,
    /// Signed, and the signature matches every file.
    Signed { key: String, fingerprint: String },
    /// No signature: nobody vouches for the name it gives.
    Unsigned,
    /// A signature that does not match: the files were changed after signing, or it is forged.
    Broken { why: String },
}
impl Identity {
    /// The key, when there is a valid one: two packages are from the same publisher only if this is equal.
    pub fn key(&self) -> Option<&str> {
        match self {
            Identity::Signed { key, .. } => Some(key),
            _ => None,
        }
    }
}

pub fn key_text(k: &VerifyingKey) -> String {
    format!("{KEY_PREFIX}{}", B64.encode(k.to_bytes()))
}

pub fn parse_key(text: &str) -> Option<VerifyingKey> {
    let raw = B64.decode(text.trim().strip_prefix(KEY_PREFIX)?).ok()?;
    VerifyingKey::from_bytes(&raw.try_into().ok()?).ok()
}

/// Four groups of four, enough for a person to compare two keys by eye.
pub fn fingerprint(key: &str) -> String {
    let h = hex::encode(Sha256::digest(key.trim().as_bytes()));
    h.as_bytes()[..16].chunks(4).map(|c| String::from_utf8_lossy(c).to_string()).collect::<Vec<_>>().join(" ")
}

fn message(publisher: &str, hash: &str) -> Vec<u8> {
    format!("{}\n{publisher}\n{hash}", super::package::FORMAT).into_bytes()
}

/// Check the signature file against the package's own files.
pub fn identify(p: &Package) -> Identity {
    let Some(text) = p.files.get(SIGNATURE) else { return Identity::Unsigned };
    let broken = |why: &str| Identity::Broken { why: why.into() };
    let Ok(s) = serde_json::from_str::<SignatureFile>(text) else {
        return broken("The signature file cannot be read.");
    };
    if s.format != SIG_FORMAT {
        return broken("The signature is in a form this Chausar does not know.");
    }
    if s.publisher != p.manifest.publisher.id {
        return broken("The signature is for another publisher.");
    }
    let Some(key) = parse_key(&s.key) else { return broken("The publisher's key cannot be read.") };
    let Ok(sig) = B64
        .decode(s.signature.trim())
        .map_err(|_| ())
        .and_then(|b| Signature::from_slice(&b).map_err(|_| ()))
    else {
        return broken("The signature cannot be read.");
    };
    if key.verify_strict(&message(&s.publisher, &p.hash), &sig).is_err() {
        return broken("The files were changed after the publisher signed them.");
    }
    let key = key_text(&key);
    Identity::Signed { fingerprint: fingerprint(&key), key }
}

/// The signature file for a package's files, from a 32-byte secret seed.
pub fn sign(seed: &[u8; 32], publisher: &str, hash: &str) -> String {
    let k = SigningKey::from_bytes(seed);
    let s = SignatureFile {
        format: SIG_FORMAT.into(),
        publisher: publisher.into(),
        key: key_text(&k.verifying_key()),
        signature: B64.encode(k.sign(&message(publisher, hash)).to_bytes()),
    };
    serde_json::to_string_pretty(&s).unwrap_or_default()
}

pub fn public_of(seed: &[u8; 32]) -> String {
    key_text(&SigningKey::from_bytes(seed).verifying_key())
}

/// A fresh secret seed. Each v4 id carries 122 random bits from the system's generator.
pub fn new_seed() -> [u8; 32] {
    let mut h = Sha256::new();
    for _ in 0..3 {
        h.update(uuid::Uuid::new_v4().as_bytes());
    }
    h.finalize().into()
}

pub fn seed_text(seed: &[u8; 32]) -> String {
    B64.encode(seed)
}
pub fn seed_from(text: &str) -> Option<[u8; 32]> {
    B64.decode(text.trim()).ok()?.try_into().ok()
}
