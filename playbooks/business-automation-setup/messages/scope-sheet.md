---
id: scope-sheet
title: Scope and cost sheet
channel: document
audience: client
purpose: Agree one flow, the budget and a measurable acceptance test.
subject: "Scope {{ fields.scope_revision }} for {{ fields.firm }}"
approval: always
variables: [fields, params]
---
# One enquiry flow for {{ fields.firm }}

Scope revision {{ fields.scope_revision }}

**Today's process.** {{ fields.manual_process }}

**Proposed route.** {{ fields.trigger_name }} → {{ fields.sheet_name }} → internal email to {{ fields.alert_role }}.

| Item | Agreement |
| --- | --- |
| Field map | {{ fields.field_map }} |
| One row per | {{ fields.dedupe_key }} |
| Typical submissions per month | {{ fields.estimated_volume }} |
| Estimated operations including retries | {{ fields.operations_budget }} ({{ fields.estimated_volume }} submissions × {{ fields.ops_per_submission }} operations, plus {{ fields.reserve_operations }} in reserve) |
| Monthly operations set aside | {{ fields.plan_capacity }} |
| Estimated monthly provider cost | {{ fields.plan_monthly }} |
| Approved monthly provider cap | {{ fields.spend_cap }} |

You own the form, tracker, mail route and automation account. The named account owner checks the requested rights on each app and can pause the flow, withdraw access and go back to manual entry. The test uses fictional submissions and an internal test recipient.

The setup fee is {{ money(params.setup_fee) }}.{{#if params.tax_treatment != 'none'}}{{#if params.reverse_charge}} The quoted fee excludes GST payable by the client under the agreed reverse-charge treatment.{{else}} GST of {{ params.tax_rate }} percent is added to it.{{/if}}{{/if}} We invoice once after you accept the handover. You pay the platform directly. The provider cost above is an estimate to confirm against your plan. We stop for a fresh scope and quote if the route or budget needs to change.

The manual sample took {{ fields.baseline_minutes }} handling minutes for {{ fields.baseline_count }} submissions. Our target is {{ fields.target_minutes }} minutes or less for a sample of the same size. We count time spent checking alerts and resolving exceptions as part of that comparison.

Before handover, we compare the tracker, run log and internal mailbox for a valid entry, missing and wrong fields, retries, simultaneous replay and an expired connection. We also rehearse the pause and manual recovery with you.

If the plan fits, please confirm this scope revision, the setup fee and the monthly cap in writing.
