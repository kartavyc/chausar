//! Forgetting a person: a provider's own words about them, and the account a program reports, go.

mod support;

use chausar_kernel::forget::Forget;
use chausar_kernel::testkit::{eventually, first_workspace, kernel};
use chausar_providers::backend::*;
use chausar_providers::manage::{ProviderKind, Providers};
use chausar_providers::testkit::{Account, Scripted};
use std::sync::Arc;
use support::desk::{one, settled};

const EMAIL: &str = "riya.q@example.test";
const NAME: &str = "Riya Quartermaine";

#[tokio::test]
async fn what_a_provider_said_about_a_person_is_cleared() {
    let mut h = Health::new(Found::Proven);
    h.account = Some(EMAIL.into());
    let a = Account::new(Scripted::echo(), h);
    let b = Account::new(Scripted::echo(), Health::new(Found::Proven));
    let m = Providers::only(vec![
        ("a", "Acme", ProviderKind::Program, a.clone() as Arc<dyn Backend>),
        ("b", "Bright", ProviderKind::Api, b.clone() as Arc<dyn Backend>),
    ]);
    let k = kernel(vec![Box::new(m)]).await;
    eventually("the first look", || a.glances() > 0 && b.glances() > 0).await;
    settled(&k).await;
    // A service's error can repeat what it was sent, and so reach the reason and the next step.
    k.db()
        .write(|tx| {
            tx.execute(
                "UPDATE providers SET account=?, reason=?, fix=? WHERE id='a'",
                [
                    EMAIL.to_string(),
                    format!("Refused: the message to {NAME} <{EMAIL}> was too long."),
                    format!(r#"{{"kind":"test","label":"Write to {EMAIL} later","hosts":[]}}"#),
                ],
            )?;
            tx.execute("UPDATE providers SET reason='The service is busy.' WHERE id='b'", [])?;
            Ok(())
        })
        .unwrap();

    let ws = first_workspace(&k);
    let f = Forget {
        workspace_id: ws,
        record_id: "per_riya".into(),
        addresses: vec![EMAIL.into()],
        names: vec![NAME.into()],
        ..Default::default()
    };
    let out = k.forget("owner", &f).unwrap();
    assert!(!out.not_covered.iter().any(|m| m == "providers"), "{:?}", out.not_covered);
    assert_eq!(out.kept.len(), 1, "the program's own sign-in is named: {:?}", out.kept);
    assert!(out.kept[0].what.contains("Acme"));

    let p = one(&k, "a").await;
    let text = p.to_string();
    assert!(!text.contains(EMAIL) && !text.contains(NAME), "{text}");
    assert_eq!(p["reason"], "Refused: the message to [forgotten] <[forgotten]> was too long.");
    assert_eq!(one(&k, "b").await["reason"], "The service is busy.", "nobody else's words change");
    k.shutdown().await;
}
