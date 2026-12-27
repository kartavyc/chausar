//! The catalogue that ships with Chausar: every file under `catalog/`, built into the program so
//! nothing has to be fetched. A test checks this list against the folder; regenerate it when you add
//! a file (see `docs/handover/market-catalogue.md`).

use super::package::{self, Package};
use std::collections::BTreeMap;

pub const FILES: &[(&str, &str)] = &[
    ("agents/bookkeeper/agent.yaml", include_str!("../../../../catalog/agents/bookkeeper/agent.yaml")),
    (
        "agents/bookkeeper/instructions.md",
        include_str!("../../../../catalog/agents/bookkeeper/instructions.md"),
    ),
    ("agents/bookkeeper/package.yaml", include_str!("../../../../catalog/agents/bookkeeper/package.yaml")),
    ("agents/front-desk/agent.yaml", include_str!("../../../../catalog/agents/front-desk/agent.yaml")),
    (
        "agents/front-desk/instructions.md",
        include_str!("../../../../catalog/agents/front-desk/instructions.md"),
    ),
    ("agents/front-desk/package.yaml", include_str!("../../../../catalog/agents/front-desk/package.yaml")),
    (
        "agents/project-coordinator/agent.yaml",
        include_str!("../../../../catalog/agents/project-coordinator/agent.yaml"),
    ),
    (
        "agents/project-coordinator/instructions.md",
        include_str!("../../../../catalog/agents/project-coordinator/instructions.md"),
    ),
    (
        "agents/project-coordinator/package.yaml",
        include_str!("../../../../catalog/agents/project-coordinator/package.yaml"),
    ),
    (
        "agents/sales-follow-up/agent.yaml",
        include_str!("../../../../catalog/agents/sales-follow-up/agent.yaml"),
    ),
    (
        "agents/sales-follow-up/instructions.md",
        include_str!("../../../../catalog/agents/sales-follow-up/instructions.md"),
    ),
    (
        "agents/sales-follow-up/package.yaml",
        include_str!("../../../../catalog/agents/sales-follow-up/package.yaml"),
    ),
    (
        "agents/weekly-reporter/agent.yaml",
        include_str!("../../../../catalog/agents/weekly-reporter/agent.yaml"),
    ),
    (
        "agents/weekly-reporter/instructions.md",
        include_str!("../../../../catalog/agents/weekly-reporter/instructions.md"),
    ),
    (
        "agents/weekly-reporter/package.yaml",
        include_str!("../../../../catalog/agents/weekly-reporter/package.yaml"),
    ),
    (
        "dashboards/cash-collection/dashboard.json",
        include_str!("../../../../catalog/dashboards/cash-collection/dashboard.json"),
    ),
    (
        "dashboards/cash-collection/package.yaml",
        include_str!("../../../../catalog/dashboards/cash-collection/package.yaml"),
    ),
    (
        "dashboards/lead-sources/dashboard.json",
        include_str!("../../../../catalog/dashboards/lead-sources/dashboard.json"),
    ),
    (
        "dashboards/lead-sources/package.yaml",
        include_str!("../../../../catalog/dashboards/lead-sources/package.yaml"),
    ),
    (
        "dashboards/spending-watch/dashboard.json",
        include_str!("../../../../catalog/dashboards/spending-watch/dashboard.json"),
    ),
    (
        "dashboards/spending-watch/package.yaml",
        include_str!("../../../../catalog/dashboards/spending-watch/package.yaml"),
    ),
    ("mcp/fetch/package.yaml", include_str!("../../../../catalog/mcp/fetch/package.yaml")),
    ("mcp/fetch/server.yaml", include_str!("../../../../catalog/mcp/fetch/server.yaml")),
    ("mcp/filesystem/package.yaml", include_str!("../../../../catalog/mcp/filesystem/package.yaml")),
    ("mcp/filesystem/server.yaml", include_str!("../../../../catalog/mcp/filesystem/server.yaml")),
    ("mcp/git/package.yaml", include_str!("../../../../catalog/mcp/git/package.yaml")),
    ("mcp/git/server.yaml", include_str!("../../../../catalog/mcp/git/server.yaml")),
    ("mcp/github/package.yaml", include_str!("../../../../catalog/mcp/github/package.yaml")),
    ("mcp/github/server.yaml", include_str!("../../../../catalog/mcp/github/server.yaml")),
    ("mcp/memory/package.yaml", include_str!("../../../../catalog/mcp/memory/package.yaml")),
    ("mcp/memory/server.yaml", include_str!("../../../../catalog/mcp/memory/server.yaml")),
    ("mcp/notion/package.yaml", include_str!("../../../../catalog/mcp/notion/package.yaml")),
    ("mcp/notion/server.yaml", include_str!("../../../../catalog/mcp/notion/server.yaml")),
    ("mcp/playwright/package.yaml", include_str!("../../../../catalog/mcp/playwright/package.yaml")),
    ("mcp/playwright/server.yaml", include_str!("../../../../catalog/mcp/playwright/server.yaml")),
    (
        "mcp/sequential-thinking/package.yaml",
        include_str!("../../../../catalog/mcp/sequential-thinking/package.yaml"),
    ),
    (
        "mcp/sequential-thinking/server.yaml",
        include_str!("../../../../catalog/mcp/sequential-thinking/server.yaml"),
    ),
    ("mcp/stripe/package.yaml", include_str!("../../../../catalog/mcp/stripe/package.yaml")),
    ("mcp/stripe/server.yaml", include_str!("../../../../catalog/mcp/stripe/server.yaml")),
    ("mcp/time/package.yaml", include_str!("../../../../catalog/mcp/time/package.yaml")),
    ("mcp/time/server.yaml", include_str!("../../../../catalog/mcp/time/server.yaml")),
    (
        "skills/accessibility-review/SKILL.md",
        include_str!("../../../../catalog/skills/accessibility-review/SKILL.md"),
    ),
    (
        "skills/accessibility-review/package.yaml",
        include_str!("../../../../catalog/skills/accessibility-review/package.yaml"),
    ),
    ("skills/account-brief/SKILL.md", include_str!("../../../../catalog/skills/account-brief/SKILL.md")),
    (
        "skills/account-brief/package.yaml",
        include_str!("../../../../catalog/skills/account-brief/package.yaml"),
    ),
    ("skills/bug-triage/SKILL.md", include_str!("../../../../catalog/skills/bug-triage/SKILL.md")),
    ("skills/bug-triage/package.yaml", include_str!("../../../../catalog/skills/bug-triage/package.yaml")),
    ("skills/call-review/SKILL.md", include_str!("../../../../catalog/skills/call-review/SKILL.md")),
    ("skills/call-review/package.yaml", include_str!("../../../../catalog/skills/call-review/package.yaml")),
    ("skills/campaign-rights/SKILL.md", include_str!("../../../../catalog/skills/campaign-rights/SKILL.md")),
    (
        "skills/campaign-rights/package.yaml",
        include_str!("../../../../catalog/skills/campaign-rights/package.yaml"),
    ),
    ("skills/change-review/SKILL.md", include_str!("../../../../catalog/skills/change-review/SKILL.md")),
    (
        "skills/change-review/package.yaml",
        include_str!("../../../../catalog/skills/change-review/package.yaml"),
    ),
    (
        "skills/competitor-comparison/SKILL.md",
        include_str!("../../../../catalog/skills/competitor-comparison/SKILL.md"),
    ),
    (
        "skills/competitor-comparison/package.yaml",
        include_str!("../../../../catalog/skills/competitor-comparison/package.yaml"),
    ),
    ("skills/complaint-reply/SKILL.md", include_str!("../../../../catalog/skills/complaint-reply/SKILL.md")),
    (
        "skills/complaint-reply/package.yaml",
        include_str!("../../../../catalog/skills/complaint-reply/package.yaml"),
    ),
    ("skills/creator-results/SKILL.md", include_str!("../../../../catalog/skills/creator-results/SKILL.md")),
    (
        "skills/creator-results/package.yaml",
        include_str!("../../../../catalog/skills/creator-results/package.yaml"),
    ),
    ("skills/daily-brief/SKILL.md", include_str!("../../../../catalog/skills/daily-brief/SKILL.md")),
    ("skills/daily-brief/package.yaml", include_str!("../../../../catalog/skills/daily-brief/package.yaml")),
    ("skills/data-audit/SKILL.md", include_str!("../../../../catalog/skills/data-audit/SKILL.md")),
    ("skills/data-audit/package.yaml", include_str!("../../../../catalog/skills/data-audit/package.yaml")),
    ("skills/decision-check/SKILL.md", include_str!("../../../../catalog/skills/decision-check/SKILL.md")),
    (
        "skills/decision-check/package.yaml",
        include_str!("../../../../catalog/skills/decision-check/package.yaml"),
    ),
    (
        "skills/delivery-acceptance/SKILL.md",
        include_str!("../../../../catalog/skills/delivery-acceptance/SKILL.md"),
    ),
    (
        "skills/delivery-acceptance/package.yaml",
        include_str!("../../../../catalog/skills/delivery-acceptance/package.yaml"),
    ),
    ("skills/enquiry-reply/SKILL.md", include_str!("../../../../catalog/skills/enquiry-reply/SKILL.md")),
    (
        "skills/enquiry-reply/package.yaml",
        include_str!("../../../../catalog/skills/enquiry-reply/package.yaml"),
    ),
    ("skills/evidence-brief/SKILL.md", include_str!("../../../../catalog/skills/evidence-brief/SKILL.md")),
    (
        "skills/evidence-brief/package.yaml",
        include_str!("../../../../catalog/skills/evidence-brief/package.yaml"),
    ),
    (
        "skills/image-descriptions/SKILL.md",
        include_str!("../../../../catalog/skills/image-descriptions/SKILL.md"),
    ),
    (
        "skills/image-descriptions/package.yaml",
        include_str!("../../../../catalog/skills/image-descriptions/package.yaml"),
    ),
    (
        "skills/interface-critique/SKILL.md",
        include_str!("../../../../catalog/skills/interface-critique/SKILL.md"),
    ),
    (
        "skills/interface-critique/package.yaml",
        include_str!("../../../../catalog/skills/interface-critique/package.yaml"),
    ),
    ("skills/internal-update/SKILL.md", include_str!("../../../../catalog/skills/internal-update/SKILL.md")),
    (
        "skills/internal-update/package.yaml",
        include_str!("../../../../catalog/skills/internal-update/package.yaml"),
    ),
    (
        "skills/interview-practice/SKILL.md",
        include_str!("../../../../catalog/skills/interview-practice/SKILL.md"),
    ),
    (
        "skills/interview-practice/package.yaml",
        include_str!("../../../../catalog/skills/interview-practice/package.yaml"),
    ),
    ("skills/lead-qualifying/SKILL.md", include_str!("../../../../catalog/skills/lead-qualifying/SKILL.md")),
    (
        "skills/lead-qualifying/package.yaml",
        include_str!("../../../../catalog/skills/lead-qualifying/package.yaml"),
    ),
    ("skills/listing-audit/SKILL.md", include_str!("../../../../catalog/skills/listing-audit/SKILL.md")),
    (
        "skills/listing-audit/package.yaml",
        include_str!("../../../../catalog/skills/listing-audit/package.yaml"),
    ),
    (
        "skills/meeting-notes-to-tasks/SKILL.md",
        include_str!("../../../../catalog/skills/meeting-notes-to-tasks/SKILL.md"),
    ),
    (
        "skills/meeting-notes-to-tasks/package.yaml",
        include_str!("../../../../catalog/skills/meeting-notes-to-tasks/package.yaml"),
    ),
    (
        "skills/metric-definition/SKILL.md",
        include_str!("../../../../catalog/skills/metric-definition/SKILL.md"),
    ),
    (
        "skills/metric-definition/package.yaml",
        include_str!("../../../../catalog/skills/metric-definition/package.yaml"),
    ),
    ("skills/outreach-draft/SKILL.md", include_str!("../../../../catalog/skills/outreach-draft/SKILL.md")),
    (
        "skills/outreach-draft/package.yaml",
        include_str!("../../../../catalog/skills/outreach-draft/package.yaml"),
    ),
    ("skills/payment-match/SKILL.md", include_str!("../../../../catalog/skills/payment-match/SKILL.md")),
    (
        "skills/payment-match/package.yaml",
        include_str!("../../../../catalog/skills/payment-match/package.yaml"),
    ),
    (
        "skills/payment-reminder/SKILL.md",
        include_str!("../../../../catalog/skills/payment-reminder/SKILL.md"),
    ),
    (
        "skills/payment-reminder/package.yaml",
        include_str!("../../../../catalog/skills/payment-reminder/package.yaml"),
    ),
    ("skills/project-plan/SKILL.md", include_str!("../../../../catalog/skills/project-plan/SKILL.md")),
    (
        "skills/project-plan/package.yaml",
        include_str!("../../../../catalog/skills/project-plan/package.yaml"),
    ),
    (
        "skills/quote-from-brief/SKILL.md",
        include_str!("../../../../catalog/skills/quote-from-brief/SKILL.md"),
    ),
    (
        "skills/quote-from-brief/package.yaml",
        include_str!("../../../../catalog/skills/quote-from-brief/package.yaml"),
    ),
    ("skills/recurring-costs/SKILL.md", include_str!("../../../../catalog/skills/recurring-costs/SKILL.md")),
    (
        "skills/recurring-costs/package.yaml",
        include_str!("../../../../catalog/skills/recurring-costs/package.yaml"),
    ),
    ("skills/release-notes/SKILL.md", include_str!("../../../../catalog/skills/release-notes/SKILL.md")),
    (
        "skills/release-notes/package.yaml",
        include_str!("../../../../catalog/skills/release-notes/package.yaml"),
    ),
    ("skills/renewal-brief/SKILL.md", include_str!("../../../../catalog/skills/renewal-brief/SKILL.md")),
    (
        "skills/renewal-brief/package.yaml",
        include_str!("../../../../catalog/skills/renewal-brief/package.yaml"),
    ),
    ("skills/report-review/SKILL.md", include_str!("../../../../catalog/skills/report-review/SKILL.md")),
    (
        "skills/report-review/package.yaml",
        include_str!("../../../../catalog/skills/report-review/package.yaml"),
    ),
    ("skills/resume-evidence/SKILL.md", include_str!("../../../../catalog/skills/resume-evidence/SKILL.md")),
    (
        "skills/resume-evidence/package.yaml",
        include_str!("../../../../catalog/skills/resume-evidence/package.yaml"),
    ),
    ("skills/role-fit/SKILL.md", include_str!("../../../../catalog/skills/role-fit/SKILL.md")),
    ("skills/role-fit/package.yaml", include_str!("../../../../catalog/skills/role-fit/package.yaml")),
    ("skills/scope-change/SKILL.md", include_str!("../../../../catalog/skills/scope-change/SKILL.md")),
    (
        "skills/scope-change/package.yaml",
        include_str!("../../../../catalog/skills/scope-change/package.yaml"),
    ),
    ("skills/spend-audit/SKILL.md", include_str!("../../../../catalog/skills/spend-audit/SKILL.md")),
    ("skills/spend-audit/package.yaml", include_str!("../../../../catalog/skills/spend-audit/package.yaml")),
    ("skills/sponsor-fit/SKILL.md", include_str!("../../../../catalog/skills/sponsor-fit/SKILL.md")),
    ("skills/sponsor-fit/package.yaml", include_str!("../../../../catalog/skills/sponsor-fit/package.yaml")),
    ("skills/tour-shot-list/SKILL.md", include_str!("../../../../catalog/skills/tour-shot-list/SKILL.md")),
    (
        "skills/tour-shot-list/package.yaml",
        include_str!("../../../../catalog/skills/tour-shot-list/package.yaml"),
    ),
    ("skills/viewing-handoff/SKILL.md", include_str!("../../../../catalog/skills/viewing-handoff/SKILL.md")),
    (
        "skills/viewing-handoff/package.yaml",
        include_str!("../../../../catalog/skills/viewing-handoff/package.yaml"),
    ),
    ("skills/weekly-summary/SKILL.md", include_str!("../../../../catalog/skills/weekly-summary/SKILL.md")),
    (
        "skills/weekly-summary/package.yaml",
        include_str!("../../../../catalog/skills/weekly-summary/package.yaml"),
    ),
    (
        "workflows/friday-money-note/package.yaml",
        include_str!("../../../../catalog/workflows/friday-money-note/package.yaml"),
    ),
    (
        "workflows/friday-money-note/workflow.json",
        include_str!("../../../../catalog/workflows/friday-money-note/workflow.json"),
    ),
    (
        "workflows/late-invoices-weekly/package.yaml",
        include_str!("../../../../catalog/workflows/late-invoices-weekly/package.yaml"),
    ),
    (
        "workflows/late-invoices-weekly/workflow.json",
        include_str!("../../../../catalog/workflows/late-invoices-weekly/workflow.json"),
    ),
    (
        "workflows/month-end-close/package.yaml",
        include_str!("../../../../catalog/workflows/month-end-close/package.yaml"),
    ),
    (
        "workflows/month-end-close/workflow.json",
        include_str!("../../../../catalog/workflows/month-end-close/workflow.json"),
    ),
    (
        "workflows/new-lead-first-reply/package.yaml",
        include_str!("../../../../catalog/workflows/new-lead-first-reply/package.yaml"),
    ),
    (
        "workflows/new-lead-first-reply/workflow.json",
        include_str!("../../../../catalog/workflows/new-lead-first-reply/workflow.json"),
    ),
];

/// Every shipped package. One that does not read is a bug caught by the tests, and left out here.
pub fn packages() -> Vec<Package> {
    let mut by: BTreeMap<String, BTreeMap<String, String>> = BTreeMap::new();
    for (path, text) in FILES {
        let mut parts = path.splitn(3, '/');
        let (Some(kind), Some(id), Some(rest)) = (parts.next(), parts.next(), parts.next()) else { continue };
        by.entry(format!("{kind}/{id}")).or_default().insert(rest.to_string(), text.to_string());
    }
    by.into_values().filter_map(|f| package::parse(f).ok()).collect()
}

#[cfg(test)]
mod tests {
    /// Says which package does not read, and why.
    #[test]
    fn every_shipped_package_reads() {
        let mut by: std::collections::BTreeMap<String, std::collections::BTreeMap<String, String>> =
            Default::default();
        for (path, text) in super::FILES {
            let mut parts = path.splitn(3, '/');
            let (Some(kind), Some(id), Some(rest)) = (parts.next(), parts.next(), parts.next()) else {
                continue;
            };
            by.entry(format!("{kind}/{id}")).or_default().insert(rest.to_string(), text.to_string());
        }
        for (name, files) in by {
            if let Err(e) = super::package::parse(files) {
                panic!("{name}: {} {:?}", e.message, e.detail);
            }
        }
    }
}
