use super::*;
use crate::{Gate, ServerModule, devices::DeviceGate};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use chausar_kernel::rusqlite::params;
use chausar_kernel::{Actor, Autonomy, Clock, HOUR, Module, Reach, Role, Tx, testkit};
use reqwest::{Client, Response, StatusCode};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use tokio_rustls::rustls::{
    SignatureScheme,
    crypto::aws_lc_rs::sign::any_ecdsa_type,
    pki_types::{PrivateKeyDer, PrivateSec1KeyDer},
};
use webauthn_rs::prelude::Url;

const EMAIL: &str = "owner@example.test";
const BEGIN: &str = "account.passkey_begin";
const SETUP: &str = "account.passkey_status";
const FINISH: &str = "account.passkey_finish";
const CANCEL: &str = "account.passkey_cancel";
const ACCOUNT: &str = "account.status";

struct Browser {
    client: Client,
    address: Url,
    selection: Value,
}

impl Browser {
    fn new(opened: Value) -> Self {
        let address = Url::parse(opened["authorization"].as_str().unwrap()).unwrap();
        assert_eq!(address.host_str(), Some("localhost"));
        assert!(address.query().is_none());
        assert!(address.fragment().is_none());
        assert!(!address.as_str().contains(opened["attempt"].as_str().unwrap()));
        let client = Client::builder()
            .resolve("localhost", "127.0.0.1:0".parse().unwrap())
            .no_proxy()
            .timeout(Duration::from_secs(3))
            .build()
            .unwrap();
        Self { client, address, selection: json!({ "attempt": opened["attempt"] }) }
    }

    fn origin(&self) -> String {
        self.address.origin().ascii_serialization()
    }

    async fn post(&self, path: &str, origin: &str, value: Value) -> Response {
        self.client
            .post(self.address.join(path).unwrap())
            .header("Origin", origin)
            .json(&value)
            .send()
            .await
            .unwrap()
    }

    async fn options(&self) -> Value {
        self.post("options", &self.origin(), json!({}))
            .await
            .error_for_status()
            .unwrap()
            .json()
            .await
            .unwrap()
    }

    async fn reply(&self, options: &Value, reply: Value) -> Response {
        self.post("response", &self.origin(), json!({ "request": options["request"], "credential": reply }))
            .await
    }

    async fn finish(&self, c: &Ctx) -> Value {
        c.call(FINISH, self.selection.clone()).await.unwrap()
    }

    fn client_data(&self, options: &Value, create: bool, origin: &str, crossed: bool) -> Vec<u8> {
        json!({
            "type": if create { "webauthn.create" } else { "webauthn.get" },
            "challenge": options["public_key"]["challenge"],
            "origin": origin,
            "crossOrigin": crossed,
        })
        .to_string()
        .into_bytes()
    }
}

// Public P-256 generator coordinates and private scalar one. This key is public
// test data, and Rustls supplies the signer for synthetic assertions.
const XY: &str = concat!(
    "6b17d1f2e12c4247f8bce6e563a440f277037d812deb33a0f4a13945d898c296",
    "4fe342e2fe1a7f9b8ee7eb4a7c0f9e162bce33576b315ececbb6406837bf51f5",
);

fn auth_data(flags: u8, counter: u32) -> Vec<u8> {
    let mut data = Sha256::digest(b"localhost").to_vec();
    data.push(flags);
    data.extend(counter.to_be_bytes());
    data
}

fn registration(id: &[u8], client_data: Vec<u8>) -> Value {
    let mut data = auth_data(0x45, 0);
    data.extend([0; 16]); // AAGUID
    data.extend(u16::try_from(id.len()).unwrap().to_be_bytes());
    data.extend(id);
    // COSE EC2 key for algorithm ES256.
    let xy = hex::decode(XY).unwrap();
    data.extend(hex::decode("a5010203262001215820").unwrap());
    data.extend(&xy[..32]);
    data.extend(hex::decode("225820").unwrap());
    data.extend(&xy[32..]);
    // A CBOR attestation object with fmt "none", an empty attStmt and authData.
    let mut attestation = hex::decode("a363666d74646e6f6e656761747453746d74a068617574684461746158").unwrap();
    attestation.push(u8::try_from(data.len()).unwrap());
    attestation.extend(data);
    let id = URL_SAFE_NO_PAD.encode(id);
    json!({
        "id": id, "rawId": id, "type": "public-key",
        "response": {
            "clientDataJSON": URL_SAFE_NO_PAD.encode(client_data),
            "attestationObject": URL_SAFE_NO_PAD.encode(attestation),
        },
        "clientExtensionResults": {},
    })
}

fn assertion(id: &[u8], client_data: Vec<u8>, flags: u8, counter: u32, handle: Option<&str>) -> Value {
    let binary = auth_data(flags, counter);
    let mut signed = binary.clone();
    signed.extend(Sha256::digest(&client_data));
    let mut der = hex::decode("30770201010420").unwrap();
    der.extend([0; 31]);
    der.push(1);
    der.extend(hex::decode("a00a06082a8648ce3d030107a14403420004").unwrap());
    der.extend(hex::decode(XY).unwrap());
    let key = any_ecdsa_type(&PrivateKeyDer::Sec1(PrivateSec1KeyDer::from(der))).unwrap();
    let signer = key.choose_scheme(&[SignatureScheme::ECDSA_NISTP256_SHA256]).unwrap();
    let id = URL_SAFE_NO_PAD.encode(id);
    json!({
        "id": id, "rawId": id, "type": "public-key",
        "response": {
            "clientDataJSON": URL_SAFE_NO_PAD.encode(client_data),
            "authenticatorData": URL_SAFE_NO_PAD.encode(binary),
            "signature": URL_SAFE_NO_PAD.encode(signer.sign(&signed).unwrap()),
            "userHandle": handle,
        },
        "clientExtensionResults": {},
    })
}

async fn fixture() -> Ctx {
    let k = testkit::kernel(vec![Box::new(ServerModule::default())]).await;
    testkit::owner(&k)
}

fn email_sign_in(c: &Ctx) {
    c.write(|tx| {
        super::super::install_session(tx, "host", EMAIL, HOUR, "login")?;
        super::email_proved(tx)
    })
    .unwrap();
}

async fn intent(c: &Ctx, mode: &str, key: &str) -> Value {
    let setup = c.call(SETUP, json!({})).await.unwrap();
    let mut intent = json!({ "mode": mode, "account_id": setup["account_id"], "session": setup["session"] });
    if mode == "enroll" {
        intent["label"] = json!(key);
    } else {
        intent["id"] = json!(key);
    }
    intent
}

async fn add(c: &Ctx, name: &str, credential: &[u8]) -> Browser {
    let b = Browser::new(c.call(BEGIN, intent(c, "enroll", name).await).await.unwrap());
    let options = b.options().await;
    assert_eq!(options["create"], true);
    assert_eq!(options["public_key"]["rp"]["id"], "localhost");
    assert_eq!(options["public_key"]["authenticatorSelection"]["userVerification"], "required");
    let data = b.client_data(&options, true, &b.origin(), false);
    assert_eq!(b.reply(&options, registration(credential, data)).await.status(), StatusCode::OK);
    b
}

fn count(c: &Ctx, sql: &str) -> i64 {
    c.read(|db| Ok(db.query_row(sql, [], |r| r.get(0))?)).unwrap()
}

async fn sign_out(c: &Ctx) {
    c.call("account.sign_out", json!({})).await.unwrap();
}

async fn sign_in(c: &Ctx) -> Browser {
    Browser::new(c.call(BEGIN, json!({ "mode": "sign_in", "email": EMAIL })).await.unwrap())
}

#[tokio::test]
async fn enroll_sign_in_and_remove_with_another_passkey() {
    let c = fixture().await;
    email_sign_in(&c);
    let first = add(&c, "First key", b"first-fictional").await;
    assert_eq!(count(&c, "SELECT count(*) FROM account_passkeys"), 0);
    assert_eq!(c.call(FINISH, json!({ "attempt": "other-window" })).await.unwrap()["state"], "expired");
    assert_eq!(first.finish(&c).await, json!({ "state": "complete", "mode": "enroll" }));
    assert_eq!(first.finish(&c).await["state"], "expired");
    assert_eq!(c.call(SETUP, json!({})).await.unwrap()["email_proof"], false);
    let second = Browser::new(c.call(BEGIN, intent(&c, "enroll", "Spare key").await).await.unwrap());
    let auth = second.options().await;
    assert_eq!(auth["public_key"]["userVerification"], "required");
    let first_proof =
        assertion(b"first-fictional", second.client_data(&auth, false, &second.origin(), false), 5, 1, None);
    assert_eq!(second.reply(&auth, first_proof.clone()).await.json::<Value>().await.unwrap()["more"], true);
    assert_eq!(second.reply(&auth, first_proof).await.status(), StatusCode::GONE);
    let registration_options = second.options().await;
    let data = second.client_data(&registration_options, true, &second.origin(), false);
    assert_eq!(
        second.reply(&registration_options, registration(b"spare-fictional", data)).await.status(),
        StatusCode::OK
    );
    assert_eq!(second.finish(&c).await["mode"], "enroll");

    sign_out(&c).await;
    let login = sign_in(&c).await;
    let options = login.options().await;
    let data = login.client_data(&options, false, &login.origin(), false);
    let reply = assertion(b"first-fictional", data, 5, 2, None);
    assert_eq!(login.reply(&options, reply.clone()).await.status(), StatusCode::OK);
    assert_eq!(login.reply(&options, reply).await.status(), StatusCode::GONE);
    assert!(c.call(ACCOUNT, json!({})).await.unwrap()["session"].is_null());
    assert_eq!(login.finish(&c).await["mode"], "sign_in");
    assert_eq!(c.call(ACCOUNT, json!({})).await.unwrap()["session"]["email"], EMAIL);
    assert_eq!(count(&c, "SELECT count(*) FROM email_accounts"), 1);
    assert_eq!(count(&c, "SELECT count(*) FROM devices"), 0);
    let gate = DeviceGate { owner: "synthetic-engine-owner".into() };
    let setup = c.call(SETUP, json!({})).await.unwrap();
    for proof in [EMAIL, setup["account_id"].as_str().unwrap(), setup["session"].as_str().unwrap()] {
        assert!(gate.admit(&c.k, proof).is_none());
    }

    let setup = c.call(SETUP, json!({})).await.unwrap();
    let target =
        setup["keys"].as_array().unwrap().iter().find(|key| key["label"] == "First key").unwrap()["id"]
            .as_str()
            .unwrap();
    let remove = Browser::new(c.call(BEGIN, intent(&c, "remove", target).await).await.unwrap());
    let options = remove.options().await;
    assert_eq!(
        options["public_key"]["allowCredentials"][0]["id"],
        URL_SAFE_NO_PAD.encode(b"spare-fictional")
    );
    let data = remove.client_data(&options, false, &remove.origin(), false);
    assert_eq!(
        remove.reply(&options, assertion(b"spare-fictional", data, 5, 1, None)).await.status(),
        StatusCode::OK
    );
    assert_eq!(remove.finish(&c).await["mode"], "remove");
    assert!(c.call(ACCOUNT, json!({})).await.unwrap()["session"].is_null());
    assert_eq!(count(&c, "SELECT count(*) FROM account_passkeys"), 1);
    c.k.shutdown().await;
}

#[tokio::test]
async fn loopback_origin_and_verified_assertions_are_required() {
    let c = fixture().await;
    email_sign_in(&c);
    let browser = add(&c, "Key", b"fictional-key").await;
    assert_eq!(browser.finish(&c).await["mode"], "enroll");
    sign_out(&c).await;
    for (origin_case, crossed, flags, handle, bad_challenge, bad_signature) in [
        ("wrong_port", false, 5, None, false, false),
        ("remote", false, 5, None, false, false),
        ("exact", true, 5, None, false, false),
        ("exact", false, 1, None, false, false),
        ("exact", false, 5, Some("AQ"), false, false),
        ("exact", false, 5, None, true, false),
        ("exact", false, 5, None, false, true),
    ] {
        let browser = sign_in(&c).await;
        let origin = browser.origin();
        let page = browser.client.get(browser.address.clone()).send().await.unwrap();
        assert_eq!(page.headers()["cache-control"], "no-store");
        assert!(
            page.headers()["content-security-policy"].to_str().unwrap().contains("frame-ancestors 'none'")
        );
        let wrong_host = browser
            .client
            .get(browser.address.clone())
            .header("Host", "elsewhere.test")
            .send()
            .await
            .unwrap();
        assert_eq!(wrong_host.status(), StatusCode::NOT_FOUND);
        assert_eq!(
            browser.post("options", "https://elsewhere.test", json!({})).await.status(),
            StatusCode::FORBIDDEN
        );
        let options = browser.options().await;
        let mut sent = options.clone();
        if bad_challenge {
            sent["public_key"]["challenge"] = json!(URL_SAFE_NO_PAD.encode([0; 32]));
        }
        let claimed = match origin_case {
            "wrong_port" => "http://localhost:1",
            "remote" => "http://remote.localhost:1234",
            _ => &origin,
        };
        let data = browser.client_data(&sent, false, claimed, crossed);
        let mut reply = assertion(b"fictional-key", data, flags, 1, handle);
        if bad_signature {
            let mut signature =
                URL_SAFE_NO_PAD.decode(reply["response"]["signature"].as_str().unwrap()).unwrap();
            *signature.last_mut().unwrap() ^= 1;
            reply["response"]["signature"] = json!(URL_SAFE_NO_PAD.encode(signature));
        }
        assert_eq!(browser.reply(&options, reply).await.status(), StatusCode::BAD_REQUEST);
        assert_eq!(browser.finish(&c).await["state"], "rejected");
        assert!(c.call(ACCOUNT, json!({})).await.unwrap()["session"].is_null());
    }
    c.k.shutdown().await;
}

#[tokio::test]
async fn changed_sessions_cancelled_expired_and_concurrent_attempts_cannot_commit() {
    let c = fixture().await;
    email_sign_in(&c);
    let b = add(&c, "Key", b"fictional-key").await;
    assert_eq!(b.finish(&c).await["mode"], "enroll");
    sign_out(&c).await;

    for action in ["cancel", "expired", "sign_out", "revoked", "other_account"] {
        let b = sign_in(&c).await;
        assert_eq!(
            c.call(BEGIN, json!({ "mode": "sign_in", "email": EMAIL })).await.unwrap_err().code,
            Code::Conflict,
        );
        assert_eq!(b.finish(&c).await["state"], "waiting");
        let options = b.options().await;
        let data = b.client_data(&options, false, &b.origin(), false);
        assert_eq!(
            b.reply(&options, assertion(b"fictional-key", data, 5, 1, None)).await.status(),
            StatusCode::OK
        );
        match action {
            "cancel" => {
                assert_eq!(c.call(CANCEL, b.selection.clone()).await.unwrap()["state"], "cancelled");
            }
            "sign_out" => sign_out(&c).await,
            "expired" => attempts(&c).unwrap().0.lock().unwrap().as_mut().unwrap().expires = Instant::now(),
            "other_account" => c
                .write(|tx| super::super::install_session(tx, "host", "other@example.test", HOUR, "login"))
                .unwrap(),
            "revoked" => {
                c.write(|tx| {
                    tx.execute("DELETE FROM account_passkeys", [])?;
                    Ok(())
                })
                .unwrap();
            }
            _ => unreachable!(),
        }
        assert_eq!(b.finish(&c).await["state"], "expired");
        if action == "other_account" {
            assert_eq!(c.call(ACCOUNT, json!({})).await.unwrap()["session"]["email"], "other@example.test");
            sign_out(&c).await;
        } else {
            assert!(c.call(ACCOUNT, json!({})).await.unwrap()["session"].is_null());
        }
        if action == "revoked" {
            // Re-enroll from a new verified email sign-in before the account-change case.
            email_sign_in(&c);
            let new = add(&c, "Key", b"fictional-key").await;
            assert_eq!(new.finish(&c).await["mode"], "enroll");
            sign_out(&c).await;
        }
    }
    c.k.shutdown().await;
}

#[tokio::test]
async fn restoring_or_deleting_an_account_drops_its_passkeys() {
    let c = fixture().await;
    email_sign_in(&c);
    let b = add(&c, "First", b"fixture-key").await;
    assert_eq!(b.finish(&c).await["mode"], "enroll");
    let restore = |tx: &Tx| {
        tx.execute("UPDATE settings SET value='lin_synthetic_restore' WHERE key='engine.lineage'", [])?;
        super::on_start(tx)
    };
    c.write(restore).unwrap();
    assert_eq!(count(&c, "SELECT count(*) FROM account_passkeys"), 0);
    email_sign_in(&c);
    let b = add(&c, "New", b"fixture-key-after-restore").await;
    assert_eq!(b.finish(&c).await["mode"], "enroll");
    c.write(|tx| {
        tx.execute("DELETE FROM account_sessions", [])?;
        tx.execute("DELETE FROM email_accounts WHERE email=?", params![EMAIL])?;
        Ok(())
    })
    .unwrap();
    assert_eq!(count(&c, "SELECT count(*) FROM account_passkeys"), 0);
    c.k.shutdown().await;
}

struct Policy(Autonomy);

impl Module for Policy {
    fn name(&self) -> &'static str {
        "passkey_policy_fixture"
    }
    fn register(&self, setup: &mut Setup) {
        let autonomy = self.0;
        setup.autonomy(move |_, _, _| Ok(autonomy));
    }
}

#[tokio::test]
async fn passkeys_are_refused_to_remote_paired_and_automated_callers() {
    for autonomy in [Autonomy::Suggest, Autonomy::Prepare, Autonomy::WithinLimits, Autonomy::Autonomous] {
        let k = testkit::open(
            testkit::temp_home(),
            Clock::manual(testkit::START),
            vec![Box::new(ServerModule::default()), Box::new(Policy(autonomy))],
        );
        let owner = testkit::owner(&k);
        let ws = testkit::first_workspace(&k);
        for caller in [
            owner.clone().with_remote_origin(true),
            owner.clone().with_device(Some("paired"), true),
            k.ctx(Actor::Person { device_id: "member".into(), role: Role::Member }, Some(&ws)),
            k.ctx(Actor::Person { device_id: "viewer".into(), role: Role::Viewer }, Some(&ws)),
            testkit::agent(&k, "fictional-agent"),
            k.ctx(
                Actor::Workflow {
                    workflow_id: "fictional".into(),
                    run_id: "run".into(),
                    step: None,
                    reach: Some(Reach { autonomy, agents: vec![], tools: None, author: None }),
                },
                Some(&ws),
            ),
        ] {
            for (op, input) in [
                (SETUP, json!({})),
                (BEGIN, json!({ "mode": "sign_in", "email": EMAIL })),
                (FINISH, json!({ "attempt": "synthetic" })),
                (CANCEL, json!({ "attempt": "synthetic" })),
            ] {
                assert!(caller.call(op, input).await.is_err(), "{op}");
            }
        }
        k.shutdown().await;
    }
}

#[tokio::test]
async fn a_lost_last_passkey_can_be_removed_with_one_fresh_email_proof_only() {
    let c = fixture().await;
    email_sign_in(&c);
    let b = add(&c, "Only key", b"fixture-key").await;
    assert_eq!(b.finish(&c).await["mode"], "enroll");
    let setup = c.call(SETUP, json!({})).await.unwrap();
    let id = setup["keys"][0]["id"].as_str().unwrap();
    let old = intent(&c, "remove", id).await;
    assert_eq!(c.call(BEGIN, old.clone()).await.unwrap_err().code, Code::AuthRequired);

    sign_out(&c).await;
    email_sign_in(&c);
    assert_eq!(c.call(BEGIN, old).await.unwrap_err().code, Code::NotAllowedNow);
    let remove = intent(&c, "remove", id).await;
    let opened = c.call(BEGIN, remove.clone()).await.unwrap();
    assert!(opened["authorization"].is_null());
    let selection = json!({ "attempt": opened["attempt"] });
    c.write(|tx| {
        tx.execute("UPDATE account_sessions SET passkey_email_proof_until=? WHERE device='host'", [tx.now])?;
        Ok(())
    })
    .unwrap();
    assert_eq!(c.call(FINISH, selection).await.unwrap()["state"], "expired");
    assert_eq!(count(&c, "SELECT count(*) FROM account_passkeys"), 1);
    sign_out(&c).await;
    email_sign_in(&c);
    let opened = c.call(BEGIN, intent(&c, "remove", id).await).await.unwrap();
    let selection = json!({ "attempt": opened["attempt"] });
    assert_eq!(c.call(FINISH, selection.clone()).await.unwrap()["mode"], "remove");
    assert_eq!(c.call(FINISH, selection).await.unwrap()["state"], "expired");
    assert_eq!(c.call(SETUP, json!({})).await.unwrap()["email_proof"], false);
    assert_eq!(count(&c, "SELECT count(*) FROM account_passkeys"), 0);
    c.k.shutdown().await;
}
