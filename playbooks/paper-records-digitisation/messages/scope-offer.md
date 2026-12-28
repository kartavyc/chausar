---
id: scope-offer
title: Fixed-fee scope for one paper register
channel: document
audience: client
purpose: State what the pilot covers, the fixed fee and what is needed before starting.
subject: "Register pilot scope for {{ fields.organisation_label }}"
approval: always
variables: [fields, params]
---
Hello {{ fields.contact_label }},

We can prepare a searchable index for one agreed register from {{ fields.organisation_label }}. We will compare the captured sides with your inventory, link each counted line to the PDF, and give you a CSV and a reconciliation of missing sides, unclear cells and void lines. A second reviewer compares a sample with the source and checks any manual corrections.

The fixed fee for that pilot is {{ params.pilot_fee }}.{{#if params.tax_treatment != 'none'}} GST of {{ params.tax_rate }} percent is added to it.{{/if}} We will ask for your acknowledgement of the exact files before we bill. A separate register needs a separate scope.

Before capture, please confirm the authorised recipient, the columns your team needs, how the originals will be held or returned, and where each digital copy may be kept. Tell us about fragile material, restricted entries or any script your team needs us to read. If a side is missing or a reading is uncertain, we will bring it back to your named contact for a decision.

{{ params.trading_name }}
