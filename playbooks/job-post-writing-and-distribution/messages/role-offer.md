---
id: role-offer
title: One vacancy scope and fee
channel: document
audience: client
purpose: Confirm the scope and fixed fee in writing.
subject: Job ad and distribution for {{ fields.employer_name }}
approval: always
variables: [fields, params]
---
We will turn the role details you confirm into one job ad with three job-related screening questions. You review the full wording and confirm the destination list before you use either.

We plan for three to five free boards that fit the role. Your team posts from its own accounts, checks the public links and tests the application route. We keep the evidence register, review your applicant counts with you and track which listings still need to close.

The fixed service fee for the agreed scope is {{ money(params.role_fee) }}.{{#if params.tax_treatment != 'none'}} GST of {{ params.tax_rate }} percent is added to it.{{/if}} It becomes due for invoicing when all destinations in that scope have been verified live. Tell us if a channel asks for payment or changes the copy so we can review the scope together.

Please reply with the name of the person who can approve the ad and the accounts they can check.
