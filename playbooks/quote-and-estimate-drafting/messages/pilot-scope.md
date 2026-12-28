---
id: pilot-scope
title: Scope the pilot with the shop owner
channel: email
audience: client
purpose: Confirm the desk fee, owner input and boundaries before production.
subject: "Estimating pilot for {{ fields.shop_name }}"
approval: always
variables: [fields, params]
---
Hello {{ fields.owner_contact }},

For the pilot in {{ fields.pilot_scope }}, our desk fee is {{ money(params.pilot_fee) }}.{{#if params.tax_treatment != 'none'}} GST of {{ params.tax_rate }} percent is added to it.{{/if}} We invoice after you confirm the batch handover.

For each job, give us a short scope, the drawing revision, the buyer's approved work address and the shop's current selling rates with the matching units. Please also give the standard exclusions, payment terms and your accountant's instructions for the quote. Point us to the authorised folder for drawings and rate evidence.

You decide what to price and approve each revision. Where any rate or scope is unresolved, the affected edition stays with you for review. Your specialist handles engineering design. Your shop confirms any start date directly with the buyer.

{{ params.desk_name }}
