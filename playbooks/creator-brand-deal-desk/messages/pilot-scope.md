---
id: pilot-scope
title: Your sponsorship desk pilot
channel: document
audience: client
purpose: Show an interested creator the pilot scope and desk fee.
approval: always
variables: [fields, params]
---
# One sponsorship for {{ fields.studio }}

Bring the current brief and the creator-approved rate card. We will lay out the production scope, usage and exclusivity, check the category against your existing commitments, and flag the terms that need your decision.

For each item we will keep the exact delivered version and brand acceptance together. Once you issue the invoice and confirm where it goes, we will prepare finance follow-ups from your mailbox for you to approve. You sign the agreement, approve changes, issue the invoice and confirm money cleared.

The fixed fee for this one-deal desk pilot is {{ money(params.pilot_fee) }}.{{#if params.tax_treatment != 'none'}} GST of {{ params.tax_rate }} percent is added.{{/if}} The brand's production and licensing payment to you is separate.

If this is the deal you want to start with, share the original enquiry and a reference to the current brief. We will review the brief with you before quoting.
