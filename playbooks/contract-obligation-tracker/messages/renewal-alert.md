---
id: renewal-alert
title: Renewal notice decision reminder
channel: email
audience: client
purpose: Bring a verified notice deadline to the client's designated internal contact.
subject: "Renewal decision by {{ fields.due_on }} | {{ fields.action_label }}"
approval: always
variables: [fields, params, engagement, contract]
---
Hello {{ engagement.contact_name }},

{{#if fields.action_owner == engagement.contact_name}}Please review the renewal decision for {{ fields.action_label }}.{{else}}Please put the renewal decision for {{ fields.action_label }} in front of {{ fields.action_owner }}.{{/if}} The register records a notice deadline of {{ fields.due_on }}, based on {{ fields.notice_days }} calendar days before the renewal date of {{ fields.anchor_on }}.

The source is {{ fields.clause_ref }}, PDF page {{ fields.page_no }}, {{ fields.clause_label }}. The agreement is filed in your register as {{ contract.contract_label }}. Please check with the action owner for any newer signed change and take any question about notice wording, delivery or effect to your legal reviewer. Reply with the reference for any action you have already taken and we will check the register.

This is an internal decision reminder. Your business remains responsible for giving any contractual notice.

{{ params.desk_name }}
