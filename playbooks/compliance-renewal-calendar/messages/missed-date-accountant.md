---
id: missed-date-accountant
title: "A date has passed, to the client's accountant"
channel: email
audience: client
purpose: "Tells the client's accountant, when the client allowed it, that a date has passed with no acknowledgement reaching us. Information, not a claim."
subject: "{{ client.business_name }}: {{ fields.what }}, due {{ date(fields.due_on) }}"
approval: always
variables: [fields, params, client, sent_n]
---
Hello {{ client.ca_name }},

{{ client.business_name }} asked us to keep their renewal and filing dates and allowed us to write to you if one passed without an acknowledgement reaching us. {{ fields.what }} ({{ fields.authority }}) was due on {{ date(fields.due_on) }}. {{#if sent_n == 0}}We had sent no reminder about it, {{else}}We reminded them {{ sent_n }} {{#if sent_n == 1}}time{{else}}times{{/if}}, {{/if}}and we have no acknowledgement on file.

This may only mean that it was done and we were not told. We know nothing about whether it applies to them or what follows, and we are not asking you to act; we thought you would want to know.

Regards,
{{ params.owner_name }}
{{ params.business_name }}
