---
id: proposal
title: Fixed-fee contact cleanup proposal
channel: letter
audience: client
purpose: Give the steward a price and precise scope to accept in writing.
subject: "Contact cleanup proposal for {{ fields.company }}"
approval: always
variables: [fields, params]
---
Hello {{ fields.company }} team,

{{ params.trading_name }} can review one approved contact export of up to 100 rows. We will show which rows share a contact key and ask your CRM steward to confirm eligible retirements. Shared inboxes, ownership conflicts and unclear matches will stay separate. The pack includes a cleaned CSV, a record of each approved change and the cases that still need review.

The fixed project fee is {{ money(params.cleanup_fee) }}.{{#if params.tax_treatment != 'none'}} GST of {{ params.tax_rate }} percent is added to it.{{/if}} We draft the invoice after your steward accepts the pack and that month closes. Payment is due {{ params.due_days }} days after the invoice date.

Your steward keeps the full backup and handles staging and any later CRM changes. If this scope fits, please confirm it in writing and introduce the person who will approve the export and retirement decisions.

{{ params.trading_name }}
