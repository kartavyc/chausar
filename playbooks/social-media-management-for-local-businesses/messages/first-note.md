---
id: first-note
title: First note to a shop
channel: email
audience: prospect
purpose: One personal note to a shop found by the weekly search, offering a month of posts made from its own pictures. Sent once per shop, ever.
subject: "A month of posts for {{ fields.name }}"
approval: always
variables: [fields, params]
---
Hello {{ fields.contact_name? }},

I came across {{ fields.name }} on its public page{{#if fields.found_at}} ({{ fields.found_at }}){{/if}}. {{ fields.found_note? }} I run {{ params.business_name }}, a small desk in {{ params.city }} that plans and writes a month of Facebook and Instagram posts for local shops.

We use only your own pictures. You see every post in full, with its picture and its day, before any of it goes out, and you say yes to the month or ask for a change. We never ask for a password, never buy followers or likes, and never promise sales.

If a month of posts would help, reply and tell me whether you can send your own pictures each month and what you would want to say this month. I will write once more only if you answer.

Regards,
{{ params.owner_name }}
{{ params.business_name }}

If you would rather not hear from us at all, reply "stop".
