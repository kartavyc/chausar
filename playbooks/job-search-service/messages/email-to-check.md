---
id: email-to-check
title: An email in their name, to check
channel: email
audience: client
purpose: Shows the person the exact email we would prepare to somebody at an employer. Their yes covers these words and no others.
subject: "May this go to {{ fields.company }} in your name?"
approval: always
variables: [fields, params, client]
---
Hello {{ client.name }},

You chose the job at {{ fields.company }}. We found somebody there who may read a short note{{#if not empty(fields.to_name)}}, {{ fields.to_name }}{{/if}}. This is the whole of it:

Subject: {{ fields.subject }}

{{ fields.shown_text }}

It would leave from your own mailbox, once, and the answer would come to you. If you are happy with every word, answer "yes". If not, tell us what to change. If you would rather not write to them at all, say so, and nothing is sent.

Regards,
{{ params.owner_name }}
{{ params.business_name }}
