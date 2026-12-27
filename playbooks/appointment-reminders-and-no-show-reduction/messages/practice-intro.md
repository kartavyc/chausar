---
id: practice-intro
title: First note to a practice
channel: email
audience: prospect
purpose: One personal note to a practice found by the weekly search, offering to remind its booked clients before their appointments. Sent once per practice, ever.
subject: "Fewer empty slots at {{ fields.name }}"
approval: always
variables: [fields, params]
---
Hello {{ fields.contact_name? }},

I found {{ fields.name }} on its public listing. I run {{ params.business_name }}, a small desk in {{ params.city }} that reminds a practice's booked clients two hours before their appointment, from the practice's own WhatsApp number.

We read the answers, tell you the same day who has cancelled so you can offer the slot to someone else, and each week show you how many clients did not come, next to your rate before we started. You approve every reminder before it goes.

If empty slots cost you money, reply and tell me roughly how many appointments you take in a week. I will write once more only if you answer.

Regards,
{{ params.owner_name }}
{{ params.business_name }}

If you would rather not hear from us at all, reply "stop".
