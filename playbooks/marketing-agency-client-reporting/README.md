# Marketing agency client reporting

A reporting desk for agencies that need one reviewed, white-label report per client-month. The workflow drafts Markdown, preserves a private source register and compares only eligible adjacent months. The agency retains the client relationship and chooses what to release.

## Set up the desk

1. Preview the playbook in the Market and review the requirements and permissions. Set your agency-inquiry mailbox, service fee and payment terms. Confirm the tax settings and workspace billing identity with your accountant.
2. Work in a private workspace. Record dated permission before adding an inbound or referred agency contact to the introductions queue. Approve every reply individually.
3. Create a reporting engagement for each end client. Use that client's name and the agency's approved display name. Record written client authority, the paying agency organisation, the agency's reviewer and private handoff route, the agreed reporting timezone and the former preparation time if known. Enter the agreed KPI IDs in a comma-separated list. Move from inquiry to scoped and then active once confirmed.
4. Agree an export owner, regular calendar window and deadline with the reviewer. Treat source identifiers, account aliases, internal receipt references and working papers as private. Save aggregate data and stable evidence references only. Store permitted source exports in your agreed evidence location.

## Enter a client-month

Create a Client reporting month linked to the engagement. Enter the full reporting month as `YYYY-MM`, a date for the agreed deadline and revision `1`. Use one report record per client-month. In the Aggregate source and action register field, paste JSON using the structure below. The example is fictional and contains one KPI for a one-KPI scope.

```json
{
  "task_ref": "agency-task-244",
  "completed": "landing_review",
  "next": "verify_tags",
  "rows": [
    {
      "kpi": "sessions",
      "source": "ga4",
      "account": "site-a",
      "definition": "session-v1",
      "attribution": "event-date",
      "population": "web-traffic-v1",
      "timezone": "Asia/Kolkata",
      "status": "final",
      "value": 1440,
      "from": "2026-11-01",
      "to": "2026-11-30",
      "captured": "2026-12-02",
      "ref": "agency-export-311"
    }
  ]
}
```

| KPI ID | Allowlisted sources | Value |
| --- | --- | --- |
| `sessions` | `ga4` | Count of website sessions |
| `clicks` | `search_console` | Count of search clicks |
| `inquiries` | `crm`, `call_tracking` | Count using the agreed inquiry definition |
| `spend` | `google_ads`, `meta_ads` | Integer minor units, with `currency` set to `INR`, `USD`, `GBP` or `EUR` |

- Include exactly one row for every agreed KPI. Use the same stable tokens for unchanged account, definition, attribution and population. Update the token when its underlying meaning changes. Verify that the export labels match the registered timezone and date range.
- Use `final` for a confirmed aggregate captured after month-end or `provisional` for a tentative full-range count. Enter `0` only for an observed zero. For `missing`, keep the source and method identifiers, use a reason of `access_lost`, `thresholded` or `not_supplied`, and leave the value absent.
- To reconcile inquiries, place a `crosscheck` object on the inquiry row. Include the same reading fields except `kpi`, using the secondary source and its own account and evidence reference. Set mode to `mirror` only when both sources should measure the same definition, attribution, population and timezone. Record the agreed whole-record `tolerance` from 0 to 100. The report withholds the primary total if either source cannot confirm the full-month figure or if the difference exceeds tolerance. Use `separate` when the exports describe different phenomena. These sources are never summed.
- Select a completed action from `tags_checked`, `landing_review`, `creative_refresh` or `no_entry`. Select the next action from `verify_tags`, `review_landing` or `maintain`. Use `task_ref` for the supporting dated agency task-log reference, or the dated owner note recording that the agency supplied no action. The menu keeps report language grounded in verified activities.

## Review and hand off

1. Run **Prepare an agency report**. Review the proposed copy and the private calculation results. Select **Keep as draft** while awaiting agency approval. Give the named reviewer the wording through the agreed private channel. Check any new baseline or source discrepancy against the exports.
2. Put the agency's dated review reference on the month record. Rerun and approve the exact copy. Choose **Approve with named gaps** only when the agency agreed to the gaps and provisional figures shown in that copy.
3. Run **Record private agency handoff** with the three delivery fields blank. Once it shows the checked copy, hand it to the agency reviewer through the agreed route. For PDF, the agency formats and inspects the approved text before releasing it. Enter the actual date, reference and agency preparation and review minutes, then run the workflow again to log the handoff. Update the question count once the agency has it.
4. For a correction, create the next revision of the same client-month. Include a private `correction_ref` in the register and run the same review. The client copy identifies the prior revision it replaces. Cancel stale unsent drafts before starting a new review.
5. After the month in which the handoff was logged closes, run **Draft the original month fee** for revision 1. Review the invoice in Money and issue it as the owner. Corrections carry no additional fee.

## Operating limits

The owner normalizes and validates totals against original exports, records the agreed metric definitions and confirms changes to those definitions. The workflows do not access marketing accounts, inspect raw files or infer causes. The playbook supports up to four headline KPIs from the named source groups, one inquiry cross-check, one timezone per engagement and one currency per spend figure. Add a separately scoped KPI method if an agency needs a metric outside the listed set.

Automatic prospecting uses permissioned introductions recorded in the workspace. Agency sign-off, manual handoff, visual PDF QA, corrections already shared outside Chausar and invoice issue are performed by people. The copy checks run before and after the handoff decision inside Chausar. Keep one designated reviewer handling release for an engagement since a private handoff occurs outside the workflow. Operational metrics use original reports to avoid counting a correction as a second delivery. The on-time rate reads zero when there are no original handoffs. Use the delivered count for context.
