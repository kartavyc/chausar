---
id: client-intro
title: "First note to a business that may want a list"
channel: email
audience: prospect
purpose: "One personal note to a business found by the weekly search, saying how its address was found and offering a small researched list of companies. Sent once per business, ever."
subject: "A researched list of companies for {{ fields.business_name }}?"
approval: always
variables: [fields, params]
---
Hello {{ fields.contact_name? }},

I found {{ fields.business_name }} through {{ fields.found_through }}. I run {{ params.business_name }}, a small desk in {{ params.city }} that researches lists of companies for businesses that sell to other businesses.

Each row of a list is one company that fits what you describe, with the contact point that company itself publishes for business enquiries, the page it was found on and the date. Where a company fits but publishes no contact point, we say so instead of guessing one. We do not read social networks, sites that forbid it, or anything behind a login, and we never list private people.

If you are about to start outreach and would like to hear how a list of fifty or a hundred companies would work for {{ fields.business_name }}, reply with a line on who you sell to. If the timing is wrong, that is fine too, and if you would rather not hear from me again, reply stop and I will not write again.

Regards,
{{ params.owner_name }}
{{ params.business_name }}
