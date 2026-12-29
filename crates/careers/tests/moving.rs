//! Bringing records over from the old service: invented people in databases built to its layout,
//! with the real outreach module holding the consent record and the do-not-contact list.

mod common;
use chausar_kernel::{Code, DAY};
use common::hermes::{self, Hermes, ago, n, t};
use common::moves::{bring, check, desk, table};
use common::{HOUR, World};
use serde_json::json;
use std::collections::BTreeMap;

/// Rows in every table this module and outreach keep.
fn sizes(w: &World) -> BTreeMap<String, i64> {
    let names: String = w.one("SELECT group_concat(name) FROM sqlite_master WHERE type='table' AND (name LIKE 'careers_%' OR name LIKE 'consent%' OR name LIKE 'suppression%')");
    names.split(',').map(|t| (t.to_string(), w.one(&format!("SELECT count(*) FROM {t}")))).collect()
}
fn ids(h: &Hermes) -> Vec<(String, String)> {
    let mut v: Vec<_> = std::fs::read_dir(h.path())
        .unwrap()
        .map(|f| f.unwrap().path())
        .map(|p| {
            (
                p.file_name().unwrap().to_string_lossy().into_owned(),
                format!(
                    "{:?}",
                    chausar_careers::text::sha(&String::from_utf8_lossy(&std::fs::read(&p).unwrap()))
                ),
            )
        })
        .collect();
    v.sort();
    v
}

#[tokio::test(flavor = "multi_thread")]
async fn a_check_reports_every_row_and_changes_nothing() {
    let (w, _) = desk().await;
    let h = hermes::service();
    let (before, files) = (sizes(&w), ids(&h));
    let i = check(&w, &h).await;
    assert_eq!(i["state"], "checked");
    let r = &i["report"];
    for x in r["tables"].as_array().unwrap() {
        let sum: i64 = ["added", "merged", "left_out", "ask_first", "already", "updated", "changed"]
            .iter()
            .map(|k| x[k].as_i64().unwrap())
            .sum();
        assert_eq!(x["rows"], sum, "{x}");
        let why: i64 = x["reasons"].as_object().unwrap().values().map(|v| v.as_i64().unwrap()).sum();
        assert_eq!(
            x["left_out"].as_i64().unwrap() + x["ask_first"].as_i64().unwrap(),
            why,
            "every row left behind has a reason: {x}"
        );
        assert_eq!(x["matches"], true);
        assert_eq!(x["checksum"].as_str().unwrap().len(), 64);
    }
    assert_eq!(table(&i, "case.members")["rows"], 8);
    assert_eq!(table(&i, "case.members")["added"], 4);
    assert_eq!(
        r["safety"]["blocks"], 8,
        "four on the list, one complaint, three people who stopped: {}",
        r["safety"]
    );
    assert_eq!(r["safety"]["blocks_checked"], 0, "nothing was written yet");
    let mut after = sizes(&w);
    assert_eq!(after.insert("careers_imports".into(), 0), Some(1));
    assert_eq!(before, after, "a check leaves nothing but its own report");
    assert_eq!(files, ids(&h), "the copies are only read");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_second_import_adds_nothing() {
    let (w, _) = desk().await;
    let h = hermes::service();
    let files = ids(&h);
    let first = bring(&w, &h).await;
    assert!(first["report"]["new_rows"].as_i64().unwrap() > 60, "{first}");
    let before = sizes(&w);
    let again = bring(&w, &h).await;
    assert_eq!(again["report"]["new_rows"], 0);
    for x in again["report"]["tables"].as_array().unwrap() {
        assert_eq!(x["already"], x["rows"], "{x}");
    }
    // The same import run a second time, as after a crash just before it was marked done.
    w.ok("careers.import_apply", json!({"id": first["id"]})).await;
    w.calm().await;
    let mut after = sizes(&w);
    assert_eq!(after.insert("careers_imports".into(), 1), Some(2));
    assert_eq!(before, after);
    for x in again["report"]["tables"].as_array().unwrap() {
        assert_eq!(x["checksum"], table(&first, x["table"].as_str().unwrap())["checksum"]);
    }
    assert_eq!(files, ids(&h));
}

#[tokio::test(flavor = "multi_thread")]
async fn blocks_and_consent_come_first() {
    let (w, _) = desk().await;
    let h = hermes::service();
    let i = bring(&w, &h).await;
    assert_eq!(i["report"]["safety"]["blocks_checked"], i["report"]["safety"]["blocks"]);
    let no = [
        "someone@sub.quiet.example",
        "stop@one.example",
        "a@loud.example",
        "+447700900199",
        "angry@plain.example",
        "+447700900102",
        "+447700900108",
        "+447700900122",
    ];
    let v = w.ok("suppression.check", json!({"addresses": no})).await;
    for a in v.as_array().unwrap() {
        assert_eq!(a["suppressed"], true, "{a}");
    }
    let may = |who: &str| json!({"address": who, "purpose": "service", "channel": "whatsapp"});
    let asha = w.ok("consent.check", may("+447700900101")).await;
    assert_eq!(asha["allowed"], true, "{asha}");
    assert_eq!(asha["record"]["evidence"]["version"], "v3");
    assert!(
        asha["record"]["evidence"]["text"].as_str().unwrap().starts_with("Keep me on the list"),
        "word for word: {asha}"
    );
    assert_eq!(
        asha["record"]["evidence"]["at"],
        chausar_careers::time::parse_text(&ago(19)).unwrap(),
        "not given a new date"
    );
    assert_eq!(w.ok("consent.check", may("+447700900102")).await["withdrawn"], true);
    // Eli was moved along, but nobody wrote down that he agreed. That is not agreement.
    assert_eq!(w.ok("consent.check", may("+447700900105")).await["allowed"], false);
    assert_eq!(w.one::<Option<i64>>("SELECT consent_at FROM careers_candidates WHERE ref='m_eli'"), None);
    assert_eq!(w.one::<i64>("SELECT count(*) FROM careers_flags f JOIN careers_candidates c ON c.id=f.candidate_id WHERE c.ref='m_eli' AND f.kind='consent'"), 1);
    // Every block was on the list before the first person was.
    let (block, person) = (
        w.one::<i64>("SELECT max(seq) FROM events WHERE topic LIKE 'suppression%' OR topic='consent'"),
        w.one::<i64>("SELECT min(seq) FROM events WHERE topic='careers_candidates'"),
    );
    assert!(block < person, "{block} {person}");
}

#[tokio::test(flavor = "multi_thread")]
async fn people_who_must_not_come_over_stay_behind() {
    let (w, _) = desk().await;
    let h = hermes::service();
    let i = bring(&w, &h).await;
    let here: String =
        w.one("SELECT group_concat(ref) FROM (SELECT ref FROM careers_candidates ORDER BY ref)");
    assert_eq!(here, "m_asha,m_eli,m_farah,m_gita");
    let why = &table(&i, "case.members")["reasons"];
    assert_eq!(why["they asked to stop"], 2, "{why}");
    assert_eq!(why["closed more than 183 days ago"], 1);
    assert_eq!(
        i["report"]["ask_first"],
        json!([["m_dina", "the old service has a note about them: under 18"]])
    );
    for gone in ["Bela", "Chetan", "Dina", "Ivan", "Kofi", "Lena", "Mira", "17"] {
        let at = w.holding(&format!("{gone} "));
        assert!(at.is_empty(), "{gone} is in {at:?}");
    }
    // Things that are never carried over, whoever they belong to.
    for secret in ["secret-old-token", "nango-secret", "private email body", "private chat message", "a.ogg"]
    {
        let at = w.holding(secret);
        assert!(at.is_empty(), "{secret} is in {at:?}");
    }
    // Somebody erased or stopped cannot be taken on again by mistake.
    assert_eq!(w.one::<i64>("SELECT count(*) FROM careers_tombstones"), 3);
    let e = w.no("careers.candidate_create", json!({"name": "Bela Dey", "phone": "+447700900102"})).await;
    assert_eq!(e.code, Code::Conflict);
    // The open question about Dina still reaches the owner, without her words.
    let f = w.flags("under_18").await;
    assert_eq!(f.len(), 1);
    assert!(f[0]["summary"].as_str().unwrap().contains("m_dina"), "{f:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn one_old_status_becomes_three_records() {
    let (w, _) = desk().await;
    let h = hermes::service();
    let i = bring(&w, &h).await;
    let state = |company: &str| {
        w.one::<String>(&format!("SELECT state||coalesce(' '||close_reason,'') FROM careers_opportunities WHERE company='{company}' AND candidate_id=(SELECT id FROM careers_candidates WHERE ref='m_asha') ORDER BY created_at LIMIT 1"))
    };
    assert_eq!(
        state("Orbit Labs"),
        "working",
        "two people there about one job, and the furthest along counts"
    );
    assert_eq!(state("Plain Co"), "working");
    assert_eq!(state("Lost Co"), "closed lost");
    assert_eq!(state("Sleepy Co"), "resting");
    assert_eq!(table(&i, "case.targets")["merged"], 1);
    assert_eq!(table(&i, "case.targets")["reasons"]["its status \"marinating\" is not known here"], 1);
    // What she says she did is not a receipt.
    let apps: String = w.one("SELECT group_concat(o.company||' '||a.state) FROM careers_applications a JOIN careers_opportunities o ON o.id=a.opportunity_id");
    assert_eq!(apps, "Plain Co reported");
    let sent: String = w.one("SELECT group_concat(step||' '||kind||' '||provider_id||' '||thread_id, '; ') FROM (SELECT * FROM careers_sends ORDER BY step)");
    assert_eq!(sent, "1 first g11 th_m_asha; 2 follow_up g12 th_m_asha");
    assert_eq!(w.one::<i64>("SELECT count(*) FROM careers_sends WHERE opportunity_id IS NOT NULL"), 2);
    assert_eq!(w.one::<i64>("SELECT count(*) FROM careers_replies"), 1);
    // The old service shut rested roles for good. Here the rest ends.
    assert_eq!(state("Rested Co"), "resting");
    w.later(HOUR).await;
    assert_eq!(state("Rested Co"), "eligible");
    w.later(31 * DAY).await;
    assert_eq!(state("Sleepy Co"), "eligible");
}

#[tokio::test(flavor = "multi_thread")]
async fn preferences_employers_and_clocks_keep_their_meaning() {
    let (w, _) = desk().await;
    let h = hermes::service();
    let i = bring(&w, &h).await;
    let id = |who: &str| w.one::<String>(&format!("SELECT id FROM careers_candidates WHERE ref='{who}'"));
    let asha = w.ok("careers.candidate", json!({"id": id("m_asha")})).await;
    let wants = w.ok("careers.candidate_preferences", json!({"id": id("m_asha")})).await;
    assert!(wants.to_string().contains("\"minor\":245000000"), "24.5 lakh a year: {wants}");
    assert_eq!(
        w.one::<i64>("SELECT count(*) FROM careers_constraints WHERE source='import' AND explicit=0"),
        7,
        "one for each thing the old record said, none of it her own words here: {wants}"
    );
    assert_eq!(
        w.one::<i64>("SELECT count(*) FROM careers_constraints WHERE slot='notice_days' AND value='60'"),
        1
    );
    // What does not fit is asked about, never dropped.
    let left = w.todos("old_preferences").await;
    assert_eq!(left.len(), 1);
    assert_eq!(left[0]["data"], json!({"icp": "fintech", "levels": ["senior", "wizard"]}));
    // A tap on the old page was her own answer, so it holds everywhere.
    assert_eq!(
        w.one::<String>("SELECT value FROM careers_constraints WHERE source='page' AND explicit=1"),
        "\"Shiny Co\""
    );
    assert_eq!(
        w.one::<String>("SELECT state FROM careers_opportunities WHERE company='Shiny Co'"),
        "declined"
    );
    assert_eq!(
        w.one::<i64>("SELECT count(*) FROM careers_opportunities WHERE company='Calm Co'"),
        0,
        "she took that answer back"
    );
    assert_eq!(w.one::<i64>("SELECT count(*) FROM careers_opportunities WHERE title='Product Analyst' AND interested_at IS NOT NULL"), 1);
    assert!(
        asha.to_string().contains("zenith-group.example") && asha.to_string().contains("zenith.example"),
        "{asha}"
    );
    // Eli said he has no employer. Nobody knows about Farah, so nothing can go out for her.
    assert!(
        w.one::<Option<i64>>("SELECT employer_none_at FROM careers_candidates WHERE ref='m_eli'").is_some()
    );
    let farah = w.ok("careers.candidate", json!({"id": id("m_farah")})).await;
    assert_eq!(farah["candidate"]["employers"]["known"], false, "{farah}");
    assert_eq!(farah["candidate"]["clock"], "paused", "{farah}");
    assert_eq!(farah["history"][0]["reason"], "brought over from the old service", "{farah}");
    assert_eq!(w.one::<i64>("SELECT remaining FROM careers_clocks WHERE reason LIKE 'travelling%'"), 2 * DAY);
    assert_eq!(w.one::<i64>("SELECT deadline_at FROM careers_candidates WHERE ref='m_eli'"), w.now() + DAY);
    // Agreement to send without asking does not carry over, and neither does an approval.
    assert_eq!(w.one::<String>("SELECT approval_level FROM careers_candidates WHERE ref='m_gita'"), "each");
    assert_eq!(i["report"]["notes"]["approvals_dropped"], 2);
    assert_eq!(w.one::<i64>("SELECT count(*) FROM careers_sends s JOIN careers_candidates c ON c.id=s.candidate_id WHERE c.ref='m_gita'"), 0);
    assert_eq!(w.todos("draft").await.len(), 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn the_job_pool_comes_over_with_its_dates_and_prints() {
    let (w, _) = desk().await;
    let h = hermes::service();
    let i = bring(&w, &h).await;
    let roles = table(&i, "jobs.roles");
    assert_eq!((&roles["added"], &roles["left_out"]), (&json!(4), &json!(1)));
    assert_eq!(roles["reasons"]["no posting date, so it cannot be shown"], 1);
    assert!(i["report"]["notes"].get("role_fingerprints_differ").is_none());
    assert_eq!(
        w.one::<i64>("SELECT posted_at FROM careers_roles WHERE title='Senior Product Manager'"),
        w.now() - 8 * DAY
    );
    assert_eq!(
        w.one::<i64>("SELECT salary_min FROM careers_roles WHERE title='Senior Product Manager'"),
        200_000_000
    );
    assert_eq!(w.one::<String>("SELECT state FROM careers_roles WHERE title='Growth Manager'"), "stale");
    assert_eq!(
        w.one::<String>(
            "SELECT group_concat(platform) FROM (SELECT platform FROM careers_sources ORDER BY platform)"
        ),
        "greenhouse,website"
    );
    assert_eq!(w.one::<i64>("SELECT do_not_use FROM careers_companies WHERE name='Kite Works'"), 1);
    assert_eq!(table(&i, "jobs.role_contacts")["left_out"], 1);
    // The legacy service kept the link but no description. Re-reading that
    // posting with a spelling variation must resolve the original role.
    let imported = w.one::<String>("SELECT id FROM careers_roles WHERE title='Senior Product Manager'");
    let listing = |url: &str| {
        json!({
            "company":"Orbit Labs", "company_domain":"orbitlabs.example", "title":"Sr. Product Manager",
            "city":"Bangalore", "url":url, "posted_on":"2026-01-02", "text":"Own it."
        })
    };
    // Before the original has a description, a listing elsewhere cannot
    // be identified by its title and city alone.
    let unverified = w.ok("careers.role_add", listing("https://elsewhere.example/9")).await;
    assert_eq!(unverified["added"], true, "{unverified}");
    assert_ne!(unverified["role"]["id"], imported);
    let r = w.ok("careers.role_add", listing("https://orbitlabs.example/jobs/1")).await;
    assert_eq!(r["added"], false, "{r}");
    assert_eq!(r["role"]["id"], imported);
    // Only the external listing has a matching description. Seeing its
    // official copy keeps that role, separate from the original ATS record.
    let copy = w.ok("careers.role_add", listing("https://orbitlabs.example/jobs/9")).await;
    assert_eq!(copy["added"], false, "{copy}");
    assert_eq!(copy["role"]["id"], unverified["role"]["id"]);
    assert_ne!(copy["role"]["id"], imported);
    // Another requisition on the same site stays distinct even with
    // identical wording.
    let other = w.ok("careers.role_add", listing("https://orbitlabs.example/jobs/10")).await;
    assert_eq!(other["added"], true, "{other}");
    assert_ne!(other["role"]["id"], imported);
    assert_ne!(other["role"]["id"], copy["role"]["id"]);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_stop_between_two_imports_is_always_taken() {
    let (w, _) = desk().await;
    let h = hermes::service();
    bring(&w, &h).await;
    h.run("case", &format!("UPDATE members SET opted_out_at='{}', stage='closed' WHERE ref='m_gita'; UPDATE members SET stage='interview', employer_domains='zenith.example,newjob.example' WHERE ref='m_asha';", ago(0)));
    let i = bring(&w, &h).await;
    assert_eq!(w.one::<String>("SELECT state FROM careers_candidates WHERE ref='m_gita'"), "closed");
    assert!(w.one::<Option<i64>>("SELECT opted_out_at FROM careers_candidates WHERE ref='m_gita'").is_some());
    let v = w.ok("suppression.check", json!({"addresses": ["+447700900107"]})).await;
    assert_eq!(v[0]["suppressed"], true);
    // The old service moved her on, and it is still the one at work.
    assert_eq!(table(&i, "case.members")["updated"], 2);
    assert_eq!(w.one::<String>("SELECT state FROM careers_candidates WHERE ref='m_asha'"), "interview");
    // One more place she works can only stop a message, so it is taken.
    assert_eq!(w.one::<i64>("SELECT count(*) FROM careers_employers WHERE domain='newjob.example'"), 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn nothing_goes_out_after_an_import() {
    let (w, post) = desk().await;
    let h = hermes::service();
    w.ok("careers.text_save", json!({"kind": "nudge_onboarded", "text": "Hello {name}."})).await;
    w.ok("careers.text_save", json!({"kind": "nudge_targets_proposed", "text": "Hello {name}."})).await;
    bring(&w, &h).await;
    let id: String = w.one("SELECT id FROM careers_candidates WHERE ref='m_asha'");
    w.k.db()
        .write(|tx| {
            Ok(tx.execute(
                "UPDATE careers_candidates SET state='targets_proposed', deadline_at=? WHERE id=?",
                chausar_kernel::rusqlite::params![tx.now - 1, id],
            )?)
        })
        .unwrap();
    // Somebody the old service invited, whose time to answer runs out while it looks after them.
    w.k.db()
        .write(|tx| {
            Ok(tx.execute(
                "UPDATE careers_candidates SET state='picked', nudges=1, deadline_at=? WHERE ref='m_eli'",
                [tx.now - 1],
            )?)
        })
        .unwrap();
    for _ in 0..4 {
        w.later(DAY).await;
    }
    assert_eq!(
        w.one::<String>("SELECT state FROM careers_candidates WHERE ref='m_eli'"),
        "picked",
        "not closed, and not blocked"
    );
    let v = w.ok("suppression.check", json!({"addresses": ["+447700900105"]})).await;
    assert_eq!(v[0]["suppressed"], false, "{v}");
    // A message something else made due is not tried either, and it is known that one was.
    let ws = w.c.workspace().unwrap().to_string();
    w.k.db()
        .write(|tx| {
            chausar_careers::messages::tell(
                tx,
                &ws,
                &id,
                "nudge_targets_proposed",
                json!({}),
                "nudge:by_hand",
                &chausar_kernel::Actor::system("careers"),
            )
        })
        .unwrap();
    w.calm().await;
    assert!(
        post.0.lock().unwrap().held.is_empty() && post.left("+447700900101").is_empty(),
        "not even tried"
    );
    assert_eq!(w.one::<i64>("SELECT count(*) FROM careers_held"), 1);
    let o: String = w.one("SELECT id FROM careers_opportunities WHERE company='Plain Co'");
    let e = w.no("careers.approach_start", json!({"opportunity_id": o, "email": "new@plain.example", "connection_id": "con_one", "emails": [{"subject": "Hi", "text": "Hello, I would like to talk about the role."}]})).await;
    assert_eq!(e.code, Code::NotAllowedNow, "{e:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn copies_that_cannot_be_trusted_are_refused() {
    let (w, _) = desk().await;
    let refuse = async |h: &Hermes, says: &str| {
        let e = w.no("careers.import_check", json!({"folder": h.folder()})).await;
        assert!(e.message.contains(says), "{e:?}");
    };
    let h = hermes::service();
    std::fs::remove_file(h.db("resources")).unwrap();
    refuse(&h, "resources.db is missing").await;
    let h = hermes::service();
    std::fs::write(h.path().join("case.db-wal"), b"not folded in yet").unwrap();
    refuse(&h, "case.db was copied while it was in use").await;
    let h = hermes::service();
    h.run("wa", "ALTER TABLE contacts RENAME COLUMN opted_out_at TO left_at;");
    refuse(&h, "no opted_out_at column in contacts").await;
    let h = hermes::service();
    std::fs::write(h.db("outbox"), b"nonsense, nonsense, nonsense, nonsense").unwrap();
    refuse(&h, "outbox.db is damaged").await;
    w.no("careers.import_check", json!({"folder": "some/folder"})).await;
    // Something new in the old layout is named, not passed over.
    let h = hermes::service();
    h.run("case", "ALTER TABLE members ADD COLUMN mood text; CREATE TABLE secrets(a text);");
    assert_eq!(check(&w, &h).await["report"]["unknown"], json!(["case.members.mood", "case.secrets"]));
    // Agents cannot point it at a folder.
    let e = w.as_(&w.agent("r"), "careers.import_check", json!({"folder": h.folder()})).await.unwrap_err();
    assert_eq!(e.code, Code::Denied);
}

#[tokio::test(flavor = "multi_thread")]
async fn an_import_that_cannot_protect_everyone_brings_in_nobody() {
    let (w, _) = desk().await;
    let h = hermes::service();
    h.put(
        "resources.do_not_contact",
        &[("value", t("not an address at all")), ("reason", t("x")), ("since", t(ago(1)))],
    );
    let id = check(&w, &h).await["id"].clone();
    w.ok("careers.import_apply", json!({"id": id})).await;
    w.calm().await;
    let i = w.ok("careers.import", json!({"id": id})).await;
    assert_eq!(i["state"], "failed");
    assert!(i["problem"].as_str().unwrap().contains("not an address at all"), "{i}");
    assert_eq!(w.one::<i64>("SELECT count(*) FROM careers_candidates"), 0);
    // The copies change after the check: what was looked at is not what would come in.
    let h = hermes::service();
    let id = check(&w, &h).await["id"].clone();
    h.put("case.tasks", &[("id", n(9)), ("kind", t("call"))]);
    w.ok("careers.import_apply", json!({"id": id})).await;
    w.calm().await;
    let i = w.ok("careers.import", json!({"id": id})).await;
    assert!(i["state"] == "failed" && i["problem"].as_str().unwrap().contains("changed since"), "{i}");
    // Checked again, it goes through.
    bring(&w, &h).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn somebody_erased_stays_erased_through_later_imports() {
    let (w, _) = desk().await;
    let h = hermes::service();
    bring(&w, &h).await;
    let id: String = w.one("SELECT id FROM careers_candidates WHERE ref='m_asha'");
    w.ok("careers.candidate_erase", json!({"id": id, "why": "She asked us to."})).await;
    w.calm().await;
    // The old service moves on, and erases somebody itself.
    h.run("case", "UPDATE members SET email='asha.new@mail.example', employer_domains='newjob.example' WHERE ref='m_asha'; INSERT INTO tombstones VALUES('m_farah', '2026-01-05T00:00:00+00:00', 'asked');");
    h.put(
        "case.flags",
        &[
            ("id", n(50)),
            ("ref", t("m_asha")),
            ("kind", t("money")),
            ("summary", t("Asha Verma asked again.")),
            ("created_at", t(ago(0))),
            ("status", t("open")),
        ],
    );
    let i = bring(&w, &h).await;
    for gone in
        ["Asha Verma", "asha.new@mail.example", "newjob.example", "447700900101", "Farah Ali", "447700900106"]
    {
        let mut at = w.holding(gone);
        // The consent record belongs to outreach, which decides what it keeps.
        at.retain(|t| !t.starts_with("outreach_") && !t.starts_with("consent"));
        assert!(at.is_empty(), "{gone} is in {at:?}");
    }
    // A question waiting over there is still heard about, without her words.
    assert_eq!(table(&i, "case.flags")["added"], 1);
    assert_eq!(w.one::<i64>("SELECT count(*) FROM careers_flags WHERE state='open' AND candidate_id IS NULL AND summary LIKE 'A question about m_asha is still open%'"), 1);
    // Nobody's number is kept as the name of a row that was read.
    assert_eq!(w.one::<i64>("SELECT count(*) FROM careers_import_rows WHERE key LIKE '%+44%' OR entity_id LIKE '%+44%' OR key LIKE '%@%'"), 0);
}

#[tokio::test(flavor = "multi_thread")]
async fn somebody_erased_here_first_is_left_out_and_everybody_else_comes() {
    let (w, _) = desk().await;
    let id = w.person("Asha Verma", "+447700900101").await;
    w.ok("careers.candidate_erase", json!({"id": id, "why": "She asked us to."})).await;
    w.calm().await;
    let i = bring(&w, &hermes::service()).await;
    let m = table(&i, "case.members");
    assert_eq!(m["reasons"]["they were erased here, and stay erased"], 1, "{m}");
    assert!(w.one::<i64>("SELECT count(*) FROM careers_candidates WHERE name!='Erased'") > 2, "{m}");
    for gone in ["Asha Verma", "447700900101"] {
        let mut at = w.holding(gone);
        at.retain(|t| !t.starts_with("outreach_") && !t.starts_with("consent"));
        assert!(at.is_empty(), "{gone} is in {at:?}");
    }
}
