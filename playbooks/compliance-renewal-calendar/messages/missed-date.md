---
id: missed-date
title: "A date has passed"
channel: email
audience: client
purpose: "Tells a client once that a date has passed with no acknowledgement on file, naming the item and the date, and what would close it."
subject: "{{ fields.what }}: no acknowledgement for {{ date(fields.due_on) }}"
approval: always
variables: [fields, params, client, sent_n]
---
Hello {{ client.contact_name }},

{{ fields.what }} ({{ fields.authority }}) was due on {{ date(fields.due_on) }}, and nothing has reached us to show it was done. {{#if sent_n == 0}}We sent you no reminder about it.{{else}}We sent you {{ sent_n }} {{#if sent_n == 1}}reminder{{else}}reminders{{/if}} about it.{{/if}}

If it was done, reply with the acknowledgement number or the licence number and the day, and we will record it. If it was not, please ask {{#if client.ca_name != 'none'}}{{ client.ca_name }}{{else}}your accountant{{/if}} what happens next. We cannot tell you what follows a missed date, and we do not file for you.

Regards,
{{ params.owner_name }}
{{ params.business_name }}
