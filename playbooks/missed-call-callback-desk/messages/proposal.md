---
id: proposal
title: Proposed single-line callback pilot
channel: letter
audience: client
purpose: Agree the pilot scope, staff responsibilities and price.
subject: "Pilot scope for {{ fields.label }}"
approval: always
variables: [fields, params]
---
Hello {{ fields.contact }},

For {{ fields.label }}, we propose a review of one authorised provider account over the period you agree. We will compare the missed event export with the desk register, flag where the evidence does not support a callback, and give {{ fields.operator }} an owner-reviewed queue.

Your operator works in your phone provider and checks the caller’s permission, local time and suppression before any callback. We reconcile the provider’s actual results against the queue. A quote or booking is listed only when it can also be matched to your business register.

The fixed pilot fee is {{ money(params.pilot_fee) }}.{{#if params.tax_treatment != 'none'}} GST of {{ params.tax_rate }} percent is added to it.{{/if}} We invoice after written acceptance of the handover. Provider rental or usage that you pay directly stays on your own account.

Please confirm the line, reporting dates, staff operator and private sharing route before the pilot opens.

{{ params.desk_name }}
