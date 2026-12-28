---
id: filing-pack
title: Private filing draft and proof checklist
channel: document
audience: client
purpose: Give the seller operator case facts and the exact proof to compare before filing.
subject: "Filing draft for {{ fields.label }}"
approval: always
variables: [fields, incident_kind]
---
# Filing draft for {{ fields.label }}

Incident: {{ incident_kind }}. The portal rule uses {{ date(fields.incident_on) }} as the starting date. The case requests {{ money(fields.requested) }} against a supported ceiling of {{ money(fields.ceiling) }}.

**Draft description for the seller to verify**

{{ fields.facts }}

| Check | Source to compare |
| --- | --- |
| Identity and shipment or inventory line | {{ fields.identity_ref }} |
| Visible incident or inventory event | {{ fields.incident_ref }} |
| Value basis | {{ fields.value_ref }} |
| Current account requirements | {{ fields.policy_ref }} |
| Existing and automatic reimbursements | {{ fields.history_ref }} |

The verified filing cutoff recorded for review is {{ fields.filing_cutoff }}. Open the seller portal and confirm the current requirement, timing and claim history before submitting. Compare every file against the same item line. Once submitted, record the claim identifier, timestamp and receipt copy in the case register.
