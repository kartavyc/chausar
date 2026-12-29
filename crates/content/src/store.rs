//! Content-addressed bytes. Every asset's bytes sit once under `<home>/content/blobs/aa/<sha256>`,
//! so duplicates cost nothing and a hash is enough to find them. Scratch work (render chunks,
//! downloads in progress) goes under `<home>/content/work`.

use chausar_kernel::{Error, Kernel, Result};
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};

pub fn sha256(bytes: &[u8]) -> String {
    hex::encode(Sha256::digest(bytes))
}

pub fn root(k: &Kernel) -> Result<PathBuf> {
    k.home().dir("content")
}

pub fn blob_path(k: &Kernel, hash: &str) -> Result<PathBuf> {
    if hash.len() != 64 || !hash.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(Error::internal(format!("not a content hash: {hash}")));
    }
    Ok(root(k)?.join("blobs").join(&hash[..2]).join(hash))
}

/// Store bytes and return their hash. Writing the same bytes twice is a no-op.
pub fn put(k: &Kernel, bytes: &[u8]) -> Result<String> {
    let hash = sha256(bytes);
    let path = blob_path(k, &hash)?;
    if !path.exists() {
        std::fs::create_dir_all(path.parent().expect("blob dir"))?;
        let tmp = path.with_extension(format!("part-{}", uuid::Uuid::new_v4().simple()));
        std::fs::write(&tmp, bytes)?;
        std::fs::rename(&tmp, &path)?;
    }
    Ok(hash)
}

/// Stream a file to check a saved render part or store a finished export.
pub(crate) fn hash_file(file: &Path) -> Result<(String, u64)> {
    let mut f = std::fs::File::open(file)?;
    let mut h = Sha256::new();
    let mut size = 0u64;
    let mut buf = vec![0u8; 1 << 20];
    loop {
        let n = std::io::Read::read(&mut f, &mut buf)?;
        if n == 0 {
            break;
        }
        h.update(&buf[..n]);
        size += n as u64;
    }
    Ok((hex::encode(h.finalize()), size))
}

/// Move a finished file (a render output) into the store without reading it into memory.
pub fn put_file(k: &Kernel, file: &Path) -> Result<(String, u64)> {
    let (hash, size) = hash_file(file)?;
    let path = blob_path(k, &hash)?;
    if !path.exists() {
        std::fs::create_dir_all(path.parent().expect("blob dir"))?;
        if std::fs::rename(file, &path).is_err() {
            std::fs::copy(file, &path)?;
        }
    }
    Ok((hash, size))
}

pub fn get(k: &Kernel, hash: &str) -> Result<Vec<u8>> {
    std::fs::read(blob_path(k, hash)?).map_err(|e| {
        Error::new(chausar_kernel::Code::NotFound, "The file behind this asset is missing.")
            .recovery("Import it again.")
            .detail(e)
    })
}

/// A fresh scratch directory for one piece of work, removed by the caller when done.
pub fn work_dir(k: &Kernel, name: &str) -> Result<PathBuf> {
    let p = root(k)?.join("work").join(name);
    std::fs::create_dir_all(&p)?;
    Ok(p)
}

/// Directory for tools and models Chausar installs for the owner.
pub fn tools_dir(k: &Kernel) -> Result<PathBuf> {
    k.home().dir("tools")
}
