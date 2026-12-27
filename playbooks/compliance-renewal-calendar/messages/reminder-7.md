---
id: reminder-7
title: "Reminder, seven days"
channel: email
audience: client
purpose: "The reminder seven days before a checked date: the item, who it is filed with or issued by, the date, what to get ready, and how to tell us it is done."
subject: "{{ fields.what }}: due {{ date(fields.due_on) }}, nothing received"
approval: always
variables: [fields, params, client]
---
Hello {{ client.contact_name }},

{{ fields.what }} ({{ fields.authority }}) is due on {{ date(fields.due_on) }}. Nothing has reached us to show it was done.

{{#if fields.documents_needed}}What to get ready: {{ fields.documents_needed }}{{else}}Your list names no documents for this item, so ask whoever files it for you what it needs.{{/if}}
{{#if fields.reference}}Registration or licence number on our list: {{ fields.reference }}
{{/if}}We read this date on {{ fields.source_url }} on {{ date(fields.read_on) }}.{{#if fields.ask_ca}} We have marked it to confirm with your accountant{{#if client.ca_name != 'none'}}, {{ client.ca_name }}{{/if}}.{{/if}}

Reply with the acknowledgement number and the day when it is done. If you cannot get one of the documents it needs in time, tell us which, and we will tell your accountant if you have allowed it.

Regards,
{{ params.owner_name }}
{{ params.business_name }}
