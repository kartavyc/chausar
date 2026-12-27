---
id: first-note
title: First note to a business
channel: email
audience: prospect
purpose: One personal note to a business found by the weekly search, offering a monthly brief on its rivals made from public pages. Sent once per business, ever.
subject: "A monthly read of your rivals' public pages, for {{ fields.business_name }}"
approval: always
variables: [fields, params]
---
Hello {{ fields.contact_name? }},

I found {{ fields.business_name }} on {{ fields.found_through? }}{{#if fields.found_at}} ({{ fields.found_at }}){{/if}}. I run {{ params.business_name }}, a small research desk in {{ params.city }}. Each month we read the public pages of a few rivals a business names, such as their price pages, their new products, their job posts and their news, and send one short brief.

Every line in the brief has the address of the page and the day we read it, and we keep a copy of what we read. We say which pages we looked at and found unchanged, and which we could not use and why. We read only what a rival has published for anybody to see. We do not sign in anywhere, join private groups or use made-up names, and we do not change or buy reviews.

If a monthly brief on your rivals would help, reply with the names of the rivals you worry about most and the decision you face. I will write once more only if you answer.

Regards,
{{ params.owner_name }}
{{ params.business_name }}

If you would rather not hear from us at all, reply "stop".
