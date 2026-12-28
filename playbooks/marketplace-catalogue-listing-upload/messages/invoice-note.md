---
id: invoice-note
title: Catalogue service invoice cover
channel: document
audience: client
purpose: Identify the accepted work the desk owner will bill after handoff.
subject: "Catalogue service for {{ fields.batch_name }}"
approval: always
variables: [fields]
---
The service charge for this batch follows the scope we agreed under {{ fields.scope_ref }}. The listing register is recorded under your private delivery reference {{ fields.handoff_ref }}.

Please direct questions about the scope or the handoff to the desk with the batch name. The charge covers catalogue review and reconciliation for the batch.
