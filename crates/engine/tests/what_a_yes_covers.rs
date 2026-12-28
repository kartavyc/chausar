//! Every operation that can ask the owner says what they read before the yes
//! (docs/design/what-a-yes-covers.md): its own words (`Op::shows`, `shows_in`, `shows_or`), or a
//! one-line reason that its input in words is everything (`Op::input_says`). An operation that can
//! ask is one an agent may call at `Act` or above, or one that works out its facts and so may raise
//! its effect for one call.
//!
//! Those not done yet are named in `STILL_OPEN`. Until one is taken off, its question ends with a
//! plain sentence that the details are what the agent wrote, not read from the records. The test
//! fails for an asking operation in neither state, and for a name on the list that is not needed
//! any more or does not exist, so the list can only shrink.

use chausar_kernel::{Effect, testkit};
use serde_json::json;
use std::collections::BTreeSet;

const STILL_OPEN: &[&str] = &[
    "agents.duplicate",
    "agents.restore",
    "briefings.end_of_day",
    "briefings.home",
    "briefings.today",
    "browser.ask_person",
    "browser.back",
    "browser.click",
    "browser.close",
    "browser.dialog",
    "browser.drag",
    "browser.forward",
    "browser.hover",
    "browser.navigate",
    "browser.open",
    "browser.press",
    "browser.reload",
    "browser.replay",
    "browser.scroll",
    "browser.select",
    "browser.type",
    "browser.upload",
    "careers.candidate_erase",
    "careers.role_add",
    "careers.signal_add",
    "careers.sources_add",
    "dashboards.agent_work",
    "dashboards.ai_usage",
    "dashboards.alerts",
    "dashboards.archive",
    "dashboards.comment",
    "dashboards.comments",
    "dashboards.conversion",
    "dashboards.data",
    "dashboards.draft",
    "dashboards.export",
    "dashboards.from_template",
    "dashboards.get",
    "dashboards.hold",
    "dashboards.list",
    "dashboards.margins",
    "dashboards.publish_preview",
    "dashboards.restore",
    "dashboards.save",
    "dashboards.snapshot",
    "dashboards.snapshots",
    "dashboards.templates",
    "dashboards.unpublish",
    "dashboards.versions",
    "dashboards.workflow_health",
    "documents.make",
    "files.copy",
    "files.git_commit",
    "files.mkdir",
    "files.move",
    "insights.dismiss",
    "insights.list",
    "insights.resolve",
    "insights.scan",
    "mcp.get_prompt",
    "mcp.prompts",
    "mcp.read_resource",
    "mcp.resources",
    "mcp.test",
    "money.bank_confirm",
    "money.bank_ignore",
    "money.bank_import",
    "money.bank_lines",
    "money.bank_suggest",
    "money.customer_economics",
    "money.expense_record",
    "money.forecast",
    "money.goal",
    "money.goal_save",
    "money.invoice_create",
    "money.invoice_update",
    "money.offer_save",
    "money.offer_step",
    "money.order_create",
    "money.order_step",
    "money.payment_record",
    "money.price",
    "money.profit_by_customer",
    "money.receivables",
    "money.recurring_revenue",
    "money.render",
    "money.summary",
    "money.tax_suggest",
    "money.unit_economics",
    "objects.archive",
    "objects.create",
    "objects.export",
    "objects.get",
    "objects.history",
    "objects.import",
    "objects.link",
    "objects.move",
    "objects.query",
    "objects.related",
    "objects.restore",
    "objects.type_get",
    "objects.types",
    "objects.unlink",
    "objects.update",
    "outreach.pause",
    "outreach.stop",
    "playbooks.pause",
    "privacy.export",
    "privacy.forget_preview",
    "terminals.close",
    "terminals.stop",
    "watches.list",
    "workspaces.update",
];

/// Off the list without words of their own, each with the reason (the design table says the same).
const ENOUGH_ELSEWHERE: &[(&str, &str)] = &[
    (
        "outreach.revise",
        "It does not send: it takes back the message's approval, so what goes still needs a yes over its full words.",
    ),
    ("outreach.skip", "It does not send: it holds a message back, tied to the step's fingerprint."),
];

#[tokio::test(flavor = "multi_thread")]
async fn every_question_says_what_the_yes_covers() {
    let k = testkit::kernel(chausar_engine::modules()).await;
    let asking: BTreeSet<String> = k
        .ops()
        .iter()
        .filter(|o| o.spec.agent && (o.spec.effect >= Effect::Act || o.has_facts()))
        .map(|o| o.spec.name.clone())
        .collect();
    let open: BTreeSet<String> = k
        .ops()
        .iter()
        .filter(|o| asking.contains(&o.spec.name) && o.showing().how().is_none())
        .map(|o| o.spec.name.clone())
        .collect();
    let listed: BTreeSet<String> =
        STILL_OPEN.iter().chain(ENOUGH_ELSEWHERE.iter().map(|(n, _)| n)).map(|s| s.to_string()).collect();
    let unlisted: Vec<_> = open.difference(&listed).collect();
    let done: Vec<_> = listed.difference(&open).collect();
    assert!(
        unlisted.is_empty() && done.is_empty(),
        "These ask without saying what the owner reads; give them Op::shows_or or Op::input_says: {unlisted:?}\n\
         These are listed as open but are done or do not exist; take them off STILL_OPEN: {done:?}"
    );
    // Those that say it: one line each, and an input_says reason is a sentence.
    for o in k.ops().iter().filter(|o| asking.contains(&o.spec.name)) {
        if let Some(why) = o.showing().how() {
            assert!(!why.trim().is_empty() && !why.contains('\n'), "{}: one line, please", o.spec.name);
        }
    }
    k.shutdown().await;
}

/// Operations that can ask and declare no fields at all: they take any input (`shape::check` lets an
/// operation without fields through, for free JSON), so an unknown field is not refused there. This
/// list may only shrink (safety review six, finding 52): give a new operation its fields instead.
const ANY_INPUT: &[&str] = &[
    "briefings.end_of_day",
    "briefings.today",
    "computer.release",
    "dashboards.list",
    "dashboards.templates",
    "files.empty_trash",
    "insights.scan",
    "money.recurring_revenue",
    "money.recurring_run",
    "objects.types",
    "watches.list",
];

#[tokio::test(flavor = "multi_thread")]
async fn no_question_takes_fields_it_does_not_declare() {
    let k = testkit::kernel(chausar_engine::modules()).await;
    let any: BTreeSet<String> = k
        .ops()
        .iter()
        .filter(|o| o.spec.agent && (o.spec.effect >= Effect::Act || o.has_facts()))
        .filter(|o| chausar_kernel::shown::known_fields(&o.spec.input_schema).is_none())
        .map(|o| o.spec.name.clone())
        .collect();
    let listed: BTreeSet<String> = ANY_INPUT.iter().map(|s| s.to_string()).collect();
    let new: Vec<_> = any.difference(&listed).collect();
    let gone: Vec<_> = listed.difference(&any).collect();
    assert!(
        new.is_empty() && gone.is_empty(),
        "These ask and take any field; declare their fields: {new:?}\n\
         These now declare their fields or are gone; take them off ANY_INPUT: {gone:?}"
    );
    // A field none of them knows is refused by name everywhere else, before anything is asked.
    let me = testkit::owner(&k);
    let e = me.call("money.invoice_issue", json!({"id": "inv_x", "about_ids": ["x00"]})).await.unwrap_err();
    assert!(e.message.contains("\"about_ids\""), "{e:?}");
    k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn crm_creation_says_which_record_will_be_saved() {
    let k = testkit::kernel(chausar_engine::modules()).await;
    let agent = testkit::agent(&k, "agt_intake");
    let op = "objects.customer_create";
    let input = json!({"type":"lead","state":"contacted","fields":{
        "name":"Harbour Lighting inquiry","email":"DESK@HARBOUR-LIGHTING.EXAMPLE","source":"referral"
    }});
    let (_, facts) = agent.facts(op, &input).await.unwrap();
    assert!(facts.unread.is_none());
    for value in
        ["Lead", "contacted", "Harbour Lighting inquiry", "desk@harbour-lighting.example", "referral"]
    {
        assert!(facts.shown.iter().any(|line| line.text == value), "{:?}", facts.shown);
    }
    k.shutdown().await;
}
