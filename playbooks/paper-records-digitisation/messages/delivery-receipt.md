---
id: delivery-receipt
title: Record of the acknowledged register package
channel: document
audience: client
purpose: State exactly who acknowledged the reviewed files, when and with which exceptions.
subject: "Acknowledgement recorded for {{ receipt.revision }}"
approval: always
variables: [receipt, pack, params]
---
{{ receipt.recipient }} acknowledged {{ pack.register }}, revision {{ receipt.revision }}, on {{ receipt.received_on }} under the agreed delivery reference {{ receipt.route_ref }}.

The recorded SHA-256 digests are:

- Capture PDF {{ receipt.digests.pdf }}
- Search index CSV {{ receipt.digests.index }}
- Page and row reconciliation {{ receipt.digests.reconciliation }}
- Signed acknowledgement {{ receipt.evidence_sha256 }}

{{#if len(receipt.exceptions) > 0}}
The acknowledgement includes these exceptions:
{{#each receipt.exceptions}}- {{ item }}
{{/each}}{{else}}
The acknowledgement lists no open indexing exceptions.
{{/if}}
The originals and the locations of copies are recorded separately in the custody review.

{{ params.trading_name }}
