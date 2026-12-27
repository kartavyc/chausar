---
id: scope-quote
title: Fixed scope for one profile
channel: document
audience: client
purpose: Agree the one-location scope and fixed fees in writing.
subject: "Scope for {{ fields.location_label }}"
approval: always
variables: [fields, params]
---
Hello,

For {{ fields.location_label }}, we can check which listing belongs to this business, compare its public details with the information your staff use, and prepare a correction sheet for your approval. If the addresses disagree or several listings could be yours, we pause the edits while you establish which listing and address belong to this business.

Setup costs {{ money(params.setup_fee) }}. Each month of upkeep you commission costs {{ money(params.upkeep_fee) }} for the agreed location.{{#if params.tax_treatment != 'none'}} GST of {{ params.tax_rate }} percent is added to those fees.{{/if}} Your invoice will give the payment due date. We'll confirm any additional branch or recovery work and its cost with you in writing first.

Please confirm who can approve edits and receive your private reports, the real trading name, the public link and whether customers visit the address. We'll agree which evidence you can share and how to share it privately. Keep documents with identity or account information under your control and give us a redacted copy when needed.

You apply approved changes and handle any verification inside your Google account. Our report shows what was submitted, what became visible and what activity Google reported for the period. The service includes no search position or star-rating commitments.

{{ params.desk_name }}
