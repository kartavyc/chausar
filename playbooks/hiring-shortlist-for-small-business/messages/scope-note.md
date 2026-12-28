---
id: scope-note
title: Scope for a single role review
channel: document
audience: client
purpose: Agree the employer's duties, review scope and fee.
subject: "Review desk scope for {{ fields.role_label }}"
approval: always
variables: [fields, params]
---
Hello,

For your {{ fields.role_label }} vacancy, we will agree three duties and one common interview question for each duty. For the agreed batch, your reviewer will get a blind worksheet that points to job-related passages and leaves gaps visible for clarification.

The fixed fee for the agreed role and batch is {{ money(params.role_fee) }}.{{#if params.tax_treatment != 'none'}} GST of {{ params.tax_rate }} percent is added to it.{{/if}} We will invoice your business after you acknowledge the private handoff. We agree any additional batch or revised brief with you before starting that work.

Please confirm the batch size, who on your team will review the worksheets, and how we will handle consent changes, retention and corrections. Your reviewer makes the shortlist and interview choices. Your business handles candidate communications, interview arrangements and any later employment decisions.

{{ params.desk_name }}
