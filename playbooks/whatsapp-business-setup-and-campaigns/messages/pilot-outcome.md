---
id: pilot-outcome
title: Owner's reconciled pilot observation
channel: document
audience: client
purpose: Summarise the owner's observed results for the exact pilot batch.
subject: "Pilot observation for {{ fields.label }}"
approval: always
variables: [fields]
---
# {{ fields.label }}

This observation is for batch {{ fields.batch_ref }}. Your private handoff and observation references identify the account, approved words and reviewed audience.

- Keys cleared at handoff: {{ fields.result.cleared }}
- Attempts recorded: {{ fields.result.attempted }}
- Confirmed delivered: {{ fields.delivered_count }}
- Confirmed failed: {{ fields.result.failed }}
- Attempts with an unresolved status: {{ fields.unresolved_count }}
- Keys recorded as unattempted: {{ fields.result.unattempted }}
- Recipients who replied: {{ fields.reply_count }}
- Recipients marked as opted out: {{ fields.stop_count }}
- Recipients who complained: {{ fields.result.complaints }}

Keep the opt-out list current for the next campaign. Review complaints or unresolved attempts before planning another release, and check the original app activity when evidence is uncertain. Keep the opaque evidence references with the batch. A reply records a conversation and gives no measure of orders or revenue.
