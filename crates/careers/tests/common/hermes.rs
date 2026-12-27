//! The old service's seven databases, built from the layout written down in
//! docs/switchkar/migration.md and filled with invented people. No real copy is ever opened.

use rusqlite::{Connection, params_from_iter, types::Value as V};
use std::path::{Path, PathBuf};

#[rustfmt::skip]
const LAYOUT: &[(&str, &str)] = &[
    ("case", "create table members(ref text primary key, name text, phone text unique, email text, owner text, stage text, stage_at text, stage_deadline text, nudges_this_stage integer default 0, paused integer default 0, pause_reason text, consent_version text, opted_in_at text, opted_out_at text, employer_domains text, prefs text, daily_cap integer, weekly_cap integer, autopilot integer default 1, send_mode text, referral_opt_in integer, awaiting text, close_reason text, last_activity_at text, created_at text, updated_at text);
      create table stage_events(id integer primary key, ref text, from_stage text, to_stage text, reason text, actor text, at text);
      create table targets(id integer primary key, ref text, company text, role_title text, role_url text, person_name text, person_title text, person_kind text, email text, email_status text, score integer, why text, referral_path text, status text, tier integer, route text, send_mode text, match_id integer, role_id integer, resource_person_id integer, shortlist_no integer, deal_stage text, seq_step integer, last_sent_at text, rest_until text, draft_id integer, created_at text, decided_at text);
      create table flags(id integer primary key, ref text, lane text, kind text, summary text, owner text, created_at text, deadline text, escalated_at text, status text, decision text, decided_by text, decided_at text);
      create table costs(id integer primary key, ref text, bot text, kind text, units real, unit text, inr real, usd real, at text, source text);
      create table policy(version text, sha256 text, activated_at text);
      create table tasks(id integer primary key, bot text, ref text, kind text, detail text, created_at text, done_at text, note text);
      create table watch(ref text, company_id integer, why text, origin text, decided text, tier integer, created_at text, primary key(ref, company_id));
      create table matches(id integer primary key, ref text, role_id integer, grade text, why text, must_haves_ok integer, route text, status text, send_mode text, cycle text, created_at text, unique(ref, role_id));
      create table claims(id integer primary key, ref text, role_id integer, contact_email text, company_domain text, kind text, claimed_at text, expires_at text, outcome text);
      create table digest(id integer primary key, ref text, kind text, text text, created_at text, sent_at text);
      create table tombstones(ref text, deleted_at text, reason text);
      create table runs(id integer primary key, bot text, ref text, started_at text, finished_at text);
      create table meta(k text, v text);"),
    ("outbox", "create table drafts(id integer primary key, member_ref text, account text, from_address text, to_email text, to_name text, subject text, body text, kind text, parent_id integer, person_id integer, role_id integer, purpose text, created_by text, created_at text, hash text, status text, review_verdict text, review_notes text, reviewed_by text, reviewed_at text, approved_at text, approved_via text, approval_evidence text, approval_sig text, sent_at text, gmail_id text, thread_id text, rfc_message_id text, error text, updated_at text);
      create table members(ref text primary key, display_name text, employer_domains text default '', employer_none integer default 0, paused integer default 0, updated_at text, email text);
      create table events(id integer primary key, draft_id integer, at text, actor text, action text, detail text);
      create table seen_inbox(gmail_id text primary key, at text, result text);
      create table replies(gmail_id text primary key, thread_id text, draft_id integer, member_ref text, from_addr text, from_name text, subject text, received_at text, kind text, status text, forward_gmail_id text, wa_status text, error text, created_at text, updated_at text);"),
    ("wa", "create table contacts(phone text primary key, member_ref text, name text, state text, invited_at text, opted_in_at text, opted_out_at text, last_inbound_at text, updated_at text);
      create table messages(id integer primary key, wamid text unique, direction text, phone text, kind text, body text, payload text, status text, error text, at text);
      create table inbox(id integer primary key, phone text, member_ref text, message_id integer, text text, at text, status text, handled_by text, handled_at text);
      create table queue(id integer primary key, phone text, member_ref text, body text, reply_to text, created_by text, created_at text, status text, review_verdict text, review_notes text, reviewed_by text, reviewed_at text, sent_wamid text, error text);
      create table approval_requests(draft_id integer, phone text, wamid text, hash text, at text);
      create table media(id integer primary key, phone text, member_ref text, media_id text, kind text, mime text, path text, words integer, at text);"),
    ("pages", "create table pages(ref text primary key, token text unique, version integer, published_at text, expires_at text, published_by text, first_name text, revoked integer default 0);
      create table versions(id integer primary key, ref text, version integer, data text, bot text, at text, unique(ref, version));
      create table actions(id integer primary key, ref text, item text, version integer, action text, value text, detail text, at text);
      create table gmail(ref text primary key, connection_id text, email text, connected_at text, checked_at text);"),
    ("jobs", "create table companies(id integer primary key, name text, domain text unique, ats text, ats_slug text, careers_url text, city_list text, added_by text, watch integer, last_swept_at text, last_deep_at text, sweep_errors integer, created_at text);
      create table roles(id integer primary key, company_id integer, title text, title_norm text, city text, remote text, level text, salary_min integer, salary_max integer, url text, source text, fingerprint text unique, posted_at text, first_seen_at text, last_seen_at text, status text, heat text, miss_count integer, last_checked_at text, raw_path text, field text);
      create table role_contacts(id integer primary key, role_id integer, kind text, name text, title text, email text, email_status text, source text, cost_usd real, found_at text, unique(role_id, email));
      create table company_stats(company_id integer primary key, emails_sent integer, replies integer, bounces integer, median_reply_hours real, last_reply_at text, dnc integer);
      create table sweep_runs(id integer primary key, at text);
      create table plans(id integer primary key, body text);
      create table signals(id integer primary key, company_id integer, kind text, summary text, url text, seen_at text);
      create table dossiers(company_id integer primary key, body_md text, updated_at text, sources text);
      create table spend(id integer primary key, at text, source text, usd real, note text);"),
    ("signups", "create table signups(id integer primary key, phone_e164 text unique, name text, role text, city text, age_confirmed integer, created_at text, updated_at text, status text, linkedin_url text, current_company text, \"current_role\" text, years_exp integer, why_switching text, switch_type text, target_field text, ref_code text, referred_by text);
      create table submissions(id integer primary key, phone_e164 text, data text, ip_hash text, at text);
      create table consents(id integer primary key, phone_e164 text, purpose text, granted integer, version text, text text, source text, ip_hash text, user_agent text, at text);
      create table outbox(id integer primary key, phone_e164 text, template text, params text, status text, dedupe_key text, created_at text);
      create table status_log(id integer primary key, ref_code text, old text, new text, at text);"),
    ("resources", "create table links(id integer primary key, url text);
      create table do_not_contact(value text primary key, reason text, since text);
      create table lookups(id integer primary key, provider text, tool text, args_hash text, args_json text, result_text text, result_chars integer, bot text, session text, at text);"),
];

/// Days before the test clock's start (Mon 5 Jan 2026, 10:00 in India), as the old service wrote it.
pub fn ago(days: i64) -> String {
    stamp(super::START - days * 24 * super::HOUR)
}
pub fn stamp(at: i64) -> String {
    chausar_careers::time::iso(at)
}

pub struct Hermes {
    dir: folder::Dir,
}
/// A folder that goes away with the test.
mod folder {
    pub(super) struct Dir(pub std::path::PathBuf);
    impl Drop for Dir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
}
impl Hermes {
    pub fn empty() -> Hermes {
        let dir = std::env::temp_dir().join(format!("careers-old-{}", chausar_kernel::new_id("x")));
        std::fs::create_dir_all(&dir).unwrap();
        for (file, sql) in LAYOUT {
            Connection::open(dir.join(format!("{file}.db"))).unwrap().execute_batch(sql).unwrap();
        }
        Hermes { dir: folder::Dir(dir) }
    }
    /// The same databases in another folder, as somebody would copy them.
    pub fn copy(&self) -> Hermes {
        let to = Hermes::empty();
        for (file, _) in LAYOUT {
            std::fs::copy(self.db(file), to.db(file)).unwrap();
        }
        to
    }
    pub fn path(&self) -> &Path {
        &self.dir.0
    }
    pub fn folder(&self) -> String {
        self.path().to_string_lossy().into_owned()
    }
    pub fn db(&self, file: &str) -> PathBuf {
        self.path().join(format!("{file}.db"))
    }
    /// Add a row: `put("case.members", &[("ref", "m1".into()), ...])`.
    pub fn put(&self, table: &str, row: &[(&str, V)]) {
        let (file, t) = table.split_once('.').unwrap();
        let names = row.iter().map(|c| format!("\"{}\"", c.0)).collect::<Vec<_>>().join(",");
        let marks = vec!["?"; row.len()].join(",");
        Connection::open(self.db(file))
            .unwrap()
            .execute(
                &format!("INSERT INTO {t}({names}) VALUES({marks})"),
                params_from_iter(row.iter().map(|c| c.1.clone())),
            )
            .unwrap_or_else(|e| panic!("{table}: {e}"));
    }
    pub fn run(&self, file: &str, sql: &str) {
        Connection::open(self.db(file)).unwrap().execute_batch(sql).unwrap();
    }
    pub fn member(&self, who: &str, name: &str, phone: &str, stage: &str, more: &[(&str, V)]) {
        let mut row: Vec<(&str, V)> = vec![
            ("ref", t(who)),
            ("name", t(name)),
            ("phone", t(phone)),
            ("owner", t("a")),
            ("stage", t(stage)),
            ("stage_at", t(ago(1))),
            ("autopilot", n(1)),
            ("created_at", t(ago(20))),
            ("updated_at", t(ago(1))),
            ("last_activity_at", t(ago(1))),
        ];
        for m in more {
            row.retain(|r| r.0 != m.0);
            row.push(m.clone());
        }
        self.put("case.members", &row);
    }
}
pub fn t(s: impl Into<String>) -> V {
    V::Text(s.into())
}
pub fn n(i: i64) -> V {
    V::Integer(i)
}

/// A small service with one person in each situation that matters.
pub fn service() -> Hermes {
    let h = Hermes::empty();
    let yes = |days: i64| [("opted_in_at", t(ago(days))), ("consent_version", t("v3"))];
    // Asha is in the middle of everything.
    let prefs = r#"{"roles":["Product Manager"],"cities":["Bengaluru","Pune"],"levels":["senior","wizard"],"salary_min":24.5,"notice":"60 days","not_these":["insurance"],"excluded_companies":["Glum Co"],"remote_ok":true,"icp":"fintech"}"#;
    h.member(
        "m_asha",
        "Asha Verma",
        "+447700900101",
        "sent",
        &[
            yes(19).to_vec(),
            vec![
                ("prefs", t(prefs)),
                ("employer_domains", t("zenith.example")),
                ("email", t("asha@mail.example")),
            ],
        ]
        .concat(),
    );
    // Bela asked to stop. Chetan finished long ago. Dina may be under age. Eli was moved on with no
    // record that he agreed. Farah is paused, and nobody knows where she works.
    h.member(
        "m_bela",
        "Bela Dey",
        "+447700900102",
        "closed",
        &[yes(30).to_vec(), vec![("opted_out_at", t(ago(12)))]].concat(),
    );
    h.member(
        "m_chetan",
        "Chetan Rao",
        "+447700900103",
        "closed",
        &[yes(300).to_vec(), vec![("stage_at", t(ago(200)))]].concat(),
    );
    h.member("m_dina", "Dina Shah", "+447700900104", "onboarded", &yes(5));
    h.member("m_eli", "Eli Thomas", "+447700900105", "onboarded", &[("stage_deadline", t(ago(-1)))]);
    h.member(
        "m_farah",
        "Farah Ali",
        "+447700900106",
        "targets_proposed",
        &[
            yes(9).to_vec(),
            vec![
                ("paused", n(1)),
                ("pause_reason", t("travelling")),
                ("stage_deadline", t(ago(-2))),
                ("nudges_this_stage", n(1)),
            ],
        ]
        .concat(),
    );
    // Gita let emails go out without asking each time, and has one approved and waiting.
    h.member(
        "m_gita",
        "Gita Shenoy",
        "+447700900107",
        "awaiting_approval",
        &[yes(8).to_vec(), vec![("autopilot", n(2)), ("employer_domains", t("kite.example"))]].concat(),
    );
    // Ivan opted out on WhatsApp, which the case database never heard about.
    h.member("m_ivan", "Ivan Paul", "+447700900108", "onboarded", &yes(15));
    h.put(
        "case.tombstones",
        &[("ref", t("m_hana")), ("deleted_at", t(ago(40))), ("reason", t("asked to be deleted"))],
    );
    for (id, who, kind, summary, status) in [
        (1, "m_dina", "under_18", "She says she is 17.", "open"),
        (2, "m_asha", "money", "Asha asked what it costs.", "open"),
        (3, "m_asha", "person", "Asha wanted to talk to somebody.", "answered"),
    ] {
        h.put(
            "case.flags",
            &[
                ("id", n(id)),
                ("ref", t(who)),
                ("lane", t("member")),
                ("kind", t(kind)),
                ("summary", t(summary)),
                ("created_at", t(ago(1))),
                ("deadline", t(ago(0))),
                ("status", t(status)),
            ],
        );
    }
    h.put(
        "case.stage_events",
        &[
            ("id", n(1)),
            ("ref", t("m_asha")),
            ("from_stage", t("picked")),
            ("to_stage", t("opted_in")),
            ("reason", t("said yes")),
            ("actor", t("wa")),
            ("at", t(ago(19))),
        ],
    );
    h.put("case.policy", &[("version", t("2025-12-01")), ("sha256", t("abc")), ("activated_at", t(ago(30)))]);
    h.put(
        "case.costs",
        &[
            ("id", n(1)),
            ("ref", t("m_asha")),
            ("bot", t("writer")),
            ("kind", t("model")),
            ("usd", V::Real(0.1)),
            ("at", t(ago(3))),
        ],
    );
    h.put(
        "case.tasks",
        &[
            ("id", n(1)),
            ("bot", t("writer")),
            ("ref", t("m_asha")),
            ("kind", t("follow_up")),
            ("created_at", t(ago(1))),
        ],
    );

    h.put(
        "jobs.companies",
        &[
            ("id", n(1)),
            ("name", t("Orbit Labs")),
            ("domain", t("orbitlabs.example")),
            ("ats", t("greenhouse")),
            ("ats_slug", t("orbitlabs")),
            ("created_at", t(ago(40))),
        ],
    );
    h.put(
        "jobs.companies",
        &[
            ("id", n(2)),
            ("name", t("Kite Works")),
            ("domain", t("kite.example")),
            ("careers_url", t("https://kite.example/careers")),
            ("created_at", t(ago(40))),
        ],
    );
    h.put(
        "jobs.companies",
        &[("id", n(3)), ("name", t("Nowhere")), ("domain", t("")), ("created_at", t(ago(40)))],
    );
    h.put("jobs.company_stats", &[("company_id", n(2)), ("emails_sent", n(3)), ("dnc", n(1))]);
    h.put(
        "jobs.signals",
        &[
            ("id", n(1)),
            ("company_id", n(1)),
            ("kind", t("funding")),
            ("summary", t("Raised money.")),
            ("seen_at", t(ago(6))),
        ],
    );
    h.put(
        "jobs.role_contacts",
        &[
            ("id", n(1)),
            ("role_id", n(1)),
            ("kind", t("recruiter")),
            ("name", t("Ravi Menon")),
            ("email", t("ravi@orbitlabs.example")),
        ],
    );
    let role = |id: i64, company: i64, title: &str, city: &str, posted: Option<i64>, status: &str| {
        let domain = if company == 1 { "orbitlabs.example" } else { "kite.example" };
        h.put(
            "jobs.roles",
            &[
                ("id", n(id)),
                ("company_id", n(company)),
                ("title", t(title)),
                ("city", t(city)),
                ("url", t(format!("https://{domain}/jobs/{id}"))),
                ("source", t(if company == 1 { "ats" } else { "browser" })),
                ("fingerprint", t(chausar_careers::text::fingerprint(domain, title, city))),
                ("posted_at", posted.map_or(V::Null, |d| t(ago(d)))),
                ("first_seen_at", t(ago(10))),
                ("last_seen_at", t(ago(1))),
                ("status", t(status)),
                ("salary_min", n(20)),
                ("salary_max", n(30)),
            ],
        );
    };
    role(1, 1, "Senior Product Manager", "Bengaluru", Some(8), "open");
    role(2, 1, "Product Manager", "Pune", Some(4), "open");
    role(3, 1, "Product Lead", "Mumbai", None, "open");
    role(4, 2, "Growth Manager", "Bengaluru", Some(50), "stale");
    role(5, 1, "Product Analyst", "Bengaluru", Some(3), "open");

    let target = |id: i64, who: &str, role: Option<i64>, company: &str, status: &str, more: &[(&str, V)]| {
        let mut row = vec![
            ("id", n(id)),
            ("ref", t(who)),
            ("company", t(company)),
            ("role_title", t("Product Manager")),
            ("status", t(status)),
            ("created_at", t(ago(7))),
            ("why", t("Fits the brief.")),
        ];
        row.extend(role.map(|r| ("role_id", n(r))));
        row.extend_from_slice(more);
        h.put("case.targets", &row);
    };
    target(
        1,
        "m_asha",
        Some(1),
        "Orbit Labs",
        "sent",
        &[
            ("email", t("ravi@orbitlabs.example")),
            ("person_name", t("Ravi Menon")),
            ("deal_stage", t("contacted")),
            ("seq_step", n(2)),
            ("draft_id", n(11)),
            ("last_sent_at", t(ago(1))),
        ],
    );
    target(
        2,
        "m_asha",
        None,
        "Plain Co",
        "sent",
        &[
            ("role_url", t("https://plain.example/jobs/9")),
            ("deal_stage", t("applied")),
            ("decided_at", t(ago(3))),
        ],
    );
    target(
        3,
        "m_asha",
        None,
        "Rested Co",
        "closed",
        &[
            ("role_url", t("https://rested.example/jobs/1")),
            ("deal_stage", t("resting")),
            ("rest_until", t(ago(2))),
        ],
    );
    target(
        4,
        "m_asha",
        None,
        "Sleepy Co",
        "resting",
        &[("role_url", t("https://sleepy.example/jobs/1")), ("rest_until", t(ago(-30)))],
    );
    target(
        5,
        "m_asha",
        None,
        "Lost Co",
        "closed",
        &[("role_url", t("https://lost.example/jobs/1")), ("deal_stage", t("lost"))],
    );
    target(
        6,
        "m_asha",
        Some(1),
        "Orbit Labs",
        "proposed",
        &[("email", t("meera@orbitlabs.example")), ("person_name", t("Meera Iyer"))],
    );
    target(7, "m_asha", None, "Odd Co", "marinating", &[("role_url", t("https://odd.example/jobs/1"))]);
    target(8, "m_bela", Some(2), "Orbit Labs", "proposed", &[]);
    target(
        9,
        "m_gita",
        Some(2),
        "Orbit Labs",
        "drafted",
        &[("email", t("ravi@orbitlabs.example")), ("draft_id", n(21))],
    );
    target(10, "m_dina", Some(2), "Orbit Labs", "proposed", &[]);
    h.put(
        "case.matches",
        &[
            ("id", n(1)),
            ("ref", t("m_asha")),
            ("role_id", n(2)),
            ("grade", t("A")),
            ("why", t("Strong fit.")),
            ("created_at", t(ago(2))),
        ],
    );
    h.put(
        "case.watch",
        &[
            ("ref", t("m_asha")),
            ("company_id", n(1)),
            ("origin", t("member")),
            ("tier", n(1)),
            ("created_at", t(ago(9))),
        ],
    );

    let draft = |id: i64,
                 who: &str,
                 to: &str,
                 kind: &str,
                 parent: V,
                 status: &str,
                 sent: Option<i64>,
                 gmail: Option<&str>| {
        h.put(
            "outbox.drafts",
            &[
                ("id", n(id)),
                ("member_ref", t(who)),
                ("to_email", t(to)),
                ("subject", t("Hello")),
                ("body", t("A private email body.")),
                ("kind", t(kind)),
                ("parent_id", parent),
                ("status", t(status)),
                ("hash", t(format!("h{id}"))),
                ("sent_at", sent.map_or(V::Null, |d| t(ago(d)))),
                ("gmail_id", gmail.map_or(V::Null, t)),
                ("thread_id", gmail.map_or(V::Null, |_| t(format!("th_{who}")))),
                ("rfc_message_id", gmail.map_or(V::Null, |g| t(format!("<{g}@mail.example>")))),
                ("updated_at", t(ago(1))),
            ],
        );
    };
    draft(11, "m_asha", "ravi@orbitlabs.example", "initial", V::Null, "sent", Some(6), Some("g11"));
    draft(12, "m_asha", "ravi@orbitlabs.example", "follow_up", n(11), "sent", Some(1), Some("g12"));
    draft(13, "m_asha", "ravi@orbitlabs.example", "follow_up", n(11), "approved", None, None);
    draft(21, "m_gita", "ravi@orbitlabs.example", "initial", V::Null, "approved", None, None);
    h.put(
        "outbox.replies",
        &[
            ("gmail_id", t("r1")),
            ("thread_id", t("th_m_asha")),
            ("draft_id", n(11)),
            ("member_ref", t("m_asha")),
            ("from_addr", t("no-reply@orbitlabs.example")),
            ("subject", t("Out of office")),
            ("received_at", t(ago(5))),
            ("kind", t("auto")),
            ("status", t("noted")),
        ],
    );
    // This recruiter complained, and the list of people to leave alone never caught up.
    h.put(
        "outbox.replies",
        &[
            ("gmail_id", t("r2")),
            ("member_ref", t("m_bela")),
            ("from_addr", t("angry@plain.example")),
            ("received_at", t(ago(20))),
            ("kind", t("complaint")),
        ],
    );
    h.put(
        "outbox.members",
        &[
            ("ref", t("m_asha")),
            ("employer_domains", t("zenith.example, zenith-group.example")),
            ("updated_at", t(ago(5))),
        ],
    );
    h.put("outbox.members", &[("ref", t("m_eli")), ("employer_none", n(1)), ("updated_at", t(ago(5)))]);

    for (v, why) in [
        ("@quiet.example", "asked us not to write"),
        ("stop@one.example", "complaint"),
        ("loud.example", "bounced"),
        ("+447700900199", "wrong number"),
    ] {
        h.put("resources.do_not_contact", &[("value", t(v)), ("reason", t(why)), ("since", t(ago(50)))]);
    }
    h.put(
        "wa.contacts",
        &[
            ("phone", t("+447700900101")),
            ("member_ref", t("m_asha")),
            ("state", t("opted_in")),
            ("opted_in_at", t(ago(19))),
        ],
    );
    h.put(
        "wa.contacts",
        &[
            ("phone", t("+447700900108")),
            ("member_ref", t("m_ivan")),
            ("state", t("opted_out")),
            ("opted_in_at", t(ago(15))),
            ("opted_out_at", t(ago(2))),
        ],
    );
    h.put(
        "wa.messages",
        &[
            ("wamid", t("w1")),
            ("phone", t("+447700900101")),
            ("body", t("A private chat message.")),
            ("at", t(ago(2))),
        ],
    );
    h.put("wa.media", &[("phone", t("+447700900101")), ("kind", t("audio")), ("path", t("a.ogg"))]);

    let person = |id: i64, phone: &str, name: &str, adult: i64, status: &str| {
        h.put(
            "signups.signups",
            &[
                ("id", n(id)),
                ("phone_e164", t(phone)),
                ("name", t(name)),
                ("role", t("candidate")),
                ("age_confirmed", n(adult)),
                ("status", t(status)),
                ("ref_code", t(format!("c{id}"))),
                ("current_role", t("Analyst")),
                ("years_exp", n(4)),
                ("created_at", t(ago(25))),
                ("updated_at", t(ago(25))),
            ],
        );
        h.put(
            "signups.submissions",
            &[("phone_e164", t(phone)), ("data", t("{}")), ("ip_hash", t("x")), ("at", t(ago(25)))],
        );
        h.put(
            "signups.consents",
            &[
                ("phone_e164", t(phone)),
                ("purpose", t("waitlist_and_whatsapp_if_picked")),
                ("granted", n(1)),
                ("version", t("v3")),
                ("text", t("Keep me on the list and write to me on WhatsApp if I am picked.")),
                ("source", t("web_form")),
                ("at", t(ago(25))),
            ],
        );
    };
    person(1, "+447700900101", "Asha Verma", 1, "active");
    person(2, "+447700900120", "Kofi Mensah", 1, "waitlist");
    person(3, "+447700900121", "Lena Roy", 0, "waitlist");
    person(4, "+447700900122", "Mira Sen", 1, "waitlist");
    h.put(
        "signups.consents",
        &[
            ("phone_e164", t("+447700900122")),
            ("purpose", t("waitlist_and_whatsapp_if_picked")),
            ("granted", n(0)),
            ("version", t("v3")),
            ("text", t("Please take me off.")),
            ("source", t("email")),
            ("at", t(ago(10))),
        ],
    );

    h.put("pages.pages", &[("ref", t("m_asha")), ("token", t("secret-old-token")), ("version", n(1))]);
    h.put(
        "pages.gmail",
        &[("ref", t("m_asha")), ("connection_id", t("nango-secret")), ("email", t("asha@mail.example"))],
    );
    let items = r#"{"items":[{"id":"r_a","type":"role","heading":"Product Analyst","sub":"Orbit Labs | Bengaluru","job_url":"https://orbitlabs.example/jobs/5"},{"id":"r_b","type":"role","heading":"Sales Lead","sub":"Shiny Co | Pune","job_url":"https://shiny.example/jobs/1"},{"id":"r_c","type":"role","heading":"Ops Lead","sub":"Calm Co | Pune","job_url":"https://calm.example/jobs/1"}]}"#;
    h.put("pages.versions", &[("ref", t("m_asha")), ("version", n(1)), ("data", t(items))]);
    for (id, item, action, value) in [
        (1, "r_a", "interested", ""),
        (2, "r_b", "not_interested", "Not this company"),
        (3, "r_c", "not_interested", "Wrong city"),
        (4, "r_c", "undo", ""),
    ] {
        h.put(
            "pages.actions",
            &[
                ("id", n(id)),
                ("ref", t("m_asha")),
                ("item", t(item)),
                ("version", n(1)),
                ("action", t(action)),
                ("value", t(value)),
                ("at", t(ago(1))),
            ],
        );
    }
    h
}
