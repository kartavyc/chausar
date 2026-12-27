---
id: handoff-note
title: Contact cleanup reconciliation for the steward
channel: letter
audience: client
purpose: Explain the exact result and the staging and restoration handoff.
subject: "Contact cleanup results for {{ fields.company }}"
approval: always
variables: [fields]
---
Hello {{ fields.company }} team,

We reviewed the contact export for **{{ fields.batch_name }}**. Here is the reconciliation for that export.

| Measure | Before | After |
| --- | ---: | ---: |
| Contact rows | {{ fields.rows_before }} | {{ fields.rows_after }} |
| Excess rows in candidate groups | {{ fields.candidates_before }} | {{ fields.candidates_after }} |
| Candidate excess as a share of rows | {{ round(fields.candidates_before * 100 / fields.rows_before, 1) }}% | {{ round(fields.candidates_after * 100 / fields.rows_after, 1) }}% |
| Rows with invalid email syntax | {{ fields.invalid_email_before }} | {{ fields.invalid_email_after }} |
| Rows with phones already in international format | {{ fields.valid_phone_before }} | {{ fields.valid_phone_after }} |
| Rows with invalid phone format | {{ fields.invalid_phone_before }} | {{ fields.invalid_phone_after }} |

The original row count equals the output row count plus the approved retirements. Each retirement explains one fewer excess candidate row. An excess count is the number of rows beyond the first in each group with a shared key. Some of those rows may belong to different people.

| Handoff details | Count |
| --- | ---: |
| Approved retirements | {{ fields.retired_count }} |
| Candidate groups still open | {{ fields.review_groups }} |
| Output rows without a recorded owner | {{ fields.owner_gaps }} |
| Blank survivor fields filled from an approved duplicate | {{ fields.field_fills }} |

The audit lists the exact reasons for holds and the prior values for approved changes. Format checks cover syntax. Before using any contact details, apply your CRM suppression list and check shared endpoints.

We will provide the CSV and private audit in our agreed file channel. Please test the file in staging using original IDs as text, and compare owner assignments, contact restrictions and any linked activity with your CRM backup. The pack is a file handoff. Your steward decides if and how to apply the changes in the CRM.

If a retirement looks wrong, pause use of this pack and tell us which record IDs are affected. If a change reached the CRM, use your tested backup and the audit to restore the original IDs, owner assignments, restrictions and links. Please confirm which pack you received and whether staging checks found a problem.
