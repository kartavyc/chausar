//! A nearly full disk is passed in as a number, so nothing here depends on the computer's own disk
//! beyond what the build itself asks for.
use super::*;
use crate::ContentModule;
use crate::site::SitesModule;
use chausar_kernel::testkit;
use chausar_server::resources::LOW_DISK;

async fn call(c: &Ctx, op: &str, input: Value) -> Value {
    c.call(op, input).await.unwrap_or_else(|e| panic!("{op}: {e:?}"))
}

async fn website(c: &Ctx) -> String {
    let body = json!({
        "business": {"name": "Lotus Homes", "phone": "+91 90000 55501", "office": "College Road", "city": "Nashik", "state": "Maharashtra"},
        "languages": ["en"],
        "home": ["hero", "featured", "contact"],
        "listings": [{
            "id": "garden", "project": "Garden Court", "kind": "apartment", "configuration": "2 BHK",
            "carpet_sqft": 680, "locality": "College Road", "city": "Nashik", "status": "ready",
            "registration": {"number": "P51700031204", "authority": "MahaRERA", "website": "https://reg.example.test", "checked_on": "2026-12-10"},
            "registration_required": true, "featured": true
        }],
        "form": {"mode": "chausar"}
    });
    let saved = call(c, "sites.save", json!({"title": "Lotus Homes", "body": body})).await;
    let site = saved["site"]["id"].as_str().unwrap().to_owned();
    let texts = json!([
        {"key": "home.headline", "lang": "en", "text": "Homes near College Road"},
        {"key": "home.intro", "lang": "en", "text": "Explore homes in Nashik with their registration and floor area."}
    ]);
    call(c, "sites.texts_propose", json!({"site_id": site, "texts": texts})).await;
    call(c, "sites.texts_decide", json!({"site_id": site, "approve": true})).await;
    site
}

async fn candidate(c: &Ctx, site: &str) -> SitePublish {
    let built = call(c, "sites.build", json!({"site_id": site, "links_only": true})).await;
    assert_eq!(built["version"]["blocking"], 0, "{}", built["findings"]);
    let version = built["version"]["id"].as_str().unwrap();
    c.read(|db| review(db, c.workspace()?, site, version, c.k.now())).unwrap().input
}

#[tokio::test(flavor = "multi_thread")]
async fn a_nearly_full_disk_stops_a_new_website_but_not_a_correction_or_taking_it_offline() {
    let k = testkit::kernel(vec![Box::new(ContentModule), Box::new(SitesModule)]).await;
    let c = testkit::owner(&k);
    let site = website(&c).await;

    let first = candidate(&c, &site).await;
    let again = SitePublish {
        site_id: first.site_id.clone(),
        version_id: first.version_id.clone(),
        content: first.content.clone(),
        revision: first.revision.clone(),
    };
    let e = publish_with(c.clone(), first, Some(LOW_DISK - 1)).await.err().unwrap();
    assert_eq!(e.code, Code::NotAllowedNow, "{e:?}");
    assert!(call(&c, "sites.publication", json!({"site_id": site})).await["live"].is_null());

    // Once there is space, the same review still stands.
    let live = publish_with(c.clone(), again, Some(LOW_DISK)).await.unwrap();
    assert_eq!(live.live.unwrap().n, 1);

    let fixed = candidate(&c, &site).await;
    let live = publish_with(c.clone(), fixed, Some(0)).await.unwrap();
    assert_eq!(live.live.unwrap().n, 2);
    let off = call(&c, "sites.unpublish", json!({"site_id": site, "revision": live.revision})).await;
    assert!(off["live"].is_null());
}
