//! The engine's `Sealer`: AES-256-GCM with a fresh random nonce per value, under one 256-bit key per
//! home. The key lives in the operating system's credential store, or in a key file only this user
//! can read (`CHAUSAR_KEY=file`) for headless servers, containers and tests.
//!
//! Choosing the store (`CHAUSAR_KEY`):
//! - `keychain`: the credential store. macOS Keychain, Windows Credential Manager, or the Secret
//!   Service on a Linux desktop (built with the `linux-keyring` feature).
//! - `file`: `<home>/engine.key`, mode 0600, refused if anyone else can read it.
//! - unset: whatever this home used before (recorded in `<home>/key.json`); for a new home, `file`
//!   when the home is temporary or the machine is headless, otherwise `keychain`.
//!
//! macOS and unsigned builds: the Keychain remembers "always allow" per code signature, and every
//! development build (and every ad-hoc signed bundle) has a new one, so going through the Security
//! framework directly would ask for the login password after every rebuild. Unless the build was
//! made with a stable Developer ID (`CHAUSAR_SIGNED_BUILD=1` at compile time), the engine reaches
//! the Keychain through Apple's own `/usr/bin/security` tool instead. The item's access list then
//! names that tool, whose signature never changes, so there is no prompt after rebuilds. The
//! trade-off, documented in docs/operations.md: any program running as this user can read the item
//! through the same tool, which is the same exposure as a 0600 key file and less than a plain one.
//!
//! Sealed layout: `0x01 || nonce(12) || ciphertext+tag(16)`.

use aes_gcm::aead::{Aead, KeyInit};
use aes_gcm::{Aes256Gcm, Nonce};
use chausar_kernel::{Error, Result, Sealer};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use zeroize::Zeroizing;

const VERSION: u8 = 1;
const NONCE: usize = 12;
const SERVICE: &str = "Chausar";
const KEY_FILE: &str = "engine.key";
const RECORD: &str = "key.json";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Store {
    Keychain,
    File,
}
impl Store {
    fn parse(s: &str) -> Option<Store> {
        match s.trim().to_ascii_lowercase().as_str() {
            "keychain" | "os" | "keyring" => Some(Store::Keychain),
            "file" => Some(Store::File),
            _ => None,
        }
    }
}

/// What `key.json` remembers: which store, and a check value so a wrong key is caught before it
/// is used to decrypt (or, worse, to encrypt new values that the old key cannot read).
#[derive(Serialize, Deserialize)]
struct Record {
    store: Store,
    check: String,
    /// The keychain item the key is under, so a renamed or moved folder still finds it. Missing in
    /// a record from before; then the item is looked up by the folder's path.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    account: Option<String>,
}

pub struct EngineSealer {
    home: PathBuf,
    requested: Option<Store>,
    cipher: OnceLock<std::result::Result<Aes256Gcm, Error>>,
}

impl EngineSealer {
    /// `CHAUSAR_KEY` decides the store; the key itself is loaded on first use, so commands that
    /// never touch a secret never touch the credential store.
    pub fn from_env(home: &Path) -> Result<Self> {
        let requested = match std::env::var("CHAUSAR_KEY") {
            Ok(v) if !v.trim().is_empty() => Some(Store::parse(&v).ok_or_else(|| {
                Error::invalid(format!("CHAUSAR_KEY is \"{v}\"."))
                    .recovery("Set CHAUSAR_KEY to keychain or file, or leave it unset.")
            })?),
            _ => None,
        };
        Ok(Self::new(home, requested))
    }
    pub fn new(home: &Path, requested: Option<Store>) -> Self {
        Self { home: home.to_path_buf(), requested, cipher: OnceLock::new() }
    }
    /// Which store this home uses (or will use), without loading the key.
    pub fn store(&self) -> Store {
        if let Some(s) = self.requested {
            return s;
        }
        if let Some(r) = read_record(&self.home) {
            return r.store;
        }
        if is_temporary(&self.home) || is_headless() { Store::File } else { Store::Keychain }
    }
    fn cipher(&self) -> Result<&Aes256Gcm> {
        self.cipher.get_or_init(|| self.load()).as_ref().map_err(Clone::clone)
    }
    fn load(&self) -> Result<Aes256Gcm> {
        let store = self.store();
        let record = read_record(&self.home);
        let mut found_as = None;
        let key = match (store, &record) {
            (Store::File, _) => file_key(&self.home)?,
            // Data already locked with a key in the keychain: never make a new one in its place.
            (Store::Keychain, Some(r)) if r.store == Store::Keychain => {
                let mut key = None;
                for a in r.account.iter().cloned().chain([account(&self.home)]) {
                    if let Some(k) = keychain::get(&a)? {
                        found_as = Some(a);
                        key = Some(k);
                        break;
                    }
                }
                key.ok_or_else(key_not_here)?
            }
            (Store::Keychain, _) => {
                found_as = Some(account(&self.home));
                keychain::get_or_create(&account(&self.home))?
            }
        };
        let check = check_value(&key);
        match record {
            Some(r) if r.check != check => {
                return Err(Error::new(
                    chausar_kernel::Code::Denied,
                    "The key that protects your saved passwords is not the one this data was locked with.",
                )
                .recovery(format!(
                    "This data was locked with the key in the {}. Start Chausar with CHAUSAR_KEY={} or restore the original key.",
                    if r.store == Store::File { "key file" } else { "system keychain" },
                    if r.store == Store::File { "file" } else { "keychain" },
                                    ))
                .detail(format!("key check {check} differs from recorded {}", r.check)));
            }
            Some(r) => {
                // Remember the item it was found under, for a folder renamed later.
                if store == Store::Keychain && found_as.is_some() && r.account != found_as {
                    let rec = serde_json::to_vec_pretty(&Record { account: found_as, ..r })?;
                    std::fs::write(self.home.join(RECORD), rec)?;
                }
            }
            None => {
                let account = found_as.filter(|_| store == Store::Keychain);
                let rec = serde_json::to_vec_pretty(&Record { store, check, account })?;
                std::fs::create_dir_all(&self.home)?;
                std::fs::write(self.home.join(RECORD), rec)?;
            }
        }
        Aes256Gcm::new_from_slice(&key[..]).map_err(|e| Error::internal(format!("aes key: {e}")))
    }
}

impl Sealer for EngineSealer {
    fn seal(&self, plain: &[u8]) -> Result<Vec<u8>> {
        let cipher = self.cipher()?;
        let mut nonce = [0u8; NONCE];
        getrandom::fill(&mut nonce).map_err(|e| Error::internal(format!("random: {e}")))?;
        let ct = cipher
            .encrypt(Nonce::from_slice(&nonce), plain)
            .map_err(|_| Error::internal("encryption failed"))?;
        let mut out = Vec::with_capacity(1 + NONCE + ct.len());
        out.push(VERSION);
        out.extend_from_slice(&nonce);
        out.extend_from_slice(&ct);
        Ok(out)
    }
    fn open(&self, sealed: &[u8]) -> Result<Vec<u8>> {
        if sealed.len() < 1 + NONCE + 16 || sealed[0] != VERSION {
            return Err(unreadable("sealed value has an unknown layout"));
        }
        let cipher = self.cipher()?;
        cipher
            .decrypt(Nonce::from_slice(&sealed[1..1 + NONCE]), &sealed[1 + NONCE..])
            .map_err(|_| unreadable("authentication failed"))
    }
}

fn unreadable(detail: &str) -> Error {
    Error::new(chausar_kernel::Code::Denied, "A saved password could not be unlocked.")
        .recovery("Enter it again in Settings. If many are affected, check that this is the same computer and key the data was saved with.")
        .detail(detail)
}

/// The folder was locked with a key in a keychain, and this computer's keychain does not have it:
/// the whole folder was copied from another computer, or the key was removed.
fn key_not_here() -> Error {
    Error::new(
        chausar_kernel::Code::Denied,
        "This data was locked with a key kept in the keychain of the computer it came from, and this computer's keychain does not have it.",
    )
    .recovery(
        "Only one of the two computers may work with this data. If the other one still runs Chausar, stop it there first. To start without the key, move key.json out of the Chausar folder: Chausar then makes a new key, keeps everything else, and asks for your saved passwords again.",
    )
}

fn read_record(home: &Path) -> Option<Record> {
    serde_json::from_slice(&std::fs::read(home.join(RECORD)).ok()?).ok()
}
fn check_value(key: &[u8]) -> String {
    let mut h = Sha256::new();
    h.update(b"chausar key check v1");
    h.update(key);
    hex::encode(&h.finalize()[..8])
}
/// One credential per home, so two engines on one machine never share or overwrite a key.
fn account(home: &Path) -> String {
    let canon = std::fs::canonicalize(home).unwrap_or_else(|_| home.to_path_buf());
    let digest = Sha256::digest(canon.to_string_lossy().as_bytes());
    format!("engine-key-{}", &hex::encode(digest)[..16])
}

fn new_key() -> Result<Zeroizing<Vec<u8>>> {
    let mut k = Zeroizing::new(vec![0u8; 32]);
    getrandom::fill(&mut k).map_err(|e| Error::internal(format!("random: {e}")))?;
    Ok(k)
}
fn decode(hex_key: &str) -> Result<Zeroizing<Vec<u8>>> {
    let k = Zeroizing::new(hex::decode(hex_key.trim()).map_err(|_| bad_key())?);
    if k.len() != 32 {
        return Err(bad_key());
    }
    Ok(k)
}
fn bad_key() -> Error {
    Error::new(chausar_kernel::Code::Denied, "The key that protects your saved passwords is damaged.")
        .recovery("Restore the key from a backup, or remove it and enter your passwords again.")
}

/// Temporary homes (tests, throwaway engines) never touch the credential store.
pub fn is_temporary(home: &Path) -> bool {
    let canon = |p: &Path| std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf());
    let home = canon(home.parent().unwrap_or(home)).join(home.file_name().unwrap_or_default());
    let mut roots = vec![canon(&std::env::temp_dir())];
    if cfg!(unix) {
        roots.extend([canon(Path::new("/tmp")), canon(Path::new("/var/tmp"))]);
    }
    roots.iter().any(|r| home.starts_with(r))
}
/// No one is logged in to answer a credential prompt, or there is no store to ask.
pub fn is_headless() -> bool {
    let var = |n: &str| std::env::var_os(n).is_some_and(|v| !v.is_empty());
    if var("CI") || var("INVOCATION_ID") || var("CHAUSAR_HEADLESS") {
        return true; // CI, or started by systemd
    }
    if cfg!(target_os = "linux") {
        return !cfg!(feature = "linux-keyring") || !var("DBUS_SESSION_BUS_ADDRESS");
    }
    !cfg!(any(target_os = "macos", windows))
}

fn file_key(home: &Path) -> Result<Zeroizing<Vec<u8>>> {
    let path = home.join(KEY_FILE);
    match std::fs::read_to_string(&path) {
        Ok(s) => {
            check_private(&path)?;
            decode(&s)
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            std::fs::create_dir_all(home)?;
            let key = new_key()?;
            let text = Zeroizing::new(hex::encode(&key[..]));
            let mut opts = std::fs::OpenOptions::new();
            opts.write(true).create_new(true);
            #[cfg(unix)]
            std::os::unix::fs::OpenOptionsExt::mode(&mut opts, 0o600);
            match opts.open(&path) {
                Ok(mut f) => {
                    use std::io::Write;
                    f.write_all(text.as_bytes())?;
                    f.sync_all()?;
                    Ok(key)
                }
                // Another process made it first: use theirs.
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => file_key(home),
                Err(e) => Err(e.into()),
            }
        }
        Err(e) => Err(e.into()),
    }
}
#[cfg(unix)]
fn check_private(path: &Path) -> Result<()> {
    use std::os::unix::fs::PermissionsExt;
    let mode = std::fs::metadata(path)?.permissions().mode();
    if mode & 0o077 != 0 {
        return Err(Error::new(
            chausar_kernel::Code::Denied,
            "The key file can be read by other people on this computer.",
        )
        .recovery(format!("Run: chmod 600 \"{}\"", path.display()))
        .detail(format!("mode {mode:o}")));
    }
    Ok(())
}
#[cfg(not(unix))]
fn check_private(_: &Path) -> Result<()> {
    Ok(()) // Under %LOCALAPPDATA% the default access list is the user alone.
}

fn store_error(detail: impl std::fmt::Display) -> Error {
    Error::missing("credential_store", "Chausar could not reach this computer's secure storage.")
        .recovery("Unlock your keychain and try again. On a server, start Chausar with CHAUSAR_KEY=file.")
        .detail(detail)
}

#[cfg(target_os = "macos")]
mod keychain {
    //! See the module comment: unsigned builds go through `/usr/bin/security`.
    use super::*;
    use std::io::Write;
    use std::process::{Command, Stdio};

    const SIGNED: bool = option_env!("CHAUSAR_SIGNED_BUILD").is_some();
    const TOOL: &str = "/usr/bin/security";

    /// The key under this item, if there is one. Never makes one.
    pub fn get(account: &str) -> Result<Option<Zeroizing<Vec<u8>>>> {
        if SIGNED {
            return super::native::get(account);
        }
        find(account)?.map(|k| decode(&k)).transpose()
    }
    pub fn get_or_create(account: &str) -> Result<Zeroizing<Vec<u8>>> {
        if SIGNED {
            return super::native::get_or_create(account);
        }
        if let Some(k) = find(account)? {
            return decode(&k);
        }
        let key = new_key()?;
        add(account, &hex::encode(&key[..]))?;
        // Read back, so a concurrent creator's key wins consistently.
        decode(&find(account)?.ok_or_else(|| store_error("item missing after add"))?)
    }
    /// Tests point this at a throwaway keychain file instead of the login keychain.
    fn keychain_arg() -> Option<String> {
        #[cfg(test)]
        if let Some(k) = TEST_KEYCHAIN.get() {
            return Some(k.clone());
        }
        std::env::var("CHAUSAR_KEYCHAIN").ok().filter(|s| !s.is_empty())
    }
    #[cfg(test)]
    pub static TEST_KEYCHAIN: OnceLock<String> = OnceLock::new();
    /// Tests stand in for the keychain with a list in memory: no keychain is made or touched.
    #[cfg(test)]
    pub static TEST_ITEMS: std::sync::Mutex<Option<std::collections::BTreeMap<String, String>>> =
        std::sync::Mutex::new(None);
    fn find(account: &str) -> Result<Option<Zeroizing<String>>> {
        #[cfg(test)]
        if let Some(items) = TEST_ITEMS.lock().unwrap().as_ref() {
            return Ok(items.get(account).map(|v| Zeroizing::new(v.clone())));
        }
        let mut c = Command::new(TOOL);
        c.args(["find-generic-password", "-s", SERVICE, "-a", account, "-w"]);
        c.args(keychain_arg());
        let out = c.stderr(Stdio::piped()).output().map_err(store_error)?;
        match out.status.code() {
            Some(0) => Ok(Some(Zeroizing::new(String::from_utf8_lossy(&out.stdout).trim().to_string()))),
            Some(44) => Ok(None), // errSecItemNotFound
            _ => Err(store_error(String::from_utf8_lossy(&out.stderr))),
        }
    }
    /// The value goes in on stdin (`security -i`), never on a command line that `ps` can show.
    fn add(account: &str, value: &str) -> Result<()> {
        #[cfg(test)]
        if let Some(items) = TEST_ITEMS.lock().unwrap().as_mut() {
            items.entry(account.to_string()).or_insert_with(|| value.to_string());
            return Ok(());
        }
        let mut line = Zeroizing::new(format!(
            "add-generic-password -s {SERVICE} -a {account} -l \"Chausar engine key\" -D \"application password\" -w {value}"
        ));
        if let Some(k) = keychain_arg() {
            line.push_str(&format!(" \"{k}\""));
        }
        line.push('\n');
        let mut child = Command::new(TOOL)
            .arg("-i")
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(store_error)?;
        child.stdin.take().ok_or_else(|| store_error("no stdin"))?.write_all(line.as_bytes())?;
        let out = child.wait_with_output().map_err(store_error)?;
        let err = String::from_utf8_lossy(&out.stderr);
        // `security -i` exits 0 even when a command fails; it reports on stderr.
        if !out.status.success() || err.contains("error") {
            if err.contains("already exists") {
                return Ok(());
            }
            return Err(store_error(err));
        }
        Ok(())
    }
}

#[cfg(any(windows, target_os = "macos", all(target_os = "linux", feature = "linux-keyring")))]
mod native {
    use super::*;
    pub fn get(account: &str) -> Result<Option<Zeroizing<Vec<u8>>>> {
        let entry = keyring::Entry::new(SERVICE, account).map_err(store_error)?;
        match entry.get_password() {
            Ok(k) => decode(&Zeroizing::new(k)).map(Some),
            Err(keyring::Error::NoEntry) => Ok(None),
            Err(e) => Err(store_error(e)),
        }
    }
    pub fn get_or_create(account: &str) -> Result<Zeroizing<Vec<u8>>> {
        let entry = keyring::Entry::new(SERVICE, account).map_err(store_error)?;
        match entry.get_password() {
            Ok(k) => decode(&Zeroizing::new(k)),
            Err(keyring::Error::NoEntry) => {
                let key = new_key()?;
                entry.set_password(&hex::encode(&key[..])).map_err(store_error)?;
                Ok(key)
            }
            Err(e) => Err(store_error(e)),
        }
    }
}

#[cfg(not(target_os = "macos"))]
mod keychain {
    use super::*;
    #[cfg(any(windows, all(target_os = "linux", feature = "linux-keyring")))]
    pub fn get_or_create(account: &str) -> Result<Zeroizing<Vec<u8>>> {
        super::native::get_or_create(account)
    }
    #[cfg(any(windows, all(target_os = "linux", feature = "linux-keyring")))]
    pub fn get(account: &str) -> Result<Option<Zeroizing<Vec<u8>>>> {
        super::native::get(account)
    }
    #[cfg(not(any(windows, all(target_os = "linux", feature = "linux-keyring"))))]
    pub fn get(_: &str) -> Result<Option<Zeroizing<Vec<u8>>>> {
        Err(store_error("this build has no credential store; use CHAUSAR_KEY=file"))
    }
    #[cfg(not(any(windows, all(target_os = "linux", feature = "linux-keyring"))))]
    pub fn get_or_create(_: &str) -> Result<Zeroizing<Vec<u8>>> {
        Err(store_error("this build has no credential store; use CHAUSAR_KEY=file"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn home() -> PathBuf {
        std::env::temp_dir().join(format!("chausar-sealer-{}", uuid_like()))
    }
    fn uuid_like() -> String {
        let mut b = [0u8; 8];
        getrandom::fill(&mut b).unwrap();
        hex::encode(b)
    }

    #[test]
    fn round_trip_with_fresh_nonces() {
        let h = home();
        let s = EngineSealer::new(&h, Some(Store::File));
        let a = s.seal(b"hunter2").unwrap();
        let b = s.seal(b"hunter2").unwrap();
        assert_ne!(a, b, "nonce must differ");
        assert_eq!(s.open(&a).unwrap(), b"hunter2");
        assert!(!a.windows(7).any(|w| w == b"hunter2"));
        // A second sealer on the same home reads the same key.
        assert_eq!(EngineSealer::new(&h, None).open(&b).unwrap(), b"hunter2");
        std::fs::remove_dir_all(h).unwrap();
    }

    #[test]
    fn tampering_is_refused() {
        let h = home();
        let s = EngineSealer::new(&h, Some(Store::File));
        let mut a = s.seal(b"value").unwrap();
        let last = a.len() - 1;
        a[last] ^= 1;
        assert_eq!(s.open(&a).unwrap_err().code, chausar_kernel::Code::Denied);
        assert!(s.open(&[1, 2, 3]).is_err());
        std::fs::remove_dir_all(h).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn key_file_is_private_and_checked() {
        use std::os::unix::fs::PermissionsExt;
        let h = home();
        EngineSealer::new(&h, Some(Store::File)).seal(b"x").unwrap();
        let p = h.join(KEY_FILE);
        assert_eq!(std::fs::metadata(&p).unwrap().permissions().mode() & 0o777, 0o600);
        std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o644)).unwrap();
        let err = EngineSealer::new(&h, Some(Store::File)).seal(b"x").unwrap_err();
        assert!(err.recovery.unwrap().contains("chmod 600"));
        std::fs::remove_dir_all(h).unwrap();
    }

    #[test]
    fn wrong_key_is_caught_before_use() {
        let h = home();
        EngineSealer::new(&h, Some(Store::File)).seal(b"x").unwrap();
        std::fs::write(h.join(KEY_FILE), hex::encode([7u8; 32])).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(h.join(KEY_FILE), std::fs::Permissions::from_mode(0o600)).unwrap();
        }
        let err = EngineSealer::new(&h, None).seal(b"x").unwrap_err();
        assert!(err.message.contains("not the one"), "{err:?}");
        std::fs::remove_dir_all(h).unwrap();
    }

    #[test]
    fn temporary_homes_default_to_file() {
        let h = home();
        assert!(is_temporary(&h));
        assert_eq!(EngineSealer::new(&h, None).store(), Store::File);
        assert!(!is_temporary(Path::new("/Users/someone/Library/Application Support/Chausar")));
    }

    /// Uses a throwaway keychain file, never the login keychain.
    #[cfg(target_os = "macos")]
    #[test]
    fn macos_keychain_through_security_tool() {
        use std::process::Command;
        let h = home();
        std::fs::create_dir_all(&h).unwrap();
        let kc = h.join("test.keychain-db");
        let ok = Command::new("/usr/bin/security")
            .args(["create-keychain", "-p", "test-only"])
            .arg(&kc)
            .status()
            .unwrap()
            .success();
        assert!(ok);
        let _ = keychain::TEST_KEYCHAIN.set(kc.to_string_lossy().into_owned());
        let s = EngineSealer::new(&h, Some(Store::Keychain));
        let sealed = s.seal(b"secret").unwrap();
        let again = EngineSealer::new(&h, None);
        assert_eq!(again.store(), Store::Keychain);
        assert_eq!(again.open(&sealed).unwrap(), b"secret");
        let _ = Command::new("/usr/bin/security").arg("delete-keychain").arg(&kc).status();
        std::fs::remove_dir_all(h).unwrap();
    }

    /// Finding 60, the key: the whole folder on a new computer whose keychain lacks the key is told
    /// so in plain words, and no new key is made in its place. Renamed where it is, it is found.
    #[cfg(target_os = "macos")]
    #[test]
    fn a_folder_whose_key_is_not_in_this_keychain_is_told_so_and_a_renamed_one_finds_it() {
        if option_env!("CHAUSAR_SIGNED_BUILD").is_some() {
            return;
        }
        *keychain::TEST_ITEMS.lock().unwrap() = Some(Default::default());
        let h = home();
        let sealed = EngineSealer::new(&h, Some(Store::Keychain)).seal(b"secret").unwrap();
        // Renamed where it is: the item is found by the name kept in key.json.
        let renamed = h.with_file_name(format!("{}-renamed", h.file_name().unwrap().to_string_lossy()));
        std::fs::rename(&h, &renamed).unwrap();
        assert_eq!(EngineSealer::new(&renamed, None).open(&sealed).unwrap(), b"secret");
        // A new computer: same folder, an empty keychain.
        *keychain::TEST_ITEMS.lock().unwrap() = Some(Default::default());
        let e = EngineSealer::new(&renamed, None).seal(b"x").unwrap_err();
        assert!(e.message.contains("keychain of the computer it came from"), "{e:?}");
        assert!(e.recovery.as_deref().unwrap_or("").contains("Only one of the two computers"), "{e:?}");
        assert!(keychain::TEST_ITEMS.lock().unwrap().as_ref().unwrap().is_empty(), "no new key was made");
        *keychain::TEST_ITEMS.lock().unwrap() = None;
        std::fs::remove_dir_all(renamed).unwrap();
    }
}
