---
id: rollback-memo
title: Recorded pause and reconciliation
channel: document
audience: client
purpose: Record what the client owner confirmed after pausing a route.
subject: "Pause and reconciliation for {{ fields.firm }}"
approval: always
variables: [fields]
---
# Pause and reconciliation for {{ fields.firm }}

The account owner recorded this outcome for build {{ fields.build_revision }}:

{{ fields.rollback_summary }}

Keep the manual route active and reconcile new form submissions by their source ID. Recheck queued and in-flight work before resuming a corrected build. A fresh sandbox test and a new owner decision are required for another handover.
