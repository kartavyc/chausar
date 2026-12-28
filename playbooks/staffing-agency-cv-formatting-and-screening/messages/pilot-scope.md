---
id: pilot-scope
title: Fixed-scope pilot terms for the agency
channel: document
audience: client
purpose: Agree a pilot batch and what can be handed over.
subject: "Profile preparation pilot for {{ fields.agency }}"
approval: always
variables: [fields, params]
---
For {{ fields.agency }}, batch {{ fields.batch_code }}

We will agree the list of profiles for one role, the layout, the delivery target, and whether you want the role evidence worksheet. Each formatted line will trace back to source wording. We will flag unresolved facts so the candidate can correct them or supply a clearer source.

Your consent custodian records what each candidate agreed to and confirms the exact edition and recipient with them. Your recruiter reviews the role evidence and makes any hiring decisions. Your agency handles the private handover.

The fixed pilot fee is {{ money(params.pilot_fee) }}.{{#if params.tax_treatment != 'none'}} GST of {{ params.tax_rate }} percent is added to it.{{/if}} A correction of an error introduced by our desk is covered by the agreed scope. Confirm the candidate count and private route in the signed scope before sending any CVs.

{{ params.desk_name }}
