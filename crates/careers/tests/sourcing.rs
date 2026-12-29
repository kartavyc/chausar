//! Reading jobs: every supported board against saved shapes, health, dates, duplicates, closing.

mod common;
use chausar_kernel::{Code, DAY};
use common::site::Site;
use common::{HOUR, World, world};
use serde_json::{Value, json};

const GREENHOUSE: &str = "/greenhouse/v1/boards/orbitlabs/jobs";
async fn source(w: &World, url: &str) -> Value {
    w.ok(
        "careers.sources_add",
        json!({"company": "Orbit Labs", "company_domain": "orbitlabs.example", "url": url}),
    )
    .await
}
async fn sweep(w: &World, s: &Value) -> Value {
    w.ok("careers.sources_sweep", json!({"id": s["id"]})).await
}
async fn roles(w: &World) -> Vec<Value> {
    w.ok("careers.roles", json!({})).await.as_array().unwrap().clone()
}
fn boards(s: &Site) {
    s.put(GREENHOUSE, 200, include_str!("fixtures/greenhouse.json"));
    let lever: Vec<Value> = serde_json::from_str(&s.dated(include_str!("fixtures/lever.json"))).unwrap();
    // The board gives a hundred at a time, so the second page is asked for only when one is full.
    let many: Vec<Value> = (0..100)
        .map(|n| {
            let mut j = lever[0].clone();
            j["id"] = json!(format!("lev-{n:03}"));
            j["text"] = json!(format!("Product Manager {n}"));
            j["hostedUrl"] = json!(format!("https://jobs.lever.co/orbitlabs/lev-{n:03}"));
            j
        })
        .collect();
    s.put("/lever/v0/postings/orbitlabs?mode=json&limit=100&skip=0", 200, &json!(many).to_string());
    s.put("/lever/v0/postings/orbitlabs?mode=json&limit=100&skip=100", 200, &json!(lever[1..]).to_string());
    s.put("/ashby/posting-api/job-board/orbitlabs", 200, include_str!("fixtures/ashby.json"));
    s.put(
        "/sr/v1/companies/orbitlabs/postings?limit=100&offset=0",
        200,
        include_str!("fixtures/smartrecruiters_1.json"),
    );
    s.put(
        "/sr/v1/companies/orbitlabs/postings?limit=100&offset=2",
        200,
        include_str!("fixtures/smartrecruiters_2.json"),
    );
    for id in ["744001", "744002", "744003"] {
        s.put(
            &format!("/sr/v1/companies/orbitlabs/postings/{id}"),
            200,
            include_str!("fixtures/smartrecruiters_detail.json"),
        );
    }
    s.put("/workable/api/v1/widget/accounts/orbitlabs", 200, include_str!("fixtures/workable.json"));
    s.put("/recruitee/orbitlabs/api/offers/", 200, include_str!("fixtures/recruitee.json"));
}

#[tokio::test(flavor = "multi_thread")]
async fn every_board_is_read_with_dates_pages_and_text() {
    for (url, platform, pages) in [
        ("https://boards.greenhouse.io/orbitlabs", "greenhouse", 1),
        ("https://jobs.lever.co/orbitlabs", "lever", 2),
        ("https://jobs.ashbyhq.com/orbitlabs", "ashby", 1),
        ("https://careers.smartrecruiters.com/orbitlabs", "smartrecruiters", 2),
        ("https://apply.workable.com/orbitlabs/", "workable", 1),
        ("https://orbitlabs.recruitee.com", "recruitee", 1),
    ] {
        let (w, site) = World::with_site().await;
        boards(&site);
        let s = source(&w, url).await;
        assert_eq!(s["platform"], platform);
        let r = sweep(&w, &s).await;
        assert_eq!(
            (r["outcome"].clone(), r["pages"].clone(), r["complete"].clone()),
            (json!("read"), json!(pages), json!(true)),
            "{platform}: {r}"
        );
        assert!(r["added"].as_i64().unwrap() > 0, "{platform}: {r}");
        for role in roles(&w).await {
            assert!(role["posted_at"].as_i64().unwrap() >= w.now() - 30 * DAY, "{platform}: {role}");
            let full = w.ok("careers.role", json!({"id": role["id"]})).await;
            assert!(
                full["text"].as_str().is_some_and(|t| t.contains("roadmap") && !t.contains('<')),
                "{platform}: {full}"
            );
        }
        for (_, agent) in site.asked() {
            assert_eq!(
                agent, "Mozilla/5.0 (compatible; job-board-reader/1.0)",
                "a generic name, nothing about the owner"
            );
        }
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_careers_page_is_read_from_its_structured_data_and_robots_are_obeyed() {
    let (w, site) = World::with_site().await;
    site.put("/robots.txt", 200, "User-agent: *\nDisallow: /private\n");
    site.put("/careers", 200, include_str!("fixtures/careers_index.html"));
    site.put("/careers/senior-product-manager", 200, include_str!("fixtures/careers_job.html"));
    site.put("/careers/graph", 200, include_str!("fixtures/careers_graph.html"));
    site.put("/private/jobs/secret", 200, include_str!("fixtures/careers_job.html"));
    let s = source(&w, &format!("{}/careers", site.base)).await;
    let r = sweep(&w, &s).await;
    assert_eq!((r["added"].clone(), r["undated"].clone()), (json!(2), json!(1)), "{r}");
    let all = roles(&w).await;
    let spm = all.iter().find(|r| r["title"] == "Senior Product Manager").unwrap();
    assert_eq!(spm["salary_min"], json!({"minor": 280_000_000, "currency": "INR"}));
    assert_eq!(all.iter().find(|r| r["title"] == "Product Marketing Manager").unwrap()["remote"], "remote");
    let asked: Vec<String> = site.asked().into_iter().map(|a| a.0).collect();
    assert!(!asked.iter().any(|a| a.starts_with("/private")), "{asked:?}");
    let cover = w.ok("careers.sources_coverage", json!({})).await;
    assert_eq!(cover["undated"], 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn ac_017_a_board_is_swept_stored_closed_and_counted_when_it_fails() {
    let (w, site) = World::with_site().await;
    boards(&site);
    let s = source(&w, "https://boards.greenhouse.io/orbitlabs").await;
    w.later(1).await;
    let first = roles(&w).await;
    assert_eq!(first.len(), 3, "the fourth was posted forty days ago");
    assert!(first.iter().all(|r| r["posted_at"].is_i64() && r["platform"] == "greenhouse"));
    // One disappears.
    let mut feed: Value =
        serde_json::from_str(&site.dated(include_str!("fixtures/greenhouse.json"))).unwrap();
    let gone = feed["jobs"].as_array_mut().unwrap().remove(0)["title"].clone();
    // While the board itself says there are five, a list of four is a partial answer.
    site.put(GREENHOUSE, 200, &feed.to_string());
    w.later(7 * HOUR).await;
    assert_eq!(roles(&w).await.len(), 3);
    feed["meta"]["total"] = json!(4);
    site.put(GREENHOUSE, 200, &feed.to_string());
    w.later(7 * HOUR).await;
    let left = roles(&w).await;
    assert_eq!(left.len(), 2);
    assert!(left.iter().all(|r| r["title"] != gone));
    // A failure is counted and closes nothing.
    site.put(GREENHOUSE, 503, "{}");
    w.later(25 * HOUR).await;
    let now = w.ok("careers.sources", json!({})).await[0].clone();
    assert_eq!((now["state"].clone(), now["id"].clone()), (json!("failing"), s["id"].clone()));
    assert!(now["errors"].as_i64().unwrap() >= 1);
    assert_eq!(roles(&w).await.len(), 2);
    let cover = w.ok("careers.sources_coverage", json!({})).await;
    assert_eq!((cover["current"].clone(), cover["failing"].clone()), (json!(0), json!(1)));
    assert!(cover["not_covered"][0].as_str().unwrap().starts_with("Orbit Labs: not read."), "{cover}");
    // And it recovers by itself.
    site.put(GREENHOUSE, 200, &feed.to_string());
    w.later(25 * HOUR).await;
    assert_eq!(w.ok("careers.sources", json!({})).await[0]["state"], "active");
}

#[tokio::test(flavor = "multi_thread")]
async fn an_empty_list_is_read_twice_before_anything_is_closed() {
    let (w, site) = World::with_site().await;
    boards(&site);
    let s = source(&w, "https://boards.greenhouse.io/orbitlabs").await;
    sweep(&w, &s).await;
    site.put(GREENHOUSE, 200, "{\"jobs\": []}");
    w.k.clock().advance(HOUR);
    assert_eq!(sweep(&w, &s).await["outcome"], "error");
    assert_eq!(roles(&w).await.len(), 3);
    w.k.clock().advance(HOUR);
    assert_eq!(sweep(&w, &s).await["closed"], 3);
    assert!(roles(&w).await.is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn ac_018_a_human_check_pauses_the_site_and_is_never_worked_around() {
    let (w, site) = World::with_site().await;
    site.put("/jobs", 200, include_str!("fixtures/human_check.html"));
    let s = source(&w, &format!("{}/jobs", site.base)).await;
    let r = sweep(&w, &s).await;
    assert_eq!(r["outcome"], "blocked");
    let held = w.ok("careers.sources", json!({})).await[0].clone();
    assert_eq!(
        (held["state"].clone(), held["resume_at"].clone()),
        (json!("blocked"), json!(w.now() + 7 * DAY))
    );
    let cover = w.ok("careers.sources_coverage", json!({})).await;
    assert_eq!(cover["blocked"], 1);
    assert!(cover["not_covered"][0].as_str().unwrap().contains("blocked"), "{cover}");
    site.forget();
    for _ in 0..6 {
        w.later(DAY).await;
        sweep(&w, &s).await;
    }
    assert!(site.asked().is_empty(), "left alone for the whole week: {:?}", site.asked());
    // After the week the employer's own site goes first.
    w.k.db()
        .write(|tx| {
            Ok(tx.execute("UPDATE careers_companies SET careers_url=?", [format!("{}/own", site.base)])?)
        })
        .unwrap();
    site.put("/own", 200, include_str!("fixtures/careers_job.html"));
    w.later(DAY + 1).await;
    let asked: Vec<String> = site.asked().into_iter().map(|a| a.0).filter(|a| a != "/robots.txt").collect();
    assert_eq!(asked.first().map(String::as_str), Some("/own"), "{asked:?}");
    assert!(!asked.contains(&"/jobs".to_string()), "{asked:?}");
    let fallback = roles(&w).await;
    assert_eq!(fallback.len(), 1);
    assert_eq!(fallback[0]["platform"], "website");
    let detail = w.ok("careers.role", json!({"id": fallback[0]["id"]})).await;
    assert_eq!(detail["sightings"][0]["source_url"], format!("{}/own", site.base));
    assert_eq!(w.ok("careers.sources", json!({})).await[0]["state"], "active");
}

#[tokio::test(flavor = "multi_thread")]
async fn ac_021_the_same_job_in_three_places_is_one_role() {
    let w = world().await;
    let add = |url: &str, title: &str| json!({"company": "Orbit Labs", "company_domain": "orbitlabs.example", "title": title, "city": "Bengaluru", "url": url, "posted_on": "2026-01-03", "text": "Own the roadmap."});
    let a = w
        .ok(
            "careers.role_add",
            add(
                "https://www.linkedin.com/jobs/view/senior-product-manager-at-orbit-labs-3912345678?refId=x",
                "Senior Product Manager",
            ),
        )
        .await;
    let b = w
        .ok("careers.role_add", add("https://jobs-copy.example/j/77?utm_source=feed", "Sr. Product Manager"))
        .await;
    let c = w
        .ok(
            "careers.role_add",
            add("https://job-boards.greenhouse.io/orbitlabs/jobs/4001", "Senior Product Manager"),
        )
        .await;
    let d = w
        .ok(
            "careers.role_add",
            add("https://in.linkedin.com/jobs/view/3912345678/", "Senior Product Manager"),
        )
        .await;
    assert_eq!(
        (a["added"].clone(), b["added"].clone(), c["added"].clone(), d["added"].clone()),
        (json!(true), json!(false), json!(false), json!(false))
    );
    let all = roles(&w).await;
    assert_eq!(all.len(), 1);
    assert_eq!(
        all[0]["url"], "https://job-boards.greenhouse.io/orbitlabs/jobs/4001",
        "the employer's own system is the address"
    );
    assert_eq!(
        w.one::<i64>("SELECT count(*) FROM careers_postings"),
        3,
        "both LinkedIn addresses are one posting"
    );
    let job = w.ok("careers.role", json!({"id": all[0]["id"]})).await;
    let sightings = job["sightings"].as_array().unwrap();
    assert_eq!(sightings.len(), 3);
    assert!(sightings.iter().all(|s| s["source_url"].is_null()));
    for (on, why) in [("", "no usable posting date"), ("2025-11-01", "more than a month ago")] {
        let mut x = add("https://orbitlabs.example/jobs/old", "Data Analyst");
        x["posted_on"] = json!(on);
        let r = w.ok("careers.role_add", x).await;
        assert!(r["added"] == false && r["why"].as_str().unwrap().contains(why), "{r}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_board_keeps_distinct_requisitions_and_traces_an_edited_posting_link() {
    let (w, site) = World::with_site().await;
    let s = source(&w, "https://boards.greenhouse.io/orbitlabs").await;
    let post = |id: u64, url: &str| {
        json!({
            "id": id, "title": "Product Manager", "first_published": "{{-2}}",
            "absolute_url": url, "location": {"name": "Bengaluru"},
            "content": "Own the billing roadmap and planning process."
        })
    };
    let one = "https://job-boards.greenhouse.io/orbitlabs/jobs/4001";
    let two = "https://job-boards.greenhouse.io/orbitlabs/jobs/4002";
    let one_moved = "https://orbitlabs.example/openings/billing";
    let feed = |a| json!({"jobs": [post(4001, a), post(4002, two)]}).to_string();
    site.put(GREENHOUSE, 200, &feed(one));
    assert_eq!(sweep(&w, &s).await["added"], 2);
    let before = roles(&w).await;
    let first = before.iter().find(|r| r["url"] == one).unwrap();
    let second = before.iter().find(|r| r["url"] == two).unwrap();
    let copied = w
        .ok(
            "careers.role_add",
            json!({
                "company": "Orbit Labs", "company_domain": "orbitlabs.example",
                "title": "Product Manager", "city": "Bengaluru", "posted_on": "2026-01-03",
                "url": "https://boards.greenhouse.io/orbitlabs/jobs/4001?utm_source=share",
                "text": "Own the billing roadmap and planning process."
            }),
        )
        .await;
    assert_eq!(copied["added"], false);
    assert_eq!(copied["role"]["id"], first["id"]);
    assert_eq!(copied["role"]["revision"], first["revision"], "another sighting is not a revision");
    w.k.clock().advance(HOUR);
    site.put(GREENHOUSE, 200, &feed(one_moved));
    assert_eq!(sweep(&w, &s).await["closed"], 0);
    let edited = w.ok("careers.role", json!({"id": first["id"]})).await;
    assert_eq!(edited["url"], one_moved);
    assert!(edited["revision"].as_i64() > first["revision"].as_i64());
    assert!(roles(&w).await.iter().any(|r| r["id"] == second["id"] && r["url"] == two));
    let sightings = edited["sightings"].as_array().unwrap();
    let source_url = format!("{}{GREENHOUSE}?content=true", site.base);
    assert!(sightings.iter().any(|s| s["posting_url"] == one_moved
        && s["source_url"] == source_url
        && s["withdrawn_at"].is_null()));
    assert!(
        sightings
            .iter()
            .any(|s| s["posting_url"] == one && s["source_url"] == source_url && s["withdrawn_at"].is_i64())
    );
    assert!(sightings.iter().any(|s| s["source_url"].is_null()));
}

#[tokio::test(flavor = "multi_thread")]
async fn ac_022_an_old_role_that_is_gone_twice_closes_and_is_taken_back() {
    let (w, site) = World::with_site().await;
    let p = w.ready("Rhea Menon", "+447700900022").await;
    let q = w.ready("Sunil Das", "+447700900023").await;
    site.put("/jobs/pm", 200, "<html><body>Product Manager</body></html>");
    let r = w.ok("careers.role_add", json!({"company": "Orbit Labs", "company_domain": "orbitlabs.example", "title": "Product Manager", "city": "Bengaluru", "url": format!("{}/jobs/pm", site.base), "posted_on": "2026-01-03", "text": "You will own billing and payments."})).await["role"].clone();
    w.ok("careers.text_save", json!({"kind": "role_closed", "text": "{title} at {company} has closed."}))
        .await;
    w.grades("strong", &p.led);
    w.ok("careers.match", json!({"candidate_id": p.id})).await;
    w.ok("careers.shortlist_build", json!({"candidate_id": p.id})).await;
    w.grades("strong", &q.led);
    w.ok("careers.match", json!({"candidate_id": q.id})).await;
    w.calm().await;
    w.o.forget();
    site.put("/jobs/pm", 410, "");
    w.k.clock().advance(38 * DAY);
    w.ok("careers.roles_recheck", json!({})).await;
    let state = || w.one::<String>("SELECT state FROM careers_roles");
    assert_ne!(state(), "closed", "once could be a mistake");
    w.k.clock().advance(3 * HOUR);
    w.ok("careers.roles_recheck", json!({})).await;
    assert_eq!(state(), "closed");
    w.calm().await;
    assert_eq!(
        w.one::<i64>("SELECT count(*) FROM careers_opportunities WHERE state NOT IN ('closed','unsuitable')"),
        0
    );
    // The job's own words are in it, so the owner sees the message first.
    assert!(w.o.called("inbox.send").is_empty());
    w.answer("inbox.send", true).await;
    let told = w.o.called("inbox.send");
    let to: Vec<&Value> = told
        .iter()
        .filter(|m| m["text"].as_str().unwrap().contains("has closed"))
        .map(|m| &m["to"])
        .collect();
    assert_eq!(to, vec!["+447700900022"], "only the one who had seen {}: {told:?}", r["title"]);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_private_address_is_never_read() {
    let w = world().await;
    let s = source(&w, "http://169.254.169.254/latest/meta-data").await;
    let r = sweep(&w, &s).await;
    assert_eq!(r["outcome"], "error");
    assert_eq!(w.no("careers.role_add", json!({"company": "X", "company_domain": "x.example", "title": "T", "url": "file:///etc/passwd", "posted_on": "2026-01-03"})).await.code, Code::InvalidInput);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_failed_board_holds_matches_until_recovery_without_losing_the_candidates_choice() {
    let (w, site) = World::with_site().await;
    let p = w.ready("Sample Analyst", "+447700900051").await;
    w.prefer(&p.id, "freelance_only", json!(true), "सिर्फ़ फ्रीलांस काम चाहिए").await;
    w.prefer(&p.id, "worldwide_remote_only", json!(true), "दुनिया में कहीं से भी काम करना है").await;
    let s = source(&w, "https://jobs.lever.co/orbitlabs").await;
    let page = "/lever/v0/postings/orbitlabs";
    let job = |id: &str, kind: &str, location: &str| {
        json!({
            "id":id,"createdAt":w.now()-DAY,"text":"Product Manager",
            "categories":{"commitment":kind,"location":location},
            "hostedUrl": format!("https://jobs.lever.co/orbitlabs/{id}"),
            "workplaceType":"remote","descriptionPlain":"Own billing and payments for freelance teams.",
            "salaryRange":{"min":"15000.50","interval":"per-year-salary","currency":"USD"}
        })
    };
    let jobs = json!([
        job("regional", "Contract", "Remote, US"),
        job("staff", "Full-time", "Worldwide"),
        job("side", "Contract", "Remote - Worldwide"),
        job("unknown", "Contract", "Remote")
    ]);
    site.put(page, 200, &jobs.to_string());
    assert_eq!(sweep(&w, &s).await["added"], 4);
    let role = roles(&w).await.into_iter().find(|r| r["url"].as_str().unwrap().ends_with("/side")).unwrap();
    assert_eq!(role["salary_min"]["minor"], 1_500_050);
    assert!(role["salary_max"].is_null());
    let d = w.ok("careers.role", json!({"id":role["id"]})).await;
    assert!(d["text"].as_str().unwrap().contains("Employment type: Contract"));
    assert_eq!(d["sightings"].as_array().unwrap().len(), 1);
    let run = json!({"candidate_id":p.id});
    site.put(page, 404, "{}");
    let failure = sweep(&w, &s).await;
    assert_eq!(failure["outcome"], "error");
    assert!(failure["error"].as_str().unwrap().contains("careers link"), "{failure}");
    let m = w.ok("careers.match", run.clone()).await;
    assert_eq!(m["left_out"]["unverified"], 4, "{m}");
    assert_eq!(roles(&w).await.len(), 4);
    assert!(w.o.called("agents.ask").is_empty());
    site.put(page, 200, &jobs.to_string());
    assert_eq!(sweep(&w, &s).await["added"], 0);
    w.grades("good", &p.led);
    let m = w.ok("careers.match", run.clone()).await;
    assert_eq!(m["left_out"]["worldwide"], 2, "{m}");
    assert_eq!(m["left_out"]["contract"], 1, "{m}");
    assert_eq!(m["graded"], 1, "{m}");
    let l = w.ok("careers.shortlist_build", run.clone()).await;
    assert_eq!(l["roles"][0]["role_id"], role["id"], "{l}");
    assert_eq!(w.ok("careers.applications", run.clone()).await, json!([]));
    let pref = w.prefer(&p.id, "remote_ok", json!(false), "I no longer want remote work.").await;
    assert_eq!(pref["removed_roles"], 1, "{pref}");
    assert_eq!(w.ok("careers.shortlist", run).await, json!([]));
}

#[tokio::test(flavor = "multi_thread")]
async fn deadlines_retract_a_listing_and_an_invalid_board_cannot_reassign_an_employer() {
    let (w, site) = World::with_site().await;
    for bad in [
        "https://jobs.lever.co/",
        "https://boards.greenhouse.io/embed/job_board?notfor=wrong",
        "https://user@jobs.lever.co/mistake",
    ] {
        let e = w
            .no("careers.sources_add", json!({"company":"Other","company_domain":"other.example","url":bad}))
            .await;
        assert_eq!(e.code, Code::InvalidInput);
        assert!(e.recovery.is_some());
    }
    assert!(site.asked().is_empty());
    let url = "https://boards.greenhouse.io/orbitlabs";
    let s = source(&w, url).await;
    let err = w
        .no("careers.sources_add", json!({"company":"Other","company_domain":"other.example","url":url}))
        .await;
    assert_eq!(err.code, Code::Conflict);
    let job = json!({"id":1,"title":"Analyst","absolute_url":"https://boards.greenhouse.io/orbitlabs/jobs/1","first_published":"{{-1}}","application_deadline":"{{+1}}"});
    site.put(GREENHOUSE, 200, &json!({"jobs":[job]}).to_string());
    assert_eq!(sweep(&w, &s).await["added"], 1);
    w.k.clock().advance(2 * DAY);
    assert_eq!(sweep(&w, &s).await["closed"], 1);
    assert!(roles(&w).await.is_empty());
    let home = format!("{}/jobs", site.base);
    site.put("/robots.txt", 200, "");
    site.put("/jobs", 200, &include_str!("fixtures/careers_job.html").replace("{{day+20}}", "{{day-2}}"));
    let website = source(&w, &home).await;
    assert_eq!(sweep(&w, &website).await["added"], 0);
    assert!(roles(&w).await.is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn editing_a_posting_removes_its_old_grade_before_the_candidate_answers() {
    let (w, site) = World::with_site().await;
    let p = w.ready("Sample Reader", "+447700900053").await;
    let s = source(&w, "https://boards.greenhouse.io/orbitlabs").await;
    let listing = |text: &str| {
        json!({"jobs":[{
            "id":7,"title":"Product Manager","location":{"name":"Bengaluru"},
            "absolute_url":"https://boards.greenhouse.io/orbitlabs/jobs/7",
            "first_published":"{{-2}}","content":text
        }]})
        .to_string()
    };
    site.put(GREENHOUSE, 200, &listing("Own billing and payments."));
    sweep(&w, &s).await;
    let run = json!({"candidate_id":p.id});
    w.grades("strong", &p.led);
    w.ok("careers.match", run.clone()).await;
    let first = w.ok("careers.shortlist_build", run.clone()).await;
    let id = &first["roles"][0]["id"];
    site.put(GREENHOUSE, 200, &listing("Lead a new team."));
    sweep(&w, &s).await;
    let o = w.ok("careers.opportunity", json!({"id":id})).await;
    assert_eq!(o["state"], "found");
    assert!(o["grade"].is_null());
    assert_eq!(o["reasons"], json!([]));
    assert_eq!(w.ok("careers.shortlist", run.clone()).await, json!([]));
    assert_eq!(w.ok("careers.match", run).await["graded"], 1);
    let after = w.ok("careers.opportunity", json!({"id":id})).await;
    assert_eq!(after["grade"], "stretch", "the old quotation no longer supports a strong match");
}
