//! The old service having an ordinary week: three invented people, with what its timers, its sender
//! and its inbox would have written down by ten o'clock each morning.

use super::hermes::{Hermes, ago, n, stamp, t};
use super::moves::bring;
use super::{HOUR, START, World};
use serde_json::{Value, json};

fn email(h: &Hermes, id: i64, who: &str, to: &str, status: &str, at: &str) {
    let sent = status == "sent";
    let or = |v: String| if sent { t(v) } else { rusqlite::types::Value::Null };
    h.put(
        "outbox.drafts",
        &[
            ("id", n(id)),
            ("member_ref", t(who)),
            ("to_email", t(to)),
            ("subject", t("Hello")),
            ("body", t("A private email body.")),
            ("kind", t("initial")),
            ("status", t(status)),
            ("hash", t(format!("h{id}"))),
            ("sent_at", or(at.into())),
            ("gmail_id", or(format!("g{id}"))),
            ("thread_id", or(format!("th_{id}"))),
            ("rfc_message_id", or(format!("<g{id}@mail.example>"))),
            ("updated_at", t(at)),
        ],
    );
}
fn target(h: &Hermes, id: i64, who: &str, company: &str, to: &str, status: &str, sent: Option<&str>) {
    let mut row = vec![
        ("id", n(id)),
        ("ref", t(who)),
        ("company", t(company)),
        ("role_title", t("Product Manager")),
        ("role_url", t(format!("https://{}/jobs/{id}", to.split('@').nth(1).unwrap()))),
        ("email", t(to)),
        ("status", t(status)),
        ("created_at", t(ago(7))),
        ("draft_id", n(id * 10)),
    ];
    if let Some(at) = sent {
        row.extend([("seq_step", n(1)), ("last_sent_at", t(at)), ("deal_stage", t("contacted"))]);
    }
    h.put("case.targets", &row);
}
/// Monday, ten o'clock. Asha's and Vik's emails are out, Gita's is approved and waits to leave.
pub fn steady() -> Hermes {
    let h = Hermes::empty();
    let person = |who: &str, name: &str, phone: &str, stage: &str, at: &str, until: Option<String>| {
        let mut more = vec![
            ("opted_in_at", t(ago(9))),
            ("consent_version", t("v3")),
            ("employer_domains", t("zenith.example")),
            ("stage_at", t(at)),
        ];
        more.extend(until.map(|u| ("stage_deadline", t(u))));
        h.member(who, name, phone, stage, &more);
    };
    person("m_asha", "Asha Verma", "+447700900101", "sent", &ago(0), None);
    person("m_gita", "Gita Shenoy", "+447700900107", "awaiting_approval", &ago(1), Some(ago(-2)));
    person("m_vik", "Vik Rao", "+447700900109", "sent", &ago(3), None);
    email(&h, 10, "m_asha", "ravi@orbitlabs.example", "sent", &ago(0));
    target(&h, 1, "m_asha", "Orbit Labs", "ravi@orbitlabs.example", "sent", Some(&ago(0)));
    email(&h, 20, "m_vik", "meera@plain.example", "sent", &ago(3));
    target(&h, 2, "m_vik", "Plain Co", "meera@plain.example", "sent", Some(&ago(3)));
    email(&h, 50, "m_gita", "ravi@orbitlabs.example", "approved", &ago(1));
    target(&h, 5, "m_gita", "Orbit Labs", "ravi@orbitlabs.example", "drafted", None);
    h.put("case.policy", &[("version", t("2025-12-01")), ("sha256", t("abc")), ("activated_at", t(ago(30)))]);
    h.put(
        "resources.do_not_contact",
        &[("value", t("stop@one.example")), ("reason", t("complaint")), ("since", t(ago(50)))],
    );
    h
}
#[allow(clippy::too_many_arguments)]
pub fn moved(h: &Hermes, id: i64, who: &str, from: &str, to: &str, why: &str, at: i64, until: Option<i64>) {
    let until = until.map_or("null".into(), |u| format!("'{}'", stamp(u)));
    let at = stamp(at);
    h.run("case", &format!("UPDATE members SET stage='{to}', stage_at='{at}', stage_deadline={until}, nudges_this_stage=0 WHERE ref='{who}'; INSERT INTO stage_events(id,ref,from_stage,to_stage,reason,actor,at) VALUES({id},'{who}','{from}','{to}','{why}','flow','{at}')"));
}
/// What it did in the day before the given morning.
pub fn work(h: &Hermes, day: i64) {
    let ten = START + day * 24 * HOUR;
    h.run("outbox", &format!("INSERT INTO seen_inbox VALUES('s{day}','{}','nothing')", stamp(ten - HOUR)));
    let nudge = |n: i64, at: i64| {
        h.run(
            "case",
            &format!(
                "UPDATE members SET nudges_this_stage={n}, stage_deadline='{}' WHERE ref='m_gita'",
                stamp(at + 72 * HOUR)
            ),
        );
    };
    match day {
        // Somebody at Plain Co answers Vik.
        1 => {
            let at = ten - 20 * HOUR;
            moved(h, 1, "m_vik", "sent", "replied", "a recipient replied", at, Some(at + 24 * HOUR));
            h.run("case", "UPDATE targets SET status='replied', deal_stage='replied' WHERE id=2");
            h.put(
                "outbox.replies",
                &[
                    ("gmail_id", t("r1")),
                    ("thread_id", t("th_20")),
                    ("draft_id", n(20)),
                    ("member_ref", t("m_vik")),
                    ("from_addr", t("meera@plain.example")),
                    ("subject", t("Re: Hello")),
                    ("received_at", t(stamp(at))),
                    ("created_at", t(stamp(at))),
                    ("kind", t("reply")),
                    ("status", t("sent")),
                ],
            );
            std::fs::write(h.path().join("inbound.jsonl"), json!({"gmail_id": "r1", "from": "meera@plain.example", "subject": "Re: Hello", "headers": {}, "text": "Thanks for writing. Could we talk on Thursday?"}).to_string()).unwrap();
        }
        2 => {
            let at = ten - 18 * HOUR;
            moved(h, 2, "m_vik", "replied", "interview", "recipient interested", at, Some(at + 336 * HOUR));
        }
        // Gita is reminded, an email to Asha's own employer is stopped and another one goes out.
        3 => {
            nudge(1, ten - 24 * HOUR + 20 * 60_000);
            let at = stamp(ten - 5 * HOUR);
            email(h, 40, "m_asha", "lee@zenith.example", "blocked", &at);
            h.run("outbox", "UPDATE drafts SET error='recipient is at the member''s current employer; never contacted' WHERE id=40");
            email(h, 30, "m_asha", "lee@kite.example", "sent", &at);
            target(h, 3, "m_asha", "Kite Works", "lee@kite.example", "sent", Some(&at));
        }
        // Friday: four working days since Monday's email. And Gita asks what it costs.
        4 => {
            h.put(
                "case.tasks",
                &[
                    ("id", n(1)),
                    ("bot", t("outreach")),
                    ("ref", t("m_asha")),
                    ("kind", t("follow_up")),
                    ("detail", t("target 1: email 2 of 3 is due")),
                    ("created_at", t(stamp(ten - 9 * HOUR))),
                ],
            );
            h.put(
                "case.flags",
                &[
                    ("id", n(1)),
                    ("ref", t("m_gita")),
                    ("lane", t("member")),
                    ("kind", t("money")),
                    ("summary", t("Gita asked what it costs.")),
                    ("created_at", t(stamp(ten - HOUR))),
                    ("deadline", t(stamp(ten + 3 * HOUR))),
                    ("status", t("open")),
                ],
            );
        }
        6 => nudge(2, ten - 24 * HOUR + 40 * 60_000),
        _ => {}
    }
}
pub async fn compare(w: &World, h: &Hermes, shadow: &Value) -> Value {
    let i = bring(w, h).await;
    w.ok("careers.shadow_compare", json!({"id": shadow, "import_id": i["id"]})).await
}
pub fn line<'a>(d: &'a Value, what: &str) -> &'a Value {
    d["lines"].as_array().unwrap().iter().find(|l| l["what"] == what).unwrap_or_else(|| panic!("{what}"))
}
/// The first copy, and side by side from then on.
pub async fn start(w: &World) -> (Hermes, Value) {
    let h = steady();
    bring(w, &h).await;
    (h, w.ok("careers.shadow_start", json!({})).await["id"].clone())
}
/// A week in which both agree.
pub async fn week(w: &World) -> (Hermes, Value) {
    let (h, s) = start(w).await;
    for day in 1..=7 {
        w.later(24 * HOUR).await;
        work(&h, day);
        let d = compare(w, &h, &s).await;
        assert_eq!(d["clean"], true, "day {day}: {:#}", d["lines"]);
    }
    (h, s)
}
