---
id: scope-quote
title: Quote for one observation wave
channel: document
audience: client
purpose: Agree the collection and private handoff before any observation is supplied.
subject: "Visibility audit for {{ fields.business_name }}"
approval: always
variables: [fields, params]
---
# Visibility audit for {{ fields.business_name }}

We'll agree on a list of exact buyer questions for {{ fields.market }} and the product, mode, location, language and repeat count for each surface. You or your named collector will provide the dated captures. We'll review possible name matches, tally what appeared in the usable answers and show where a response was missing.

The fee for one agreed wave is {{ money(params.audit_fee) }}.{{#if params.tax_treatment != 'none'}} GST of {{ params.tax_rate }} percent is added to it.{{/if}} You'll receive the report and evidence ledger privately. If the sample falls short, we'll show the gaps and agree with you whether a partial report is useful before billing. We invoice after the month in which we hand off the report. A repeat wave needs a fresh agreement.

The results describe the sampled answers. They can vary by session and over time. We do not need access to your accounts. Please confirm the person supplying captures, the permitted capture method, and that we may keep the agreed evidence for the private report.
