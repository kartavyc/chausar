//! A website made by the whole engine from records and approved texts: the four designs, what the
//! checks stop, who may decide what, and the handover as a folder in Files. Each protection has a
//! line here that fails when it is taken out (`docs/handover/websites.md` lists which).
use chausar_kernel::testkit::{self, agent, owner};
use chausar_kernel::{Code, Ctx, Kernel};
use serde_json::{Value, json};

async fn call(c: &Ctx, op: &str, input: Value) -> Value {
    c.call(op, input).await.unwrap_or_else(|e| panic!("{op}: {e:?}"))
}

/// An agent's write waits for the owner, who reads it and says yes; then it runs as asked.
async fn agent_asks(k: &Kernel, a: &Ctx, op: &str, input: Value) -> Value {
    let e = a.call(op, input).await.unwrap_err();
    assert_eq!(e.code, Code::ApprovalRequired, "{op}: {}", e.message);
    let c = owner(k);
    let all = call(&c, "approvals.list", json!({})).await;
    let q =
        all.as_array().unwrap().iter().find(|q| q["state"] == "pending" && q["tool"] == op).cloned().unwrap();
    call(&c, "approvals.answer", json!({"id": q["id"], "approve": true, "seen": q["facts"]["bound"]})).await;
    for _ in 0..250 {
        let got = call(&c, "approvals.get", json!({"id": q["id"]})).await;
        if got["state"] != "approved" {
            return got;
        }
        tokio::time::sleep(std::time::Duration::from_millis(40)).await;
    }
    panic!("{op} still running");
}

fn blocking(v: &Value) -> Vec<String> {
    v["findings"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|f| f["level"] == "blocking")
        .map(|f| format!("{}: {}", f["code"].as_str().unwrap(), f["problem"].as_str().unwrap()))
        .collect()
}

/// A photo of a few hundred pixels, drawn here: a PNG with its deflate stored, so no image library
/// is needed. Light sky over a darker ground, like a building's photo at a glance.
fn photo(w: u32, h: u32) -> Vec<u8> {
    fn crc(bytes: &[u8]) -> u32 {
        let mut c = !0u32;
        for b in bytes {
            c ^= *b as u32;
            for _ in 0..8 {
                c = if c & 1 == 1 { 0xEDB8_8320 ^ (c >> 1) } else { c >> 1 };
            }
        }
        !c
    }
    fn chunk(out: &mut Vec<u8>, kind: &[u8], data: &[u8]) {
        out.extend((data.len() as u32).to_be_bytes());
        let mut body = kind.to_vec();
        body.extend(data);
        out.extend(&body);
        out.extend(crc(&body).to_be_bytes());
    }
    let mut raw = vec![];
    for y in 0..h {
        raw.push(0);
        for x in 0..w {
            let sky = y < h * 3 / 5;
            let t = (x * 255 / w) as u8;
            raw.extend(if sky { [150, 190, 230 - t / 8] } else { [90 + t / 6, 110, 80] });
        }
    }
    let mut z = vec![0x78, 0x01];
    for (i, part) in raw.chunks(65_535).enumerate() {
        let last = (i + 1) * 65_535 >= raw.len();
        z.push(last as u8);
        z.extend((part.len() as u16).to_le_bytes());
        z.extend((!(part.len() as u16)).to_le_bytes());
        z.extend(part);
    }
    let (mut a, mut b) = (1u32, 0u32);
    for x in &raw {
        a = (a + *x as u32) % 65_521;
        b = (b + a) % 65_521;
    }
    z.extend(((b << 16) | a).to_be_bytes());
    let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
    let mut ihdr = w.to_be_bytes().to_vec();
    ihdr.extend(h.to_be_bytes());
    ihdr.extend([8, 2, 0, 0, 0]);
    chunk(&mut out, b"IHDR", &ihdr);
    chunk(&mut out, b"IDAT", &z);
    chunk(&mut out, b"IEND", &[]);
    out
}

fn reg(n: &str) -> Value {
    json!({"number": n, "authority": "MahaRERA", "website": "https://maharera.maharashtra.gov.in", "checked_on": "2026-12-10"})
}

/// An invented broker in Nashik: two listings with registrations, one without, and a testimonial
/// that names the note it came from.
fn body(style: &str, photo_id: &str) -> Value {
    json!({
        "business": {"name": "Godavari Homes", "phone": "+91 90000 55501", "whatsapp": "+91 90000 55501",
                     "email": "enquiry@godavari-homes.test", "office": "College Road, Nashik", "city": "Nashik",
                     "state": "Maharashtra", "agent_registration": reg("A51700000882")},
        "languages": ["en", "hi"],
        "design": {"style": style, "brand": "#7A3B1D"},
        "home": ["hero", "featured", "about", "claims", "contact"],
        "listings": [
            {"id": "gangapur-2bhk", "project": "Riverside Court", "kind": "apartment", "configuration": "2 BHK", "carpet_sqft": 690,
             "price": {"minor": 640_000_000i64, "currency": "INR"}, "locality": "Gangapur Road", "city": "Nashik", "status": "ready",
             "registration": reg("P51700031204"), "registration_required": true,
             "photos": [{"asset_id": photo_id, "room": "exterior"}], "amenities": ["lift", "parking"], "featured": true},
            {"id": "indira-3bhk", "project": "Vineyard Park", "kind": "apartment", "configuration": "3 BHK", "carpet_sqft": 1010,
             "price": {"minor": 1_050_000_000i64, "currency": "INR"}, "locality": "Indira Nagar", "city": "Nashik", "status": "under_construction",
             "possession": "2027-11", "registration": reg("P51700040077"), "registration_required": true, "amenities": ["lift", "security"], "featured": true},
            {"id": "pathardi-1bhk", "project": "Pathardi Greens", "kind": "apartment", "configuration": "1 BHK", "carpet_sqft": 430,
             "price": {"minor": 310_000_000i64, "currency": "INR"}, "locality": "Pathardi", "city": "Nashik", "status": "new_launch",
             "registration_required": true, "amenities": ["parking"]}
        ],
        "claims": [{"id": "meena", "kind": "testimonial", "source": {"type": "business.note", "id": "note_feedback_4", "title": "Feedback, October"}, "by": "Meena, Gangapur Road"}],
        "form": {"mode": "chausar", "asks": ["budget", "visit"],
                 "budget_bands": [{"minor": 500_000_000i64, "currency": "INR"}, {"minor": 1_000_000_000i64, "currency": "INR"}]},
        "domain": "www.godavari-homes.test"
    })
}

fn texts() -> Value {
    json!([
        {"key": "home.headline", "lang": "en", "text": "Flats in Nashik, each with its registration shown"},
        {"key": "home.headline", "lang": "hi", "text": "नाशिक में फ़्लैट, हर एक का रजिस्ट्रेशन साथ में"},
        {"key": "home.intro", "lang": "en", "text": "We help families buy flats on Gangapur Road and in Indira Nagar. Each listing gives its RERA number, carpet area and price."},
        {"key": "home.intro", "lang": "hi", "text": "हम गंगापुर रोड और इंदिरा नगर में परिवारों को फ़्लैट खरीदने में मदद करते हैं। हर लिस्टिंग पर RERA नंबर, कार्पेट एरिया और कीमत दी है।"},
        {"key": "about.body", "lang": "en", "text": "Godavari Homes is two people on College Road. We show you the registration page before you pay anything."},
        {"key": "about.body", "lang": "hi", "text": "गोदावरी होम्स कॉलेज रोड पर दो लोगों की टीम है। कुछ भी देने से पहले हम आपको रजिस्ट्रेशन का पेज दिखाते हैं।"},
        {"key": "claim.meena", "lang": "en", "text": "They told us plainly which flat would be late, and it was."},
        {"key": "claim.meena", "lang": "hi", "text": "उन्होंने साफ़ बताया कि कौन सा फ़्लैट देर से मिलेगा, और वैसा ही हुआ।"}
    ])
}

async fn file_text(c: &Ctx, path: &str) -> String {
    let r = call(c, "files.read", json!({"path": path})).await;
    r["text"].as_str().unwrap_or_else(|| panic!("{path} has no text: {r}")).to_string()
}

#[tokio::test(flavor = "multi_thread")]
async fn records_become_a_site_in_four_designs_that_is_checked_and_handed_over_as_a_folder() {
    let k = testkit::kernel(chausar_engine::modules()).await;
    let c = owner(&k);
    let a = agent(&k, "agt_websites");
    let pic = call(
        &c,
        "content.asset_import",
        json!({"base64": base64_of(&photo(640, 400)), "name": "Riverside.png",
               "rights": {"licence": "owned", "owner": "Godavari Homes", "uses": ["web"]}}),
    )
    .await;
    let pic = pic["asset"]["id"].as_str().unwrap().to_string();
    call(&c, "sites.form_address", json!({"address": "https://enquiries.godavari-homes.test"})).await;

    // The owner keeps the record; an agent proposes the words, which the owner reads before they
    // are even stored. Proposed is not approved: nothing of it is on a page yet.
    let s = call(&c, "sites.save", json!({"title": "Godavari Homes", "body": body("plain", &pic)})).await;
    let id = s["site"]["id"].as_str().unwrap().to_string();
    let asked = agent_asks(&k, &a, "sites.texts_propose", json!({"site_id": &id, "texts": texts()})).await;
    assert!(
        asked.to_string().contains("each with its registration shown"),
        "the yes showed the words: {asked}"
    );
    let first = call(&c, "sites.build", json!({"site_id": &id})).await;
    let stops = blocking(&first);
    assert!(stops.iter().any(|f| f.contains("home.headline")), "proposed is not approved: {stops:?}");
    let refused = c.call("sites.handover", json!({"site_id": &id})).await.unwrap_err();
    assert_eq!(refused.code, Code::NotAllowedNow, "{refused:?}");

    // Only a person approves; the agent's own yes is refused, and so is going back, looking and the form.
    for (op, input) in [
        ("sites.texts_decide", json!({"site_id": &id, "approve": true})),
        ("sites.restore", json!({"site_id": &id, "n": 1})),
        ("sites.preview", json!({"site_id": &id})),
        ("sites.form", json!({"site_id": &id, "on": false})),
        ("sites.form_address", json!({"address": "https://elsewhere.test"})),
    ] {
        let e = a.call(op, input).await.expect_err(op);
        assert_eq!(e.code, Code::Denied, "{op}: {e:?}");
    }
    call(&c, "sites.texts_decide", json!({"site_id": &id, "approve": true})).await;

    // Four designs from the same record: each builds clean, and each looks different.
    let mut css = vec![];
    for style in ["plain", "ledger", "courtyard", "tower"] {
        call(&c, "sites.save", json!({"site_id": &id, "title": "Godavari Homes", "body": body(style, &pic)}))
            .await;
        let b = call(&c, "sites.build", json!({"site_id": &id, "note": style})).await;
        assert_eq!(blocking(&b), Vec::<String>::new(), "{style}");
        let n = b["version"]["n"].as_i64().unwrap();
        let v = call(&c, "sites.version", json!({"site_id": &id, "n": n})).await;
        let f = v["files"].as_array().unwrap();
        let sha = |p: &str| {
            f.iter()
                .find(|x| x["path"] == p)
                .map(|x| x["sha"].clone())
                .unwrap_or_else(|| panic!("{style} has no {p}"))
        };
        css.push(sha("style.css"));
        for p in [
            "index.html",
            "hi/index.html",
            "listings/gangapur-2bhk.html",
            "privacy.html",
            "robots.txt",
            "sitemap.xml",
        ] {
            sha(p);
        }
        assert!(
            f.iter().any(|x| x["path"].as_str().unwrap().starts_with("img/")),
            "{style}: the photo is made ready"
        );
        assert!(
            !f.iter().any(|x| x["path"].as_str().unwrap().contains("pathardi")),
            "{style}: no page for a flat without its registration"
        );
    }
    css.dedup();
    assert_eq!(css.len(), 4, "four designs, four stylesheets");

    // Words a person has not approved are left out, even where a page could do without them.
    agent_asks(&k, &a, "sites.texts_propose", json!({"site_id": &id, "texts": [{"key": "listing.indira-3bhk.description", "lang": "en", "text": "A corner 3 BHK with a festive offer this week"}]})).await;
    let waiting = call(&c, "sites.build", json!({"site_id": &id})).await;
    assert_eq!(blocking(&waiting), Vec::<String>::new());
    assert_eq!(waiting["version"]["n"], 6);

    // A claim the agent slips in after the yes is stopped by the checks, approved or not.
    agent_asks(&k, &a, "sites.texts_propose", json!({"site_id": &id, "texts": [{"key": "home.intro", "lang": "en", "text": "MahaRERA approved flats with guaranteed returns."}]})).await;
    call(&c, "sites.texts_decide", json!({"site_id": &id, "approve": true})).await;
    let bad = call(&c, "sites.build", json!({"site_id": &id})).await;
    assert!(blocking(&bad).iter().any(|f| f.starts_with("forbidden_claim")), "{:?}", blocking(&bad));
    assert!(c.call("sites.handover", json!({"site_id": &id})).await.is_err());

    // The version that passed, handed over: a folder and a zip in Files, readable without Chausar.
    let h = call(&c, "sites.handover", json!({"site_id": &id, "n": 6})).await;
    let dir = h["folder"].as_str().unwrap().to_string();
    assert_eq!(dir, "Websites/godavari-homes/v6");
    let home = file_text(&c, &format!("{dir}/site/index.html")).await;
    for must in ["Godavari Homes", "+91 90000 55501", "P51700031204", "₹64 lakh", "lang=\"en\""] {
        assert!(home.contains(must), "index.html lacks {must}");
    }
    let scripts: Vec<&str> = home.match_indices("<script").map(|(i, _)| &home[i..i + 40]).collect();
    assert!(
        scripts.iter().all(|s| s.starts_with("<script type=\"application/ld+json\">")),
        "only structured data, no program: {scripts:?}"
    );
    assert!(home.contains("RealEstateAgent"), "structured data names the business");
    assert!(!home.contains("Pathardi"), "a flat without its registration is held back");
    assert!(!home.contains("guaranteed"), "the version handed over is the one that passed");
    let flat = file_text(&c, &format!("{dir}/site/listings/indira-3bhk.html")).await;
    assert!(flat.contains("P51700040077") && !flat.contains("festive"), "only approved words are on a page");
    let contact = file_text(&c, &format!("{dir}/site/contact.html")).await;
    assert!(
        contact.contains("action=\"https://enquiries.godavari-homes.test/f/"),
        "the form sends to this Chausar"
    );
    let hi = file_text(&c, &format!("{dir}/site/hi/index.html")).await;
    assert!(hi.contains("lang=\"hi\"") && hi.contains("नाशिक में फ़्लैट"));
    let readme = file_text(&c, &format!("{dir}/HANDOVER.txt")).await;
    assert!(
        readme.contains("Godavari Homes") && readme.contains("enquiries.godavari-homes.test"),
        "{readme}"
    );
    file_text(&c, &format!("{dir}/CHECKS.txt")).await;
    let zip = call(&c, "files.read", json!({"path": h["zip_path"].as_str().unwrap()})).await;
    assert!(zip.to_string().contains("godavari-homes-v6.zip"), "{zip}");
    let site = call(&c, "sites.get", json!({"site_id": &id})).await;
    assert_eq!(
        site["site"]["state"], "draft",
        "the newest version did not pass, so the site is not delivered"
    );
}

fn base64_of(b: &[u8]) -> String {
    use base64::Engine;
    base64::engine::general_purpose::STANDARD.encode(b)
}
