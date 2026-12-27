---
id: time-offered
title: An employer offers a time
channel: email
audience: client
purpose: Puts the time an employer offered to the person. Nothing is booked until they say they can.
subject: "{{ fields.company }} would like to talk to you"
approval: always
variables: [fields, params, client]
---
Hello {{ client.name }},

{{ fields.company }} answered and would like to talk. They offer {{ datetime(fields.offered_start) }}{{#if not empty(fields.place)}}, {{ fields.place }}{{/if}}.

Can you make it? If so, answer "yes", and we will put it in the plan and send you notes to prepare.

If you cannot, tell us when you could, with the day and the hours. We will not accept or refuse anything for you.

Regards,
{{ params.owner_name }}
{{ params.business_name }}
