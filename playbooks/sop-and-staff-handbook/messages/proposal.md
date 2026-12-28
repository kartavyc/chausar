---
id: proposal
title: Site pack proposal
channel: letter
audience: prospect
purpose: Give the proposed edition scope, quoted fee and sign-off boundaries to the buyer.
subject: "Proposal for the {{ fields.business_name }} site pack"
approval: always
variables: [fields, params]
---
Hello,

We propose one edition for the site and procedures agreed in our scope call. We will capture the routines, test the written steps with your staff, and revise the checklists after the walkthrough. For the handbook, we will use the wording your policy owner has approved and show you which topics still need a decision. Please arrange qualified review for sensitive policy text.

The fixed fee for the commissioned edition is {{ money(params.pack_fee) }}.{{#if params.tax_treatment != 'none'}} GST of {{ params.tax_rate }} percent is added to it.{{/if}} The fee is invoiced after verified private handover. It covers one correction pass before sign-off.

We prepare the editable Markdown edition and its version details for the private route we agree. Your custodian distributes that edition to staff and records acknowledgements. The engagement covers documentation of supplied policy and ordinary work routines.

Please confirm the scope and nominate the person who will approve the edition. If you prefer no further contact, reply “stop”.

{{ params.desk_name }}
