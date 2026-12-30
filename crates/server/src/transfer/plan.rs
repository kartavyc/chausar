//! Which tables travel with a workspace, and how: one answer for export, import and the screens.
//!
//! Every table of the assembled engine has a declared fate in `FATES`. A table that travels is
//! either **data** (records, as they are) or a **power** (a level, a schedule, a share, a consent,
//! a sign-in: something that acts or lets others act). Powers arrive asleep and are shown on the
//! arrival page; `Arrives` says what happens to them on the way. A table that does not travel says
//! why, in words the owner can read. `crates/engine/tests/transfer.rs` fails when a table of any
//! module has no fate, so a new table cannot be forgotten.
//!
//! How a travelling table finds its workspace is worked out from the schema: its own
//! `workspace_id`, or its parent through a foreign key or a link declared in `LINKS`, or, for rows
//! kept once by their content, the travelling rows that use them (`SHARED`).

use chausar_kernel::Result;
use chausar_kernel::rusqlite::{self, Connection};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Fate {
    /// Records. They travel as they are.
    Data,
    /// Something that acts or lets others act. It travels, arrives asleep and is listed on the
    /// arrival page (the words say which columns hold the power).
    Power(&'static str, Arrives),
    /// Never comes in from a file. A move between the owner's own engines takes it when `moves`.
    Dropped { why: &'static str, moves: bool },
    /// Stays with the engine that has it, for the reason given. `shown` puts it in the list the
    /// owner reads ("what stays").
    Stays { why: &'static str, shown: bool },
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Arrives {
    /// As it was; asleep until the owner switches the workspace on, then the module's own default.
    Asleep,
    /// Switched off on the way (`OFF`); the owner may switch it back on on the arrival page.
    Off,
}

use Arrives::{Asleep, Off};
use Fate::{Data, Dropped, Power, Stays};

const ENGINE: Fate = Stays { why: "Part of this engine itself, not of any workspace.", shown: false };
const HISTORY: Fate =
    Stays { why: "The record of what this engine did, kept by the engine that did it.", shown: true };
const THIS_COMPUTER: Fate =
    Stays { why: "Set up for this computer; set it up again on the other one.", shown: true };

/// The fate of every table. Sorted by name.
pub const FATES: &[(&str, Fate)] = &[
    ("account_passkeys", THIS_COMPUTER),
    ("account_payments", ENGINE),
    ("account_rate_limits", ENGINE),
    ("account_requests", ENGINE),
    ("account_sessions", ENGINE),
    ("agent_ai_fallbacks", THIS_COMPUTER),
    ("agent_call_preferences", THIS_COMPUTER),
    ("agent_calls", HISTORY),
    ("agent_instruction_versions", HISTORY),
    ("agent_next_ai", THIS_COMPUTER),
    ("agent_notification_preferences", ENGINE),
    ("agent_portraits", Data),
    ("agent_session_history", THIS_COMPUTER),
    (
        "agent_sessions",
        Stays {
            why: "Threads kept by AI programs on this computer. On the other engine a conversation goes on in a new thread, from its own messages.",
            shown: true,
        },
    ),
    ("agents", Power("profile: how freely the agent acts, its tools and provider", Asleep)),
    ("app_studio_links", THIS_COMPUTER),
    (
        "approvals",
        // Delivery evidence belongs to the original program connection too.
        Dropped {
            why: "A yes given here is never a yes somewhere else. Requests still open are asked again there.",
            moves: false,
        },
    ),
    ("audit_forwarding", THIS_COMPUTER),
    ("bank_lines", Data),
    ("briefing_notes", Data),
    (
        "briefing_primary",
        Dropped {
            why: "Choose the primary agent and daily updates again on the other engine.",
            moves: false,
        },
    ),
    ("briefing_sends", Data),
    ("briefing_settings", Power("value: when a briefing goes out by itself", Asleep)),
    (
        "briefing_updates",
        Dropped { why: "Home keeps its daily update history on this engine.", moves: false },
    ),
    ("browser_agent_defaults", THIS_COMPUTER),
    ("browser_annotations", Data),
    ("browser_downloads", Data),
    (
        "browser_held",
        Stays { why: "What a browser on this computer held back belongs to that browser.", shown: false },
    ),
    ("browser_history", Data),
    (
        "browser_profile_agents",
        Stays {
            why: "Which agent may use which signed-in browser profile; the profiles stay on this computer.",
            shown: false,
        },
    ),
    ("browser_profiles", Stays { why: "Browser sign-ins and cookies stay on this computer.", shown: true }),
    ("browser_site_permissions", THIS_COMPUTER),
    ("browser_sites", THIS_COMPUTER),
    ("browser_steps", Data),
    ("browser_supervised_assignments", THIS_COMPUTER),
    ("browser_supervised_profiles", THIS_COMPUTER),
    ("browser_tab_shares", THIS_COMPUTER),
    ("browser_tabs", Stays { why: "Open browser tabs on this computer.", shown: false }),
    ("cal_attendance_grants", THIS_COMPUTER),
    ("cal_attendance_rules", THIS_COMPUTER),
    ("cal_booking_checks", THIS_COMPUTER),
    ("cal_calendars", Data),
    ("cal_events", Data),
    ("cal_reminder_sources", THIS_COMPUTER),
    ("cal_reminders", THIS_COMPUTER),
    ("careers_access", Power("mode: what an agent may do in careers", Asleep)),
    ("careers_applications", Power("approved: an application the owner agreed to send", Asleep)),
    (
        "careers_approach_questions",
        Dropped {
            why: "Questions and answers authorizing employer email stay on the original engine",
            moves: false,
        },
    ),
    ("careers_availability", Data),
    ("careers_candidates", Data),
    ("careers_clocks", Power("state: a clock that runs out and acts", Asleep)),
    ("careers_companies", Data),
    ("careers_constraints", Data),
    ("careers_costs", Data),
    ("careers_cutovers", Data),
    ("careers_documents", Data),
    ("careers_dossiers", Data),
    ("careers_employers", Data),
    ("careers_enabled", Power("careers switched on for a candidate", Asleep)),
    ("careers_evidence", Data),
    ("careers_flags", Data),
    ("careers_gate_decisions", Data),
    ("careers_held", Data),
    ("careers_import_rows", Data),
    ("careers_imports", Data),
    ("careers_interviews", Data),
    ("careers_lead_submissions", Data),
    ("careers_leads", Data),
    ("careers_lookups", Data),
    (
        "careers_notices",
        Power("state, send_at: messages to candidates that wait for their time of day", Asleep),
    ),
    ("careers_opportunities", Data),
    ("careers_outreach", Data),
    ("careers_page_answers", Data),
    ("careers_pages", Power("token_hash: a page served to anyone with its link", Off)),
    ("careers_pins", Data),
    ("careers_policies", Data),
    ("careers_policy_reads", Data),
    ("careers_postings", Data),
    ("careers_profile_cards", Data),
    ("careers_questions", Data),
    ("careers_refusals", Data),
    ("careers_replies", Data),
    ("careers_reports", Data),
    ("careers_roles", Data),
    ("careers_sends", Data),
    ("careers_settings", Data),
    ("careers_shadow_days", Data),
    ("careers_shadows", Data),
    ("careers_sightings", Data),
    ("careers_signals", Data),
    ("careers_sources", Power("state, next_at: job sources read on a schedule", Asleep)),
    ("careers_stage_log", Data),
    ("careers_statements", Data),
    ("careers_strangers", Data),
    ("careers_submission_sites", Power("allowed: sites applications may be sent through", Asleep)),
    ("careers_sweeps", Data),
    ("careers_terms", Data),
    ("careers_todos", Data),
    ("careers_tombstones", Data),
    ("careers_unplaced", Data),
    ("careers_watches", Data),
    ("channel_alert_preferences", ENGINE),
    ("channel_automatic_routing", THIS_COMPUTER),
    ("channel_continuations", THIS_COMPUTER),
    ("channel_folders", THIS_COMPUTER),
    ("channel_instruction_origins", ENGINE),
    ("channel_memories", Data),
    ("channel_owner_origins", ENGINE),
    ("channel_route_requests", THIS_COMPUTER),
    ("chat_colours", ENGINE),
    ("chat_follow_ups", THIS_COMPUTER),
    ("chrome_access", THIS_COMPUTER),
    ("client_request_limit", ENGINE),
    ("client_requests", ENGINE),
    ("computer_actions", HISTORY),
    (
        "computer_apps",
        Stays { why: "Which apps on this computer agents may use is decided on each computer.", shown: true },
    ),
    ("computer_control", Stays { why: "Control of this computer's apps.", shown: false }),
    ("computer_machine_assignments", ENGINE),
    ("computer_machine_recovery_reviews", ENGINE),
    (
        "computer_machines",
        Stays {
            why: "Remote computers and their private disks stay with the engine and provider that set them up.",
            shown: true,
        },
    ),
    (
        "computer_sandboxes",
        Stays {
            why: "Disposable development sandboxes are managed on the Linux engine that created them.",
            shown: true,
        },
    ),
    ("computer_views", ENGINE),
    (
        "connections",
        Power(
            "state: a sign-in to an outside account; its keys stay here, so it needs signing in again",
            Asleep,
        ),
    ),
    (
        "consent_records",
        Power(
            "granted: someone agreed to be contacted. A refusal holds at once; an agreement counts only once the owner accepts it",
            Off,
        ),
    ),
    ("content_assets", Data),
    ("content_brands", Data),
    ("content_collection_items", Data),
    ("content_collections", Data),
    ("content_generations", Data),
    // Run and open-order caps and per-type approval requirements only restrict spending.
    ("content_paid_limits", Data),
    ("content_project_versions", Data),
    ("content_projects", Data),
    ("content_renders", Data),
    ("content_tools", THIS_COMPUTER),
    ("content_usage", Data),
    ("conversation_agents", Data),
    ("conversation_cart_items", THIS_COMPUTER),
    (
        "conversation_memory_shares",
        Stays {
            why: "Memory service approvals and cleanup records belong to the engine that sent the chat text.",
            shown: true,
        },
    ),
    ("conversation_reads", ENGINE),
    // Includes channel settings and discussion links. The folder is a workspace-relative shortcut.
    ("conversations", Data),
    ("dashboard_alerts", Power("enabled: an alert that raises insights", Asleep)),
    ("dashboard_comments", Data),
    ("dashboard_page_fields", THIS_COMPUTER),
    ("dashboard_page_origins", Data),
    ("dashboard_page_reviewers", THIS_COMPUTER),
    (
        "dashboard_page_routines",
        Stays { why: "Routine buttons you approved work with a private chat on this engine.", shown: false },
    ),
    (
        "dashboard_reader_state",
        Stays { why: "Private notes and checkmarks belong to readers of this engine.", shown: false },
    ),
    (
        "dashboard_revision_requests",
        Stays {
            why: "An agent asked to revise a page works from a private chat on this engine.",
            shown: false,
        },
    ),
    ("dashboard_revisions", Data),
    ("dashboard_shares", Power("token_hash: a dashboard served to anyone with its link", Off)),
    ("dashboard_snapshots", Data),
    ("dashboard_versions", Data),
    ("dashboards", Power("schedule: snapshots taken on a schedule", Asleep)),
    ("decisions", HISTORY),
    ("device_access_history", ENGINE),
    // Custom roles and assignments refer to linked devices on this engine.
    ("device_custom_role_assignments", ENGINE),
    ("device_custom_role_grants", ENGINE),
    ("device_custom_roles", ENGINE),
    ("device_team_admins", ENGINE),
    ("device_team_history", ENGINE),
    ("device_teams", ENGINE),
    // Device agent grants stay with their devices on this engine.
    ("devices", ENGINE),
    ("direct_messages", ENGINE),
    ("email_accounts", THIS_COMPUTER),
    ("event_cursors", ENGINE),
    ("events", HISTORY),
    (
        "file_links",
        Dropped { why: "Links to folders on this computer never go to another one.", moves: false },
    ),
    ("file_quotas", Data),
    ("file_shared_folders", Data),
    (
        "file_shared_grants",
        Dropped { why: "Choose who can use shared folders again after a move.", moves: false },
    ),
    ("file_shared_versions", Data),
    ("file_snapshots", Data),
    ("file_versions", Data),
    ("files", Data),
    ("files_fts", Data),
    ("forgotten_addresses", Data),
    ("held_events", ENGINE),
    ("holds", ENGINE),
    ("inbox_business_notes", THIS_COMPUTER),
    ("inbox_followups", Power("due_at, approval_id: a message that sends itself later", Asleep)),
    ("inbox_identities", Data),
    ("inbox_mail_recovery", THIS_COMPUTER),
    ("inbox_messages", Data),
    ("inbox_outbox", Power("state: messages waiting to be sent", Asleep)),
    ("inbox_people", Data),
    ("inbox_reply_facts", THIS_COMPUTER),
    ("inbox_reply_library", THIS_COMPUTER),
    ("inbox_reply_watches", THIS_COMPUTER),
    ("inbox_seen", Data),
    ("inbox_settings", Data),
    ("inbox_slack_reviews", THIS_COMPUTER),
    ("inbox_telegram_groups", THIS_COMPUTER),
    ("inbox_telegram_pairs", THIS_COMPUTER),
    ("inbox_telegram_routes", THIS_COMPUTER),
    ("inbox_threads", Power("assigned_agent: the agent that answers a conversation", Asleep)),
    ("insight_threads", Data),
    ("insights", Data),
    ("job_steps", Dropped { why: "Saved steps of work under way.", moves: true }),
    (
        "jobs",
        Dropped {
            why: "Work queued here. A move between your own engines takes it along; a file never does.",
            moves: true,
        },
    ),
    ("mail_filing_rules", THIS_COMPUTER),
    ("mail_folder_sync", THIS_COMPUTER),
    ("market_bills", Data),
    (
        "market_identity",
        Stays { why: "Your name as a publisher, whose secret key stays in this engine's safe.", shown: true },
    ),
    ("market_install_changes", Data),
    ("market_installations", Data),
    ("market_kept", Data),
    (
        "market_keys",
        Dropped {
            why: "Publishers' keys you trusted. A move takes them along; from a file, they are trusted again when you next install from them.",
            moves: true,
        },
    ),
    ("market_packages", Data),
    ("market_report_drafts", Data),
    ("market_report_marks", Data),
    (
        "market_sources",
        Stays {
            why: "Where packages are read from (folders on this computer and addresses); add them again.",
            shown: true,
        },
    ),
    ("market_submissions", THIS_COMPUTER),
    ("mcp_callbacks", THIS_COMPUTER),
    // A server set up from an offer travels, but stays cut off where the offer was never made.
    ("mcp_offer_workspaces", THIS_COMPUTER),
    ("mcp_offers", THIS_COMPUTER),
    ("mcp_servers", Power("transport: a program or address agents may use as a tool", Asleep)),
    ("memories", Data),
    ("memory_uses", Data),
    ("message_edits", Data),
    ("message_parts", Data),
    ("message_reactions", Data),
    ("messages", Data),
    ("model_client_keys", ENGINE),
    ("money_buyers", Data),
    ("money_goals", Data),
    ("money_series", Data),
    ("moved_refusals", Data),
    ("moves", ENGINE),
    (
        "net_seen",
        Dropped { why: "Web addresses this engine has read, which agents may then follow.", moves: false },
    ),
    (
        "net_unseen",
        Dropped { why: "Web addresses this engine has read, which agents may then follow.", moves: false },
    ),
    ("object_changes", Data),
    ("object_links", Data),
    ("object_type_versions", Data),
    ("object_types", Power("actions: buttons that run operations", Asleep)),
    ("objects", Data),
    ("objects_import_lines", Data),
    ("objects_imports", Data),
    ("objects_layouts", Data),
    ("outreach_breakers", Data),
    ("outreach_exclusions", Data),
    ("outreach_firsts", Data),
    ("outreach_purposes", Data),
    ("outreach_replies", Data),
    ("outreach_rules", Power("enabled: rules for outreach", Asleep)),
    ("outreach_sends", Data),
    ("outreach_sequences", Power("state, next_at: messages sent on a schedule", Asleep)),
    ("outreach_settings", Data),
    ("outreach_steps", Power("approved_*: steps the owner agreed to send", Asleep)),
    ("outreach_suppressions", Data),
    ("outreach_unplaced", Data),
    ("pairings", ENGINE),
    ("personal_follow_up_decisions", ENGINE),
    ("phone_lines", THIS_COMPUTER),
    ("plan_activations", Power("state: a plan that was being switched on; it needs a new yes here", Asleep)),
    ("plan_changes", Data),
    ("plan_made", Data),
    ("plan_option_versions", Data),
    ("plan_option_words", Data),
    ("plan_options", Data),
    ("plan_progress", Data),
    ("plan_skill", Data),
    ("plan_versions", Data),
    ("plans", Data),
    ("policies", Power("rule, enabled: what agents may do without asking", Asleep)),
    ("policy_uses", Data),
    ("profile_facts", Data),
    ("profile_removed", Data),
    ("provider_allowed", THIS_COMPUTER),
    ("provider_choices", THIS_COMPUTER),
    ("provider_prompt_cache", THIS_COMPUTER),
    (
        "providers",
        Stays { why: "AI services are connected on each computer; connect them there.", shown: true },
    ),
    ("queued_messages", Power("state: messages waiting for an agent, which it answers by itself", Asleep)),
    (
        "receipt_calls",
        Dropped {
            why: "Records of what was sent from here. A move between your own engines takes them, so nothing is sent twice.",
            moves: true,
        },
    ),
    (
        "receipts",
        Dropped {
            why: "Records of what was sent from here. A move between your own engines takes them, so nothing is sent twice.",
            moves: true,
        },
    ),
    (
        "record_confirmations",
        Dropped {
            why: "A person's yes that a record belongs to its client is never a yes somewhere else. The record asks again there.",
            moves: false,
        },
    ),
    // Room digest preferences and their original message links travel with the chat.
    ("room_digest_senders", Data),
    ("room_digest_updates", Data),
    ("routine_follows", Data),
    ("routine_log", Data),
    ("routine_wakes", Data),
    ("routines", Power("state, next_at: work that starts on a schedule", Asleep)),
    ("run_calls", Power("approval_id, state: calls an agent made, some waiting for a yes", Asleep)),
    ("run_inputs", Data),
    ("run_waits", Power("until: an agent waiting to go on by itself", Asleep)),
    // Keep device provenance on sleeping runs. An absent device cannot start work on the new engine.
    ("runs", Power("state: runs under way, which an agent goes on with by itself", Asleep)),
    ("schema_migrations", ENGINE),
    ("scim_directories", ENGINE),
    ("scim_users", ENGINE),
    (
        "secrets",
        Stays { why: "Keys and passwords never leave this engine. Sign in again there.", shown: true },
    ),
    ("servers", ENGINE),
    ("settings", ENGINE),
    ("sites", Power("form_off_at: a website form that takes enquiries from the public", Off)),
    ("sites_enquiries", Data),
    ("sites_files", Data),
    ("sites_handovers", Data),
    ("sites_measures", Data),
    (
        "sites_previews",
        Dropped {
            why: "A link to look at a website lasts two hours on the engine that made it.",
            moves: false,
        },
    ),
    (
        "sites_publications",
        Dropped { why: "Website links stay on this Chausar. Publish again on the new one.", moves: false },
    ),
    ("sites_texts", Data),
    ("sites_versions", Data),
    ("skill_folders", THIS_COMPUTER),
    ("skill_uses", Data),
    ("skill_versions", Data),
    ("skills", Data),
    ("soak_runs", ENGINE),
    ("social_numbers", Data),
    (
        "social_posts",
        Power(
            "state, due_at: posts that go to a public account at their time; one that was said yes to on another engine needs a new yes here",
            Asleep,
        ),
    ),
    ("social_results", Stays { why: "Private post results stay on this engine.", shown: true }),
    ("suppressions", Data),
    ("task_links", Data),
    ("task_people", THIS_COMPUTER),
    ("task_private_scratchpads", ENGINE),
    ("task_scratchpads", Data),
    ("task_set_aside", Data),
    ("tasks", Power("due_at: tasks that start an agent when due", Asleep)),
    ("team_name_grants", ENGINE),
    ("team_name_offers", ENGINE),
    ("terminals", Stays { why: "Terminals and programs running on this computer.", shown: true }),
    ("transfer_arrived", ENGINE),
    ("transfer_files", ENGINE),
    ("transfer_tickets", ENGINE),
    ("transfers", ENGINE),
    ("transitions", HISTORY),
    ("usage_records", Data),
    ("voice_kept", Stays { why: "Voice recordings kept on this computer.", shown: true }),
    ("watches", Power("state: a page or search checked again and again by itself", Asleep)),
    ("web_secrets", Stays { why: "Saved website passwords stay here; add them again there.", shown: true }),
    ("workers", Stays { why: "Which engine works in a workspace is this engine's to know.", shown: false }),
    ("workflow_definitions", Data),
    ("workflow_drafts", Data),
    ("workflow_fires", Data),
    ("workflow_rounds", Data),
    ("workflow_runs", Power("state: runs under way, which go on by themselves", Asleep)),
    ("workflow_steps", Power("state: steps waiting to run", Asleep)),
    ("workflow_tests", Data),
    ("workflow_triggers", Power("triggers and webhooks that start workflows", Asleep)),
    ("workflow_versions", Data),
    ("workflows", Power("live_version: a workflow that runs when its trigger fires", Asleep)),
    ("workspaces", Data),
];

/// Links the schema does not declare: `(child, column, parent, parent column)`.
pub const LINKS: &[(&str, &str, &str, &str)] = &[
    ("dashboard_versions", "dashboard_id", "dashboards", "id"),
    ("policy_uses", "policy_id", "policies", "id"),
    ("workflow_fires", "trigger_id", "workflow_triggers", "id"),
    ("run_inputs", "run_id", "runs", "id"),
];
/// Rows kept once for every workspace, named by the SHA-256 of their content:
/// `(table, key, content column, [(table that uses them, column)])`. An arriving one must be named
/// by its own content, so it can never stand for another.
/// Tables that use a shared row, and the column that names it.
pub type UsedBy = &'static [(&'static str, &'static str)];
pub const SHARED: &[(&str, &str, &str, UsedBy)] =
    &[("workflow_definitions", "hash", "body", &[("workflow_versions", "hash"), ("workflow_runs", "hash")])];
/// Search indexes over a travelling table, keyed by the parent's row number:
/// `(index, parent, row number column)`. Made again on arrival from the parent's new numbers.
pub const INDEXES: &[(&str, &str, &str)] = &[
    ("messages_fts", "messages", "seq"),
    ("memories_fts", "memories", "seq"),
    ("objects_fts", "objects", "seq"),
];
/// Row numbers given anew on arrival, besides integer primary keys: `(table, column)`.
pub const RENUMBER: &[(&str, &str)] = &[("memories", "seq")];
/// What a power switched off on the way becomes: `(table, column, SQL value, only rows where)`.
/// The value before is kept, so the owner can switch it back on.
pub const OFF: &[(&str, &str, &str, &str)] = &[
    ("consent_records", "valid_until", ":now", "granted=1"),
    ("dashboard_shares", "revoked_at", ":now", "revoked_at IS NULL"),
    ("careers_pages", "expires_at", ":now", "expires_at IS NULL OR expires_at > :now"),
    ("sites", "form_off_at", ":now", "form_off_at IS NULL"),
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Route {
    /// The table's own column names the workspace (`id` for `workspaces`).
    Own { col: String },
    /// Rows whose `col` holds a travelling `parent`'s `parent_col`.
    Child { col: String, parent: String, parent_col: String },
    /// Rows kept once by `key`, used by travelling rows.
    Shared { key: String, used_by: Vec<(String, String)> },
    /// A search index rebuilt from its parent.
    Index { parent: String, rowid: String },
}

#[derive(Debug, Clone)]
pub struct Travels {
    pub table: String,
    pub fate: Fate,
    pub route: Route,
    pub columns: Vec<String>,
    /// Columns given anew on arrival (row numbers).
    pub renumber: Vec<String>,
    /// What to keep the order by: the rowid, or the primary key of a table without one.
    pub order: String,
}
#[derive(Debug, Clone, Default)]
pub struct Plan {
    /// Parents before children.
    pub travel: Vec<Travels>,
    pub stays: Vec<(String, Fate)>,
    /// Tables nobody has decided about; nothing is exported while there are any.
    pub unknown: Vec<String>,
    /// Travelling tables whose way to their workspace cannot be worked out.
    pub unrouted: Vec<String>,
}

pub fn fate(table: &str) -> Option<Fate> {
    FATES.binary_search_by(|(t, _)| (*t).cmp(table)).ok().map(|i| FATES[i].1)
}
pub(crate) fn columns(c: &Connection, table: &str) -> Result<Vec<String>> {
    let mut q = c.prepare(&format!("SELECT name FROM pragma_table_info('{table}')"))?;
    Ok(q.query_map([], |r| r.get::<_, String>(0))?.collect::<rusqlite::Result<_>>()?)
}
pub(crate) fn integer_key_name(c: &Connection, table: &str) -> Result<Option<String>> {
    integer_key(c, table)
}
fn integer_key(c: &Connection, table: &str) -> Result<Option<String>> {
    let mut q =
        c.prepare(&format!("SELECT name, upper(type) FROM pragma_table_info('{table}') WHERE pk>0"))?;
    let keys: Vec<(String, String)> =
        q.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<rusqlite::Result<_>>()?;
    Ok(match keys.as_slice() {
        [(name, ty)] if ty == "INTEGER" => Some(name.clone()),
        _ => None,
    })
}

impl Plan {
    pub fn of(c: &Connection) -> Result<Plan> {
        let mut q = c.prepare("SELECT name, sql FROM sqlite_master WHERE type='table' AND name NOT LIKE 'sqlite\\_%' ESCAPE '\\' ORDER BY name")?;
        let all: Vec<(String, Option<String>)> =
            q.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<rusqlite::Result<_>>()?;
        // The tables SQLite keeps behind each full-text index.
        let virtuals: BTreeSet<String> = all
            .iter()
            .filter(|(_, sql)| {
                sql.as_deref().is_some_and(|s| s.to_uppercase().contains("CREATE VIRTUAL TABLE"))
            })
            .map(|(n, _)| n.clone())
            .collect();
        let shadow = |n: &str| {
            virtuals.iter().any(|v| {
                n.strip_prefix(v.as_str())
                    .and_then(|r| r.strip_prefix('_'))
                    .is_some_and(|s| ["data", "idx", "content", "docsize", "config"].contains(&s))
            })
        };
        let mut plan = Plan::default();
        let mut travelling: BTreeMap<String, Fate> = BTreeMap::new();
        for (name, _) in &all {
            if shadow(name) {
                continue;
            }
            if let Some((_, parent, _)) = INDEXES.iter().find(|(i, _, _)| i == name) {
                let _ = parent;
                travelling.insert(name.clone(), Data);
                continue;
            }
            match fate(name) {
                None => plan.unknown.push(name.clone()),
                Some(f @ (Data | Power(..))) => {
                    travelling.insert(name.clone(), f);
                }
                Some(f @ Dropped { .. }) => {
                    travelling.insert(name.clone(), f);
                }
                Some(f) => plan.stays.push((name.clone(), f)),
            }
        }
        // Routes, parents first: a child waits until its parent has one.
        let mut routed: BTreeMap<String, Route> = BTreeMap::new();
        let mut order: Vec<String> = vec![];
        let mut pending: Vec<String> = travelling.keys().cloned().collect();
        pending.sort_by_key(|t| (t != "workspaces", t.clone()));
        for _round in 0..8 {
            let mut left = vec![];
            for t in pending {
                match route(c, &t, &routed)? {
                    Some(r) => {
                        routed.insert(t.clone(), r);
                        order.push(t);
                    }
                    None => left.push(t),
                }
            }
            pending = left;
            if pending.is_empty() {
                break;
            }
        }
        plan.unrouted = pending;
        for t in order {
            let fate = travelling[&t];
            let route = routed.remove(&t).expect("routed");
            let columns = columns(c, &t)?;
            let mut renumber: Vec<String> =
                RENUMBER.iter().filter(|(x, _)| *x == t).map(|(_, col)| col.to_string()).collect();
            if !matches!(route, Route::Index { .. })
                && let Some(k) = integer_key(c, &t)?
            {
                renumber.push(k);
            }
            let order = if c.prepare(&format!("SELECT rowid FROM \"{t}\" LIMIT 0")).is_ok() {
                "rowid".to_string()
            } else {
                let mut q =
                    c.prepare(&format!("SELECT name FROM pragma_table_info('{t}') WHERE pk>0 ORDER BY pk"))?;
                let pk: Vec<String> = q.query_map([], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?;
                pk.iter().map(|k| format!("\"{k}\"")).collect::<Vec<_>>().join(",")
            };
            plan.travel.push(Travels { table: t, fate, route, columns, renumber, order });
        }
        Ok(plan)
    }
    /// Tables that may come in from this kind of file.
    pub fn arriving(&self, moving: bool) -> impl Iterator<Item = &Travels> {
        self.travel.iter().filter(move |t| match t.fate {
            Dropped { moves, .. } => moving && moves,
            _ => true,
        })
    }
    pub fn get(&self, table: &str) -> Option<&Travels> {
        self.travel.iter().find(|t| t.table == table)
    }
    /// SQL selecting the rows of `table` that belong to workspace `?1`.
    pub fn rows_sql(&self, table: &str) -> Option<String> {
        let t = self.get(table)?;
        let order = if t.order.is_empty() { String::new() } else { format!(" ORDER BY {}", t.order) };
        let cols = t.columns.iter().map(|c| format!("\"{c}\"")).collect::<Vec<_>>().join(",");
        Some(format!("SELECT {cols} FROM \"{table}\" WHERE {}{order}", self.belongs(table)?))
    }
    /// A condition true for rows of `table` that belong to workspace `?1`.
    pub fn belongs(&self, table: &str) -> Option<String> {
        let t = self.get(table)?;
        let belongs = match &t.route {
            Route::Own { col } => format!("\"{col}\"=?1"),
            Route::Child { col, parent, parent_col } => {
                format!(
                    "\"{col}\" IN (SELECT \"{parent_col}\" FROM \"{parent}\" WHERE {})",
                    self.belongs(parent)?
                )
            }
            Route::Shared { key, used_by } => {
                let uses = used_by
                    .iter()
                    .filter_map(|(u, col)| {
                        Some(format!("SELECT \"{col}\" FROM \"{u}\" WHERE {}", self.belongs(u)?))
                    })
                    .collect::<Vec<_>>()
                    .join(" UNION ");
                format!("\"{key}\" IN ({uses})")
            }
            Route::Index { parent, rowid } => {
                format!("rowid IN (SELECT \"{rowid}\" FROM \"{parent}\" WHERE {})", self.belongs(parent)?)
            }
        };
        Some(match table {
            "jobs" => format!(
                "{belongs} AND kind NOT IN ('agents.leave_session','agents.route_channel','agents.compact_chat','kernel.task_callback')"
            ),
            _ => belongs,
        })
    }
    /// What stays, in the owner's words, each reason once.
    pub fn stays_in_words(&self) -> Vec<String> {
        let mut out: Vec<String> = vec![];
        let fates = self.stays.iter().map(|(_, f)| *f).chain(self.travel.iter().map(|t| t.fate));
        for f in fates {
            let why = match f {
                Stays { why, shown: true } => why,
                Dropped { why, .. } => why,
                _ => continue,
            };
            if !out.iter().any(|w| w == why) {
                out.push(why.to_string());
            }
        }
        out
    }
}

fn route(c: &Connection, t: &str, routed: &BTreeMap<String, Route>) -> Result<Option<Route>> {
    if t == "workspaces" {
        return Ok(Some(Route::Own { col: "id".into() }));
    }
    if let Some((_, parent, rowid)) = INDEXES.iter().find(|(i, _, _)| *i == t) {
        return Ok(routed
            .contains_key(*parent)
            .then(|| Route::Index { parent: parent.to_string(), rowid: rowid.to_string() }));
    }
    if let Some((_, key, _, used)) = SHARED.iter().find(|(s, ..)| *s == t) {
        if !used.iter().all(|(u, _)| routed.contains_key(*u)) {
            return Ok(None);
        }
        let used_by = used.iter().map(|(u, c)| (u.to_string(), c.to_string())).collect();
        return Ok(Some(Route::Shared { key: key.to_string(), used_by }));
    }
    let cols = columns(c, t)?;
    if cols.iter().any(|c| c == "workspace_id") {
        return Ok(Some(Route::Own { col: "workspace_id".into() }));
    }
    let mut parents: Vec<(String, String, String)> = LINKS
        .iter()
        .filter(|(child, ..)| *child == t)
        .map(|(_, col, p, pc)| (col.to_string(), p.to_string(), pc.to_string()))
        .collect();
    let mut q = c.prepare(&format!(
        "SELECT \"from\", \"table\", coalesce(\"to\",'id') FROM pragma_foreign_key_list('{t}')"
    ))?;
    parents.extend(
        q.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?.collect::<rusqlite::Result<Vec<_>>>()?,
    );
    Ok(parents
        .into_iter()
        .find(|(_, p, _)| routed.contains_key(p))
        .map(|(col, parent, parent_col)| Route::Child { col, parent, parent_col }))
}

#[test]
fn transfer_tables_are_strictly_sorted_for_lookup() {
    for pair in FATES.windows(2) {
        let (left, right) = (pair[0].0, pair[1].0);
        assert!(left < right, "transfer table {left} must come before {right} without duplicates");
    }
}
