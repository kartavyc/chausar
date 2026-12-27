---
id: reminder-14
title: "Reminder, fourteen days"
channel: email
audience: client
purpose: "The reminder fourteen days before a checked date: the item, who it is filed with or issued by, the date, what to get ready, and how to tell us it is done."
subject: "{{ fields.what }}: still due {{ date(fields.due_on) }}"
approval: always
variables: [fields, params, client]
---
Hello {{ client.contact_name }},

{{ fields.what }} ({{ fields.authority }}) is due on {{ date(fields.due_on) }}, and we still have no acknowledgement for it.

{{#if fields.documents_needed}}What to get ready: {{ fields.documents_needed }}{{else}}Your list names no documents for this item, so ask whoever files it for you what it needs.{{/if}}
{{#if fields.reference}}Registration or licence number on our list: {{ fields.reference }}
{{/if}}We read this date on {{ fields.source_url }} on {{ date(fields.read_on) }}.{{#if fields.ask_ca}} We have marked it to confirm with your accountant{{#if client.ca_name != 'none'}}, {{ client.ca_name }}{{/if}}.{{/if}}

If it has been done, reply with the acknowledgement number and the day. If not, now is the time to give the documents it needs to whoever files it for you.

Regards,
{{ params.owner_name }}
{{ params.business_name }}
