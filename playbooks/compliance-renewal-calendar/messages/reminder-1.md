---
id: reminder-1
title: "Reminder, the last day"
channel: email
audience: client
purpose: "The reminder the last day before a checked date: the item, who it is filed with or issued by, the date, what to get ready, and how to tell us it is done."
subject: "{{ fields.what }}: last reminder, due {{ date(fields.due_on) }}"
approval: always
variables: [fields, params, client]
---
Hello {{ client.contact_name }},

{{ fields.what }} ({{ fields.authority }}) is due on {{ date(fields.due_on) }}, and this is the last reminder we have for it before the date. Nothing has reached us.

{{#if fields.documents_needed}}What to get ready: {{ fields.documents_needed }}{{else}}Your list names no documents for this item, so ask whoever files it for you what it needs.{{/if}}
{{#if fields.reference}}Registration or licence number on our list: {{ fields.reference }}
{{/if}}We read this date on {{ fields.source_url }} on {{ date(fields.read_on) }}.{{#if fields.ask_ca}} We have marked it to confirm with your accountant{{#if client.ca_name != 'none'}}, {{ client.ca_name }}{{/if}}.{{/if}}

Reply with the acknowledgement number and the day the moment it is done. If the date has moved by a notification, send us the notification's number and the new date and we will record both.

Regards,
{{ params.owner_name }}
{{ params.business_name }}
