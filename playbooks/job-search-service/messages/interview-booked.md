---
id: interview-booked
title: Interview in the plan
channel: email
audience: client
purpose: Confirms the time of an interview, and asks the person to confirm it to the employer and to us.
subject: "In the plan: {{ talk.company }}, {{ talk.when }}"
approval: always
variables: [fields, params, talk]
---
Hello {{ fields.name }},

Your conversation with {{ talk.company }} is in the plan for {{ talk.when }}.

Two small things, please:
- Answer the employer's email yourself and tell them the time suits you. It came to your mailbox, and they should hear it from you.
- Answer "yes" to us when you have done that. We then send you notes to prepare.

If the time changes, tell us the new one, and forward what they wrote.

Regards,
{{ params.owner_name }}
{{ params.business_name }}
