---
id: proposal
title: Preparation scope and fee
channel: document
audience: client
purpose: Confirm one shipment and the agreed commercial scope.
subject: Draft paperwork for {{ fields.exporter_name }}
approval: always
variables: [fields, params]
---
We will check the source documents for one shipment, list any differences with their source rows and prepare editable invoice and packing drafts when the records agree. Your appointed reviewers confirm the contents. Your exporter and forwarder handle signatures and filing.

The preparation fee is {{ money(params.pack_fee) }}.{{#if params.tax_treatment != 'none'}} GST of {{ params.tax_rate }} percent is added to it.{{/if}} Please confirm the scope and who will review it before we start.
