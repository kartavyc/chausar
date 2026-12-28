---
id: appeal-pack
title: Private appeal draft
channel: document
audience: client
purpose: Link a partial or zero ruling to newly available proof for the seller's review.
subject: "Appeal draft for {{ fields.label }}"
approval: always
variables: [fields, new_proof]
---
# Appeal draft for {{ fields.label }}

Please review the decision on claim {{ fields.portal_id }}. The current recorded award is {{ money(fields.expected) }} against our original request of {{ money(fields.requested) }}.

The reason shown on decision {{ fields.decision_ref }} reads: {{ fields.decision_reason }}

Please compare the decision with this newly supplied source:

{{ new_proof }}

The seller should verify that the new evidence addresses the stated reason and still matches the affected item. The appeal cutoff recorded from {{ fields.appeal_policy_ref }} is {{ fields.appeal_cutoff }}. Check the current portal option before submitting and retain the actual appeal receipt for the register.
