---
id: first-note
title: First note to a firm
channel: email
audience: prospect
purpose: One personal note to a firm found by the weekly search, offering help to prepare one bid for a government buyer. Sent once per firm, ever.
subject: "Help with a government bid, for {{ fields.business_name }}"
approval: always
variables: [fields, params]
---
Hello {{ fields.contact_name? }},

I found {{ fields.business_name }} on {{ fields.found_through? }}{{#if fields.found_at}} ({{ fields.found_at }}){{/if}}, where you say you supply government buyers. I run {{ params.business_name }}, a small desk in {{ params.city }} that prepares the paperwork for one bid at a time.

For a bid you name, we read what it asks for, list the documents and any gap between that and what you hold, check each document you send for its dates, its name and its file size, add up your price sheet, and hand you one pack. You sign and upload it yourself. We never ask for your digital signature or your portal login, and nobody at our desk can say in advance whether a bid is accepted.

If there is a bid in view, reply with its number or a link and the day it closes. If the timing is wrong, that is fine, and if you would rather not hear from me again, reply stop and I will not write again.

Regards,
{{ params.owner_name }}
{{ params.business_name }}
