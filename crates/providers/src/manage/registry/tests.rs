//! No external calls, package managers or launches. The "program" is inert test data.
use super::*;
use crate::manage::{ProviderState, Providers};
use chausar_kernel::{Actor, Autonomy, Module, Setup, testkit};
use flate2::{Compression, write::GzEncoder};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::fs;

fn row() -> Value {
    json!({"id":"fixture", "name":"Fixture", "version":"1.2.3", "description":"Never forward this text",
    "distribution":{
        "binary":{(catalog::target()):{
            "cmd":"./bin/fixture", "args":["--acp"], "sha256":"ab".repeat(32),
            "archive":"https://github.com/sample/fixture/releases/download/v1.2.3/agent.tar.gz"
        }},
        "npx":{"package":"@sample/fixture@1.2.3"},
        "uvx":{"package":"sample==1.2.3"}
    }})
}

fn bytes(rows: Vec<Value>) -> Vec<u8> {
    serde_json::to_vec(&json!({"agents":rows})).unwrap()
}

fn parse(row: Value) -> AcpEntry {
    catalog::parse(&bytes(vec![row]), &catalog::target(), &[]).unwrap().pop().unwrap()
}

#[test]
fn accepts_only_a_review_of_the_same_target_and_release() {
    let entry = parse(row());
    let binary = entry.download.as_ref().unwrap();
    assert_eq!(binary.command, "bin/fixture");
    assert_eq!(binary.args, ["--acp"]);
    assert_eq!(entry.packages, ["npx @sample/fixture@1.2.3", "uvx sample==1.2.3"]);
    assert!(!serde_json::to_string(&entry).unwrap().contains("Never forward"));
    let mut input = InstallAcp { id: entry.id.clone(), revision: entry.revision.clone(), agreed: false };
    assert!(selected(vec![entry.clone()], &input).is_err());
    input.agreed = true;
    assert!(selected(vec![entry], &input).is_ok());
    let mut changed = row();
    changed["distribution"]["binary"][catalog::target()]["sha256"] = json!("cd".repeat(32));
    assert!(selected(vec![parse(changed)], &input).is_err());
    let other = catalog::parse(&bytes(vec![row()]), "different", &[]).unwrap();
    assert!(other[0].download.is_none());
    assert!(selected(other, &input).is_err());
    let mut dup = row();
    dup["name"] = json!("Another");
    assert!(catalog::parse(&bytes(vec![row(), dup]), &catalog::target(), &[]).unwrap().is_empty());
    assert!(catalog::parse(b"{}", "", &[]).is_err());
    assert!(catalog::parse(&bytes(vec![Value::Null; 1001]), "", &[]).is_err());
    assert!(catalog::parse(&vec![0; catalog::LIMIT + 1], "", &[]).is_err());
}

#[test]
fn known_package_aliases_lead_only_to_the_existing_setup() {
    let providers = Providers::known(&["gemini-cli"]);
    // Leave the hub empty so this never consults the host PATH.
    let desk = Desk { hub: providers.hub, roster: providers.roster };
    let mut renamed = row();
    renamed["distribution"]["npx"]["package"] = json!("@google/gemini-cli@1.2.3");
    let entries = desk.preview(&bytes(vec![renamed]), &[]).unwrap();
    assert_eq!(entries[0].provider_id.as_deref(), Some("gemini-cli"));
    assert!(!entries[0].installed && entries[0].download.is_none());
    let mut package = row();
    package["distribution"] = json!({"npx":{"package":"fixture@latest"},"uvx":{"package":"sample==*"}});
    assert!(desk.preview(&bytes(vec![package]), &[]).unwrap().is_empty());
}

#[test]
fn metadata_cannot_supply_commands_secrets_paths_or_redirects() {
    for (field, value) in [
        ("cmd", json!("../../outside")),
        ("cmd", json!("/bin/sh")),
        ("cmd", json!("C:\\script.cmd")),
        ("args", json!(["--acp", "--key=fixture"])),
        ("env", json!({"PATH":"fixture"})),
        ("sha256", Value::Null),
        ("sha256", json!("g".repeat(64))),
        ("archive", json!("https://github.com/x/y/releases/download/v1/a?query=fixture")),
        ("archive", json!("https://user@github.com/x/y/releases/download/v1/a")),
        ("archive", json!("https://github.com.invalid/x/y/releases/download/v1/a")),
        ("archive", json!("http://127.0.0.1/file")),
    ] {
        let mut v = row();
        v["distribution"]["binary"][catalog::target()][field] = value;
        let entry = parse(v);
        assert!(entry.download.is_none(), "{field}");
        assert!(!serde_json::to_string(&entry).unwrap().contains("--key"));
    }
    let mut unsafe_row = row();
    unsafe_row["name"] = json!("Hidden\u{202e}name");
    assert!(catalog::parse(&bytes(vec![unsafe_row]), &catalog::target(), &[]).unwrap().is_empty());
    assert!(
        package::redirected(
            "https://release-assets.githubusercontent.com/github-production-release-asset/1/asset?abc"
        )
        .is_ok()
    );
    assert!(package::redirected("https://example.invalid/github-production-release-asset/1/asset").is_err());
    assert!(
        package::redirected(
            "http://release-assets.githubusercontent.com/github-production-release-asset/1/asset"
        )
        .is_err()
    );
    assert!(serde_json::from_value::<AcpCatalog>(json!({"url":"https://example.invalid/"})).is_err());
    assert!(
        serde_json::from_value::<InstallAcp>(
            json!({"id":"fixture","revision":"x","agreed":true,"command":"other"})
        )
        .is_err()
    );
}

fn fake_file() -> Vec<u8> {
    let mut bytes = vec![0; 64];
    let header = if cfg!(target_os = "macos") {
        [0xcf, 0xfa, 0xed, 0xfe]
    } else if cfg!(windows) {
        *b"MZ00"
    } else {
        *b"\x7fELF"
    };
    bytes[..4].copy_from_slice(&header);
    bytes
}

fn archive(files: &[tar::EntryType]) -> Vec<u8> {
    let mut builder = tar::Builder::new(GzEncoder::new(vec![], Compression::fast()));
    for ty in files {
        let mut header = tar::Header::new_gnu();
        let data = fake_file();
        header.set_entry_type(*ty);
        header.set_size(data.len() as u64);
        header.set_mode(0o777);
        header.set_cksum();
        builder.append_data(&mut header, "bin/fixture", &data[..]).unwrap();
    }
    builder.into_inner().unwrap().finish().unwrap()
}

fn prepare(
    stage: &package::Staged,
    entry: &mut AcpEntry,
    bytes: &[u8],
    match_digest: bool,
) -> Result<String> {
    let path = stage.program().with_file_name("download");
    fs::write(&path, bytes)?;
    let digest = hex::encode(Sha256::digest(bytes));
    let binary = entry.download.as_mut().unwrap();
    if match_digest {
        binary.sha256.clone_from(&digest);
    }
    stage.prepare(binary, &path, &digest)
}

#[test]
fn no_partial_copy_survives_a_bad_digest_unsafe_archive_or_script() {
    use tar::EntryType::{Regular, Symlink};
    let root = tempfile::tempdir().unwrap();
    let folder = root.path().join("copy");
    for (types, valid) in
        [(&[Regular][..], false), (&[Regular, Regular][..], true), (&[Symlink][..], true), (&[][..], true)]
    {
        let stage = package::Staged::create(folder.clone()).unwrap();
        assert!(prepare(&stage, &mut parse(row()), &archive(types), valid).is_err());
        drop(stage);
        assert!(!folder.exists());
    }
    let stage = package::Staged::create(folder).unwrap();
    let mut entry = parse(row());
    entry.download.as_mut().unwrap().archive =
        "https://github.com/sample/fixture/releases/download/v1/agent".into();
    assert!(prepare(&stage, &mut entry, &[b'#'; 64], true).is_err());
}

struct Levels;
#[async_trait::async_trait]
impl Module for Levels {
    fn name(&self) -> &'static str {
        "fixture"
    }
    fn register(&self, s: &mut Setup) {
        s.autonomy(|_, actor, _| {
            Ok(match actor.agent_id() {
                Some("suggest") => Autonomy::Suggest,
                Some("prepare") => Autonomy::Prepare,
                Some("limited") => Autonomy::WithinLimits,
                _ => Autonomy::Autonomous,
            })
        });
    }
}

#[tokio::test]
async fn only_a_direct_host_owner_can_browse_or_install() {
    let k = testkit::kernel(vec![Box::new(Providers::known(&[])), Box::new(Levels)]).await;
    let local = testkit::owner(&k);
    assert!(owner(&local).is_ok());
    let request = json!({"id":"fixture","revision":"ab".repeat(32),"agreed":false});
    assert!(local.call("providers.install_acp", request.clone()).await.is_err());
    for ctx in [
        local.clone().with_remote_origin(true),
        local.clone().with_paired(true),
        local.clone().with_actor(Actor::System { name: "fixture".into() }),
        testkit::agent(&k, "suggest"),
        testkit::agent(&k, "prepare"),
        testkit::agent(&k, "limited"),
        testkit::agent(&k, "autonomous"),
    ] {
        assert_eq!(owner(&ctx).unwrap_err().code, Code::Denied);
        assert_eq!(ctx.call("providers.acp_catalog", json!({})).await.unwrap_err().code, Code::Denied);
        assert_eq!(ctx.call("providers.install_acp", request.clone()).await.unwrap_err().code, Code::Denied);
    }
    k.shutdown().await;
}

#[tokio::test]
async fn a_verified_copy_stays_off_and_is_detected_without_launching_it() {
    let providers = Providers::known(&[]);
    let desk = Desk { hub: providers.hub.clone(), roster: providers.roster.clone() };
    let k = testkit::kernel(vec![Box::new(providers)]).await;
    let c = testkit::owner(&k);
    let id = new_id("provider");
    let stage = package::Staged::create(location(&c, &id).unwrap()).unwrap();
    let path = stage.program();
    let mut entry = parse(row());
    let digest = prepare(&stage, &mut entry, &archive(&[tar::EntryType::Regular]), true).unwrap();
    verify(&path, &digest).await.unwrap();
    let p = desk.add_copy(&c, &id, &entry, stage, digest.clone()).unwrap();
    assert!(p.disabled && !p.connected && p.state == ProviderState::Off && p.answered_at.is_none());
    assert_eq!(p.reach.args, ["--acp"]);
    assert_eq!(p.reach.command, path.to_str().unwrap());
    let warning = desk.backend(&id).unwrap().before().unwrap();
    let remote = c.clone().with_remote_origin(true);
    let denied = remote
        .call("providers.connect", json!({"id":id, "agreed":true, "reviewed_access":warning}))
        .await
        .unwrap_err();
    assert_eq!(denied.code, Code::Denied);
    assert!(c.call("providers.connect", json!({"id":id})).await.is_err());
    let saved = c.read(store::list).unwrap();
    assert!(saved[0].disabled && !saved[0].connected);
    let current = desk.preview(&bytes(vec![row()]), &saved).unwrap();
    assert_eq!(current[0].provider_id.as_deref(), Some(id.as_str()));
    assert!(current[0].installed && current[0].download.is_none());
    assert!(c.clone().with_paired(true).call("providers.remove", json!({"id":id})).await.is_err());
    fs::remove_file(&path).unwrap();
    let mut other = fake_file();
    other[8] = 1;
    fs::write(&path, other).unwrap();
    assert!(verify(&path, &digest).await.is_err());
    c.call("providers.remove", json!({"id":id})).await.unwrap();
    assert!(!path.exists() && c.read(store::list).unwrap().is_empty());
    k.shutdown().await;
}
