---
id: proposal
title: Scope the first claims review
channel: email
audience: client
purpose: Agree the fee and division of work before starting the review.
subject: "Claim review scope for {{ fields.label }}"
approval: always
variables: [fields, params]
---
Hello {{ fields.contact }},

We propose reviewing one agreed batch for {{ fields.label }}. We will compare the incident and item lines with your existing claims and reimbursements, check the evidence for each supported case and give your operator a filing pack. After you supply portal decisions and settlement rows, we will show which awards have posted and which differences still need attention.

The fixed fee for this agreed review is {{ money(params.review_fee) }}.{{#if params.tax_treatment != 'none'}} GST of {{ params.tax_rate }} percent is added to it.{{/if}} We will invoice after you accept the handover.

Please confirm the account, batch dates, approved sharing route and named portal operator in writing. Your operator confirms the current requirements, submits each claim or appeal and supplies the receipt.

{{ params.desk_name }}
