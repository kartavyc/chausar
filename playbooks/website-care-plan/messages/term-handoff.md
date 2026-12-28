---
id: term-handoff
title: Website care closing handoff
channel: document
audience: client
purpose: Put custody and access receipts in front of the account holder at the end of care.
subject: "Closing handoff for {{ fields.host_key }}"
approval: always
variables: [fields, close, params]
---
Hello,

Please keep this handoff with the last care report for {{ fields.host_key }}.

- Backup custody, last restore test and the change register are covered by handoff reference {{ close.transfer_ref }}.
- The monitoring stop or transfer is recorded under {{ close.monitor_ref }}.
- Maintainer grants on the access inventory: {{ close.count }}. The account holder reviewed each revocation receipt against that list.
- Pending work and final billing reconciliation are recorded under {{ close.ledger_ref }}.

Please confirm you can open the backup and change register and reach the production and domain accounts from your own account. Keep payments, account recovery and any unresolved incident under your control. The next term would need a new agreement.

{{ params.desk_name }}
