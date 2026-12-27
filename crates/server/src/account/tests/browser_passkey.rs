use super::{EMAIL, VERIFY, challenge, start};
use crate::{App, Config, devices::DeviceGate, serve};
use serde_json::json;
use std::{process::Stdio, sync::Arc, time::Duration};
use tokio::{io::AsyncWriteExt, process::Command, sync::oneshot, time::timeout};
use uuid::Uuid;

#[tokio::test]
#[ignore = "requires Node and the UI's installed Playwright Chromium"]
async fn loopback_passkey_in_chromium() {
    let (host, inbox) = start().await;
    host.call(VERIFY, challenge(&host, &inbox).await).await.unwrap();

    let owner = Uuid::new_v4().to_string();
    let app = App { k: host.k.clone(), gate: Arc::new(DeviceGate { owner: owner.clone() }) };
    let (ready, address) = oneshot::channel();
    let server =
        tokio::spawn(serve(app, vec![], Config::local("127.0.0.1:0".parse().unwrap()), move |addr| {
            let _ = ready.send(addr);
        }));
    let address = address.await.expect("the loopback account operation server should start");
    let config = json!({ "origin": format!("http://{address}"), "owner": owner, "email": EMAIL });

    let outcome = timeout(Duration::from_secs(60), async {
        let mut child = Command::new("node")
            .arg(concat!(env!("CARGO_MANIFEST_DIR"), "/../../ui/tests/fixtures/account-passkey-browser.mjs"))
            .env_remove("DEBUG")
            .env_remove("PWDEBUG")
            .env_remove("NODE_USE_ENV_PROXY")
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .kill_on_drop(true)
            .spawn()?;
        // Give the child the fictional owner token without putting it in its arguments or environment.
        child.stdin.take().unwrap().write_all(config.to_string().as_bytes()).await?;
        child.wait_with_output().await
    })
    .await;

    host.k.shutdown().await;
    server.await.unwrap().unwrap();
    let output = outcome
        .expect("the Chromium passkey regression exceeded 60 seconds")
        .expect("run Node with the UI's installed Playwright Chromium");
    assert!(
        output.status.success(),
        "Chromium passkey regression failed:\n{}",
        String::from_utf8_lossy(&output.stderr)
    );
}
