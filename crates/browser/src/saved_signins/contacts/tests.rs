use super::super::tests::{Fixture, OTHER, PROFILE, profile};
use super::super::{Section, Unlocks, store::Scope};
use chausar_kernel::{Autonomy, Code, Ctx, DONE, saved_signins::Session, testkit};
use serde_json::{Value, json};
use std::time::{Duration, Instant};

const SITE: &str = "https://contacts.test:8443";
const MARKER: &str = "synthetic-contact-marker";
const LIST: &str = "browser.saved_signins_contacts_list";
const UNLOCK: &str = "browser.saved_signins_contacts_unlock";
const CREATE: &str = "browser.saved_signins_contacts_create";
const UPDATE: &str = "browser.saved_signins_contacts_update";
const DELETE: &str = "browser.saved_signins_contacts_delete";
const FILL: &str = "browser.saved_signins_contacts_fill";

async fn call(c: &Ctx, op: &str, input: Value) -> chausar_kernel::Result<Value> {
    c.call_saved_signins(&c.k.ext::<Session>().unwrap(), op, input).await
}

#[tokio::test]
async fn contacts_are_masked_scoped_and_excluded_from_indirect_access_and_reset() {
    let fixture = Fixture::new();
    let k = fixture.open(Autonomy::Autonomous);
    let ws = testkit::first_workspace(&k);
    profile(&k, &ws, PROFILE, "named");
    profile(&k, &ws, OTHER, "named");
    let host = testkit::owner(&k);
    let p = json!({"profile":PROFILE});
    let locked = json!({"locked":true,"entries":[]});
    let contact =
        json!({"profile":PROFILE,"origin":SITE,"fields":{"name":MARKER,"email":"fixture@example.test"}});
    let old_seq = k.db().last_seq().unwrap();
    call(&host, "browser.saved_signins_unlock", p.clone()).await.unwrap();

    assert_eq!(call(&host, LIST, p.clone()).await.unwrap(), locked);
    assert_eq!(call(&host, CREATE, contact.clone()).await.unwrap_err().code, Code::NotAllowedNow);
    call(&host, UNLOCK, p.clone()).await.unwrap();
    let entry = call(&host, CREATE, contact.clone()).await.unwrap();
    assert_eq!(entry.as_object().unwrap().len(), 4);
    assert_eq!(entry["origin"], SITE);
    assert!(!entry.to_string().contains(MARKER));
    assert_eq!(call(&host, LIST, p.clone()).await.unwrap()["entries"], json!([entry]));
    assert_eq!(call(&host, "browser.saved_signins_list", p.clone()).await.unwrap()["entries"], json!([]));
    for ctx in [host.clone().with_paired(true), testkit::agent(&k, "agent-fixture")] {
        assert_eq!(call(&ctx, LIST, p.clone()).await.unwrap_err().code, Code::Denied);
    }
    assert_eq!(host.call(CREATE, contact.clone()).await.unwrap_err().code, Code::Denied);

    let mut replace = contact;
    replace["id"] = entry["id"].clone();
    replace["revision"] = entry["revision"].clone();
    replace["fields"] = json!({"name":"replacement fixture"});
    let next = call(&host, UPDATE, replace).await.unwrap();
    assert_ne!(next["revision"], entry["revision"]);
    let old = json!({"profile":PROFILE,"id":entry["id"],"revision":entry["revision"]});
    assert_eq!(call(&host, DELETE, old).await.unwrap_err().code, Code::Conflict);

    let fill = json!({"profile":PROFILE,"id":next["id"],"revision":next["revision"],"origin":SITE,
        "tab":"unavailable-tab","document":"synthetic-document","field":"name"});
    assert_eq!(call(&host, FILL, fill.clone()).await.unwrap_err().code, Code::Unavailable);
    let reset = k.ext::<Unlocks>().unwrap();
    reset
        .0
        .lock()
        .unwrap()
        .get_mut(&(Scope { workspace: ws.clone(), profile: PROFILE.into() }, Section::Contacts))
        .unwrap()
        .until = Instant::now() - Duration::from_secs(1);
    assert_eq!(call(&host, FILL, fill).await.unwrap_err().code, Code::NotAllowedNow);
    assert_eq!(call(&host, LIST, p.clone()).await.unwrap(), locked);
    assert_eq!(k.db().last_seq().unwrap(), old_seq);

    super::super::reset_profile(&host, &ws, PROFILE, |_| Ok(DONE)).unwrap();
    call(&host, UNLOCK, p.clone()).await.unwrap();
    assert_eq!(call(&host, LIST, p).await.unwrap()["entries"], json!([]));
    k.shutdown().await;
}
