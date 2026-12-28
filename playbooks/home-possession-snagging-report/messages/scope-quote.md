---
id: scope-quote
title: Quote for documenting one flat
channel: document
audience: client
purpose: Agree room boundaries, private delivery and the fee.
subject: "Walkthrough scope for {{ fields.unit_label }}"
approval: always
variables: [fields, params]
---
# Walkthrough scope for {{ fields.unit_label }}

Please confirm the room inventory, the person who will collect the evidence and which doors, utilities or fixtures may be unavailable. We'll list gaps by room so you can see where the walkthrough stopped.

The fee is {{ money(params.report_fee) }}.{{#if params.tax_treatment != 'none'}} GST of {{ params.tax_rate }} percent is added to it.{{/if}} It covers the baseline report for one flat and one reinspection if arranged as part of this scope. We invoice after the signed baseline handover. We will agree a separate quote if you request further visits.

You'll receive a private numbered list of observed defects, photo references and any items routed for qualified review. We'll ask you or your authorized representative to sign a receipt for the report revision. The receipt records delivery of the report. Please name the authorized recipient and approve where the original evidence may be kept.
