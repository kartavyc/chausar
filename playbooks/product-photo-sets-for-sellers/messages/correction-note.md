---
id: correction-note
title: Recorded issue for an exact photo set revision
channel: document
audience: client
purpose: Confirm the affected slot and identify the retired review decision.
subject: Correction to {{ fields.sku }}, revision {{ fields.progress.basis.revision }}
approval: always
variables: [fields]
---
# Correction for {{ fields.set_name }}

We are holding revision {{ fields.progress.basis.revision }} of {{ fields.sku }} ({{ fields.variant }}).

- Affected slot: {{ fields.progress.correction.slot }}
- Issue recorded: {{ fields.progress.correction.reason }}
- Manifest fingerprint: `{{ fields.progress.basis.manifest.sha256 }}`

We will prepare the corrected slot and ask you to review the next revision. Please keep the previous set aside while we work through this change.
