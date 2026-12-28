---
id: delivery-cover
title: Approved register package for private handover
channel: document
audience: client
purpose: Explain the approved package and request exact acknowledgement.
subject: "Register package {{ pack.revision }}"
approval: always
variables: [pack, assets, params]
---
Register {{ pack.register }} · revision {{ pack.revision }}

Expected sides: {{ pack.expected }}. Captured: {{ pack.captured }}. Missing: {{ pack.missing }}.
Indexed source lines: {{ pack.rows }}. Independently sampled cells: {{ pack.sampled }}. Reviewed corrections: {{ pack.corrections }}. Unreadable cells: {{ pack.unreadable }}.

The CSV has the original side label, PDF page and source line for each row. Open the reconciliation to see the expected side order and the status of an empty field or void line. Compare the source image before using a value in another system.

{{#if len(pack.exceptions) > 0}}
Please check these exception identifiers against the reconciliation.
{{#each pack.exceptions}}- {{ item }}
{{/each}}{{else}}
The reconciliation lists no open indexing exceptions for this revision.
{{/if}}
Please include the revision and the exception identifiers above in your signed acknowledgement using the agreed private route. Record these SHA-256 digests as well.

- Capture PDF {{ assets.pdf.sha256 }}
- Search index CSV {{ assets.index.sha256 }}
- Page and row reconciliation {{ assets.reconciliation.sha256 }}

{{ params.trading_name }}
