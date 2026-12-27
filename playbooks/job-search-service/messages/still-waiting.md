---
id: still-waiting
title: Still waiting for an answer
channel: email
audience: client
purpose: A friendly word when we asked something and heard nothing. Sent only when the desk says a reminder is due.
subject: "Shall we go on?"
approval: always
variables: [fields, params]
---
Hello {{ fields.name }},

{{#if fields.asked == 'agreement'}}We invited you to begin and have not heard from you. If you still want help looking for a job, answer the invitation with "yes".{{/if}}{{#if fields.asked == 'answers'}}We are waiting for your answers to the five questions. Without them we cannot begin.{{/if}}{{#if fields.asked == 'profile'}}We sent you your profile to check and cannot look for jobs until you say it is right, or what is wrong with it.{{/if}}{{#if fields.asked == 'choice'}}There is a list of jobs waiting for you. Jobs close, so a quick answer helps, also if it is that none of them suits you.{{/if}}{{#if fields.asked == 'papers'}}Your papers are waiting for you to read them. They go nowhere until you say yes.{{/if}}{{#if not in(coalesce(fields.asked, 'nothing'), ['agreement', 'answers', 'profile', 'choice', 'papers'])}}We have not heard from you for a while and would like to know whether to go on.{{/if}}

If this is a bad time, say so, and we will wait until you write.

Regards,
{{ params.owner_name }}
{{ params.business_name }}
