#![cfg(unix)]

use chausar_kernel::testkit;
use std::fs;
use std::os::unix::fs::PermissionsExt;

#[tokio::test]
async fn a_restart_preserves_private_and_overly_open_directories() {
    let k = testkit::kernel(vec![]).await;
    let modes = [("agent-scratch", 0o700), ("agent-scratch/older", 0o750)];
    for (name, mode) in modes {
        let dir = k.home().root().join(name);
        fs::create_dir(&dir).unwrap();
        fs::set_permissions(dir, fs::Permissions::from_mode(mode)).unwrap();
    }
    let home = testkit::power_cut(&k).home(&k).await;
    for (name, mode) in modes {
        let dir = home.root().join(name);
        assert_eq!(fs::metadata(dir).unwrap().permissions().mode() & 0o777, mode, "{name}");
    }
}
