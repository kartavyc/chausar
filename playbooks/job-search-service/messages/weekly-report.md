---
id: weekly-report
title: Weekly report to a candidate
channel: email
audience: client
purpose: One page each week, made by the desk from its records for the last whole week. Nothing in it is written by an assistant.
subject: "Your week with {{ params.business_name }}"
approval: always
variables: [fields, params, week]
---
Hello {{ fields.name }},

{{ week.text }}
{{#if not in(coalesce(fields.asked, 'nothing'), ['nothing'])}}We are still waiting for your answer to our last question. It decides what we can do next.

{{/if}}If something here is not as you remember it, tell us. The records are yours too.

Regards,
{{ params.owner_name }}
{{ params.business_name }}
