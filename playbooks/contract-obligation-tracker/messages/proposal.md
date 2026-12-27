---
id: proposal
title: Proposal for the contract register
channel: email
audience: client
purpose: Set the fee and sharing boundary before taking custody of contract material.
subject: "Scope for {{ fields.portfolio }}"
approval: always
variables: [fields, params]
---
Hello {{ fields.contact_name }},

The fixed fee for the agreed register and monitoring term is {{ params.setup_fee }}.{{#if params.tax_treatment != 'none'}} GST of {{ params.tax_rate }} percent is added to it.{{/if}} We will invoice once you accept the register.

Please confirm which agreements the scope covers, which signed copies we may inspect, who can approve each operational date and who will handle questions that require legal review. The named recipient will receive reminders about the notice decision, and the business owner will decide and act through the procedure agreed with counsel.

{{ params.desk_name }}
