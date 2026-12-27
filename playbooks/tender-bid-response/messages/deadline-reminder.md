---
id: deadline-reminder
title: Reminder of a closing day
channel: email
audience: client
purpose: A short reminder that a bid closes soon, with what is still open. Sent once as a first reminder and once as a last, never after the closing day.
subject: "{{ fields.label }} closes on {{ date(fields.deadline) }}"
approval: always
variables: [fields, params, client]
---
Hello {{ client.fields.contact_name? }},

This is a reminder that {{ fields.label }} closes on {{ date(fields.deadline) }}.

{{#if fields.docs_open}}Documents still not checked: {{ fields.docs_open }}. Please send what is missing or tell us what is holding it up.{{else}}Every document we have is checked.{{/if}} {{#if fields.price_ok}}Your price sheet is checked.{{else}}Your price sheet is not checked yet; the total on it is yours to choose and we add up the lines.{{/if}} Once the pack is ready you sign and upload it yourself. A portal can be slow on the last day, so please do not leave the upload to the last hour.

If you have decided not to bid, reply and say so, and I will close the bid.

Regards,
{{ params.owner_name }}
{{ params.business_name }}
